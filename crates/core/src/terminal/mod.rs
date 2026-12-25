//! 终端抽象：本地 PTY + 远程 SSH shell。
//!
//! - [`grid::Grid`] — 终端网格（字符 + 属性）
//! - [`local::LocalTerminal`] — 本地 PTY 驱动
//! - [`remote::RemoteTerminal`] — SSH 远程 shell 驱动（M4 实现）

pub mod ansi;
pub mod cell;
pub mod driver;
pub mod grid;
pub mod local;
pub mod remote;

#[cfg(windows)]
pub mod conpty;

#[cfg(unix)]
pub mod unix_pty;

pub use driver::{TerminalDriver, TerminalEvent};
pub use grid::Grid;
