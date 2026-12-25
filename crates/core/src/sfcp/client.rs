//! SFCP 客户端状态机。
//!
//! 把请求/响应关联起来，分配 request_id，串行化请求（同一时刻最多一个 in-flight
//! 请求；并发由调用方在多个 client 实例或多个 channel 上做）。
//!
//! ## 用法
//!
//! ```ignore
//! let mut client = SfcpClient::new(transport);
//! client.handshake().await?;
//! let entries = client.list("/home/user").await?;
//! client.read_file("/etc/hosts", &mut sink).await?;
//! client.write_file("/tmp/x", data).await?;
//! ```

use sha2::{Digest, Sha256};
use std::io;
use std::time::Duration;
use thiserror::Error;
use tokio::sync::Mutex;

use crate::sfcp::frame::{Frame, FrameType};
use crate::sfcp::transport::SfcpTransport;
use crate::sfcp::wire::{
    decode_error, decode_list_done, decode_list_entry, decode_read_data, decode_read_done,
    decode_stat_resp, decode_write_ok, encode_list, encode_read_request,
    encode_rename, encode_simple_path, encode_stat,
    encode_write_begin, encode_write_data, encode_write_done, ErrorPayload, ListEntry, StatInfo,
};

/// SFCP 错误。
#[derive(Debug, Error)]
pub enum SfcpError {
    #[error("sfcp transport: {0}")]
    Transport(#[from] io::Error),

    #[error("sfcp error frame: code={code} {message}")]
    ErrorFrame { code: u32, message: String },

    #[error("sfcp unexpected response: expected {expected:?}, got {got:?}")]
    UnexpectedResponse { expected: FrameType, got: FrameType },

    #[error("sfcp response missing for request_id {0}")]
    MissingResponse(u32),

    #[error("sfcp handshake failed: {0}")]
    Handshake(String),

    #[error("sfcp timeout after {0:?}")]
    Timeout(Duration),
}

/// 默认请求超时（READ/WRITE 等大操作覆盖）。
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

/// 单次 READ/WRITE chunk 大小（32 KiB）。
pub const CHUNK_SIZE: usize = 32 * 1024;

/// SFCP 客户端。
///
/// 串行请求-响应：同一时刻最多一个 in-flight 请求。
pub struct SfcpClient {
    transport: Mutex<SfcpTransport>,
    next_id: Mutex<u32>,
    timeout: Duration,
}

impl SfcpClient {
    pub fn new(transport: SfcpTransport) -> Self {
        Self {
            transport: Mutex::new(transport),
            next_id: Mutex::new(1),
            timeout: DEFAULT_TIMEOUT,
        }
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// 分配下一个 request_id（1..=u32::MAX，跳过 0）。
    async fn next_request_id(&self) -> u32 {
        let mut guard = self.next_id.lock().await;
        let id = *guard;
        *guard = guard.wrapping_add(1);
        if *guard == 0 {
            *guard = 1;
        }
        id
    }

    /// 客户端握手。
    pub async fn handshake(&self) -> Result<(), SfcpError> {
        let mut t = self.transport.lock().await;
        t.client_handshake(0).await?;
        Ok(())
    }

    /// LIST 远端目录。返回条目列表（不含 . 和 ..）。
    pub async fn list(&self, path: &str) -> Result<Vec<ListEntry>, SfcpError> {
        let id = self.next_request_id().await;
        let mut t = self.transport.lock().await;
        t.send_frame(Frame::new(FrameType::List, id, encode_list(path)))
            .await?;
        let mut entries = Vec::new();
        loop {
            let frame = match tokio::time::timeout(self.timeout, t.recv_frame()).await {
                Ok(Ok(Some(f))) => f,
                Ok(Ok(None)) => {
                    return Err(SfcpError::Transport(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "sfcp list: stream closed",
                    )))
                }
                Ok(Err(e)) => return Err(SfcpError::Transport(e)),
                Err(_) => return Err(SfcpError::Timeout(self.timeout)),
            };
            if frame.frame_type == FrameType::Error {
                return Err(error_to_sfcp_error(decode_error(frame.payload)?));
            }
            if frame.frame_type == FrameType::ListDone {
                let _total = decode_list_done(&frame.payload)?;
                return Ok(entries);
            }
            if frame.frame_type == FrameType::ListEntry {
                entries.push(decode_list_entry(frame.payload)?);
                continue;
            }
            return Err(SfcpError::UnexpectedResponse {
                expected: FrameType::ListDone,
                got: frame.frame_type,
            });
        }
    }

    /// STAT 远端路径。
    pub async fn stat(&self, path: &str) -> Result<StatInfo, SfcpError> {
        let id = self.next_request_id().await;
        let mut t = self.transport.lock().await;
        t.send_frame(Frame::new(FrameType::Stat, id, encode_stat(path)))
            .await?;
        let frame = expect_response(&mut t, id, self.timeout, FrameType::StatResp).await?;
        if frame.frame_type == FrameType::Error {
            return Err(error_to_sfcp_error(decode_error(frame.payload)?));
        }
        Ok(decode_stat_resp(frame.payload)?)
    }

    /// 读远端文件到 `sink`（每次写入一段 chunk）。
    /// 返回总字节数与 sha256（增量计算）。
    pub async fn read_file<F>(&self, path: &str, mut sink: F) -> Result<(u64, [u8; 32]), SfcpError>
    where
        F: FnMut(&[u8]) -> Result<(), io::Error>,
    {
        let id = self.next_request_id().await;
        let mut t = self.transport.lock().await;
        t.send_frame(Frame::new(
            FrameType::Read,
            id,
            encode_read_request(path, 0, u32::MAX),
        ))
        .await?;
        let mut hasher = Sha256::new();
        let mut total: u64 = 0;
        loop {
            let frame = match tokio::time::timeout(self.timeout, t.recv_frame()).await {
                Ok(Ok(Some(f))) => f,
                Ok(Ok(None)) => {
                    return Err(SfcpError::Transport(io::Error::new(
                        io::ErrorKind::UnexpectedEof,
                        "sfcp read_file: stream closed",
                    )))
                }
                Ok(Err(e)) => return Err(SfcpError::Transport(e)),
                Err(_) => return Err(SfcpError::Timeout(self.timeout)),
            };
            if frame.frame_type == FrameType::Error {
                return Err(error_to_sfcp_error(decode_error(frame.payload)?));
            }
            if frame.frame_type == FrameType::ReadDone {
                let done_total = decode_read_done(frame.payload)?;
                // 服务器发的 total 与我们累计应当一致（允许有并发 race 时差，取较大者）
                total = total.max(done_total);
                break;
            }
            if frame.frame_type == FrameType::ReadData {
                let (_offset, data) = decode_read_data(frame.payload)?;
                hasher.update(&data);
                total += data.len() as u64;
                sink(&data)?;
                continue;
            }
            return Err(SfcpError::UnexpectedResponse {
                expected: FrameType::ReadData,
                got: frame.frame_type,
            });
        }
        let digest = hasher.finalize();
        Ok((total, digest.into()))
    }

    /// 写本地文件内容到远端路径（一次性发送，无 SHA 校验）。
    /// `data` 是文件全部内容。如果文件较大，会按 CHUNK_SIZE 切片发送。
    pub async fn write_file(&self, path: &str, data: &[u8]) -> Result<u64, SfcpError> {
        self.write_file_with_progress(path, data, |_| true).await
    }

    /// 写文件，带进度回调。回调参数是已发送的字节数（累计）。
    /// 回调返回 `false` 可中止传输（当前实现：忽略返回值，后续版本可加 abort 协议）。
    pub async fn write_file_with_progress<F>(
        &self,
        path: &str,
        data: &[u8],
        mut progress: F,
    ) -> Result<u64, SfcpError>
    where
        F: FnMut(u64) -> bool,
    {
        let id = self.next_request_id().await;
        let mut t = self.transport.lock().await;

        // WRITE_BEGIN
        t.send_frame(Frame::new(
            FrameType::WriteBegin,
            id,
            encode_write_begin(path, data.len() as u64, None),
        ))
        .await?;

        let mut sent: u64 = 0;
        for (offset, chunk) in data.chunks(CHUNK_SIZE).enumerate() {
            let off = (offset * CHUNK_SIZE) as u64;
            t.send_frame(Frame::new(
                FrameType::WriteData,
                id,
                encode_write_data(off, chunk),
            ))
            .await?;
            sent += chunk.len() as u64;
            if !progress(sent) {
                return Err(SfcpError::Handshake("aborted by caller".into()));
            }
        }

        // WRITE_DONE with sha256
        let mut hasher = Sha256::new();
        hasher.update(data);
        let digest = hasher.finalize();
        let mut sha = [0u8; 32];
        sha.copy_from_slice(&digest);
        t.send_frame(Frame::new(
            FrameType::WriteDone,
            id,
            encode_write_done(&sha),
        ))
        .await?;

        // WRITE_OK
        let frame = expect_response(&mut t, id, self.timeout, FrameType::WriteOk).await?;
        if frame.frame_type == FrameType::Error {
            return Err(error_to_sfcp_error(decode_error(frame.payload)?));
        }
        Ok(decode_write_ok(frame.payload)?)
    }

    /// 创建远端目录。
    pub async fn mkdir(&self, path: &str) -> Result<(), SfcpError> {
        self.simple_ok(FrameType::Mkdir, path).await
    }

    /// 删除远端空目录。
    pub async fn rmdir(&self, path: &str) -> Result<(), SfcpError> {
        self.simple_ok(FrameType::Rmdir, path).await
    }

    /// 删除远端文件或非空目录（由服务端决定）。
    pub async fn remove(&self, path: &str) -> Result<(), SfcpError> {
        self.simple_ok(FrameType::Remove, path).await
    }

    /// 重命名 / 移动。
    pub async fn rename(&self, from: &str, to: &str) -> Result<(), SfcpError> {
        let id = self.next_request_id().await;
        let mut t = self.transport.lock().await;
        t.send_frame(Frame::new(
            FrameType::Rename,
            id,
            encode_rename(from, to),
        ))
        .await?;
        let frame = expect_response(&mut t, id, self.timeout, FrameType::Ok).await?;
        if frame.frame_type == FrameType::Error {
            return Err(error_to_sfcp_error(decode_error(frame.payload)?));
        }
        Ok(())
    }

    async fn simple_ok(&self, ty: FrameType, path: &str) -> Result<(), SfcpError> {
        let id = self.next_request_id().await;
        let mut t = self.transport.lock().await;
        t.send_frame(Frame::new(ty, id, encode_simple_path(path)))
            .await?;
        let frame = expect_response(&mut t, id, self.timeout, FrameType::Ok).await?;
        if frame.frame_type == FrameType::Error {
            return Err(error_to_sfcp_error(decode_error(frame.payload)?));
        }
        Ok(())
    }

    /// 关闭 transport。
    pub async fn close(self) -> io::Result<()> {
        let t = self.transport.into_inner();
        t.close().await
    }
}

/// 等一个响应（带 request_id 匹配 + 超时）。
async fn expect_response(
    transport: &mut SfcpTransport,
    expected_id: u32,
    timeout: Duration,
    expected_ty: FrameType,
) -> Result<Frame, SfcpError> {
    let frame = match tokio::time::timeout(timeout, transport.recv_frame()).await {
        Ok(Ok(Some(f))) => f,
        Ok(Ok(None)) => {
            return Err(SfcpError::Transport(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "sfcp: stream closed",
            )));
        }
        Ok(Err(e)) => return Err(SfcpError::Transport(e)),
        Err(_) => return Err(SfcpError::Timeout(timeout)),
    };
    if frame.request_id != expected_id {
        return Err(SfcpError::MissingResponse(expected_id));
    }
    // 允许 ERROR 响应（由调用方处理）；其他类型必须匹配 expected_ty 或 OK/Error
    if frame.frame_type != expected_ty
        && frame.frame_type != FrameType::Error
        && frame.frame_type != FrameType::Ok
    {
        return Err(SfcpError::UnexpectedResponse {
            expected: expected_ty,
            got: frame.frame_type,
        });
    }
    Ok(frame)
}

fn error_to_sfcp_error(e: ErrorPayload) -> SfcpError {
    SfcpError::ErrorFrame {
        code: e.code,
        message: e.message,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunk_iteration_works() {
        let data = vec![0u8; CHUNK_SIZE * 2 + 100];
        let chunks: Vec<&[u8]> = data.chunks(CHUNK_SIZE).collect();
        assert_eq!(chunks.len(), 3);
        assert_eq!(chunks[0].len(), CHUNK_SIZE);
        assert_eq!(chunks[1].len(), CHUNK_SIZE);
        assert_eq!(chunks[2].len(), 100);
    }
}