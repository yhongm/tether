//! 终端视图（M1+M2 占位）。
//!
//! 真正渲染逻辑放到 M3 — 用 tether-render 的 TextPainter 把 grid 画出来。
//! 现在这个文件只是占位，main 跑通后接 wgpu 渲染。

use std::sync::Arc;

use tether_core::terminal::grid::Grid;

pub struct TerminalView {
    pub grid: Arc<Grid>,
}

impl TerminalView {
    pub fn new(grid: Arc<Grid>) -> Self {
        Self { grid }
    }
}
