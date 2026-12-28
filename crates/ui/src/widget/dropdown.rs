//! 下拉选择框组件（支持展开列表、滚轮滚动、键盘导航与顶层弹窗独立绘制）。

use tether_render::quad::Quad;
use tether_render::{Color, Theme};

use super::common::{Rect, WidgetFrame, WidgetText};
use super::text_input::WidgetKey;

/// 下拉选择框交互事件。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropdownEvent {
    None,
    /// 状态切换（展开或内部消费）
    Toggled,
    /// 选中项变更
    Changed(usize),
    /// 收起弹窗（点击外部 / Esc / 再次点击标题栏）
    Closed,
}

/// 下拉选择框组件。
#[derive(Clone)]
pub struct Dropdown {
    pub label: String,
    pub options: Vec<String>,
    pub selected: usize,
    pub rect: Rect,
    pub expanded: bool,
    pub scroll_offset: usize,
    pub hover: Option<usize>,
    pub focused: bool,
    pub max_visible_items: usize,
    pub row_height: f32,
    /// 为 `true` 时弹出列表向上展开（避免靠近弹窗底部时被裁切）。
    pub open_upward: bool,
}

impl Dropdown {
    pub fn new(label: &str, options: Vec<String>, rect: Rect) -> Self {
        Self {
            label: label.to_string(),
            options,
            selected: 0,
            rect,
            expanded: false,
            scroll_offset: 0,
            hover: None,
            focused: false,
            max_visible_items: 6,
            row_height: 24.0,
            open_upward: false,
        }
    }

    pub fn selected_value(&self) -> &str {
        self.options
            .get(self.selected)
            .map(|s| s.as_str())
            .unwrap_or("")
    }

    /// 选中指定值；若不在列表中则保留原选项或插入到开头兜底。
    pub fn set_selected_value(&mut self, value: &str) {
        if let Some(idx) = self.options.iter().position(|o| o.eq_ignore_ascii_case(value)) {
            self.selected = idx;
        } else if !value.trim().is_empty() {
            self.options.insert(0, value.trim().to_string());
            self.selected = 0;
        }
        self.ensure_visible(self.selected);
    }

    fn visible_count(&self) -> usize {
        self.options.len().min(self.max_visible_items).max(1)
    }

    pub fn popup_rect(&self) -> Rect {
        let h = self.visible_count() as f32 * self.row_height + 2.0;
        let y = if self.open_upward {
            self.rect.y - h - 2.0
        } else {
            self.rect.y + self.rect.h + 2.0
        };
        Rect::new(self.rect.x, y, self.rect.w, h)
    }

    pub fn close(&mut self) {
        self.expanded = false;
        self.hover = None;
    }

    fn ensure_visible(&mut self, idx: usize) {
        let vis = self.visible_count();
        if idx < self.scroll_offset {
            self.scroll_offset = idx;
        } else if idx >= self.scroll_offset + vis {
            self.scroll_offset = idx + 1 - vis;
        }
        self.clamp_scroll();
    }

    fn clamp_scroll(&mut self) {
        let max_scroll = self.options.len().saturating_sub(self.max_visible_items);
        if self.scroll_offset > max_scroll {
            self.scroll_offset = max_scroll;
        }
    }

    /// 处理鼠标点击。父容器应在 `self.expanded == true` 时优先调用此方法拦截事件。
    pub fn handle_click(&mut self, x: f32, y: f32) -> DropdownEvent {
        if self.expanded {
            let popup = self.popup_rect();
            if popup.contains(x, y) {
                let rel_y = (y - popup.y - 1.0).max(0.0);
                let idx = (rel_y / self.row_height) as usize + self.scroll_offset;
                if idx < self.options.len() {
                    self.selected = idx;
                    self.ensure_visible(idx);
                    self.close();
                    return DropdownEvent::Changed(idx);
                }
                return DropdownEvent::Toggled;
            }
            // 点击标题栏或弹窗外部均收起
            self.close();
            return DropdownEvent::Closed;
        }

        if self.rect.contains(x, y) {
            self.expanded = true;
            self.hover = Some(self.selected);
            self.ensure_visible(self.selected);
            return DropdownEvent::Toggled;
        }
        DropdownEvent::None
    }

    /// 处理鼠标移动，更新弹窗内 hover 高亮。
    pub fn handle_mouse_move(&mut self, x: f32, y: f32) {
        if !self.expanded {
            self.hover = None;
            return;
        }
        let popup = self.popup_rect();
        if popup.contains(x, y) {
            let rel_y = (y - popup.y - 1.0).max(0.0);
            let idx = (rel_y / self.row_height) as usize + self.scroll_offset;
            if idx < self.options.len() {
                self.hover = Some(idx);
            } else {
                self.hover = None;
            }
        } else {
            self.hover = None;
        }
    }

    /// 处理滚轮事件（`delta_y > 0` 向上滚）。
    pub fn handle_scroll(&mut self, delta_y: f32) -> bool {
        if !self.expanded || self.options.len() <= self.max_visible_items {
            return false;
        }
        let step = if delta_y > 0.0 {
            -1isize
        } else if delta_y < 0.0 {
            1isize
        } else {
            0
        };
        if step == 0 {
            return false;
        }
        let next = (self.scroll_offset as isize + step).max(0) as usize;
        self.scroll_offset = next;
        self.clamp_scroll();
        true
    }

    /// 处理键盘按键。
    pub fn handle_key(&mut self, key: WidgetKey) -> DropdownEvent {
        if self.options.is_empty() {
            return DropdownEvent::None;
        }
        if !self.expanded {
            return match key {
                WidgetKey::Enter | WidgetKey::ArrowDown | WidgetKey::ArrowUp => {
                    self.expanded = true;
                    self.hover = Some(self.selected);
                    self.ensure_visible(self.selected);
                    DropdownEvent::Toggled
                }
                _ => DropdownEvent::None,
            };
        }

        match key {
            WidgetKey::Escape => {
                self.close();
                DropdownEvent::Closed
            }
            WidgetKey::Enter => {
                let idx = self.hover.unwrap_or(self.selected).min(self.options.len() - 1);
                self.selected = idx;
                self.ensure_visible(idx);
                self.close();
                DropdownEvent::Changed(idx)
            }
            WidgetKey::ArrowUp => {
                let base = self.hover.unwrap_or(self.selected);
                let next = base.saturating_sub(1);
                self.hover = Some(next);
                self.selected = next;
                self.ensure_visible(next);
                DropdownEvent::Changed(next)
            }
            WidgetKey::ArrowDown => {
                let base = self.hover.unwrap_or(self.selected);
                let next = (base + 1).min(self.options.len() - 1);
                self.hover = Some(next);
                self.selected = next;
                self.ensure_visible(next);
                DropdownEvent::Changed(next)
            }
            WidgetKey::Home => {
                self.hover = Some(0);
                self.selected = 0;
                self.ensure_visible(0);
                DropdownEvent::Changed(0)
            }
            WidgetKey::End => {
                let last = self.options.len() - 1;
                self.hover = Some(last);
                self.selected = last;
                self.ensure_visible(last);
                DropdownEvent::Changed(last)
            }
            _ => DropdownEvent::None,
        }
    }

    /// 渲染收起状态的标签与选择框本体。
    pub fn render_closed(&self, theme: &Theme) -> WidgetFrame {
        let mut quads = Vec::new();
        let mut texts = Vec::new();

        if !self.label.is_empty() {
            texts.push(WidgetText {
                text: self.label.clone(),
                x: self.rect.x,
                y: self.rect.y - 18.0,
                color: theme.section_label,
                bold: false,
                max_width: None,
            });
        }

        let bc = if self.focused || self.expanded {
            theme.tab_highlight
        } else {
            theme.input_border
        };
        if self.focused || self.expanded {
            quads.push(Quad::shadow(
                self.rect.x,
                self.rect.y,
                self.rect.w,
                self.rect.h,
                theme.tab_highlight.with_alpha(0.32),
                6.0,
                5.0,
            ));
        }
        quads.push(Quad::panel(
            self.rect.x,
            self.rect.y,
            self.rect.w,
            self.rect.h,
            theme.input_bg,
            6.0,
            1.0,
            bc,
        ));

        // 当前选中字体名（按可用宽度截断避免溢出）
        let max_chars = ((self.rect.w - 38.0).max(40.0) / 9.2).floor() as usize;
        let display = truncate_end(self.selected_value(), max_chars.max(6));
        texts.push(WidgetText {
            text: display,
            x: self.rect.x + 8.0,
            y: self.rect.y + (self.rect.h - 18.0) * 0.5,
            color: theme.default_fg,
            bold: false,
            max_width: None,
        });

        // 右侧纯几何箭头（▼ / ▲），基线永不偏移
        let ax = (self.rect.x + self.rect.w - 16.0).round();
        let ay = (self.rect.y + self.rect.h * 0.5).round();
        let arrow_color = if self.focused || self.expanded {
            theme.tab_highlight
        } else {
            theme.section_label
        };
        draw_chevron(&mut quads, ax, ay, self.expanded ^ self.open_upward, arrow_color);

        WidgetFrame { quads, texts }
    }

    /// 渲染展开的弹出选项层（父视图应在**所有** sibling 控件之后调用以保证最顶层）。
    pub fn render_popup(&self, theme: &Theme) -> WidgetFrame {
        let mut quads = Vec::new();
        let mut texts = Vec::new();
        if !self.expanded || self.options.is_empty() {
            return WidgetFrame { quads, texts };
        }

        let popup = self.popup_rect();

        // 柔和 SDF 投影 + 圆角弹窗面板
        quads.push(Quad::shadow(
            popup.x,
            popup.y + 4.0,
            popup.w,
            popup.h,
            Color([0.0, 0.0, 0.0, 0.52]),
            8.0,
            14.0,
        ));
        quads.push(Quad::panel(
            popup.x,
            popup.y,
            popup.w,
            popup.h,
            theme.menu_bg.with_alpha(1.0),
            8.0,
            1.0,
            theme.tab_highlight.with_alpha(0.75),
        ));

        let vis = self.visible_count();
        let has_scrollbar = self.options.len() > self.max_visible_items;
        let text_pad_r = if has_scrollbar { 18.0 } else { 10.0 };
        let max_chars = ((popup.w - text_pad_r - 12.0).max(40.0) / 9.2).floor() as usize;

        for i in 0..vis {
            let idx = i + self.scroll_offset;
            if idx >= self.options.len() {
                break;
            }
            let ry = popup.y + 1.0 + i as f32 * self.row_height;
            let is_selected = idx == self.selected;
            let is_hovered = self.hover == Some(idx);

            if is_hovered || is_selected {
                quads.push(Quad::rounded(
                    popup.x + 4.0,
                    ry + 1.0,
                    (popup.w - 8.0).max(0.0),
                    (self.row_height - 2.0).max(0.0),
                    if is_hovered {
                        theme.menu_hover
                    } else {
                        theme.tab_active
                    },
                    5.0,
                ));
            }
            if is_selected {
                quads.push(Quad::rounded(
                    popup.x + 6.0,
                    ry + 5.0,
                    3.0,
                    (self.row_height - 10.0).max(4.0),
                    theme.tab_highlight,
                    1.5,
                ));
            }

            texts.push(WidgetText {
                text: truncate_end(&self.options[idx], max_chars.max(6)),
                x: popup.x + 10.0,
                y: ry + 3.0,
                color: if is_selected || is_hovered {
                    theme.tab_text_active
                } else {
                    theme.default_fg
                },
                bold: is_selected,
                max_width: None,
            });
        }

        // 简易滚动条
        if has_scrollbar {
            let track_x = popup.x + popup.w - 7.0;
            let track_y = popup.y + 4.0;
            let track_h = (popup.h - 8.0).max(12.0);
            quads.push(Quad::rounded(track_x, track_y, 4.0, track_h, theme.tab_bg, 2.0));
            let thumb_h =
                (track_h * (self.max_visible_items as f32 / self.options.len() as f32)).max(16.0);
            let max_scroll = (self.options.len() - self.max_visible_items) as f32;
            let frac = if max_scroll > 0.0 {
                self.scroll_offset as f32 / max_scroll
            } else {
                0.0
            };
            let thumb_y = track_y + (track_h - thumb_h) * frac;
            quads.push(Quad::rounded(
                track_x,
                thumb_y,
                4.0,
                thumb_h,
                theme.tab_highlight,
                2.0,
            ));
        }

        WidgetFrame { quads, texts }
    }
}

fn draw_chevron(quads: &mut Vec<Quad>, cx: f32, cy: f32, up: bool, color: Color) {
    // 4 行阶梯像素三角，居中于 (cx, cy)
    let dir = if up { -1.0 } else { 1.0 };
    for row in 0..4 {
        let half = (3 - row) as f32;
        let w = half * 2.0 + 1.0;
        let y = cy + (row as f32 - 1.5) * dir;
        quads.push(Quad::rect(cx - half, y.round(), w, 1.5, color));
    }
}

fn truncate_end(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    let keep = max_chars.saturating_sub(3);
    let mut out: String = s.chars().take(keep).collect();
    out.push_str("...");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_dropdown() -> Dropdown {
        let opts = (0..10).map(|i| format!("Font {i}")).collect();
        Dropdown::new("Font", opts, Rect::new(10.0, 40.0, 200.0, 28.0))
    }

    #[test]
    fn dropdown_open_select_and_outside_click_close() {
        let mut dd = sample_dropdown();
        assert!(!dd.expanded);
        assert_eq!(dd.handle_click(50.0, 50.0), DropdownEvent::Toggled);
        assert!(dd.expanded);

        // 点击第 2 项（索引 1）
        let popup = dd.popup_rect();
        let ev = dd.handle_click(popup.x + 20.0, popup.y + 1.0 + 24.0 + 10.0);
        assert_eq!(ev, DropdownEvent::Changed(1));
        assert!(!dd.expanded);
        assert_eq!(dd.selected_value(), "Font 1");

        // 再次展开并点击外部
        dd.handle_click(50.0, 50.0);
        assert!(dd.expanded);
        assert_eq!(dd.handle_click(500.0, 500.0), DropdownEvent::Closed);
        assert!(!dd.expanded);
    }

    #[test]
    fn dropdown_keyboard_and_scroll_clamping() {
        let mut dd = sample_dropdown();
        dd.handle_key(WidgetKey::Enter);
        assert!(dd.expanded);
        dd.handle_key(WidgetKey::ArrowDown);
        assert_eq!(dd.selected, 1);
        dd.handle_key(WidgetKey::End);
        assert_eq!(dd.selected, 9);
        assert_eq!(dd.scroll_offset, 4); // 10 - 6

        dd.handle_scroll(-10.0);
        assert_eq!(dd.scroll_offset, 4);
        dd.handle_scroll(1.0);
        assert_eq!(dd.scroll_offset, 3);
        dd.handle_key(WidgetKey::Escape);
        assert!(!dd.expanded);
    }
}
