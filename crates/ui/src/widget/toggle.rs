//! 开关切换组件。

use tether_render::quad::Quad;
use tether_render::{Color, Theme};

use super::common::{Rect, WidgetFrame, WidgetText};

/// 开关切换。
pub struct Toggle {
    pub label: String,
    pub value: bool,
    pub rect: Rect,
}

impl Toggle {
    pub fn new(label: &str, value: bool, rect: Rect) -> Self {
        Self {
            label: label.to_string(),
            value,
            rect,
        }
    }

    /// 处理鼠标点击。返回是否被点击（值已切换）。
    pub fn handle_click(&mut self, x: f32, y: f32) -> bool {
        if self.rect.contains(x, y) {
            self.value = !self.value;
            true
        } else {
            false
        }
    }

    /// 渲染开关。
    pub fn render(&self, theme: &Theme) -> WidgetFrame {
        let mut quads = Vec::new();
        let mut texts = Vec::new();

        // 标签
        texts.push(WidgetText {
            text: self.label.clone(),
            x: self.rect.x,
            y: self.rect.y + 3.0,
            color: theme.default_fg,
            bold: false,
            max_width: None,
        });

        // 开关轨道（确保不覆盖左侧标签文字）
        let label_w: f32 = self
            .label
            .chars()
            .map(|c| if c.is_ascii() { 9.8 } else { 16.0 })
            .sum();
        let track_w = 40.0;
        let track_h = 22.0;
        let min_track_x = self.rect.x + label_w + 14.0;
        let track_x = (self.rect.x + self.rect.w - track_w - 2.0).max(min_track_x);
        let track_y = self.rect.y + 2.0;
        let track_color = if self.value {
            theme.btn_primary
        } else {
            theme.btn_secondary
        };
        let border_color = if self.value {
            theme.tab_highlight
        } else {
            theme.input_border
        };
        // 胶囊开关轨道（radius = track_h / 2）
        quads.push(Quad::panel(
            track_x,
            track_y,
            track_w,
            track_h,
            track_color,
            track_h * 0.5,
            1.0,
            border_color,
        ));

        // 圆形滑块 + 柔和微阴影
        let knob_size = 16.0;
        let knob_x = if self.value {
            track_x + track_w - knob_size - 3.0
        } else {
            track_x + 3.0
        };
        let knob_y = track_y + (track_h - knob_size) / 2.0;
        quads.push(Quad::shadow(
            knob_x,
            knob_y + 1.0,
            knob_size,
            knob_size,
            Color([0.0, 0.0, 0.0, 0.35]),
            knob_size * 0.5,
            3.0,
        ));
        quads.push(Quad::rounded(
            knob_x,
            knob_y,
            knob_size,
            knob_size,
            Color::WHITE,
            knob_size * 0.5,
        ));

        WidgetFrame { quads, texts }
    }
}
