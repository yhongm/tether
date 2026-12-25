//! VTE Performer 实现：把 ANSI/CSI/SGR 字节流翻译为 GridState 变更。
//!
//! 这是终端状态机的核心——每个 escape sequence 都在这里被处理。

use unicode_width::UnicodeWidthChar;
use vte::Perform;

use crate::terminal::cell::{Cell, CellFlags, Color};

use super::color_utils::{
    current_flags, idx_to_named, idx_to_named_bright, indexed_to_color, named_to_color,
};
use super::GridState;

pub(crate) struct GridPerformer<'a> {
    pub(crate) state: &'a mut GridState,
    pub(crate) cols: usize,
    pub(crate) rows: usize,
    pub(crate) responses: &'a mut Vec<u8>,
}

impl<'a> GridPerformer<'a> {
    fn reset_sgr(&mut self) {
        self.state.fg = self.state.default_fg;
        self.state.bg = self.state.default_bg;
        self.state.bold = false;
        self.state.dim = false;
        self.state.italic = false;
        self.state.underline = false;
        self.state.strikethrough = false;
        self.state.inverse = false;
    }

    fn apply_sgr(&mut self, code: i64) {
        match code {
            0 => self.reset_sgr(),
            1 => self.state.bold = true,
            2 => self.state.dim = true,
            3 => self.state.italic = true,
            4 => self.state.underline = true,
            7 => self.state.inverse = true,
            9 => self.state.strikethrough = true,
            22 => {
                self.state.bold = false;
                self.state.dim = false;
            }
            23 => self.state.italic = false,
            24 => self.state.underline = false,
            27 => self.state.inverse = false,
            29 => self.state.strikethrough = false,
            30..=37 => {
                self.state.fg = named_to_color(
                    idx_to_named((code - 30) as u8),
                    self.state.default_fg,
                    self.state.default_bg,
                    &self.state.ansi,
                );
            }
            39 => self.state.fg = self.state.default_fg,
            40..=47 => {
                self.state.bg = named_to_color(
                    idx_to_named((code - 40) as u8),
                    self.state.default_fg,
                    self.state.default_bg,
                    &self.state.ansi,
                );
            }
            49 => self.state.bg = self.state.default_bg,
            90..=97 => {
                self.state.fg = named_to_color(
                    idx_to_named_bright((code - 90) as u8),
                    self.state.default_fg,
                    self.state.default_bg,
                    &self.state.ansi,
                );
            }
            100..=107 => {
                self.state.bg = named_to_color(
                    idx_to_named_bright((code - 100) as u8),
                    self.state.default_fg,
                    self.state.default_bg,
                    &self.state.ansi,
                );
            }
            _ => {}
        }
    }

    fn put(&mut self, c: char) {
        if self.cols == 0 || self.rows == 0 {
            return;
        }
        let raw_width = UnicodeWidthChar::width(c);
        // 跳过零宽字符（组合符号、Emoji 变体选择符等），避免覆盖前一单元格或导致错位
        if raw_width == Some(0) {
            return;
        }
        let width = raw_width.unwrap_or(1).max(1);

        // VT100 Pending Wrap：仅当下一个可打印字符到来时才真正折行
        if self.state.pending_wrap {
            if let Some(w) = self.state.wrapped_rows.get_mut(self.state.cursor_y) {
                *w = true;
            }
            self.state.cursor_x = 0;
            self.state.pending_wrap = false;
            self.line_feed();
        }

        // 宽字符（width=2）落在最后一列且行宽 >= 2 时，先补空折行再写入，避免半截宽字符
        if width == 2 && self.state.cursor_x + 1 >= self.cols && self.cols >= 2 {
            let pad_idx = self.state.cursor_y * self.cols + self.state.cursor_x;
            if pad_idx < self.state.cells.len() {
                self.state.cells[pad_idx] = self.state.blank();
            }
            if let Some(w) = self.state.wrapped_rows.get_mut(self.state.cursor_y) {
                *w = true;
            }
            self.state.cursor_x = 0;
            self.line_feed();
        }

        let idx = self.state.cursor_y * self.cols + self.state.cursor_x;

        // If overwriting a PLACEHOLDER, clear the preceding WIDE cell
        if idx < self.state.cells.len()
            && self.state.cells[idx].flags.0 & CellFlags::PLACEHOLDER.0 != 0
            && self.state.cursor_x > 0
        {
            let prev_idx = idx - 1;
            self.state.cells[prev_idx] = self.state.blank();
        }
        // If overwriting a WIDE cell, clear the trailing PLACEHOLDER
        if idx < self.state.cells.len()
            && self.state.cells[idx].flags.0 & CellFlags::WIDE.0 != 0
            && self.state.cursor_x + 1 < self.cols
        {
            let next_idx = idx + 1;
            if next_idx < self.state.cells.len() {
                self.state.cells[next_idx] = self.state.blank();
            }
        }

        let flags = current_flags(self.state)
            | if width == 2 {
                CellFlags::WIDE
            } else {
                CellFlags::NONE
            };
        let cell = Cell {
            character: c,
            fg: self.state.fg,
            bg: self.state.bg,
            flags,
        };
        if idx < self.state.cells.len() {
            self.state.cells[idx] = cell;
            if let Some(ref uri) = self.state.active_hyperlink {
                self.state
                    .hyperlinks
                    .insert((self.state.cursor_y, self.state.cursor_x), uri.clone());
            } else {
                self.state
                    .hyperlinks
                    .remove(&(self.state.cursor_y, self.state.cursor_x));
            }
        }

        // Write placeholder for wide chars（继承 INVERSE/DIM/下划线等属性，防止反显中文出现竖条纹）
        if width == 2 && self.state.cursor_x + 1 < self.cols {
            let placeholder_idx = self.state.cursor_y * self.cols + self.state.cursor_x + 1;
            if placeholder_idx < self.state.cells.len() {
                self.state.cells[placeholder_idx] = Cell {
                    character: '\0',
                    fg: self.state.fg,
                    bg: self.state.bg,
                    flags: CellFlags((flags.0 & !CellFlags::WIDE.0) | CellFlags::PLACEHOLDER.0),
                };
            }
        }

        // Advance cursor with VT100 delayed wrap
        if self.state.cursor_x + width >= self.cols {
            self.state.cursor_x = self.cols.saturating_sub(1);
            self.state.pending_wrap = true;
        } else {
            self.state.cursor_x += width;
            self.state.pending_wrap = false;
        }
    }

    fn line_feed(&mut self) {
        let bottom = self.state.scroll_bottom.min(self.rows.saturating_sub(1));
        if self.state.cursor_y == bottom {
            self.scroll_up_one();
        } else if self.state.cursor_y + 1 < self.rows {
            self.state.cursor_y += 1;
        }
    }

    fn reverse_index(&mut self) {
        let top = self.state.scroll_top.min(self.rows.saturating_sub(1));
        if self.state.cursor_y == top {
            self.scroll_down_one();
        } else if self.state.cursor_y > 0 {
            self.state.cursor_y -= 1;
        }
    }

    fn reset_state(&mut self) {
        self.reset_sgr();
        self.state.cursor_x = 0;
        self.state.cursor_y = 0;
        self.state.pending_wrap = false;
        self.state.cursor_visible = true;
        self.state.bracketed_paste = false;
        self.state.sync_output = false;
        self.state.mouse_tracking_mode = 0;
        self.state.scroll_top = 0;
        self.state.scroll_bottom = self.rows.saturating_sub(1);
        self.state.alt_screen = false;
        let blank = self.state.blank();
        for cell in self.state.cells.iter_mut() {
            *cell = blank;
        }
        self.state.scroll_offset = 0;
        self.state.active_hyperlink = None;
        self.state.hyperlinks.clear();
    }

    fn save_cursor(&mut self) {
        self.state.saved_cursor_x = self.state.cursor_x;
        self.state.saved_cursor_y = self.state.cursor_y;
        self.state.saved_fg = self.state.fg;
        self.state.saved_bg = self.state.bg;
        self.state.saved_bold = self.state.bold;
        self.state.saved_dim = self.state.dim;
        self.state.saved_italic = self.state.italic;
        self.state.saved_underline = self.state.underline;
        self.state.saved_strikethrough = self.state.strikethrough;
        self.state.saved_inverse = self.state.inverse;
    }

    fn restore_cursor(&mut self) {
        self.state.cursor_x = self.state.saved_cursor_x.min(self.cols.saturating_sub(1));
        self.state.cursor_y = self.state.saved_cursor_y.min(self.rows.saturating_sub(1));
        self.state.pending_wrap = false;
        self.state.fg = self.state.saved_fg;
        self.state.bg = self.state.saved_bg;
        self.state.bold = self.state.saved_bold;
        self.state.dim = self.state.saved_dim;
        self.state.italic = self.state.saved_italic;
        self.state.underline = self.state.saved_underline;
        self.state.strikethrough = self.state.saved_strikethrough;
        self.state.inverse = self.state.saved_inverse;
    }

    fn enter_alt_screen(&mut self) {
        if self.state.alt_cells.is_empty() {
            self.state.alt_cells = vec![self.state.blank(); self.rows * self.cols];
        }
        self.save_cursor();
        std::mem::swap(&mut self.state.cells, &mut self.state.alt_cells);
        let blank = self.state.blank();
        for cell in self.state.cells.iter_mut() {
            *cell = blank;
        }
        self.state.cursor_x = 0;
        self.state.cursor_y = 0;
        self.state.pending_wrap = false;
        self.state.scroll_top = 0;
        self.state.scroll_bottom = self.rows.saturating_sub(1);
        self.state.alt_screen = true;
    }

    fn leave_alt_screen(&mut self) {
        std::mem::swap(&mut self.state.cells, &mut self.state.alt_cells);
        self.restore_cursor();
        self.state.scroll_top = 0;
        self.state.scroll_bottom = self.rows.saturating_sub(1);
        self.state.alt_screen = false;
    }

    fn scroll_up_one(&mut self) {
        if self.rows == 0 || self.cols == 0 {
            return;
        }
        let top = self.state.scroll_top.min(self.rows - 1);
        let bottom = self.state.scroll_bottom.min(self.rows - 1);
        if top > bottom {
            return;
        }
        // 仅当滚动区域为全屏（top == 0 && bottom == rows - 1）时才推入 scrollback，
        // 避免 tmux/vim 状态栏局部滚动污染历史。
        if top == 0 && bottom == self.rows - 1 && !self.state.alt_screen && self.state.max_scrollback > 0 {
            let top_row: Vec<Cell> = self.state.cells[..self.cols].to_vec();
            let top_wrapped = self.state.wrapped_rows.first().copied().unwrap_or(false);
            self.state.push_scrollback(top_row, top_wrapped);
        }
        if top < bottom {
            let src_start = (top + 1) * self.cols;
            let src_end = (bottom + 1) * self.cols;
            let dst_start = top * self.cols;
            self.state.cells.copy_within(src_start..src_end, dst_start);
            if bottom < self.state.wrapped_rows.len() {
                self.state.wrapped_rows.copy_within((top + 1)..=bottom, top);
            }
        }
        if let Some(w) = self.state.wrapped_rows.get_mut(bottom) {
            *w = false;
        }
        let last_row_start = bottom * self.cols;
        let blank = self.state.blank();
        for col in 0..self.cols {
            self.state.cells[last_row_start + col] = blank;
        }
    }

    fn scroll_down_one(&mut self) {
        if self.rows == 0 || self.cols == 0 {
            return;
        }
        let top = self.state.scroll_top.min(self.rows - 1);
        let bottom = self.state.scroll_bottom.min(self.rows - 1);
        if top > bottom {
            return;
        }
        if top < bottom {
            let src_start = top * self.cols;
            let src_end = bottom * self.cols;
            let dst_start = (top + 1) * self.cols;
            self.state.cells.copy_within(src_start..src_end, dst_start);
            if bottom < self.state.wrapped_rows.len() {
                self.state.wrapped_rows.copy_within(top..bottom, top + 1);
            }
        }
        if let Some(w) = self.state.wrapped_rows.get_mut(top) {
            *w = false;
        }
        let first_row_start = top * self.cols;
        let blank = self.state.blank();
        for col in 0..self.cols {
            self.state.cells[first_row_start + col] = blank;
        }
    }

    fn decset(&mut self, mode: u16) {
        match mode {
            1049 => self.enter_alt_screen(),
            1048 => self.save_cursor(),
            25 => self.state.cursor_visible = true,
            2004 => self.state.bracketed_paste = true,
            2026 => self.state.sync_output = true,
            1000 | 1002 | 1003 => {
                self.state.mouse_tracking_mode = mode;
            }
            _ => {}
        }
    }

    fn decrst(&mut self, mode: u16) {
        match mode {
            1049 => self.leave_alt_screen(),
            1048 => self.restore_cursor(),
            25 => self.state.cursor_visible = false,
            2004 => self.state.bracketed_paste = false,
            2026 => self.state.sync_output = false,
            1000 | 1002 | 1003 => {
                self.state.mouse_tracking_mode = 0;
            }
            _ => {}
        }
    }
}

impl<'a> Perform for GridPerformer<'a> {
    fn print(&mut self, c: char) {
        self.put(c);
    }

    fn execute(&mut self, byte: u8) {
        match byte {
            0x08 => {
                // Backspace
                self.state.pending_wrap = false;
                if self.state.cursor_x > 0 {
                    self.state.cursor_x -= 1;
                }
            }
            0x09 => {
                // Tab: next multiple of 8
                self.state.pending_wrap = false;
                let next = (self.state.cursor_x / 8 + 1) * 8;
                self.state.cursor_x = next.min(self.cols.saturating_sub(1));
            }
            0x0A => {
                // LF（显式换行清除软换行与 pending_wrap 标记）
                self.state.pending_wrap = false;
                if let Some(w) = self.state.wrapped_rows.get_mut(self.state.cursor_y) {
                    *w = false;
                }
                self.line_feed();
            }
            0x0D => {
                // CR
                self.state.pending_wrap = false;
                self.state.cursor_x = 0;
            }
            _ => {}
        }
    }

    fn hook(&mut self, _params: &vte::Params, _intermediates: &[u8], _ignore: bool, _action: char) {
    }
    fn put(&mut self, _byte: u8) {}
    fn unhook(&mut self) {}
    fn osc_dispatch(&mut self, params: &[&[u8]], _bell_terminated: bool) {
        if params.len() < 2 {
            return;
        }
        match params[0] {
            // OSC 0 / 2: 设置图标名 + 窗口/Tab 标题
            b"0" | b"2" => {
                if let Ok(title) = std::str::from_utf8(params[1]) {
                    self.state.pending_title = Some(title.to_string());
                }
            }
            // OSC 8: 超链接 `ESC ] 8 ; params ; uri ST`（uri 为空则关闭）
            b"8" => {
                if params.len() >= 3 {
                    if params[2].is_empty() {
                        self.state.active_hyperlink = None;
                    } else if let Ok(uri) = std::str::from_utf8(params[2]) {
                        self.state.active_hyperlink = Some(uri.to_string());
                    }
                }
            }
            // OSC 52: 剪贴板写入 `ESC ] 52 ; selection ; base64 ST`
            b"52" => {
                if params.len() >= 3 && params[2] != b"?" {
                    if let Some(decoded) = decode_base64(params[2]) {
                        if let Ok(text) = String::from_utf8(decoded) {
                            self.state.pending_clipboard = Some(text);
                        }
                    }
                }
            }
            // OSC 777: Tether 自定义命令 `ESC ] 777 ; tether-view ; <op> ; ... ST`
            b"777" => {
                if params.len() >= 3 && params[1] == b"tether-view" {
                    const MAX_PREVIEW_B64_BYTES: usize = 6 * 1024 * 1024;
                    match params[2] {
                        b"path" if params.len() >= 4 => {
                            if let Some(decoded) = decode_base64(params[3]) {
                                if let Ok(path) = String::from_utf8(decoded) {
                                    if !path.is_empty() {
                                        self.state
                                            .pending_previews
                                            .push(super::PreviewRequest::Path(path));
                                    }
                                }
                            }
                        }
                        b"begin" if params.len() >= 5 => {
                            let title = decode_base64(params[3])
                                .and_then(|d| String::from_utf8(d).ok())
                                .filter(|s| !s.is_empty())
                                .unwrap_or_else(|| "preview.md".to_string());
                            let is_bare_mermaid = params[4] == b"mmd";
                            self.state.osc_preview_acc =
                                Some((title, is_bare_mermaid, Vec::new()));
                        }
                        b"chunk" if params.len() >= 4 => {
                            if let Some((_, _, ref mut buf)) = self.state.osc_preview_acc {
                                if buf.len() + params[3].len() <= MAX_PREVIEW_B64_BYTES {
                                    buf.extend_from_slice(params[3]);
                                }
                            }
                        }
                        b"end" => {
                            if let Some((title, is_bare_mermaid, b64)) =
                                self.state.osc_preview_acc.take()
                            {
                                if let Some(decoded) = decode_base64(&b64) {
                                    if let Ok(content) = String::from_utf8(decoded) {
                                        self.state.pending_previews.push(
                                            super::PreviewRequest::Inline {
                                                title,
                                                content,
                                                is_bare_mermaid,
                                            },
                                        );
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    fn csi_dispatch(&mut self, params: &vte::Params, intermediates: &[u8], _ignore: bool, c: char) {
        let first_param = |idx: usize| -> i64 {
            params
                .iter()
                .nth(idx)
                .and_then(|p| p.first().copied())
                .map(|v| v as i64)
                .unwrap_or(0)
        };

        // DEC private modes: CSI ? Ps ; ... h (DECSET) / l (DECRST)
        if intermediates == [b'?'] {
            for param in params.iter() {
                let mode = param.first().copied().unwrap_or(0);
                match c {
                    'h' => self.decset(mode),
                    'l' => self.decrst(mode),
                    _ => {}
                }
            }
            return;
        }

        match c {
            'H' | 'f' => {
                // CUP: move cursor (1-based)
                let row = first_param(0).max(1);
                let col = first_param(1).max(1);
                self.state.cursor_y =
                    ((row as usize).saturating_sub(1)).min(self.rows.saturating_sub(1));
                self.state.cursor_x =
                    ((col as usize).saturating_sub(1)).min(self.cols.saturating_sub(1));
                self.state.pending_wrap = false;
            }
            'J' => {
                // ED: erase display
                let mode = first_param(0);
                let blank = self.state.blank();
                match mode {
                    0 => {
                        let start = self.state.cursor_y * self.cols + self.state.cursor_x;
                        if start < self.state.cells.len()
                            && self.state.cells[start].flags.0 & CellFlags::PLACEHOLDER.0 != 0
                            && start > 0
                        {
                            self.state.cells[start - 1] = blank;
                        }
                        for idx in start..self.state.cells.len() {
                            self.state.cells[idx] = blank;
                        }
                        for r in self.state.cursor_y..self.rows {
                            if let Some(w) = self.state.wrapped_rows.get_mut(r) {
                                *w = false;
                            }
                        }
                    }
                    1 => {
                        let end = (self.state.cursor_y * self.cols + self.state.cursor_x)
                            .min(self.state.cells.len().saturating_sub(1));
                        if end + 1 < self.state.cells.len()
                            && self.state.cells[end].flags.0 & CellFlags::WIDE.0 != 0
                        {
                            self.state.cells[end + 1] = blank;
                        }
                        for idx in 0..=end {
                            self.state.cells[idx] = blank;
                        }
                        for r in 0..self.state.cursor_y {
                            if let Some(w) = self.state.wrapped_rows.get_mut(r) {
                                *w = false;
                            }
                        }
                    }
                    2 | 3 => {
                        // 清空前先把整片屏幕 push 到 scrollback，否则 shell 的
                        // 周期性重绘（如 PowerShell 提示符重画、bash `clear` 之后）会
                        // 把所有历史吞掉，PageUp 完全无效。
                        if !self.state.alt_screen && self.state.max_scrollback > 0 {
                            for row_idx in 0..self.rows {
                                let start = row_idx * self.cols;
                                let end = start + self.cols;
                                let row: Vec<Cell> = self.state.cells[start..end].to_vec();
                                let wrapped = self
                                    .state
                                    .wrapped_rows
                                    .get(row_idx)
                                    .copied()
                                    .unwrap_or(false);
                                self.state.push_scrollback(row, wrapped);
                            }
                        }
                        for cell in self.state.cells.iter_mut() {
                            *cell = blank;
                        }
                        for w in self.state.wrapped_rows.iter_mut() {
                            *w = false;
                        }
                    }
                    _ => {}
                }
            }
            'K' => {
                // EL: erase line
                let mode = first_param(0);
                let row_start = self.state.cursor_y * self.cols;
                let cx = self.state.cursor_x.min(self.cols.saturating_sub(1));
                let blank = self.state.blank();
                match mode {
                    0 => {
                        let start = row_start + cx;
                        if start < self.state.cells.len()
                            && self.state.cells[start].flags.0 & CellFlags::PLACEHOLDER.0 != 0
                            && cx > 0
                        {
                            self.state.cells[start - 1] = blank;
                        }
                        for idx in start..(row_start + self.cols).min(self.state.cells.len()) {
                            self.state.cells[idx] = blank;
                        }
                        if let Some(w) = self.state.wrapped_rows.get_mut(self.state.cursor_y) {
                            *w = false;
                        }
                    }
                    1 => {
                        let end = (row_start + cx).min(self.state.cells.len().saturating_sub(1));
                        if cx + 1 < self.cols
                            && end + 1 < self.state.cells.len()
                            && self.state.cells[end].flags.0 & CellFlags::WIDE.0 != 0
                        {
                            self.state.cells[end + 1] = blank;
                        }
                        for idx in row_start..=end {
                            self.state.cells[idx] = blank;
                        }
                    }
                    2 => {
                        for idx in row_start..(row_start + self.cols).min(self.state.cells.len()) {
                            self.state.cells[idx] = blank;
                        }
                        if let Some(w) = self.state.wrapped_rows.get_mut(self.state.cursor_y) {
                            *w = false;
                        }
                    }
                    _ => {}
                }
            }
            'm' => {
                // SGR: flatten all param values and iterate greedily
                if params.is_empty() {
                    self.reset_sgr();
                    return;
                }
                let mut flat: Vec<u16> = Vec::new();
                for param in params.iter() {
                    for &v in param.iter() {
                        flat.push(v);
                    }
                }
                let mut i = 0;
                while i < flat.len() {
                    let code = flat[i] as i64;
                    match code {
                        38 => {
                            // fg extended: 38;5;N or 38;2;R;G;B
                            if i + 1 < flat.len() {
                                match flat[i + 1] {
                                    5 if i + 2 < flat.len() => {
                                        self.state.fg = indexed_to_color(flat[i + 2] as u8, &self.state.ansi);
                                        i += 3;
                                        continue;
                                    }
                                    2 if i + 4 < flat.len() => {
                                        self.state.fg = Color(
                                            ((flat[i + 2] as u32) << 16)
                                                | ((flat[i + 3] as u32) << 8)
                                                | (flat[i + 4] as u32),
                                        );
                                        i += 5;
                                        continue;
                                    }
                                    _ => {}
                                }
                            }
                        }
                        48 => {
                            // bg extended: 48;5;N or 48;2;R;G;B
                            if i + 1 < flat.len() {
                                match flat[i + 1] {
                                    5 if i + 2 < flat.len() => {
                                        self.state.bg = indexed_to_color(flat[i + 2] as u8, &self.state.ansi);
                                        i += 3;
                                        continue;
                                    }
                                    2 if i + 4 < flat.len() => {
                                        self.state.bg = Color(
                                            ((flat[i + 2] as u32) << 16)
                                                | ((flat[i + 3] as u32) << 8)
                                                | (flat[i + 4] as u32),
                                        );
                                        i += 5;
                                        continue;
                                    }
                                    _ => {}
                                }
                            }
                        }
                        _ => self.apply_sgr(code),
                    }
                    i += 1;
                }
            }
            'n' => {
                let mode = first_param(0);
                if mode == 6 {
                    let row = self.state.cursor_y + 1;
                    let col = self.state.cursor_x + 1;
                    let resp = format!("\x1b[{};{}R", row, col);
                    self.responses.extend_from_slice(resp.as_bytes());
                }
            }
            // Cursor movement
            'A' => {
                let n = first_param(0).max(1) as usize;
                self.state.cursor_y = self.state.cursor_y.saturating_sub(n);
                self.state.pending_wrap = false;
            }
            'B' => {
                let n = first_param(0).max(1) as usize;
                self.state.cursor_y = (self.state.cursor_y + n).min(self.rows.saturating_sub(1));
                self.state.pending_wrap = false;
            }
            'C' => {
                let n = first_param(0).max(1) as usize;
                self.state.cursor_x = (self.state.cursor_x + n).min(self.cols.saturating_sub(1));
                self.state.pending_wrap = false;
            }
            'D' => {
                let n = first_param(0).max(1) as usize;
                self.state.cursor_x = self.state.cursor_x.saturating_sub(n);
                self.state.pending_wrap = false;
            }
            'E' => {
                let n = first_param(0).max(1) as usize;
                self.state.cursor_y = (self.state.cursor_y + n).min(self.rows.saturating_sub(1));
                self.state.cursor_x = 0;
                self.state.pending_wrap = false;
            }
            'F' => {
                let n = first_param(0).max(1) as usize;
                self.state.cursor_y = self.state.cursor_y.saturating_sub(n);
                self.state.cursor_x = 0;
                self.state.pending_wrap = false;
            }
            'G' => {
                let col = first_param(0).max(1) as usize;
                self.state.cursor_x = (col - 1).min(self.cols.saturating_sub(1));
                self.state.pending_wrap = false;
            }
            'd' => {
                let row = first_param(0).max(1) as usize;
                self.state.cursor_y = (row - 1).min(self.rows.saturating_sub(1));
                self.state.pending_wrap = false;
            }
            's' => {
                if intermediates.is_empty() {
                    self.save_cursor();
                }
            }
            'u' => {
                if intermediates.is_empty() {
                    self.restore_cursor();
                }
            }
            'S' => {
                let n = first_param(0).max(1) as usize;
                for _ in 0..n {
                    self.scroll_up_one();
                }
            }
            'T' => {
                let n = first_param(0).max(1) as usize;
                for _ in 0..n {
                    self.scroll_down_one();
                }
            }
            // Insert/Delete Lines（遵守 DECSTBM 滚动区域，并同步 wrapped_rows）
            'L' => {
                let n = first_param(0).max(1) as usize;
                let top = self.state.scroll_top.min(self.rows.saturating_sub(1));
                let bottom = self.state.scroll_bottom.min(self.rows.saturating_sub(1));
                let cy = self.state.cursor_y;
                if cy >= top && cy <= bottom {
                    let insert_n = n.min(bottom - cy + 1);
                    let src_start = cy * self.cols;
                    let dst_start = (cy + insert_n) * self.cols;
                    let count = (bottom - cy + 1 - insert_n) * self.cols;
                    if count > 0 {
                        self.state
                            .cells
                            .copy_within(src_start..(src_start + count), dst_start);
                    }
                    let row_move = bottom - cy + 1 - insert_n;
                    if row_move > 0 && bottom < self.state.wrapped_rows.len() {
                        self.state
                            .wrapped_rows
                            .copy_within(cy..(cy + row_move), cy + insert_n);
                    }
                    let blank = self.state.blank();
                    for row in cy..(cy + insert_n) {
                        for col in 0..self.cols {
                            self.state.cells[row * self.cols + col] = blank;
                        }
                        if let Some(w) = self.state.wrapped_rows.get_mut(row) {
                            *w = false;
                        }
                    }
                    self.state.pending_wrap = false;
                }
            }
            'M' => {
                let n = first_param(0).max(1) as usize;
                let top = self.state.scroll_top.min(self.rows.saturating_sub(1));
                let bottom = self.state.scroll_bottom.min(self.rows.saturating_sub(1));
                let cy = self.state.cursor_y;
                if cy >= top && cy <= bottom {
                    let delete_n = n.min(bottom - cy + 1);
                    let src_start = (cy + delete_n) * self.cols;
                    let dst_start = cy * self.cols;
                    let count = (bottom + 1 - cy - delete_n) * self.cols;
                    if count > 0 {
                        self.state
                            .cells
                            .copy_within(src_start..(src_start + count), dst_start);
                    }
                    let row_move = bottom + 1 - cy - delete_n;
                    if row_move > 0 && bottom < self.state.wrapped_rows.len() {
                        self.state
                            .wrapped_rows
                            .copy_within((cy + delete_n)..(cy + delete_n + row_move), cy);
                    }
                    let blank = self.state.blank();
                    for row in (bottom + 1 - delete_n)..=bottom {
                        for col in 0..self.cols {
                            self.state.cells[row * self.cols + col] = blank;
                        }
                        if let Some(w) = self.state.wrapped_rows.get_mut(row) {
                            *w = false;
                        }
                    }
                    self.state.pending_wrap = false;
                }
            }
            // ICH: 在光标位置插入 N 个空白字符（右侧字符右移）
            '@' => {
                let n = first_param(0).max(1) as usize;
                let row_start = self.state.cursor_y * self.cols;
                let cx = self.state.cursor_x.min(self.cols);
                let insert_n = n.min(self.cols.saturating_sub(cx));
                if insert_n > 0 {
                    let src_start = row_start + cx;
                    let src_end = row_start + self.cols - insert_n;
                    self.state
                        .cells
                        .copy_within(src_start..src_end, src_start + insert_n);
                    let blank = self.state.blank();
                    for col in cx..(cx + insert_n) {
                        self.state.cells[row_start + col] = blank;
                    }
                }
            }
            // DCH: 删除光标位置起的 N 个字符（右侧字符左移）
            'P' => {
                let n = first_param(0).max(1) as usize;
                let row_start = self.state.cursor_y * self.cols;
                let cx = self.state.cursor_x.min(self.cols);
                let delete_n = n.min(self.cols.saturating_sub(cx));
                if delete_n > 0 {
                    let src_start = row_start + cx + delete_n;
                    let src_end = row_start + self.cols;
                    self.state
                        .cells
                        .copy_within(src_start..src_end, row_start + cx);
                    let blank = self.state.blank();
                    for col in (self.cols - delete_n)..self.cols {
                        self.state.cells[row_start + col] = blank;
                    }
                }
            }
            // ECH: 用空白擦除光标位置起的 N 个字符（不移动后续字符）
            'X' => {
                let n = first_param(0).max(1) as usize;
                let row_start = self.state.cursor_y * self.cols;
                let cx = self.state.cursor_x.min(self.cols);
                let erase_n = n.min(self.cols.saturating_sub(cx));
                let blank = self.state.blank();
                for col in cx..(cx + erase_n) {
                    self.state.cells[row_start + col] = blank;
                }
            }
            // DECSTBM: 设置上下滚动边距（1-based, inclusive）
            'r' => {
                if self.rows == 0 {
                    return;
                }
                let raw_top = first_param(0);
                let raw_bottom = first_param(1);
                let top = if raw_top <= 0 {
                    0
                } else {
                    (raw_top as usize - 1).min(self.rows - 1)
                };
                let bottom = if raw_bottom <= 0 {
                    self.rows - 1
                } else {
                    (raw_bottom as usize - 1).min(self.rows - 1)
                };
                if top < bottom {
                    self.state.scroll_top = top;
                    self.state.scroll_bottom = bottom;
                    self.state.cursor_x = 0;
                    self.state.cursor_y = 0;
                    self.state.pending_wrap = false;
                }
            }
            // DA1: 主设备属性应答（VT220 compatible）
            'c' => {
                if intermediates.is_empty() && first_param(0) == 0 {
                    self.responses.extend_from_slice(b"\x1b[?62;c");
                }
            }
            _ => {}
        }
    }

    fn esc_dispatch(&mut self, intermediates: &[u8], _ignore: bool, byte: u8) {
        if !intermediates.is_empty() {
            return;
        }
        match byte {
            b'7' => self.save_cursor(),    // DECSC
            b'8' => self.restore_cursor(), // DECRC
            b'D' => {
                self.state.pending_wrap = false;
                self.line_feed(); // IND
            }
            b'M' => {
                self.state.pending_wrap = false;
                self.reverse_index(); // RI
            }
            b'c' => self.reset_state(),    // RIS
            _ => {}
        }
    }
}

/// 零依赖 Base64 解码器（用于 OSC 52 剪贴板序列）。
fn decode_base64(input: &[u8]) -> Option<Vec<u8>> {
    let val = |b: u8| -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    };
    let clean: Vec<u8> = input
        .iter()
        .copied()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    let mut out = Vec::with_capacity(clean.len() * 3 / 4);
    for chunk in clean.chunks(4) {
        if chunk.len() < 2 {
            return None;
        }
        let a = val(chunk[0])?;
        let b = val(chunk[1])?;
        out.push((a << 2) | (b >> 4));
        if chunk.len() >= 3 && chunk[2] != b'=' {
            let c = val(chunk[2])?;
            out.push(((b & 0x0F) << 4) | (c >> 2));
            if chunk.len() == 4 && chunk[3] != b'=' {
                let d = val(chunk[3])?;
                out.push(((c & 0x03) << 6) | d);
            }
        }
    }
    Some(out)
}
