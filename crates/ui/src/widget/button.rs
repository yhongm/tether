//! 按钮组件。

use tether_render::quad::Quad;
use tether_render::{Color, Theme};

use super::common::{Rect, WidgetFrame, WidgetText};

/// 按钮。
pub struct Button {
    pub label: String,
    pub rect: Rect,
    pub hovered: bool,
    pub pressed: bool,
    pub enabled: bool,
    /// true = 主按钮（Apply/Connect），用 accent 色填充；
    /// false = 次按钮（Cancel），用 secondary 色填充。
    pub primary: bool,
}

impl Button {
    pub fn new(label: &str, rect: Rect) -> Self {
        Self {
            label: label.to_string(),
            rect,
            hovered: false,
            pressed: false,
            enabled: true,
            primary: false,
        }
    }

    pub fn primary(mut self) -> Self {
        self.primary = true;
        self
    }

    /// 处理鼠标点击。返回是否被点击。
    pub fn handle_click(&mut self, x: f32, y: f32) -> bool {
        self.enabled && self.rect.contains(x, y)
    }

    /// 更新鼠标位置（用于 hover 效果）。
    pub fn handle_mouse_move(&mut self, x: f32, y: f32) {
        self.hovered = self.rect.contains(x, y);
    }

    /// 渲染按钮。
    pub fn render(&self, theme: &Theme) -> WidgetFrame {
        let mut quads = Vec::new();
        let mut texts = Vec::new();

        let (bg, text_color) = if !self.enabled {
            (
                Color([0.25, 0.25, 0.27, 1.0]),
                Color([0.45, 0.45, 0.48, 1.0]),
            )
        } else if self.pressed {
            if self.primary {
                (theme.btn_primary, Color::WHITE)
            } else {
                (theme.btn_secondary_hover, theme.tab_text_active)
            }
        } else if self.hovered {
            if self.primary {
                (theme.btn_primary_hover, Color::WHITE)
            } else {
                (theme.btn_secondary_hover, theme.tab_text_active)
            }
        } else {
            if self.primary {
                (theme.btn_primary, Color::WHITE)
            } else {
                (theme.btn_secondary, theme.tab_text)
            }
        };

        // 现代圆角按钮（单次 SDF draw call 完成圆角填充 + 1px 抗锯齿描边）
        let border_color = if !self.enabled {
            theme.input_border
        } else if self.primary {
            Color([
                (bg.0[0] + 0.14).min(1.0),
                (bg.0[1] + 0.14).min(1.0),
                (bg.0[2] + 0.14).min(1.0),
                0.7,
            ])
        } else if self.hovered {
            theme.tab_highlight.with_alpha(0.65)
        } else {
            theme.input_border
        };
        if self.enabled && self.primary && self.hovered {
            quads.push(Quad::shadow(
                self.rect.x,
                self.rect.y + 1.0,
                self.rect.w,
                self.rect.h,
                theme.btn_primary.with_alpha(0.42),
                6.0,
                8.0,
            ));
        }
        quads.push(Quad::panel(
            self.rect.x,
            self.rect.y,
            self.rect.w,
            self.rect.h,
            bg,
            6.0,
            1.0,
            border_color,
        ));

        // 文字居中（对齐 18px 默认等宽字体字宽：ASCII ≈ 10.8px、宽字符 ≈ 18px）
        let approx_w: f32 = self
            .label
            .chars()
            .map(|c| if c.is_ascii() { 10.8 } else { 18.0 })
            .sum();
        let text_x = self.rect.x + (self.rect.w - approx_w) / 2.0;
        texts.push(WidgetText {
            text: self.label.clone(),
            x: text_x.max(self.rect.x + 6.0),
            y: self.rect.y + (self.rect.h - 20.0) / 2.0,
            color: text_color,
            bold: true,
            max_width: None,
        });

        WidgetFrame { quads, texts }
    }
}
