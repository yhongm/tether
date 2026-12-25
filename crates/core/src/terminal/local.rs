//! 本地 PTY 终端驱动。
//!
//! 负责从 PTY 读取字节流并推进 grid 状态。
//! PTY 创建和 writer 提取由 SessionBuilder 完成。

use std::io::Read;
use std::sync::Arc;

use tokio::sync::mpsc;

use crate::session::WindowWaker;
use crate::terminal::driver::{InputEvent, TerminalDriver, TerminalEvent};
use crate::terminal::grid::Grid;

pub struct LocalDriver {
    grid: Arc<Grid>,
    reader: Box<dyn Read + Send>,
    waker: Arc<dyn WindowWaker>,
}

impl LocalDriver {
    pub fn new(grid: Arc<Grid>, reader: Box<dyn Read + Send>, waker: Arc<dyn WindowWaker>) -> Self {
        Self {
            grid,
            reader,
            waker,
        }
    }
}

#[async_trait::async_trait]
impl TerminalDriver for LocalDriver {
    async fn run(
        self: Box<Self>,
        events: mpsc::UnboundedSender<TerminalEvent>,
    ) -> anyhow::Result<()> {
        let grid = self.grid;
        let mut reader = self.reader;
        let events_clone = events.clone();
        let waker = self.waker;

        // 后台线程读 PTY，推进 grid + 发事件 + 唤醒主循环
        let read_handle = std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) => {
                        tracing::debug!("PTY reader: EOF");
                        break;
                    }
                    Ok(n) => {
                        let responses = grid.advance_and_take_responses(&buf[..n]);
                        if !responses.is_empty() {
                            let _ = events_clone.send(TerminalEvent::Response(responses));
                        }
                        if let Some(title) = grid.take_title() {
                            let _ = events_clone.send(TerminalEvent::TitleChanged(title));
                        }
                        let _ = events_clone.send(TerminalEvent::Dirty);
                        waker.request_redraw();
                    }
                    Err(e) => {
                        tracing::warn!(err = %e, "PTY read error");
                        break;
                    }
                }
            }
            let _ = events.send(TerminalEvent::Closed);
        });

        let _ = read_handle.join();
        Ok(())
    }

    fn write(&self, _input: InputEvent) -> anyhow::Result<()> {
        // 写入由 SessionBuilder 中的 writer 独立处理
        Ok(())
    }
}
