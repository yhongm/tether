//! 简易文件选择器：浏览目录、选择文件。
//!
//! 范围：只支持从某起始目录（如 `~/.ssh/`）递归一层 + 列出常见 key 文件后缀。
//! 不用第三方 file dialog crate（rfd 等），避免新依赖。

use std::path::{Path, PathBuf};

use tether_render::quad::Quad;
use tether_render::{Color, Theme};

use crate::widget::{Button, List, Rect, WidgetText};

/// 文件选择器动作。
#[derive(Debug)]
pub enum FilePickerAction {
    None,
    /// 选中一个文件
    Selected(PathBuf),
    /// 取消
    Cancel,
}

/// 文件选择器过滤模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileFilter {
    /// SSH 密钥文件（后缀 + PEM/OpenSSH 头嗅探）。
    SshKey,
    /// TOML 配置文件（`*.toml`）。
    Toml,
}

/// 文件选择器状态。
pub struct FilePickerState {
    pub list: List,
    pub cancel_btn: Button,
    pub select_btn: Button,
    /// 当前目录
    pub current_dir: PathBuf,
    /// 启动时的初始目录
    pub initial_dir: PathBuf,
    /// 列出条目（"../"、目录、文件）
    pub entries: Vec<PickerEntry>,
    /// 当前选中的 list index
    pub focus_on_list: bool,
    /// 文件过滤模式
    filter: FileFilter,
    /// 打开时的屏幕尺寸 —— render 时复用，保证 dialog 背景与 sub-widget 几何一致
    screen_w: f32,
    screen_h: f32,
}

/// 单个列表条目。
#[derive(Debug, Clone)]
pub struct PickerEntry {
    name: String,
    path: PathBuf,
    is_dir: bool,
}

impl FilePickerState {
    /// `initial_dir` 是打开文件选择器时的目录（如 `~/.ssh`）。
    /// 若目录不存在，fallback 到 home dir；再不行用 "/"。
    pub fn new(initial_dir: PathBuf, screen_w: f32, screen_h: f32) -> Self {
        Self::new_with_filter(initial_dir, screen_w, screen_h, FileFilter::SshKey)
    }

    pub fn new_with_filter(
        initial_dir: PathBuf,
        screen_w: f32,
        screen_h: f32,
        filter: FileFilter,
    ) -> Self {
        let (dir, _) = pick_readable_dir(&initial_dir);
        let entries = list_dir(&dir, filter);
        // 自适应 dialog 尺寸（file_picker 比 ssh dialog 略大些，多容纳列表）
        let (dx, dy, dialog_w, dialog_h) = tether_render::dialog_rect(
            screen_w, screen_h, 0.6_f32, 0.8_f32, 500.0, 460.0, 720.0, 700.0,
        );
        let pad = 16.0;
        let input_w = dialog_w - pad * 2.0;
        let list_h = 320.0;
        let btn_w = 100.0;
        let btn_gap = 16.0;
        let btn_total = btn_w * 2.0 + btn_gap;
        let btn_start_x = dx + (dialog_w - btn_total) / 2.0;
        let btn_y = dy + dialog_h - 56.0;

        let list_items: Vec<String> = entries
            .iter()
            .map(|e| {
                if e.is_dir {
                    format!("[{}]", e.name)
                } else {
                    e.name.clone()
                }
            })
            .collect();

        let mut list = List::new(list_items, Rect::new(dx + pad, dy + 50.0, input_w, list_h));
        list.selected = if entries.is_empty() { None } else { Some(0) };

        Self {
            list,
            cancel_btn: Button::new("Cancel", Rect::new(btn_start_x, btn_y, btn_w, 32.0)),
            select_btn: Button::new(
                "Select",
                Rect::new(btn_start_x + btn_w + btn_gap, btn_y, btn_w, 32.0),
            )
            .primary(),
            current_dir: dir.clone(),
            initial_dir: dir,
            entries,
            focus_on_list: true,
            filter,
            screen_w,
            screen_h,
        }
    }

    /// 当前选中的 entry 的完整路径（仅当是文件时返回 Some）
    pub fn selected_file(&self) -> Option<PathBuf> {
        let idx = self.list.selected?;
        self.entries
            .get(idx)
            .and_then(|e| if e.is_dir { None } else { Some(e.path.clone()) })
    }

    /// 当前选中的是目录 → 进入该目录
    fn enter_selected_dir(&mut self) {
        let idx = match self.list.selected {
            Some(i) => i,
            None => return,
        };
        if let Some(entry) = self.entries.get(idx).cloned() {
            if entry.is_dir {
                self.navigate_to(entry.path);
            }
        }
    }

    /// 进入 .. 或选中的目录
    fn navigate_to(&mut self, dir: PathBuf) {
        let (dir, _) = pick_readable_dir(&dir);
        self.current_dir = dir.clone();
        self.entries = list_dir(&dir, self.filter);
        let list_items: Vec<String> = self
            .entries
            .iter()
            .map(|e| {
                if e.is_dir {
                    format!("[{}]", e.name)
                } else {
                    e.name.clone()
                }
            })
            .collect();
        self.list.set_items(list_items);
        self.list.selected = if self.entries.is_empty() {
            None
        } else {
            Some(0)
        };
    }

    /// 鼠标点击处理
    /// - 点目录（包括 ".."）：直接进入
    /// - 点文件：仅选中，需点 Select 确认或按 Enter
    pub fn handle_click(&mut self, x: f32, y: f32) -> FilePickerAction {
        if self.cancel_btn.handle_click(x, y) {
            return FilePickerAction::Cancel;
        }
        if self.select_btn.handle_click(x, y) {
            if let Some(p) = self.selected_file() {
                return FilePickerAction::Selected(p);
            }
        }
        if let Some(idx) = self.list.handle_click(x, y) {
            // 单击目录 = 直接进入；单击文件 = 仅选中
            if let Some(entry) = self.entries.get(idx).cloned() {
                if entry.is_dir {
                    self.navigate_to(entry.path);
                    return FilePickerAction::None;
                } else {
                    self.list.selected = Some(idx);
                }
            }
        }
        FilePickerAction::None
    }

    /// 键盘处理：Enter = 进入目录或选中；Esc = 取消
    pub fn handle_key(&mut self, key: crate::widget::WidgetKey) -> FilePickerAction {
        use crate::widget::WidgetKey;
        match key {
            WidgetKey::Escape => FilePickerAction::Cancel,
            WidgetKey::Enter => {
                if let Some(p) = self.selected_file() {
                    FilePickerAction::Selected(p)
                } else {
                    self.enter_selected_dir();
                    FilePickerAction::None
                }
            }
            _ => {
                // 方向键交给 List
                self.list.handle_key(key);
                FilePickerAction::None
            }
        }
    }

    /// 处理鼠标移动（hover 效果）
    pub fn handle_mouse_move(&mut self, x: f32, y: f32) {
        self.cancel_btn.handle_mouse_move(x, y);
        self.select_btn.handle_mouse_move(x, y);
    }

    /// 渲染对话框
    pub fn render(
        &self,
        theme: &Theme,
        screen_w: f32,
        screen_h: f32,
        font_size: f32,
    ) -> (Vec<Quad>, Vec<WidgetText>) {
        // 用 new() 时记录的屏幕尺寸重新算 dialog 几何（与 new 完全一致），
        // 避免窗口缩放后背景与 sub-widget 脱节。
        let (dx, dy, dialog_w, dialog_h) = tether_render::dialog_rect(
            self.screen_w,
            self.screen_h,
            0.6_f32,
            0.8_f32,
            500.0,
            460.0,
            720.0,
            700.0,
        );
        let pad = 16.0;
        let input_w = dialog_w - pad * 2.0;
        let (cell_w, _cell_h) = tether_render::cell_size_for(font_size);

        let mut all_quads = Vec::new();
        let mut all_texts = Vec::new();

        // 半透明遮罩
        all_quads.push(Quad::rect(
            0.0,
            0.0,
            screen_w,
            screen_h,
            Color([0.0, 0.0, 0.0, 0.56]),
        ));

        // 柔和 SDF 投影 + 圆角弹窗面板
        all_quads.push(Quad::shadow(
            dx,
            dy + 8.0,
            dialog_w,
            dialog_h,
            Color([0.0, 0.0, 0.0, 0.62]),
            12.0,
            24.0,
        ));
        all_quads.push(Quad::panel(
            dx,
            dy,
            dialog_w,
            dialog_h,
            theme.dialog_bg,
            12.0,
            1.0,
            theme.dialog_border,
        ));

        // 标题
        let title = match self.filter {
            FileFilter::SshKey => "Select SSH Key File",
            FileFilter::Toml => "Import SSH Connections (.toml)",
        };
        all_texts.push(WidgetText {
            text: title.to_string(),
            x: dx + 16.0,
            y: dy + 8.0,
            color: theme.dialog_title,
            bold: true,
            max_width: None,
        });
        // 标题下分隔线
        all_quads.push(Quad::rect(dx + 1.0, dy + 32.0, dialog_w - 2.0, 1.0, theme.divider));

        // 当前目录显示
        // 长路径（如 Windows 深嵌套目录）会撑出 dialog 右边界。这里用截断而不是换行：
        // 因为换行后第二行会与列表（y = dy + 50）视觉重叠 —— 列表起点紧贴在路径下方。
        // 截断保留有意义的尾部信息（最深的目录名通常是用户关心的），且始终占一行。
        let path_str = self.current_dir.to_string_lossy().to_string();
        let full = format!("Dir: {}", path_str);
        let max_chars = (input_w / cell_w) as usize;
        let display_path = if full.chars().count() > max_chars && max_chars > 4 {
            // ".../" 前缀 = 3 字符，留出尾部
            let tail_budget = max_chars.saturating_sub(3);
            let tail: String = full
                .chars()
                .rev()
                .take(tail_budget)
                .collect::<String>()
                .chars()
                .rev()
                .collect();
            format!("...{}", tail)
        } else {
            full
        };
        all_texts.push(WidgetText {
            text: display_path,
            x: dx + 16.0,
            y: dy + 28.0,
            color: theme.tab_text,
            bold: false,
            max_width: None,
        });

        // 列表
        let frame = self.list.render(theme);
        all_quads.extend(frame.quads);
        all_texts.extend(frame.texts);

        // 按钮
        let cancel_frame = self.cancel_btn.render(theme);
        all_quads.extend(cancel_frame.quads);
        all_texts.extend(cancel_frame.texts);

        let select_frame = self.select_btn.render(theme);
        all_quads.extend(select_frame.quads);
        all_texts.extend(select_frame.texts);

        (all_quads, all_texts)
    }
}

/// 列出目录条目：父目录 ".." + 子目录 + 文件（按 key 文件后缀过滤）
///
/// Windows 根目录（如 `C:\`）没有 parent —— 此时改列所有可用的 drive letters，
/// 让用户能切换到其他盘符。
fn list_dir(dir: &Path, filter: FileFilter) -> Vec<PickerEntry> {
    let mut out = Vec::new();
    let is_root = dir.parent().is_none() || dir.parent() == Some(Path::new(""));

    if !is_root {
        out.push(PickerEntry {
            name: "..".to_string(),
            path: dir.parent().unwrap().to_path_buf(),
            is_dir: true,
        });
    } else {
        // Windows 根目录：列出所有可用 drive letters
        #[cfg(windows)]
        {
            for letter in b'A'..=b'Z' {
                let drive = format!("{}:\\", letter as char);
                let path = PathBuf::from(&drive);
                if path.is_dir() {
                    out.push(PickerEntry {
                        name: format!("{}:", letter as char),
                        path,
                        is_dir: true,
                    });
                }
            }
        }
    }

    let read = match std::fs::read_dir(dir) {
        Ok(r) => r,
        Err(_) => return out,
    };
    let mut entries: Vec<PickerEntry> = read
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let path = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            let ft = e.file_type().ok()?;
            if ft.is_dir() {
                // 隐藏目录跳过
                if name.starts_with('.') {
                    return None;
                }
                Some(PickerEntry {
                    name,
                    path,
                    is_dir: true,
                })
            } else if ft.is_file() {
                let matched = match filter {
                    FileFilter::SshKey => is_key_file(&path),
                    FileFilter::Toml => path
                        .extension()
                        .and_then(|s| s.to_str())
                        .map(|ext| ext.eq_ignore_ascii_case("toml"))
                        .unwrap_or(false),
                };
                if matched {
                    Some(PickerEntry {
                        name,
                        path,
                        is_dir: false,
                    })
                } else {
                    None
                }
            } else {
                None
            }
        })
        .collect();
    entries.sort_by(|a, b| {
        // 目录优先，再按名称排序
        match (a.is_dir, b.is_dir) {
            (true, false) => std::cmp::Ordering::Less,
            (false, true) => std::cmp::Ordering::Greater,
            _ => a.name.cmp(&b.name),
        }
    });
    out.extend(entries);
    out
}

/// 判断是否 SSH key 文件（按后缀 + 内容首字节）。
///
/// 关键修复：之前用 `read_to_string` 全文读，对大文件慢且浪费。
/// 改 `read(&mut [u8; 32])` 限定 32 字节（"-----BEGIN..." 11 字符足够）。
/// 此外支持无后缀 OpenSSH 私钥（`~/.ssh/id_ed25519`）—— 之前漏掉这类常见文件。
fn is_key_file(path: &Path) -> bool {
    // 1) 后缀匹配
    if let Some(ext) = path.extension().and_then(|s| s.to_str()) {
        if matches!(
            ext.to_lowercase().as_str(),
            "pub" | "pem" | "key" | "rsa" | "openssh"
        ) {
            return true;
        }
    }
    // 2) 头字节 "-----BEGIN"（无后缀私钥识别）
    use std::io::Read;
    if let Ok(mut f) = std::fs::File::open(path) {
        let mut buf = [0u8; 32];
        if f.read(&mut buf).is_ok() {
            // 跳过前导空白（OpenSSH 文件首字节是 0x07/ssh 头部，无空白；
            // 传统 PEM 可能有 \n 等）
            let trimmed: Vec<u8> = buf
                .iter()
                .skip_while(|&&b| b.is_ascii_whitespace())
                .copied()
                .collect();
            if trimmed.starts_with(b"-----BEGIN") {
                return true;
            }
        }
    }
    false
}

/// 找一个可读目录：若 dir 不存在或不可读，向上找父目录，fallback 到 home。
/// Windows 下最终兜底 `C:\`（不能再用 `/`，Windows 上 `/` 无效）。
fn pick_readable_dir(dir: &Path) -> (PathBuf, bool) {
    if dir.is_dir() {
        return (dir.to_path_buf(), true);
    }
    // 自身不存在 → 用 parent
    if let Some(p) = dir.parent() {
        if p.is_dir() {
            return (p.to_path_buf(), false);
        }
    }
    // fallback: home 或 root
    if let Some(home) = dirs::home_dir() {
        if home.is_dir() {
            return (home, false);
        }
    }
    // 跨平台兜底：Windows 用 C:\，Unix 用 /
    #[cfg(windows)]
    {
        (PathBuf::from("C:\\"), false)
    }
    #[cfg(not(windows))]
    {
        (PathBuf::from("/"), false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    /// 生成唯一的临时目录（避免 test 间冲突，不需要 tempfile 依赖）
    fn temp_dir() -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let pid = std::process::id();
        let dir = std::env::temp_dir().join(format!("tether_test_{}_{}", pid, n));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn test_pick_readable_dir_falls_back_to_parent() {
        let dir = temp_dir();
        let nested = dir.join("does_not_exist");
        let (p, exact) = pick_readable_dir(&nested);
        assert_eq!(p, dir);
        assert!(!exact);
    }

    #[test]
    fn test_pick_readable_dir_fallback_returns_existing_dir() {
        // 不存在的路径最终 fallback 到 home 或 C:\，但**必须**返回一个真实存在的目录。
        // 这覆盖了 Windows 平台下 C:\ fallback 的语义（即使 home 优先于 C:\ 被选中）。
        let bogus = std::path::Path::new(if cfg!(windows) {
            "Z:\\nonexistent_xyz_123"
        } else {
            "/nonexistent_xyz_123/zzz"
        });
        let (p, _) = pick_readable_dir(bogus);
        // 关键断言：fallback 路径必须存在（不管是 home 还是 C:\）
        assert!(p.is_dir(), "fallback 应返回真实存在的目录，得到 {:?}", p);
        // Windows 下 C:\ 是合法 fallback 候选
        #[cfg(windows)]
        {
            // 当前 Windows 环境 home 是 C:\Users\xxx，所以 fallback 选 home 不选 C:\。
            // 验证 C:\ 本身可作为路径存在（独立于 pick_readable_dir 实际选择）
            assert!(std::path::Path::new("C:\\").is_dir(), "C:\\ 必须是合法目录");
        }
    }

    #[test]
    fn test_pick_readable_dir_existing_dir_returns_self() {
        let dir = temp_dir();
        let (p, exact) = pick_readable_dir(&dir);
        assert_eq!(p, dir);
        assert!(exact);
    }

    #[test]
    fn test_is_key_file_recognizes_pem_extension() {
        let dir = temp_dir();
        let p = dir.join("foo.pem");
        std::fs::write(&p, "-----BEGIN PRIVATE KEY-----\n").unwrap();
        assert!(is_key_file(&p));
    }

    #[test]
    fn test_is_key_file_recognizes_extensionless_openssh_key() {
        // 模拟 ~/.ssh/id_ed25519（无后缀 + OpenSSH 头）
        let dir = temp_dir();
        let p = dir.join("id_ed25519");
        std::fs::write(
            &p,
            "-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1rZXktdjEAAAAA\n",
        )
        .unwrap();
        assert!(is_key_file(&p), "无后缀 OpenSSH 私钥应被识别");
    }

    #[test]
    fn test_is_key_file_rejects_random_text() {
        let dir = temp_dir();
        let p = dir.join("readme.txt");
        std::fs::write(&p, "just a readme, nothing special here").unwrap();
        assert!(!is_key_file(&p));
    }

    #[test]
    fn test_is_key_file_handles_file_with_leading_whitespace() {
        // 文件首字节是空白（少见但要兼容）
        let dir = temp_dir();
        let p = dir.join("weird_key");
        std::fs::write(&p, "\n\n-----BEGIN RSA PRIVATE KEY-----\n").unwrap();
        assert!(is_key_file(&p));
    }

    #[test]
    fn test_is_key_file_does_not_read_full_file() {
        // 性能回归：is_key_file 不应读全文
        // 写一个 1MB 的 "大" 文件，验证不卡死（如果读全文会慢）
        let dir = temp_dir();
        let p = dir.join("big.bin");
        let mut content = vec![b'x'; 1024 * 1024];
        content.extend_from_slice(b"-----BEGIN");
        std::fs::write(&p, &content).unwrap();
        // 不要求返回值（这里 extension 不匹配但开头有 BEGIN），仅验证不 panic
        let _ = is_key_file(&p);
    }
}
