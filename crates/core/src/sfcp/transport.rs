//! SFCP 传输层。
//!
//! 把 [`SshChannel`](crate::ssh::SshChannel) 或任何 `AsyncRead + AsyncWrite` 字节流
//! 适配为 SFCP 帧流。客户端/服务端都通过 [`SfcpTransport`] 直接 send/recv 帧。
//!
//! 生产路径（SSH）：`SfcpTransport::new` 内部 spawn 一个 pump task，
//! 把 russh `Channel<Msg>` 的 read/write 桥接到一对 `tokio::io::DuplexStream`，
//! 然后用 duplex 作为帧流。
//!
//! 测试路径：`SfcpTransport::from_stream(duplex)` 直接拿 duplex 字节流。

use bytes::Bytes;
use futures::{SinkExt, StreamExt};
use russh::client::Msg;
use russh::Channel;
use std::io;
use std::sync::Arc;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio_util::codec::Framed;

use crate::sfcp::frame::{Frame, FrameCodec};
use crate::sfcp::wire::encode_hello;
use crate::ssh::SshClient;

/// 异步读写字节流 trait（async trait object 友好的组合）。
pub trait AsyncByteStream: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> AsyncByteStream for T {}

/// SFCP 传输。
///
/// 既可以作为客户端（驱动协议请求），也可以作为服务端（接受请求并响应）。
pub struct SfcpTransport {
    framed: Framed<Box<dyn AsyncByteStream>, FrameCodec>,
    /// 共享 keepalive（生产 = Arc<SshClient>，测试 = None）。
    _keepalive: Option<Arc<SshClient>>,
}

impl SfcpTransport {
    /// 从 russh Channel 构造 transport（生产用）。
    ///
    /// 内部 spawn 一个 pump task，把 Channel<Msg> 的字节流桥接到 SfcpTransport。
    pub fn new(channel: Channel<Msg>, keepalive: Arc<SshClient>) -> Self {
        // 64 KiB 缓冲足以应付 SFCP 帧（最大 64 MiB payload 一般不会一次出现，
        // 但单帧 buffer 受 FrameCodec 限制由 BytesMut 自动管理）。
        const BUF: usize = 64 * 1024;
        let (sfcp_side, ssh_side) = tokio::io::duplex(BUF);
        tokio::spawn(pump_ssh_to_sfcp(channel, ssh_side));
        Self {
            framed: Framed::new(Box::new(sfcp_side), FrameCodec),
            _keepalive: Some(keepalive),
        }
    }

    /// 从内存字节流构造（测试用）。
    pub fn from_stream<S>(stream: S) -> Self
    where
        S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
    {
        Self {
            framed: Framed::new(Box::new(stream), FrameCodec),
            _keepalive: None,
        }
    }

    /// 客户端握手：发 HELLO 并等 OK（response）。
    pub async fn client_handshake(&mut self, capabilities: u32) -> io::Result<()> {
        use crate::sfcp::frame::FrameType;
        tracing::info!("sfcp: sending HELLO");
        let hello = Frame::new(FrameType::Hello, 0, encode_hello(capabilities));
        self.framed.send(hello).await?;
        tracing::info!("sfcp: HELLO sent, waiting for OK");
        match self.framed.next().await {
            Some(Ok(frame)) => {
                tracing::info!("sfcp: received frame {:?}", frame.frame_type);
                if frame.frame_type != FrameType::Ok {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("sfcp handshake: expected OK, got {:?}", frame.frame_type),
                    ));
                }
                if !frame.flags.is_response() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "sfcp handshake: OK must have response flag",
                    ));
                }
                Ok(())
            }
            Some(Err(e)) => Err(e),
            None => {
                tracing::warn!("sfcp: stream closed during handshake (no server response?)");
                Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "sfcp handshake: stream closed",
                ))
            }
        }
    }

    /// 服务端握手响应：收到 HELLO 时回 OK。
    pub async fn server_handshake_ack(&mut self) -> io::Result<()> {
        use crate::sfcp::frame::{FrameFlags, FrameType};
        match self.framed.next().await {
            Some(Ok(frame)) => {
                if frame.frame_type != FrameType::Hello {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("sfcp server_handshake: expected HELLO, got {:?}", frame.frame_type),
                    ));
                }
                let ok = Frame {
                    frame_type: FrameType::Ok,
                    flags: FrameFlags::RESPONSE,
                    request_id: frame.request_id,
                    payload: Bytes::new(),
                };
                self.framed.send(ok).await
            }
            Some(Err(e)) => Err(e),
            None => Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "sfcp server_handshake: stream closed",
            )),
        }
    }

    /// 发送一帧。
    pub async fn send_frame(&mut self, frame: Frame) -> io::Result<()> {
        self.framed.send(frame).await
    }

    /// 接收一帧。
    pub async fn recv_frame(&mut self) -> io::Result<Option<Frame>> {
        match self.framed.next().await {
            Some(Ok(f)) => Ok(Some(f)),
            Some(Err(e)) => Err(e),
            None => Ok(None),
        }
    }

    /// 关闭 transport。
    pub async fn close(mut self) -> io::Result<()> {
        use crate::sfcp::frame::FrameType;
        let _ = self
            .framed
            .send(Frame::new(FrameType::Close, 0, Bytes::new()))
            .await;
        let _ = self.framed.get_mut().shutdown().await;
        Ok(())
    }
}

/// 后台 pump：单 task 用 select! 多路复用 russh Channel 和 duplex。
///
/// - channel.wait() → duplex_write
/// - duplex_read → channel.data()
///
/// 整个 task 独占 `channel`，避免分 task 时 channel 不可 clone 的问题。
async fn pump_ssh_to_sfcp(mut channel: Channel<Msg>, duplex: tokio::io::DuplexStream) {
    use russh::ChannelMsg;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let (mut duplex_read, mut duplex_write) = tokio::io::split(duplex);
    let mut read_buf = [0u8; 8192];

    loop {
        tokio::select! {
            // channel → duplex_write
            msg = channel.wait() => {
                match msg {
                    Some(ChannelMsg::Data { data }) => {
                        if duplex_write.write_all(&data).await.is_err() {
                            break;
                        }
                        let _ = duplex_write.flush().await;
                    }
                    Some(ChannelMsg::Eof) | Some(ChannelMsg::Close) | None => break,
                    _ => continue,
                }
            }
            // duplex_read → channel.data
            read = duplex_read.read(&mut read_buf) => {
                match read {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if channel.data(&read_buf[..n]).await.is_err() {
                            break;
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sfcp::frame::FrameType;
    use tokio::io::duplex;

    #[tokio::test]
    async fn duplex_send_recv_one_frame() {
        let (a, b) = duplex(64 * 1024);
        let mut t1 = SfcpTransport::from_stream(a);
        let mut t2 = SfcpTransport::from_stream(b);

        t1.send_frame(Frame::new(FrameType::Hello, 1, Bytes::from_static(b"hi")))
            .await
            .unwrap();
        let received = t2.recv_frame().await.unwrap().unwrap();
        assert_eq!(received.frame_type, FrameType::Hello);
        assert_eq!(received.request_id, 1);
        assert_eq!(&received.payload[..], b"hi");
    }

    #[tokio::test]
    async fn handshake_client_server() {
        let (a, b) = duplex(64 * 1024);
        let mut client = SfcpTransport::from_stream(a);
        let mut server = SfcpTransport::from_stream(b);

        let server_task = tokio::spawn(async move { server.server_handshake_ack().await });
        client.client_handshake(0).await.unwrap();
        server_task.await.unwrap().unwrap();
    }
}