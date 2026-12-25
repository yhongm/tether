//! 文件传输 Overlay 视图：双栏文件浏览器 + 传输队列 + 进度条。
//!
//! UI 状态在此管理；实际 SFCP 调用通过上层（App）注入的 callback 发起。
//! 这里不直接依赖 `tether-core`，只渲染 + 收集用户输入。

use std::path::PathBuf;

use tether_render::quad::Quad;
use tether_render::{Color, Theme};

use crate::layout::{Align, FlexNode, Padding, SizeSpec};
use crate::widget::{Button, List, ProgressBar, Rect, WidgetText};

/// 文件传输视图布局槽位 ID。
mod slot {
    pub const HEADER: usize = 0;
    pub const LOCAL_HEADER: usize = 1;
    pub const REMOTE_HEADER: usize = 2;
    pub const LOCAL_LIST: usize = 3;
    pub const REMOTE_LIST: usize = 4;
    pub const BTN_UPLOAD: usize = 5;
    pub const BTN_DOWNLOAD: usize = 6;
    pub const BTN_MKDIR: usize = 7;
    pub const BTN_RENAME: usize = 8;
    pub const BTN_DELETE: usize = 9;
    pub const BTN_REFRESH: usize = 10;
    pub const BTN_PRUNE: usize = 11;
    pub const BTN_CLOSE: usize = 12;
    pub const QUEUE_DIV: usize = 13;
    pub const QUEUE_LABEL: usize = 14;
    pub const QUEUE_LIST: usize = 15;
    pub const QUEUE_PROGRESS: usize = 16;
}

/// 文件条目。
#[derive(Debug, Clone)]
pub struct FsEntry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    /// 字节序 Unix timestamp。None 表示不可用。
    pub mtime: Option<i64>,
}

/// 文件传输条目（队列里的一条）。
#[derive(Debug, Clone)]
pub struct TransferEntry {
    pub id: u64,
    pub direction: TransferDirection,
    pub local_path: String,
    pub remote_path: String,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub status: TransferUiStatus,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferDirection {
    Upload,
    Download,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransferUiStatus {
    Running,
    Completed,
    Failed,
}

/// 文件传输动作（UI → App）。
#[derive(Debug)]
pub enum FileTransferAction {
    /// 占位（无动作）
    None,
    /// 切到 local pane
    FocusLocal,
    /// 切到 remote pane
    FocusRemote,
    /// 在当前 pane 选中条目（目录 = 进入；文件 = 选中）
    ActivateEntry,
    /// 在当前 pane Up
    UpEntry,
    /// 在当前 pane Down
    DownEntry,
    /// 上一级目录（".."）
    ParentDir,
    /// 刷新当前 pane
    Refresh,
    /// 把 local pane 选中的文件上传到 remote pane
    Upload,
    /// 把 remote pane 选中的文件下载到 local pane
    Download,
    /// 创建目录（远程）
    Mkdir,
    /// 重命名当前选中条目
    Rename,
    /// 删除当前选中条目（需确认弹窗）
    Delete,
    /// 打开本地路径/磁盘快速切换弹窗
    JumpLocalPath,
    /// 打开远端路径快速切换弹窗
    JumpRemotePath,
    /// 关闭面板
    Close,
    /// 删除已完成的传输条目
    Prune,
}

/// 当前焦点。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusPane {
    Local,
    Remote,
    Queue,
    Toolbar,
}

/// 文件传输状态。
pub struct FileTransferState {
    /// 屏幕尺寸快照（避免 resize 时 dialog 与 sub-widget 脱节）
    pub screen_w: f32,
    pub screen_h: f32,

    /// 标题（user@host:port）
    pub title: String,

    /// Local pane
    pub local_path: PathBuf,
    pub local_entries: Vec<FsEntry>,
    pub local_list: List,
    pub local_selected: Option<usize>,

    /// Remote pane
    pub remote_path: String,
    pub remote_entries: Vec<FsEntry>,
    pub remote_list: List,
    pub remote_selected: Option<usize>,

    /// 传输队列
    pub transfers: Vec<TransferEntry>,
    pub queue_list: List,
    pub queue_selected: Option<usize>,
    pub queue_progress: ProgressBar,

    /// 工具栏按钮
    pub upload_btn: Button,
    pub download_btn: Button,
    pub mkdir_btn: Button,
    pub rename_btn: Button,
    pub delete_btn: Button,
    pub refresh_btn: Button,
    pub close_btn: Button,
    pub prune_btn: Button,

    /// 焦点
    pub focus: FocusPane,

    /// 加载中标记
    pub loading_local: bool,
    pub loading_remote: bool,

    /// 上一次列表点击：(pane, idx, 时刻)，用于识别双击进入目录
    last_list_click: Option<(FocusPane, usize, std::time::Instant)>,

    /// 悬停中的路径表头跳转按钮（0=local, 1=remote）
    hover_jump_btn: Option<usize>,
}

impl FileTransferState {
    /// 创建文件传输面板（独立 tab 内容）。
    ///
    /// `area_w`, `area_h` 为 tab 内容区像素尺寸（不含 tab bar 高度）。
    /// sub-widget 全部按全宽布局，不再有居中 dialog。
    pub fn new(
        title: String,
        local_path: PathBuf,
        local_entries: Vec<FsEntry>,
        area_w: f32,
        area_h: f32,
    ) -> Self {
        let local_initial = if local_entries.is_empty() { None } else { Some(0) };
        let local_items: Vec<String> = entry_to_items(&local_entries);

        let mut state = Self {
            screen_w: 0.0,
            screen_h: 0.0,
            title,
            local_path,
            local_entries,
            local_list: List::new(local_items, Rect::new(0.0, 0.0, 0.0, 0.0)),
            local_selected: local_initial,
            remote_path: "/".to_string(),
            remote_entries: Vec::new(),
            remote_list: List::new(Vec::new(), Rect::new(0.0, 0.0, 0.0, 0.0)),
            remote_selected: None,
            transfers: Vec::new(),
            queue_list: List::new(Vec::new(), Rect::new(0.0, 0.0, 0.0, 0.0)),
            queue_selected: None,
            queue_progress: ProgressBar::new(0.0, 0.0, 0.0, 6.0),
            upload_btn: Button::new("Upload →", Rect::new(0.0, 0.0, 0.0, 28.0)).primary(),
            download_btn: Button::new("← Download", Rect::new(0.0, 0.0, 0.0, 28.0)),
            mkdir_btn: Button::new("Mkdir", Rect::new(0.0, 0.0, 0.0, 28.0)),
            rename_btn: Button::new("Rename", Rect::new(0.0, 0.0, 0.0, 28.0)),
            delete_btn: Button::new("Delete", Rect::new(0.0, 0.0, 0.0, 28.0)),
            refresh_btn: Button::new("Refresh", Rect::new(0.0, 0.0, 0.0, 28.0)),
            close_btn: Button::new("Close", Rect::new(0.0, 0.0, 0.0, 28.0)),
            prune_btn: Button::new("Prune", Rect::new(0.0, 0.0, 0.0, 28.0)),
            focus: FocusPane::Local,
            loading_local: false,
            loading_remote: true,
            last_list_click: None,
            hover_jump_btn: None,
        };
        state.relayout_for_area(area_w, area_h);
        state
    }

    /// 按 tab 内容区尺寸用 Flexbox 布局引擎重新布置所有 sub-widget。
    /// 在 `new` 和 window resize 时调用。
    pub fn relayout_for_area(&mut self, area_w: f32, area_h: f32) {
        self.screen_w = area_w;
        self.screen_h = area_h;

        let pad = 16.0;
        let header_h = 40.0;
        let pane_header_h = 26.0;
        let toolbar_h = 30.0;
        let queue_header_h = 20.0;
        let queue_list_h = 78.0;
        let queue_prog_h = 8.0;

        let panes_row = FlexNode::row()
            .gap(16.0)
            .child(
                FlexNode::col()
                    .slot(slot::LOCAL_HEADER, SizeSpec::Fixed(pane_header_h))
                    .slot(slot::LOCAL_LIST, SizeSpec::Grow(1.0)),
                SizeSpec::Grow(1.0),
            )
            .child(
                FlexNode::col()
                    .slot(slot::REMOTE_HEADER, SizeSpec::Fixed(pane_header_h))
                    .slot(slot::REMOTE_LIST, SizeSpec::Grow(1.0)),
                SizeSpec::Grow(1.0),
            );

        let toolbar_row = FlexNode::row()
            .gap(8.0)
            .align(Align::Center)
            .slot_sized(slot::BTN_UPLOAD, SizeSpec::Fixed(104.0), toolbar_h)
            .slot_sized(slot::BTN_DOWNLOAD, SizeSpec::Fixed(118.0), toolbar_h)
            .slot_sized(slot::BTN_MKDIR, SizeSpec::Fixed(68.0), toolbar_h)
            .slot_sized(slot::BTN_RENAME, SizeSpec::Fixed(78.0), toolbar_h)
            .slot_sized(slot::BTN_DELETE, SizeSpec::Fixed(74.0), toolbar_h)
            .slot_sized(slot::BTN_REFRESH, SizeSpec::Fixed(80.0), toolbar_h)
            .spacer(SizeSpec::Grow(1.0))
            .slot_sized(slot::BTN_PRUNE, SizeSpec::Fixed(72.0), toolbar_h)
            .slot_sized(slot::BTN_CLOSE, SizeSpec::Fixed(72.0), toolbar_h);

        let body = FlexNode::col()
            .padding(Padding::all(pad))
            .gap(10.0)
            .child(panes_row, SizeSpec::Grow(1.0))
            .child(toolbar_row, SizeSpec::Fixed(toolbar_h))
            .slot(slot::QUEUE_DIV, SizeSpec::Fixed(1.0))
            .slot(slot::QUEUE_LABEL, SizeSpec::Fixed(queue_header_h))
            .slot(slot::QUEUE_LIST, SizeSpec::Fixed(queue_list_h))
            .slot(slot::QUEUE_PROGRESS, SizeSpec::Fixed(queue_prog_h));

        let res = FlexNode::col()
            .slot(slot::HEADER, SizeSpec::Fixed(header_h))
            .child(body, SizeSpec::Grow(1.0))
            .solve(Rect::new(0.0, 0.0, area_w, area_h));

        self.local_list.rect = res.get(slot::LOCAL_LIST);
        self.remote_list.rect = res.get(slot::REMOTE_LIST);
        self.upload_btn.rect = res.get(slot::BTN_UPLOAD);
        self.download_btn.rect = res.get(slot::BTN_DOWNLOAD);
        self.mkdir_btn.rect = res.get(slot::BTN_MKDIR);
        self.rename_btn.rect = res.get(slot::BTN_RENAME);
        self.delete_btn.rect = res.get(slot::BTN_DELETE);
        self.refresh_btn.rect = res.get(slot::BTN_REFRESH);
        self.prune_btn.rect = res.get(slot::BTN_PRUNE);
        self.close_btn.rect = res.get(slot::BTN_CLOSE);
        self.queue_list.rect = res.get(slot::QUEUE_LIST);
        let prog = res.get(slot::QUEUE_PROGRESS);
        self.queue_progress.x = prog.x;
        self.queue_progress.y = prog.y;
        self.queue_progress.w = prog.w;
        self.queue_progress.h = prog.h;

        // 按新的 pane_w 更新文本截断，避免左侧长文件名溢出到右侧列表
        let pane_w = self.local_list.rect.w;
        self.local_list.set_items(entry_to_items_fit(&self.local_entries, pane_w));
        self.remote_list.set_items(entry_to_items_fit(&self.remote_entries, pane_w));
    }

    /// 表头区域（点击任意位置或右侧 `Go` 胶囊均可打开快速跳转弹窗）。
    pub fn local_header_rect(&self) -> Rect {
        Rect::new(
            self.local_list.rect.x,
            self.local_list.rect.y - 26.0,
            self.local_list.rect.w,
            26.0,
        )
    }

    pub fn remote_header_rect(&self) -> Rect {
        Rect::new(
            self.remote_list.rect.x,
            self.remote_list.rect.y - 26.0,
            self.remote_list.rect.w,
            26.0,
        )
    }

    /// 处理鼠标点击，返回动作。
    pub fn handle_click(&mut self, x: f32, y: f32) -> FileTransferAction {
        // LOCAL / REMOTE 路径表头点击 → 打开目录/磁盘快速切换弹窗
        let lh = self.local_header_rect();
        if lh.contains(x, y) {
            self.focus = FocusPane::Local;
            return FileTransferAction::JumpLocalPath;
        }
        let rh = self.remote_header_rect();
        if rh.contains(x, y) {
            self.focus = FocusPane::Remote;
            return FileTransferAction::JumpRemotePath;
        }

        // 工具栏按钮
        if self.upload_btn.handle_click(x, y) {
            return FileTransferAction::Upload;
        }
        if self.download_btn.handle_click(x, y) {
            return FileTransferAction::Download;
        }
        if self.mkdir_btn.handle_click(x, y) {
            return FileTransferAction::Mkdir;
        }
        if self.rename_btn.handle_click(x, y) {
            return FileTransferAction::Rename;
        }
        if self.delete_btn.handle_click(x, y) {
            return FileTransferAction::Delete;
        }
        if self.refresh_btn.handle_click(x, y) {
            return FileTransferAction::Refresh;
        }
        if self.close_btn.handle_click(x, y) {
            return FileTransferAction::Close;
        }
        if self.prune_btn.handle_click(x, y) {
            return FileTransferAction::Prune;
        }

        // 队列区域（可能在列表上方被点中）
        if let Some(idx) = self.queue_list.handle_click(x, y) {
            self.queue_selected = Some(idx);
            self.focus = FocusPane::Queue;
            return FileTransferAction::None;
        }

        // 双击阈值：两次点击间隔 < 400ms 视为双击
        const DOUBLE_CLICK_MS: u128 = 400;

        // Local list
        if let Some(idx) = self.local_list.handle_click(x, y) {
            self.local_selected = Some(idx);
            self.focus = FocusPane::Local;
            let now = std::time::Instant::now();
            let is_double = self
                .last_list_click
                .map_or(false, |(pane, i, t)| {
                    pane == FocusPane::Local && i == idx && now.duration_since(t).as_millis() < DOUBLE_CLICK_MS
                });
            self.last_list_click = Some((FocusPane::Local, idx, now));
            if is_double {
                return FileTransferAction::ActivateEntry;
            }
            return FileTransferAction::None;
        }
        // Remote list
        if let Some(idx) = self.remote_list.handle_click(x, y) {
            self.remote_selected = Some(idx);
            self.focus = FocusPane::Remote;
            let now = std::time::Instant::now();
            let is_double = self
                .last_list_click
                .map_or(false, |(pane, i, t)| {
                    pane == FocusPane::Remote && i == idx && now.duration_since(t).as_millis() < DOUBLE_CLICK_MS
                });
            self.last_list_click = Some((FocusPane::Remote, idx, now));
            if is_double {
                return FileTransferAction::ActivateEntry;
            }
            return FileTransferAction::None;
        }
        FileTransferAction::None
    }

    pub fn handle_mouse_move(&mut self, x: f32, y: f32) {
        self.upload_btn.handle_mouse_move(x, y);
        self.download_btn.handle_mouse_move(x, y);
        self.mkdir_btn.handle_mouse_move(x, y);
        self.rename_btn.handle_mouse_move(x, y);
        self.delete_btn.handle_mouse_move(x, y);
        self.refresh_btn.handle_mouse_move(x, y);
        self.close_btn.handle_mouse_move(x, y);
        self.prune_btn.handle_mouse_move(x, y);
        self.hover_jump_btn = if self.local_header_rect().contains(x, y) {
            Some(0)
        } else if self.remote_header_rect().contains(x, y) {
            Some(1)
        } else {
            None
        };
    }

    /// 处理键盘。返回动作。
    pub fn handle_key(&mut self, key: crate::widget::WidgetKey) -> FileTransferAction {
        use crate::widget::WidgetKey;
        match key {
            WidgetKey::Escape => return FileTransferAction::Close,
            WidgetKey::Tab => {
                self.focus = match self.focus {
                    FocusPane::Local => FocusPane::Remote,
                    FocusPane::Remote => FocusPane::Queue,
                    FocusPane::Queue => FocusPane::Toolbar,
                    FocusPane::Toolbar => FocusPane::Local,
                };
                return FileTransferAction::None;
            }
            WidgetKey::Enter => return FileTransferAction::ActivateEntry,
            WidgetKey::Backspace => return FileTransferAction::ParentDir,
            WidgetKey::Delete => return FileTransferAction::Delete,
            // ArrowUp/Down/Left/Right/Home/End 落入下面列表处理
            _ => {}
        }

        // 列表内部键盘：上下/Home/End 在此实际移动 list.selected，再同步 *_selected
        match self.focus {
            FocusPane::Local => {
                self.local_list.handle_key(key);
                self.local_selected = self.local_list.selected;
            }
            FocusPane::Remote => {
                self.remote_list.handle_key(key);
                self.remote_selected = self.remote_list.selected;
            }
            FocusPane::Queue => {
                self.queue_list.handle_key(key);
                self.queue_selected = self.queue_list.selected;
            }
            FocusPane::Toolbar => {}
        }
        FileTransferAction::None
    }

    /// 替换 local 条目列表。
    pub fn set_local_entries(&mut self, entries: Vec<FsEntry>) {
        self.local_entries = entries;
        self.local_list
            .set_items(entry_to_items_fit(&self.local_entries, self.local_list.rect.w));
        self.local_selected = if self.local_entries.is_empty() {
            None
        } else {
            Some(0)
        };
        self.loading_local = false;
    }

    /// 替换 remote 条目列表。
    pub fn set_remote_entries(&mut self, entries: Vec<FsEntry>) {
        self.remote_entries = entries;
        self.remote_list
            .set_items(entry_to_items_fit(&self.remote_entries, self.remote_list.rect.w));
        self.remote_selected = if self.remote_entries.is_empty() {
            None
        } else {
            Some(0)
        };
        self.loading_remote = false;
    }

    /// 当前 local 焦点选中的条目。
    pub fn local_selected_entry(&self) -> Option<&FsEntry> {
        self.local_selected
            .and_then(|i| self.local_entries.get(i))
    }

    /// 当前 remote 焦点选中的条目。
    pub fn remote_selected_entry(&self) -> Option<&FsEntry> {
        self.remote_selected
            .and_then(|i| self.remote_entries.get(i))
    }

    /// 当前焦点 pane 选中的条目。
    pub fn focused_selected_entry(&self) -> Option<&FsEntry> {
        match self.focus {
            FocusPane::Local => self.local_selected_entry(),
            FocusPane::Remote => self.remote_selected_entry(),
            _ => None,
        }
    }

    /// 直接跳转到指定本地目录（更新 local_path，标记 loading）。
    pub fn set_local_path(&mut self, path: PathBuf) {
        self.local_path = path;
        self.loading_local = true;
    }

    /// 直接跳转到指定远端目录（更新 remote_path，标记 loading）。
    pub fn set_remote_path(&mut self, path: String) {
        self.remote_path = path;
        self.loading_remote = true;
    }

    /// 进入 local 子目录（更新 local_path，清空 entries 等待刷新）。
    pub fn enter_local_dir(&mut self, name: &str) {
        self.local_path = self.local_path.join(name);
        self.loading_local = true;
    }

    /// local 回到上一级。
    pub fn local_parent(&mut self) {
        if self.local_path.pop() {
            self.loading_local = true;
        }
    }

    /// 进入 remote 子目录（更新 remote_path，标记 loading）。
    pub fn enter_remote_dir(&mut self, name: &str) {
        let base = self.remote_path.trim_end_matches('/');
        self.remote_path = if base.is_empty() || base == "/" {
            format!("/{}", name)
        } else {
            format!("{}/{}", base, name)
        };
        self.loading_remote = true;
    }

    /// remote 回到上一级。
    pub fn remote_parent(&mut self) {
        let trimmed = self.remote_path.trim_end_matches('/');
        match trimmed.rfind('/') {
            Some(0) => self.remote_path = "/".to_string(),
            Some(idx) => self.remote_path = trimmed[..idx].to_string(),
            None => {}
        }
        self.loading_remote = true;
    }

    /// 更新传输进度。
    pub fn update_transfer(
        &mut self,
        id: u64,
        bytes_done: u64,
        bytes_total: u64,
        status: TransferUiStatus,
        error: Option<String>,
    ) {
        if let Some(t) = self.transfers.iter_mut().find(|t| t.id == id) {
            t.bytes_done = bytes_done;
            t.bytes_total = bytes_total;
            t.status = status;
            t.error = error;
        }
        self.refresh_queue_list();
        self.refresh_queue_progress();
    }

    pub fn add_transfer(&mut self, entry: TransferEntry) {
        self.transfers.push(entry);
        self.refresh_queue_list();
        self.refresh_queue_progress();
    }

    pub fn prune_completed(&mut self) {
        self.transfers
            .retain(|t| !matches!(t.status, TransferUiStatus::Completed | TransferUiStatus::Failed));
        self.refresh_queue_list();
    }

    fn refresh_queue_list(&mut self) {
        let items: Vec<String> = self
            .transfers
            .iter()
            .map(|t| {
                let arrow = match t.direction {
                    TransferDirection::Upload => "↑ ",
                    TransferDirection::Download => "↓ ",
                };
                let name = t
                    .remote_path
                    .rsplit('/')
                    .next()
                    .unwrap_or(&t.remote_path);
                let status = match &t.status {
                    TransferUiStatus::Running => {
                        if t.bytes_total > 0 {
                            format!("{}%", t.bytes_done * 100 / t.bytes_total)
                        } else {
                            "...".to_string()
                        }
                    }
                    TransferUiStatus::Completed => "done".to_string(),
                    TransferUiStatus::Failed => {
                        format!("FAIL: {}", t.error.as_deref().unwrap_or(""))
                    }
                };
                format!("{}{} {}", arrow, name, status)
            })
            .collect();
        self.queue_list.set_items(items);
    }

    fn refresh_queue_progress(&mut self) {
        let total: u64 = self.transfers.iter().map(|t| t.bytes_total).sum();
        let done: u64 = self.transfers.iter().map(|t| t.bytes_done).sum();
        let p = if total > 0 {
            (done as f32 / total as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.queue_progress.set_progress(p);
    }

    /// 渲染本面板 quads + texts（独立 tab 视图）。
    /// sub-widget 通过 `relayout_for_area` 设置 rect 后直接渲染。
    pub fn render(
        &self,
        theme: &Theme,
        _screen_w: f32,
        _screen_h: f32,
        _font_size: f32,
    ) -> (Vec<Quad>, Vec<WidgetText>) {
        let pad = 16.0;
        let header_h = 40.0;
        let pane_header_h = 26.0;

        let mut quads = Vec::new();
        let mut texts = Vec::new();

        // 1) 全屏内容背景
        quads.push(Quad::rect(0.0, 0.0, self.screen_w, self.screen_h, theme.dialog_bg));

        // 2) 顶部标题栏 + 顶部 accent 条 + 底部分隔线
        quads.push(Quad::rect(0.0, 0.0, self.screen_w, header_h, theme.tab_active));
        quads.push(Quad::rect(0.0, 0.0, self.screen_w, 2.0, theme.tab_highlight));
        quads.push(Quad::rect(0.0, header_h - 1.0, self.screen_w, 1.0, theme.divider));
        texts.push(WidgetText {
            text: format!("File Transfer  |  {}", self.title),
            x: pad,
            y: 11.0,
            color: theme.dialog_title,
            bold: true,
            max_width: None,
        });
        let hint = "Tab: Switch  Enter: Open  Esc: Close";
        let hint_w = hint.len() as f32 * 10.8 + 8.0;
        if self.screen_w > 600.0 {
            texts.push(WidgetText {
                text: hint.to_string(),
                x: (self.screen_w - pad - hint_w).max(pad + 260.0),
                y: 12.0,
                color: theme.section_label,
                bold: false,
                max_width: None,
            });
        }

        // 3) 双栏面板表头（紧贴各自 list 上方，单行截断防换行；右侧带 Go 跳转胶囊）
        let pane_w = self.local_list.rect.w;
        let pane_header_y = self.local_list.rect.y - pane_header_h;
        for (idx, (x, label, raw_path, is_focused)) in [
            (
                pad,
                "LOCAL",
                self.local_path.to_string_lossy().into_owned(),
                self.focus == FocusPane::Local,
            ),
            (
                self.remote_list.rect.x,
                "REMOTE",
                self.remote_path.clone(),
                self.focus == FocusPane::Remote,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let header_hovered = self.hover_jump_btn == Some(idx);
            quads.push(Quad::panel(
                x,
                pane_header_y,
                pane_w,
                pane_header_h,
                if header_hovered {
                    theme.tab_hover
                } else {
                    theme.tab_bg
                },
                6.0,
                1.0,
                if header_hovered {
                    theme.tab_highlight.with_alpha(0.75)
                } else {
                    theme.input_border
                },
            ));
            if is_focused {
                quads.push(Quad::rounded(
                    x + 8.0,
                    pane_header_y + 1.0,
                    (pane_w - 16.0).max(0.0),
                    2.0,
                    theme.tab_highlight,
                    1.0,
                ));
            }
            // 右侧跳转提示胶囊按钮（点击整个表头或此胶囊均可打开目录/磁盘快速切换弹窗）
            let go_w = if idx == 0 { 80.0 } else { 46.0 };
            let go_h = 20.0;
            let go_x = x + pane_w - go_w - 4.0;
            let go_y = pane_header_y + (pane_header_h - go_h) * 0.5;
            quads.push(Quad::panel(
                go_x,
                go_y,
                go_w,
                go_h,
                if header_hovered {
                    theme.tab_highlight.with_alpha(0.24)
                } else {
                    theme.tab_active
                },
                4.0,
                1.0,
                if header_hovered {
                    theme.tab_highlight
                } else {
                    theme.dialog_border
                },
            ));
            texts.push(WidgetText {
                text: if idx == 0 { "Drives" } else { "Go" }.to_string(),
                x: go_x + if idx == 0 { 9.0 } else { 12.0 },
                y: go_y,
                color: if header_hovered {
                    theme.dialog_title
                } else {
                    theme.tab_highlight
                },
                bold: true,
                max_width: None,
            });
            let max_chars = ((pane_w - go_w - 104.0).max(40.0) / 9.2) as usize;
            let short_path = truncate_middle(&raw_path, max_chars);
            texts.push(WidgetText {
                text: format!("{label}  {short_path}"),
                x: x + 10.0,
                y: pane_header_y + 4.0,
                color: if is_focused {
                    theme.tab_text_active
                } else {
                    theme.section_label
                },
                bold: is_focused,
                max_width: None,
            });
        }

        // 4) local / remote list
        let local_frame = self.local_list.render(theme);
        quads.extend(local_frame.quads);
        texts.extend(local_frame.texts);
        let remote_frame = self.remote_list.render(theme);
        quads.extend(remote_frame.quads);
        texts.extend(remote_frame.texts);

        // 5) 工具栏 6 个按钮
        for btn in [
            &self.upload_btn,
            &self.download_btn,
            &self.mkdir_btn,
            &self.rename_btn,
            &self.delete_btn,
            &self.refresh_btn,
            &self.prune_btn,
            &self.close_btn,
        ] {
            let frame = btn.render(theme);
            quads.extend(frame.quads);
            texts.extend(frame.texts);
        }

        // 6) 队列分区顶部分隔线 + 标题 + 列表 + 进度条（与 FlexNode gap=10, label_h=20 对齐）
        let queue_label_y = self.queue_list.rect.y - 30.0;
        let queue_div_y = queue_label_y - 11.0;
        quads.push(Quad::rect(
            pad,
            queue_div_y,
            (self.screen_w - pad * 2.0).max(0.0),
            1.0,
            theme.divider,
        ));
        texts.push(WidgetText {
            text: format!("TRANSFER QUEUE  ({} jobs)", self.transfers.len()),
            x: pad,
            y: queue_label_y,
            color: theme.section_label,
            bold: true,
            max_width: None,
        });
        let queue_frame = self.queue_list.render(theme);
        quads.extend(queue_frame.quads);
        texts.extend(queue_frame.texts);
        let pq = self.queue_progress.render(theme);
        quads.extend(pq);

        // 7) 焦点框
        match self.focus {
            FocusPane::Local => draw_focus_outline(&mut quads, &self.local_list.rect, theme),
            FocusPane::Remote => draw_focus_outline(&mut quads, &self.remote_list.rect, theme),
            FocusPane::Queue => draw_focus_outline(&mut quads, &self.queue_list.rect, theme),
            FocusPane::Toolbar => draw_focus_outline(&mut quads, &self.upload_btn.rect, theme),
        }

        // 8) 远端加载提示（修复此前 pane_w / cell_w 导致竖排折行的严重 bug！）
        if self.loading_remote {
            texts.push(WidgetText {
                text: "Loading remote directory...".to_string(),
                x: self.remote_list.rect.x + 12.0,
                y: self.remote_list.rect.y + 10.0,
                color: theme.tab_highlight,
                bold: false,
                max_width: None,
            });
        } else if self.remote_entries.is_empty() {
            texts.push(WidgetText {
                text: "(empty directory)".to_string(),
                x: self.remote_list.rect.x + 12.0,
                y: self.remote_list.rect.y + 10.0,
                color: theme.section_label,
                bold: false,
                max_width: None,
            });
        }

        (quads, texts)
    }
}

/// 按可用像素宽度截断文件条目文本，防止左栏长文件名溢出到右栏。
fn entry_to_items_fit(entries: &[FsEntry], pane_w: f32) -> Vec<String> {
    let raw = entry_to_items(entries);
    if pane_w <= 40.0 {
        return raw;
    }
    let max_chars = ((pane_w - 24.0) / 9.2).floor().max(12.0) as usize;
    raw.into_iter()
        .map(|s| truncate_end(&s, max_chars))
        .collect()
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

fn truncate_middle(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars || max_chars < 10 {
        return s.to_string();
    }
    let tail = max_chars.saturating_sub(3);
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::from("...");
    for ch in &chars[count - tail..] {
        out.push(*ch);
    }
    out
}

/// 给 list 条目渲染成"目录 [name]" / "文件 name"。
fn entry_to_items(entries: &[FsEntry]) -> Vec<String> {
    entries
        .iter()
        .map(|e| {
            if e.is_dir {
                format!("[{}/]", e.name)
            } else {
                format!("{}  {}", e.name, human_size(e.size))
            }
        })
        .collect()
}

fn human_size(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = 1024 * 1024;
    const GB: u64 = 1024 * 1024 * 1024;
    if bytes >= GB {
        format!("{:.1} GB", bytes as f64 / GB as f64)
    } else if bytes >= MB {
        format!("{:.1} MB", bytes as f64 / MB as f64)
    } else if bytes >= KB {
        format!("{:.1} KB", bytes as f64 / KB as f64)
    } else {
        format!("{} B", bytes)
    }
}

fn draw_focus_outline(quads: &mut Vec<Quad>, rect: &Rect, theme: &Theme) {
    quads.push(Quad::panel(
        rect.x,
        rect.y,
        rect.w,
        rect.h,
        Color::TRANSPARENT,
        8.0,
        1.5,
        theme.tab_highlight,
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_human_size() {
        assert_eq!(human_size(0), "0 B");
        assert_eq!(human_size(512), "512 B");
        assert_eq!(human_size(1024), "1.0 KB");
        assert_eq!(human_size(1536), "1.5 KB");
        assert_eq!(human_size(1024 * 1024), "1.0 MB");
        assert_eq!(human_size(1024 * 1024 * 1024), "1.0 GB");
    }

    #[test]
    fn test_entry_to_items() {
        let entries = vec![
            FsEntry {
                name: "dir".into(),
                is_dir: true,
                size: 0,
                mtime: None,
            },
            FsEntry {
                name: "file.txt".into(),
                is_dir: false,
                size: 100,
                mtime: None,
            },
        ];
        let items = entry_to_items(&entries);
        assert_eq!(items[0], "[dir/]");
        assert_eq!(items[1], "file.txt  100 B");
    }

    #[test]
    fn test_state_creation() {
        let state = FileTransferState::new(
            "user@host".into(),
            PathBuf::from("/tmp"),
            vec![],
            1024.0,
            768.0,
        );
        assert_eq!(state.focus, FocusPane::Local);
        assert!(state.loading_remote);
    }

    #[test]
    fn test_set_remote_entries_clears_loading() {
        let mut state = FileTransferState::new(
            "user@host".into(),
            PathBuf::from("/tmp"),
            vec![],
            1024.0,
            768.0,
        );
        state.set_remote_entries(vec![FsEntry {
            name: "x".into(),
            is_dir: true,
            size: 0,
            mtime: None,
        }]);
        assert!(!state.loading_remote);
        assert_eq!(state.remote_selected, Some(0));
    }

    #[test]
    fn test_focus_cycles() {
        let mut state = FileTransferState::new(
            "user@host".into(),
            PathBuf::from("/tmp"),
            vec![],
            1024.0,
            768.0,
        );
        assert_eq!(state.focus, FocusPane::Local);
        state.handle_key(crate::widget::WidgetKey::Tab);
        assert_eq!(state.focus, FocusPane::Remote);
        state.handle_key(crate::widget::WidgetKey::Tab);
        assert_eq!(state.focus, FocusPane::Queue);
        state.handle_key(crate::widget::WidgetKey::Tab);
        assert_eq!(state.focus, FocusPane::Toolbar);
        state.handle_key(crate::widget::WidgetKey::Tab);
        assert_eq!(state.focus, FocusPane::Local);
    }

    #[test]
    fn test_escape_returns_close() {
        let mut state = FileTransferState::new(
            "user@host".into(),
            PathBuf::from("/tmp"),
            vec![],
            1024.0,
            768.0,
        );
        match state.handle_key(crate::widget::WidgetKey::Escape) {
            FileTransferAction::Close => {}
            _ => panic!("expected Close"),
        }
    }
}