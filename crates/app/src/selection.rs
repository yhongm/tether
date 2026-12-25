//! 鼠标框选状态与单词边界辅助。

use tether_core::terminal::cell::{Cell, CellFlags};

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '/' | '\\' | ':') || !c.is_ascii()
}

/// 在指定行与列位置计算单词的 `[start_col, end_col]` 闭区间（用于双击选词）。
pub fn word_bounds_at(row: &[Cell], col: usize) -> (usize, usize) {
    if row.is_empty() {
        return (0, 0);
    }
    let mut c = col.min(row.len() - 1);
    if row[c].flags.0 & CellFlags::PLACEHOLDER.0 != 0 && c > 0 {
        c -= 1;
    }
    if !is_word_char(row[c].character) {
        return (c, c);
    }
    let mut start = c;
    while start > 0 {
        let prev = row[start - 1];
        if prev.flags.0 & CellFlags::PLACEHOLDER.0 != 0 {
            start -= 1;
            continue;
        }
        if is_word_char(prev.character) {
            start -= 1;
        } else {
            break;
        }
    }
    let mut end = c;
    while end + 1 < row.len() {
        let next = row[end + 1];
        if next.flags.0 & CellFlags::PLACEHOLDER.0 != 0 {
            end += 1;
            continue;
        }
        if is_word_char(next.character) {
            end += 1;
        } else {
            break;
        }
    }
    (start, end)
}

/// 在指定行与列位置识别 `http://` 或 `https://` URL（用于 Ctrl+点击打开）。
pub fn url_at(row: &[Cell], col: usize) -> Option<String> {
    if row.is_empty() {
        return None;
    }
    let c = col.min(row.len() - 1);
    if row[c].character.is_whitespace() {
        return None;
    }
    let mut start = c;
    while start > 0 {
        let prev = row[start - 1];
        if prev.flags.0 & CellFlags::PLACEHOLDER.0 != 0 || !prev.character.is_whitespace() {
            start -= 1;
        } else {
            break;
        }
    }
    let mut end = c;
    while end + 1 < row.len() {
        let next = row[end + 1];
        if next.flags.0 & CellFlags::PLACEHOLDER.0 != 0 || !next.character.is_whitespace() {
            end += 1;
        } else {
            break;
        }
    }
    let mut s: String = row[start..=end]
        .iter()
        .filter(|cell| cell.flags.0 & CellFlags::PLACEHOLDER.0 == 0)
        .map(|cell| cell.character)
        .collect();
    // 剥离常见的包裹/句尾标点
    s = s.trim_start_matches(|ch| matches!(ch, '(' | '[' | '<' | '"' | '\'')).to_string();
    s = s
        .trim_end_matches(|ch| matches!(ch, '.' | ',' | ';' | ':' | ')' | ']' | '>' | '"' | '\''))
        .to_string();
    if (s.starts_with("https://") || s.starts_with("http://")) && s.len() > 8 {
        Some(s)
    } else {
        None
    }
}

/// 在指定行与列位置识别 `.md` / `.markdown` / `.mmd` / `.mermaid` 文件路径（用于 Ctrl+点击分屏预览）。
/// 自动剥离引号、括号、行号后缀（如 `#L12` / `:12:3`）与句尾标点。
pub fn md_path_at(row: &[Cell], col: usize) -> Option<String> {
    if row.is_empty() {
        return None;
    }
    let c = col.min(row.len() - 1);
    if row[c].character.is_whitespace() {
        return None;
    }
    let mut start = c;
    while start > 0 {
        let prev = row[start - 1];
        if prev.flags.0 & CellFlags::PLACEHOLDER.0 != 0 || !prev.character.is_whitespace() {
            start -= 1;
        } else {
            break;
        }
    }
    let mut end = c;
    while end + 1 < row.len() {
        let next = row[end + 1];
        if next.flags.0 & CellFlags::PLACEHOLDER.0 != 0 || !next.character.is_whitespace() {
            end += 1;
        } else {
            break;
        }
    }
    let raw: String = row[start..=end]
        .iter()
        .filter(|cell| cell.flags.0 & CellFlags::PLACEHOLDER.0 == 0)
        .map(|cell| cell.character)
        .collect();

    let mut s = raw
        .trim_start_matches(|ch| matches!(ch, '(' | '[' | '<' | '"' | '\'' | '`'))
        .trim_end_matches(|ch| matches!(ch, ',' | ';' | ')' | ']' | '>' | '"' | '\'' | '`'));

    // 剥离 `#L12-L34` 或 `file://` 前缀
    if let Some(rest) = s.strip_prefix("file:///") {
        s = rest;
    } else if let Some(rest) = s.strip_prefix("file://") {
        s = rest;
    }
    if let Some(hash) = s.find('#') {
        s = &s[..hash];
    }
    // 剥离尾部 `:line` 或 `:line:col`（保留 Windows 盘符 `C:`）
    while let Some(pos) = s.rfind(':') {
        if pos <= 1 {
            break;
        }
        let tail = &s[pos + 1..];
        if !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit()) {
            s = &s[..pos];
        } else {
            break;
        }
    }
    let s = s.trim_end_matches('.');
    let lower = s.to_ascii_lowercase();
    if lower.ends_with(".md")
        || lower.ends_with(".markdown")
        || lower.ends_with(".mmd")
        || lower.ends_with(".mermaid")
    {
        Some(s.to_string())
    } else {
        None
    }
}

/// 鼠标框选状态。按下左键开始选择（按住期间可拖动），松开后保持选中。
/// `start` 是按下时的 cell 坐标，`end` 是当前/松开时的 cell 坐标（拖动时更新）。
#[derive(Clone, Copy, Debug, Default)]
pub struct Selection {
    pub start: (usize, usize),
    pub end: (usize, usize),
    #[allow(dead_code)]
    pub active: bool,
}

impl Selection {
    /// 按阅读顺序（先比较 row，再比较 col）返回 `(start, end)`。
    pub fn ordered(&self) -> ((usize, usize), (usize, usize)) {
        let (sx, sy) = self.start;
        let (ex, ey) = self.end;
        if (sy, sx) <= (ey, ex) {
            ((sx, sy), (ex, ey))
        } else {
            ((ex, ey), (sx, sy))
        }
    }

    /// 兼容现有调用方，返回按阅读顺序规范化的 `(start, end)`。
    pub fn normalized(&self) -> ((usize, usize), (usize, usize)) {
        self.ordered()
    }

    /// 返回指定行在流式选区中的列闭区间 `[start_col, end_col]`。
    pub fn line_bounds(&self, row: usize, cols: usize) -> Option<(usize, usize)> {
        if cols == 0 {
            return None;
        }
        let ((x0, y0), (x1, y1)) = self.ordered();
        if row < y0 || row > y1 {
            return None;
        }
        let last_col = cols - 1;
        let (start_col, end_col) = if y0 == y1 {
            (x0.min(last_col), x1.min(last_col))
        } else if row == y0 {
            (x0.min(last_col), last_col)
        } else if row == y1 {
            (0, x1.min(last_col))
        } else {
            (0, last_col)
        };
        if start_col <= end_col {
            Some((start_col, end_col))
        } else {
            None
        }
    }

    #[allow(dead_code)]
    pub fn contains(&self, col: usize, row: usize) -> bool {
        let ((x0, y0), (x1, y1)) = self.ordered();
        if row < y0 || row > y1 {
            return false;
        }
        if y0 == y1 {
            col >= x0 && col <= x1
        } else if row == y0 {
            col >= x0
        } else if row == y1 {
            col <= x1
        } else {
            true
        }
    }
}

/// 从终端屏幕文本行推断当前工作目录（用于解析 Ctrl+Click 的相对 `.md`/`.mmd` 路径）。
///
/// 优先从点击行向上找最近的目录线索（兼容 PowerShell `目录:`/`Directory:` 头、
/// `PS <dir>>`、CMD `<dir>>`）；若上方未找到（例如长列表把目录头顶出屏幕），
/// 再从底部向上找当前活跃提示符。
pub fn detect_terminal_cwd(rows: &[Vec<Cell>], clicked_row: usize) -> Option<std::path::PathBuf> {
    if rows.is_empty() {
        return None;
    }
    let start = clicked_row.min(rows.len() - 1);
    for r in (0..=start).rev() {
        if let Some(p) = extract_dir_from_row(&rows[r]) {
            return Some(p);
        }
    }
    for r in ((start + 1)..rows.len()).rev() {
        if let Some(p) = extract_dir_from_row(&rows[r]) {
            return Some(p);
        }
    }
    None
}

fn extract_dir_from_row(row: &[Cell]) -> Option<std::path::PathBuf> {
    let mut s = String::with_capacity(row.len());
    for c in row {
        if c.flags.0 & CellFlags::PLACEHOLDER.0 == 0 {
            s.push(c.character);
        }
    }
    let line = s.trim();
    if line.is_empty() {
        return None;
    }

    let check = |cand: &str| -> Option<std::path::PathBuf> {
        let trimmed = cand.trim().trim_end_matches(|ch| ch == '\\' && cand.len() > 3);
        if trimmed.is_empty() {
            return None;
        }
        let pb = std::path::PathBuf::from(trimmed);
        if pb.is_absolute() && pb.is_dir() {
            Some(pb)
        } else {
            None
        }
    };

    // 1. PowerShell `Get-ChildItem` / `dir` 目录头：`目录: D:\foo` / `Directory: D:\foo`
    for prefix in ["目录:", "Directory:"] {
        if let Some(rest) = line.strip_prefix(prefix) {
            if let Some(p) = check(rest) {
                return Some(p);
            }
        }
    }
    // 2. PowerShell 提示符：`PS D:\codeRepo\tether>` 或 `PS /Users/dev>`
    if let Some(rest) = line.strip_prefix("PS ") {
        if let Some(idx) = rest.find('>') {
            if let Some(p) = check(&rest[..idx]) {
                return Some(p);
            }
        }
    }
    // 3. CMD 提示符：`D:\codeRepo\tether>`
    if line.len() >= 4 {
        let bytes = line.as_bytes();
        if bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && (bytes[2] == b'\\' || bytes[2] == b'/') {
            if let Some(idx) = line.find('>') {
                if let Some(p) = check(&line[..idx]) {
                    return Some(p);
                }
            }
        }
    }
    // 4. POSIX shell 提示符：`user@host:/abs/path$` / `~/...$`
    if let Some(dollar) = line.find(['$', '%', '#']) {
        let before = line[..dollar].trim_end();
        if let Some(colon) = before.rfind(':') {
            let path_part = before[colon + 1..].trim();
            if path_part.starts_with('/') {
                if let Some(p) = check(path_part) {
                    return Some(p);
                }
            } else if path_part == "~" || path_part.starts_with("~/") {
                if let Some(home) = std::env::var_os("HOME").map(std::path::PathBuf::from) {
                    let candidate = if path_part == "~" {
                        home
                    } else {
                        home.join(&path_part[2..])
                    };
                    if candidate.is_dir() {
                        return Some(candidate);
                    }
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordered_forward_and_backward() {
        let fwd = Selection { start: (5, 1), end: (2, 3), active: false };
        assert_eq!(fwd.ordered(), ((5, 1), (2, 3)));

        let bwd = Selection { start: (2, 3), end: (5, 1), active: false };
        assert_eq!(bwd.ordered(), ((5, 1), (2, 3)));

        let same_row = Selection { start: (8, 2), end: (3, 2), active: false };
        assert_eq!(same_row.ordered(), ((3, 2), (8, 2)));
    }

    #[test]
    fn stream_line_bounds_multiline() {
        let sel = Selection { start: (10, 1), end: (4, 3), active: false };
        assert_eq!(sel.line_bounds(0, 20), None);
        assert_eq!(sel.line_bounds(1, 20), Some((10, 19)));
        assert_eq!(sel.line_bounds(2, 20), Some((0, 19)));
        assert_eq!(sel.line_bounds(3, 20), Some((0, 4)));
        assert_eq!(sel.line_bounds(4, 20), None);
    }

    #[test]
    fn stream_contains() {
        let sel = Selection { start: (10, 1), end: (4, 3), active: false };
        assert!(!sel.contains(9, 1));
        assert!(sel.contains(10, 1));
        assert!(sel.contains(19, 1));
        assert!(sel.contains(0, 2));
        assert!(sel.contains(4, 3));
        assert!(!sel.contains(5, 3));
    }

    #[test]
    fn word_bounds_selects_identifier_and_path() {
        let make_row = |s: &str| -> Vec<Cell> {
            s.chars()
                .map(|ch| Cell {
                    character: ch,
                    ..Cell::EMPTY
                })
                .collect()
        };
        let row = make_row("cd D:/codeRepo/tether && echo hi");
        assert_eq!(word_bounds_at(&row, 5), (3, 20));
        assert_eq!(word_bounds_at(&row, 2), (2, 2));
        assert_eq!(word_bounds_at(&row, 25), (25, 28));
    }

    #[test]
    fn url_at_detects_http_and_https_trims_punctuation() {
        let make_row = |s: &str| -> Vec<Cell> {
            s.chars()
                .map(|ch| Cell {
                    character: ch,
                    ..Cell::EMPTY
                })
                .collect()
        };
        let row = make_row("See (https://example.com/docs?a=1), or http://localhost:8080.");
        assert_eq!(
            url_at(&row, 10).as_deref(),
            Some("https://example.com/docs?a=1")
        );
        assert_eq!(url_at(&row, 45).as_deref(), Some("http://localhost:8080"));
        assert_eq!(url_at(&row, 1), None);
    }

    #[test]
    fn md_path_at_detects_local_and_suffixed_paths() {
        let make_row = |s: &str| -> Vec<Cell> {
            s.chars()
                .map(|ch| Cell {
                    character: ch,
                    ..Cell::EMPTY
                })
                .collect()
        };
        let row = make_row("Open README.md or `D:/docs/arch.mmd:12:4`, (./notes/plan.md#L5)");
        assert_eq!(md_path_at(&row, 8).as_deref(), Some("README.md"));
        assert_eq!(md_path_at(&row, 25).as_deref(), Some("D:/docs/arch.mmd"));
        assert_eq!(md_path_at(&row, 50).as_deref(), Some("./notes/plan.md"));
        assert_eq!(md_path_at(&row, 1), None);
    }

    #[test]
    fn detect_terminal_cwd_handles_prompts_and_dir_headers() {
        let make_row = |s: &str| -> Vec<Cell> {
            s.chars()
                .map(|ch| Cell {
                    character: ch,
                    ..Cell::EMPTY
                })
                .collect()
        };
        let existing_dir = std::env::temp_dir();
        let dir_str = existing_dir.to_string_lossy().trim_end_matches(['\\', '/']).to_string();

        // 上方出现 `目录:` 头
        let rows_header = vec![
            make_row(&format!("    目录: {dir_str}")),
            make_row("-a----  README.md"),
        ];
        assert_eq!(
            detect_terminal_cwd(&rows_header, 1).as_deref(),
            Some(existing_dir.as_path())
        );

        // 上方没有提示符、下方底部存在 `PS <dir>>`
        let rows_bottom_ps = vec![
            make_row("-a----  memory_7-29.md"),
            make_row(&format!("PS {dir_str}> ")),
        ];
        assert_eq!(
            detect_terminal_cwd(&rows_bottom_ps, 0).as_deref(),
            Some(existing_dir.as_path())
        );
    }
}
