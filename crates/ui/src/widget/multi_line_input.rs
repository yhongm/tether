//! Multi-line text input.
//!
//! 用于 mermaid source inline editor：用户在 shell 触发 `mermaid` 命令后，
//! 弹出此 widget 输入多行 mermaid 源码（支持 Backspace / Enter / Ctrl+D 提交 / Esc 取消）。
//!
//! 渲染：与 `TextInput` 类似（背景 + 边框 + 文本 + 光标），
//! 但支持多行（按 `\n` 换行；用 Word 换行后折行）。

use tether_render::quad::Quad;
use tether_render::Theme;
use unicode_width::UnicodeWidthStr;

use crate::widget::{Rect, WidgetFrame, WidgetKey, WidgetText};

/// 多行文本输入。
#[derive(Debug, Clone)]
pub struct MultiLineInput {
    pub value: String,
    /// byte offset
    pub cursor_pos: usize,
    /// 渲染区域
    pub rect: Rect,
    pub focused: bool,
    pub label: String,
    pub placeholder: String,
}

impl MultiLineInput {
    pub fn new(label: &str, placeholder: &str, rect: Rect) -> Self {
        Self {
            value: String::new(),
            cursor_pos: 0,
            rect,
            focused: true,
            label: label.to_string(),
            placeholder: placeholder.to_string(),
        }
    }

    /// 处理字符输入。返回是否消费。
    pub fn handle_char(&mut self, c: char) -> bool {
        if !self.focused {
            return false;
        }
        if c == '\n' || c == '\r' {
            self.insert_str("\n");
            return true;
        }
        self.insert_str(&c.to_string());
        true
    }

    /// 处理特殊键。返回是否消费。
    pub fn handle_key(&mut self, key: WidgetKey) -> bool {
        if !self.focused {
            return false;
        }
        match key {
            WidgetKey::Backspace => {
                if self.cursor_pos > 0 {
                    let prev = self.value[..self.cursor_pos]
                        .char_indices()
                        .next_back()
                        .map(|(i, _)| i)
                        .unwrap_or(0);
                    let removed = self.value[prev..self.cursor_pos]
                        .chars()
                        .next()
                        .map(|c| c.len_utf8())
                        .unwrap_or(1);
                    self.value.drain(prev..self.cursor_pos);
                    self.cursor_pos = prev;
                    let _ = removed;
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
                    self.value.drain(self.cursor_pos..next);
                }
                true
            }
            WidgetKey::Home => {
                // 跳到当前行的开头
                let before = &self.value[..self.cursor_pos];
                if let Some(rel) = before.rfind('\n') {
                    self.cursor_pos = rel + 1;
                } else {
                    self.cursor_pos = 0;
                }
                true
            }
            WidgetKey::End => {
                let after = &self.value[self.cursor_pos..];
                if let Some(rel) = after.find('\n') {
                    self.cursor_pos += rel;
                } else {
                    self.cursor_pos = self.value.len();
                }
                true
            }
            WidgetKey::ArrowLeft => {
                if self.cursor_pos > 0 {
                    let prev = self.value[..self.cursor_pos]
                        .char_indices()
                        .next_back()
                        .map(|(i, _)| i)
                        .unwrap_or(0);
                    self.cursor_pos = prev;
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
                    self.cursor_pos = next;
                }
                true
            }
            WidgetKey::ArrowUp => {
                self.cursor_up();
                true
            }
            WidgetKey::ArrowDown => {
                self.cursor_down();
                true
            }
            WidgetKey::PageUp | WidgetKey::PageDown => {
                // 简单处理：跳到顶/底
                if matches!(key, WidgetKey::PageUp) {
                    self.cursor_pos = 0;
                } else {
                    self.cursor_pos = self.value.len();
                }
                true
            }
            _ => false,
        }
    }

    /// 替换内容（设置光标到末尾）。
    pub fn set_value(&mut self, value: &str) {
        self.value = value.to_string();
        self.cursor_pos = self.value.len();
    }

    /// 清空。
    pub fn clear(&mut self) {
        self.value.clear();
        self.cursor_pos = 0;
    }

    fn insert_str(&mut self, s: &str) {
        self.value.insert_str(self.cursor_pos, s);
        self.cursor_pos += s.len();
    }

    /// 计算当前光标位置在哪一行/哪一列。
    fn cursor_line_col(&self) -> (usize, usize) {
        let before = &self.value[..self.cursor_pos];
        let line = before.matches('\n').count();
        let col = before.rfind('\n').map(|i| before.len() - i - 1).unwrap_or(before.len());
        (line, col)
    }

    /// 同列上一行。
    fn cursor_up(&mut self) {
        let (line, col) = self.cursor_line_col();
        if line == 0 {
            return;
        }
        // 找每行起点
        let mut starts: Vec<usize> = vec![0];
        for (i, c) in self.value.char_indices() {
            if c == '\n' {
                starts.push(i + 1);
            }
        }
        if line >= starts.len() {
            return;
        }
        let prev_start = starts[line - 1];
        let cur_start = starts[line];
        // 上一行长度
        let prev_end = cur_start.saturating_sub(1);
        let prev_line_len = self.value[prev_start..prev_end].chars().count();
        let col = col.min(prev_line_len);
        // 在上一行中数 col 个字符的位置
        let prev_line_str = &self.value[prev_start..];
        let mut byte_pos = prev_start;
        let mut col_count = 0;
        let mut found = false;
        for (i, c) in prev_line_str.char_indices() {
            if c == '\n' {
                // 上一行到这里就结束；用 prev_end (cur_start-1)
                byte_pos = prev_end;
                found = true;
                break;
            }
            if col_count == col {
                byte_pos = prev_start + i;
                found = true;
                break;
            }
            col_count += 1;
        }
        if !found {
            // prev_line_str 为空（理论上 prev_line_len>0 不应发生）
            byte_pos = prev_end;
        }
        self.cursor_pos = byte_pos;
    }

    /// 同列下一行。
    fn cursor_down(&mut self) {
        let (line, col) = self.cursor_line_col();
        let mut starts: Vec<usize> = vec![0];
        for (i, c) in self.value.char_indices() {
            if c == '\n' {
                starts.push(i + 1);
            }
        }
        if line + 1 >= starts.len() {
            return;
        }
        let next_start = starts[line + 1];
        let next_end = if line + 2 < starts.len() {
            starts[line + 2].saturating_sub(1)
        } else {
            self.value.len()
        };
        let next_line_len = self.value[next_start..next_end].chars().count();
        let col = col.min(next_line_len);
        let next_line_str = &self.value[next_start..];
        let mut byte_pos = next_start;
        let mut col_count = 0;
        let mut found = false;
        for (i, c) in next_line_str.char_indices() {
            if c == '\n' {
                byte_pos = next_end;
                found = true;
                break;
            }
            if col_count == col {
                byte_pos = next_start + i;
                found = true;
                break;
            }
            col_count += 1;
        }
        if !found {
            byte_pos = next_end;
        }
        self.cursor_pos = byte_pos;
    }

    /// 渲染到 quads+texts。
    pub fn render(&self, theme: &Theme, font_size: f32) -> WidgetFrame {
        let mut quads = Vec::new();
        let mut texts = Vec::new();

        // 圆角输入框 + 聚焦光晕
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

        // 标签（绘制在输入框上方）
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

        // 文本（占位符在 value 为空时显示）
        let (cell_w, cell_h) = tether_render::cell_size_for(font_size);
        let display = if self.value.is_empty() {
            self.placeholder.clone()
        } else {
            self.value.clone()
        };
        let text_color = if self.value.is_empty() {
            theme.section_label
        } else {
            theme.default_fg
        };
        // 多行：按 \n 拆分，每行独立画
        let line_height = cell_h + 2.0;
        let max_lines =
            ((self.rect.h - 8.0).max(0.0) / line_height).floor() as usize;
        for (i, line) in display.lines().take(max_lines.max(1)).enumerate() {
            texts.push(WidgetText {
                text: line.to_string(),
                x: self.rect.x + 6.0,
                y: self.rect.y + 4.0 + i as f32 * line_height,
                color: text_color,
                bold: false,
                max_width: Some(self.rect.w - 12.0),
            });
        }

        // 光标
        if self.focused && !self.value.is_empty() {
            let (cursor_line, _cursor_col) = self.cursor_line_col();
            let line_height = cell_h + 2.0;
            let visible_lines = max_lines.max(1);
            let visible_line = cursor_line.min(visible_lines - 1);
            // 估算光标 x：按行内字符宽度累加
            let before = &self.value[..self.cursor_pos];
            let line_start = before.rfind('\n').map(|i| i + 1).unwrap_or(0);
            let line_text = &self.value[line_start..self.cursor_pos];
            let cursor_x = self.rect.x + 6.0 + (UnicodeWidthStr::width(line_text) as f32) * cell_w;
            let cursor_y = self.rect.y + 4.0 + visible_line as f32 * line_height;
            quads.push(Quad::rounded(cursor_x, cursor_y, 2.0, cell_h, theme.input_focus_border, 1.0));
        }

        WidgetFrame { quads, texts }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_new() {
        let m = MultiLineInput::new("Mermaid", "flowchart TD", Rect::new(0.0, 0.0, 400.0, 100.0));
        assert_eq!(m.value, "");
        assert_eq!(m.cursor_pos, 0);
        assert!(m.focused);
    }

    #[test]
    fn test_insert_text() {
        let mut m = MultiLineInput::new("t", "p", Rect::new(0.0, 0.0, 100.0, 50.0));
        m.handle_char('a');
        m.handle_char('b');
        m.handle_char('c');
        assert_eq!(m.value, "abc");
        assert_eq!(m.cursor_pos, 3);
    }

    #[test]
    fn test_newline() {
        let mut m = MultiLineInput::new("t", "p", Rect::new(0.0, 0.0, 100.0, 50.0));
        m.handle_char('a');
        m.handle_char('\n');
        m.handle_char('b');
        assert_eq!(m.value, "a\nb");
        assert_eq!(m.cursor_pos, 3);
    }

    #[test]
    fn test_backspace() {
        let mut m = MultiLineInput::new("t", "p", Rect::new(0.0, 0.0, 100.0, 50.0));
        m.set_value("abc");
        m.handle_key(WidgetKey::Backspace);
        assert_eq!(m.value, "ab");
        assert_eq!(m.cursor_pos, 2);
    }

    #[test]
    fn test_cursor_home_end() {
        let mut m = MultiLineInput::new("t", "p", Rect::new(0.0, 0.0, 100.0, 50.0));
        m.set_value("hello\nworld");
        m.cursor_pos = m.value.len();
        m.handle_key(WidgetKey::Home);
        // Home jumps to start of current line = after last \n
        assert_eq!(m.cursor_pos, 6);
        m.handle_key(WidgetKey::End);
        assert_eq!(m.cursor_pos, m.value.len());
    }

    #[test]
    fn test_cursor_up_down() {
        let mut m = MultiLineInput::new("t", "p", Rect::new(0.0, 0.0, 100.0, 50.0));
        m.set_value("hello\nworld");
        // 光标在第二行末尾
        m.cursor_pos = m.value.len();
        let (_, col) = m.cursor_line_col();
        assert_eq!(col, 5);
        m.cursor_up();
        let (line, col_up) = m.cursor_line_col();
        assert_eq!(line, 0);
        assert_eq!(col_up, 5);
        m.cursor_down();
        let (line_down, _) = m.cursor_line_col();
        assert_eq!(line_down, 1);
    }

    #[test]
    fn test_render_renders_lines() {
        let m = MultiLineInput::new("Mermaid", "flowchart TD", Rect::new(0.0, 0.0, 400.0, 100.0));
        let theme = tether_render::Theme::by_index(0);
        let frame = m.render(&theme, 16.0);
        // SDF 渲染：聚焦光晕 + 圆角面板
        assert!(frame.quads.len() >= 1);
        // 标签 + 占位符 = 2 texts
        assert!(frame.texts.len() >= 2);
    }

    #[test]
    fn test_render_with_text_has_cursor() {
        let mut m = MultiLineInput::new("Mermaid", "", Rect::new(0.0, 0.0, 400.0, 100.0));
        m.set_value("flowchart TD\n  A --> B");
        let theme = tether_render::Theme::by_index(0);
        let frame = m.render(&theme, 16.0);
        // 文本 + 光标 quad
        assert!(frame.quads.iter().any(|q| q.w == 2.0 && q.h > 10.0));
    }
}
