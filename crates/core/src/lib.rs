//! Tether core: 业务核心（终端状态机、PTY、SSH）
//!
//! 不依赖任何 UI / 渲染代码，纯业务逻辑。
//! 暴露给 `tether-ui` 的 API 主要是事件流 + 状态查询。

pub mod ai;
pub mod config;
pub mod connection;
pub mod error;
pub mod mermaid;
pub mod session;
pub mod sfcp;
pub mod ssh;
pub mod terminal;
pub mod transfer;
pub mod vault;

pub use error::{Error, Result};
