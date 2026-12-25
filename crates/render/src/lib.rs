//! Tether render: wgpu 渲染层。
//!
//! 负责把 core 提供的 Grid 状态画到屏幕。
//! 不处理窗口管理（由 app crate 负责）、不处理 widget 树（由 ui crate 负责）。

pub mod busy_bar;
pub mod color;
pub mod quad;
pub mod text;

pub use busy_bar::{comet_positions, BusyBarRenderer, BusyBarUniform};
pub use color::{Color, Theme};
pub use quad::{Quad, QuadRenderer};
pub use text::TextEngine;
pub use text::{cell_size_for, line_height_for, list_cjk_fonts, list_monospace_fonts};

/// 默认 ASCII 字体族名（按平台选择系统预装等宽字体）。
#[cfg(windows)]
pub const DEFAULT_ASCII_FONT: &str = "Cascadia Mono";
#[cfg(target_os = "macos")]
pub const DEFAULT_ASCII_FONT: &str = "Menlo";
#[cfg(all(unix, not(target_os = "macos")))]
pub const DEFAULT_ASCII_FONT: &str = "DejaVu Sans Mono";

/// 默认 CJK 字体族名（按平台选择系统预装中文字体）。
#[cfg(windows)]
pub const DEFAULT_CJK_FONT: &str = "Microsoft YaHei UI";
#[cfg(target_os = "macos")]
pub const DEFAULT_CJK_FONT: &str = "PingFang SC";
#[cfg(all(unix, not(target_os = "macos")))]
pub const DEFAULT_CJK_FONT: &str = "Noto Sans CJK SC";

/// 计算 overlay dialog 的自适应尺寸 + 居中位置。
///
/// 设计目标：
/// - 窗口大 → dialog 占屏幕 50-60%（大屏不显小）
/// - 窗口小 → dialog 缩到 min 但不裁切内容
/// - 始终水平/垂直居中
///
/// `width_ratio` / `height_ratio` 是 dialog 相对屏幕的比例（0.0-1.0），
/// `min_w` / `min_h` / `max_w` / `max_h` 是 clamp 范围。
pub fn dialog_rect(
    screen_w: f32,
    screen_h: f32,
    width_ratio: f32,
    height_ratio: f32,
    min_w: f32,
    min_h: f32,
    max_w: f32,
    max_h: f32,
) -> (f32, f32, f32, f32) {
    // 留 8% 边距，避免 dialog 顶到屏幕边缘
    let avail_w = screen_w * 0.92;
    let avail_h = screen_h * 0.92;
    let w = (avail_w * width_ratio).clamp(min_w, max_w).min(avail_w);
    let h = (avail_h * height_ratio).clamp(min_h, max_h).min(avail_h);
    let x = (screen_w - w) * 0.5;
    let y = (screen_h - h) * 0.5;
    (x, y, w, h)
}
