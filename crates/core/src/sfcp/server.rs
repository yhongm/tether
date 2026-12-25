//! InMemorySfcpServer：在 tokio task 里跑的 mock SFCP 服务端。
//!
//! 用一个本地目录作为 "远端文件系统"，处理 LIST/STAT/READ/WRITE/MKDIR/RMDIR/REMOVE/RENAME。
//! 主要用于单元/集成测试和本地演示（CLI 旗标 `--mock-sfcp` 启动时跑这个）。
//!
//! 路径安全：
//! - 拒绝绝对路径越狱（解析后必须仍在 root 内）
//! - 拒绝 `..` 路径段

use bytes::Bytes;
use sha2::{Digest, Sha256};
use std::io;
use std::path::{Component, Path, PathBuf};
use tokio::sync::Mutex;

use crate::sfcp::frame::{Frame, FrameFlags, FrameType};
use crate::sfcp::transport::SfcpTransport;
use crate::sfcp::wire::{
    decode_read_request, decode_rename, decode_simple_path, decode_write_begin, decode_write_data,
    decode_write_done, encode_list_done, encode_list_entry, encode_read_data, encode_read_done,
    encode_stat_resp, encode_write_ok, ListEntry,
};

fn err_code_for(req_id: u32, code: u32) -> Frame {
    Frame::new_error(req_id, code, code_to_msg(code))
}

fn code_to_msg(code: u32) -> &'static str {
    use crate::sfcp::wire::err;
    match code {
        err::NOT_FOUND => "not found",
        err::PERMISSION_DENIED => "permission denied",
        err::IS_A_DIRECTORY => "is a directory",
        err::NOT_A_DIRECTORY => "not a directory",
        err::ALREADY_EXISTS => "already exists",
        err::INVALID_ARGUMENT => "invalid argument",
        err::IO_ERROR => "io error",
        err::CHECKSUM_MISMATCH => "checksum mismatch",
        err::UNSUPPORTED => "unsupported",
        _ => "error",
    }
}

/// 服务端状态。
struct ServerState {
    /// 根目录。所有路径相对此解析。
    root: PathBuf,
    /// 正在接收的写入状态：`(path, expected_size, hasher, accumulated_bytes)`
    in_progress_writes: Mutex<Vec<InProgressWrite>>,
}

struct InProgressWrite {
    _path: PathBuf,
    expected_size: u64,
    hasher: Sha256,
    written: u64,
    /// 落地文件句柄。MVP 用 buffered std file 同步写（mock server 本地 IO，够用）。
    file: std::fs::File,
}

impl ServerState {
    fn new(root: PathBuf) -> Self {
        Self {
            root,
            in_progress_writes: Mutex::new(Vec::new()),
        }
    }

    /// 把客户端传来的路径解析到 root 内（防止越狱）。
    ///
    /// 路径语义：Unix 风格，以 `/` 开头表示"从 root 开始"；`/` 单独表示 root 本身。
    /// 拒绝 Windows 盘符（`C:\` 等 Prefix）和试图逃出 root 的 `..`。
    fn resolve(&self, path: &str) -> Result<PathBuf, u32> {
        let p = Path::new(path);
        let mut resolved = self.root.clone();
        for comp in p.components() {
            match comp {
                Component::Prefix(_) => {
                    // Windows 盘符：C:\、\\server\share 等
                    return Err(crate::sfcp::wire::err::INVALID_ARGUMENT);
                }
                Component::RootDir => {
                    // Unix 风格前导 `/`：忽略，重新从 root 开始
                    continue;
                }
                Component::ParentDir => {
                    // 允许但仍受 root 约束：pop 一层
                    if !resolved.pop() {
                        return Err(crate::sfcp::wire::err::INVALID_ARGUMENT);
                    }
                    if !resolved.starts_with(&self.root) {
                        return Err(crate::sfcp::wire::err::INVALID_ARGUMENT);
                    }
                }
                Component::CurDir => {}
                Component::Normal(name) => {
                    resolved.push(name);
                }
            }
        }
        if !resolved.starts_with(&self.root) {
            return Err(crate::sfcp::wire::err::INVALID_ARGUMENT);
        }
        Ok(resolved)
    }
}

/// 启动服务端：阻塞地服务一个连接，直到连接关闭或出错。
///
/// `transport` 是服务端侧的 [`SfcpTransport`]（客户端连过来的那一端）。
/// 路径相对 `root` 解析。
pub async fn serve(transport: SfcpTransport, root: PathBuf) -> io::Result<()> {
    let mut framed = transport;
    let state = ServerState::new(root);

    // 收到 HELLO 后回 OK
    framed.server_handshake_ack().await?;

    loop {
        let frame = match framed.recv_frame().await? {
            Some(f) => f,
            None => break,
        };
        if frame.frame_type == FrameType::Close {
            break;
        }
        if frame.frame_type != FrameType::Hello
            && (frame.flags.0 & FrameFlags::RESPONSE.0 != 0)
        {
            // 收到响应帧——服务端不应接收响应
            continue;
        }
        handle_request(&state, &mut framed, frame).await?;
    }
    Ok(())
}

async fn handle_request(
    state: &ServerState,
    framed: &mut SfcpTransport,
    frame: Frame,
) -> io::Result<()> {
    let id = frame.request_id;
    match frame.frame_type {
        FrameType::List => {
            let path = match decode_simple_path(frame.payload) {
                Ok(p) => p,
                Err(e) => {
                    framed.send_frame(err_frame(id, &e.to_string())).await?;
                    return Ok(());
                }
            };
            let resolved = match state.resolve(&path) {
                Ok(p) => p,
                Err(code) => {
                    framed.send_frame(err_code_for(id, code)).await?;
                    return Ok(());
                }
            };
            match tokio::fs::read_dir(&resolved).await {
                Ok(mut rd) => {
                    let mut entries = Vec::new();
                    while let Ok(Some(entry)) = rd.next_entry().await {
                        let name = entry.file_name().to_string_lossy().to_string();
                        let ft = match entry.file_type().await {
                            Ok(t) => t,
                            Err(_) => continue,
                        };
                        let metadata = entry.metadata().await.ok();
                        let size = metadata.as_ref().map(|m| m.len()).unwrap_or(0);
                        let mtime = metadata
                            .as_ref()
                            .and_then(|m| m.modified().ok())
                            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                            .map(|d| d.as_secs() as i64)
                            .unwrap_or(0);
                        entries.push(ListEntry {
                            name,
                            is_dir: ft.is_dir(),
                            size,
                            mtime,
                        });
                    }
                    entries.sort_by(|a, b| match (a.is_dir, b.is_dir) {
                        (true, false) => std::cmp::Ordering::Less,
                        (false, true) => std::cmp::Ordering::Greater,
                        _ => a.name.cmp(&b.name),
                    });
                    let total = entries.len() as u32;
                    for e in entries {
                        framed
                            .send_frame(Frame::new_response(
                                FrameType::ListEntry,
                                id,
                                encode_list_entry(&e.name, e.is_dir, e.size, e.mtime),
                            ))
                            .await?;
                    }
                    framed
                        .send_frame(Frame::new_response(
                            FrameType::ListDone,
                            id,
                            encode_list_done(total),
                        ))
                        .await?;
                }
                Err(_) => {
                    framed
                        .send_frame(err_code_for(id, crate::sfcp::wire::err::NOT_FOUND))
                        .await?;
                }
            }
        }
        FrameType::Stat => {
            let path = match decode_simple_path(frame.payload) {
                Ok(p) => p,
                Err(e) => {
                    framed.send_frame(err_frame(id, &e.to_string())).await?;
                    return Ok(());
                }
            };
            let resolved = match state.resolve(&path) {
                Ok(p) => p,
                Err(code) => {
                    framed.send_frame(err_code_for(id, code)).await?;
                    return Ok(());
                }
            };
            match tokio::fs::metadata(&resolved).await {
                Ok(md) => {
                    let mtime = md
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_secs() as i64)
                        .unwrap_or(0);
                    let info = crate::sfcp::wire::StatInfo {
                        is_dir: md.is_dir(),
                        size: md.len(),
                        mtime,
                        mode: 0, // Windows 上 mode 不准确；MVP 不依赖
                    };
                    framed
                        .send_frame(Frame::new_response(
                            FrameType::StatResp,
                            id,
                            encode_stat_resp(&info),
                        ))
                        .await?;
                }
                Err(_) => {
                    framed
                        .send_frame(err_code_for(id, crate::sfcp::wire::err::NOT_FOUND))
                        .await?;
                }
            }
        }
        FrameType::Read => {
            let (path, offset, len) = match decode_read_request(frame.payload) {
                Ok(t) => t,
                Err(e) => {
                    framed.send_frame(err_frame(id, &e.to_string())).await?;
                    return Ok(());
                }
            };
            let resolved = match state.resolve(&path) {
                Ok(p) => p,
                Err(code) => {
                    framed.send_frame(err_code_for(id, code)).await?;
                    return Ok(());
                }
            };
            // 简化：一次性读全部，分 32 KiB chunk 发出
            let bytes = match tokio::fs::read(&resolved).await {
                Ok(b) => b,
                Err(_) => {
                    framed
                        .send_frame(err_code_for(id, crate::sfcp::wire::err::NOT_FOUND))
                        .await?;
                    return Ok(());
                }
            };
            let total = bytes.len() as u64;
            // 支持范围读：offset..offset+len，len=u32::MAX 表示读到末尾
            let start = (offset as u64).min(total) as usize;
            let end = if len == u32::MAX {
                total as usize
            } else {
                (start + len as usize).min(total as usize)
            };
            let slice = &bytes[start..end];
            const CHUNK: usize = 32 * 1024;
            let mut pos = start as u64;
            for chunk in slice.chunks(CHUNK) {
                framed
                    .send_frame(Frame::new_response(
                        FrameType::ReadData,
                        id,
                        encode_read_data(pos, chunk),
                    ))
                    .await?;
                pos += chunk.len() as u64;
            }
            framed
                .send_frame(Frame::new_response(
                    FrameType::ReadDone,
                    id,
                    encode_read_done(slice.len() as u64),
                ))
                .await?;
        }
        FrameType::WriteBegin => {
            let req = match decode_write_begin(frame.payload) {
                Ok(r) => r,
                Err(e) => {
                    framed.send_frame(err_frame(id, &e.to_string())).await?;
                    return Ok(());
                }
            };
            let resolved = match state.resolve(&req.path) {
                Ok(p) => p,
                Err(code) => {
                    framed.send_frame(err_code_for(id, code)).await?;
                    return Ok(());
                }
            };
            let mut writes = state.in_progress_writes.lock().await;
            // 创建目标文件（截断），父目录缺失则补建
            if let Some(parent) = resolved.parent() {
                let _ = tokio::fs::create_dir_all(parent).await;
            }
            let file = match std::fs::File::create(&resolved) {
                Ok(f) => f,
                Err(_) => {
                    framed
                        .send_frame(err_code_for(id, crate::sfcp::wire::err::IO_ERROR))
                        .await?;
                    return Ok(());
                }
            };
            writes.push(InProgressWrite {
                _path: resolved,
                expected_size: req.total_size,
                hasher: Sha256::new(),
                written: 0,
                file,
            });
            // 不发 WRITE_OK（MVP 简化：客户端直接发 DATA）
            // 静默确认：不发送任何 frame，客户端会直接发 DATA。
        }
        FrameType::WriteData => {
            let (_offset, data) = match decode_write_data(frame.payload) {
                Ok(t) => t,
                Err(e) => {
                    framed.send_frame(err_frame(id, &e.to_string())).await?;
                    return Ok(());
                }
            };
            let mut writes = state.in_progress_writes.lock().await;
            // MVP 单写者：找最近一个 in-progress write
            if let Some(w) = writes.last_mut() {
                w.hasher.update(&data);
                w.written += data.len() as u64;
                use std::io::Write;
                if let Err(_) = w.file.write_all(&data) {
                    framed
                        .send_frame(err_code_for(id, crate::sfcp::wire::err::IO_ERROR))
                        .await?;
                    return Ok(());
                }
            }
        }
        FrameType::WriteDone => {
            let client_sha = match decode_write_done(&frame.payload) {
                Ok(h) => h,
                Err(e) => {
                    framed.send_frame(err_frame(id, &e.to_string())).await?;
                    return Ok(());
                }
            };
            let mut writes = state.in_progress_writes.lock().await;
            let mut w = match writes.pop() {
                Some(w) => w,
                None => {
                    framed
                        .send_frame(err_code_for(id, crate::sfcp::wire::err::PROTOCOL))
                        .await?;
                    return Ok(());
                }
            };
            let server_sha: [u8; 32] = w.hasher.finalize().into();
            if server_sha != client_sha {
                framed
                    .send_frame(err_code_for(id, crate::sfcp::wire::err::CHECKSUM_MISMATCH))
                    .await?;
                return Ok(());
            }
            // 声明大小与实际写入不符视为协议错误
            if w.expected_size != 0 && w.expected_size != w.written {
                framed
                    .send_frame(err_code_for(id, crate::sfcp::wire::err::PROTOCOL))
                    .await?;
                return Ok(());
            }
            // 落地：刷盘，报告真实写入字节数
            use std::io::Write;
            let _ = w.file.flush();
            let bytes_written = w.written;
            let _ = client_sha;
            framed
                .send_frame(Frame::new_response(
                    FrameType::WriteOk,
                    id,
                    encode_write_ok(bytes_written),
                ))
                .await?;
        }
        FrameType::Mkdir => {
            let path = match decode_simple_path(frame.payload) {
                Ok(p) => p,
                Err(e) => {
                    framed.send_frame(err_frame(id, &e.to_string())).await?;
                    return Ok(());
                }
            };
            let resolved = match state.resolve(&path) {
                Ok(p) => p,
                Err(code) => {
                    framed.send_frame(err_code_for(id, code)).await?;
                    return Ok(());
                }
            };
            match tokio::fs::create_dir_all(&resolved).await {
                Ok(()) => {
                    framed
                        .send_frame(Frame::new_response(FrameType::Ok, id, Bytes::new()))
                        .await?;
                }
                Err(_) => {
                    framed
                        .send_frame(err_code_for(id, crate::sfcp::wire::err::IO_ERROR))
                        .await?;
                }
            }
        }
        FrameType::Rmdir => {
            let path = match decode_simple_path(frame.payload) {
                Ok(p) => p,
                Err(e) => {
                    framed.send_frame(err_frame(id, &e.to_string())).await?;
                    return Ok(());
                }
            };
            let resolved = match state.resolve(&path) {
                Ok(p) => p,
                Err(code) => {
                    framed.send_frame(err_code_for(id, code)).await?;
                    return Ok(());
                }
            };
            match tokio::fs::remove_dir(&resolved).await {
                Ok(()) => {
                    framed
                        .send_frame(Frame::new_response(FrameType::Ok, id, Bytes::new()))
                        .await?;
                }
                Err(_) => {
                    framed
                        .send_frame(err_code_for(id, crate::sfcp::wire::err::NOT_FOUND))
                        .await?;
                }
            }
        }
        FrameType::Remove => {
            let path = match decode_simple_path(frame.payload) {
                Ok(p) => p,
                Err(e) => {
                    framed.send_frame(err_frame(id, &e.to_string())).await?;
                    return Ok(());
                }
            };
            let resolved = match state.resolve(&path) {
                Ok(p) => p,
                Err(code) => {
                    framed.send_frame(err_code_for(id, code)).await?;
                    return Ok(());
                }
            };
            // 简化：tokio::fs::remove_file 删文件；目录用 remove_dir_all
            let md = tokio::fs::metadata(&resolved).await;
            let result = match md {
                Ok(m) if m.is_dir() => tokio::fs::remove_dir_all(&resolved).await,
                Ok(_) => tokio::fs::remove_file(&resolved).await,
                Err(_) => Err(io::Error::new(io::ErrorKind::NotFound, "not found")),
            };
            match result {
                Ok(()) => {
                    framed
                        .send_frame(Frame::new_response(FrameType::Ok, id, Bytes::new()))
                        .await?;
                }
                Err(_) => {
                    framed
                        .send_frame(err_code_for(id, crate::sfcp::wire::err::IO_ERROR))
                        .await?;
                }
            }
        }
        FrameType::Rename => {
            let r = match decode_rename(frame.payload) {
                Ok(t) => t,
                Err(e) => {
                    framed.send_frame(err_frame(id, &e.to_string())).await?;
                    return Ok(());
                }
            };
            let from = match state.resolve(&r.from) {
                Ok(p) => p,
                Err(code) => {
                    framed.send_frame(err_code_for(id, code)).await?;
                    return Ok(());
                }
            };
            let to = match state.resolve(&r.to) {
                Ok(p) => p,
                Err(code) => {
                    framed.send_frame(err_code_for(id, code)).await?;
                    return Ok(());
                }
            };
            match tokio::fs::rename(&from, &to).await {
                Ok(()) => {
                    framed
                        .send_frame(Frame::new_response(FrameType::Ok, id, Bytes::new()))
                        .await?;
                }
                Err(_) => {
                    framed
                        .send_frame(err_code_for(id, crate::sfcp::wire::err::IO_ERROR))
                        .await?;
                }
            }
        }
        _ => {
            framed
                .send_frame(err_code_for(id, crate::sfcp::wire::err::UNSUPPORTED))
                .await?;
        }
    }
    Ok(())
}

fn err_frame(req_id: u32, msg: &str) -> Frame {
    Frame::new_error(req_id, crate::sfcp::wire::err::PROTOCOL, msg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sfcp::client::SfcpClient;
    use std::sync::atomic::{AtomicU64, Ordering};
    use tokio::io::duplex;

    /// 唯一临时目录
    fn temp_root() -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let pid = std::process::id();
        let dir = std::env::temp_dir().join(format!("sfcp_server_test_{}_{}", pid, n));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[tokio::test]
    async fn e2e_list_stat_mkdir_remove() {
        let root = temp_root();
        // 预置文件
        std::fs::write(root.join("hello.txt"), b"hi").unwrap();
        std::fs::create_dir(root.join("subdir")).unwrap();

        let (a, b) = duplex(64 * 1024);
        let client_transport = SfcpTransport::from_stream(a);
        let server_transport = SfcpTransport::from_stream(b);

        let root_clone = root.clone();
        let server = tokio::spawn(async move {
            serve(server_transport, root_clone).await.unwrap();
        });

        let client = SfcpClient::new(client_transport);
        client.handshake().await.unwrap();

        // LIST /
        let entries = client.list("/").await.unwrap();
        let names: Vec<String> = entries.into_iter().map(|e| e.name).collect();
        assert!(names.contains(&"hello.txt".to_string()));
        assert!(names.contains(&"subdir".to_string()));

        // STAT hello.txt
        let info = client.stat("/hello.txt").await.unwrap();
        assert!(!info.is_dir);
        assert_eq!(info.size, 2);

        // STAT subdir
        let info = client.stat("/subdir").await.unwrap();
        assert!(info.is_dir);

        // MKDIR /newdir
        client.mkdir("/newdir").await.unwrap();
        assert!(root.join("newdir").is_dir());

        // RMDIR /newdir
        client.rmdir("/newdir").await.unwrap();
        assert!(!root.join("newdir").exists());

        // REMOVE /hello.txt
        client.remove("/hello.txt").await.unwrap();
        assert!(!root.join("hello.txt").exists());

        client.close().await.unwrap();
        server.await.unwrap();
    }

    #[tokio::test]
    async fn e2e_path_escape_blocked() {
        let root = temp_root();
        let (a, b) = duplex(64 * 1024);
        let client_transport = SfcpTransport::from_stream(a);
        let server_transport = SfcpTransport::from_stream(b);

        let root_clone = root.clone();
        let server = tokio::spawn(async move {
            serve(server_transport, root_clone).await.unwrap();
        });

        let client = SfcpClient::new(client_transport);
        client.handshake().await.unwrap();

        // 试图越狱：/../escape
        let result = client.list("/../escape").await;
        assert!(result.is_err(), "应拒绝越狱路径");

        client.close().await.unwrap();
        server.await.unwrap();
    }

    #[tokio::test]
    async fn e2e_rename() {
        let root = temp_root();
        std::fs::write(root.join("a.txt"), b"data").unwrap();
        let (a, b) = duplex(64 * 1024);
        let client_transport = SfcpTransport::from_stream(a);
        let server_transport = SfcpTransport::from_stream(b);

        let root_clone = root.clone();
        let server = tokio::spawn(async move {
            serve(server_transport, root_clone).await.unwrap();
        });

        let client = SfcpClient::new(client_transport);
        client.handshake().await.unwrap();

        client.rename("/a.txt", "/b.txt").await.unwrap();
        assert!(!root.join("a.txt").exists());
        // rename 后 b.txt 应真实存在且内容保留
        let content = std::fs::read(root.join("b.txt")).unwrap();
        assert_eq!(content, b"data");

        client.close().await.unwrap();
        server.await.unwrap();
    }

    #[tokio::test]
    async fn e2e_write_then_read_roundtrip() {
        // 覆盖：write 持久化字节 → read 读回，内容/大小一致
        let root = temp_root();
        let (a, b) = duplex(64 * 1024);
        let client_transport = SfcpTransport::from_stream(a);
        let server_transport = SfcpTransport::from_stream(b);

        let root_clone = root.clone();
        let server = tokio::spawn(async move {
            serve(server_transport, root_clone).await.unwrap();
        });

        let client = SfcpClient::new(client_transport);
        client.handshake().await.unwrap();

        let payload = b"the quick brown fox jumps over the lazy dog";
        let written = client.write_file("/fox.txt", payload).await.unwrap();
        assert_eq!(written, payload.len() as u64);
        // 真实落盘
        assert_eq!(std::fs::read(root.join("fox.txt")).unwrap(), payload);

        // 读回
        let mut sink = Vec::new();
        let (total, _sha) = client
            .read_file("/fox.txt", |chunk| {
                sink.extend_from_slice(chunk);
                Ok(())
            })
            .await
            .unwrap();
        assert_eq!(total, payload.len() as u64);
        assert_eq!(&sink[..], payload);

        client.close().await.unwrap();
        server.await.unwrap();
    }

    #[tokio::test]
    async fn e2e_write_large_file_persists() {
        // 超过单个 chunk（32KiB）的多分片写入
        let root = temp_root();
        let (a, b) = duplex(64 * 1024);
        let client_transport = SfcpTransport::from_stream(a);
        let server_transport = SfcpTransport::from_stream(b);

        let root_clone = root.clone();
        let server = tokio::spawn(async move {
            serve(server_transport, root_clone).await.unwrap();
        });

        let client = SfcpClient::new(client_transport);
        client.handshake().await.unwrap();

        let payload = vec![0xABu8; 32 * 1024 * 3 + 17]; // 3.x chunk
        let written = client.write_file("/big.bin", &payload).await.unwrap();
        assert_eq!(written, payload.len() as u64);
        let on_disk = std::fs::read(root.join("big.bin")).unwrap();
        assert_eq!(on_disk.len(), payload.len());
        assert!(on_disk.iter().all(|&b| b == 0xAB));

        client.close().await.unwrap();
        server.await.unwrap();
    }
}