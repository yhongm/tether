//! 终端驱动器抽象。
//!
//! 两种实现：
//! - [`local::LocalDriver`] — 本地 PTY（M1+M2 实现）
//! - [`remote::RemoteDriver`] — SSH 远程 shell（M4 实现）
//!
//! 驱动器负责：把外部字节流喂进 grid，处理用户输入，发送状态变更事件。

use tokio::sync::mpsc;

use crate::terminal::grid::Size;

/// 驱动 -> UI 的事件。
#[derive(Debug, Clone)]
pub enum TerminalEvent {
    /// grid 状态变化（PTY/SSH 流新数据到了）
    Dirty,
    /// 标题变更
    TitleChanged(String),
    /// 终端尺寸变更
    Resized(Size),
    /// 进程退出（本地 shell 退出 / SSH 断开）
    Closed,
    /// 终端需要发送响应数据到 PTY（如 DSR 光标位置报告）
    Response(Vec<u8>),
}

/// UI -> 驱动的输入。
#[derive(Debug, Clone)]
pub enum InputEvent {
    /// 键盘输入
    Key(KeyEvent),
    /// 原始字节直接写入 PTY（escape 序列等）
    Data(Vec<u8>),
    /// 调整终端大小
    Resize(Size),
    /// 主动关闭
    Close,
}

#[derive(Debug, Clone, Copy)]
pub struct KeyEvent {
    pub code: u32,     // 简化：先用 raw key code，M3 换 KeyCode enum
    pub modifiers: u8, // bit 0: ctrl, bit 1: alt, bit 2: shift
}

/// 驱动器 trait。
#[async_trait::async_trait]
pub trait TerminalDriver: Send {
    /// 启动驱动器（开 PTY / 连 SSH），并把事件发送到 channel。
    async fn run(
        self: Box<Self>,
        events: mpsc::UnboundedSender<TerminalEvent>,
    ) -> anyhow::Result<()>;

    /// 写入用户输入。
    fn write(&self, input: InputEvent) -> anyhow::Result<()>;
}
