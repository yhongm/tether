//! 可选择列表组件。

use tether_render::quad::Quad;
use tether_render::Theme;

use super::common::{Rect, WidgetFrame, WidgetText};

/// 可选择列表。
pub struct List {
    pub items: Vec<String>,
    pub selected: Option<usize>,
    pub rect: Rect,
    pub row_height: f32,
    pub scroll_offset: usize,
}

impl List {
    pub fn new(items: Vec<String>, rect: Rect) -> Self {
        Self {
            items,
            selected: None,
            rect,
            row_height: 24.0,
            scroll_offset: 0,
        }
    }

    /// 替换条目列表（文件选择器切换目录时用）。重置选中为 0。
    pub fn set_items(&mut self, items: Vec<String>) {
        self.items = items;
        self.selected = if self.items.is_empty() { None } else { Some(0) };
        self.scroll_offset = 0;
    }

    /// 处理鼠标点击。返回选中的索引。
    pub fn handle_click(&mut self, x: f32, y: f32) -> Option<usize> {
        if !self.rect.contains(x, y) {
            return None;
        }
        let rel_y = y - self.rect.y;
        let idx = (rel_y / self.row_height) as usize + self.scroll_offset;
        if idx < self.items.len() {
            self.selected = Some(idx);
            Some(idx)
        } else {
            None
        }
    }

    /// 处理键盘上下键。
    pub fn handle_key(&mut self, key: super::text_input::WidgetKey) -> bool {
        match key {
            super::text_input::WidgetKey::ArrowUp => self.handle_arrow(true),
            super::text_input::WidgetKey::ArrowDown => self.handle_arrow(false),
            super::text_input::WidgetKey::ArrowLeft | super::text_input::WidgetKey::ArrowRight => {
                false
            }
            super::text_input::WidgetKey::Home => {
                self.selected = Some(0);
                self.ensure_visible();
                true
            }
            super::text_input::WidgetKey::End => {
                self.selected = Some(self.items.len().saturating_sub(1));
                self.ensure_visible();
                true
            }
            _ => false,
        }
    }

    /// 处理上/下方向键。
    pub fn handle_arrow(&mut self, up: bool) -> bool {
        if up {
            self.selected = Some(match self.selected {
                Some(i) if i > 0 => i - 1,
                _ => 0,
            });
        } else {
            self.selected = Some(match self.selected {
                Some(i) if i + 1 < self.items.len() => i + 1,
                _ => self.items.len().saturating_sub(1),
            });
        }
        self.ensure_visible();
        true
    }

    fn ensure_visible(&mut self) {
        if let Some(sel) = self.selected {
            let visible_count = (self.rect.h / self.row_height) as usize;
            if sel < self.scroll_offset {
                self.scroll_offset = sel;
            } else if sel >= self.scroll_offset + visible_count {
                self.scroll_offset = sel - visible_count + 1;
            }
        }
    }

    /// 渲染列表。
    pub fn render(&self, theme: &Theme) -> WidgetFrame {
        let mut quads = Vec::new();
        let mut texts = Vec::new();

        // 现代圆角列表卡片（单次 SDF draw call）
        quads.push(Quad::panel(
            self.rect.x,
            self.rect.y,
            self.rect.w,
            self.rect.h,
            theme.input_bg,
            8.0,
            1.0,
            theme.input_border,
        ));

        let visible_count = (self.rect.h / self.row_height) as usize;
        for i in 0..visible_count {
            let idx = i + self.scroll_offset;
            if idx >= self.items.len() {
                break;
            }
            let y = self.rect.y + i as f32 * self.row_height;

            // 选中行圆角高亮胶囊 + 左侧圆角 accent 指示条
            if self.selected == Some(idx) {
                quads.push(Quad::rounded(
                    self.rect.x + 3.0,
                    y + 2.0,
                    (self.rect.w - 6.0).max(0.0),
                    (self.row_height - 4.0).max(0.0),
                    theme.menu_hover,
                    5.0,
                ));
                quads.push(Quad::rounded(
                    self.rect.x + 5.0,
                    y + 5.0,
                    3.0,
                    (self.row_height - 10.0).max(4.0),
                    theme.tab_highlight,
                    1.5,
                ));
            }

            texts.push(WidgetText {
                text: self.items[idx].clone(),
                x: self.rect.x + 14.0,
                y: y + 3.0,
                color: if self.selected == Some(idx) {
                    theme.tab_text_active
                } else {
                    theme.default_fg
                },
                bold: self.selected == Some(idx),
                max_width: None,
            });
        }

        WidgetFrame { quads, texts }
    }
}
