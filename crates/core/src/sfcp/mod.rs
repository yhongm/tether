//! SFCP（Secure File Copy Protocol）—— Tether 原生文件传输协议。
//!
//! ## 模块
//!
//! - [`frame`]：12 字节定长头 + 变长 payload 的帧编解码 + tokio codec
//! - [`wire`]：各命令 payload 的 wire 格式（字符串/整数/列表条目等）
//! - [`transport`]：基于 `AsyncRead + AsyncWrite` 的传输抽象（适配 SSH channel 或测试 duplex）
//! - [`client`]：客户端状态机（请求 id 分配、req/resp 关联、并发请求、超时）
//! - [`server`]：in-process mock server（用于测试和本地演示）
//!
//! ## 用法
//!
//! ```ignore
//! use tether_core::sfcp::{SfcpClient, SfcpTransport};
//!
//! // transport 可以是 SSH channel 或测试 duplex
//! let mut client = SfcpClient::new(transport);
//! client.handshake().await?;
//! let entries = client.list("/home/user").await?;
//! client.read("/etc/hosts", |offset, data| async move { /* ... */ Ok(()) }).await?;
//! ```

pub mod client;
pub mod frame;
pub mod server;
pub mod transport;
pub mod wire;

pub use frame::{Frame, FrameCodec, FrameFlags, FrameType, HEADER_LEN, MAGIC, MAX_PAYLOAD, VERSION};
pub use transport::SfcpTransport;
pub use client::{SfcpClient, SfcpError};
pub use server::serve;
pub use wire::{
    encode_hello, encode_list, encode_read_request, encode_write_begin,
    err as err_codes, ErrorPayload, ListEntry, RenamePaths, StatInfo, WriteBegin,
};