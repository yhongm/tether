//! Terminal grid: rows x cols 2D character buffer + cursor + scrollback history.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use parking_lot::Mutex;

use crate::terminal::cell::{Cell, Color};

mod color_utils;
mod performer;

use performer::GridPerformer;

fn remap_ansi(color: Color, old: &[Color; 16], new: &[Color; 16]) -> Color {
    for i in 0..16 {
        if color.0 == old[i].0 {
            return new[i];
        }
    }
    color
}

#[derive(Clone, Copy, Debug)]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
}

/// 终端内搜索匹配结果。
/// `abs_row` 为全局行号：`0..scrollback_len` 为历史行，`scrollback_len..` 为当前可见屏。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SearchMatch {
    pub abs_row: usize,
    pub col: usize,
    pub len: usize,
}

/// 由 `OSC 777;tether-view;...` 触发的终端内高清预览请求。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreviewRequest {
    /// 打开本地路径（由 GUI 端直接读取文件）。
    Path(String),
    /// 分块内联 UTF-8 内容（适用于 stdin 管道或 SSH 远端）。
    Inline {
        title: String,
        content: String,
        is_bare_mermaid: bool,
    },
}

pub struct Grid {
    state: Mutex<GridState>,
    parser: Mutex<vte::Parser>,
    responses: Mutex<Vec<u8>>,
}

pub(crate) struct GridState {
    pub(crate) size: Size,
    pub(crate) cells: Vec<Cell>,
    pub(crate) cursor_x: usize,
    pub(crate) cursor_y: usize,
    /// VT100 延迟换行标记：行尾最后一列写入后不立刻下移，待下一个可打印字符到达时才折行。
    pub(crate) pending_wrap: bool,
    pub(crate) fg: Color,
    pub(crate) bg: Color,
    pub(crate) bold: bool,
    pub(crate) dim: bool,
    pub(crate) italic: bool,
    pub(crate) underline: bool,
    pub(crate) strikethrough: bool,
    pub(crate) inverse: bool,
    pub(crate) default_fg: Color,
    pub(crate) default_bg: Color,
    /// 当前主题 16 色，SGR 30-37/90-97 与 38;5;0-15 都走这里。
    pub(crate) ansi: [Color; 16],
    pub(crate) alt_cells: Vec<Cell>,
    pub(crate) alt_screen: bool,
    pub(crate) saved_cursor_x: usize,
    pub(crate) saved_cursor_y: usize,
    pub(crate) saved_fg: Color,
    pub(crate) saved_bg: Color,
    pub(crate) saved_bold: bool,
    pub(crate) saved_dim: bool,
    pub(crate) saved_italic: bool,
    pub(crate) saved_underline: bool,
    pub(crate) saved_strikethrough: bool,
    pub(crate) saved_inverse: bool,
    pub(crate) cursor_visible: bool,
    pub(crate) bracketed_paste: bool,
    /// 同步输出模式（DEC Mode 2026）：应用批量重绘期间暂停闪烁。
    pub(crate) sync_output: bool,
    /// DECSTBM 上下滚动边距（0-based, inclusive）。
    pub(crate) scroll_top: usize,
    pub(crate) scroll_bottom: usize,
    /// 行级软换行标记（与当前屏幕行数对齐）：`true` 表示该行在行尾自动换行连接到下一行。
    pub(crate) wrapped_rows: Vec<bool>,
    /// 待推送到 UI 的 OSC 0/2 标题变更。
    pub(crate) pending_title: Option<String>,
    /// 待写入系统剪贴板的 OSC 52 文本。
    pub(crate) pending_clipboard: Option<String>,
    /// 待打开的 OSC 777;tether-view Markdown/Mermaid 预览请求队列。
    pub(crate) pending_previews: Vec<PreviewRequest>,
    /// 分块接收中的内联预览 `(title, is_bare_mermaid, base64_bytes)`。
    pub(crate) osc_preview_acc: Option<(String, bool, Vec<u8>)>,
    /// 当前激活的 OSC 8 超链接 URI（None 表示无）。
    pub(crate) active_hyperlink: Option<String>,
    /// 单元格级 OSC 8 超链接表：`(row, col) -> uri`。
    pub(crate) hyperlinks: HashMap<(usize, usize), String>,
    pub(crate) scrollback: VecDeque<Vec<Cell>>,
    pub(crate) scrollback_wrapped: VecDeque<bool>,
    pub(crate) max_scrollback: usize,
    pub(crate) scroll_offset: usize,
    pub(crate) dirty: bool,
    /// 鼠标跟踪模式（0=关闭, 1000=点击, 1002=拖动, 1003=移动）。
    pub(crate) mouse_tracking_mode: u16,
    /// 缓存的 snapshot：dirty=false 时直接返回 Arc clone（零分配），
    /// dirty=true 时重建并缓存。所有修改 GridState 的操作都设 dirty=true，
    /// 保证缓存不会返回过期数据。
    snapshot_cache: Option<Arc<Vec<Vec<Cell>>>>,
}

impl GridState {
    fn blank(&self) -> Cell {
        Cell::empty(self.default_fg, self.default_bg)
    }

    pub(crate) fn push_scrollback(&mut self, row: Vec<Cell>, wrapped: bool) {
        if self.max_scrollback == 0 {
            return;
        }
        self.scrollback.push_back(row);
        self.scrollback_wrapped.push_back(wrapped);
        while self.scrollback.len() > self.max_scrollback {
            self.scrollback.pop_front();
            self.scrollback_wrapped.pop_front();
        }
    }

    /// 从内部状态构建完整 snapshot（含 scrollback 拼接）。
    fn build_snapshot(&self) -> Vec<Vec<Cell>> {
        let cols = self.size.cols as usize;
        let rows_count = self.size.rows as usize;
        let mut rows = Vec::with_capacity(rows_count);

        if self.scroll_offset > 0 && !self.alt_screen {
            let sb_len = self.scrollback.len();
            let offset = self.scroll_offset.min(sb_len);
            let start = sb_len - offset;
            for row_idx in start..sb_len {
                rows.push(self.scrollback[row_idx].clone());
            }
            let visible_rows = rows_count.saturating_sub(rows.len());
            for row_idx in 0..visible_rows {
                let mut row = Vec::with_capacity(cols);
                for col_idx in 0..cols {
                    let idx = row_idx * cols + col_idx;
                    row.push(self.cells[idx]);
                }
                rows.push(row);
            }
        } else {
            for row_idx in 0..rows_count {
                let mut row = Vec::with_capacity(cols);
                for col_idx in 0..cols {
                    let idx = row_idx * cols + col_idx;
                    row.push(self.cells[idx]);
                }
                rows.push(row);
            }
        }
        rows
    }
}

impl Grid {
    pub fn new(size: Size, scrollback: usize) -> Self {
        Self::new_with_defaults(size, scrollback, Color::WHITE, Color::BLACK)
    }

    pub fn new_with_defaults(
        size: Size,
        scrollback: usize,
        default_fg: Color,
        default_bg: Color,
    ) -> Self {
        let total = size.rows as usize * size.cols as usize;
        let blank = Cell::empty(default_fg, default_bg);
        let state = GridState {
            size,
            cells: vec![blank; total],
            cursor_x: 0,
            cursor_y: 0,
            pending_wrap: false,
            fg: default_fg,
            bg: default_bg,
            bold: false,
            dim: false,
            italic: false,
            underline: false,
            strikethrough: false,
            inverse: false,
            default_fg,
            default_bg,
            ansi: color_utils::DEFAULT_ANSI,
            alt_cells: Vec::new(),
            alt_screen: false,
            saved_cursor_x: 0,
            saved_cursor_y: 0,
            saved_fg: default_fg,
            saved_bg: default_bg,
            saved_bold: false,
            saved_dim: false,
            saved_italic: false,
            saved_underline: false,
            saved_strikethrough: false,
            saved_inverse: false,
            cursor_visible: true,
            bracketed_paste: false,
            sync_output: false,
            scroll_top: 0,
            scroll_bottom: (size.rows as usize).saturating_sub(1),
            wrapped_rows: vec![false; size.rows as usize],
            pending_title: None,
            pending_clipboard: None,
            pending_previews: Vec::new(),
            osc_preview_acc: None,
            active_hyperlink: None,
            hyperlinks: HashMap::new(),
            scrollback: VecDeque::new(),
            scrollback_wrapped: VecDeque::new(),
            max_scrollback: scrollback,
            scroll_offset: 0,
            dirty: true,
            mouse_tracking_mode: 0,
            snapshot_cache: None,
        };
        Self {
            state: Mutex::new(state),
            parser: Mutex::new(vte::Parser::new()),
            responses: Mutex::new(Vec::new()),
        }
    }

    pub fn set_theme_defaults(&self, fg: Color, bg: Color) {
        let mut state = self.state.lock();
        let old_fg = state.default_fg;
        let old_bg = state.default_bg;
        state.default_fg = fg;
        state.default_bg = bg;
        // 同步更新当前画笔与已保存画笔，防止首屏输出（PowerShell 横幅 / SSH MOTD）
        // 在首个 `CSI 0 m` 前以旧的 `0x000000` 纯黑背景写入！
        if state.fg.0 == old_fg.0 || state.fg.0 == 0xFFFFFF {
            state.fg = fg;
        }
        if state.bg.0 == old_bg.0 || state.bg.0 == 0x000000 {
            state.bg = bg;
        }
        if state.saved_fg.0 == old_fg.0 {
            state.saved_fg = fg;
        }
        if state.saved_bg.0 == old_bg.0 {
            state.saved_bg = bg;
        }
        for cell in state.cells.iter_mut() {
            if cell.fg.0 == old_fg.0 {
                cell.fg = fg;
            }
            if cell.bg.0 == old_bg.0 {
                cell.bg = bg;
            }
        }
        for cell in state.alt_cells.iter_mut() {
            if cell.fg.0 == old_fg.0 {
                cell.fg = fg;
            }
            if cell.bg.0 == old_bg.0 {
                cell.bg = bg;
            }
        }
        for row in state.scrollback.iter_mut() {
            for cell in row.iter_mut() {
                if cell.fg.0 == old_fg.0 {
                    cell.fg = fg;
                }
                if cell.bg.0 == old_bg.0 {
                    cell.bg = bg;
                }
            }
        }
        state.dirty = true;
        state.snapshot_cache = None;
    }

    /// 切换主题 16 色，并把已画出的旧 ANSI 色映射到新色板。
    pub fn set_theme_ansi(&self, ansi: [Color; 16]) {
        let mut state = self.state.lock();
        let old = state.ansi;
        if old == ansi {
            return;
        }
        state.fg = remap_ansi(state.fg, &old, &ansi);
        state.bg = remap_ansi(state.bg, &old, &ansi);
        state.saved_fg = remap_ansi(state.saved_fg, &old, &ansi);
        state.saved_bg = remap_ansi(state.saved_bg, &old, &ansi);
        for cell in state.cells.iter_mut() {
            cell.fg = remap_ansi(cell.fg, &old, &ansi);
            cell.bg = remap_ansi(cell.bg, &old, &ansi);
        }
        for cell in state.alt_cells.iter_mut() {
            cell.fg = remap_ansi(cell.fg, &old, &ansi);
            cell.bg = remap_ansi(cell.bg, &old, &ansi);
        }
        for row in state.scrollback.iter_mut() {
            for cell in row.iter_mut() {
                cell.fg = remap_ansi(cell.fg, &old, &ansi);
                cell.bg = remap_ansi(cell.bg, &old, &ansi);
            }
        }
        state.ansi = ansi;
        state.dirty = true;
        state.snapshot_cache = None;
    }

    pub fn theme_defaults(&self) -> (Color, Color) {
        let state = self.state.lock();
        (state.default_fg, state.default_bg)
    }

    pub fn size(&self) -> Size {
        self.state.lock().size
    }

    pub fn resize(&self, new_size: Size) {
        let mut state = self.state.lock();
        let old_cols = state.size.cols as usize;
        let old_rows = state.size.rows as usize;
        let new_cols = new_size.cols as usize;
        let new_rows = new_size.rows as usize;

        let blank = state.blank();
        let mut new_cells = vec![blank; new_rows * new_cols];

        let copy_rows = old_rows.min(new_rows);
        let copy_cols = old_cols.min(new_cols);

        if !state.alt_screen && old_cols != new_cols && old_cols > 0 && new_cols > 0 {
            // Soft-wrap Reflow：联合 scrollback 与当前屏，按 wrapped 标记还原逻辑行后统一按 new_cols 重排
            // （避免分屏/缩窄时滚入 scrollback 的历史行在恢复宽屏后仍停留在旧列宽断行）
            // 同时精确追踪光标所在逻辑行与列偏移，确保缩放后 cursor_x/cursor_y 严格跟随原提示符！
            let old_cursor_y = state.cursor_y.min(old_rows.saturating_sub(1));
            let old_cursor_x = state.cursor_x.min(old_cols.saturating_sub(1));
            let mut cursor_logical: Option<(usize, usize)> = None;

            let mut logical_lines: Vec<Vec<Cell>> = Vec::new();
            let mut current: Vec<Cell> = Vec::new();

            let append_row = |slice: &[Cell],
                              is_wrapped: bool,
                              current: &mut Vec<Cell>,
                              logical_lines: &mut Vec<Vec<Cell>>| {
                if is_wrapped {
                    current.extend_from_slice(slice);
                } else {
                    // 仅对逻辑行尾裁掉空白 padding
                    let trimmed_len = slice
                        .iter()
                        .rposition(|c| {
                            c.character != ' '
                                || c.flags.0 & crate::terminal::cell::CellFlags::PLACEHOLDER.0 != 0
                        })
                        .map(|i| i + 1)
                        .unwrap_or(0);
                    current.extend_from_slice(&slice[..trimmed_len]);
                    logical_lines.push(std::mem::take(current));
                }
            };

            let old_scrollback = std::mem::take(&mut state.scrollback);
            let old_sb_wrapped = std::mem::take(&mut state.scrollback_wrapped);
            for (idx, sb_row) in old_scrollback.iter().enumerate() {
                let is_wrapped = old_sb_wrapped.get(idx).copied().unwrap_or(false);
                append_row(sb_row, is_wrapped, &mut current, &mut logical_lines);
            }
            for row in 0..old_rows {
                let start = row * old_cols;
                let end = (start + old_cols).min(state.cells.len());
                let slice = &state.cells[start..end];
                if row == old_cursor_y {
                    cursor_logical = Some((logical_lines.len(), current.len() + old_cursor_x));
                }
                let is_wrapped = state.wrapped_rows.get(row).copied().unwrap_or(false);
                append_row(slice, is_wrapped, &mut current, &mut logical_lines);
            }
            if !current.is_empty() {
                logical_lines.push(current);
            }
            // 去掉末尾纯空逻辑行，但绝不删掉光标所在行及其之前的行
            let keep_min_len = cursor_logical.map(|(li, _)| li + 1).unwrap_or(0);
            while logical_lines.len() > keep_min_len
                && logical_lines.last().map_or(false, |l| l.is_empty())
            {
                logical_lines.pop();
            }

            let mut physical_rows: Vec<(Vec<Cell>, bool)> = Vec::new();
            let mut new_cursor_phys_row: Option<usize> = None;
            let mut new_cursor_x: usize = 0;

            for (line_idx, line) in logical_lines.into_iter().enumerate() {
                let is_cursor_line = cursor_logical.map_or(false, |(li, _)| li == line_idx);
                let cursor_col = cursor_logical.map(|(_, col)| col).unwrap_or(0);

                if line.is_empty() {
                    if is_cursor_line {
                        new_cursor_phys_row = Some(physical_rows.len());
                        new_cursor_x = cursor_col.min(new_cols.saturating_sub(1));
                    }
                    physical_rows.push((vec![blank; new_cols], false));
                    continue;
                }
                let mut idx = 0;
                while idx < line.len() {
                    let row_start = idx;
                    let mut row_buf = vec![blank; new_cols];
                    let mut col = 0;
                    while idx < line.len() && col < new_cols {
                        let cell = line[idx];
                        let is_wide =
                            cell.flags.0 & crate::terminal::cell::CellFlags::WIDE.0 != 0;
                        if is_wide && col + 1 >= new_cols {
                            if col == 0 {
                                // 极窄窗口（new_cols == 1）无法容纳 2 列宽字符，强制前进防止死循环 OOM
                                row_buf[col] = cell;
                                idx += 1;
                                if idx < line.len()
                                    && line[idx].flags.0
                                        & crate::terminal::cell::CellFlags::PLACEHOLDER.0
                                        != 0
                                {
                                    idx += 1;
                                }
                            }
                            break;
                        }
                        row_buf[col] = cell;
                        col += 1;
                        idx += 1;
                        if is_wide && idx < line.len() {
                            row_buf[col] = line[idx];
                            col += 1;
                            idx += 1;
                        }
                    }
                    let wrapped = idx < line.len();
                    if is_cursor_line && new_cursor_phys_row.is_none() {
                        if cursor_col >= row_start && (cursor_col < idx || !wrapped) {
                            let rel = cursor_col - row_start;
                            if rel >= new_cols && !wrapped {
                                // 光标原本在逻辑行尾空白处，且新行恰好排满：落到下一空行第 0 列或本行末尾
                                new_cursor_phys_row = Some(physical_rows.len());
                                new_cursor_x = new_cols.saturating_sub(1);
                            } else {
                                new_cursor_phys_row = Some(physical_rows.len());
                                new_cursor_x = rel.min(new_cols.saturating_sub(1));
                            }
                        }
                    }
                    physical_rows.push((row_buf, wrapped));
                }
            }

            let overflow = physical_rows.len().saturating_sub(new_rows);
            if overflow > 0 {
                for (row_buf, wrapped) in physical_rows.drain(..overflow) {
                    state.push_scrollback(row_buf, wrapped);
                }
            }
            state.scroll_offset = state.scroll_offset.min(state.scrollback.len());

            let mut new_wrapped = vec![false; new_rows];
            for (r, (row_buf, wrapped)) in physical_rows.into_iter().enumerate() {
                let dst_start = r * new_cols;
                new_cells[dst_start..dst_start + new_cols].copy_from_slice(&row_buf);
                new_wrapped[r] = wrapped;
            }
            state.wrapped_rows = new_wrapped;
            if let Some(phys_r) = new_cursor_phys_row {
                state.cursor_y = phys_r.saturating_sub(overflow).min(new_rows.saturating_sub(1));
                state.cursor_x = new_cursor_x.min(new_cols.saturating_sub(1));
            } else {
                state.cursor_x = state.cursor_x.min(new_cols.saturating_sub(1));
                state.cursor_y = state.cursor_y.min(new_rows.saturating_sub(1));
            }
        } else {
            // 逐行 slice copy，比嵌套 for 循环快（memcpy vs 逐元素赋值）
            for row in 0..copy_rows {
                let src_start = row * old_cols;
                let dst_start = row * new_cols;
                new_cells[dst_start..dst_start + copy_cols]
                    .copy_from_slice(&state.cells[src_start..src_start + copy_cols]);
            }
            let mut new_wrapped = vec![false; new_rows];
            for row in 0..copy_rows {
                new_wrapped[row] = state.wrapped_rows.get(row).copied().unwrap_or(false);
            }
            state.wrapped_rows = new_wrapped;
            state.cursor_x = state.cursor_x.min(new_cols.saturating_sub(1));
            state.cursor_y = state.cursor_y.min(new_rows.saturating_sub(1));
        }

        state.cells = new_cells;
        state.pending_wrap = false;
        state.scroll_top = 0;
        state.scroll_bottom = new_rows.saturating_sub(1);
        state.size = new_size;
        state.dirty = true;
        state.snapshot_cache = None;
    }

    pub fn advance(&self, bytes: &[u8]) {
        let mut state = self.state.lock();
        let mut parser = self.parser.lock();
        let mut responses = self.responses.lock();
        let cols = state.size.cols as usize;
        let rows = state.size.rows as usize;
        let mut performer = GridPerformer {
            state: &mut state,
            cols,
            rows,
            responses: &mut responses,
        };
        for &b in bytes {
            parser.advance(&mut performer, b);
        }
        performer.state.dirty = true;
        performer.state.snapshot_cache = None;
    }

    /// 返回 grid snapshot 的 Arc 引用。
    /// dirty=false 时返回缓存（Arc clone = 原子计数+1，零堆分配），
    /// dirty=true 时重建并缓存。调用方拿到后直接 `&rows` 即可当作 `&[Vec<Cell>]`。
    pub fn snapshot(&self) -> Arc<Vec<Vec<Cell>>> {
        let mut state = self.state.lock();
        if !state.dirty {
            if let Some(ref cache) = state.snapshot_cache {
                return Arc::clone(cache);
            }
        }
        let snap = Arc::new(state.build_snapshot());
        state.snapshot_cache = Some(Arc::clone(&snap));
        snap
    }

    pub fn dirty(&self) -> bool {
        self.state.lock().dirty
    }

    pub fn clear_dirty(&self) {
        let mut state = self.state.lock();
        state.dirty = false;
        // 保留 snapshot_cache：下一帧 dirty=false 时直接复用
    }

    pub fn cursor(&self) -> (usize, usize) {
        let state = self.state.lock();
        (state.cursor_x, state.cursor_y)
    }

    pub fn cursor_visible(&self) -> bool {
        self.state.lock().cursor_visible
    }

    pub fn bracketed_paste(&self) -> bool {
        self.state.lock().bracketed_paste
    }

    /// 同步输出模式（DEC Mode 2026）是否开启。
    pub fn sync_output(&self) -> bool {
        self.state.lock().sync_output
    }

    /// 当前 DECSTBM 滚动区域（0-based, inclusive）。
    pub fn scroll_region(&self) -> (usize, usize) {
        let state = self.state.lock();
        (state.scroll_top, state.scroll_bottom)
    }

    /// 取出并清空待推送的 OSC 0/2 标题变更。
    pub fn take_title(&self) -> Option<String> {
        self.state.lock().pending_title.take()
    }

    /// 取出并清空待写入系统剪贴板的 OSC 52 文本。
    pub fn take_clipboard(&self) -> Option<String> {
        self.state.lock().pending_clipboard.take()
    }

    /// 取出并清空待处理的 OSC 777;tether-view Markdown/Mermaid 预览请求。
    pub fn take_previews(&self) -> Vec<PreviewRequest> {
        std::mem::take(&mut self.state.lock().pending_previews)
    }

    /// 查询指定可见屏单元格 `(col, row)` 上的 OSC 8 超链接 URI。
    pub fn hyperlink_at(&self, col: usize, row: usize) -> Option<String> {
        self.state.lock().hyperlinks.get(&(row, col)).cloned()
    }

    pub fn scroll_up(&self, n: usize) {
        let mut state = self.state.lock();
        if state.alt_screen {
            return;
        }
        state.scroll_offset = (state.scroll_offset + n).min(state.scrollback.len());
        state.dirty = true;
        state.snapshot_cache = None;
    }

    pub fn scroll_down(&self, n: usize) {
        let mut state = self.state.lock();
        state.scroll_offset = state.scroll_offset.saturating_sub(n);
        state.dirty = true;
        state.snapshot_cache = None;
    }

    /// 直接设置回滚偏移（用于拖动终端右侧胶囊滚动条）。
    pub fn set_scroll_offset(&self, offset: usize) {
        let mut state = self.state.lock();
        if state.alt_screen {
            return;
        }
        let next = offset.min(state.scrollback.len());
        if state.scroll_offset != next {
            state.scroll_offset = next;
            state.dirty = true;
            state.snapshot_cache = None;
        }
    }

    /// 一键回到底部最新输出。
    pub fn scroll_to_bottom(&self) {
        self.set_scroll_offset(0);
    }

    pub fn scroll_offset(&self) -> usize {
        self.state.lock().scroll_offset
    }

    pub fn scrollback_len(&self) -> usize {
        self.state.lock().scrollback.len()
    }

    pub fn alt_screen(&self) -> bool {
        self.state.lock().alt_screen
    }

    pub fn scrollback_snapshot(&self) -> Vec<Vec<Cell>> {
        self.state.lock().scrollback.iter().cloned().collect()
    }

    /// 在 `scrollback + 当前屏` 中搜索子串，返回所有匹配项（按行/列顺序）。
    /// 正确跳过宽字符的 `PLACEHOLDER` 单元格，返回的 `col` 与 `len` 均为 cell 列索引/宽度。
    pub fn search(&self, query: &str, case_sensitive: bool) -> Vec<SearchMatch> {
        if query.is_empty() {
            return Vec::new();
        }
        let needle = if case_sensitive {
            query.to_string()
        } else {
            query.to_lowercase()
        };
        let state = self.state.lock();
        let cols = state.size.cols as usize;
        let rows = state.size.rows as usize;
        let sb_len = state.scrollback.len();
        let mut matches = Vec::new();

        let search_row = |cells: &[Cell], abs_row: usize, out: &mut Vec<SearchMatch>| {
            let mut text = String::with_capacity(cells.len());
            let mut col_map: Vec<usize> = Vec::with_capacity(cells.len());
            for (col, cell) in cells.iter().enumerate() {
                if cell.flags.0 & crate::terminal::cell::CellFlags::PLACEHOLDER.0 != 0 {
                    continue;
                }
                let ch = if case_sensitive {
                    cell.character
                } else {
                    cell.character.to_lowercase().next().unwrap_or(cell.character)
                };
                text.push(ch);
                col_map.push(col);
            }
            let mut start_byte = 0;
            while let Some(rel) = text[start_byte..].find(&needle) {
                let abs_byte = start_byte + rel;
                let char_idx = text[..abs_byte].chars().count();
                let match_chars = needle.chars().count();
                if let Some(&col) = col_map.get(char_idx) {
                    let end_col = col_map
                        .get(char_idx + match_chars.saturating_sub(1))
                        .copied()
                        .unwrap_or(col);
                    out.push(SearchMatch {
                        abs_row,
                        col,
                        len: end_col.saturating_sub(col) + 1,
                    });
                }
                let step = text[abs_byte..]
                    .chars()
                    .next()
                    .map(|c| c.len_utf8())
                    .unwrap_or(1);
                start_byte = abs_byte + step;
            }
        };

        for (i, sb_row) in state.scrollback.iter().enumerate() {
            search_row(sb_row, i, &mut matches);
        }
        for r in 0..rows {
            let start = r * cols;
            let end = (start + cols).min(state.cells.len());
            search_row(&state.cells[start..end], sb_len + r, &mut matches);
        }
        matches
    }

    /// 滚动视口使指定全局行号 `abs_row` 处于可见区域内。
    pub fn scroll_to_match(&self, abs_row: usize) {
        let mut state = self.state.lock();
        if state.alt_screen {
            return;
        }
        let sb_len = state.scrollback.len();
        if abs_row >= sb_len {
            state.scroll_offset = 0;
        } else {
            state.scroll_offset = (sb_len - abs_row).min(sb_len);
        }
        state.dirty = true;
        state.snapshot_cache = None;
    }

    pub fn take_responses(&self) -> Vec<u8> {
        let mut resp = self.responses.lock();
        std::mem::take(&mut *resp)
    }

    pub fn advance_and_take_responses(&self, bytes: &[u8]) -> Vec<u8> {
        let mut state = self.state.lock();
        let mut parser = self.parser.lock();
        let mut responses = self.responses.lock();
        let cols = state.size.cols as usize;
        let rows = state.size.rows as usize;
        let mut performer = GridPerformer {
            state: &mut state,
            cols,
            rows,
            responses: &mut responses,
        };
        for &b in bytes {
            parser.advance(&mut performer, b);
        }
        performer.state.dirty = true;
        performer.state.snapshot_cache = None;
        std::mem::take(&mut *responses)
    }

    /// 鼠标跟踪模式是否启用（1000/1002/1003 任一）。
    pub fn mouse_tracking_enabled(&self) -> bool {
        self.state.lock().mouse_tracking_mode != 0
    }

    /// 当前鼠标跟踪模式编号（0=关闭, 1000/1002/1003）。
    pub fn mouse_tracking_mode(&self) -> u16 {
        self.state.lock().mouse_tracking_mode
    }

    /// 编码鼠标事件为 SGR 鼠标报告序列（CSI < button ; col ; row M/m）。
    /// 仅在鼠标跟踪模式启用时调用。
    ///
    /// - `button`: 按钮编号（0=左键, 1=中键, 2=右键, 3=释放）
    /// - `col`/`row`: 1-based cell 坐标
    /// - `pressed`: true=按下(M), false=释放(m)
    pub fn encode_mouse_event(
        &self,
        button: u8,
        col: u16,
        row: u16,
        pressed: bool,
    ) -> Option<Vec<u8>> {
        let mode = self.mouse_tracking_mode();
        if mode == 0 {
            return None;
        }
        // SGR 编码：CSI < button ; col ; row M/m
        // button: 0=左键按下, 1=中键, 2=右键, 3=释放
        let suffix = if pressed { 'M' } else { 'm' };
        let msg = format!("\x1b[<{button};{col};{row}{suffix}");
        Some(msg.into_bytes())
    }
}

#[cfg(test)]
mod tests;
