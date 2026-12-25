//! 单行文本输入框。

use tether_render::quad::Quad;
use tether_render::Theme;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::common::{Rect, WidgetFrame, WidgetText};

/// Widget 可识别的特殊键。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WidgetKey {
    Backspace,
    Delete,
    Home,
    End,
    ArrowLeft,
    ArrowRight,
    ArrowUp,
    ArrowDown,
    PageUp,
    PageDown,
    Tab,
    Enter,
    Escape,
}

/// 单行文本输入框。
///
/// 光标位置用两个独立字段表示：
/// - `cursor_pos`: byte offset（用于 `String::insert` / `drain`）
/// - `cell_pos`:   cell offset（用于 `render` 光标 x 计算，render 公式 `cell_w * cell_pos`）
///
/// CJK 字符（中文/日文/韩文）1 char = 3 bytes = 2 cells，混排时两个字段会差很多。
/// 所有编辑方法（`handle_char` / `handle_key`）必须同步更新两个字段。
#[derive(Clone)]
pub struct TextInput {
    pub value: String,
    pub placeholder: String,
    /// Byte offset：光标在 `value` 的字节索引。
    pub cursor_pos: usize,
    /// Cell offset：光标在显示宽度的 cell 索引（半角=1，全角=2）。
    /// 与 `cursor_pos` 同步更新。`render` 用此字段算光标 x。
    pub cell_pos: usize,
    /// 水平滚动（按 cell 算）。`ensure_visible` 调整。
    pub scroll_offset_cells: usize,
    /// 上次 render 时的 `cell_w`，缓存供 `handle_click` 反算点击位置。
    /// 退化保护：未渲染过时用 `cell_size_for(16.0).0 = 9.6`。
    pub last_cell_w: f32,
    pub focused: bool,
    pub rect: Rect,
    pub label: String,
    pub password: bool,
}

impl TextInput {
    pub fn new(label: &str, placeholder: &str, rect: Rect) -> Self {
        Self {
            value: String::new(),
            placeholder: placeholder.to_string(),
            cursor_pos: 0,
            cell_pos: 0,
            scroll_offset_cells: 0,
            // 退化保护：未渲染过时点击也能算 cell 位置
            last_cell_w: tether_render::cell_size_for(16.0).0,
            focused: false,
            rect,
            label: label.to_string(),
            password: false,
        }
    }

    pub fn with_password(mut self, password: bool) -> Self {
        self.password = password;
        self
    }

    pub fn with_value(mut self, value: &str) -> Self {
        self.value = value.to_string();
        self.cursor_pos = value.len();
        self.cell_pos = Self::display_width_of(value);
        self.scroll_offset_cells = 0;
        self
    }

    pub fn set_value(&mut self, value: &str) {
        self.value = value.to_string();
        self.cursor_pos = value.len();
        self.cell_pos = Self::display_width_of(value);
        self.scroll_offset_cells = 0;
    }

    /// 字符串显示宽度（cell 数）。CJK 字符 2 cells，ASCII 1 cell。
    fn display_width_of(s: &str) -> usize {
        s.width()
    }

    /// Byte offset → Cell offset（O(n)，单行输入框足够快）。
    pub fn cell_pos_for_byte(&self, byte_pos: usize) -> usize {
        let end = byte_pos.min(self.value.len());
        self.value[..end]
            .chars()
            .map(|c| UnicodeWidthChar::width(c).unwrap_or(1))
            .sum()
    }

    /// Cell offset → Byte offset。`handle_click` 反推用。
    /// cell_pos 是"光标前已消耗的 cell 数"：
    /// - cell_pos=0 → 字符串开头（byte 0）
    /// - cell_pos=k → 跳过前 k 个 cell
    /// CJK 占 2 cell，其内部 cell 都映射到 CJK char 的 byte 起点。
    pub fn byte_pos_for_cell(&self, cell_pos: usize) -> usize {
        let mut acc = 0;
        for (i, c) in self.value.char_indices() {
            let w = UnicodeWidthChar::width(c).unwrap_or(1);
            if cell_pos <= acc {
                return i;
            }
            if cell_pos < acc + w {
                return i;
            }
            acc += w;
            if cell_pos == acc {
                return i + c.len_utf8();
            }
        }
        self.value.len()
    }

    /// 给定 x 像素（已减去 rect.x + padding），返回最接近的 cell index。
    /// `acc + w*0.5 > x_local` → 命中字符左半 → 放在字符前。
    /// `acc + w   > x_local` → 命中字符右半 → 放在字符后。
    pub fn cell_pos_at_pixel(&self, x_local: f32, cell_w: f32) -> usize {
        let mut acc = 0.0_f32;
        let mut last_cell = 0;
        for c in self.value.chars() {
            let w = UnicodeWidthChar::width(c).unwrap_or(1) as f32 * cell_w;
            if acc + w * 0.5 > x_local {
                return last_cell;
            }
            acc += w;
            last_cell += UnicodeWidthChar::width(c).unwrap_or(1);
            if acc > x_local {
                return last_cell;
            }
        }
        last_cell
    }

    /// 调整水平滚动，使 cursor 可见。`visible_cells` 通常是 `((rect.w - 8) / cell_w)`。
    /// 由 view 层在 `apply_focus` / `set_value` / `handle_char` 之后调用。
    pub fn ensure_visible(&mut self, visible_cells: usize) {
        if visible_cells == 0 {
            return;
        }
        if self.cell_pos < self.scroll_offset_cells {
            self.scroll_offset_cells = self.cell_pos;
        } else if self.cell_pos >= self.scroll_offset_cells + visible_cells {
            self.scroll_offset_cells = self.cell_pos + 1 - visible_cells;
        }
    }

    /// 处理字符输入。返回是否消费了事件。
    pub fn handle_char(&mut self, c: char) -> bool {
        if !self.focused {
            return false;
        }
        self.value.insert(self.cursor_pos, c);
        self.cursor_pos += c.len_utf8();
        self.cell_pos += UnicodeWidthChar::width(c).unwrap_or(1);
        true
    }

    /// 处理特殊键。返回是否消费了事件。
    pub fn handle_key(&mut self, key: WidgetKey) -> bool {
        if !self.focused {
            return false;
        }
        match key {
            WidgetKey::Backspace => {
                if self.cursor_pos > 0 {
                    let prev_byte = self.value[..self.cursor_pos]
                        .char_indices()
                        .next_back()
                        .map(|(i, _)| i)
                        .unwrap_or(0);
                    let removed = self.value[prev_byte..self.cursor_pos]
                        .chars()
                        .next()
                        .map(|c| UnicodeWidthChar::width(c).unwrap_or(1))
                        .unwrap_or(1);
                    self.value.drain(prev_byte..self.cursor_pos);
                    self.cursor_pos = prev_byte;
                    self.cell_pos = self.cell_pos.saturating_sub(removed);
                }
                true
            }
            WidgetKey::Delete => {
                if self.cursor_pos < self.value.len() {
                    let next = self.value[self.cursor_pos..]
                        .char_indices()
                        .nth(1)
                        .map(|(i, _)| self.cursor_pos + i)
                        .unwrap_or(self.value.len());
                    let removed = self.value[self.cursor_pos..next]
                        .chars()
                        .next()
                        .map(|c| UnicodeWidthChar::width(c).unwrap_or(1))
                        .unwrap_or(1);
                    self.value.drain(self.cursor_pos..next);
                    self.cell_pos = self.cell_pos.saturating_sub(removed);
                }
                true
            }
            WidgetKey::Home => {
                self.cursor_pos = 0;
                self.cell_pos = 0;
                true
            }
            WidgetKey::End => {
                self.cursor_pos = self.value.len();
                self.cell_pos = Self::display_width_of(&self.value);
                true
            }
            WidgetKey::ArrowLeft => {
                if self.cursor_pos > 0 {
                    let prev_byte = self.value[..self.cursor_pos]
                        .char_indices()
                        .next_back()
                        .map(|(i, _)| i)
                        .unwrap_or(0);
                    let removed = self.value[prev_byte..self.cursor_pos]
                        .chars()
                        .next()
                        .map(|c| UnicodeWidthChar::width(c).unwrap_or(1))
                        .unwrap_or(1);
                    self.cursor_pos = prev_byte;
                    self.cell_pos = self.cell_pos.saturating_sub(removed);
                }
                true
            }
            WidgetKey::ArrowRight => {
                if self.cursor_pos < self.value.len() {
                    let next = self.value[self.cursor_pos..]
                        .char_indices()
                        .nth(1)
                        .map(|(i, _)| self.cursor_pos + i)
                        .unwrap_or(self.value.len());
                    let added = self.value[self.cursor_pos..next]
                        .chars()
                        .next()
                        .map(|c| UnicodeWidthChar::width(c).unwrap_or(1))
                        .unwrap_or(1);
                    self.cursor_pos = next;
                    self.cell_pos += added;
                }
                true
            }
            _ => false,
        }
    }

    /// 处理鼠标点击。点中聚焦 + 反推光标位置；点外取消聚焦。
    pub fn handle_click(&mut self, x: f32, y: f32) -> bool {
        if self.rect.contains(x, y) {
            self.focused = true;
            // 4.0 = 内 padding（与 render 一致）
            let x_local = (x - self.rect.x - 4.0).max(0.0);
            let new_cell = self.cell_pos_at_pixel(x_local, self.last_cell_w);
            self.cell_pos = new_cell;
            self.cursor_pos = self.byte_pos_for_cell(new_cell);
            true
        } else {
            self.focused = false;
            false
        }
    }

    /// 渲染输入框。`font_size` 决定 cell 宽度。
    pub fn render(&self, theme: &Theme, font_size: f32) -> WidgetFrame {
        let (cell_w, _cell_h) = tether_render::cell_size_for(font_size);
        let mut quads = Vec::new();
        let mut texts = Vec::new();

        // 现代圆角输入框 + 聚焦光晕
        let border_color = if self.focused {
            theme.input_focus_border
        } else {
            theme.input_border
        };
        if self.focused {
            quads.push(Quad::shadow(
                self.rect.x,
                self.rect.y,
                self.rect.w,
                self.rect.h,
                theme.input_focus_border.with_alpha(0.32),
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
            border_color,
        ));

        // 标签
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

        // 显示文本（严格按可用像素宽度裁剪，防止密码掩码 `****` 或长占位符溢出边框）
        let visible_cells = ((self.rect.w - 14.0).max(0.0) / cell_w).floor() as usize;
        let display = if self.password {
            let total_chars = self.value.chars().count();
            let start = self.scroll_offset_cells.min(total_chars);
            let count = total_chars.saturating_sub(start).min(visible_cells);
            "*".repeat(count)
        } else if self.value.is_empty() {
            let mut out = String::new();
            let mut acc_cells = 0usize;
            for c in self.placeholder.chars() {
                let w = UnicodeWidthChar::width(c).unwrap_or(1);
                if acc_cells + w > visible_cells {
                    break;
                }
                out.push(c);
                acc_cells += w;
            }
            out
        } else {
            let mut out = String::new();
            let mut acc_cells = 0usize;
            let mut in_view = false;
            for c in self.value.chars() {
                let w = UnicodeWidthChar::width(c).unwrap_or(1);
                if !in_view && acc_cells + w > self.scroll_offset_cells {
                    in_view = true;
                }
                if in_view {
                    if acc_cells + w > self.scroll_offset_cells + visible_cells {
                        break;
                    }
                    out.push(c);
                }
                acc_cells += w;
                if in_view && acc_cells >= self.scroll_offset_cells + visible_cells {
                    break;
                }
            }
            out
        };
        let text_color = if self.value.is_empty() {
            theme.section_label
        } else {
            theme.default_fg
        };
        texts.push(WidgetText {
            text: display,
            x: self.rect.x + 6.0,
            y: self.rect.y + 4.0,
            color: text_color,
            bold: false,
            max_width: None,
        });

        // 光标（严格限制在输入框内侧右边界以内）
        if self.focused {
            let cursor_visible_cells = self.cell_pos.saturating_sub(self.scroll_offset_cells);
            let max_cursor_x = (self.rect.x + self.rect.w - 8.0).max(self.rect.x + 6.0);
            let cursor_x = (self.rect.x + 6.0 + cell_w * cursor_visible_cells as f32)
                .min(max_cursor_x);
            quads.push(Quad::rounded(
                cursor_x,
                self.rect.y + 4.0,
                2.0,
                self.rect.h - 8.0,
                theme.input_focus_border,
                1.0,
            ));
        }

        WidgetFrame { quads, texts }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ti() -> TextInput {
        TextInput::new("L", "p", Rect::new(0.0, 0.0, 200.0, 28.0))
    }

    // ── 回归：CJK 字符 cell_pos（CRITICAL）──
    #[test]
    fn test_cjk_value_cell_pos_equals_display_width() {
        // "你好" = 2 chars × 2 cells = 4 cells, 6 bytes
        let t = ti().with_value("你好");
        assert_eq!(t.cursor_pos, 6, "byte offset");
        assert_eq!(t.cell_pos, 4, "cell offset");
        assert_eq!(t.value, "你好");
    }

    #[test]
    fn test_handle_char_cjk_increments_cell_pos_by_two() {
        let mut t = ti();
        t.focused = true;
        t.handle_char('你');
        assert_eq!(t.cursor_pos, 3);
        assert_eq!(t.cell_pos, 2, "CJK = 2 cells");
        t.handle_char('a');
        assert_eq!(t.cursor_pos, 4);
        assert_eq!(t.cell_pos, 3, "ASCII = 1 cell");
        assert_eq!(t.value, "你a");
    }

    #[test]
    fn test_set_value_preserves_cursor_at_end_semantics() {
        let mut t = ti();
        t.set_value("Cascadia 你");
        // 9 ASCII + 1 CJK = 11 cells
        assert_eq!(t.cell_pos, 11);
        assert_eq!(t.cursor_pos, "Cascadia 你".len());
    }

    // ── 回归：Backspace CJK 同步减 cell_pos ──
    #[test]
    fn test_backspace_after_cjk_decrements_cell_pos_by_two() {
        let mut t = ti().with_value("你");
        t.focused = true;
        assert_eq!(t.cursor_pos, 3);
        assert_eq!(t.cell_pos, 2);
        t.handle_key(WidgetKey::Backspace);
        assert_eq!(t.cursor_pos, 0);
        assert_eq!(t.cell_pos, 0);
        assert_eq!(t.value, "");
    }

    // ── 回归：密码模式 CJK cell_pos ──
    #[test]
    fn test_password_value_with_cjk_cell_pos_correct() {
        // value = "你好" (6 bytes, 4 cells) → display = "**" (2 cells)
        // 但 cell_pos 仍然按原 value 算（光标在该字符"逻辑位置"上）
        let t = ti().with_password(true).with_value("你好");
        assert_eq!(
            t.cell_pos, 4,
            "cell_pos 跟 value 字符宽度，不跟 display 字符数"
        );
        assert!(t.password);
    }

    // ── 新功能：点击定位 ──
    #[test]
    fn test_click_at_x0_places_cursor_at_zero() {
        let mut t = ti().with_value("abc");
        t.last_cell_w = 9.6;
        // 点击 x=4（rect.x=0 + padding 4）→ 字符起始
        let hit = t.handle_click(4.0, 14.0);
        assert!(hit);
        assert_eq!(t.cell_pos, 0);
        assert_eq!(t.cursor_pos, 0);
    }

    #[test]
    fn test_click_inside_cjk_char_lands_at_left_edge() {
        // "a你b" = a(1 cell) + 你(2 cells) + b(1 cell) = 4 cells total
        // "你" 占据 cell 1..2（即第 2-3 个 cell 位置）
        let mut t = ti().with_value("a你b");
        t.last_cell_w = 9.6;
        // "你" 字符中点：4.0 + 9.6*(1 + 1.0) = 23.2（cell 1 与 cell 2 交界）
        // 点击 x=20（"你" 字符左半，cell 1 区域）：x_local = 16
        let hit = t.handle_click(4.0 + 16.0, 14.0);
        assert!(hit);
        // 命中 cell 1 区域 → 放在 "你" 之前
        assert_eq!(t.cell_pos, 1);
        // byte_pos = 1（"a" 之后）
        assert_eq!(t.cursor_pos, 1);
    }

    // ── 水平滚动 ──
    #[test]
    fn test_ensure_visible_scrolls_left_when_cursor_moves_to_zero() {
        let mut t = ti().with_value(&"x".repeat(50));
        t.scroll_offset_cells = 10;
        t.cell_pos = 0;
        t.ensure_visible(20);
        assert_eq!(t.scroll_offset_cells, 0);
    }

    #[test]
    fn test_ensure_visible_scrolls_right_when_cursor_exceeds_visible() {
        let mut t = ti().with_value(&"x".repeat(50));
        t.scroll_offset_cells = 0;
        t.cell_pos = 25;
        t.ensure_visible(20);
        // cursor 应在末尾 1 cell 范围内：scroll = 25 + 1 - 20 = 6
        assert_eq!(t.scroll_offset_cells, 6);
    }

    // ── 新功能：byte_pos_for_cell 反推 ──
    #[test]
    fn test_byte_pos_for_cell_pure_ascii() {
        let t = ti().with_value("abc");
        assert_eq!(t.byte_pos_for_cell(0), 0);
        assert_eq!(t.byte_pos_for_cell(1), 1);
        assert_eq!(t.byte_pos_for_cell(3), 3);
    }

    #[test]
    fn test_byte_pos_for_cell_with_cjk() {
        // "a你b" = 4 cells, 5 bytes（'a'=1 + '你'=3 + 'b'=1）
        let t = ti().with_value("a你b");
        assert_eq!(t.byte_pos_for_cell(0), 0); // 0 cells → 0
        assert_eq!(t.byte_pos_for_cell(1), 1); // 1 cell → "a" 之后
        assert_eq!(t.byte_pos_for_cell(2), 1); // 2 cells → "a" 之后（CJK 还没"过完"）
        assert_eq!(t.byte_pos_for_cell(3), 4); // 3 cells → "你" 之后
        assert_eq!(t.byte_pos_for_cell(4), 5); // 4 cells → 末尾
    }

    // ── 回归：ArrowRight CJK 同步增 cell_pos ──
    #[test]
    fn test_arrow_right_past_cjk_increments_cell_pos_by_two() {
        let mut t = ti().with_value("你");
        t.focused = true;
        t.cursor_pos = 0;
        t.cell_pos = 0;
        t.handle_key(WidgetKey::ArrowRight);
        assert_eq!(t.cursor_pos, 3);
        assert_eq!(t.cell_pos, 2);
    }

    // ── 回归：Home/End 同步 cell_pos ──
    #[test]
    fn test_home_end_updates_cell_pos() {
        let mut t = ti().with_value("你a");
        t.focused = true;
        t.cursor_pos = 4;
        t.cell_pos = 3;
        t.handle_key(WidgetKey::Home);
        assert_eq!(t.cursor_pos, 0);
        assert_eq!(t.cell_pos, 0);
        t.handle_key(WidgetKey::End);
        assert_eq!(t.cursor_pos, 4);
        assert_eq!(t.cell_pos, 3);
    }

    #[test]
    fn test_password_mask_clips_to_input_width() {
        let mut input = TextInput::new("Key", "sk-...", Rect::new(0.0, 0.0, 200.0, 28.0));
        input.password = true;
        input.set_value(&"s".repeat(120));
        let frame = input.render(&tether_render::Theme::by_index(0), 18.0);
        let mask_text = &frame.texts[1].text;
        assert!(
            mask_text.len() < 40,
            "password mask should be clipped to input width, got {} chars",
            mask_text.len()
        );
    }
}
