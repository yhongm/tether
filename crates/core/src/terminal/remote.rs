//! SSH 远程 shell 驱动。

use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use tokio::sync::mpsc;

use crate::session::WindowWaker;
use crate::ssh::SshChannel;
use crate::terminal::driver::{InputEvent, TerminalDriver, TerminalEvent};
use crate::terminal::grid::{Grid, Size};

/// 发给 RemoteDriver 的命令（从输入转发 task 发出）。
pub enum ChannelCommand {
    Write(Vec<u8>),
    Resize(Size),
}

/// SSH 写操作超时（秒）。防止 window 满或 transport 慢导致永久阻塞。
const WRITE_TIMEOUT: u64 = 5;

/// SSH 远程 shell 驱动。
///
/// 实现 TerminalDriver trait，与 LocalDriver 同构：
/// - run() 从 SSH channel 读取数据 → grid.advance() → 发送事件
/// - 通过 mpsc channel 接收写入命令，避免 read/write 持锁死锁
pub struct RemoteDriver {
    grid: Arc<Grid>,
    channel: SshChannel,
    /// bounded 256：SSH 通道卡住时不再无限堆积。cmd_rx.recv() 在 select! 中即可。
    cmd_rx: mpsc::Receiver<ChannelCommand>,
    waker: Arc<dyn WindowWaker>,
}

impl RemoteDriver {
    pub fn new(
        grid: Arc<Grid>,
        channel: SshChannel,
        cmd_rx: mpsc::Receiver<ChannelCommand>,
        waker: Arc<dyn WindowWaker>,
    ) -> Self {
        Self {
            grid,
            channel,
            cmd_rx,
            waker,
        }
    }
}

#[async_trait::async_trait]
impl TerminalDriver for RemoteDriver {
    async fn run(mut self: Box<Self>, events: mpsc::UnboundedSender<TerminalEvent>) -> Result<()> {
        loop {
            tokio::select! {
                // 从 SSH channel 读取远程输出
                data = self.channel.read() => {
                    match data {
                        Ok(Some(bytes)) => {
                            if !bytes.is_empty() {
                                let responses = self.grid.advance_and_take_responses(&bytes);
                                if !responses.is_empty() {
                                    let _ = events.send(TerminalEvent::Response(responses));
                                }
                                if let Some(title) = self.grid.take_title() {
                                    let _ = events.send(TerminalEvent::TitleChanged(title));
                                }
                                let _ = events.send(TerminalEvent::Dirty);
                                self.waker.request_redraw();
                            }
                        }
                        Ok(None) => {
                            tracing::info!("SSH channel closed");
                            let _ = events.send(TerminalEvent::Closed);
                            break;
                        }
                        Err(e) => {
                            tracing::error!("SSH read error: {}", e);
                            let _ = events.send(TerminalEvent::Closed);
                            break;
                        }
                    }
                }
                // 从输入转发 task 接收写入/resize 命令
                cmd = self.cmd_rx.recv() => {
                    match cmd {
                        Some(ChannelCommand::Write(bytes)) => {
                            // 写操作带超时，防止 SSH window 满或 transport 慢时永久阻塞
                            let result = tokio::time::timeout(
                                Duration::from_secs(WRITE_TIMEOUT),
                                self.channel.write(&bytes),
                            ).await;
                            if result.is_err() {
                                tracing::warn!("SSH write timeout ({}s)", WRITE_TIMEOUT);
                            }
                        }
                        Some(ChannelCommand::Resize(new_size)) => {
                            let result = tokio::time::timeout(
                                Duration::from_secs(WRITE_TIMEOUT),
                                self.channel.resize(new_size),
                            ).await;
                            match result {
                                Ok(Ok(())) => {
                                    self.grid.resize(new_size);
                                }
                                Ok(Err(e)) => {
                                    tracing::warn!("SSH resize error: {}", e);
                                }
                                Err(_) => {
                                    tracing::warn!("SSH resize timeout");
                                }
                            }
                        }
                        None => {
                            // cmd_tx 已关闭，退出
                            break;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn write(&self, _input: InputEvent) -> Result<()> {
        // write 是同步 trait 方法，SSH 通过 mpsc channel 异步完成
        Ok(())
    }
}
