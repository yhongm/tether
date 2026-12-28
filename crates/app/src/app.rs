//! Tether 主循环：winit 事件分发 + 渲染 + 文件传输 + Mermaid。

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::Result;
use tether_core::config::Config;
use russh_sftp::client::SftpSession;
use tether_core::ssh::SshConfig;
use tether_core::terminal::driver::InputEvent;
use tether_core::terminal::grid::Size;
use tether_core::transfer::{FileTransferService, TransferDirection, TransferEvent, TransferJob};
use tether_ui::TransferUiStatus;
use tether_render::quad::Quad;
use tether_render::{Color, Theme};
use tether_ui::widget::{ContextMenu, MenuAction, MenuItem};
use tether_ui::{
    FileTransferAction, FileTransferState, FsEntry, MermaidView, MultiLineInput, SettingsAction,
    SettingsState, SshAction, SshDialogState, TabBar, TextInput, WidgetKey,
};
use tether_ui::tab_bar::TabKind;
use tokio::sync::mpsc;
use winit::{
    application::ApplicationHandler,
    event::{ElementState, MouseButton, WindowEvent},
    event_loop::{ActiveEventLoop, EventLoop},
    keyboard::ModifiersState,
    keyboard::{Key, KeyCode, NamedKey, PhysicalKey},
    window::{Window, WindowId},
};

use crate::frame_builder;
use crate::keymap;
use crate::overlay::{FileTransferTab, MermaidDiagramTab, Overlay, PendingMsg, SessionEntry};
use crate::renderer::{Renderer, TextSpan};
use crate::selection::Selection;

pub use frame_builder::{STATUS_BAR_HEIGHT, TAB_BAR_HEIGHT};

/// winit Window 适配 WindowWaker trait。
struct WinitWaker(Arc<Window>);

impl tether_core::session::WindowWaker for WinitWaker {
    fn request_redraw(&self) {
        self.0.request_redraw();
    }
}

pub struct App {
    pub(crate) sessions: Vec<SessionEntry>,
    pub(crate) active: usize,
    pub(crate) tab_bar: TabBar,
    pub(crate) theme: Theme,
    pub(crate) theme_idx: usize,
    pub(crate) config: Config,
    pub(crate) window: Option<Arc<Window>>,
    pub(crate) renderer: Option<Renderer>,
    pub(crate) modifiers: ModifiersState,
    pub(crate) window_size: winit::dpi::PhysicalSize<u32>,
    pub(crate) overlay: Overlay,
    pub(crate) cursor_pos: Option<winit::dpi::PhysicalPosition<f64>>,
    pub(crate) pending_rx: mpsc::UnboundedReceiver<PendingMsg>,
    pub(crate) pending_tx: mpsc::UnboundedSender<PendingMsg>,
    pub(crate) selection: Option<Selection>,
    pub(crate) selection_dragging: bool,
    /// `(timestamp, col, row, click_count)` 用于双击选词 / 三击选行。
    pub(crate) last_click: Option<(std::time::Instant, usize, usize, u8)>,
    pub(crate) context_menu: ContextMenu,
    pub(crate) ime_preedit: bool,
    pub(crate) ime_preedit_text: String,
    pub(crate) ime_preedit_cursor: Option<usize>,
    pub(crate) file_transfer: Arc<FileTransferService>,
    pub(crate) sftp_clients: HashMap<uuid::Uuid, Arc<SftpSession>>,
    pub(crate) ft_tabs: Vec<FileTransferTab>,
    pub(crate) mermaid_tabs: Vec<MermaidDiagramTab>,
    pub(crate) mermaid_pending: Vec<std::path::PathBuf>,
    pub(crate) job_to_tab: HashMap<u64, usize>,
    pub(crate) pending_waker_running: bool,
    pub(crate) mock_sftp_dir: Option<std::path::PathBuf>,
    /// 分屏布局树（None = 常规单窗格 Tab 模式；Some = 多窗格分屏模式）。
    pub(crate) pane_tree: Option<tether_ui::PaneTree>,
    /// Tab 栏悬停状态。
    pub(crate) hover_tab: Option<usize>,
    pub(crate) hover_btn: Option<tether_ui::TabBarAction>,
    /// `connections.toml` 热重载防自触发签名（保存自身时更新）。
    pub(crate) config_file_sig: Arc<parking_lot::Mutex<Option<(std::time::SystemTime, u64)>>>,
    /// 从传输按钮进来、但当时还没有 SSH 时，连上后自动打开 SFCP。
    pub(crate) pending_open_transfer: bool,
    /// 终端内右侧分屏 Markdown / Mermaid 实时预览面板。
    pub(crate) preview_pane: Option<PreviewPane>,
    /// 分屏预览文件热重载共享监控状态。
    pub(crate) preview_watch: Arc<parking_lot::Mutex<Option<(std::path::PathBuf, Option<(std::time::SystemTime, u64)>)>>>,
    /// 终端右侧滚动条拖动状态。
    pub(crate) term_scrollbar_dragging: bool,
    /// 无边框窗口控制按钮（最小化/最大化/关闭）悬停状态。
    pub(crate) hover_win_btn: Option<WinBtn>,
    /// 上一次在标题栏空白处点击的时间（用于双击最大化/还原）。
    pub(crate) last_titlebar_click: Option<std::time::Instant>,
    /// 正在拖拽重排的 Tab：`(源下标, 按下时的 x)`。
    pub(crate) tab_dragging: Option<(usize, f32)>,
    /// Tab 拖拽目标插入下标。
    pub(crate) tab_drag_target: Option<usize>,
    /// AI Agent 对话历史（用于多步终端操作与上下文分析）。
    pub(crate) ai_history: Vec<tether_core::ai::AiMessage>,
    /// 是否有进行中的 AI 请求。
    pub(crate) ai_busy: bool,
    /// 右侧 AI 侧边面板内嵌追问输入框。
    pub(crate) ai_panel_input: TextInput,
    /// 右侧 AI 侧边面板输入框是否持有键盘焦点。
    pub(crate) ai_panel_input_focused: bool,
    /// GPU 进度条着色器的单调计时起点。
    pub(crate) busy_started: std::time::Instant,
    /// 正在进行的 SSH 连接数量（`> 0` 时激活顶部 GPU 流光进度条）。
    pub(crate) ssh_connecting_count: usize,
    /// 最近一次 SSH 连接开始的时刻（用于 16s 安全兜底，防止异常情况下动画常驻）。
    pub(crate) ssh_connecting_since: Option<std::time::Instant>,
    /// Settings Apply 平滑流光反馈截止时间。
    pub(crate) settings_applying_until: Option<std::time::Instant>,
}

/// 分屏预览底部 AI Agent 命令提案按钮。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CmdBarBtn {
    Run,
    Insert,
    Analyze,
    Dismiss,
}

/// 无边框标题栏窗口控制按钮（Windows / Linux）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(crate) enum WinBtn {
    Minimize,
    Maximize,
    Close,
}

/// 分屏预览面板头部按钮。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PreviewBtn {
    Fit,
    Tab,
    Close,
}

/// 终端内右侧分屏实时预览面板状态。
pub(crate) struct PreviewPane {
    pub(crate) title: String,
    pub(crate) path: Option<std::path::PathBuf>,
    pub(crate) view: MermaidView,
    /// 占窗口宽度的比例（默认 0.46，可在分割线拖拽调整）。
    pub(crate) ratio: f32,
    pub(crate) dragging_divider: bool,
    pub(crate) hover_btn: Option<PreviewBtn>,
    /// AI Agent 返回的待执行命令提案：`(command, is_dangerous)`。
    pub(crate) proposed_cmd: Option<(String, bool)>,
    pub(crate) hover_cmd_btn: Option<CmdBarBtn>,
}

const PREVIEW_HEADER_H: f32 = 30.0;
const PREVIEW_DIVIDER_W: f32 = 4.0;
#[cfg(not(target_os = "macos"))]
const WIN_BTN_W: f32 = 40.0;
#[cfg(not(target_os = "macos"))]
const WIN_CONTROLS_W: f32 = WIN_BTN_W * 3.0;

impl App {
    pub fn new(handle: tether_core::session::SessionHandle, config: Config) -> Self {
        let tether_core::session::SessionHandle { session, events_rx } = handle;
        let mut tab_bar = TabBar::new(TAB_BAR_HEIGHT);
        #[cfg(not(target_os = "macos"))]
        {
            tab_bar.window_controls_reserve = WIN_CONTROLS_W;
        }
        let tab_id = tab_bar.add_tab("Shell 1");
        let (pending_tx, pending_rx) = mpsc::unbounded_channel::<PendingMsg>();
        let (transfer_tx, mut transfer_rx) = mpsc::unbounded_channel::<TransferEvent>();
        let file_transfer = Arc::new(FileTransferService::new(transfer_tx));
        let pending_tx_clone = pending_tx.clone();
        tokio::spawn(async move {
            while let Some(ev) = transfer_rx.recv().await {
                let _ = pending_tx_clone.send(PendingMsg::TransferUpdate(ev));
            }
        });
        let theme = theme_from_appearance(&config.appearance);
        let theme_idx = Theme::names()
            .iter()
            .position(|n| *n == config.appearance.theme)
            .unwrap_or(0);
        let session = Arc::new(session);
        sync_session_theme(&session.grid, &theme);
        Self {
            sessions: vec![SessionEntry {
                events_rx,
                session,
                tab_id,
                input_line_buffer: String::new(),
            }],
            active: 0,
            tab_bar,
            theme,
            theme_idx,
            config,
            window: None,
            renderer: None,
            modifiers: ModifiersState::default(),
            window_size: winit::dpi::PhysicalSize::new(1024, 640),
            overlay: Overlay::Hidden,
            cursor_pos: None,
            pending_rx,
            pending_tx,
            selection: None,
            selection_dragging: false,
            last_click: None,
            context_menu: ContextMenu::new(),
            ime_preedit: false,
            ime_preedit_text: String::new(),
            ime_preedit_cursor: None,
            file_transfer,
            sftp_clients: HashMap::new(),
            ft_tabs: Vec::new(),
            mermaid_tabs: Vec::new(),
            mermaid_pending: Vec::new(),
            job_to_tab: HashMap::new(),
            pending_waker_running: false,
            mock_sftp_dir: None,
            pane_tree: None,
            hover_tab: None,
            hover_btn: None,
            config_file_sig: Arc::new(parking_lot::Mutex::new(read_config_file_sig())),
            pending_open_transfer: false,
            preview_pane: None,
            preview_watch: Arc::new(parking_lot::Mutex::new(None)),
            term_scrollbar_dragging: false,
            hover_win_btn: None,
            last_titlebar_click: None,
            tab_dragging: None,
            tab_drag_target: None,
            ai_history: Vec::new(),
            ai_busy: false,
            ai_panel_input: TextInput::new(
                "",
                "Ask AI (with terminal context)...",
                tether_ui::Rect::new(0.0, 0.0, 240.0, 28.0),
            ),
            ai_panel_input_focused: false,
            busy_started: std::time::Instant::now(),
            ssh_connecting_count: 0,
            ssh_connecting_since: None,
            settings_applying_until: None,
        }
    }

    pub fn run(self) -> Result<()> {
        let event_loop = EventLoop::new()?;
        let mut state = AppState { app: self };
        let mut menu_items = vec![
            MenuItem::new("Copy", MenuAction::Copy),
            MenuItem::new("Paste", MenuAction::Paste),
            MenuItem::new("Select All", MenuAction::SelectAll),
            MenuItem::new("Preview Markdown / Mermaid", MenuAction::PreviewSelection),
            MenuItem::new("Ask AI / Analyze Error", MenuAction::AskAi),
            MenuItem::new("Configure AI Provider", MenuAction::ConfigureAi),
        ];
        for profile in tether_core::session::detect_shell_profiles() {
            menu_items.push(MenuItem::new(
                format!("New: {}", profile.name),
                MenuAction::NewShellProfile {
                    name: profile.name,
                    program: profile.program,
                },
            ));
        }
        state.app.context_menu.set_items(menu_items);
        event_loop.run_app(&mut state)?;
        Ok(())
    }

    pub fn set_mock_sftp(&mut self, dir: std::path::PathBuf) {
        self.mock_sftp_dir = Some(dir);
    }

    pub fn queue_mermaid_open(&mut self, path: std::path::PathBuf) {
        self.mermaid_pending.push(path);
    }
}

pub struct AppState {
    app: App,
}

impl AppState {
    fn preview_pane_bounds(&self) -> Option<(tether_ui::Rect, f32)> {
        if !self.app.is_active_session() {
            return None;
        }
        let pane = self.app.preview_pane.as_ref()?;
        let sw = self.app.window_size.width as f32;
        let top = TAB_BAR_HEIGHT;
        let h = (self.app.window_size.height as f32 - TAB_BAR_HEIGHT - STATUS_BAR_HEIGHT).max(1.0);
        let min_term_w = 220.0_f32.min(sw * 0.45);
        let panel_w = (sw * pane.ratio).clamp(240.0, (sw - min_term_w).max(240.0));
        let divider_x = (sw - panel_w - PREVIEW_DIVIDER_W).max(min_term_w);
        let rect = tether_ui::Rect::new(
            divider_x + PREVIEW_DIVIDER_W,
            top,
            (sw - divider_x - PREVIEW_DIVIDER_W).max(1.0),
            h,
        );
        Some((rect, divider_x))
    }

    fn preview_header_rects(
        panel_rect: tether_ui::Rect,
    ) -> (tether_ui::Rect, tether_ui::Rect, tether_ui::Rect) {
        let close_rect = tether_ui::Rect::new(
            panel_rect.x + panel_rect.w - 30.0,
            panel_rect.y + 4.0,
            24.0,
            PREVIEW_HEADER_H - 8.0,
        );
        let popout_rect = tether_ui::Rect::new(
            close_rect.x - 54.0,
            panel_rect.y + 4.0,
            48.0,
            PREVIEW_HEADER_H - 8.0,
        );
        let fit_rect = tether_ui::Rect::new(
            popout_rect.x - 48.0,
            panel_rect.y + 4.0,
            42.0,
            PREVIEW_HEADER_H - 8.0,
        );
        (fit_rect, popout_rect, close_rect)
    }

    #[cfg(not(target_os = "macos"))]
    fn hit_win_btn(x: f32, y: f32, sw: f32) -> Option<WinBtn> {
        if y < 0.0 || y >= TAB_BAR_HEIGHT {
            return None;
        }
        let start_x = sw - WIN_CONTROLS_W;
        if x < start_x || x >= sw {
            return None;
        }
        let idx = ((x - start_x) / WIN_BTN_W).floor() as i32;
        match idx {
            0 => Some(WinBtn::Minimize),
            1 => Some(WinBtn::Maximize),
            2 => Some(WinBtn::Close),
            _ => None,
        }
    }

    #[cfg(target_os = "macos")]
    fn hit_win_btn(_x: f32, _y: f32, _sw: f32) -> Option<WinBtn> {
        None
    }

    #[cfg(not(target_os = "macos"))]
    fn resize_direction_at(x: f32, y: f32, sw: f32, sh: f32) -> Option<winit::window::ResizeDirection> {
        let edge = 5.0;
        let left = x <= edge;
        let right = x >= sw - edge;
        let top = y <= edge;
        let bottom = y >= sh - edge;
        use winit::window::ResizeDirection::*;
        match (left, right, top, bottom) {
            (true, _, true, _) => Some(NorthWest),
            (_, true, true, _) => Some(NorthEast),
            (true, _, _, true) => Some(SouthWest),
            (_, true, _, true) => Some(SouthEast),
            (true, _, _, _) => Some(West),
            (_, true, _, _) => Some(East),
            (_, _, true, _) => Some(North),
            (_, _, _, true) => Some(South),
            _ => None,
        }
    }

    /// 计算终端右侧极简胶囊滚动条与「↓ Bottom」徽章位置。
    fn term_scrollbar_layout(
        &self,
    ) -> Option<(tether_ui::Rect, tether_ui::Rect, Option<tether_ui::Rect>, usize, usize, usize)> {
        if !self.app.is_active_session() || self.app.pane_tree.is_some() {
            return None;
        }
        let entry = self.app.active_session_entry()?;
        let grid = &entry.session.grid;
        if grid.alt_screen() {
            return None;
        }
        let sb_len = grid.scrollback_len();
        if sb_len == 0 {
            return None;
        }
        let vis_rows = self.terminal_size().rows as usize;
        let offset = grid.scroll_offset();
        let right_x = match self.preview_pane_bounds() {
            Some((_, divider_x)) => divider_x,
            None => self.app.window_size.width as f32,
        };
        let track_y = TAB_BAR_HEIGHT + 6.0;
        let track_h = (self.app.window_size.height as f32
            - TAB_BAR_HEIGHT
            - STATUS_BAR_HEIGHT
            - 12.0)
            .max(24.0);
        let track_rect = tether_ui::Rect::new(right_x - 9.0, track_y, 5.0, track_h);
        let total = sb_len + vis_rows.max(1);
        let ratio = (vis_rows as f32 / total as f32).clamp(0.06, 1.0);
        let thumb_h = (track_h * ratio).max(26.0);
        let progress = 1.0 - (offset as f32 / sb_len as f32).clamp(0.0, 1.0);
        let thumb_y = track_y + (track_h - thumb_h) * progress;
        let thumb_rect = tether_ui::Rect::new(right_x - 9.0, thumb_y, 5.0, thumb_h);
        let badge_rect = if offset > 0 {
            let bw = 104.0;
            let bh = 26.0;
            Some(tether_ui::Rect::new(
                (right_x - bw - 18.0).max(12.0),
                self.app.window_size.height as f32 - STATUS_BAR_HEIGHT - bh - 12.0,
                bw,
                bh,
            ))
        } else {
            None
        };
        Some((track_rect, thumb_rect, badge_rect, sb_len, vis_rows, offset))
    }

    fn split_term_width(sw: f32, preview_ratio: Option<f32>) -> f32 {
        match preview_ratio {
            Some(ratio) => {
                let min_term_w = 220.0_f32.min(sw * 0.45);
                let panel_w = (sw * ratio).clamp(240.0, (sw - min_term_w).max(240.0));
                (sw - panel_w - PREVIEW_DIVIDER_W).max(min_term_w)
            }
            None => sw,
        }
    }

    fn effective_terminal_size(&self) -> Size {
        let (cw, ch) = match &self.app.renderer {
            Some(r) => r.cell_size(),
            None => tether_render::cell_size_for(self.app.config.appearance.font_size),
        };
        let avail_w = Self::split_term_width(
            self.app.window_size.width as f32,
            self.app.preview_pane.as_ref().map(|p| p.ratio),
        );
        let h = (self.app.window_size.height as f32 - TAB_BAR_HEIGHT - STATUS_BAR_HEIGHT).max(1.0);
        Size {
            cols: (avail_w / cw).floor().max(1.0) as u16,
            rows: (h / ch).floor().max(1.0) as u16,
        }
    }

    fn sync_all_session_sizes(&self) {
        if self.app.pane_tree.is_some() {
            self.sync_pane_sizes();
            return;
        }
        let size = self.effective_terminal_size();
        for entry in &self.app.sessions {
            let _ = entry.session.input_tx.try_send(InputEvent::Resize(size));
        }
    }

    fn open_preview_pane_file(&mut self, path: std::path::PathBuf) {
        let is_bare_mermaid = path
            .extension()
            .and_then(|s| s.to_str())
            .map(|ext| matches!(ext.to_ascii_lowercase().as_str(), "mmd" | "mermaid"))
            .unwrap_or(false);
        let sig = read_file_sig(&path);
        let view = match std::fs::read_to_string(&path) {
            Err(e) => MermaidView::error(format!("Failed to read {}: {}", path.display(), e)),
            Ok(text) => {
                let blocks = tether_core::mermaid::parse_markdown_document(&text, is_bare_mermaid);
                if blocks.is_empty() {
                    MermaidView::error(format!("Document is empty: {}", path.display()))
                } else {
                    MermaidView::from_document(blocks)
                }
            }
        };
        let title = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("preview.md")
            .to_string();
        let (ratio, fit_width) = self
            .app
            .preview_pane
            .as_ref()
            .map(|p| (p.ratio, p.view.fit_width))
            .unwrap_or((0.46, false));
        let mut view = view;
        view.fit_width = fit_width;
        *self.app.preview_watch.lock() = Some((path.clone(), sig));
        self.app.preview_pane = Some(PreviewPane {
            title,
            path: Some(path),
            view,
            ratio,
            dragging_divider: false,
            hover_btn: None,
            proposed_cmd: None,
            hover_cmd_btn: None,
        });
        self.sync_all_session_sizes();
    }

    fn open_preview_pane_inline(&mut self, title: impl Into<String>, text: String, is_bare_mermaid: bool) {
        let title = title.into();
        let blocks = tether_core::mermaid::parse_markdown_document(&text, is_bare_mermaid);
        let mut view = if blocks.is_empty() {
            MermaidView::error("Selected text is empty".to_string())
        } else {
            MermaidView::from_document(blocks)
        };
        let (ratio, fit_width) = self
            .app
            .preview_pane
            .as_ref()
            .map(|p| (p.ratio, p.view.fit_width))
            .unwrap_or((0.46, false));
        view.fit_width = fit_width;
        *self.app.preview_watch.lock() = None;
        self.app.preview_pane = Some(PreviewPane {
            title,
            path: None,
            view,
            ratio,
            dragging_divider: false,
            hover_btn: None,
            proposed_cmd: None,
            hover_cmd_btn: None,
        });
        self.sync_all_session_sizes();
    }

    fn preview_cmd_bar_rects(
        panel_rect: tether_ui::Rect,
        has_ai_input: bool,
    ) -> (tether_ui::Rect, tether_ui::Rect, tether_ui::Rect, tether_ui::Rect, tether_ui::Rect) {
        const CMD_BAR_H: f32 = 74.0;
        let input_reserve = if has_ai_input { 44.0 } else { 0.0 };
        let bar = tether_ui::Rect::new(
            panel_rect.x,
            panel_rect.y + panel_rect.h - input_reserve - CMD_BAR_H,
            panel_rect.w,
            CMD_BAR_H,
        );
        let by = bar.y + 40.0;
        let bh = 26.0;
        let run_r = tether_ui::Rect::new(bar.x + 12.0, by, 68.0, bh);
        let ins_r = tether_ui::Rect::new(run_r.x + run_r.w + 8.0, by, 76.0, bh);
        let ana_r = tether_ui::Rect::new(ins_r.x + ins_r.w + 8.0, by, 86.0, bh);
        let dis_r = tether_ui::Rect::new(bar.x + bar.w - 36.0, by, 24.0, bh);
        (bar, run_r, ins_r, ana_r, dis_r)
    }

    fn preview_ai_input_rects(
        panel_rect: tether_ui::Rect,
    ) -> (tether_ui::Rect, tether_ui::Rect, tether_ui::Rect) {
        const AI_INPUT_BAR_H: f32 = 44.0;
        let bar = tether_ui::Rect::new(
            panel_rect.x,
            panel_rect.y + panel_rect.h - AI_INPUT_BAR_H,
            panel_rect.w,
            AI_INPUT_BAR_H,
        );
        let send_w = 64.0;
        let send_r = tether_ui::Rect::new(bar.x + bar.w - 10.0 - send_w, bar.y + 8.0, send_w, 28.0);
        let input_r = tether_ui::Rect::new(
            bar.x + 10.0,
            bar.y + 8.0,
            (send_r.x - bar.x - 18.0).max(80.0),
            28.0,
        );
        (bar, input_r, send_r)
    }

    fn capture_recent_terminal_text(&self, max_lines: usize) -> String {
        let Some(entry) = self.app.active_session_entry() else {
            return String::new();
        };
        let mut lines: Vec<String> = Vec::new();
        let sb = entry.session.grid.scrollback_snapshot();
        for row in sb.iter() {
            let s: String = row
                .iter()
                .filter(|c| c.flags.0 & tether_core::terminal::cell::CellFlags::PLACEHOLDER.0 == 0)
                .map(|c| c.character)
                .collect();
            let trimmed = s.trim_end();
            if !trimmed.is_empty() {
                lines.push(trimmed.to_string());
            }
        }
        let snap = entry.session.grid.snapshot();
        for row in snap.iter() {
            let s: String = row
                .iter()
                .filter(|c| c.flags.0 & tether_core::terminal::cell::CellFlags::PLACEHOLDER.0 == 0)
                .map(|c| c.character)
                .collect();
            let trimmed = s.trim_end();
            if !trimmed.is_empty() {
                lines.push(trimmed.to_string());
            }
        }
        let start = lines.len().saturating_sub(max_lines);
        lines[start..].join("\n")
    }

    fn open_ai_prompt(&mut self) {
        let mut input = tether_ui::TextInput::new(
            "",
            "",
            tether_ui::Rect::new(0.0, 0.0, 600.0, 32.0),
        );
        input.placeholder = "Ask AI Agent (e.g. 'find large log files' or 'explain last error')".to_string();
        input.focused = true;
        self.app.overlay = Overlay::AiPrompt(input);
    }

    fn open_ai_config(&mut self) {
        let st = crate::overlay::AiConfigState::from_config(&self.app.config.ai);
        let should_probe = st.tab == 1 && !st.base_url.value.trim().is_empty();
        self.app.overlay = Overlay::AiConfig(st);
        if should_probe {
            self.trigger_acp_model_discovery();
        }
    }

    fn trigger_acp_model_discovery(&mut self) {
        let (command, args) = if let Overlay::AiConfig(ref mut cfg) = self.app.overlay {
            if cfg.tab != 1 {
                return;
            }
            let cmd = cfg.base_url.value.trim().to_string();
            if cmd.is_empty() {
                return;
            }
            let args: Vec<String> = cfg
                .model
                .value
                .split_whitespace()
                .map(|s| s.to_string())
                .collect();
            cfg.acp_status_msg = "Querying models via ACP...".to_string();
            (cmd, args)
        } else {
            return;
        };
        let tx = self.app.pending_tx.clone();
        let w = self.app.window.clone();
        tokio::spawn(async move {
            let result = tether_core::ai::discover_acp_models(&command, &args, None).await;
            let _ = tx.send(PendingMsg::AcpModelsReady { command, result });
            if let Some(win) = w {
                win.request_redraw();
            }
        });
    }

    fn save_ai_config(
        &mut self,
        provider_idx: usize,
        base_url: String,
        model: String,
        raw_key: String,
        context_lines: String,
        temperature: String,
        max_tokens: String,
        system_prompt: String,
        acp_model: String,
        acp_reasoning_effort: String,
        use_acp: bool,
    ) {
        self.app.config.ai.agent_mode = if use_acp { "acp" } else { "api" }.to_string();
        if provider_idx == 2 {
            self.app.config.ai.acp_command = base_url;
            self.app.config.ai.acp_args = model
                .split_whitespace()
                .map(|s| s.to_string())
                .collect();
            self.app.config.ai.acp_model = acp_model;
            self.app.config.ai.acp_reasoning_effort = acp_reasoning_effort;
        } else {
            let provider = if provider_idx == 1 {
                "anthropic"
            } else {
                "openai"
            }
            .to_string();
            self.app.config.ai.provider = provider;
            self.app.config.ai.base_url = base_url;
            self.app.config.ai.model = model;
        }
        if let Ok(n) = context_lines.trim().parse::<usize>() {
            self.app.config.ai.context_lines = n.min(500);
        }
        if let Ok(t) = temperature.trim().parse::<f32>() {
            self.app.config.ai.temperature = t.clamp(0.0, 2.0);
        }
        if let Ok(m) = max_tokens.trim().parse::<u32>() {
            self.app.config.ai.max_tokens = m.clamp(64, 16384);
        }
        self.app.config.ai.system_prompt = system_prompt.trim().to_string();
        if !raw_key.is_empty() {
            match tether_core::vault::encrypt_password(&raw_key) {
                Ok(enc) => self.app.config.ai.api_key_encrypted = enc,
                Err(e) => {
                    self.app.overlay = Overlay::Toast {
                        message: format!("Failed to encrypt API key: {e}"),
                        shown_at: std::time::Instant::now(),
                    };
                    return;
                }
            }
        }
        self.app.settings_applying_until =
            Some(std::time::Instant::now() + std::time::Duration::from_millis(650));
        let cfg_snapshot = self.app.config.clone();
        let sig_arc = Arc::clone(&self.app.config_file_sig);
        std::thread::spawn(move || {
            if let Err(e) = cfg_snapshot.save() {
                tracing::warn!("failed to save AI config: {}", e);
            } else {
                *sig_arc.lock() = read_config_file_sig();
            }
        });
        let toast_msg = if self.app.config.ai.agent_mode.eq_ignore_ascii_case("acp") {
            let bin = std::path::Path::new(&self.app.config.ai.acp_command)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&self.app.config.ai.acp_command);
            let m = if self.app.config.ai.acp_model.trim().is_empty() {
                "default"
            } else {
                self.app.config.ai.acp_model.trim()
            };
            let th = if self.app.config.ai.acp_reasoning_effort.trim().is_empty() {
                "default"
            } else {
                self.app.config.ai.acp_reasoning_effort.trim()
            };
            format!("Saved ACP: {bin} ({m}, think={th})")
        } else {
            format!(
                "Saved API: {} / {} (ctx={})",
                self.app.config.ai.provider,
                self.app.config.ai.model,
                self.app.config.ai.context_lines
            )
        };
        self.app.overlay = Overlay::Toast {
            message: toast_msg,
            shown_at: std::time::Instant::now(),
        };
    }

    fn start_ai_request(&mut self, title: &str, user_prompt: String, include_terminal_ctx: bool) {
        if self.app.ai_busy {
            self.app.overlay = Overlay::Toast {
                message: "AI request already running...".to_string(),
                shown_at: std::time::Instant::now(),
            };
            return;
        }
        let ctx_lines = self.app.config.ai.context_lines.min(500);
        let ctx_text = if include_terminal_ctx && ctx_lines > 0 {
            self.capture_recent_terminal_text(ctx_lines)
        } else {
            String::new()
        };
        let composed = if ctx_text.is_empty() {
            user_prompt.clone()
        } else {
            format!(
                "{user_prompt}\n\nRecent terminal output:\n```\n{ctx_text}\n```"
            )
        };
        let provider_name = if self.app.config.ai.agent_mode.eq_ignore_ascii_case("acp") {
            let m = if self.app.config.ai.acp_model.trim().is_empty() {
                "default"
            } else {
                self.app.config.ai.acp_model.trim()
            };
            format!("acp / {} ({m})", self.app.config.ai.acp_command)
        } else {
            format!(
                "{} / {}",
                self.app.config.ai.provider, self.app.config.ai.model
            )
        };
        self.open_preview_pane_inline(
            format!("AI · {title}"),
            format!(
                "# Tether AI Agent\n\n> Provider: `{provider_name}`\n\nAnalyzing terminal context and preparing response..."
            ),
            false,
        );
        self.app.ai_busy = true;
        let mut msgs = self.app.ai_history.clone();
        if msgs.len() > 8 {
            msgs = msgs[msgs.len() - 8..].to_vec();
        }
        msgs.push(tether_core::ai::AiMessage {
            role: "user".to_string(),
            content: composed.clone(),
        });
        let cfg = self.app.config.ai.clone();
        let shell_hint = if cfg!(windows) {
            "Windows PowerShell / cmd"
        } else if cfg!(target_os = "macos") {
            "macOS zsh / bash"
        } else {
            "Linux bash / sh"
        }
        .to_string();
        let tx = self.app.pending_tx.clone();
        let w = self.app.window.clone();
        let req_title = title.to_string();
        tokio::spawn(async move {
            let result = if cfg.agent_mode.eq_ignore_ascii_case("acp") {
                tether_core::ai::ask_acp_agent_with_model(
                    &cfg.acp_command,
                    &cfg.acp_args,
                    Some(cfg.acp_model.as_str()),
                    Some(cfg.acp_reasoning_effort.as_str()),
                    None,
                    &composed,
                    &shell_hint,
                    &cfg.system_prompt,
                )
                .await
            } else {
                tether_core::ai::ask_ai(&cfg, &msgs, &shell_hint).await
            };
            match result {
                Ok(reply) => {
                    let _ = tx.send(PendingMsg::AiReplyReady {
                        title: req_title,
                        reply,
                        user_msg: composed,
                    });
                }
                Err(err) => {
                    let _ = tx.send(PendingMsg::AiError(err));
                }
            }
            if let Some(win) = w {
                win.request_redraw();
            }
        });
    }

    fn terminal_size(&self) -> Size {
        self.effective_terminal_size()
    }

    fn cell_from_point(&self, x: f32, y: f32) -> Option<(usize, usize)> {
        let max_y = self.app.window_size.height as f32 - STATUS_BAR_HEIGHT;
        if y < TAB_BAR_HEIGHT || y >= max_y {
            return None;
        }
        if let Some((_, divider_x)) = self.preview_pane_bounds() {
            if x >= divider_x {
                return None;
            }
        }
        let (cw, ch) = match &self.app.renderer {
            Some(r) => r.cell_size(),
            None => tether_render::cell_size_for(16.0),
        };
        let col = (x / cw).floor().max(0.0) as usize;
        let row = ((y - TAB_BAR_HEIGHT) / ch).floor().max(0.0) as usize;
        let size = self.terminal_size();
        let col = col.min(size.cols as usize - 1);
        let row = row.min(size.rows as usize - 1);
        Some((col, row))
    }

    /// 返回当前激活的异步等待状态标签（用于驱动 GPU 着色器流光进度条）。
    fn active_busy_label(&self) -> Option<&'static str> {
        let now = std::time::Instant::now();
        if self.app.ssh_connecting_count > 0 {
            if self
                .app
                .ssh_connecting_since
                .map_or(false, |t| now.duration_since(t).as_secs() < 16)
            {
                return Some("Connecting SSH...");
            }
        }
        if self
            .app
            .settings_applying_until
            .map_or(false, |until| now < until)
        {
            return Some("Applying settings...");
        }
        if self.app.ai_busy {
            return Some("AI thinking...");
        }
        if self.app.ft_tabs.iter().any(|ft| ft.state.loading_remote) {
            return Some("Loading remote...");
        }
        None
    }

    fn drain_pending(&mut self) {
        let pending_mermaid = std::mem::take(&mut self.app.mermaid_pending);
        for path in pending_mermaid {
            self.open_mermaid_tab(path);
        }
        while let Ok(msg) = self.app.pending_rx.try_recv() {
            match msg {
                PendingMsg::Session(pending) => {
                    self.app.ssh_connecting_count = self.app.ssh_connecting_count.saturating_sub(1);
                    if self.app.ssh_connecting_count == 0 {
                        self.app.ssh_connecting_since = None;
                    }
                    sync_session_theme(&pending.session.grid, &self.app.theme);
                    let tab_id = self.app.tab_bar.add_tab(&pending.title);
                    self.app.sessions.push(SessionEntry {
                        session: pending.session,
                        events_rx: pending.events_rx,
                        tab_id,
                        input_line_buffer: String::new(),
                    });
                    self.app.active = self.app.tab_bar.tabs.len().saturating_sub(1);
                    self.app.tab_bar.active = self.app.active;
                    // 连接成功后自动关闭 "Connecting..." 提示
                    if let Overlay::Toast { ref message, .. } = self.app.overlay {
                        if message.starts_with("Connecting to ") {
                            self.app.overlay = Overlay::Hidden;
                        }
                    }
                    if let Some(window) = &self.app.window {
                        window.request_redraw();
                    }
                    if self.app.pending_open_transfer {
                        self.app.pending_open_transfer = false;
                        self.open_file_transfer_panel();
                    }
                }
                PendingMsg::Error(message) => {
                    if message.starts_with("SSH ") {
                        self.app.ssh_connecting_count =
                            self.app.ssh_connecting_count.saturating_sub(1);
                        if self.app.ssh_connecting_count == 0 {
                            self.app.ssh_connecting_since = None;
                        }
                    }
                    self.app.pending_open_transfer = false;
                    self.app.overlay = Overlay::Toast {
                        message,
                        shown_at: std::time::Instant::now(),
                    };
                }
                PendingMsg::TransferUpdate(event) => {
                    self.apply_transfer_event(event);
                }
                PendingMsg::SftpReady { session_id, client } => {
                    self.apply_sftp_ready(session_id, client);
                }
                PendingMsg::RemoteListReady {
                    tab_id,
                    path,
                    entries,
                } => {
                    if let Some(ft) = self.app.ft_tabs.iter_mut().find(|t| t.tab_id == tab_id) {
                        if ft.state.remote_path == path {
                            ft.state.set_remote_entries(entries);
                        }
                    }
                }
                PendingMsg::MkdirDone {
                    tab_id,
                    session_id,
                    remote_dir,
                    created_path,
                } => {
                    self.app.overlay = Overlay::Toast {
                        message: format!("Created {created_path}"),
                        shown_at: std::time::Instant::now(),
                    };
                    self.fetch_remote_dir(tab_id, session_id, remote_dir);
                }
                PendingMsg::SftpOpDone {
                    tab_id,
                    session_id,
                    remote_dir,
                    message,
                } => {
                    self.app.overlay = Overlay::Toast {
                        message,
                        shown_at: std::time::Instant::now(),
                    };
                    self.fetch_remote_dir(tab_id, session_id, remote_dir);
                }
                PendingMsg::ConfigReloaded(new_cfg) => {
                    self.apply_reloaded_config(new_cfg);
                }
                PendingMsg::PreviewReloaded { path, content } => {
                    if let Some(pane) = self.app.preview_pane.as_mut() {
                        if pane.path.as_ref() == Some(&path) {
                            let is_mmd = path
                                .extension()
                                .and_then(|s| s.to_str())
                                .map(|ext| matches!(ext.to_ascii_lowercase().as_str(), "mmd" | "mermaid"))
                                .unwrap_or(false);
                            let old_sx = pane.view.scroll_x;
                            let old_sy = pane.view.scroll_y;
                            let old_fit = pane.view.fit_width;
                            let blocks = tether_core::mermaid::parse_markdown_document(&content, is_mmd);
                            let mut new_view = if blocks.is_empty() {
                                MermaidView::error(format!("Document is empty: {}", path.display()))
                            } else {
                                MermaidView::from_document(blocks)
                            };
                            new_view.scroll_x = old_sx;
                            new_view.scroll_y = old_sy;
                            new_view.fit_width = old_fit;
                            pane.view = new_view;
                            tracing::info!(path = %path.display(), "hot-reloaded preview pane file");
                        }
                    }
                }
                PendingMsg::AiReplyReady {
                    title,
                    reply,
                    user_msg,
                } => {
                    self.app.ai_busy = false;
                    self.app.ai_history.push(tether_core::ai::AiMessage {
                        role: "user".to_string(),
                        content: user_msg,
                    });
                    self.app.ai_history.push(tether_core::ai::AiMessage {
                        role: "assistant".to_string(),
                        content: reply.markdown.clone(),
                    });
                    let proposed = reply.proposed_command.map(|c| (c, reply.is_dangerous));
                    self.open_preview_pane_inline(
                        format!("AI · {title}"),
                        reply.markdown,
                        false,
                    );
                    if let Some(pane) = self.app.preview_pane.as_mut() {
                        pane.proposed_cmd = proposed;
                    }
                }
                PendingMsg::AiError(err) => {
                    self.app.ai_busy = false;
                    let hint = if err.contains("ResourcePoolNoMatchingBinding") {
                        "The selected ACP model/thinking level has no available resource pool binding on the server right now. Try switching to another **Model** or **Thinking** level (e.g. `high` / `default`) in **AI Provider Settings -> Local ACP Agent**, or switch **Active: API**."
                    } else if self.app.config.ai.agent_mode.eq_ignore_ascii_case("acp") {
                        "Local ACP agent failed. Check its login/API key, pick another agent (e.g. `opencode`, `hermes-acp`, `agy`), or toggle **Active Backend** to **API Agent** in AI Provider Settings."
                    } else {
                        "Right-click -> **Configure AI Provider** to set your OpenAI / DeepSeek / Ollama / Anthropic endpoint and API key."
                    };
                    self.open_preview_pane_inline(
                        "AI · Error",
                        format!("# AI Request Failed\n\n> {err}\n\n{hint}"),
                        false,
                    );
                }
                PendingMsg::AcpModelsReady { command, result } => {
                    if let Overlay::AiConfig(ref mut cfg) = self.app.overlay {
                        cfg.apply_acp_models(&command, result);
                    }
                }
            }
        }
    }

    fn apply_sftp_ready(&mut self, session_id: uuid::Uuid, client: Arc<SftpSession>) {
        self.app.sftp_clients.insert(session_id, Arc::clone(&client));
        let title = self
            .app
            .sessions
            .iter()
            .find(|e| e.session.id == session_id)
            .map(|e| {
                format!(
                    "{}@{}",
                    e.session.ssh_user().unwrap_or("user"),
                    e.session.ssh_host().unwrap_or("host")
                )
            })
            .unwrap_or_else(|| "sftp".into());
        // 关闭 "Opening SFTP channel..." 提示
        if let Overlay::Toast { ref message, .. } = self.app.overlay {
            if message.starts_with("Opening SFTP") {
                self.app.overlay = Overlay::Hidden;
            }
        }
        self.open_ft_tab(title, Some(session_id), false);
    }

    fn open_mermaid_tab(&mut self, path: std::path::PathBuf) {
        self.open_mermaid_tab_internal(path, false);
    }

    fn open_mermaid_tab_internal(&mut self, path: std::path::PathBuf, _inline: bool) {
        let is_bare_mermaid = path
            .extension()
            .and_then(|s| s.to_str())
            .map(|ext| matches!(ext.to_ascii_lowercase().as_str(), "mmd" | "mermaid"))
            .unwrap_or(false);
        let view = match std::fs::read_to_string(&path) {
            Err(e) => MermaidView::error(format!("Failed to read {}: {}", path.display(), e)),
            Ok(text) => {
                let blocks = tether_core::mermaid::parse_markdown_document(&text, is_bare_mermaid);
                if blocks.is_empty() {
                    MermaidView::error(format!("Document is empty: {}", path.display()))
                } else {
                    MermaidView::from_document(blocks)
                }
            }
        };
        let title = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("document")
            .to_string();
        let tab_id = self
            .app
            .tab_bar
            .add_tab_kind(&format!("\u{1F4D0} {}", title), TabKind::MermaidDiagram);
        self.app.active = self.app.tab_bar.active;
        self.app.mermaid_tabs.push(MermaidDiagramTab {
            tab_id,
            path,
            view,
        });
    }

    fn open_ft_tab(&mut self, title: String, owner_session_id: Option<uuid::Uuid>, mock: bool) {
        let sw = self.app.window_size.width as f32;
        let area_h =
            (self.app.window_size.height as f32 - TAB_BAR_HEIGHT - STATUS_BAR_HEIGHT).max(0.0);
        let local_path = dirs::home_dir().unwrap_or_else(|| std::path::PathBuf::from("."));
        let local_entries = list_local_dir(&local_path);
        let mut state = FileTransferState::new(
            title.clone(),
            local_path,
            local_entries,
            sw,
            area_h,
        );
        if mock {
            if let Some(dir) = &self.app.mock_sftp_dir {
                state.remote_path = dir.to_string_lossy().to_string();
                state.set_remote_entries(list_local_dir(dir));
                state.loading_remote = false;
            }
        }
        let tab_id = self
            .app
            .tab_bar
            .add_tab_kind(&format!("\u{21C4} {}", title), TabKind::FileTransfer(owner_session_id));
        self.app.active = self.app.tab_bar.active;
        self.app.ft_tabs.push(FileTransferTab {
            tab_id,
            owner_session_id,
            mock,
            state,
        });
        if !mock {
            if let Some(sid) = owner_session_id {
                self.fetch_remote_dir(tab_id, sid, "/".to_string());
            }
        }
    }

    fn fetch_remote_dir(&mut self, tab_id: usize, session_id: uuid::Uuid, path: String) {
        let client = match self.app.sftp_clients.get(&session_id) {
            Some(c) => Arc::clone(c),
            None => {
                self.app.overlay = Overlay::Toast {
                    message: "SFTP client is not connected".to_string(),
                    shown_at: std::time::Instant::now(),
                };
                return;
            }
        };
        if let Some(ft) = self.app.ft_tabs.iter_mut().find(|t| t.tab_id == tab_id) {
            ft.state.remote_path = path.clone();
            ft.state.loading_remote = true;
        }
        let tx = self.app.pending_tx.clone();
        let waker = self.app.window.as_ref().map(|w| Arc::clone(w));
        tokio::spawn(async move {
            match tokio::time::timeout(
                std::time::Duration::from_secs(12),
                client.read_dir(&path),
            )
            .await
            {
                Ok(Ok(read_dir)) => {
                    let mut entries = Vec::new();
                    if path != "/" {
                        entries.push(FsEntry {
                            name: "..".to_string(),
                            is_dir: true,
                            size: 0,
                            mtime: None,
                        });
                    }
                    let mut list: Vec<FsEntry> = Vec::new();
                    for entry in read_dir {
                        let name = entry.file_name();
                        if name == "." || name == ".." {
                            continue;
                        }
                        let md = entry.metadata();
                        list.push(FsEntry {
                            name,
                            is_dir: md.is_dir(),
                            size: md.len(),
                            mtime: md.mtime.map(|m| m as i64),
                        });
                    }
                    list.sort_by(|a, b| match (a.is_dir, b.is_dir) {
                        (true, false) => std::cmp::Ordering::Less,
                        (false, true) => std::cmp::Ordering::Greater,
                        _ => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
                    });
                    entries.extend(list);
                    let _ = tx.send(PendingMsg::RemoteListReady {
                        tab_id,
                        path,
                        entries,
                    });
                }
                Ok(Err(e)) => {
                    tracing::error!(path = %path, err = %e, "SFTP read_dir failed");
                    let _ = tx.send(PendingMsg::Error(format!(
                        "SFTP list failed ({path}): {e}"
                    )));
                    let _ = tx.send(PendingMsg::RemoteListReady {
                        tab_id,
                        path,
                        entries: vec![FsEntry {
                            name: "..".to_string(),
                            is_dir: true,
                            size: 0,
                            mtime: None,
                        }],
                    });
                }
                Err(_) => {
                    tracing::error!(path = %path, "SFTP read_dir timed out");
                    let _ = tx.send(PendingMsg::Error(format!(
                        "SFTP list timed out ({path})"
                    )));
                }
            }
            if let Some(w) = waker {
                w.request_redraw();
            }
        });
    }

    fn apply_transfer_event(&mut self, event: TransferEvent) {
        let jobs = self.app.file_transfer.snapshot();
        let tab_id = match &event {
            TransferEvent::Started { id }
            | TransferEvent::Progress { id, .. }
            | TransferEvent::Completed { id, .. }
            | TransferEvent::Failed { id, .. } => self.app.job_to_tab.get(id).copied(),
        };
        let tab_id = match tab_id {
            Some(t) => t,
            None => return,
        };
        let mut refresh_target: Option<(usize, Option<uuid::Uuid>, bool, String, std::path::PathBuf)> =
            None;
        if let Some(ft) = self.app.ft_tabs.iter_mut().find(|t| t.tab_id == tab_id) {
            let state = &mut ft.state;
            match event {
                TransferEvent::Started { id } => {
                    if let Some(j) = jobs.iter().find(|j| j.id == id) {
                        let entry = job_to_ui_entry(j);
                        state.add_transfer(entry);
                    }
                }
                TransferEvent::Progress {
                    id,
                    bytes_done,
                    bytes_total,
                } => {
                    state.update_transfer(
                        id,
                        bytes_done,
                        bytes_total,
                        TransferUiStatus::Running,
                        None,
                    );
                }
                TransferEvent::Completed { id, bytes } => {
                    state.update_transfer(id, bytes, bytes, TransferUiStatus::Completed, None);
                    // 传输完成后自动刷新远端或本地目录
                    refresh_target = Some((
                        tab_id,
                        ft.owner_session_id,
                        ft.mock,
                        state.remote_path.clone(),
                        state.local_path.clone(),
                    ));
                }
                TransferEvent::Failed { id, error } => {
                    let total = jobs
                        .iter()
                        .find(|j| j.id == id)
                        .map(|j| j.bytes_total)
                        .unwrap_or(0);
                    let done = jobs
                        .iter()
                        .find(|j| j.id == id)
                        .map(|j| j.bytes_done)
                        .unwrap_or(0);
                    state.update_transfer(
                        id,
                        done,
                        total,
                        TransferUiStatus::Failed,
                        Some(error),
                    );
                }
            }
        }
        if let Some((tid, owner_sid, mock, rp, lp)) = refresh_target {
            if let Some(ft) = self.app.ft_tabs.iter_mut().find(|t| t.tab_id == tid) {
                ft.state.set_local_entries(list_local_dir_at_path(&lp));
                if mock {
                    ft.state
                        .set_remote_entries(list_local_dir_at_path(std::path::Path::new(&rp)));
                }
            }
            if !mock {
                if let Some(sid) = owner_sid {
                    self.fetch_remote_dir(tid, sid, rp);
                }
            }
        }
    }

    fn open_ssh_dialog(&mut self) {
        let sw = self.app.window_size.width as f32;
        let sh = self.app.window_size.height as f32;
        self.app.overlay = Overlay::SshDialog(SshDialogState::new(
            &self.app.config.connections,
            sw,
            sh,
        ));
    }

    fn connected_ssh_entry(&self) -> Option<&SessionEntry> {
        if let Some(entry) = self.app.active_session_entry() {
            if entry.session.is_ssh() {
                return Some(entry);
            }
        }
        self.app
            .sessions
            .iter()
            .rev()
            .find(|entry| entry.session.is_ssh())
    }

    fn open_file_transfer_panel(&mut self) {
        if self.app.mock_sftp_dir.is_some() {
            self.open_ft_tab("local (mock)".to_string(), None, true);
            return;
        }
        let Some(entry) = self.connected_ssh_entry() else {
            self.app.pending_open_transfer = true;
            self.open_ssh_dialog();
            return;
        };
        let session_id = entry.session.id;
        let session = Arc::clone(&entry.session);
        let title = format!(
            "{}@{}",
            session.ssh_user().unwrap_or("user"),
            session.ssh_host().unwrap_or("host")
        );
        if self.app.sftp_clients.contains_key(&session_id) {
            self.open_ft_tab(title, Some(session_id), false);
            return;
        }
        self.app.overlay = Overlay::Toast {
            message: format!("Opening SFTP channel ({title})..."),
            shown_at: std::time::Instant::now(),
        };
        let tx = self.app.pending_tx.clone();
        let waker = self.app.window.as_ref().map(|w| Arc::clone(w));
        tokio::spawn(async move {
            match tokio::time::timeout(std::time::Duration::from_secs(15), session.open_sftp())
                .await
            {
                Ok(Ok(client)) => {
                    let _ = tx.send(PendingMsg::SftpReady {
                        session_id,
                        client: Arc::new(client),
                    });
                }
                Ok(Err(e)) => {
                    tracing::error!(session = %session_id, err = %e, "failed to open SFTP channel");
                    let _ = tx.send(PendingMsg::Error(format!("SFTP connect failed: {e}")));
                }
                Err(_) => {
                    tracing::error!(session = %session_id, "SFTP channel open timed out (15s)");
                    let _ = tx.send(PendingMsg::Error(
                        "SFTP connect timed out after 15s".to_string(),
                    ));
                }
            }
            if let Some(w) = waker {
                w.request_redraw();
            }
        });
    }

    fn open_search_overlay(&mut self) {
        let sw = self.app.window_size.width as f32;
        let w = (sw * 0.42).max(320.0).min(460.0);
        let x = (sw - w - 16.0).max(8.0);
        let y = TAB_BAR_HEIGHT + 8.0;
        let mut input = TextInput::new(
            "",
            "Find in terminal...",
            tether_ui::widget::Rect::new(x + 12.0, y + 10.0, w - 24.0, 28.0),
        );
        input.focused = true;
        self.app.overlay = Overlay::Search(crate::overlay::SearchState {
            input,
            matches: Vec::new(),
            current: 0,
            case_sensitive: false,
        });
    }

    fn refresh_search_matches(&mut self) {
        let query = match &self.app.overlay {
            Overlay::Search(s) => (s.input.value.clone(), s.case_sensitive),
            _ => return,
        };
        let matches = self
            .app
            .active_session_entry()
            .map(|e| e.session.grid.search(&query.0, query.1))
            .unwrap_or_default();
        let first_row = matches.first().map(|m| m.abs_row);
        if let Overlay::Search(ref mut s) = self.app.overlay {
            s.matches = matches;
            s.current = 0;
        }
        if let (Some(abs_row), Some(entry)) = (first_row, self.app.active_session_entry()) {
            entry.session.grid.scroll_to_match(abs_row);
        }
    }

    fn step_search_match(&mut self, forward: bool) {
        let target_row = if let Overlay::Search(ref mut s) = self.app.overlay {
            if s.matches.is_empty() {
                None
            } else {
                if forward {
                    s.current = (s.current + 1) % s.matches.len();
                } else {
                    s.current = (s.current + s.matches.len() - 1) % s.matches.len();
                }
                Some(s.matches[s.current].abs_row)
            }
        } else {
            None
        };
        if let (Some(abs_row), Some(entry)) = (target_row, self.app.active_session_entry()) {
            entry.session.grid.scroll_to_match(abs_row);
        }
    }

    fn build_file_dialog(&self, title: &str) -> rfd::FileDialog {
        let dialog = rfd::FileDialog::new().set_title(title);
        if let Some(window) = &self.app.window {
            dialog.set_parent(&**window)
        } else {
            dialog
        }
    }

    fn open_mermaid_path_prompt(&mut self) {
        let start = dirs::home_dir().unwrap_or_else(|| std::path::PathBuf::from("."));
        if let Some(path) = self
            .build_file_dialog("Open Mermaid Diagram")
            .add_filter("Mermaid / Markdown", &["md", "mmd", "mermaid"])
            .set_directory(start)
            .pick_file()
        {
            self.open_mermaid_tab(path);
        }
    }

    fn submit_mermaid_prompt(&mut self) {
        let path_str = match &self.app.overlay {
            Overlay::MermaidPathPrompt(input) => input.value.clone(),
            _ => return,
        };
        self.app.overlay = Overlay::Hidden;
        let trimmed = path_str.trim();
        if trimmed.is_empty() {
            return;
        }
        let path = std::path::PathBuf::from(trimmed);
        self.open_mermaid_tab(path);
    }

    fn open_mermaid_inline_editor(&mut self) {
        let sw = self.app.window_size.width as f32;
        let sh = self.app.window_size.height as f32;
        let dialog_w = (sw * 0.7).max(500.0).min(900.0);
        let dialog_h = (sh * 0.5).max(280.0).min(560.0);
        let (dx, dy, dw, dh) =
            tether_render::dialog_rect(sw, sh, 0.0, 0.0, dialog_w, dialog_h, dialog_w, dialog_h);
        let input = MultiLineInput::new(
            "Mermaid source (Enter to add lines, Ctrl+D to submit, Esc to cancel)",
            "flowchart TD\n    A[Start] --> B[End]",
            tether_ui::widget::Rect::new(dx + 16.0, dy + 32.0, dw - 32.0, dh - 56.0),
        );
        self.app.overlay = Overlay::MermaidInlineEditor(input);
    }

    fn submit_mermaid_inline_editor(&mut self) {
        let source = match &self.app.overlay {
            Overlay::MermaidInlineEditor(input) => input.value.clone(),
            _ => return,
        };
        self.app.overlay = Overlay::Hidden;
        let trimmed = source.trim();
        if trimmed.is_empty() {
            self.app.overlay = Overlay::Toast {
                message: "Mermaid source is empty".to_string(),
                shown_at: std::time::Instant::now(),
            };
            return;
        }
        match tether_core::mermaid::parse_and_layout_any(trimmed) {
            Err(e) => {
                // 如果输入的是包含 Markdown / 多图的完整文档，则直接走文档流解析
                if trimmed.contains("```mermaid") {
                    let blocks = tether_core::mermaid::parse_markdown_document(trimmed, false);
                    let tab_id = self
                        .app
                        .tab_bar
                        .add_tab_kind("Markdown (inline)", TabKind::MermaidDiagram);
                    self.app.active = self.app.tab_bar.active;
                    self.app.mermaid_tabs.push(MermaidDiagramTab {
                        tab_id,
                        path: std::path::PathBuf::from("(inline)"),
                        view: MermaidView::from_document(blocks),
                    });
                    self.app.overlay = Overlay::Toast {
                        message: "Markdown / Mermaid tab opened".to_string(),
                        shown_at: std::time::Instant::now(),
                    };
                } else {
                    self.app.overlay = Overlay::Toast {
                        message: format!("Mermaid parse error: {:?}", e),
                        shown_at: std::time::Instant::now(),
                    };
                }
            }
            Ok(parsed) => {
                let kind_label = match &parsed {
                    tether_core::mermaid::ParsedDiagram::Sequence(_) => "MERMAID · SEQUENCE",
                    tether_core::mermaid::ParsedDiagram::Flowchart(_) => {
                        let first = trimmed
                            .lines()
                            .map(str::trim)
                            .find(|l| !l.is_empty() && !l.starts_with("%%"))
                            .unwrap_or("")
                            .to_ascii_lowercase();
                        if first.starts_with("statediagram") {
                            "MERMAID · STATE"
                        } else {
                            "MERMAID · FLOWCHART"
                        }
                    }
                };
                let tab_id = self
                    .app
                    .tab_bar
                    .add_tab_kind("Mermaid (inline)", TabKind::MermaidDiagram);
                self.app.active = self.app.tab_bar.active;
                self.app.mermaid_tabs.push(MermaidDiagramTab {
                    tab_id,
                    path: std::path::PathBuf::from("(inline)"),
                    view: MermaidView::from_parsed(kind_label, trimmed, parsed),
                });
                self.app.overlay = Overlay::Toast {
                    message: "Mermaid tab opened".to_string(),
                    shown_at: std::time::Instant::now(),
                };
            }
        }
    }

    fn fix_active_after_close(&mut self) {
        if self.app.tab_bar.tabs.is_empty() {
            self.app.active = 0;
        } else if self.app.active >= self.app.tab_bar.tabs.len() {
            self.app.active = self.app.tab_bar.tabs.len() - 1;
        }
    }

    fn close_active(&mut self) {
        let tab_id = match self.app.tab_bar.tabs.get(self.app.active) {
            Some(t) => t.id,
            None => return,
        };
        self.close_tab_by_id(tab_id);
    }

    fn close_tab_by_id(&mut self, tab_id: usize) {
        if let Some(pos) = self
            .app
            .sessions
            .iter()
            .position(|s| s.tab_id == tab_id)
        {
            self.app.sessions.remove(pos);
            self.app.tab_bar.remove_tab(tab_id);
            self.app.selection = None;
            self.app.selection_dragging = false;
            self.fix_active_after_close();
            self.sync_all_session_sizes();
            return;
        }
        if let Some(pos) = self.app.ft_tabs.iter().position(|t| t.tab_id == tab_id) {
            self.app.ft_tabs.remove(pos);
            self.app.tab_bar.remove_tab(tab_id);
            self.app.job_to_tab.retain(|_, tid| *tid != tab_id);
            self.fix_active_after_close();
            self.sync_all_session_sizes();
            return;
        }
        if let Some(pos) = self.app.mermaid_tabs.iter().position(|t| t.tab_id == tab_id) {
            self.app.mermaid_tabs.remove(pos);
            self.app.tab_bar.remove_tab(tab_id);
            self.fix_active_after_close();
            self.sync_all_session_sizes();
        }
    }

    fn split_active_pane(&mut self, direction: tether_ui::SplitDirection) {
        let Some(active_tab_id) = self.app.tab_bar.tabs.get(self.app.active).map(|t| t.id) else {
            return;
        };
        if self.app.pane_tree.is_none() {
            self.app.pane_tree = Some(tether_ui::PaneTree::new(active_tab_id));
        }
        let target_id = self
            .app
            .pane_tree
            .as_ref()
            .map(|t| t.focused())
            .unwrap_or(active_tab_id);
        let n = self.app.sessions.len() + 1;
        let title = format!("Pane {}", n);
        let size = self.terminal_size();
        let waker: Arc<dyn tether_core::session::WindowWaker> = match &self.app.window {
            Some(w) => Arc::new(WinitWaker(Arc::clone(w))),
            None => Arc::new(tether_core::session::NoopWaker),
        };
        let handle = tether_core::session::SessionBuilder::new()
            .size(size)
            .waker(waker)
            .spawn_local();
        sync_session_theme(&handle.session.grid, &self.app.theme);
        let new_tab_id = self.app.tab_bar.add_tab(&title);
        let tether_core::session::SessionHandle { session, events_rx } = handle;
        self.app.sessions.push(SessionEntry {
            session: Arc::new(session),
            events_rx,
            tab_id: new_tab_id,
            input_line_buffer: String::new(),
        });
        if let Some(ref mut tree) = self.app.pane_tree {
            tree.split(target_id, direction, new_tab_id);
        }
        self.app.active = self.app.tab_bar.tabs.len().saturating_sub(1);
        self.app.tab_bar.active = self.app.active;
        self.sync_pane_sizes();
        if let Some(window) = &self.app.window {
            window.request_redraw();
        }
    }

    fn close_active_pane(&mut self) {
        let Some(ref mut tree) = self.app.pane_tree else {
            return;
        };
        let target = tree.focused();
        if !tree.close(target) {
            self.app.pane_tree = None;
            return;
        }
        let next_focused = tree.focused();
        if tree.pane_ids().len() <= 1 {
            self.app.pane_tree = None;
        }
        if let Some(pos) = self.app.sessions.iter().position(|e| e.tab_id == target) {
            self.app.sessions.remove(pos);
        }
        self.app.tab_bar.remove_tab(target);
        if let Some(idx) = self.app.tab_bar.tabs.iter().position(|t| t.id == next_focused) {
            self.app.active = idx;
            self.app.tab_bar.active = idx;
        } else {
            self.fix_active_after_close();
        }
        self.sync_pane_sizes();
        if let Some(window) = &self.app.window {
            window.request_redraw();
        }
    }

    fn sync_pane_sizes(&self) {
        let Some(ref tree) = self.app.pane_tree else {
            return;
        };
        let (cell_w, cell_h) = self
            .app
            .renderer
            .as_ref()
            .map(|r| r.cell_size())
            .unwrap_or_else(|| tether_render::cell_size_for(self.app.config.appearance.font_size));
        let bounds = tether_ui::Rect::new(
            0.0,
            TAB_BAR_HEIGHT,
            self.app.window_size.width as f32,
            (self.app.window_size.height as f32 - TAB_BAR_HEIGHT - STATUS_BAR_HEIGHT).max(1.0),
        );
        let (layouts, _) = tree.layout(bounds);
        for lay in layouts {
            let cols = (lay.rect.w / cell_w).floor().max(2.0) as u16;
            let rows = (lay.rect.h / cell_h).floor().max(2.0) as u16;
            if let Some(entry) = self.app.sessions.iter().find(|e| e.tab_id == lay.id) {
                let _ = entry
                    .session
                    .input_tx
                    .try_send(InputEvent::Resize(Size { cols, rows }));
            }
        }
    }

    fn handle_keyboard_shortcuts(
        &mut self,
        event: &winit::event::KeyEvent,
        event_loop: &ActiveEventLoop,
    ) -> bool {
        let primary = primary_mod(self.app.modifiers);
        let ctrl = self.app.modifiers.control_key();
        let shift = self.app.modifiers.shift_key();
        let alt = self.app.modifiers.alt_key();
        if alt && shift {
            let key = event.physical_key;
            if key == KeyCode::KeyD {
                self.split_active_pane(tether_ui::SplitDirection::Vertical);
                return true;
            }
            if key == KeyCode::KeyH {
                self.split_active_pane(tether_ui::SplitDirection::Horizontal);
                return true;
            }
        }
        if alt && !ctrl && !shift {
            if event.physical_key == KeyCode::KeyW && self.app.pane_tree.is_some() {
                self.close_active_pane();
                return true;
            }
            if event.physical_key == KeyCode::Tab {
                if let Some(ref mut tree) = self.app.pane_tree {
                    let next = tree.focus_step(true);
                    if let Some(idx) = self.app.tab_bar.tabs.iter().position(|t| t.id == next) {
                        self.app.active = idx;
                        self.app.tab_bar.active = idx;
                    }
                    if let Some(window) = &self.app.window {
                        window.request_redraw();
                    }
                    return true;
                }
            }
        }
        if primary && shift {
            let key = event.physical_key;
            if key == KeyCode::KeyM {
                self.open_mermaid_path_prompt();
                if let Some(window) = &self.app.window {
                    window.request_redraw();
                }
                return true;
            }
            if key == KeyCode::KeyS {
                self.open_search_overlay();
                if let Some(window) = &self.app.window {
                    window.request_redraw();
                }
                return true;
            }
            if key == KeyCode::KeyA {
                self.open_ai_prompt();
                if let Some(window) = &self.app.window {
                    window.request_redraw();
                }
                return true;
            }
            if key == KeyCode::KeyF {
                self.open_file_transfer_panel();
                if let Some(window) = &self.app.window {
                    window.request_redraw();
                }
                return true;
            }
        }
        if primary && !shift {
            let key = event.physical_key;
            if key == KeyCode::KeyT {
                // new tab
                let n = self.app.sessions.len() + 1;
                let title = format!("Shell {}", n);
                let size = self.terminal_size();
                let waker: Arc<dyn tether_core::session::WindowWaker> = match &self.app.window {
                    Some(w) => Arc::new(WinitWaker(Arc::clone(w))),
                    None => Arc::new(tether_core::session::NoopWaker),
                };
                let handle = tether_core::session::SessionBuilder::new()
                    .size(size)
                    .waker(waker)
                    .spawn_local();
                sync_session_theme(&handle.session.grid, &self.app.theme);
                let tab_id = self.app.tab_bar.add_tab(&title);
                let tether_core::session::SessionHandle { session, events_rx } = handle;
                self.app.sessions.push(SessionEntry {
                    session: Arc::new(session),
                    events_rx,
                    tab_id,
                    input_line_buffer: String::new(),
                });
                self.app.active = self.app.sessions.len() - 1;
                if let Some(window) = &self.app.window {
                    window.request_redraw();
                }
                return true;
            }
            if key == KeyCode::KeyW {
                self.close_active();
                if self.app.tab_bar.tabs.is_empty() {
                    self.app.renderer = None;
                    self.app.window = None;
                    event_loop.exit();
                    return true;
                }
                if let Some(window) = &self.app.window {
                    window.request_redraw();
                }
                return true;
            }
        }
        false
    }

    fn update_input_line_buffer(
        buffer: &mut String,
        bytes: &[u8],
        event: &winit::event::KeyEvent,
    ) {
        if bytes == b"\r" {
            return;
        }
        if bytes == b"\x7f" {
            buffer.pop();
            return;
        }
        if let Some(text) = event.text.as_ref() {
            if !text.is_empty() && text.chars().all(|c| !c.is_control()) {
                buffer.push_str(text);
                return;
            }
        }
        buffer.clear();
    }
}

impl ApplicationHandler for AppState {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.app.window.is_none() {
            let window_icon = winit::window::Icon::from_rgba(
                include_bytes!("../../../assets/icon-64.rgba").to_vec(),
                64,
                64,
            )
            .ok();
            let mut attrs = Window::default_attributes()
                .with_title("tether")
                .with_transparent(true)
                .with_inner_size(winit::dpi::LogicalSize::new(1024.0, 640.0));
            #[cfg(target_os = "windows")]
            {
                use winit::platform::windows::WindowAttributesExtWindows;
                // 无边框融合毛玻璃标题栏 + 移除默认白色 GDI 重定向位图 + 任务栏大图标
                attrs = attrs
                    .with_decorations(false)
                    .with_no_redirection_bitmap(true)
                    .with_taskbar_icon(window_icon.clone());
            }
            #[cfg(target_os = "linux")]
            {
                attrs = attrs.with_decorations(false);
            }
            #[cfg(target_os = "macos")]
            {
                use winit::platform::macos::WindowAttributesExtMacOS;
                attrs = attrs
                    .with_titlebar_transparent(true)
                    .with_title_hidden(true)
                    .with_fullsize_content_view(true);
            }
            if let Some(icon) = window_icon {
                attrs = attrs.with_window_icon(Some(icon));
            }
            if let Ok(window) = event_loop.create_window(attrs) {
                let window = Arc::new(window);
                apply_window_backdrop(
                    &window,
                    &self.app.config.appearance.backdrop,
                    self.app.config.appearance.opacity,
                    self.app.theme.default_bg,
                );
                #[cfg(target_os = "windows")]
                apply_windows_taskbar_icon(&window);
                let mut renderer = Renderer::new(Arc::clone(&window));
                renderer.set_font_size(self.app.config.appearance.font_size);
                renderer.set_theme(&self.app.theme);
                let waker: Arc<dyn tether_core::session::WindowWaker> =
                    Arc::new(WinitWaker(Arc::clone(&window)));
                for entry in &self.app.sessions {
                    entry.session.set_waker(Arc::clone(&waker));
                }
                self.app.window = Some(window);
                self.app.renderer = Some(renderer);
                if let Some(w) = &self.app.window {
                    w.set_ime_allowed(true);
                }
                if let Some(r) = self.app.renderer.as_mut() {
                    r.set_ascii_font(&self.app.config.appearance.ascii_font);
                    r.set_cjk_font(&self.app.config.appearance.cjk_font);
                }
                let real_size = self.terminal_size();
                for entry in &self.app.sessions {
                    let _ = entry
                        .session
                        .input_tx
                        .try_send(InputEvent::Resize(real_size));
                }
            }
            if let Some(w) = &self.app.window {
                w.request_redraw();
            }
            self.spawn_pending_waker();
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        match event {
            WindowEvent::CloseRequested => {
                self.app.renderer = None;
                self.app.window = None;
                event_loop.exit();
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                self.app.modifiers = modifiers.state();
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.app.cursor_pos = Some(position);
                if self.app.tab_dragging.is_some() {
                    let x = position.x as f32;
                    let sw = self.app.window_size.width as f32;
                    if let Some((from_idx, start_x)) = self.app.tab_dragging {
                        if (x - start_x).abs() > 6.0 && !self.app.tab_bar.tabs.is_empty() {
                            let layouts = self.app.tab_bar.layout(sw);
                            let target = layouts
                                .iter()
                                .position(|l| x < l.x + l.w * 0.5)
                                .unwrap_or(self.app.tab_bar.tabs.len() - 1);
                            let next_target = if target == from_idx {
                                None
                            } else {
                                Some(target)
                            };
                            if self.app.tab_drag_target != next_target {
                                self.app.tab_drag_target = next_target;
                                if let Some(window) = &self.app.window {
                                    window.request_redraw();
                                }
                            }
                        }
                    }
                    return;
                }
                // Tab 栏、右侧工具按钮与无边框窗口按钮 hover 状态更新
                let x = position.x as f32;
                let y = position.y as f32;
                let sw = self.app.window_size.width as f32;
                let _sh = self.app.window_size.height as f32;
                #[cfg(not(target_os = "macos"))]
                if let Some(window) = &self.app.window {
                    let is_max = window.is_maximized();
                    let cur_icon = if !is_max {
                        match Self::resize_direction_at(x, y, sw, _sh) {
                            Some(winit::window::ResizeDirection::East | winit::window::ResizeDirection::West) => {
                                winit::window::CursorIcon::EwResize
                            }
                            Some(winit::window::ResizeDirection::North | winit::window::ResizeDirection::South) => {
                                winit::window::CursorIcon::NsResize
                            }
                            Some(
                                winit::window::ResizeDirection::NorthWest
                                | winit::window::ResizeDirection::SouthEast,
                            ) => winit::window::CursorIcon::NwseResize,
                            Some(
                                winit::window::ResizeDirection::NorthEast
                                | winit::window::ResizeDirection::SouthWest,
                            ) => winit::window::CursorIcon::NeswResize,
                            None => winit::window::CursorIcon::Default,
                        }
                    } else {
                        winit::window::CursorIcon::Default
                    };
                    window.set_cursor(cur_icon);
                }
                let new_hover_win_btn = if matches!(self.app.overlay, Overlay::Hidden) {
                    Self::hit_win_btn(x, y, sw)
                } else {
                    None
                };
                let (new_hover_tab, new_hover_btn) =
                    if matches!(self.app.overlay, Overlay::Hidden)
                        && y < TAB_BAR_HEIGHT
                        && new_hover_win_btn.is_none()
                    {
                        let hb = self.app.tab_bar.hit_test_buttons(x, sw);
                        let ht = if hb.is_none() {
                            self.app.tab_bar.hit_test(x, sw)
                        } else {
                            None
                        };
                        (ht, hb)
                    } else {
                        (None, None)
                    };
                if new_hover_tab != self.app.hover_tab
                    || new_hover_btn != self.app.hover_btn
                    || new_hover_win_btn != self.app.hover_win_btn
                {
                    self.app.hover_tab = new_hover_tab;
                    self.app.hover_btn = new_hover_btn;
                    self.app.hover_win_btn = new_hover_win_btn;
                    if let Some(window) = &self.app.window {
                        window.request_redraw();
                    }
                }
                // 更新右侧分屏预览面板按钮 hover 状态
                if let Some((panel_rect, _)) = self.preview_pane_bounds() {
                    let (fit_rect, popout_rect, close_rect) = Self::preview_header_rects(panel_rect);
                    let next_pbtn = if x >= close_rect.x
                        && x <= close_rect.x + close_rect.w
                        && y >= close_rect.y
                        && y <= close_rect.y + close_rect.h
                    {
                        Some(PreviewBtn::Close)
                    } else if x >= popout_rect.x
                        && x <= popout_rect.x + popout_rect.w
                        && y >= popout_rect.y
                        && y <= popout_rect.y + popout_rect.h
                    {
                        Some(PreviewBtn::Tab)
                    } else if x >= fit_rect.x
                        && x <= fit_rect.x + fit_rect.w
                        && y >= fit_rect.y
                        && y <= fit_rect.y + fit_rect.h
                    {
                        Some(PreviewBtn::Fit)
                    } else {
                        None
                    };
                    let changed = self
                        .app
                        .preview_pane
                        .as_mut()
                        .map(|p| {
                            let c = p.hover_btn != next_pbtn;
                            p.hover_btn = next_pbtn;
                            let next_cbtn = if p.proposed_cmd.is_some() {
                                let has_ai_input = p.title.starts_with("AI ");
                                let (_, run_r, ins_r, ana_r, dis_r) =
                                    Self::preview_cmd_bar_rects(panel_rect, has_ai_input);
                                if x >= run_r.x && x <= run_r.x + run_r.w && y >= run_r.y && y <= run_r.y + run_r.h {
                                    Some(CmdBarBtn::Run)
                                } else if x >= ins_r.x && x <= ins_r.x + ins_r.w && y >= ins_r.y && y <= ins_r.y + ins_r.h {
                                    Some(CmdBarBtn::Insert)
                                } else if x >= ana_r.x && x <= ana_r.x + ana_r.w && y >= ana_r.y && y <= ana_r.y + ana_r.h {
                                    Some(CmdBarBtn::Analyze)
                                } else if x >= dis_r.x && x <= dis_r.x + dis_r.w && y >= dis_r.y && y <= dis_r.y + dis_r.h {
                                    Some(CmdBarBtn::Dismiss)
                                } else {
                                    None
                                }
                            } else {
                                None
                            };
                            let c2 = p.hover_cmd_btn != next_cbtn;
                            p.hover_cmd_btn = next_cbtn;
                            c || c2
                        })
                        .unwrap_or(false);
                    if changed {
                        if let Some(window) = &self.app.window {
                            window.request_redraw();
                        }
                    }
                }
                // 拖动终端右侧胶囊滚动条
                if self.app.term_scrollbar_dragging {
                    if let Some((track_rect, _, _, sb_len, _, _)) = self.term_scrollbar_layout() {
                        let rel = ((y - track_rect.y) / track_rect.h.max(1.0)).clamp(0.0, 1.0);
                        let new_offset = ((1.0 - rel) * sb_len as f32).round() as usize;
                        if let Some(entry) = self.app.active_session_entry() {
                            entry.session.grid.set_scroll_offset(new_offset);
                        }
                        if let Some(window) = &self.app.window {
                            window.request_redraw();
                        }
                    }
                    return;
                }
                // mouse tracking
                if matches!(self.app.overlay, Overlay::Hidden)
                    && self.app.is_active_session()
                    && (position.y as f32) >= TAB_BAR_HEIGHT
                {
                    if let Some(entry) = self.app.active_session_entry() {
                        let mode = entry.session.grid.mouse_tracking_mode();
                        if mode == 1002 || mode == 1003 {
                            if let Some((col, row)) =
                                self.cell_from_point(position.x as f32, position.y as f32)
                            {
                                let msg = entry.session.grid.encode_mouse_event(
                                    35,
                                    (col as u16) + 1,
                                    (row as u16) + 1,
                                    true,
                                );
                                if let Some(bytes) = msg {
                                    let _ = entry.session.input_tx.try_send(InputEvent::Data(bytes));
                                }
                            }
                        }
                    }
                }
                // overlay hover
                match self.app.overlay {
                    Overlay::SshDialog(ref mut dialog) => {
                        dialog.handle_mouse_move(position.x as f32, position.y as f32);
                    }
                    Overlay::SettingsPanel(ref mut panel) => {
                        panel.handle_mouse_move(position.x as f32, position.y as f32);
                    }
                    Overlay::FilePicker(ref mut picker) => {
                        picker.handle_mouse_move(position.x as f32, position.y as f32);
                    }
                    Overlay::Hidden if self.app.is_active_ft() => {
                        if let Some(ft) = self.app.active_ft_tab_mut() {
                            ft.state.handle_mouse_move(
                                position.x as f32,
                                (position.y as f32 - TAB_BAR_HEIGHT).max(0.0),
                            );
                        }
                        if let Some(window) = &self.app.window {
                            window.request_redraw();
                        }
                    }
                    _ => {}
                }
                if self
                    .app
                    .preview_pane
                    .as_ref()
                    .map_or(false, |p| p.dragging_divider)
                {
                    let sw = self.app.window_size.width as f32;
                    if sw > 100.0 {
                        let new_ratio = ((sw - position.x as f32) / sw).clamp(0.25, 0.72);
                        if let Some(pane) = self.app.preview_pane.as_mut() {
                            pane.ratio = new_ratio;
                        }
                        if let Some(window) = &self.app.window {
                            window.request_redraw();
                        }
                    }
                    return;
                }
                if self.app.selection_dragging {
                    if let Some((col, row)) =
                        self.cell_from_point(position.x as f32, position.y as f32)
                    {
                        if let Some(sel) = self.app.selection.as_mut() {
                            sel.end = (col, row);
                        }
                        if let Some(window) = &self.app.window {
                            window.request_redraw();
                        }
                    }
                }
                if self.app.context_menu.is_visible() {
                    self.app
                        .context_menu
                        .handle_mouse_move(position.x as f32, position.y as f32);
                    if let Some(window) = &self.app.window {
                        window.request_redraw();
                    }
                }
                if !matches!(self.app.overlay, Overlay::Hidden) {
                    if let Overlay::AiConfig(ref mut cfg) = self.app.overlay {
                        let sw = self.app.window_size.width as f32;
                        let sh = self.app.window_size.height as f32;
                        let layout = frame_builder::ai_config_layout(sw, sh);
                        let px = position.x as f32;
                        let py = position.y as f32;
                        if cfg.tab == 1 {
                            cfg.acp_agent_dd.rect = layout.acp_agent_dd;
                            cfg.acp_model_dd.rect = layout.acp_model_dd;
                            cfg.acp_thinking_dd.rect = layout.acp_thinking_dd;
                            if cfg.acp_agent_dd.expanded {
                                cfg.acp_agent_dd.handle_mouse_move(px, py);
                            }
                            if cfg.acp_model_dd.expanded {
                                cfg.acp_model_dd.handle_mouse_move(px, py);
                            }
                            if cfg.acp_thinking_dd.expanded {
                                cfg.acp_thinking_dd.handle_mouse_move(px, py);
                            }
                        }
                        cfg.hover_btn = if layout.active_switch.contains(px, py) {
                            Some(8)
                        } else if layout.tab_api.contains(px, py) {
                            Some(7)
                        } else if layout.tab_acp.contains(px, py) {
                            Some(5)
                        } else if cfg.tab == 0 && layout.openai.contains(px, py) {
                            Some(0)
                        } else if cfg.tab == 0 && layout.anthropic.contains(px, py) {
                            Some(1)
                        } else if cfg.tab == 1 && layout.scan_acp.contains(px, py) {
                            Some(6)
                        } else if layout.save.contains(px, py) {
                            Some(2)
                        } else if layout.cancel.contains(px, py) {
                            Some(3)
                        } else if layout.test.contains(px, py) {
                            Some(4)
                        } else {
                            None
                        };
                    }
                    if let Overlay::SftpPathPicker {
                        ref presets,
                        ref mut hover_preset,
                        ref mut hover_btn,
                        ..
                    } = self.app.overlay
                    {
                        let sw = self.app.window_size.width as f32;
                        let sh = self.app.window_size.height as f32;
                        let fs = self.app.config.appearance.font_size;
                        let (_, prects, go_r, cancel_r) =
                            frame_builder::sftp_path_picker_layout(sw, sh, presets, fs);
                        let px = position.x as f32;
                        let py = position.y as f32;
                        *hover_preset = prects.iter().position(|r| r.contains(px, py));
                        *hover_btn = if go_r.contains(px, py) {
                            Some(0)
                        } else if cancel_r.contains(px, py) {
                            Some(1)
                        } else {
                            None
                        };
                    }
                    if let Some(window) = &self.app.window {
                        window.request_redraw();
                    }
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Middle,
                ..
            } => {
                // 鼠标中键点击 Tab 直接关闭
                if matches!(self.app.overlay, Overlay::Hidden) {
                    if let Some(pos) = self.app.cursor_pos {
                        let y = pos.y as f32;
                        if y < TAB_BAR_HEIGHT {
                            let x = pos.x as f32;
                            let sw = self.app.window_size.width as f32;
                            if let Some(tab_idx) = self.app.tab_bar.hit_test(x, sw) {
                                if let Some(tab_id) =
                                    self.app.tab_bar.tabs.get(tab_idx).map(|t| t.id)
                                {
                                    self.close_tab_by_id(tab_id);
                                    if self.app.tab_bar.tabs.is_empty() {
                                        self.app.renderer = None;
                                        self.app.window = None;
                                        event_loop.exit();
                                        return;
                                    }
                                    if let Some(window) = &self.app.window {
                                        window.request_redraw();
                                    }
                                }
                            }
                        }
                    }
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Right,
                ..
            } => {
                if matches!(self.app.overlay, Overlay::Hidden) && self.app.is_active_session() {
                    if let Some(pos) = self.app.cursor_pos {
                        let y = pos.y as f32;
                        if y >= TAB_BAR_HEIGHT {
                            self.app
                                .context_menu
                                .set_font_size(self.app.config.appearance.font_size);
                            self.app.context_menu.show(
                                pos.x as f32,
                                y,
                                self.app.window_size.width as f32,
                                self.app.window_size.height as f32,
                            );
                            if let Some(window) = &self.app.window {
                                window.request_redraw();
                            }
                            return;
                        }
                    }
                }
                if self.app.context_menu.is_visible() {
                    self.app.context_menu.hide();
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Released,
                button: MouseButton::Left,
                ..
            } => {
                // mouse release for tracking
                if matches!(self.app.overlay, Overlay::Hidden) && self.app.is_active_session() {
                    if let Some(entry) = self.app.active_session_entry() {
                        if entry.session.grid.mouse_tracking_enabled() {
                            if let Some(pos) = self.app.cursor_pos {
                                if let Some((col, row)) =
                                    self.cell_from_point(pos.x as f32, pos.y as f32)
                                {
                                    let msg = entry.session.grid.encode_mouse_event(
                                        3,
                                        (col as u16) + 1,
                                        (row as u16) + 1,
                                        false,
                                    );
                                    if let Some(bytes) = msg {
                                        let _ = entry
                                            .session
                                            .input_tx
                                            .try_send(InputEvent::Data(bytes));
                                    }
                                }
                            }
                        }
                    }
                }
                if let Some((from_idx, _)) = self.app.tab_dragging.take() {
                    if let Some(to_idx) = self.app.tab_drag_target.take() {
                        if self.app.tab_bar.move_tab(from_idx, to_idx) {
                            self.app.active = self.app.tab_bar.active;
                        }
                    }
                    if let Some(window) = &self.app.window {
                        window.request_redraw();
                    }
                    return;
                }
                if self.app.term_scrollbar_dragging {
                    self.app.term_scrollbar_dragging = false;
                    return;
                }
                if self
                    .app
                    .preview_pane
                    .as_ref()
                    .map_or(false, |p| p.dragging_divider)
                {
                    if let Some(pane) = self.app.preview_pane.as_mut() {
                        pane.dragging_divider = false;
                    }
                    self.sync_all_session_sizes();
                    if let Some(window) = &self.app.window {
                        window.request_redraw();
                    }
                    return;
                }
                if self.app.selection_dragging {
                    self.app.selection_dragging = false;
                    if let Some(pos) = self.app.cursor_pos {
                        if let Some((col, row)) =
                            self.cell_from_point(pos.x as f32, pos.y as f32)
                        {
                            if let Some(sel) = self.app.selection.as_mut() {
                                sel.end = (col, row);
                            }
                        }
                    }
                    if let Some(window) = &self.app.window {
                        window.request_redraw();
                    }
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                if self.app.context_menu.is_visible() {
                    if let Some(pos) = self.app.cursor_pos {
                        if let Some(action) = self
                            .app
                            .context_menu
                            .handle_click(pos.x as f32, pos.y as f32)
                        {
                            self.execute_menu_action(action);
                        }
                    }
                    if let Some(window) = &self.app.window {
                        window.request_redraw();
                    }
                    return;
                }
                if let Some(pos) = self.app.cursor_pos {
                    let mut close_overlay = false;
                    let mut pending_ssh_action: Option<SshAction> = None;
                    let mut pending_picker_action: Option<tether_ui::FilePickerAction> = None;

                    // mouse tracking when overlay hidden + active session
                    if matches!(self.app.overlay, Overlay::Hidden)
                        && self.app.is_active_session()
                        && (pos.y as f32) >= TAB_BAR_HEIGHT
                    {
                        let mouse_forwarded = {
                            if let Some(entry) = self.app.active_session_entry() {
                                if entry.session.grid.mouse_tracking_enabled() {
                                    if let Some((col, row)) =
                                        self.cell_from_point(pos.x as f32, pos.y as f32)
                                    {
                                        let msg = entry.session.grid.encode_mouse_event(
                                            0,
                                            (col as u16) + 1,
                                            (row as u16) + 1,
                                            true,
                                        );
                                        if let Some(bytes) = msg {
                                            let _ = entry
                                                .session
                                                .input_tx
                                                .try_send(InputEvent::Data(bytes));
                                        }
                                        true
                                    } else {
                                        false
                                    }
                                } else {
                                    false
                                }
                            } else {
                                false
                            }
                        };
                        if mouse_forwarded {
                            return;
                        }
                    }

                    // 无边框窗口边缘缩放（Windows / Linux）
                    #[cfg(not(target_os = "macos"))]
                    if let Some(window) = &self.app.window {
                        if !window.is_maximized() {
                            let sw = self.app.window_size.width as f32;
                            let sh = self.app.window_size.height as f32;
                            if let Some(dir) = Self::resize_direction_at(pos.x as f32, pos.y as f32, sw, sh) {
                                let _ = window.drag_resize_window(dir);
                                return;
                            }
                        }
                    }
                    let grid_click = matches!(self.app.overlay, Overlay::Hidden)
                        && self.app.is_active_session()
                        && (pos.y as f32) >= TAB_BAR_HEIGHT;
                    if grid_click {
                        // 终端滚动条与「↓ Bottom」徽章点击拦截
                        if let Some((track_rect, _, badge_rect, sb_len, _, _)) =
                            self.term_scrollbar_layout()
                        {
                            let px = pos.x as f32;
                            let py = pos.y as f32;
                            if let Some(br) = badge_rect {
                                if px >= br.x
                                    && px <= br.x + br.w
                                    && py >= br.y
                                    && py <= br.y + br.h
                                {
                                    if let Some(entry) = self.app.active_session_entry() {
                                        entry.session.grid.scroll_to_bottom();
                                    }
                                    if let Some(window) = &self.app.window {
                                        window.request_redraw();
                                    }
                                    return;
                                }
                            }
                            if px >= track_rect.x - 4.0
                                && px <= track_rect.x + track_rect.w + 4.0
                                && py >= track_rect.y
                                && py <= track_rect.y + track_rect.h
                            {
                                self.app.term_scrollbar_dragging = true;
                                let rel = ((py - track_rect.y) / track_rect.h.max(1.0)).clamp(0.0, 1.0);
                                let new_offset = ((1.0 - rel) * sb_len as f32).round() as usize;
                                if let Some(entry) = self.app.active_session_entry() {
                                    entry.session.grid.set_scroll_offset(new_offset);
                                }
                                if let Some(window) = &self.app.window {
                                    window.request_redraw();
                                }
                                return;
                            }
                        }
                        // 右侧分屏 Markdown/Mermaid 预览面板交互（分割线拖拽 / Fit / Tab 弹出 / × 关闭）
                        if let Some((panel_rect, divider_x)) = self.preview_pane_bounds() {
                            let px = pos.x as f32;
                            let py = pos.y as f32;
                            if (px - divider_x).abs() <= PREVIEW_DIVIDER_W + 4.0
                                && py >= panel_rect.y
                                && py <= panel_rect.y + panel_rect.h
                            {
                                if let Some(pane) = self.app.preview_pane.as_mut() {
                                    pane.dragging_divider = true;
                                }
                                return;
                            }
                            if px >= panel_rect.x && py >= panel_rect.y && py <= panel_rect.y + panel_rect.h {
                                let (fit_rect, popout_rect, close_rect) =
                                    Self::preview_header_rects(panel_rect);
                                if px >= close_rect.x
                                    && px <= close_rect.x + close_rect.w
                                    && py >= close_rect.y
                                    && py <= close_rect.y + close_rect.h
                                {
                                    self.app.preview_pane = None;
                                    *self.app.preview_watch.lock() = None;
                                    self.sync_all_session_sizes();
                                    if let Some(window) = &self.app.window {
                                        window.request_redraw();
                                    }
                                    return;
                                }
                                if px >= fit_rect.x
                                    && px <= fit_rect.x + fit_rect.w
                                    && py >= fit_rect.y
                                    && py <= fit_rect.y + fit_rect.h
                                {
                                    if let Some(pane) = self.app.preview_pane.as_mut() {
                                        pane.view.toggle_fit_width();
                                    }
                                    if let Some(window) = &self.app.window {
                                        window.request_redraw();
                                    }
                                    return;
                                }
                                if px >= popout_rect.x
                                    && px <= popout_rect.x + popout_rect.w
                                    && py >= popout_rect.y
                                    && py <= popout_rect.y + popout_rect.h
                                {
                                    if let Some(pane) = self.app.preview_pane.take() {
                                        *self.app.preview_watch.lock() = None;
                                        let tab_id = self
                                            .app
                                            .tab_bar
                                            .add_tab_kind(
                                                &format!("\u{1F4D0} {}", pane.title),
                                                TabKind::MermaidDiagram,
                                            );
                                        self.app.active = self.app.tab_bar.active;
                                        self.app.mermaid_tabs.push(MermaidDiagramTab {
                                            tab_id,
                                            path: pane
                                                .path
                                                .unwrap_or_else(|| std::path::PathBuf::from(&pane.title)),
                                            view: pane.view,
                                        });
                                        self.sync_all_session_sizes();
                                    }
                                    if let Some(window) = &self.app.window {
                                        window.request_redraw();
                                    }
                                    return;
                                }
                                // 底部 AI 侧边面板内嵌输入框点击聚焦 / Send 发送
                                let is_ai_pane = self
                                    .app
                                    .preview_pane
                                    .as_ref()
                                    .map_or(false, |p| p.title.starts_with("AI "));
                                if is_ai_pane {
                                    let (_, input_r, send_r) =
                                        Self::preview_ai_input_rects(panel_rect);
                                    if px >= send_r.x
                                        && px <= send_r.x + send_r.w
                                        && py >= send_r.y
                                        && py <= send_r.y + send_r.h
                                    {
                                        let q = self.app.ai_panel_input.value.trim().to_string();
                                        if !q.is_empty() {
                                            self.app.ai_panel_input.set_value("");
                                            self.start_ai_request("AI · Agent", q, true);
                                        }
                                        if let Some(window) = &self.app.window {
                                            window.request_redraw();
                                        }
                                        return;
                                    }
                                    if px >= input_r.x
                                        && px <= input_r.x + input_r.w
                                        && py >= input_r.y
                                        && py <= input_r.y + input_r.h
                                    {
                                        self.app.ai_panel_input.rect = input_r;
                                        self.app.ai_panel_input_focused = true;
                                        self.app.ai_panel_input.focused = true;
                                        let _ = self.app.ai_panel_input.handle_click(px, py);
                                        if let Some(window) = &self.app.window {
                                            window.request_redraw();
                                        }
                                        return;
                                    }
                                }
                                self.app.ai_panel_input_focused = false;
                                self.app.ai_panel_input.focused = false;
                                // 底部 AI Agent 命令提案条按钮点击
                                let cmd_hit = self
                                    .app
                                    .preview_pane
                                    .as_ref()
                                    .and_then(|p| p.proposed_cmd.as_ref().map(|(c, _)| c.clone()));
                                if let Some(cmd_str) = cmd_hit {
                                    let (_, run_r, ins_r, ana_r, dis_r) =
                                        Self::preview_cmd_bar_rects(panel_rect, is_ai_pane);
                                    if px >= run_r.x && px <= run_r.x + run_r.w && py >= run_r.y && py <= run_r.y + run_r.h {
                                        if let Some(entry) = self.app.active_session_entry() {
                                            let mut bytes = cmd_str.into_bytes();
                                            bytes.push(b'\r');
                                            let _ = entry
                                                .session
                                                .input_tx
                                                .try_send(InputEvent::Data(bytes));
                                        }
                                        if let Some(window) = &self.app.window {
                                            window.request_redraw();
                                        }
                                        return;
                                    }
                                    if px >= ins_r.x && px <= ins_r.x + ins_r.w && py >= ins_r.y && py <= ins_r.y + ins_r.h {
                                        if let Some(entry) = self.app.active_session_entry() {
                                            let _ = entry
                                                .session
                                                .input_tx
                                                .try_send(InputEvent::Data(cmd_str.into_bytes()));
                                        }
                                        if let Some(window) = &self.app.window {
                                            window.request_redraw();
                                        }
                                        return;
                                    }
                                    if px >= ana_r.x && px <= ana_r.x + ana_r.w && py >= ana_r.y && py <= ana_r.y + ana_r.h {
                                        self.start_ai_request(
                                            "Analyze Output",
                                            "Analyze the latest terminal output / command result above. Explain any error and propose the next command if needed.".to_string(),
                                            true,
                                        );
                                        if let Some(window) = &self.app.window {
                                            window.request_redraw();
                                        }
                                        return;
                                    }
                                    if px >= dis_r.x && px <= dis_r.x + dis_r.w && py >= dis_r.y && py <= dis_r.y + dis_r.h {
                                        if let Some(pane) = self.app.preview_pane.as_mut() {
                                            pane.proposed_cmd = None;
                                        }
                                        if let Some(window) = &self.app.window {
                                            window.request_redraw();
                                        }
                                        return;
                                    }
                                }
                                return;
                            }
                        }
                        // 分屏模式下：点击任意窗格先切换焦点到该窗格
                        if let Some(ref mut tree) = self.app.pane_tree {
                            let bounds = tether_ui::Rect::new(
                                0.0,
                                TAB_BAR_HEIGHT,
                                self.app.window_size.width as f32,
                                (self.app.window_size.height as f32
                                    - TAB_BAR_HEIGHT
                                    - STATUS_BAR_HEIGHT)
                                    .max(1.0),
                            );
                            if let Some(hit_id) = tree.pane_at(pos.x as f32, pos.y as f32, bounds) {
                                if tree.focused() != hit_id {
                                    tree.set_focused(hit_id);
                                    if let Some(idx) =
                                        self.app.tab_bar.tabs.iter().position(|t| t.id == hit_id)
                                    {
                                        self.app.active = idx;
                                        self.app.tab_bar.active = idx;
                                    }
                                    self.app.selection = None;
                                    self.app.selection_dragging = false;
                                    if let Some(window) = &self.app.window {
                                        window.request_redraw();
                                    }
                                    return;
                                }
                            }
                        }
                        if let Some((col, row)) =
                            self.cell_from_point(pos.x as f32, pos.y as f32)
                        {
                            // Ctrl+点击（macOS 为 Cmd+点击）：优先命中 OSC 8 超链接，其次回退到正则识别 http(s) URL
                            if primary_mod(self.app.modifiers) {
                                let url = self.app.active_session_entry().and_then(|entry| {
                                    if let Some(uri) = entry.session.grid.hyperlink_at(col, row) {
                                        return Some(uri);
                                    }
                                    let snap = entry.session.grid.snapshot();
                                    snap.get(row).and_then(|r| crate::selection::url_at(r, col))
                                });
                                if let Some(url) = url {
                                    tracing::info!(url = %url, "opening URL in browser");
                                    #[cfg(windows)]
                                    let _ = std::process::Command::new("cmd")
                                        .args(["/c", "start", "", &url])
                                        .spawn();
                                    #[cfg(target_os = "macos")]
                                    let _ = std::process::Command::new("open").arg(&url).spawn();
                                    #[cfg(all(unix, not(target_os = "macos")))]
                                    let _ = std::process::Command::new("xdg-open").arg(&url).spawn();
                                    return;
                                }
                                // 其次识别 `.md` / `.markdown` / `.mmd` / `.mermaid` 路径，在右侧分屏实时渲染
                                let md_hit = self.app.active_session_entry().and_then(|entry| {
                                    let snap = entry.session.grid.snapshot();
                                    snap.get(row)
                                        .and_then(|r| crate::selection::md_path_at(r, col))
                                });
                                if let Some(raw_path) = md_hit {
                                    let pb = std::path::PathBuf::from(&raw_path);
                                    let resolved = if pb.is_absolute() {
                                        pb
                                    } else {
                                        let tab_dir = self
                                            .app
                                            .tab_bar
                                            .tabs
                                            .get(self.app.active)
                                            .map(|t| std::path::PathBuf::from(&t.title))
                                            .filter(|p| p.is_dir());
                                        let grid_dir =
                                            self.app.active_session_entry().and_then(|entry| {
                                                let snap = entry.session.grid.snapshot();
                                                crate::selection::detect_terminal_cwd(&snap, row)
                                            });
                                        let base = tab_dir
                                            .or(grid_dir)
                                            .or_else(|| std::env::current_dir().ok())
                                            .unwrap_or_else(|| std::path::PathBuf::from("."));
                                        base.join(&pb)
                                    };
                                    tracing::info!(path = %resolved.display(), "Ctrl+click opening Markdown/Mermaid split preview");
                                    self.open_preview_pane_file(resolved);
                                    if let Some(window) = &self.app.window {
                                        window.request_redraw();
                                    }
                                    return;
                                }
                            }

                            let now = std::time::Instant::now();
                            let click_count = match self.app.last_click {
                                Some((t, lc, lr, cnt))
                                    if now.duration_since(t).as_millis() <= 400
                                        && lc == col
                                        && lr == row =>
                                {
                                    (cnt % 3) + 1
                                }
                                _ => 1,
                            };
                            self.app.last_click = Some((now, col, row, click_count));

                            if click_count == 2 {
                                if let Some(entry) = self.app.active_session_entry() {
                                    let snap = entry.session.grid.snapshot();
                                    let (s, e) = snap
                                        .get(row)
                                        .map(|r| crate::selection::word_bounds_at(r, col))
                                        .unwrap_or((col, col));
                                    self.app.selection = Some(Selection {
                                        start: (s, row),
                                        end: (e, row),
                                        active: false,
                                    });
                                    self.app.selection_dragging = false;
                                }
                            } else if click_count == 3 {
                                let cols = self
                                    .app
                                    .active_session_entry()
                                    .map(|e| e.session.grid.size().cols as usize)
                                    .unwrap_or(1);
                                self.app.selection = Some(Selection {
                                    start: (0, row),
                                    end: (cols.saturating_sub(1), row),
                                    active: false,
                                });
                                self.app.selection_dragging = false;
                            } else {
                                self.app.selection = Some(Selection {
                                    start: (col, row),
                                    end: (col, row),
                                    active: true,
                                });
                                self.app.selection_dragging = true;
                            }
                            if let Some(window) = &self.app.window {
                                window.request_redraw();
                            }
                            return;
                        }
                    }
                    match self.app.overlay {
                        Overlay::SshDialog(ref mut dialog) => {
                            let action = dialog.handle_click(pos.x as f32, pos.y as f32);
                            if !matches!(action, SshAction::None) {
                                pending_ssh_action = Some(action);
                            }
                        }
                        Overlay::SettingsPanel(ref mut panel) => {
                            match panel.handle_click(pos.x as f32, pos.y as f32) {
                                SettingsAction::Apply(config) => {
                                    self.apply_settings(config);
                                    close_overlay = true;
                                }
                                SettingsAction::PreviewTheme(idx) => {
                                    self.preview_theme(idx);
                                }
                                SettingsAction::PreviewOpacity(op) => {
                                    self.preview_opacity(op);
                                }
                                SettingsAction::PreviewBackdrop(backdrop) => {
                                    self.preview_backdrop(&backdrop);
                                }
                                SettingsAction::PreviewBg(bg) => {
                                    self.preview_bg(bg);
                                }
                                SettingsAction::PreviewFg(fg) => {
                                    self.preview_fg(fg);
                                }
                                SettingsAction::OpenAiConfig => {
                                    self.open_ai_config();
                                }
                                SettingsAction::Close => {
                                    self.cancel_settings();
                                    close_overlay = true;
                                }
                                _ => {}
                            }
                        }
                        Overlay::FilePicker(ref mut picker) => {
                            let action = picker.handle_click(pos.x as f32, pos.y as f32);
                            if !matches!(action, tether_ui::FilePickerAction::None) {
                                pending_picker_action = Some(action);
                            }
                        }
                        Overlay::Search(_) | Overlay::AiPrompt(_) => {
                            self.app.overlay = Overlay::Hidden;
                        }
                        Overlay::AiConfig(ref mut cfg) => {
                            let sw = self.app.window_size.width as f32;
                            let sh = self.app.window_size.height as f32;
                            let layout = frame_builder::ai_config_layout(sw, sh);
                            let px = pos.x as f32;
                            let py = pos.y as f32;
                            // 优先处理展开的下拉框弹窗点击（确保顶层菜单不被穿透）
                            let mut need_acp_probe = false;
                            if cfg.tab == 1 && cfg.acp_agent_dd.expanded {
                                cfg.acp_agent_dd.rect = layout.acp_agent_dd;
                                match cfg.acp_agent_dd.handle_click(px, py) {
                                    tether_ui::DropdownEvent::Changed(idx) => {
                                        cfg.select_acp_agent(idx);
                                        need_acp_probe = true;
                                    }
                                    tether_ui::DropdownEvent::Toggled
                                    | tether_ui::DropdownEvent::Closed => {
                                        return;
                                    }
                                    tether_ui::DropdownEvent::None => {}
                                }
                            }
                            if need_acp_probe {
                                self.trigger_acp_model_discovery();
                                return;
                            }
                            if cfg.tab == 1 && cfg.acp_model_dd.expanded {
                                cfg.acp_model_dd.rect = layout.acp_model_dd;
                                match cfg.acp_model_dd.handle_click(px, py) {
                                    tether_ui::DropdownEvent::Changed(_)
                                    | tether_ui::DropdownEvent::Toggled
                                    | tether_ui::DropdownEvent::Closed => {
                                        return;
                                    }
                                    tether_ui::DropdownEvent::None => {}
                                }
                            }
                            if cfg.tab == 1 && cfg.acp_thinking_dd.expanded {
                                cfg.acp_thinking_dd.rect = layout.acp_thinking_dd;
                                match cfg.acp_thinking_dd.handle_click(px, py) {
                                    tether_ui::DropdownEvent::Changed(_)
                                    | tether_ui::DropdownEvent::Toggled
                                    | tether_ui::DropdownEvent::Closed => {
                                        return;
                                    }
                                    tether_ui::DropdownEvent::None => {}
                                }
                            }
                            if layout.active_switch.contains(px, py) {
                                let mid_x = layout.active_switch.x + layout.active_switch.w * 0.5;
                                let want_acp = px >= mid_x;
                                if cfg.use_acp != want_acp {
                                    cfg.toggle_active_backend();
                                }
                            } else if layout.tab_api.contains(px, py) {
                                cfg.set_tab(0);
                            } else if layout.tab_acp.contains(px, py) {
                                cfg.set_tab(1);
                                self.trigger_acp_model_discovery();
                                return;
                            } else if cfg.tab == 0 && layout.openai.contains(px, py) {
                                cfg.set_provider(0);
                                cfg.focus = 0;
                                cfg.sync_focus();
                            } else if cfg.tab == 0 && layout.anthropic.contains(px, py) {
                                cfg.set_provider(1);
                                cfg.focus = 0;
                                cfg.sync_focus();
                            } else if cfg.tab == 1 && layout.acp_agent_dd.contains(px, py) {
                                cfg.acp_model_dd.close();
                                cfg.acp_thinking_dd.close();
                                cfg.acp_agent_dd.rect = layout.acp_agent_dd;
                                let _ = cfg.acp_agent_dd.handle_click(px, py);
                            } else if cfg.tab == 1 && layout.acp_model_dd.contains(px, py) {
                                cfg.acp_agent_dd.close();
                                cfg.acp_thinking_dd.close();
                                cfg.acp_model_dd.rect = layout.acp_model_dd;
                                let _ = cfg.acp_model_dd.handle_click(px, py);
                            } else if cfg.tab == 1 && layout.acp_thinking_dd.contains(px, py) {
                                cfg.acp_agent_dd.close();
                                cfg.acp_model_dd.close();
                                cfg.acp_thinking_dd.rect = layout.acp_thinking_dd;
                                let _ = cfg.acp_thinking_dd.handle_click(px, py);
                            } else if cfg.tab == 1 && layout.scan_acp.contains(px, py) {
                                cfg.close_popups();
                                let _ = cfg.scan_acp_agents(false);
                                self.trigger_acp_model_discovery();
                                return;
                            } else if cfg.tab == 1 && layout.acp_cmd.contains(px, py) {
                                cfg.focus = 1;
                                cfg.sync_focus();
                                cfg.base_url.rect = layout.acp_cmd;
                                let _ = cfg.base_url.handle_click(px, py);
                            } else if cfg.tab == 1 && layout.acp_args.contains(px, py) {
                                cfg.focus = 2;
                                cfg.sync_focus();
                                cfg.model.rect = layout.acp_args;
                                let _ = cfg.model.handle_click(px, py);
                            } else if cfg.tab == 1 && layout.acp_ctx_lines.contains(px, py) {
                                cfg.focus = 4;
                                cfg.sync_focus();
                                cfg.context_lines.rect = layout.acp_ctx_lines;
                                let _ = cfg.context_lines.handle_click(px, py);
                            } else if cfg.tab == 1 && layout.acp_sys_prompt.contains(px, py) {
                                cfg.focus = 7;
                                cfg.sync_focus();
                                cfg.system_prompt.rect = layout.acp_sys_prompt;
                                let _ = cfg.system_prompt.handle_click(px, py);
                            } else if cfg.tab == 0 && layout.base_url.contains(px, py) {
                                cfg.focus = 1;
                                cfg.sync_focus();
                                cfg.base_url.rect = layout.base_url;
                                let _ = cfg.base_url.handle_click(px, py);
                            } else if cfg.tab == 0 && layout.model.contains(px, py) {
                                cfg.focus = 2;
                                cfg.sync_focus();
                                cfg.model.rect = layout.model;
                                let _ = cfg.model.handle_click(px, py);
                            } else if cfg.tab == 0 && layout.api_key.contains(px, py) {
                                cfg.focus = 3;
                                cfg.sync_focus();
                                cfg.api_key.rect = layout.api_key;
                                let _ = cfg.api_key.handle_click(px, py);
                            } else if cfg.tab == 0 && layout.context_lines.contains(px, py) {
                                cfg.focus = 4;
                                cfg.sync_focus();
                                cfg.context_lines.rect = layout.context_lines;
                                let _ = cfg.context_lines.handle_click(px, py);
                            } else if cfg.tab == 0 && layout.temperature.contains(px, py) {
                                cfg.focus = 5;
                                cfg.sync_focus();
                                cfg.temperature.rect = layout.temperature;
                                let _ = cfg.temperature.handle_click(px, py);
                            } else if cfg.tab == 0 && layout.max_tokens.contains(px, py) {
                                cfg.focus = 6;
                                cfg.sync_focus();
                                cfg.max_tokens.rect = layout.max_tokens;
                                let _ = cfg.max_tokens.handle_click(px, py);
                            } else if cfg.tab == 0 && layout.system_prompt.contains(px, py) {
                                cfg.focus = 7;
                                cfg.sync_focus();
                                cfg.system_prompt.rect = layout.system_prompt;
                                let _ = cfg.system_prompt.handle_click(px, py);
                            } else if layout.save.contains(px, py) {
                                let vals = (
                                    if cfg.tab == 1 { 2 } else { cfg.provider_idx },
                                    cfg.base_url.value.trim().to_string(),
                                    cfg.model.value.trim().to_string(),
                                    cfg.api_key.value.trim().to_string(),
                                    cfg.context_lines.value.clone(),
                                    cfg.temperature.value.clone(),
                                    cfg.max_tokens.value.clone(),
                                    cfg.system_prompt.value.clone(),
                                    cfg.acp_model_dd.selected_value().to_string(),
                                    cfg.acp_thinking_dd.selected_value().to_string(),
                                    cfg.use_acp,
                                );
                                self.save_ai_config(
                                    vals.0, vals.1, vals.2, vals.3, vals.4, vals.5, vals.6, vals.7,
                                    vals.8, vals.9, vals.10,
                                );
                            } else if layout.test.contains(px, py) {
                                let vals = (
                                    if cfg.tab == 1 { 2 } else { cfg.provider_idx },
                                    cfg.base_url.value.trim().to_string(),
                                    cfg.model.value.trim().to_string(),
                                    cfg.api_key.value.trim().to_string(),
                                    cfg.context_lines.value.clone(),
                                    cfg.temperature.value.clone(),
                                    cfg.max_tokens.value.clone(),
                                    cfg.system_prompt.value.clone(),
                                    cfg.acp_model_dd.selected_value().to_string(),
                                    cfg.acp_thinking_dd.selected_value().to_string(),
                                    cfg.use_acp,
                                );
                                self.save_ai_config(
                                    vals.0, vals.1, vals.2, vals.3, vals.4, vals.5, vals.6, vals.7,
                                    vals.8, vals.9, vals.10,
                                );
                                self.start_ai_request(
                                    "AI Connection Test",
                                    "Reply with exactly: OK".to_string(),
                                    false,
                                );
                            } else if layout.cancel.contains(px, py) || !layout.panel.contains(px, py)
                            {
                                self.app.overlay = Overlay::Hidden;
                            }
                        }
                        Overlay::MermaidPathPrompt(_) => {
                            self.app.overlay = Overlay::Hidden;
                        }
                        Overlay::MermaidInlineEditor(_) => {
                            self.app.overlay = Overlay::Hidden;
                        }
                        Overlay::SftpPathPicker {
                            tab_id,
                            is_remote,
                            ref input,
                            ref presets,
                            ..
                        } => {
                            let sw = self.app.window_size.width as f32;
                            let sh = self.app.window_size.height as f32;
                            let fs = self.app.config.appearance.font_size;
                            let (panel, prects, go_r, cancel_r) =
                                frame_builder::sftp_path_picker_layout(sw, sh, presets, fs);
                            let px = pos.x as f32;
                            let py = pos.y as f32;
                            if let Some(idx) = prects.iter().position(|r| r.contains(px, py)) {
                                let target = presets[idx].1.clone();
                                self.app.overlay = Overlay::Hidden;
                                self.apply_sftp_path_jump(tab_id, is_remote, target);
                            } else if go_r.contains(px, py) {
                                let target = input.value.trim().to_string();
                                self.app.overlay = Overlay::Hidden;
                                if !target.is_empty() {
                                    self.apply_sftp_path_jump(tab_id, is_remote, target);
                                }
                            } else if cancel_r.contains(px, py) || !panel.contains(px, py) {
                                self.app.overlay = Overlay::Hidden;
                            }
                        }
                        Overlay::SftpMkdirPrompt { .. }
                        | Overlay::SftpRenamePrompt { .. }
                        | Overlay::SftpDeleteConfirm { .. } => {
                            self.app.overlay = Overlay::Hidden;
                        }
                        Overlay::Toast { .. } => {
                            self.app.overlay = Overlay::Hidden;
                        }
                        Overlay::Hidden => {
                            if (pos.y as f32) < TAB_BAR_HEIGHT {
                                let x = pos.x as f32;
                                let y = pos.y as f32;
                                let sw = self.app.window_size.width as f32;
                                if let Some(wbtn) = Self::hit_win_btn(x, y, sw) {
                                    match wbtn {
                                        WinBtn::Minimize => {
                                            if let Some(w) = &self.app.window {
                                                w.set_minimized(true);
                                            }
                                        }
                                        WinBtn::Maximize => {
                                            if let Some(w) = &self.app.window {
                                                w.set_maximized(!w.is_maximized());
                                            }
                                        }
                                        WinBtn::Close => {
                                            self.app.renderer = None;
                                            self.app.window = None;
                                            event_loop.exit();
                                            return;
                                        }
                                    }
                                    return;
                                }
                                if let Some(closed_tab_id) =
                                    self.app.tab_bar.hit_test_close(x, y, sw)
                                {
                                    self.close_tab_by_id(closed_tab_id);
                                    if self.app.tab_bar.tabs.is_empty() {
                                        self.app.renderer = None;
                                        self.app.window = None;
                                        event_loop.exit();
                                        return;
                                    }
                                } else if let Some(btn_action) =
                                    self.app.tab_bar.hit_test_buttons(x, sw)
                                {
                                    match btn_action {
                                        tether_ui::TabBarAction::NewTab => {
                                            self.spawn_session();
                                        }
                                        tether_ui::TabBarAction::Settings => {
                                            let sh = self.app.window_size.height as f32;
                                            self.app.overlay = Overlay::SettingsPanel(
                                                SettingsState::new(
                                                    &self.app.config.appearance,
                                                    sw,
                                                    sh,
                                                ),
                                            );
                                        }
                                        tether_ui::TabBarAction::SshConnect => {
                                            self.app.pending_open_transfer = false;
                                            self.open_ssh_dialog();
                                        }
                                        tether_ui::TabBarAction::FileTransfer => {
                                            self.open_file_transfer_panel();
                                        }
                                        tether_ui::TabBarAction::CloseTab => {
                                            self.close_active();
                                            if self.app.tab_bar.tabs.is_empty() {
                                                self.app.renderer = None;
                                                self.app.window = None;
                                                event_loop.exit();
                                                return;
                                            }
                                        }
                                    }
                                } else if let Some(tab_idx) = self.app.tab_bar.hit_test(x, sw) {
                                    if let Some(tab) = self.app.tab_bar.tabs.get(tab_idx) {
                                        let tab_id = tab.id;
                                        self.app.tab_bar.set_active(tab_id);
                                        self.app.active = tab_idx;
                                        self.app.selection = None;
                                        self.app.selection_dragging = false;
                                        self.app.tab_dragging = Some((tab_idx, x));
                                        self.app.tab_drag_target = None;
                                        self.sync_all_session_sizes();
                                    }
                                } else if let Some(window) = &self.app.window {
                                    let now = std::time::Instant::now();
                                    let is_dbl = self
                                        .app
                                        .last_titlebar_click
                                        .map(|t| now.duration_since(t).as_millis() <= 400)
                                        .unwrap_or(false);
                                    if is_dbl {
                                        self.app.last_titlebar_click = None;
                                        window.set_maximized(!window.is_maximized());
                                    } else {
                                        self.app.last_titlebar_click = Some(now);
                                        let _ = window.drag_window();
                                    }
                                }
                            } else if self.app.is_active_ft() {
                                let lx = pos.x as f32;
                                let ly = (pos.y as f32 - TAB_BAR_HEIGHT).max(0.0);
                                let action = match self.app.active_ft_tab_mut() {
                                    Some(ft) => ft.state.handle_click(lx, ly),
                                    None => FileTransferAction::None,
                                };
                                self.execute_file_transfer_action(action);
                            }
                        }
                    }
                    if close_overlay {
                        self.app.overlay = Overlay::Hidden;
                    }
                    if let Some(action) = pending_ssh_action {
                        self.execute_ssh_action(action);
                    }
                    if let Some(action) = pending_picker_action {
                        self.handle_file_picker_action(action);
                    }
                    if let Some(window) = &self.app.window {
                        window.request_redraw();
                    }
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if let Overlay::SettingsPanel(ref mut panel) = self.app.overlay {
                    let dy: f32 = match delta {
                        winit::event::MouseScrollDelta::LineDelta(_x, y) => y,
                        winit::event::MouseScrollDelta::PixelDelta(p) => p.y as f32,
                    };
                    if panel.handle_scroll(dy) {
                        if let Some(window) = &self.app.window {
                            window.request_redraw();
                        }
                    }
                    return;
                }
                if !matches!(self.app.overlay, Overlay::Hidden) {
                    return;
                }
                if self.app.is_active_ft() {
                    return;
                }
                // 鼠标在右侧分屏预览面板内滚动时，只滚动预览面板，不影响终端历史
                if let (Some(pos), Some((panel_rect, divider_x))) =
                    (self.app.cursor_pos, self.preview_pane_bounds())
                {
                    if pos.x as f32 >= divider_x && pos.y as f32 >= TAB_BAR_HEIGHT {
                        let lines: f32 = match delta {
                            winit::event::MouseScrollDelta::LineDelta(_x, y) => y,
                            winit::event::MouseScrollDelta::PixelDelta(p) => {
                                (p.y / 24.0) as f32
                            }
                        };
                        if lines != 0.0 {
                            if let Some(pane) = self.app.preview_pane.as_mut() {
                                let is_ai_pane = pane.title.starts_with("AI ");
                                let has_cmd = pane.proposed_cmd.is_some();
                                let ai_input_reserve = if is_ai_pane { 44.0 } else { 0.0 };
                                let cmd_reserve = if has_cmd { 74.0 } else { 0.0 };
                                let content_h = (panel_rect.h
                                    - PREVIEW_HEADER_H
                                    - cmd_reserve
                                    - ai_input_reserve)
                                    .max(1.0);
                                // winit 向下滚轮为负值，MermaidView::on_wheel 约定正值向下滚
                                pane.view.on_wheel(-lines, panel_rect.w, content_h);
                            }
                            if let Some(window) = &self.app.window {
                                window.request_redraw();
                            }
                        }
                        return;
                    }
                }
                if self.app.is_active_mermaid() {
                    let lines: f32 = match delta {
                        winit::event::MouseScrollDelta::LineDelta(_x, y) => y,
                        winit::event::MouseScrollDelta::PixelDelta(p) => (p.y / 24.0) as f32,
                    };
                    if lines != 0.0 {
                        let sw = self.app.window_size.width as f32;
                        let area_h = (self.app.window_size.height as f32 - TAB_BAR_HEIGHT)
                            .max(0.0);
                        if let Some(tid) =
                            self.app.tab_bar.tabs.get(self.app.active).map(|t| t.id)
                        {
                            if let Some(mt) = self
                                .app
                                .mermaid_tabs
                                .iter_mut()
                                .find(|t| t.tab_id == tid)
                            {
                                // winit 向下滚轮为负值，MermaidView::on_wheel 约定正值向下滚
                                mt.view.on_wheel(-lines, sw, area_h);
                                if let Some(window) = &self.app.window {
                                    window.request_redraw();
                                }
                            }
                        }
                    }
                    return;
                }
                let lines: i32 = match delta {
                    winit::event::MouseScrollDelta::LineDelta(_x, y) => y as i32,
                    winit::event::MouseScrollDelta::PixelDelta(p) => {
                        let (_, cell_h) = self
                            .app
                            .renderer
                            .as_ref()
                            .map(|r| r.cell_size())
                            .unwrap_or(tether_render::cell_size_for(16.0));
                        let raw = (p.y / cell_h as f64) as i32;
                        if raw == 0 {
                            -frame_builder::y_signum(p.y)
                        } else {
                            raw
                        }
                    }
                };
                if lines == 0 {
                    return;
                }
                let abs_lines = lines.unsigned_abs() as usize;
                let grid_rows = self
                    .app
                    .active_session_entry()
                    .map(|e| e.session.grid.size().rows as usize)
                    .unwrap_or(24);
                let unit = self.app.config.appearance.scroll_speed.max(1);
                let step = abs_lines.saturating_mul(unit).min(grid_rows);
                if lines > 0 {
                    if let Some(entry) = self.app.active_session_entry_mut() {
                        entry.session.grid.scroll_up(step);
                    }
                } else if lines < 0 {
                    if let Some(entry) = self.app.active_session_entry_mut() {
                        entry.session.grid.scroll_down(step);
                    }
                }
                if let Some(window) = &self.app.window {
                    window.request_redraw();
                }
            }
            WindowEvent::Ime(ime) => match ime {
                winit::event::Ime::Commit(text) => {
                    // 优先将中文/IME 提交文本路由到当前聚焦的输入框，避免漏进终端
                    let mut handled = false;
                    match self.app.overlay {
                        Overlay::AiConfig(ref mut cfg) => {
                            if let Some(inp) = cfg.active_input_mut() {
                                for ch in text.chars() {
                                    if ch != '\r' && ch != '\n' {
                                        inp.handle_char(ch);
                                    }
                                }
                                handled = true;
                            }
                        }
                        Overlay::AiPrompt(ref mut inp) => {
                            for ch in text.chars() {
                                if ch != '\r' && ch != '\n' {
                                    inp.handle_char(ch);
                                }
                            }
                            handled = true;
                        }
                        Overlay::SftpPathPicker { ref mut input, .. } => {
                            for ch in text.chars() {
                                if ch != '\r' && ch != '\n' {
                                    input.handle_char(ch);
                                }
                            }
                            handled = true;
                        }
                        Overlay::Hidden
                            if self.app.ai_panel_input_focused
                                && self
                                    .app
                                    .preview_pane
                                    .as_ref()
                                    .map_or(false, |p| p.title.starts_with("AI ")) =>
                        {
                            for ch in text.chars() {
                                if ch != '\r' && ch != '\n' {
                                    self.app.ai_panel_input.handle_char(ch);
                                }
                            }
                            handled = true;
                        }
                        _ => {}
                    }
                    if handled {
                        if let Some(window) = &self.app.window {
                            window.request_redraw();
                        }
                        return;
                    }
                    if let Some(entry) = self.app.active_session_entry() {
                        let _ = entry
                            .session
                            .input_tx
                            .try_send(InputEvent::Data(text.into_bytes()));
                    }
                    if let Some(window) = &self.app.window {
                        window.request_redraw();
                    }
                }
                winit::event::Ime::Enabled => {
                    self.app.ime_preedit = true;
                }
                winit::event::Ime::Disabled => {
                    self.app.ime_preedit = false;
                    self.app.ime_preedit_text.clear();
                    if let Some(window) = &self.app.window {
                        window.request_redraw();
                    }
                }
                winit::event::Ime::Preedit(text, cursor_pos) => {
                    self.app.ime_preedit_text = text.to_string();
                    self.app.ime_preedit_cursor = cursor_pos.map(|(start, _)| start);
                    if let Some(window) = &self.app.window {
                        window.request_redraw();
                    }
                }
            },
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state != ElementState::Pressed {
                    return;
                }
                if self.app.ime_preedit {
                    return;
                }
                if self.app.context_menu.is_visible() {
                    if let Key::Named(NamedKey::Escape) = event.logical_key {
                        self.app.context_menu.hide();
                        if let Some(window) = &self.app.window {
                            window.request_redraw();
                        }
                        return;
                    }
                }

                // Overlay 键盘事件
                match self.app.overlay {
                    Overlay::SshDialog(ref mut dialog) => {
                        if let Key::Character(ref c) = event.logical_key {
                            for ch in c.as_str().chars() {
                                dialog.handle_char(ch);
                            }
                        }
                        match &event.logical_key {
                            Key::Named(NamedKey::ArrowUp) => {
                                dialog.handle_arrow(true);
                                if let Some(window) = &self.app.window {
                                    window.request_redraw();
                                }
                                return;
                            }
                            Key::Named(NamedKey::ArrowDown) => {
                                dialog.handle_arrow(false);
                                if let Some(window) = &self.app.window {
                                    window.request_redraw();
                                }
                                return;
                            }
                            _ => {}
                        }
                        let widget_key = map_widget_key(&event.logical_key);
                        let action = if let Some(key) = widget_key {
                            dialog.handle_key(key)
                        } else {
                            SshAction::None
                        };
                        self.execute_ssh_action(action);
                        if let Some(window) = &self.app.window {
                            window.request_redraw();
                        }
                        return;
                    }
                    Overlay::SettingsPanel(ref mut panel) => {
                        let mut pending_preview: Option<f32> = None;
                        if let Key::Character(ref c) = event.logical_key {
                            for ch in c.as_str().chars() {
                                if let SettingsAction::PreviewOpacity(op) = panel.handle_char(ch) {
                                    pending_preview = Some(op);
                                }
                            }
                        }
                        let widget_key = map_widget_key(&event.logical_key);
                        let action = if let Some(key) = widget_key {
                            panel.handle_key(key)
                        } else {
                            SettingsAction::None
                        };
                        match action {
                            SettingsAction::Apply(config) => {
                                self.app.overlay = Overlay::Hidden;
                                self.apply_settings(config);
                            }
                            SettingsAction::PreviewTheme(idx) => {
                                self.preview_theme(idx);
                            }
                            SettingsAction::PreviewOpacity(op) => {
                                self.preview_opacity(op);
                            }
                            SettingsAction::PreviewBackdrop(backdrop) => {
                                self.preview_backdrop(&backdrop);
                            }
                            SettingsAction::PreviewBg(bg) => {
                                self.preview_bg(bg);
                            }
                            SettingsAction::PreviewFg(fg) => {
                                self.preview_fg(fg);
                            }
                            SettingsAction::Close => {
                                self.app.overlay = Overlay::Hidden;
                                self.cancel_settings();
                            }
                            _ => {}
                        }
                        if let Some(op) = pending_preview.take() {
                            self.preview_opacity(op);
                        }
                        if let Some(window) = &self.app.window {
                            window.request_redraw();
                        }
                        return;
                    }
                    Overlay::FilePicker(ref mut picker) => {
                        use tether_ui::FilePickerAction;
                        let widget_key = map_widget_key(&event.logical_key);
                        let action = if let Some(key) = widget_key {
                            picker.handle_key(key)
                        } else {
                            FilePickerAction::None
                        };
                        self.handle_file_picker_action(action);
                        if let Some(window) = &self.app.window {
                            window.request_redraw();
                        }
                        return;
                    }
                    Overlay::AiPrompt(ref mut input) => {
                        if let Key::Named(NamedKey::Escape) = event.logical_key {
                            self.app.overlay = Overlay::Hidden;
                            if let Some(window) = &self.app.window {
                                window.request_redraw();
                            }
                            return;
                        }
                        if let Key::Named(NamedKey::Enter) = event.logical_key {
                            let prompt = input.value.trim().to_string();
                            self.app.overlay = Overlay::Hidden;
                            if !prompt.is_empty() {
                                self.start_ai_request("Agent", prompt, true);
                            }
                            if let Some(window) = &self.app.window {
                                window.request_redraw();
                            }
                            return;
                        }
                        if let Key::Character(ref c) = event.logical_key {
                            for ch in c.as_str().chars() {
                                if ch != '\n' && ch != '\r' {
                                    input.handle_char(ch);
                                }
                            }
                        } else if let Some(wkey) = map_widget_key(&event.logical_key) {
                            input.handle_key(wkey);
                        }
                        if let Some(window) = &self.app.window {
                            window.request_redraw();
                        }
                        return;
                    }
                    Overlay::AiConfig(ref mut cfg) => {
                        if let Key::Named(NamedKey::Escape) = event.logical_key {
                            if cfg.has_open_popup() {
                                cfg.close_popups();
                            } else {
                                self.app.overlay = Overlay::Hidden;
                            }
                            if let Some(window) = &self.app.window {
                                window.request_redraw();
                            }
                            return;
                        }
                        if let Key::Named(NamedKey::Tab) = event.logical_key {
                            cfg.focus = if self.app.modifiers.shift_key() {
                                (cfg.focus + 7) % 8
                            } else {
                                (cfg.focus + 1) % 8
                            };
                            cfg.sync_focus();
                            if let Some(window) = &self.app.window {
                                window.request_redraw();
                            }
                            return;
                        }
                        if let Key::Named(NamedKey::Enter) = event.logical_key {
                            let vals = (
                                if cfg.tab == 1 { 2 } else { cfg.provider_idx },
                                cfg.base_url.value.trim().to_string(),
                                cfg.model.value.trim().to_string(),
                                cfg.api_key.value.trim().to_string(),
                                cfg.context_lines.value.clone(),
                                cfg.temperature.value.clone(),
                                cfg.max_tokens.value.clone(),
                                cfg.system_prompt.value.clone(),
                                cfg.acp_model_dd.selected_value().to_string(),
                                cfg.acp_thinking_dd.selected_value().to_string(),
                                cfg.use_acp,
                            );
                            self.save_ai_config(
                                vals.0, vals.1, vals.2, vals.3, vals.4, vals.5, vals.6, vals.7,
                                vals.8, vals.9, vals.10,
                            );
                            if let Some(window) = &self.app.window {
                                window.request_redraw();
                            }
                            return;
                        }
                        if cfg.focus == 0 {
                            if let Key::Named(NamedKey::Space)
                            | Key::Named(NamedKey::ArrowLeft)
                            | Key::Named(NamedKey::ArrowRight) = event.logical_key
                            {
                                cfg.toggle_provider();
                            }
                        } else if let Some(target) = cfg.active_input_mut() {
                            if primary_mod(self.app.modifiers) {
                                if let Key::Character(ref c) = event.logical_key {
                                    if c.as_str().eq_ignore_ascii_case("v") {
                                        if let Ok(mut cb) = arboard::Clipboard::new() {
                                            if let Ok(text) = cb.get_text() {
                                                for ch in text.trim().chars() {
                                                    if ch != '\r' && ch != '\n' {
                                                        target.handle_char(ch);
                                                    }
                                                }
                                            }
                                        }
                                        if let Some(window) = &self.app.window {
                                            window.request_redraw();
                                        }
                                        return;
                                    }
                                }
                            }
                            if let Key::Character(ref c) = event.logical_key {
                                for ch in c.as_str().chars() {
                                    if ch != '\n' && ch != '\r' {
                                        target.handle_char(ch);
                                    }
                                }
                            } else if let Some(wkey) = map_widget_key(&event.logical_key) {
                                target.handle_key(wkey);
                            }
                        }
                        if let Some(window) = &self.app.window {
                            window.request_redraw();
                        }
                        return;
                    }
                    Overlay::Search(ref mut search) => {
                        if let Key::Named(NamedKey::Escape) = event.logical_key {
                            self.app.overlay = Overlay::Hidden;
                            if let Some(window) = &self.app.window {
                                window.request_redraw();
                            }
                            return;
                        }
                        if let Key::Named(NamedKey::Enter) = event.logical_key {
                            let forward = !self.app.modifiers.shift_key();
                            self.step_search_match(forward);
                            if let Some(window) = &self.app.window {
                                window.request_redraw();
                            }
                            return;
                        }
                        let mut changed = false;
                        if let Key::Character(ref c) = event.logical_key {
                            for ch in c.as_str().chars() {
                                if ch == '\n' || ch == '\r' {
                                    continue;
                                }
                                search.input.handle_char(ch);
                                changed = true;
                            }
                        }
                        if let Some(key) = map_widget_key(&event.logical_key) {
                            let before = search.input.value.clone();
                            search.input.handle_key(key);
                            if search.input.value != before {
                                changed = true;
                            }
                        }
                        if changed {
                            self.refresh_search_matches();
                        }
                        if let Some(window) = &self.app.window {
                            window.request_redraw();
                        }
                        return;
                    }
                    Overlay::MermaidPathPrompt(ref mut input) => {
                        if let Key::Named(NamedKey::Escape) = event.logical_key {
                            self.app.overlay = Overlay::Hidden;
                            if let Some(window) = &self.app.window {
                                window.request_redraw();
                            }
                            return;
                        }
                        if let Key::Character(ref c) = event.logical_key {
                            for ch in c.as_str().chars() {
                                if ch == '\n' || ch == '\r' {
                                    continue;
                                }
                                input.handle_char(ch);
                            }
                        }
                        let wk = map_widget_key(&event.logical_key);
                        if let Some(key) = wk {
                            input.handle_key(key);
                        }
                        if let Key::Named(NamedKey::Enter) = event.logical_key {
                            self.submit_mermaid_prompt();
                            if let Some(window) = &self.app.window {
                                window.request_redraw();
                            }
                            return;
                        }
                        if let Some(window) = &self.app.window {
                            window.request_redraw();
                        }
                        return;
                    }
                    Overlay::MermaidInlineEditor(ref mut input) => {
                        if let Key::Named(NamedKey::Escape) = event.logical_key {
                            self.app.overlay = Overlay::Hidden;
                            if let Some(window) = &self.app.window {
                                window.request_redraw();
                            }
                            return;
                        }
                        if let Key::Character(ref c) = event.logical_key {
                            for ch in c.as_str().chars() {
                                input.handle_char(ch);
                            }
                        }
                        let wk = map_widget_key(&event.logical_key);
                        if let Some(key) = wk {
                            input.handle_key(key);
                        }
                        let is_ctrl_d = self.app.modifiers.control_key()
                            && event.physical_key
                                == PhysicalKey::Code(KeyCode::KeyD);
                        if is_ctrl_d {
                            self.submit_mermaid_inline_editor();
                            if let Some(window) = &self.app.window {
                                window.request_redraw();
                            }
                            return;
                        }
                        if let Some(window) = &self.app.window {
                            window.request_redraw();
                        }
                        return;
                    }
                    Overlay::SftpPathPicker {
                        tab_id,
                        is_remote,
                        ref mut input,
                        ..
                    } => {
                        if let Key::Named(NamedKey::Escape) = event.logical_key {
                            self.app.overlay = Overlay::Hidden;
                            if let Some(window) = &self.app.window {
                                window.request_redraw();
                            }
                            return;
                        }
                        if let Key::Named(NamedKey::Enter) = event.logical_key {
                            let target = input.value.trim().to_string();
                            self.app.overlay = Overlay::Hidden;
                            if !target.is_empty() {
                                self.apply_sftp_path_jump(tab_id, is_remote, target);
                            }
                            if let Some(window) = &self.app.window {
                                window.request_redraw();
                            }
                            return;
                        }
                        if primary_mod(self.app.modifiers) {
                            if let Key::Character(ref c) = event.logical_key {
                                if c.as_str().eq_ignore_ascii_case("v") {
                                    if let Ok(mut cb) = arboard::Clipboard::new() {
                                        if let Ok(text) = cb.get_text() {
                                            for ch in text.trim().chars() {
                                                if ch != '\r' && ch != '\n' {
                                                    input.handle_char(ch);
                                                }
                                            }
                                        }
                                    }
                                    if let Some(window) = &self.app.window {
                                        window.request_redraw();
                                    }
                                    return;
                                }
                            }
                        }
                        if let Key::Character(ref c) = event.logical_key {
                            for ch in c.as_str().chars() {
                                if ch == '\n' || ch == '\r' {
                                    continue;
                                }
                                input.handle_char(ch);
                            }
                        }
                        if let Some(key) = map_widget_key(&event.logical_key) {
                            input.handle_key(key);
                        }
                        if let Some(window) = &self.app.window {
                            window.request_redraw();
                        }
                        return;
                    }
                    Overlay::SftpMkdirPrompt {
                        ref mut input,
                        tab_id,
                    } => {
                        if let Key::Named(NamedKey::Escape) = event.logical_key {
                            self.app.overlay = Overlay::Hidden;
                            if let Some(window) = &self.app.window {
                                window.request_redraw();
                            }
                            return;
                        }
                        if let Key::Named(NamedKey::Enter) = event.logical_key {
                            let name = input.value.trim().to_string();
                            self.app.overlay = Overlay::Hidden;
                            if !name.is_empty() {
                                self.execute_sftp_mkdir(tab_id, name);
                            }
                            if let Some(window) = &self.app.window {
                                window.request_redraw();
                            }
                            return;
                        }
                        if let Key::Character(ref c) = event.logical_key {
                            for ch in c.as_str().chars() {
                                if ch == '\n' || ch == '\r' {
                                    continue;
                                }
                                input.handle_char(ch);
                            }
                        }
                        if let Some(key) = map_widget_key(&event.logical_key) {
                            input.handle_key(key);
                        }
                        if let Some(window) = &self.app.window {
                            window.request_redraw();
                        }
                        return;
                    }
                    Overlay::SftpRenamePrompt {
                        ref mut input,
                        tab_id,
                        is_remote,
                        ref old_name,
                    } => {
                        if let Key::Named(NamedKey::Escape) = event.logical_key {
                            self.app.overlay = Overlay::Hidden;
                            if let Some(window) = &self.app.window {
                                window.request_redraw();
                            }
                            return;
                        }
                        if let Key::Named(NamedKey::Enter) = event.logical_key {
                            let new_name = input.value.trim().to_string();
                            let old = old_name.clone();
                            self.app.overlay = Overlay::Hidden;
                            if !new_name.is_empty() && new_name != old {
                                self.execute_sftp_rename(tab_id, is_remote, old, new_name);
                            }
                            if let Some(window) = &self.app.window {
                                window.request_redraw();
                            }
                            return;
                        }
                        if let Key::Character(ref c) = event.logical_key {
                            for ch in c.as_str().chars() {
                                if ch == '\n' || ch == '\r' {
                                    continue;
                                }
                                input.handle_char(ch);
                            }
                        }
                        if let Some(key) = map_widget_key(&event.logical_key) {
                            input.handle_key(key);
                        }
                        if let Some(window) = &self.app.window {
                            window.request_redraw();
                        }
                        return;
                    }
                    Overlay::SftpDeleteConfirm {
                        tab_id,
                        is_remote,
                        ref name,
                        is_dir,
                    } => {
                        let is_confirm = matches!(event.logical_key, Key::Named(NamedKey::Enter))
                            || matches!(
                                &event.logical_key,
                                Key::Character(c) if c.eq_ignore_ascii_case("y")
                            );
                        let is_cancel = matches!(event.logical_key, Key::Named(NamedKey::Escape))
                            || matches!(
                                &event.logical_key,
                                Key::Character(c) if c.eq_ignore_ascii_case("n")
                            );
                        if is_confirm {
                            let target_name = name.clone();
                            self.app.overlay = Overlay::Hidden;
                            self.execute_sftp_delete(tab_id, is_remote, target_name, is_dir);
                        } else if is_cancel {
                            self.app.overlay = Overlay::Hidden;
                        }
                        if let Some(window) = &self.app.window {
                            window.request_redraw();
                        }
                        return;
                    }
                    _ => {}
                }

                // 右侧 AI 侧边面板内嵌输入框键盘路由（回车自动携带终端最近 50 行上下文发送）
                if matches!(self.app.overlay, Overlay::Hidden)
                    && self.app.ai_panel_input_focused
                    && self
                        .app
                        .preview_pane
                        .as_ref()
                        .map_or(false, |p| p.title.starts_with("AI "))
                {
                    if let Key::Named(NamedKey::Escape) = event.logical_key {
                        self.app.ai_panel_input_focused = false;
                        self.app.ai_panel_input.focused = false;
                        if let Some(window) = &self.app.window {
                            window.request_redraw();
                        }
                        return;
                    }
                    if let Key::Named(NamedKey::Enter) = event.logical_key {
                        let q = self.app.ai_panel_input.value.trim().to_string();
                        if !q.is_empty() {
                            self.app.ai_panel_input.set_value("");
                            self.start_ai_request("AI · Agent", q, true);
                        }
                        if let Some(window) = &self.app.window {
                            window.request_redraw();
                        }
                        return;
                    }
                    if primary_mod(self.app.modifiers) {
                        if let Key::Character(ref c) = event.logical_key {
                            if c.as_str().eq_ignore_ascii_case("v") {
                                if let Ok(mut cb) = arboard::Clipboard::new() {
                                    if let Ok(text) = cb.get_text() {
                                        for ch in text.trim().chars() {
                                            if ch != '\r' && ch != '\n' {
                                                self.app.ai_panel_input.handle_char(ch);
                                            }
                                        }
                                    }
                                }
                                if let Some(window) = &self.app.window {
                                    window.request_redraw();
                                }
                                return;
                            }
                        }
                    }
                    if let Key::Character(ref c) = event.logical_key {
                        for ch in c.as_str().chars() {
                            if ch != '\r' && ch != '\n' {
                                self.app.ai_panel_input.handle_char(ch);
                            }
                        }
                    }
                    if let Some(key) = map_widget_key(&event.logical_key) {
                        self.app.ai_panel_input.handle_key(key);
                    }
                    if let Some(window) = &self.app.window {
                        window.request_redraw();
                    }
                    return;
                }

                if self.handle_keyboard_shortcuts(&event, event_loop) {
                    return;
                }

                // mermaid Tab pan
                if self.app.is_active_mermaid() {
                    if let Some(key) = map_widget_key(&event.logical_key) {
                        if matches!(
                            key,
                            WidgetKey::ArrowLeft
                                | WidgetKey::ArrowRight
                                | WidgetKey::ArrowUp
                                | WidgetKey::ArrowDown
                                | WidgetKey::PageUp
                                | WidgetKey::PageDown
                                | WidgetKey::Home
                        ) {
                            let sw = self.app.window_size.width as f32;
                            let area_h = (self.app.window_size.height as f32
                                - TAB_BAR_HEIGHT)
                                .max(0.0);
                            let mut changed = false;
                            if let Some(tid) = self
                                .app
                                .tab_bar
                                .tabs
                                .get(self.app.active)
                                .map(|t| t.id)
                            {
                                if let Some(mt) = self
                                    .app
                                    .mermaid_tabs
                                    .iter_mut()
                                    .find(|t| t.tab_id == tid)
                                {
                                    changed = mt.view.on_key(key, sw, area_h);
                                }
                            }
                            if changed {
                                if let Some(window) = &self.app.window {
                                    window.request_redraw();
                                }
                                return;
                            }
                        }
                    }
                }

                // ft tab 键盘
                if matches!(self.app.overlay, Overlay::Hidden) && self.app.is_active_ft() {
                    if primary_mod(self.app.modifiers) {
                        if let Key::Character(ref c) = event.logical_key {
                            if c.as_str().eq_ignore_ascii_case("l") {
                                if let Some(ft) = self.app.active_ft_tab_mut() {
                                    let tab_id = ft.tab_id;
                                    let is_remote =
                                        matches!(ft.state.focus, tether_ui::FocusPane::Remote);
                                    self.open_sftp_path_picker(tab_id, is_remote);
                                    if let Some(window) = &self.app.window {
                                        window.request_redraw();
                                    }
                                    return;
                                }
                            }
                        }
                    }
                    let widget_key = map_widget_key(&event.logical_key);
                    let action = match &mut self.app.active_ft_tab_mut() {
                        Some(ft) => match widget_key {
                            Some(key) => ft.state.handle_key(key),
                            None => FileTransferAction::None,
                        },
                        None => FileTransferAction::None,
                    };
                    self.execute_file_transfer_action(action);
                    if let Some(window) = &self.app.window {
                        window.request_redraw();
                    }
                    return;
                }

                // Reset scroll
                let mut scroll_jumped = false;
                if let Some(entry) = self.app.active_session_entry_mut() {
                    if entry.session.grid.scroll_offset() > 0 {
                        entry.session.grid.scroll_down(usize::MAX);
                        scroll_jumped = true;
                    }
                }

                if let Some(bytes) = keymap::encode_key_input(&event, self.app.modifiers) {
                    if !bytes.is_empty() {
                        if let Some(entry) = self.app.active_session_entry() {
                            let _ = entry.session.input_tx.try_send(InputEvent::Data(bytes));
                        }
                        // line buffer tracking
                        if matches!(self.app.overlay, Overlay::Hidden) {
                            let mermaid_triggered = {
                                let modifiers = self.app.modifiers;
                                if let Some(entry) = self.app.active_session_entry_mut() {
                                    if let Some(bytes_log) =
                                        keymap::encode_key_input(&event, modifiers)
                                    {
                                        if bytes_log == b"\r" {
                                            Self::update_input_line_buffer(
                                                &mut entry.input_line_buffer,
                                                &bytes_log,
                                                &event,
                                            );
                                            let buf = entry.input_line_buffer.trim().to_string();
                                            entry.input_line_buffer.clear();
                                            if buf == "mermaid" {
                                                let _ = entry.session.input_tx.try_send(
                                                    InputEvent::Data(b"\r\x1b[2K".to_vec()),
                                                );
                                                true
                                            } else {
                                                false
                                            }
                                        } else {
                                            Self::update_input_line_buffer(
                                                &mut entry.input_line_buffer,
                                                &bytes_log,
                                                &event,
                                            );
                                            false
                                        }
                                    } else {
                                        false
                                    }
                                } else {
                                    false
                                }
                            };
                            if mermaid_triggered {
                                self.open_mermaid_inline_editor();
                                if let Some(window) = &self.app.window {
                                    window.request_redraw();
                                }
                                return;
                            }
                        }
                    }
                }
                if scroll_jumped {
                    if let Some(window) = &self.app.window {
                        window.request_redraw();
                    }
                }
            }
            WindowEvent::Resized(size) => {
                self.app.window_size = size;
                if let Some(renderer) = &mut self.app.renderer {
                    renderer.resize(size.width, size.height);
                }
                self.sync_all_session_sizes();
                let area_w = size.width as f32;
                let area_h =
                    (size.height as f32 - TAB_BAR_HEIGHT - STATUS_BAR_HEIGHT).max(0.0);
                for ft in self.app.ft_tabs.iter_mut() {
                    ft.state.relayout_for_area(area_w, area_h);
                }
                if let Some(window) = &self.app.window {
                    window.request_redraw();
                }
            }
            WindowEvent::RedrawRequested => {
                let frame_started = std::time::Instant::now();
                self.drain_pending();
                let mut pending_osc_previews = Vec::new();
                for entry in &mut self.app.sessions {
                    while let Ok(event) = entry.events_rx.try_recv() {
                        match event {
                            tether_core::terminal::driver::TerminalEvent::Response(bytes) => {
                                let _ = entry
                                    .session
                                    .input_tx
                                    .try_send(InputEvent::Data(bytes));
                            }
                            tether_core::terminal::driver::TerminalEvent::TitleChanged(title) => {
                                if let Some(tab) = self
                                    .app
                                    .tab_bar
                                    .tabs
                                    .iter_mut()
                                    .find(|t| t.id == entry.tab_id)
                                {
                                    tab.title = title;
                                }
                            }
                            tether_core::terminal::driver::TerminalEvent::Closed => {}
                            _ => {}
                        }
                    }
                    // OSC 52 远程/TUI 剪贴板写入
                    if let Some(text) = entry.session.grid.take_clipboard() {
                        if let Ok(mut clipboard) = arboard::Clipboard::new() {
                            let len = text.len();
                            if clipboard.set_text(text).is_ok() {
                                tracing::info!("OSC 52 copied to clipboard ({} bytes)", len);
                            }
                        }
                    }
                    // OSC 777;tether-view 命令行触发的高清渲染 Tab 请求
                    pending_osc_previews.extend(entry.session.grid.take_previews());
                }
                for req in pending_osc_previews {
                    match req {
                        tether_core::terminal::grid::PreviewRequest::Path(p) => {
                            tracing::info!("OSC 777 tether-view path (split preview): {}", p);
                            self.open_preview_pane_file(std::path::PathBuf::from(p));
                        }
                        tether_core::terminal::grid::PreviewRequest::Inline {
                            title,
                            content,
                            is_bare_mermaid,
                        } => {
                            tracing::info!(
                                "OSC 777 tether-view inline (split preview): {} ({} bytes)",
                                title,
                                content.len()
                            );
                            self.open_preview_pane_inline(title, content, is_bare_mermaid);
                        }
                    }
                }
                let busy_label = self.active_busy_label();
                if let Some(renderer) = &mut self.app.renderer {
                    let active_tab_id = self.app.tab_bar.tabs.get(self.app.active).map(|t| t.id);
                    let is_ft_tab = self.app.tab_bar.tabs.get(self.app.active).map_or(false, |t| {
                        matches!(t.kind, TabKind::FileTransfer(_))
                    });
                    let is_mermaid_tab = self
                        .app
                        .tab_bar
                        .tabs
                        .get(self.app.active)
                        .map_or(false, |t| matches!(t.kind, TabKind::MermaidDiagram));
                    let grid = if is_ft_tab || is_mermaid_tab {
                        None
                    } else {
                        active_tab_id
                            .and_then(|id| {
                                self.app.sessions.iter().find(|e| e.tab_id == id)
                            })
                            .map(|e| &*e.session.grid)
                    };
                    let active_ft: Option<&FileTransferState> = if is_ft_tab {
                        active_tab_id
                            .and_then(|id| self.app.ft_tabs.iter().find(|t| t.tab_id == id))
                            .map(|t| &t.state)
                    } else {
                        None
                    };
                    let active_mermaid: Option<&MermaidView> = if is_mermaid_tab {
                        active_tab_id
                            .and_then(|id| self.app.mermaid_tabs.iter().find(|t| t.tab_id == id))
                            .map(|t| &t.view)
                    } else {
                        None
                    };
                    let context_menu_frame = if self.app.context_menu.is_visible() {
                        Some(self.app.context_menu.render(&self.app.theme))
                    } else {
                        None
                    };
                    let sel = self.app.selection.clone();
                    let (cw, ch) = renderer.cell_size();
                    let term_h = (self.app.window_size.height as f32
                        - TAB_BAR_HEIGHT
                        - STATUS_BAR_HEIGHT)
                        .max(1.0);
                    let avail_w = if !is_ft_tab && !is_mermaid_tab {
                        match self.app.preview_pane.as_ref() {
                            Some(pane) => {
                                let sw = self.app.window_size.width as f32;
                                let min_term_w = 220.0_f32.min(sw * 0.45);
                                let panel_w =
                                    (sw * pane.ratio).clamp(240.0, (sw - min_term_w).max(240.0));
                                (sw - panel_w - PREVIEW_DIVIDER_W).max(min_term_w)
                            }
                            None => self.app.window_size.width as f32,
                        }
                    } else {
                        self.app.window_size.width as f32
                    };
                    let term_size = Size {
                        cols: ((avail_w / cw).floor() as u16).max(1),
                        rows: ((term_h / ch).floor() as u16).max(1),
                    };
                    let status_info = {
                        let active_entry = active_tab_id
                            .and_then(|id| self.app.sessions.iter().find(|e| e.tab_id == id));
                        let (label, target, dot_color) = if is_ft_tab {
                            (
                                "SFTP".to_string(),
                                active_ft.map(|f| f.title.clone()).unwrap_or_default(),
                                Color([0.96, 0.72, 0.24, 1.0]),
                            )
                        } else if is_mermaid_tab {
                            (
                                "DIAGRAM".to_string(),
                                "Mermaid".to_string(),
                                Color([0.72, 0.56, 0.98, 1.0]),
                            )
                        } else if let Some(entry) = active_entry {
                            if entry.session.is_ssh() {
                                let tgt = format!(
                                    "{}@{}",
                                    entry.session.ssh_user().unwrap_or("user"),
                                    entry.session.ssh_host().unwrap_or("host")
                                );
                                ("SSH".to_string(), tgt, Color([0.28, 0.84, 0.62, 1.0]))
                            } else {
                                let tgt = self
                                    .app
                                    .tab_bar
                                    .tabs
                                    .get(self.app.active)
                                    .map(|t| t.title.clone())
                                    .unwrap_or_default();
                                ("LOCAL".to_string(), tgt, self.app.theme.tab_highlight)
                            }
                        } else {
                            ("IDLE".to_string(), String::new(), self.app.theme.section_label)
                        };
                        let font_summary = format!(
                            "{} {:.0}px",
                            self.app.config.appearance.ascii_font,
                            self.app.config.appearance.font_size
                        );
                        frame_builder::StatusBarInfo {
                            label,
                            target,
                            dot_color,
                            cols: term_size.cols,
                            rows: term_size.rows,
                            theme: self.app.config.appearance.theme.clone(),
                            font_summary,
                        }
                    };
                    let mut frame = frame_builder::build_frame(
                        &self.app.tab_bar,
                        &self.app.theme,
                        &self.app.overlay,
                        self.app.window_size.width,
                        self.app.window_size.height,
                        self.app.config.appearance.font_size,
                        grid,
                        active_ft,
                        active_mermaid,
                        sel.as_ref(),
                        self.app.config.appearance.opacity,
                        &self.app.config.appearance.backdrop,
                        self.app.context_menu.is_visible(),
                        context_menu_frame,
                        self.app.hover_tab,
                        self.app.hover_btn,
                        Some(&status_info),
                    );
                    if self.app.ime_preedit && !self.app.ime_preedit_text.is_empty() {
                        if let Some(g) = grid {
                            if matches!(self.app.overlay, Overlay::Hidden) {
                                let (cx, cy) = g.cursor();
                                let (cw, ch) = renderer.cell_size();
                                let px = cx as f32 * cw;
                                let py = TAB_BAR_HEIGHT + cy as f32 * ch;
                                let preedit_span = TextSpan {
                                    text: self.app.ime_preedit_text.clone(),
                                    x: px,
                                    y: py,
                                    color: Color::WHITE,
                                    bold: false,
                                    max_width: None,
                                };
                                frame.overlay_texts.push(preedit_span);
                                let preedit_w =
                                    self.app.ime_preedit_text.chars().count() as f32 * cw;
                                frame.overlay_quads.push(Quad::rect(
                                    px,
                                    py + ch - 2.0,
                                    preedit_w,
                                    2.0,
                                    Color([0.5, 0.5, 0.8, 0.8]),
                                ));
                            }
                        }
                    }
                    if !is_ft_tab && !is_mermaid_tab {
                        if let Some(ref tree) = self.app.pane_tree {
                            let bounds = tether_ui::Rect::new(
                                0.0,
                                TAB_BAR_HEIGHT,
                                self.app.window_size.width as f32,
                                (self.app.window_size.height as f32
                                    - TAB_BAR_HEIGHT
                                    - STATUS_BAR_HEIGHT)
                                    .max(1.0),
                            );
                            let (layouts, dividers) = tree.layout(bounds);
                            let focused_id = tree.focused();
                            let mut pane_frames = Vec::with_capacity(layouts.len());
                            for lay in layouts {
                                if let Some(entry) =
                                    self.app.sessions.iter().find(|e| e.tab_id == lay.id)
                                {
                                    let is_focused = lay.id == focused_id;
                                    pane_frames.push(crate::renderer::PaneFrame {
                                        pane_id: lay.id as u64,
                                        grid: &*entry.session.grid,
                                        x: lay.rect.x,
                                        y: lay.rect.y,
                                        w: lay.rect.w,
                                        h: lay.rect.h,
                                        is_focused,
                                        selection: if is_focused {
                                            sel.as_ref().map(|s| s.normalized())
                                        } else {
                                            None
                                        },
                                        search_highlights: if is_focused {
                                            frame.search_highlights.clone()
                                        } else {
                                            Vec::new()
                                        },
                                    });
                                }
                            }
                            frame.panes = pane_frames;
                            frame.pane_dividers = dividers
                                .into_iter()
                                .map(|d| Quad::rect(
                                    d.rect.x,
                                    d.rect.y,
                                    d.rect.w,
                                    d.rect.h,
                                    self.app.theme.dialog_border,
                                ))
                                .collect();
                        }
                    }
                    // 右侧分屏 Markdown / Mermaid 实时预览面板绘制
                    if !is_ft_tab
                        && !is_mermaid_tab
                        && matches!(
                            self.app.overlay,
                            Overlay::Hidden | Overlay::Toast { .. } | Overlay::Search(_)
                        )
                    {
                        if let Some(pane) = self.app.preview_pane.as_ref() {
                            let sw = self.app.window_size.width as f32;
                            let top = TAB_BAR_HEIGHT;
                            let ph = (self.app.window_size.height as f32
                                - TAB_BAR_HEIGHT
                                - STATUS_BAR_HEIGHT)
                                .max(1.0);
                            let min_term_w = 220.0_f32.min(sw * 0.45);
                            let panel_w =
                                (sw * pane.ratio).clamp(240.0, (sw - min_term_w).max(240.0));
                            let divider_x = (sw - panel_w - PREVIEW_DIVIDER_W).max(min_term_w);
                            let panel_rect = tether_ui::Rect::new(
                                divider_x + PREVIEW_DIVIDER_W,
                                top,
                                (sw - divider_x - PREVIEW_DIVIDER_W).max(1.0),
                                ph,
                            );
                            {
                                let theme = &self.app.theme;
                                let fs = self.app.config.appearance.font_size;
                                // 分割线 + 中央拖拽抓手胶囊（提示可左右拖动调整比例）
                                frame.overlay_quads.push(Quad::rect(
                                    divider_x,
                                    panel_rect.y,
                                    PREVIEW_DIVIDER_W,
                                    panel_rect.h,
                                    if pane.dragging_divider {
                                        theme.tab_highlight
                                    } else {
                                        theme.dialog_border
                                    },
                                ));
                                let grip_h = 36.0_f32.min(panel_rect.h * 0.3);
                                frame.overlay_quads.push(Quad::rounded(
                                    divider_x + 1.0,
                                    panel_rect.y + (panel_rect.h - grip_h) * 0.5,
                                    2.0,
                                    grip_h,
                                    if pane.dragging_divider {
                                        theme.dialog_title
                                    } else {
                                        theme.section_label.with_alpha(0.75)
                                    },
                                    1.0,
                                ));
                                // 预览头部工具栏
                                frame.overlay_quads.push(Quad::rect(
                                    panel_rect.x,
                                    panel_rect.y,
                                    panel_rect.w,
                                    PREVIEW_HEADER_H,
                                    theme.tab_bg,
                                ));
                                frame.overlay_quads.push(Quad::rect(
                                    panel_rect.x,
                                    panel_rect.y + PREVIEW_HEADER_H - 1.0,
                                    panel_rect.w,
                                    1.0,
                                    theme.divider,
                                ));
                                frame.overlay_quads.push(Quad::rounded(
                                    panel_rect.x + 10.0,
                                    panel_rect.y + 11.0,
                                    8.0,
                                    8.0,
                                    theme.tab_highlight,
                                    4.0,
                                ));
                                let (fit_rect, popout_rect, close_rect) =
                                    Self::preview_header_rects(panel_rect);
                                let title_max_w = (fit_rect.x - panel_rect.x - 28.0).max(40.0);
                                let short_title = frame_builder::format_tab_title(
                                    &pane.title,
                                    title_max_w,
                                    fs,
                                );
                                frame.overlay_texts.push(TextSpan {
                                    text: short_title,
                                    x: panel_rect.x + 24.0,
                                    y: panel_rect.y + ((PREVIEW_HEADER_H - fs * 1.15) * 0.5).max(2.0),
                                    color: theme.dialog_title,
                                    bold: true,
                                    max_width: None,
                                });
                                // "Fit" 适应宽度缩放按钮（激活态蓝色高亮描边）
                                let fit_hover = pane.hover_btn == Some(PreviewBtn::Fit);
                                let fit_bg = if pane.view.fit_width {
                                    theme.tab_highlight.with_alpha(0.24)
                                } else if fit_hover {
                                    theme.btn_secondary_hover
                                } else {
                                    theme.btn_secondary
                                };
                                let fit_border = if pane.view.fit_width {
                                    theme.tab_highlight
                                } else {
                                    theme.divider
                                };
                                frame.overlay_quads.push(Quad::panel(
                                    fit_rect.x,
                                    fit_rect.y,
                                    fit_rect.w,
                                    fit_rect.h,
                                    fit_bg,
                                    5.0,
                                    1.0,
                                    fit_border,
                                ));
                                let fit_lbl_w = 3.0 * fs * 0.52;
                                frame.overlay_texts.push(TextSpan {
                                    text: "Fit".to_string(),
                                    x: fit_rect.x + (fit_rect.w - fit_lbl_w) * 0.5,
                                    y: fit_rect.y + ((fit_rect.h - fs * 1.1) * 0.5).max(0.0),
                                    color: if pane.view.fit_width {
                                        theme.tab_highlight
                                    } else {
                                        theme.tab_text_active
                                    },
                                    bold: pane.view.fit_width,
                                    max_width: None,
                                });
                                // "Tab" 弹出按钮（水平 + 垂直居中，带 hover 反馈）
                                let tab_hover = pane.hover_btn == Some(PreviewBtn::Tab);
                                frame.overlay_quads.push(Quad::panel(
                                    popout_rect.x,
                                    popout_rect.y,
                                    popout_rect.w,
                                    popout_rect.h,
                                    if tab_hover {
                                        theme.btn_secondary_hover
                                    } else {
                                        theme.btn_secondary
                                    },
                                    5.0,
                                    1.0,
                                    if tab_hover {
                                        theme.tab_highlight.with_alpha(0.75)
                                    } else {
                                        theme.divider
                                    },
                                ));
                                let tab_lbl_w = 3.0 * fs * 0.56;
                                frame.overlay_texts.push(TextSpan {
                                    text: "Tab".to_string(),
                                    x: popout_rect.x + (popout_rect.w - tab_lbl_w) * 0.5,
                                    y: popout_rect.y + ((popout_rect.h - fs * 1.1) * 0.5).max(0.0),
                                    color: theme.tab_text_active,
                                    bold: false,
                                    max_width: None,
                                });
                                // "×" 关闭按钮（悬停淡红高亮）
                                let close_hover = pane.hover_btn == Some(PreviewBtn::Close);
                                frame.overlay_quads.push(Quad::panel(
                                    close_rect.x,
                                    close_rect.y,
                                    close_rect.w,
                                    close_rect.h,
                                    if close_hover {
                                        Color([0.92, 0.28, 0.34, 0.38])
                                    } else {
                                        theme.btn_secondary
                                    },
                                    5.0,
                                    1.0,
                                    if close_hover {
                                        Color([0.96, 0.36, 0.42, 0.85])
                                    } else {
                                        theme.divider
                                    },
                                ));
                                let cx = close_rect.x + close_rect.w * 0.5;
                                let cy = close_rect.y + close_rect.h * 0.5;
                                for step in -3..=3 {
                                    let d = step as f32 * 1.1;
                                    frame.overlay_quads.push(Quad::rect(
                                        cx + d - 0.75,
                                        cy + d - 0.75,
                                        1.5,
                                        1.5,
                                        theme.tab_text_active,
                                    ));
                                    frame.overlay_quads.push(Quad::rect(
                                        cx + d - 0.75,
                                        cy - d - 0.75,
                                        1.5,
                                        1.5,
                                        theme.tab_text_active,
                                    ));
                                }
                                // 渲染 Markdown / Mermaid 正文区域（若有 AI 命令提案或内嵌输入框则在底部预留高度）
                                let is_ai_pane = pane.title.starts_with("AI ");
                                let has_cmd = pane.proposed_cmd.is_some();
                                let ai_input_reserve = if is_ai_pane { 44.0 } else { 0.0 };
                                let cmd_reserve = if has_cmd { 74.0 } else { 0.0 };
                                let content_rect = tether_ui::Rect::new(
                                    panel_rect.x,
                                    panel_rect.y + PREVIEW_HEADER_H,
                                    panel_rect.w,
                                    (panel_rect.h - PREVIEW_HEADER_H - cmd_reserve - ai_input_reserve).max(1.0),
                                );
                                let (pq, pt) = tether_ui::render_mermaid(
                                    &pane.view,
                                    theme,
                                    content_rect,
                                    fs,
                                );
                                frame.overlay_quads.extend(pq);
                                frame.overlay_texts.extend(pt.into_iter().map(|t| TextSpan {
                                    text: t.text,
                                    x: t.x,
                                    y: t.y,
                                    color: t.color,
                                    bold: t.bold,
                                    max_width: t.max_width,
                                }));
                                // 底部 AI Agent 命令提案操作条（Run / Insert / Analyze / Dismiss）
                                if let Some((ref cmd_str, is_dangerous)) = pane.proposed_cmd {
                                    let (bar, run_r, ins_r, ana_r, dis_r) =
                                        Self::preview_cmd_bar_rects(panel_rect, is_ai_pane);
                                    let danger_col = Color([0.96, 0.36, 0.42, 1.0]);
                                    let accent = if is_dangerous {
                                        danger_col
                                    } else {
                                        theme.tab_highlight
                                    };
                                    frame.overlay_quads.push(Quad::rect(
                                        bar.x,
                                        bar.y,
                                        bar.w,
                                        bar.h,
                                        theme.tab_bg,
                                    ));
                                    frame.overlay_quads.push(Quad::rect(
                                        bar.x,
                                        bar.y,
                                        bar.w,
                                        1.5,
                                        accent.with_alpha(0.85),
                                    ));
                                    let badge = if is_dangerous {
                                        "! DANGEROUS CMD"
                                    } else {
                                        "AGENT COMMAND"
                                    };
                                    // 按实际粗体字宽留足内边距与右间距，避免与命令文本重叠
                                    let badge_w = badge.len() as f32 * (fs * 0.60).max(9.6) + 18.0;
                                    frame.overlay_quads.push(Quad::rounded(
                                        bar.x + 12.0,
                                        bar.y + 9.0,
                                        badge_w,
                                        22.0,
                                        accent.with_alpha(0.20),
                                        5.0,
                                    ));
                                    frame.overlay_texts.push(TextSpan {
                                        text: badge.to_string(),
                                        x: bar.x + 21.0,
                                        y: bar.y + 9.0,
                                        color: accent,
                                        bold: true,
                                        max_width: None,
                                    });
                                    let cmd_x = bar.x + 12.0 + badge_w + 10.0;
                                    let cmd_max_w = (bar.x + bar.w - cmd_x - 12.0).max(40.0);
                                    let short_cmd = frame_builder::format_tab_title(
                                        cmd_str,
                                        cmd_max_w,
                                        fs,
                                    );
                                    frame.overlay_texts.push(TextSpan {
                                        text: short_cmd,
                                        x: cmd_x,
                                        y: bar.y + 10.0,
                                        color: theme.dialog_title,
                                        bold: false,
                                        max_width: None,
                                    });
                                    for (r, lbl, kind, bg, border, fg) in [
                                        (
                                            run_r,
                                            "Run",
                                            CmdBarBtn::Run,
                                            if is_dangerous { danger_col } else { theme.btn_primary },
                                            accent,
                                            Color::WHITE,
                                        ),
                                        (
                                            ins_r,
                                            "Insert",
                                            CmdBarBtn::Insert,
                                            theme.btn_secondary,
                                            theme.divider,
                                            theme.tab_text_active,
                                        ),
                                        (
                                            ana_r,
                                            "Analyze",
                                            CmdBarBtn::Analyze,
                                            theme.btn_secondary,
                                            theme.divider,
                                            theme.tab_text_active,
                                        ),
                                    ] {
                                        let hovered = pane.hover_cmd_btn == Some(kind);
                                        frame.overlay_quads.push(Quad::panel(
                                            r.x,
                                            r.y,
                                            r.w,
                                            r.h,
                                            if hovered && kind == CmdBarBtn::Run {
                                                if is_dangerous {
                                                    Color([1.0, 0.44, 0.50, 1.0])
                                                } else {
                                                    theme.btn_primary_hover
                                                }
                                            } else if hovered {
                                                theme.btn_secondary_hover
                                            } else {
                                                bg
                                            },
                                            6.0,
                                            1.0,
                                            if hovered { accent } else { border },
                                        ));
                                        let lw = lbl.len() as f32 * fs * 0.52;
                                        frame.overlay_texts.push(TextSpan {
                                            text: lbl.to_string(),
                                            x: r.x + (r.w - lw) * 0.5,
                                            y: r.y + ((r.h - fs * 1.1) * 0.5).max(0.0),
                                            color: fg,
                                            bold: kind == CmdBarBtn::Run,
                                            max_width: None,
                                        });
                                    }
                                    let dhov = pane.hover_cmd_btn == Some(CmdBarBtn::Dismiss);
                                    frame.overlay_quads.push(Quad::panel(
                                        dis_r.x,
                                        dis_r.y,
                                        dis_r.w,
                                        dis_r.h,
                                        if dhov {
                                            danger_col.with_alpha(0.32)
                                        } else {
                                            theme.btn_secondary
                                        },
                                        5.0,
                                        1.0,
                                        if dhov { danger_col } else { theme.divider },
                                    ));
                                    let dx = dis_r.x + dis_r.w * 0.5;
                                    let dy = dis_r.y + dis_r.h * 0.5;
                                    for step in -3..=3 {
                                        let d = step as f32 * 1.1;
                                        frame.overlay_quads.push(Quad::rect(dx + d - 0.75, dy + d - 0.75, 1.5, 1.5, theme.tab_text_active));
                                        frame.overlay_quads.push(Quad::rect(dx + d - 0.75, dy - d - 0.75, 1.5, 1.5, theme.tab_text_active));
                                    }
                                }
                                // 底部内嵌 AI Agent 追问输入栏（自动携带终端上下文）
                                if is_ai_pane {
                                    let (abar, input_r, send_r) =
                                        Self::preview_ai_input_rects(panel_rect);
                                    frame.overlay_quads.push(Quad::rect(
                                        abar.x,
                                        abar.y,
                                        abar.w,
                                        abar.h,
                                        theme.tab_bg,
                                    ));
                                    frame.overlay_quads.push(Quad::rect(
                                        abar.x,
                                        abar.y,
                                        abar.w,
                                        1.0,
                                        theme.divider,
                                    ));
                                    let mut inp = self.app.ai_panel_input.clone();
                                    inp.rect = input_r;
                                    inp.focused = self.app.ai_panel_input_focused;
                                    let ifr = inp.render(theme, fs);
                                    frame.overlay_quads.extend(ifr.quads);
                                    frame.overlay_texts.extend(ifr.texts.into_iter().map(|t| {
                                        TextSpan {
                                            text: t.text,
                                            x: t.x,
                                            y: t.y,
                                            color: t.color,
                                            bold: t.bold,
                                            max_width: t.max_width,
                                        }
                                    }));
                                    frame.overlay_quads.push(Quad::panel(
                                        send_r.x,
                                        send_r.y,
                                        send_r.w,
                                        send_r.h,
                                        theme.btn_primary,
                                        6.0,
                                        1.0,
                                        theme.btn_primary,
                                    ));
                                    let send_lbl = "Send";
                                    let slw = send_lbl.len() as f32 * fs * 0.56;
                                    frame.overlay_texts.push(TextSpan {
                                        text: send_lbl.to_string(),
                                        x: send_r.x + (send_r.w - slw) * 0.5,
                                        y: send_r.y + ((send_r.h - fs * 1.1) * 0.5).max(0.0),
                                        color: Color::WHITE,
                                        bold: true,
                                        max_width: None,
                                    });
                                }
                            }
                        }
                    }
                    // 终端右侧极简胶囊滚动条 + 「↓ Bottom」回底徽章
                    if !is_ft_tab
                        && !is_mermaid_tab
                        && self.app.pane_tree.is_none()
                        && matches!(
                            self.app.overlay,
                            Overlay::Hidden | Overlay::Toast { .. } | Overlay::Search(_)
                        )
                    {
                        if let Some(entry) = self.app.sessions.iter().find(|e| {
                            Some(e.tab_id)
                                == self.app.tab_bar.tabs.get(self.app.active).map(|t| t.id)
                        }) {
                            let grid = &entry.session.grid;
                            let sb_len = grid.scrollback_len();
                            if !grid.alt_screen() && sb_len > 0 {
                                let offset = grid.scroll_offset();
                                let vis_rows = term_size.rows as usize;
                                let right_x = match self.app.preview_pane.as_ref() {
                                    Some(pane) => {
                                        let sw = self.app.window_size.width as f32;
                                        let min_term_w = 220.0_f32.min(sw * 0.45);
                                        let panel_w = (sw * pane.ratio)
                                            .clamp(240.0, (sw - min_term_w).max(240.0));
                                        (sw - panel_w - PREVIEW_DIVIDER_W).max(min_term_w)
                                    }
                                    None => self.app.window_size.width as f32,
                                };
                                let track_y = TAB_BAR_HEIGHT + 6.0;
                                let track_h = (self.app.window_size.height as f32
                                    - TAB_BAR_HEIGHT
                                    - STATUS_BAR_HEIGHT
                                    - 12.0)
                                    .max(24.0);
                                let total = sb_len + vis_rows.max(1);
                                let ratio = (vis_rows as f32 / total as f32).clamp(0.06, 1.0);
                                let thumb_h = (track_h * ratio).max(26.0);
                                let progress = 1.0 - (offset as f32 / sb_len as f32).clamp(0.0, 1.0);
                                let thumb_y = track_y + (track_h - thumb_h) * progress;
                                frame.overlay_quads.push(Quad::rounded(
                                    right_x - 9.0,
                                    track_y,
                                    5.0,
                                    track_h,
                                    self.app.theme.divider.with_alpha(0.22),
                                    2.5,
                                ));
                                frame.overlay_quads.push(Quad::rounded(
                                    right_x - 9.0,
                                    thumb_y,
                                    5.0,
                                    thumb_h,
                                    if offset > 0 || self.app.term_scrollbar_dragging {
                                        self.app.theme.tab_highlight.with_alpha(0.90)
                                    } else {
                                        self.app.theme.section_label.with_alpha(0.42)
                                    },
                                    2.5,
                                ));
                                if offset > 0 {
                                    let bw = 104.0;
                                    let bh = 26.0;
                                    let bx = (right_x - bw - 18.0).max(12.0);
                                    let by = self.app.window_size.height as f32
                                        - STATUS_BAR_HEIGHT
                                        - bh
                                        - 12.0;
                                    let fs = self.app.config.appearance.font_size;
                                    frame.overlay_quads.push(Quad::shadow(
                                        bx,
                                        by + 3.0,
                                        bw,
                                        bh,
                                        Color([0.0, 0.0, 0.0, 0.45]),
                                        13.0,
                                        10.0,
                                    ));
                                    frame.overlay_quads.push(Quad::panel(
                                        bx,
                                        by,
                                        bw,
                                        bh,
                                        self.app.theme.dialog_bg.with_alpha(0.95),
                                        13.0,
                                        1.0,
                                        self.app.theme.tab_highlight,
                                    ));
                                    frame.overlay_texts.push(TextSpan {
                                        text: "↓ Bottom".to_string(),
                                        x: bx + 14.0,
                                        y: by + ((bh - fs * 1.1) * 0.5).max(0.0),
                                        color: self.app.theme.tab_highlight,
                                        bold: true,
                                        max_width: None,
                                    });
                                }
                            }
                        }
                    }
                    // 无边框标题栏右上角窗口控制三键（最小化 / 最大化 / 关闭）
                    #[cfg(not(target_os = "macos"))]
                    {
                        let sw = self.app.window_size.width as f32;
                        let start_x = sw - WIN_CONTROLS_W;
                        let is_max = self
                            .app
                            .window
                            .as_ref()
                            .map(|w| w.is_maximized())
                            .unwrap_or(false);
                        let win_bg_a = frame_builder::window_bg_opacity(
                            self.app.config.appearance.opacity,
                            &self.app.config.appearance.backdrop,
                            self.app.theme.default_bg,
                        );
                        frame.tab_quads.push(Quad::rect(
                            start_x,
                            0.0,
                            WIN_CONTROLS_W,
                            TAB_BAR_HEIGHT - 1.0,
                            self.app.theme.tab_bg.with_alpha(win_bg_a),
                        ));
                        frame.tab_quads.push(Quad::rect(
                            start_x,
                            10.0,
                            1.0,
                            TAB_BAR_HEIGHT - 21.0,
                            self.app.theme.tab_divider,
                        ));
                        for (idx, btn) in [WinBtn::Minimize, WinBtn::Maximize, WinBtn::Close]
                            .into_iter()
                            .enumerate()
                        {
                            let bx = start_x + idx as f32 * WIN_BTN_W;
                            let hovered = self.app.hover_win_btn == Some(btn);
                            if hovered {
                                let hb = if btn == WinBtn::Close {
                                    Color([0.91, 0.09, 0.16, 0.92])
                                } else {
                                    self.app.theme.tab_hover
                                };
                                frame.tab_quads.push(Quad::rect(
                                    bx,
                                    0.0,
                                    WIN_BTN_W,
                                    TAB_BAR_HEIGHT - 1.0,
                                    hb,
                                ));
                            }
                            let ic = if hovered && btn == WinBtn::Close {
                                Color::WHITE
                            } else {
                                self.app.theme.tab_text_active
                            };
                            let cx = (bx + WIN_BTN_W * 0.5).round();
                            let cy = ((TAB_BAR_HEIGHT - 1.0) * 0.5).round();
                            match btn {
                                WinBtn::Minimize => {
                                    frame.tab_quads.push(Quad::rect(cx - 5.0, cy, 10.0, 1.5, ic));
                                }
                                WinBtn::Maximize => {
                                    if is_max {
                                        frame.tab_quads.push(Quad::panel(
                                            cx - 3.0,
                                            cy - 6.0,
                                            9.0,
                                            9.0,
                                            Color::TRANSPARENT,
                                            0.0,
                                            1.2,
                                            ic,
                                        ));
                                        frame.tab_quads.push(Quad::panel(
                                            cx - 6.0,
                                            cy - 3.0,
                                            9.0,
                                            9.0,
                                            self.app.theme.tab_bg.with_alpha(win_bg_a),
                                            0.0,
                                            1.2,
                                            ic,
                                        ));
                                    } else {
                                        frame.tab_quads.push(Quad::panel(
                                            cx - 5.0,
                                            cy - 5.0,
                                            10.0,
                                            10.0,
                                            Color::TRANSPARENT,
                                            0.0,
                                            1.3,
                                            ic,
                                        ));
                                    }
                                }
                                WinBtn::Close => {
                                    for step in -4..=4 {
                                        let d = step as f32 * 1.1;
                                        frame.tab_quads.push(Quad::rect(
                                            cx + d - 0.75,
                                            cy + d - 0.75,
                                            1.5,
                                            1.5,
                                            ic,
                                        ));
                                        frame.tab_quads.push(Quad::rect(
                                            cx + d - 0.75,
                                            cy - d - 0.75,
                                            1.5,
                                            1.5,
                                            ic,
                                        ));
                                    }
                                }
                            }
                        }
                    }
                    // Tab 拖拽重排时的目标插入指示线
                    if let (Some((from_idx, _)), Some(to_idx)) =
                        (self.app.tab_dragging, self.app.tab_drag_target)
                    {
                        let sw = self.app.window_size.width as f32;
                        let layouts = self.app.tab_bar.layout(sw);
                        if let Some(lay) = layouts.get(to_idx) {
                            let line_x = if to_idx > from_idx {
                                (lay.x + lay.w - 1.5).max(0.0)
                            } else {
                                lay.x
                            };
                            frame.tab_quads.push(Quad::rounded(
                                line_x,
                                4.0,
                                3.0,
                                TAB_BAR_HEIGHT - 8.0,
                                self.app.theme.tab_highlight,
                                1.5,
                            ));
                        }
                    }
                    // GPU 着色器流光进度条动画（SSH 连接 / Settings Apply / AI 等待 / SFTP 拉取）
                    if busy_label.is_some() {
                        let sw = self.app.window_size.width;
                        let sh = self.app.window_size.height;
                        let elapsed = self.app.busy_started.elapsed().as_secs_f32();
                        let track_col = if self.app.theme.default_bg.luma() > 0.5 {
                            Color([0.0, 0.0, 0.0, 0.08])
                        } else {
                            Color([1.0, 1.0, 1.0, 0.08])
                        };
                        frame.busy_bar = Some(tether_render::BusyBarUniform::new(
                            0.0,
                            TAB_BAR_HEIGHT - 2.0,
                            sw as f32,
                            3.5,
                            sw,
                            sh,
                            elapsed,
                            self.app.theme.tab_highlight,
                            track_col,
                        ));
                        // 仅在 Applying settings 时显示不遮挡操作的小型右上角状态提示
                        if let Some(lbl) = busy_label {
                            if lbl == "Applying settings..." && matches!(self.app.overlay, Overlay::Hidden) {
                                let pw = 188.0;
                                let ph = 24.0;
                                let px = (sw as f32 - pw - 16.0).max(16.0);
                                let py = TAB_BAR_HEIGHT + 10.0;
                                frame.overlay_quads.push(Quad::panel(
                                    px,
                                    py,
                                    pw,
                                    ph,
                                    self.app.theme.dialog_bg.with_alpha(0.92),
                                    12.0,
                                    1.0,
                                    self.app.theme.tab_highlight.with_alpha(0.75),
                                ));
                                frame.overlay_texts.push(TextSpan {
                                    text: lbl.to_string(),
                                    x: px + 14.0,
                                    y: py + 3.0,
                                    color: self.app.theme.tab_highlight,
                                    bold: true,
                                    max_width: None,
                                });
                            }
                        }
                    }
                    let _ = renderer.render(frame);
                }
                if self.active_busy_label().is_some() {
                    event_loop.set_control_flow(winit::event_loop::ControlFlow::WaitUntil(
                        std::time::Instant::now() + std::time::Duration::from_millis(16),
                    ));
                    if let Some(window) = &self.app.window {
                        window.request_redraw();
                    }
                } else {
                    event_loop.set_control_flow(winit::event_loop::ControlFlow::Wait);
                }
                let frame_elapsed = frame_started.elapsed();
                let overlay_label = match self.app.overlay {
                    Overlay::Hidden => "hidden",
                    Overlay::SshDialog(_) => "ssh_dialog",
                    Overlay::SettingsPanel(_) => "settings",
                    Overlay::FilePicker(_) => "file_picker",
                    Overlay::Search(_) => "search",
                    Overlay::AiPrompt(_) => "ai_prompt",
                    Overlay::AiConfig(_) => "ai_config",
                    Overlay::MermaidPathPrompt(_) => "mermaid_prompt",
                    Overlay::MermaidInlineEditor(_) => "mermaid_inline",
                    Overlay::SftpPathPicker { .. } => "sftp_path_picker",
                    Overlay::SftpMkdirPrompt { .. } => "sftp_mkdir",
                    Overlay::SftpRenamePrompt { .. } => "sftp_rename",
                    Overlay::SftpDeleteConfirm { .. } => "sftp_delete",
                    Overlay::Toast { .. } => "toast",
                };
                let is_ft = {
                    let kind = self.app.tab_bar.tabs.get(self.app.active).map(|t| &t.kind);
                    matches!(kind, Some(TabKind::FileTransfer(_)))
                };
                let grid_dirty = self.app.sessions.iter().any(|e| e.session.grid.dirty());
                if frame_elapsed.as_millis() >= 16 {
                    tracing::warn!(
                        target: "tether.perf",
                        "slow frame: {}ms (dirty={}, overlay={}, active_ft={})",
                        frame_elapsed.as_millis(),
                        grid_dirty,
                        overlay_label,
                        is_ft,
                    );
                } else {
                    tracing::trace!(
                        target: "tether.perf",
                        "frame: {}μs (overlay={}, active_ft={})",
                        frame_elapsed.as_micros(),
                        overlay_label,
                        is_ft,
                    );
                }
                let active_tab_id = self.app.tab_bar.tabs.get(self.app.active).map(|t| t.id);
                if let Some(id) = active_tab_id {
                    if let Some(entry) =
                        self.app.sessions.iter_mut().find(|e| e.tab_id == id)
                    {
                        entry.session.grid.clear_dirty();
                    }
                }
                if let Overlay::Toast { shown_at, .. } = &self.app.overlay {
                    if shown_at.elapsed() >= std::time::Duration::from_secs(4) {
                        self.app.overlay = Overlay::Hidden;
                    }
                }
                let ft_active = matches!(
                    self.app.tab_bar.tabs.get(self.app.active).map(|t| &t.kind),
                    Some(TabKind::FileTransfer(_))
                );
                let active_grid_dirty = active_tab_id
                    .and_then(|id| self.app.sessions.iter().find(|e| e.tab_id == id))
                    .map_or(false, |e| e.session.grid.dirty());
                let active_transfer = ft_active
                    && self.app.file_transfer.snapshot().iter().any(|j| {
                        matches!(
                            j.status,
                            tether_core::transfer::TransferStatus::Running
                                | tether_core::transfer::TransferStatus::Pending
                        )
                    });
                let needs_redraw = active_grid_dirty || active_transfer;
                if let Overlay::Toast { shown_at, .. } = &self.app.overlay {
                    // 仅在 Toast 剩余时间内安排单次定时唤醒，绝不为静态弹窗 60fps 空转重绘
                    if self.active_busy_label().is_none() {
                        let remain = std::time::Duration::from_secs(4)
                            .saturating_sub(shown_at.elapsed());
                        event_loop.set_control_flow(winit::event_loop::ControlFlow::WaitUntil(
                            std::time::Instant::now() + remain,
                        ));
                    }
                }
                if needs_redraw {
                    if let Some(window) = &self.app.window {
                        window.request_redraw();
                    }
                }
            }
            _ => {}
        }
    }
}

impl AppState {
    fn spawn_session(&mut self) {
        let n = self.app.sessions.len() + 1;
        let title = format!("Shell {}", n);
        let size = self.terminal_size();
        let waker: Arc<dyn tether_core::session::WindowWaker> = match &self.app.window {
            Some(w) => Arc::new(WinitWaker(Arc::clone(w))),
            None => Arc::new(tether_core::session::NoopWaker),
        };
        let handle = tether_core::session::SessionBuilder::new()
            .size(size)
            .waker(waker)
            .spawn_local();
        sync_session_theme(&handle.session.grid, &self.app.theme);
        let tab_id = self.app.tab_bar.add_tab(&title);
        let tether_core::session::SessionHandle { session, events_rx } = handle;
        self.app.sessions.push(SessionEntry {
            session: Arc::new(session),
            events_rx,
            tab_id,
            input_line_buffer: String::new(),
        });
        self.app.active = self.app.sessions.len() - 1;
    }

    fn spawn_pending_waker(&mut self) {
        if self.app.pending_waker_running {
            return;
        }
        self.app.pending_waker_running = true;
        let window_arc: Arc<Window> = match self.app.window.as_ref() {
            Some(w) => Arc::clone(w),
            None => {
                self.app.pending_waker_running = false;
                return;
            }
        };
        let window_for_watch = Arc::clone(&window_arc);
        tokio::spawn(async move {
            let mut interval =
                tokio::time::interval(std::time::Duration::from_millis(50));
            interval.tick().await;
            loop {
                interval.tick().await;
                window_arc.request_redraw();
            }
        });
        // `connections.toml` 与右侧分屏预览文件轻量热重载监听
        let sig_ref = Arc::clone(&self.app.config_file_sig);
        let preview_watch_ref = Arc::clone(&self.app.preview_watch);
        let tx = self.app.pending_tx.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_millis(1200));
            interval.tick().await;
            loop {
                interval.tick().await;
                let current = read_config_file_sig();
                if let Some(cur_sig) = current {
                    let changed = {
                        let mut guard = sig_ref.lock();
                        if *guard != Some(cur_sig) {
                            *guard = Some(cur_sig);
                            true
                        } else {
                            false
                        }
                    };
                    if changed {
                        let path = tether_core::config::connections_path();
                        match Config::load_strict() {
                            Ok(cfg) => {
                                tracing::info!(
                                    path = %path.display(),
                                    connections = cfg.connections.len(),
                                    theme = %cfg.appearance.theme,
                                    "hot-reloaded connections.toml"
                                );
                                let _ = tx.send(PendingMsg::ConfigReloaded(cfg));
                                window_for_watch.request_redraw();
                            }
                            Err(e) => {
                                tracing::warn!(err = %e, "hot-reload failed: invalid config");
                                let _ = tx.send(PendingMsg::Error(format!(
                                    "Config reload error: {e}"
                                )));
                                window_for_watch.request_redraw();
                            }
                        }
                    }
                }
                // 分屏 Markdown / Mermaid 预览文件变动热重载
                let preview_changed = {
                    let mut guard = preview_watch_ref.lock();
                    if let Some((ref path, ref mut last_sig)) = *guard {
                        if let Some(cur_sig) = read_file_sig(path) {
                            if *last_sig != Some(cur_sig) {
                                *last_sig = Some(cur_sig);
                                Some(path.clone())
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                };
                if let Some(path) = preview_changed {
                    if let Ok(content) = std::fs::read_to_string(&path) {
                        let _ = tx.send(PendingMsg::PreviewReloaded { path, content });
                        window_for_watch.request_redraw();
                    }
                }
            }
        });
    }

    fn apply_reloaded_config(&mut self, cfg: Config) {
        let appearance = cfg.appearance.clone();
        self.app.theme = theme_from_appearance(&appearance);
        self.app.theme_idx = Theme::names()
            .iter()
            .position(|&n| n == appearance.theme)
            .unwrap_or(0);
        if let Some(renderer) = &mut self.app.renderer {
            renderer.set_font_size(appearance.font_size);
            renderer.set_ascii_font(&appearance.ascii_font);
            renderer.set_cjk_font(&appearance.cjk_font);
            renderer.set_theme(&self.app.theme);
        }
        self.sync_all_session_themes();
        self.app.config = cfg;
        if let Some(window) = &self.app.window {
            apply_window_backdrop(
                window,
                &self.app.config.appearance.backdrop,
                self.app.config.appearance.opacity,
                self.app.theme.default_bg,
            );
        }
        if self.app.pane_tree.is_some() {
            self.sync_pane_sizes();
        } else {
            let new_size = self.terminal_size();
            for entry in &self.app.sessions {
                let _ = entry
                    .session
                    .input_tx
                    .try_send(InputEvent::Resize(new_size));
            }
        }
        if matches!(self.app.overlay, Overlay::Hidden | Overlay::Toast { .. }) {
            self.app.overlay = Overlay::Toast {
                message: format!(
                    "Reloaded connections.toml ({} SSH profiles)",
                    self.app.config.connections.len()
                ),
                shown_at: std::time::Instant::now(),
            };
        }
    }

    fn upsert_ssh_connection(
        &mut self,
        config: &SshConfig,
        alias: &str,
    ) -> anyhow::Result<usize> {
        use tether_core::config::ConnectionEntry;
        use tether_core::ssh::AuthMethod;

        let (key_file, password) = match &config.auth {
            AuthMethod::KeyFile(path) => (Some(path.to_string_lossy().into_owned()), None),
            AuthMethod::Password(pw) => (None, Some(pw.clone())),
        };
        let display_name = if alias.trim().is_empty() {
            format!("{}@{}", config.user, config.host)
        } else {
            alias.trim().to_string()
        };
        let new_entry = ConnectionEntry::from_credentials(
            display_name,
            config.host.clone(),
            config.port,
            config.user.clone(),
            key_file,
            password,
        );
        let idx = if let Some(pos) = self
            .app
            .config
            .connections
            .iter()
            .position(|c| c.host == config.host && c.user == config.user && c.port == config.port)
        {
            self.app.config.connections[pos] = new_entry;
            pos
        } else {
            self.app.config.connections.push(new_entry);
            self.app.config.connections.len() - 1
        };
        self.app.config.save()?;
        *self.app.config_file_sig.lock() = read_config_file_sig();
        Ok(idx)
    }

    fn delete_ssh_connection(&mut self, idx: usize) {
        if idx >= self.app.config.connections.len() {
            return;
        }
        let removed = self.app.config.connections.remove(idx);
        let save_res = self.app.config.save();
        if save_res.is_ok() {
            *self.app.config_file_sig.lock() = read_config_file_sig();
        }
        if let Overlay::SshDialog(ref mut dialog) = self.app.overlay {
            let next_sel = if self.app.config.connections.is_empty() {
                None
            } else {
                Some(idx.min(self.app.config.connections.len() - 1))
            };
            dialog.sync_saved_entries(&self.app.config.connections, next_sel);
            match save_res {
                Ok(()) => dialog.set_status(format!("Deleted '{}'", removed.name)),
                Err(e) => dialog.set_error(format!("Delete failed: {e}")),
            }
        }
    }

    fn export_ssh_connections(&mut self) {
        let out_dir = dirs::desktop_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| std::path::PathBuf::from("."));
        let Some(path) = self
            .build_file_dialog("Export SSH Connections (.toml)")
            .add_filter("TOML Config", &["toml"])
            .set_directory(out_dir)
            .set_file_name("tether-ssh-connections.toml")
            .save_file()
        else {
            return;
        };
        let res = self.app.config.export_connections_to(&path);
        if let Overlay::SshDialog(ref mut dialog) = self.app.overlay {
            match res {
                Ok(n) => dialog.set_status(format!("Exported {n} to {}", path.display())),
                Err(e) => dialog.set_error(format!("Export failed: {e}")),
            }
        }
    }

    fn import_ssh_connections_from(&mut self, path: &std::path::Path) {
        let res = self.app.config.import_connections_from(path).and_then(|counts| {
            self.app.config.save()?;
            *self.app.config_file_sig.lock() = read_config_file_sig();
            Ok(counts)
        });
        if let Overlay::SshDialog(ref mut dialog) = self.app.overlay {
            match res {
                Ok((added, updated)) => {
                    dialog.sync_saved_entries(&self.app.config.connections, None);
                    dialog.set_status(format!("Imported: {added} added, {updated} updated"));
                }
                Err(e) => dialog.set_error(format!("Import failed: {e}")),
            }
        }
    }

    fn execute_ssh_action(&mut self, action: SshAction) {
        match action {
            SshAction::None => {}
            SshAction::Connect(config, alias) => {
                self.app.overlay = Overlay::Hidden;
                self.spawn_ssh_session(config, Some(alias));
            }
            SshAction::Save(config, alias) => {
                let res = self.upsert_ssh_connection(&config, &alias);
                if let Overlay::SshDialog(ref mut dialog) = self.app.overlay {
                    match res {
                        Ok(idx) => {
                            dialog.sync_saved_entries(&self.app.config.connections, Some(idx));
                            dialog.set_status(format!("Saved '{alias}'"));
                        }
                        Err(e) => dialog.set_error(format!("Save failed: {e}")),
                    }
                }
            }
            SshAction::Delete(idx) => {
                self.delete_ssh_connection(idx);
            }
            SshAction::Browse => {
                let start = frame_builder::ssh_default_dir();
                if let Some(path) = self
                    .build_file_dialog("Select SSH Key File")
                    .set_directory(start)
                    .pick_file()
                {
                    if let Overlay::SshDialog(ref mut d) = self.app.overlay {
                        let path_str = path.to_string_lossy().to_string();
                        d.keyfile_input.set_value(&path_str);
                        d.auth_toggle.value = true;
                        d.error_msg = None;
                        d.set_status("Selected key file");
                    }
                }
            }
            SshAction::Import => {
                let start = dirs::desktop_dir()
                    .or_else(dirs::home_dir)
                    .unwrap_or_else(|| std::path::PathBuf::from("."));
                if let Some(path) = self
                    .build_file_dialog("Import SSH Connections (.toml)")
                    .add_filter("TOML Config", &["toml"])
                    .set_directory(start)
                    .pick_file()
                {
                    self.import_ssh_connections_from(&path);
                }
            }
            SshAction::Export => {
                self.export_ssh_connections();
            }
            SshAction::Cancel => {
                self.app.pending_open_transfer = false;
                self.app.overlay = Overlay::Hidden;
            }
        }
    }

    fn handle_file_picker_action(&mut self, action: tether_ui::FilePickerAction) {
        use tether_ui::FilePickerAction;
        match action {
            FilePickerAction::Selected(_) | FilePickerAction::Cancel => {
                self.app.overlay = Overlay::Hidden;
            }
            FilePickerAction::None => {}
        }
    }

    fn spawn_ssh_session(&mut self, config: SshConfig, alias: Option<String>) {
        // 1) 按认证方式持久化账号：密码模式保留加密密码，Key 文件模式保留路径
        let display_name = alias
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("{}@{}", config.user, config.host));
        if let Err(e) = self.upsert_ssh_connection(&config, &display_name) {
            tracing::warn!("failed to save SSH connection profile: {}", e);
        }

        // 2) 显示非阻塞连接提示（Toast 不再隐藏终端画面）+ 激活 GPU 流光进度条
        let target = format!("{}@{}:{}", config.user, config.host, config.port);
        self.app.ssh_connecting_count += 1;
        self.app.ssh_connecting_since = Some(std::time::Instant::now());
        self.app.overlay = Overlay::Toast {
            message: format!("Connecting to {target}..."),
            shown_at: std::time::Instant::now(),
        };
        if let Some(window) = &self.app.window {
            window.request_redraw();
        }

        // 3) 后台异步建连并带 15s 超时保护
        let size = self.terminal_size();
        let waker: Arc<dyn tether_core::session::WindowWaker> = match &self.app.window {
            Some(w) => Arc::new(WinitWaker(Arc::clone(w))),
            None => Arc::new(tether_core::session::NoopWaker),
        };
        let tx = self.app.pending_tx.clone();
        let title = display_name;
        let waker_notify = Arc::clone(&waker);
        let fg = self.app.theme.default_fg.to_core();
        let bg = self.app.theme.default_bg.to_core();
        tokio::spawn(async move {
            let fut = tether_core::session::SessionBuilder::new()
                .size(size)
                .theme_defaults(fg, bg)
                .waker(waker)
                .spawn_remote(config);
            match tokio::time::timeout(std::time::Duration::from_secs(15), fut).await {
                Ok(Ok(handle)) => {
                    let tether_core::session::SessionHandle { session, events_rx } = handle;
                    let _ = tx.send(PendingMsg::Session(crate::overlay::PendingSession {
                        session: Arc::new(session),
                        events_rx,
                        title,
                    }));
                }
                Ok(Err(e)) => {
                    tracing::error!(target = %target, err = %e, "SSH connection failed");
                    let _ = tx.send(PendingMsg::Error(format!(
                        "SSH failed ({target}): {e}"
                    )));
                }
                Err(_) => {
                    tracing::error!(target = %target, "SSH connection timed out (15s)");
                    let _ = tx.send(PendingMsg::Error(format!(
                        "SSH timed out after 15s ({target})"
                    )));
                }
            }
            waker_notify.request_redraw();
        });
    }

    fn apply_settings(&mut self, config: tether_core::config::AppearanceConfig) {
        self.app.settings_applying_until =
            Some(std::time::Instant::now() + std::time::Duration::from_millis(700));
        self.app.theme = theme_from_appearance(&config);
        self.app.theme_idx = Theme::names()
            .iter()
            .position(|&n| n == config.theme)
            .unwrap_or(0);
        if let Some(renderer) = &mut self.app.renderer {
            renderer.set_font_size(config.font_size);
            renderer.set_ascii_font(&config.ascii_font);
            renderer.set_cjk_font(&config.cjk_font);
            renderer.set_theme(&self.app.theme);
        }
        self.sync_all_session_themes();
        self.app.config.appearance = config;
        self.refresh_window_backdrop();
        // 后台异步写盘，避免磁盘 I/O 卡顿 UI 线程与 GPU 动画
        let cfg_snapshot = self.app.config.clone();
        let sig_arc = Arc::clone(&self.app.config_file_sig);
        std::thread::spawn(move || {
            if let Err(e) = cfg_snapshot.save() {
                tracing::warn!("failed to save settings: {}", e);
            } else {
                *sig_arc.lock() = read_config_file_sig();
            }
        });
        self.sync_all_session_sizes();
        if let Some(window) = &self.app.window {
            window.request_redraw();
        }
    }

    fn preview_theme(&mut self, idx: usize) {
        let theme = Theme::by_index(idx);
        self.app.theme = theme;
        self.app.theme_idx = idx;
        if let Some(renderer) = &mut self.app.renderer {
            renderer.set_theme(&theme);
        }
        self.sync_all_session_themes();
        // 主题底色变了，毛玻璃 tint / 明暗模式必须跟着刷新
        self.refresh_window_backdrop();
    }

    fn preview_bg(&mut self, bg: Color) {
        self.app.theme = self.app.theme.with_bg(bg);
        if let Some(renderer) = &mut self.app.renderer {
            renderer.set_theme(&self.app.theme);
        }
        self.sync_all_session_themes();
        self.refresh_window_backdrop();
    }

    fn preview_fg(&mut self, fg: Color) {
        self.app.theme = self.app.theme.with_fg(fg);
        if let Some(renderer) = &mut self.app.renderer {
            renderer.set_theme(&self.app.theme);
        }
        self.sync_all_session_themes();
    }

    fn preview_opacity(&mut self, opacity: f32) {
        self.app.config.appearance.opacity = opacity.clamp(0.2, 1.0);
        self.refresh_window_backdrop();
    }

    fn preview_backdrop(&mut self, backdrop: &str) {
        self.app.config.appearance.backdrop = backdrop.to_string();
        self.refresh_window_backdrop();
    }

    fn cancel_settings(&mut self) {
        let saved_theme = theme_from_appearance(&self.app.config.appearance);
        self.app.theme = saved_theme;
        self.app.theme_idx = Theme::names()
            .iter()
            .position(|&n| n == self.app.config.appearance.theme)
            .unwrap_or(0);
        if let Some(renderer) = &mut self.app.renderer {
            renderer.set_theme(&saved_theme);
        }
        self.sync_all_session_themes();
        if let Overlay::SettingsPanel(ref s) = self.app.overlay {
            self.app.config.appearance.opacity = s.original_opacity();
            self.app.config.appearance.backdrop = s.original_backdrop().to_string();
            if let Some(renderer) = &mut self.app.renderer {
                renderer.set_ascii_font(s.original_ascii_font());
                renderer.set_cjk_font(s.original_cjk_font());
            }
        }
        self.refresh_window_backdrop();
    }

    fn sync_all_session_themes(&self) {
        for entry in &self.app.sessions {
            sync_session_theme(&entry.session.grid, &self.app.theme);
        }
    }

    fn refresh_window_backdrop(&self) {
        if let Some(window) = &self.app.window {
            apply_window_backdrop(
                window,
                &self.app.config.appearance.backdrop,
                self.app.config.appearance.opacity,
                self.app.theme.default_bg,
            );
        }
    }

    fn execute_menu_action(&mut self, action: MenuAction) {
        if let MenuAction::Copy = action {
            if let (Some(sel), Some(entry)) = (
                &self.app.selection,
                self.app.active_session_entry(),
            ) {
                if let Some(text) =
                    frame_builder::extract_selection_text(sel, &entry.session.grid)
                {
                    let len = text.len();
                    if let Ok(mut clipboard) = arboard::Clipboard::new() {
                        let _ = clipboard.set_text(text);
                        tracing::info!("selection copied to clipboard ({} bytes)", len);
                    }
                }
            }
        } else if let MenuAction::Paste = action {
            if let Ok(mut clipboard) = arboard::Clipboard::new() {
                if let Ok(text) = clipboard.get_text() {
                    if !text.is_empty() {
                        if let Some(entry) = self.app.active_session_entry() {
                            let _ = entry
                                .session
                                .input_tx
                                .try_send(InputEvent::Data(text.into_bytes()));
                        }
                    }
                }
            }
        } else if let MenuAction::SelectAll = action {
            let size = self.terminal_size();
            if size.cols > 0 && size.rows > 0 {
                self.app.selection = Some(Selection {
                    start: (0, 0),
                    end: (size.cols as usize - 1, size.rows as usize - 1),
                    active: true,
                });
                if let Some(window) = &self.app.window {
                    window.request_redraw();
                }
            }
        } else if let MenuAction::PreviewSelection = action {
            let selected = match (&self.app.selection, self.app.active_session_entry()) {
                (Some(sel), Some(entry)) => {
                    frame_builder::extract_selection_text(sel, &entry.session.grid)
                }
                _ => None,
            };
            match selected {
                Some(text) if !text.trim().is_empty() => {
                    self.open_preview_pane_inline("Selection Preview", text, false);
                }
                _ => {
                    self.app.overlay = Overlay::Toast {
                        message: "Select Markdown or Mermaid text first".to_string(),
                        shown_at: std::time::Instant::now(),
                    };
                }
            }
            if let Some(window) = &self.app.window {
                window.request_redraw();
            }
        } else if let MenuAction::AskAi = action {
            let selected = match (&self.app.selection, self.app.active_session_entry()) {
                (Some(sel), Some(entry)) => {
                    frame_builder::extract_selection_text(sel, &entry.session.grid)
                }
                _ => None,
            };
            match selected {
                Some(text) if !text.trim().is_empty() => {
                    self.start_ai_request(
                        "Analyze Selection",
                        format!(
                            "Analyze this terminal output/error. Explain the root cause and propose a runnable fix command if applicable:\n```\n{text}\n```"
                        ),
                        false,
                    );
                }
                _ => {
                    self.start_ai_request(
                        "Analyze Error",
                        "Analyze the latest terminal output and errors above. Explain the root cause and propose a runnable fix command if applicable.".to_string(),
                        true,
                    );
                }
            }
            if let Some(window) = &self.app.window {
                window.request_redraw();
            }
        } else if let MenuAction::ConfigureAi = action {
            self.open_ai_config();
            if let Some(window) = &self.app.window {
                window.request_redraw();
            }
        } else if let MenuAction::NewShellProfile { name, program } = action {
            let size = self.terminal_size();
            let waker: Arc<dyn tether_core::session::WindowWaker> = match &self.app.window {
                Some(w) => Arc::new(WinitWaker(Arc::clone(w))),
                None => Arc::new(tether_core::session::NoopWaker),
            };
            let handle = tether_core::session::SessionBuilder::new()
                .size(size)
                .shell(program)
                .waker(waker)
                .spawn_local();
            sync_session_theme(&handle.session.grid, &self.app.theme);
            let tab_id = self.app.tab_bar.add_tab(&name);
            let tether_core::session::SessionHandle { session, events_rx } = handle;
            self.app.sessions.push(SessionEntry {
                session: Arc::new(session),
                events_rx,
                tab_id,
                input_line_buffer: String::new(),
            });
            self.app.active = self.app.tab_bar.tabs.len().saturating_sub(1);
            self.app.tab_bar.active = self.app.active;
            if let Some(window) = &self.app.window {
                window.request_redraw();
            }
        }
    }

    fn execute_file_transfer_action(&mut self, action: FileTransferAction) {
        let (tab_id, owner_sid, mock) = match self.app.active_ft_tab_mut() {
            Some(ft) => (ft.tab_id, ft.owner_session_id, ft.mock),
            None => return,
        };

        match action {
            FileTransferAction::None => {}
            FileTransferAction::Close => {
                self.close_tab_by_id(tab_id);
            }
            FileTransferAction::Prune => {
                if let Some(ft) = self.app.ft_tabs.iter_mut().find(|t| t.tab_id == tab_id) {
                    ft.state.prune_completed();
                }
            }
            FileTransferAction::Refresh => {
                let mut remote_to_fetch: Option<String> = None;
                if let Some(ft) = self.app.ft_tabs.iter_mut().find(|t| t.tab_id == tab_id) {
                    let lp = ft.state.local_path.clone();
                    ft.state.set_local_entries(list_local_dir_at_path(&lp));
                    if mock {
                        let rp = std::path::PathBuf::from(&ft.state.remote_path);
                        ft.state.set_remote_entries(list_local_dir_at_path(&rp));
                    } else {
                        remote_to_fetch = Some(ft.state.remote_path.clone());
                    }
                }
                if let (Some(sid), Some(rp)) = (owner_sid, remote_to_fetch) {
                    self.fetch_remote_dir(tab_id, sid, rp);
                }
            }
            FileTransferAction::ParentDir => {
                let mut remote_to_fetch: Option<String> = None;
                if let Some(ft) = self.app.ft_tabs.iter_mut().find(|t| t.tab_id == tab_id) {
                    match ft.state.focus {
                        tether_ui::FocusPane::Local => {
                            ft.state.local_parent();
                            let lp = ft.state.local_path.clone();
                            ft.state.set_local_entries(list_local_dir_at_path(&lp));
                        }
                        tether_ui::FocusPane::Remote => {
                            ft.state.remote_parent();
                            if mock {
                                let rp = std::path::PathBuf::from(&ft.state.remote_path);
                                ft.state.set_remote_entries(list_local_dir_at_path(&rp));
                            } else {
                                remote_to_fetch = Some(ft.state.remote_path.clone());
                            }
                        }
                        _ => {}
                    }
                }
                if let (Some(sid), Some(rp)) = (owner_sid, remote_to_fetch) {
                    self.fetch_remote_dir(tab_id, sid, rp);
                }
            }
            FileTransferAction::ActivateEntry => {
                let mut remote_to_fetch: Option<String> = None;
                if let Some(ft) = self.app.ft_tabs.iter_mut().find(|t| t.tab_id == tab_id) {
                    match ft.state.focus {
                        tether_ui::FocusPane::Local => {
                            if let Some(entry) = ft.state.local_selected_entry().cloned() {
                                if entry.is_dir {
                                    if entry.name == ".." {
                                        ft.state.local_parent();
                                    } else {
                                        ft.state.enter_local_dir(&entry.name);
                                    }
                                    let lp = ft.state.local_path.clone();
                                    ft.state.set_local_entries(list_local_dir_at_path(&lp));
                                }
                            }
                        }
                        tether_ui::FocusPane::Remote => {
                            if let Some(entry) = ft.state.remote_selected_entry().cloned() {
                                if entry.is_dir {
                                    if entry.name == ".." {
                                        ft.state.remote_parent();
                                    } else {
                                        ft.state.enter_remote_dir(&entry.name);
                                    }
                                    if mock {
                                        let rp = std::path::PathBuf::from(&ft.state.remote_path);
                                        ft.state.set_remote_entries(list_local_dir_at_path(&rp));
                                    } else {
                                        remote_to_fetch = Some(ft.state.remote_path.clone());
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                }
                if let (Some(sid), Some(rp)) = (owner_sid, remote_to_fetch) {
                    self.fetch_remote_dir(tab_id, sid, rp);
                }
            }
            FileTransferAction::Upload => {
                let (local_file, remote_dir, entry_name, size) =
                    match self.app.ft_tabs.iter().find(|t| t.tab_id == tab_id) {
                        Some(ft) => match ft.state.local_selected_entry() {
                            Some(e) if !e.is_dir => (
                                ft.state.local_path.join(&e.name),
                                ft.state.remote_path.clone(),
                                e.name.clone(),
                                e.size,
                            ),
                            _ => {
                                self.app.overlay = Overlay::Toast {
                                    message: "Select a local file to upload".to_string(),
                                    shown_at: std::time::Instant::now(),
                                };
                                return;
                            }
                        },
                        None => return,
                    };
                let remote_target = join_remote(&remote_dir, &entry_name);
                if mock {
                    let dst = std::path::Path::new(&remote_dir).join(&entry_name);
                    match std::fs::copy(&local_file, &dst) {
                        Ok(bytes) => {
                            if let Some(ft) =
                                self.app.ft_tabs.iter_mut().find(|t| t.tab_id == tab_id)
                            {
                                let id = std::time::SystemTime::now()
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .map(|d| d.as_millis() as u64)
                                    .unwrap_or(1);
                                ft.state.add_transfer(tether_ui::TransferEntry {
                                    id,
                                    direction: tether_ui::TransferDirection::Upload,
                                    local_path: local_file.to_string_lossy().into_owned(),
                                    remote_path: dst.to_string_lossy().into_owned(),
                                    bytes_done: bytes,
                                    bytes_total: bytes,
                                    status: TransferUiStatus::Completed,
                                    error: None,
                                });
                                let rp = std::path::PathBuf::from(&ft.state.remote_path);
                                ft.state.set_remote_entries(list_local_dir_at_path(&rp));
                            }
                        }
                        Err(e) => {
                            self.app.overlay = Overlay::Toast {
                                message: format!("Upload failed: {e}"),
                                shown_at: std::time::Instant::now(),
                            };
                        }
                    }
                    return;
                }
                let Some(sid) = owner_sid else { return };
                let Some(client) = self.app.sftp_clients.get(&sid).map(Arc::clone) else {
                    return;
                };
                let _ = size;
                let job_id = self
                    .app
                    .file_transfer
                    .submit_upload(client, local_file, remote_target);
                self.app.job_to_tab.insert(job_id, tab_id);
            }
            FileTransferAction::Download => {
                let (remote_dir, local_dir, entry_name, size) =
                    match self.app.ft_tabs.iter().find(|t| t.tab_id == tab_id) {
                        Some(ft) => match ft.state.remote_selected_entry() {
                            Some(e) if !e.is_dir => (
                                ft.state.remote_path.clone(),
                                ft.state.local_path.clone(),
                                e.name.clone(),
                                e.size,
                            ),
                            _ => {
                                self.app.overlay = Overlay::Toast {
                                    message: "Select a remote file to download".to_string(),
                                    shown_at: std::time::Instant::now(),
                                };
                                return;
                            }
                        },
                        None => return,
                    };
                let local_target = local_dir.join(&entry_name);
                if mock {
                    let src = std::path::Path::new(&remote_dir).join(&entry_name);
                    match std::fs::copy(&src, &local_target) {
                        Ok(bytes) => {
                            if let Some(ft) =
                                self.app.ft_tabs.iter_mut().find(|t| t.tab_id == tab_id)
                            {
                                let id = std::time::SystemTime::now()
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .map(|d| d.as_millis() as u64)
                                    .unwrap_or(1);
                                ft.state.add_transfer(tether_ui::TransferEntry {
                                    id,
                                    direction: tether_ui::TransferDirection::Download,
                                    local_path: local_target.to_string_lossy().into_owned(),
                                    remote_path: src.to_string_lossy().into_owned(),
                                    bytes_done: bytes,
                                    bytes_total: bytes,
                                    status: TransferUiStatus::Completed,
                                    error: None,
                                });
                                let lp = ft.state.local_path.clone();
                                ft.state.set_local_entries(list_local_dir_at_path(&lp));
                            }
                        }
                        Err(e) => {
                            self.app.overlay = Overlay::Toast {
                                message: format!("Download failed: {e}"),
                                shown_at: std::time::Instant::now(),
                            };
                        }
                    }
                    return;
                }
                let remote_target = join_remote(&remote_dir, &entry_name);
                let Some(sid) = owner_sid else { return };
                let Some(client) = self.app.sftp_clients.get(&sid).map(Arc::clone) else {
                    return;
                };
                let _ = size;
                let job_id = self
                    .app
                    .file_transfer
                    .submit_download(client, remote_target, local_target);
                self.app.job_to_tab.insert(job_id, tab_id);
            }
            FileTransferAction::JumpLocalPath => {
                self.open_sftp_path_picker(tab_id, false);
            }
            FileTransferAction::JumpRemotePath => {
                self.open_sftp_path_picker(tab_id, true);
            }
            FileTransferAction::Mkdir => {
                let _ = (owner_sid, mock);
                let sw = self.app.window_size.width as f32;
                let sh = self.app.window_size.height as f32;
                let w = (sw * 0.45).max(340.0).min(520.0);
                let h = 100.0;
                let x = (sw - w) * 0.5;
                let y = (sh - h) * 0.5;
                let mut input = TextInput::new(
                    "New Folder Name",
                    "my-folder",
                    tether_ui::widget::Rect::new(x + 16.0, y + 34.0, w - 32.0, 28.0),
                );
                input.focused = true;
                self.app.overlay = Overlay::SftpMkdirPrompt { tab_id, input };
            }
            FileTransferAction::Rename => {
                let target = match self.app.ft_tabs.iter().find(|t| t.tab_id == tab_id) {
                    Some(ft) => match ft.state.focus {
                        tether_ui::FocusPane::Remote => ft
                            .state
                            .remote_selected_entry()
                            .filter(|e| e.name != "..")
                            .map(|e| (true, e.name.clone())),
                        _ => ft
                            .state
                            .local_selected_entry()
                            .filter(|e| e.name != "..")
                            .map(|e| (false, e.name.clone())),
                    },
                    None => None,
                };
                let Some((is_remote, old_name)) = target else {
                    self.app.overlay = Overlay::Toast {
                        message: "Select a file or folder to rename".to_string(),
                        shown_at: std::time::Instant::now(),
                    };
                    return;
                };
                let sw = self.app.window_size.width as f32;
                let sh = self.app.window_size.height as f32;
                let w = (sw * 0.48).max(360.0).min(540.0);
                let h = 112.0;
                let x = (sw - w) * 0.5;
                let y = (sh - h) * 0.5;
                let mut input = TextInput::new(
                    "",
                    "new name",
                    tether_ui::widget::Rect::new(x + 16.0, y + 40.0, w - 32.0, 28.0),
                )
                .with_value(&old_name);
                input.focused = true;
                self.app.overlay = Overlay::SftpRenamePrompt {
                    tab_id,
                    is_remote,
                    old_name,
                    input,
                };
            }
            FileTransferAction::Delete => {
                let target = match self.app.ft_tabs.iter().find(|t| t.tab_id == tab_id) {
                    Some(ft) => match ft.state.focus {
                        tether_ui::FocusPane::Remote => ft
                            .state
                            .remote_selected_entry()
                            .filter(|e| e.name != "..")
                            .map(|e| (true, e.name.clone(), e.is_dir)),
                        _ => ft
                            .state
                            .local_selected_entry()
                            .filter(|e| e.name != "..")
                            .map(|e| (false, e.name.clone(), e.is_dir)),
                    },
                    None => None,
                };
                let Some((is_remote, name, is_dir)) = target else {
                    self.app.overlay = Overlay::Toast {
                        message: "Select a file or folder to delete".to_string(),
                        shown_at: std::time::Instant::now(),
                    };
                    return;
                };
                self.app.overlay = Overlay::SftpDeleteConfirm {
                    tab_id,
                    is_remote,
                    name,
                    is_dir,
                };
            }
            _ => {}
        }
    }

    fn execute_sftp_rename(
        &mut self,
        tab_id: usize,
        is_remote: bool,
        old_name: String,
        new_name: String,
    ) {
        let (owner_sid, mock, local_dir, remote_dir) =
            match self.app.ft_tabs.iter().find(|t| t.tab_id == tab_id) {
                Some(ft) => (
                    ft.owner_session_id,
                    ft.mock,
                    ft.state.local_path.clone(),
                    ft.state.remote_path.clone(),
                ),
                None => return,
            };
        if !is_remote || mock {
            let base = if is_remote {
                std::path::PathBuf::from(&remote_dir)
            } else {
                local_dir
            };
            let src = base.join(&old_name);
            let dst = base.join(&new_name);
            match std::fs::rename(&src, &dst) {
                Ok(()) => {
                    if let Some(ft) = self.app.ft_tabs.iter_mut().find(|t| t.tab_id == tab_id) {
                        if is_remote {
                            let rp = std::path::PathBuf::from(&ft.state.remote_path);
                            ft.state.set_remote_entries(list_local_dir_at_path(&rp));
                        } else {
                            let lp = ft.state.local_path.clone();
                            ft.state.set_local_entries(list_local_dir_at_path(&lp));
                        }
                    }
                    self.app.overlay = Overlay::Toast {
                        message: format!("Renamed to {new_name}"),
                        shown_at: std::time::Instant::now(),
                    };
                }
                Err(e) => {
                    self.app.overlay = Overlay::Toast {
                        message: format!("Rename failed: {e}"),
                        shown_at: std::time::Instant::now(),
                    };
                }
            }
            return;
        }
        let Some(sid) = owner_sid else { return };
        let Some(client) = self.app.sftp_clients.get(&sid).map(Arc::clone) else {
            return;
        };
        let old_path = join_remote(&remote_dir, &old_name);
        let new_path = join_remote(&remote_dir, &new_name);
        let tx = self.app.pending_tx.clone();
        let waker = self.app.window.as_ref().map(|w| Arc::clone(w));
        tokio::spawn(async move {
            match client.rename(&old_path, &new_path).await {
                Ok(()) => {
                    let _ = tx.send(PendingMsg::SftpOpDone {
                        tab_id,
                        session_id: sid,
                        remote_dir,
                        message: format!("Renamed to {new_name}"),
                    });
                }
                Err(e) => {
                    let _ = tx.send(PendingMsg::Error(format!("Rename failed: {e}")));
                }
            }
            if let Some(w) = waker {
                w.request_redraw();
            }
        });
    }

    fn execute_sftp_delete(&mut self, tab_id: usize, is_remote: bool, name: String, is_dir: bool) {
        let (owner_sid, mock, local_dir, remote_dir) =
            match self.app.ft_tabs.iter().find(|t| t.tab_id == tab_id) {
                Some(ft) => (
                    ft.owner_session_id,
                    ft.mock,
                    ft.state.local_path.clone(),
                    ft.state.remote_path.clone(),
                ),
                None => return,
            };
        if !is_remote || mock {
            let base = if is_remote {
                std::path::PathBuf::from(&remote_dir)
            } else {
                local_dir
            };
            let target = base.join(&name);
            let res = if is_dir {
                std::fs::remove_dir_all(&target)
            } else {
                std::fs::remove_file(&target)
            };
            match res {
                Ok(()) => {
                    if let Some(ft) = self.app.ft_tabs.iter_mut().find(|t| t.tab_id == tab_id) {
                        if is_remote {
                            let rp = std::path::PathBuf::from(&ft.state.remote_path);
                            ft.state.set_remote_entries(list_local_dir_at_path(&rp));
                        } else {
                            let lp = ft.state.local_path.clone();
                            ft.state.set_local_entries(list_local_dir_at_path(&lp));
                        }
                    }
                    self.app.overlay = Overlay::Toast {
                        message: format!("Deleted {name}"),
                        shown_at: std::time::Instant::now(),
                    };
                }
                Err(e) => {
                    self.app.overlay = Overlay::Toast {
                        message: format!("Delete failed: {e}"),
                        shown_at: std::time::Instant::now(),
                    };
                }
            }
            return;
        }
        let Some(sid) = owner_sid else { return };
        let Some(client) = self.app.sftp_clients.get(&sid).map(Arc::clone) else {
            return;
        };
        let target = join_remote(&remote_dir, &name);
        let tx = self.app.pending_tx.clone();
        let waker = self.app.window.as_ref().map(|w| Arc::clone(w));
        tokio::spawn(async move {
            let res = if is_dir {
                client.remove_dir(&target).await
            } else {
                client.remove_file(&target).await
            };
            match res {
                Ok(()) => {
                    let _ = tx.send(PendingMsg::SftpOpDone {
                        tab_id,
                        session_id: sid,
                        remote_dir,
                        message: format!("Deleted {name}"),
                    });
                }
                Err(e) => {
                    let _ = tx.send(PendingMsg::Error(format!("Delete failed: {e}")));
                }
            }
            if let Some(w) = waker {
                w.request_redraw();
            }
        });
    }

    fn open_sftp_path_picker(&mut self, tab_id: usize, is_remote: bool) {
        let current_path = match self.app.ft_tabs.iter().find(|t| t.tab_id == tab_id) {
            Some(ft) => {
                if is_remote {
                    ft.state.remote_path.clone()
                } else {
                    ft.state.local_path.to_string_lossy().into_owned()
                }
            }
            None => return,
        };
        let presets = if is_remote {
            build_remote_path_presets(&current_path)
        } else {
            build_local_path_presets()
        };
        let sw = self.app.window_size.width as f32;
        let sh = self.app.window_size.height as f32;
        let fs = self.app.config.appearance.font_size;
        let (panel, _, _, _) = frame_builder::sftp_path_picker_layout(sw, sh, &presets, fs);
        let placeholder = if is_remote { "/path/to/dir" } else { "D:\\projects" };
        let mut input = TextInput::new(
            "",
            placeholder,
            tether_ui::widget::Rect::new(panel.x + 18.0, panel.y + 46.0, panel.w - 36.0, 30.0),
        );
        input.set_value(&current_path);
        input.focused = true;
        self.app.overlay = Overlay::SftpPathPicker {
            tab_id,
            is_remote,
            input,
            presets,
            hover_preset: None,
            hover_btn: None,
        };
    }

    fn apply_sftp_path_jump(&mut self, tab_id: usize, is_remote: bool, raw_target: String) {
        let target = raw_target.trim();
        if target.is_empty() {
            return;
        }
        if !is_remote {
            let pb = std::path::PathBuf::from(target);
            if !pb.is_dir() {
                self.app.overlay = Overlay::Toast {
                    message: format!("Directory not found: {}", pb.display()),
                    shown_at: std::time::Instant::now(),
                };
                return;
            }
            if let Some(ft) = self.app.ft_tabs.iter_mut().find(|t| t.tab_id == tab_id) {
                ft.state.set_local_path(pb.clone());
                ft.state.set_local_entries(list_local_dir_at_path(&pb));
                ft.state.focus = tether_ui::FocusPane::Local;
            }
            return;
        }

        let normalized = {
            let s = target.trim_end_matches('/');
            if s.is_empty() {
                "/".to_string()
            } else if s.starts_with('/') {
                s.to_string()
            } else {
                format!("/{s}")
            }
        };
        let (owner_sid, mock) = match self.app.ft_tabs.iter_mut().find(|t| t.tab_id == tab_id) {
            Some(ft) => {
                ft.state.set_remote_path(normalized.clone());
                ft.state.focus = tether_ui::FocusPane::Remote;
                if ft.mock {
                    let rp = std::path::PathBuf::from(&normalized);
                    ft.state.set_remote_entries(list_local_dir_at_path(&rp));
                }
                (ft.owner_session_id, ft.mock)
            }
            None => return,
        };
        if !mock {
            if let Some(sid) = owner_sid {
                self.fetch_remote_dir(tab_id, sid, normalized);
            }
        }
    }

    fn execute_sftp_mkdir(&mut self, tab_id: usize, name: String) {
        let (owner_sid, mock, remote_dir) = match self.app.ft_tabs.iter().find(|t| t.tab_id == tab_id)
        {
            Some(ft) => (ft.owner_session_id, ft.mock, ft.state.remote_path.clone()),
            None => return,
        };
        if mock {
            let target = std::path::Path::new(&remote_dir).join(&name);
            if let Err(e) = std::fs::create_dir(&target) {
                self.app.overlay = Overlay::Toast {
                    message: format!("Mkdir failed: {e}"),
                    shown_at: std::time::Instant::now(),
                };
            } else if let Some(ft) = self.app.ft_tabs.iter_mut().find(|t| t.tab_id == tab_id) {
                let rp = std::path::PathBuf::from(&ft.state.remote_path);
                ft.state.set_remote_entries(list_local_dir_at_path(&rp));
            }
            return;
        }
        let Some(sid) = owner_sid else { return };
        let Some(client) = self.app.sftp_clients.get(&sid).map(Arc::clone) else {
            return;
        };
        let target = join_remote(&remote_dir, &name);
        let tx = self.app.pending_tx.clone();
        let waker = self.app.window.as_ref().map(|w| Arc::clone(w));
        tokio::spawn(async move {
            if let Err(e) = client.create_dir(&target).await {
                let _ = tx.send(PendingMsg::Error(format!("Mkdir failed: {e}")));
            } else {
                let _ = tx.send(PendingMsg::MkdirDone {
                    tab_id,
                    session_id: sid,
                    remote_dir,
                    created_path: target,
                });
            }
            if let Some(w) = waker {
                w.request_redraw();
            }
        });
    }
}


// =============================================================
// Helpers
// =============================================================

impl App {
    pub(crate) fn active_session_entry(&self) -> Option<&SessionEntry> {
        let tab_id = self.tab_bar.tabs.get(self.active)?.id;
        self.sessions.iter().find(|e| e.tab_id == tab_id)
    }

    pub(crate) fn active_session_entry_mut(&mut self) -> Option<&mut SessionEntry> {
        let tab_id = self.tab_bar.tabs.get(self.active)?.id;
        self.sessions.iter_mut().find(|e| e.tab_id == tab_id)
    }

    pub(crate) fn active_ft_tab_mut(&mut self) -> Option<&mut FileTransferTab> {
        let tab_id = self.tab_bar.tabs.get(self.active)?.id;
        self.ft_tabs.iter_mut().find(|t| t.tab_id == tab_id)
    }

    pub(crate) fn is_active_session(&self) -> bool {
        self.active_tab_kind()
            .map(|k| matches!(k, TabKind::Session(_)))
            .unwrap_or(false)
    }

    pub(crate) fn is_active_mermaid(&self) -> bool {
        self.active_tab_kind()
            .map(|k| matches!(k, TabKind::MermaidDiagram))
            .unwrap_or(false)
    }

    pub(crate) fn is_active_ft(&self) -> bool {
        self.active_tab_kind()
            .map(|k| matches!(k, TabKind::FileTransfer(_)))
            .unwrap_or(false)
    }

    pub(crate) fn active_tab_kind(&self) -> Option<TabKind> {
        self.tab_bar.tabs.get(self.active).map(|t| t.kind.clone())
    }
}

fn list_local_dir(path: &std::path::Path) -> Vec<FsEntry> {
    let mut entries = Vec::new();
    if path.parent().is_some() {
        entries.push(FsEntry {
            name: "..".to_string(),
            is_dir: true,
            size: 0,
            mtime: None,
        });
    }
    let read = match std::fs::read_dir(path) {
        Ok(r) => r,
        Err(_) => return entries,
    };
    let mut v: Vec<FsEntry> = read
        .filter_map(|e| e.ok())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                return None;
            }
            let ft = e.file_type().ok()?;
            let md = e.metadata().ok();
            let mtime = md
                .as_ref()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64);
            Some(FsEntry {
                name,
                is_dir: ft.is_dir(),
                size: md.as_ref().map(|m| m.len()).unwrap_or(0),
                mtime,
            })
        })
        .collect();
    v.sort_by(|a, b| match (a.is_dir, b.is_dir) {
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
        _ => a.name.cmp(&b.name),
    });
    entries.extend(v);
    entries
}

fn job_to_ui_entry(j: &TransferJob) -> tether_ui::TransferEntry {
    use tether_ui::TransferDirection as U;
    use tether_ui::TransferUiStatus as S;
    let dir = match j.direction {
        TransferDirection::Upload => U::Upload,
        TransferDirection::Download => U::Download,
    };
    let status = match &j.status {
        tether_core::transfer::TransferStatus::Pending => S::Running,
        tether_core::transfer::TransferStatus::Running => S::Running,
        tether_core::transfer::TransferStatus::Completed => S::Completed,
        tether_core::transfer::TransferStatus::Failed(_) => S::Failed,
    };
    tether_ui::TransferEntry {
        id: j.id,
        direction: dir,
        local_path: j.local_path.to_string_lossy().to_string(),
        remote_path: j.remote_path.clone(),
        bytes_done: j.bytes_done,
        bytes_total: j.bytes_total,
        status,
        error: None,
    }
}

fn map_widget_key(key: &Key) -> Option<WidgetKey> {
    match key {
        Key::Named(NamedKey::Backspace) => Some(WidgetKey::Backspace),
        Key::Named(NamedKey::Delete) => Some(WidgetKey::Delete),
        Key::Named(NamedKey::Home) => Some(WidgetKey::Home),
        Key::Named(NamedKey::End) => Some(WidgetKey::End),
        Key::Named(NamedKey::ArrowLeft) => Some(WidgetKey::ArrowLeft),
        Key::Named(NamedKey::ArrowRight) => Some(WidgetKey::ArrowRight),
        Key::Named(NamedKey::ArrowUp) => Some(WidgetKey::ArrowUp),
        Key::Named(NamedKey::ArrowDown) => Some(WidgetKey::ArrowDown),
        Key::Named(NamedKey::PageUp) => Some(WidgetKey::PageUp),
        Key::Named(NamedKey::PageDown) => Some(WidgetKey::PageDown),
        Key::Named(NamedKey::Tab) => Some(WidgetKey::Tab),
        Key::Named(NamedKey::Enter) => Some(WidgetKey::Enter),
        Key::Named(NamedKey::Escape) => Some(WidgetKey::Escape),
        _ => None,
    }
}

fn join_remote(parent: &str, name: &str) -> String {
    let trimmed = parent.trim_end_matches('/');
    if trimmed.is_empty() || trimmed == "/" {
        format!("/{}", name)
    } else {
        format!("{}/{}", trimmed, name)
    }
}

fn list_local_dir_at_path(path: &std::path::Path) -> Vec<FsEntry> {
    list_local_dir(path)
}

fn theme_from_appearance(appearance: &tether_core::config::AppearanceConfig) -> Theme {
    let mut theme = Theme::by_name(&appearance.theme);
    if let Some(bg) = Color::from_hex(&appearance.bg_color) {
        theme = theme.with_bg(bg);
    }
    if let Some(fg) = Color::from_hex(&appearance.fg_color) {
        theme = theme.with_fg(fg);
    }
    theme
}

fn sync_session_theme(grid: &tether_core::terminal::grid::Grid, theme: &Theme) {
    grid.set_theme_defaults(theme.default_fg.to_core(), theme.default_bg.to_core());
    grid.set_theme_ansi(theme.ansi);
}

/// 将 `tether.exe` PE 内嵌的多尺寸 `assets/icon.ico`（资源 ID 1）显式绑定到
/// `ICON_BIG` / `ICON_SMALL` / `GCLP_HICON` / `GCLP_HICONSM`，并写入窗口
/// `IPropertyStore`（`AppUserModel_ID` / `RelaunchCommand` / `RelaunchIconResource` /
/// `RelaunchDisplayNameResource`），确保 Windows 11 任务栏、Alt+Tab 切换器与高 DPI 屏幕
/// 始终显示清晰的应用图标（无需依赖开始菜单快捷方式）。
#[cfg(target_os = "windows")]
fn apply_windows_taskbar_icon(window: &Window) {
    use std::ffi::c_void;
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    #[repr(C)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }
    #[repr(C)]
    struct PropertyKey {
        fmtid: Guid,
        pid: u32,
    }
    #[repr(C)]
    struct PropVariant {
        vt: u16,
        reserved1: u16,
        reserved2: u16,
        reserved3: u16,
        ptr: *mut c_void,
        ptr2: *mut c_void,
    }
    #[repr(C)]
    struct IPropertyStoreVtbl {
        query_interface: usize,
        add_ref: usize,
        release: unsafe extern "system" fn(*mut IPropertyStore) -> u32,
        get_count: usize,
        get_at: usize,
        get_value: usize,
        set_value:
            unsafe extern "system" fn(*mut IPropertyStore, *const PropertyKey, *const PropVariant) -> i32,
        commit: unsafe extern "system" fn(*mut IPropertyStore) -> i32,
    }
    #[repr(C)]
    struct IPropertyStore {
        vtbl: *const IPropertyStoreVtbl,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(lp_module_name: *const u16) -> isize;
    }
    #[link(name = "shell32")]
    extern "system" {
        fn SHGetPropertyStoreForWindow(
            hwnd: isize,
            riid: *const Guid,
            ppv: *mut *mut IPropertyStore,
        ) -> i32;
    }
    #[link(name = "user32")]
    extern "system" {
        fn GetSystemMetrics(n_index: i32) -> i32;
        fn LoadImageW(
            h_inst: isize,
            name: usize,
            img_type: u32,
            cx: i32,
            cy: i32,
            fu_load: u32,
        ) -> isize;
        fn SendMessageW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize;
        #[cfg(target_pointer_width = "64")]
        fn SetClassLongPtrW(hwnd: isize, n_index: i32, dw_new_long: isize) -> isize;
        #[cfg(not(target_pointer_width = "64"))]
        fn SetClassLongW(hwnd: isize, n_index: i32, dw_new_long: i32) -> i32;
    }

    const IMAGE_ICON: u32 = 1;
    const LR_SHARED: u32 = 0x8000;
    const WM_SETICON: u32 = 0x0080;
    const ICON_SMALL: usize = 0;
    const ICON_BIG: usize = 1;
    const GCLP_HICON: i32 = -14;
    const GCLP_HICONSM: i32 = -34;
    const SM_CXICON: i32 = 11;
    const SM_CYICON: i32 = 12;
    const SM_CXSMICON: i32 = 49;
    const SM_CYSMICON: i32 = 50;
    const VT_LPWSTR: u16 = 31;
    // winresource 默认将主应用图标嵌入资源 ID 1（IDI_APPLICATION / #1）
    const APP_ICON_ID: usize = 1;

    // {886D8EEB-8CF2-4446-8D02-CDBA1DBDCF99}
    const IID_IPROPERTY_STORE: Guid = Guid {
        data1: 0x886D_8EEB,
        data2: 0x8CF2,
        data3: 0x4446,
        data4: [0x8D, 0x02, 0xCD, 0xBA, 0x1D, 0xBD, 0xCF, 0x99],
    };
    // {9F4C2855-9F79-4B39-A8D0-E1D42DE1D5F3}
    const PKEY_APP_USER_MODEL_FMTID: Guid = Guid {
        data1: 0x9F4C_2855,
        data2: 0x9F79,
        data3: 0x4B39,
        data4: [0xA8, 0xD0, 0xE1, 0xD4, 0x2D, 0xE1, 0xD5, 0xF3],
    };

    unsafe fn set_str_prop(store: *mut IPropertyStore, pid: u32, value: &str) -> i32 {
        let mut wide: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
        let key = PropertyKey {
            fmtid: PKEY_APP_USER_MODEL_FMTID,
            pid,
        };
        let pv = PropVariant {
            vt: VT_LPWSTR,
            reserved1: 0,
            reserved2: 0,
            reserved3: 0,
            ptr: wide.as_mut_ptr() as *mut c_void,
            ptr2: std::ptr::null_mut(),
        };
        ((*(*store).vtbl).set_value)(store, &key, &pv)
    }

    if let Ok(wh) = window.window_handle() {
        if let RawWindowHandle::Win32(h) = wh.as_raw() {
            let hwnd = h.hwnd.get() as isize;
            unsafe {
                let hinst = GetModuleHandleW(std::ptr::null());
                let big_w = GetSystemMetrics(SM_CXICON).max(32);
                let big_h = GetSystemMetrics(SM_CYICON).max(32);
                let sml_w = GetSystemMetrics(SM_CXSMICON).max(16);
                let sml_h = GetSystemMetrics(SM_CYSMICON).max(16);
                let big = LoadImageW(hinst, APP_ICON_ID, IMAGE_ICON, big_w, big_h, LR_SHARED);
                let small = LoadImageW(hinst, APP_ICON_ID, IMAGE_ICON, sml_w, sml_h, LR_SHARED);
                if big != 0 {
                    SendMessageW(hwnd, WM_SETICON, ICON_BIG, big);
                    #[cfg(target_pointer_width = "64")]
                    SetClassLongPtrW(hwnd, GCLP_HICON, big);
                    #[cfg(not(target_pointer_width = "64"))]
                    SetClassLongW(hwnd, GCLP_HICON, big as i32);
                }
                if small != 0 {
                    SendMessageW(hwnd, WM_SETICON, ICON_SMALL, small);
                    #[cfg(target_pointer_width = "64")]
                    SetClassLongPtrW(hwnd, GCLP_HICONSM, small);
                    #[cfg(not(target_pointer_width = "64"))]
                    SetClassLongW(hwnd, GCLP_HICONSM, small as i32);
                }

                let mut store: *mut IPropertyStore = std::ptr::null_mut();
                let hr_store = SHGetPropertyStoreForWindow(hwnd, &IID_IPROPERTY_STORE, &mut store);
                if hr_store >= 0 && !store.is_null() {
                    let exe_path = std::env::current_exe()
                        .ok()
                        .map(|p| p.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    let _ = set_str_prop(store, 5, "com.tether.terminal"); // AppUserModel_ID
                    if !exe_path.is_empty() {
                        let _ = set_str_prop(store, 2, &exe_path); // RelaunchCommand
                        let icon_res = format!("{exe_path},0");
                        let _ = set_str_prop(store, 3, &icon_res); // RelaunchIconResource
                    }
                    let _ = set_str_prop(store, 4, "Tether"); // RelaunchDisplayNameResource
                    let hr_commit = ((*(*store).vtbl).commit)(store);
                    ((*(*store).vtbl).release)(store);
                    tracing::debug!(
                        big,
                        small,
                        hr_commit,
                        "bound embedded Windows taskbar icon and AppUserModel properties"
                    );
                } else {
                    tracing::debug!(big, small, hr_store, "bound embedded Windows taskbar icon");
                }
            }
        }
    }
}

/// 应用原生窗口毛玻璃/透明背景材质（Windows Acrylic/Mica、macOS NSVisualEffectView）。
fn apply_window_backdrop(window: &Window, backdrop: &str, opacity: f32, bg: Color) {
    let mode = backdrop.trim().to_ascii_lowercase();

    #[cfg(target_os = "windows")]
    {
        let r = (bg.0[0].clamp(0.0, 1.0) * 255.0).round() as u8;
        let g = (bg.0[1].clamp(0.0, 1.0) * 255.0).round() as u8;
        let b = (bg.0[2].clamp(0.0, 1.0) * 255.0).round() as u8;
        let luma = 0.299 * bg.0[0] + 0.587 * bg.0[1] + 0.114 * bg.0[2];
        let is_dark = luma < 0.5;
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

        #[repr(C)]
        struct Margins {
            cx_left_width: i32,
            cx_right_width: i32,
            cy_top_height: i32,
            cy_bottom_height: i32,
        }
        #[link(name = "dwmapi")]
        extern "system" {
            fn DwmExtendFrameIntoClientArea(hwnd: isize, p_mar_inset: *const Margins) -> i32;
            fn DwmSetWindowAttribute(
                hwnd: isize,
                dw_attribute: u32,
                pv_attribute: *const std::ffi::c_void,
                cb_attribute: u32,
            ) -> i32;
        }
        #[link(name = "user32")]
        extern "system" {
            fn GetWindowLongW(hwnd: isize, n_index: i32) -> i32;
            fn SetWindowLongW(hwnd: isize, n_index: i32, dw_new_long: i32) -> i32;
            fn SetWindowPos(
                hwnd: isize,
                hwnd_insert_after: isize,
                x: i32,
                y: i32,
                cx: i32,
                cy: i32,
                u_flags: u32,
            ) -> i32;
        }
        const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
        const GWL_STYLE: i32 = -16;
        const WS_SYSMENU: i32 = 0x0008_0000;
        const SWP_NOSIZE: u32 = 0x0001;
        const SWP_NOMOVE: u32 = 0x0002;
        const SWP_NOZORDER: u32 = 0x0004;
        const SWP_NOACTIVATE: u32 = 0x0010;
        const SWP_FRAMECHANGED: u32 = 0x0020;

        let enable_glass = opacity < 0.999 && mode != "none";
        if let Ok(wh) = window.window_handle() {
            if let RawWindowHandle::Win32(h) = wh.as_raw() {
                let hwnd = h.hwnd.get() as isize;
                // 移除 WS_SYSMENU 防止 Windows 11 DWM 在开启 DwmExtendFrameIntoClientArea(-1)
                // 后于半透明标题栏后方绘制原生 — □ × 三键导致重影和重叠
                unsafe {
                    let style = GetWindowLongW(hwnd, GWL_STYLE);
                    if style & WS_SYSMENU != 0 {
                        let _ = SetWindowLongW(hwnd, GWL_STYLE, style & !WS_SYSMENU);
                        let _ = SetWindowPos(
                            hwnd,
                            0,
                            0,
                            0,
                            0,
                            0,
                            SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                        );
                    }
                }
                let margins = if enable_glass {
                    Margins {
                        cx_left_width: -1,
                        cx_right_width: -1,
                        cy_top_height: -1,
                        cy_bottom_height: -1,
                    }
                } else {
                    Margins {
                        cx_left_width: 0,
                        cx_right_width: 0,
                        cy_top_height: 0,
                        cy_bottom_height: 0,
                    }
                };
                let dark_val: u32 = if is_dark { 1 } else { 0 };
                unsafe {
                    let _ = DwmSetWindowAttribute(
                        hwnd,
                        DWMWA_USE_IMMERSIVE_DARK_MODE,
                        &dark_val as *const _ as *const std::ffi::c_void,
                        std::mem::size_of::<u32>() as u32,
                    );
                    let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
                }
            }
        }

        let _ = window_vibrancy::clear_mica(window);
        let _ = window_vibrancy::clear_acrylic(window);
        let _ = window_vibrancy::clear_blur(window);

        if !enable_glass {
            tracing::info!(backdrop = %mode, opacity, "backdrop disabled");
            return;
        }
        match mode.as_str() {
            "mica" => {
                if let Err(e) = window_vibrancy::apply_mica(window, Some(is_dark)) {
                    tracing::warn!(err = %e, "apply_mica failed, falling back to acrylic");
                    let tint_a = (opacity.clamp(0.2, 1.0) * 60.0).round() as u8;
                    let _ = window_vibrancy::apply_acrylic(window, Some((r, g, b, tint_a)));
                } else {
                    tracing::info!(is_dark, "applied Windows Mica backdrop");
                }
            }
            _ => {
                // "acrylic" 或未知值默认走 Acrylic
                let tint_a = (opacity.clamp(0.2, 1.0) * 60.0).round() as u8;
                if let Err(e) = window_vibrancy::apply_acrylic(window, Some((r, g, b, tint_a))) {
                    tracing::warn!(err = %e, "apply_acrylic failed, falling back to blur");
                    let _ = window_vibrancy::apply_blur(window, Some((r, g, b, tint_a)));
                } else {
                    tracing::info!(is_dark, tint_a, "applied Windows Acrylic backdrop");
                }
            }
        }
    }

    #[cfg(target_os = "macos")]
    {
        let _ = bg;
        apply_macos_vibrancy(window, &mode, opacity);
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = (window, mode, opacity, bg);
    }
}

/// macOS 原生毛玻璃实现：将 `NSVisualEffectView` 挂在 `contentView.superview()`（`NSThemeFrame`）下，
/// 作为 `contentView`（`WinitView`）的**底层兄弟视图**，避免 `window-vibrancy 0.6` 将其作为子视图
/// 添加进 `WinitView` 后直接盖住 `CAMetalLayer`（会导致修改透明度后整个窗口内容消失）。
#[cfg(target_os = "macos")]
fn apply_macos_vibrancy(window: &Window, mode: &str, opacity: f32) {
    use objc2::{define_class, msg_send, rc::Retained};
    use objc2_app_kit::{
        NSAutoresizingMaskOptions, NSColor, NSView, NSVisualEffectBlendingMode,
        NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView, NSWindowOrderingMode,
    };
    use objc2_foundation::{MainThreadMarker, NSInteger, NSRect};
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    const TETHER_VIBRANCY_TAG: NSInteger = 91376255;

    #[derive(Default)]
    struct TetherVibrancyIvars;

    define_class!(
        #[unsafe(super(NSVisualEffectView))]
        #[name = "TetherVibrancyView"]
        #[ivars = TetherVibrancyIvars]
        struct TetherVibrancyView;

        impl TetherVibrancyView {
            #[unsafe(method(tag))]
            fn tag(&self) -> NSInteger {
                TETHER_VIBRANCY_TAG
            }
        }
    );

    let Some(mtm) = MainThreadMarker::new() else {
        tracing::warn!("apply_macos_vibrancy called off main thread");
        return;
    };
    let Ok(wh) = window.window_handle() else {
        return;
    };
    let RawWindowHandle::AppKit(h) = wh.as_raw() else {
        return;
    };

    let enable_glass = opacity < 0.999 && mode != "none";
    let material = match mode {
        "mica" => NSVisualEffectMaterial::Sidebar,
        _ => NSVisualEffectMaterial::HUDWindow,
    };

    unsafe {
        let content_view: &NSView = h.ns_view.cast().as_ref();
        // 清理可能由 window-vibrancy 旧路径挂进 contentView 内部的子视图
        if let Some(old_inner) = content_view.viewWithTag(91376254) {
            old_inner.removeFromSuperview();
        }

        let Some(superview) = content_view.superview() else {
            return;
        };

        if let Some(ns_window) = content_view.window() {
            if enable_glass {
                ns_window.setOpaque(false);
                ns_window.setBackgroundColor(Some(&NSColor::clearColor()));
            } else {
                ns_window.setOpaque(true);
            }
        }

        if !enable_glass {
            if let Some(existing) = superview.viewWithTag(TETHER_VIBRANCY_TAG) {
                existing.removeFromSuperview();
                tracing::info!(backdrop = %mode, opacity, "removed macOS vibrancy view");
            }
            return;
        }

        let frame: NSRect = content_view.frame();
        if let Some(existing) = superview.viewWithTag(TETHER_VIBRANCY_TAG) {
            // 原地更新材质与尺寸，避免每次输入透明度字符都销毁/重建导致闪烁或 z-order 错位
            existing.setFrame(frame);
            let existing_eff: &NSVisualEffectView = &*(Retained::as_ptr(&existing) as *const NSVisualEffectView);
            existing_eff.setMaterial(material);
            return;
        }

        let alloc = mtm.alloc::<TetherVibrancyView>().set_ivars(TetherVibrancyIvars);
        let effect_view: Retained<TetherVibrancyView> =
            msg_send![super(alloc), initWithFrame: frame];
        effect_view.setMaterial(material);
        effect_view.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
        effect_view.setState(NSVisualEffectState::FollowsWindowActiveState);
        effect_view.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        superview.addSubview_positioned_relativeTo(
            &effect_view,
            NSWindowOrderingMode::Below,
            Some(content_view),
        );
        tracing::info!(backdrop = %mode, opacity, "applied macOS vibrancy behind contentView");
    }
}

fn primary_mod(modifiers: ModifiersState) -> bool {
    if cfg!(target_os = "macos") {
        modifiers.super_key()
    } else {
        modifiers.control_key()
    }
}

fn read_file_sig(path: &std::path::Path) -> Option<(std::time::SystemTime, u64)> {
    let md = std::fs::metadata(path).ok()?;
    let mtime = md.modified().ok()?;
    Some((mtime, md.len()))
}

fn read_config_file_sig() -> Option<(std::time::SystemTime, u64)> {
    read_file_sig(&tether_core::config::connections_path())
}

/// 枚举本地可用磁盘盘符与常用目录，供 `Overlay::SftpPathPicker` 一键直切。
fn build_local_path_presets() -> Vec<(String, String)> {
    let mut presets: Vec<(String, String)> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut push = |label: String, path: std::path::PathBuf| {
        if path.is_dir() {
            let s = path.to_string_lossy().into_owned();
            if seen.insert(s.clone()) {
                presets.push((label, s));
            }
        }
    };

    #[cfg(target_os = "windows")]
    {
        for letter in b'A'..=b'Z' {
            let root = format!("{}:\\", letter as char);
            let pb = std::path::PathBuf::from(&root);
            if pb.is_dir() {
                push(root, pb);
            }
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        push("/".to_string(), std::path::PathBuf::from("/"));
    }

    if let Some(home) = dirs::home_dir() {
        push("Home".to_string(), home.clone());
        for (lbl, sub) in [
            ("Desktop", "Desktop"),
            ("Downloads", "Downloads"),
            ("Documents", "Documents"),
        ] {
            push(lbl.to_string(), home.join(sub));
        }
    }

    #[cfg(target_os = "macos")]
    {
        if let Ok(rd) = std::fs::read_dir("/Volumes") {
            for ent in rd.flatten() {
                let p = ent.path();
                if p.is_dir() {
                    let name = ent.file_name().to_string_lossy().into_owned();
                    push(name, p);
                }
            }
        }
    }

    #[cfg(target_os = "linux")]
    {
        for path in ["/tmp", "/opt", "/var", "/mnt", "/media"] {
            push(path.to_string(), std::path::PathBuf::from(path));
        }
    }

    presets
}

/// 生成远端常用根目录与当前路径各级父目录快捷项。
fn build_remote_path_presets(current_remote: &str) -> Vec<(String, String)> {
    let mut presets: Vec<(String, String)> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut push = |label: String, path: String| {
        if seen.insert(path.clone()) {
            presets.push((label, path));
        }
    };

    for root in ["/", "/home", "/root", "/tmp", "/var", "/opt", "/etc", "/data"] {
        push(root.to_string(), root.to_string());
    }

    let trimmed = current_remote.trim().trim_end_matches('/');
    if trimmed.starts_with('/') && trimmed.len() > 1 {
        let mut acc = String::new();
        for seg in trimmed.split('/').filter(|s| !s.is_empty()) {
            acc.push('/');
            acc.push_str(seg);
            if acc != trimmed {
                push(seg.to_string(), acc.clone());
            }
        }
    }

    presets
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_term_width_restores_full_width_when_preview_closed() {
        let sw = 1200.0;
        let split_w = AppState::split_term_width(sw, Some(0.46));
        let full_w = AppState::split_term_width(sw, None);
        assert!(split_w < full_w, "split width ({split_w}) should be smaller than full ({full_w})");
        assert!((full_w - sw).abs() < f32::EPSILON);
        assert!(split_w >= 220.0);
        // 极端窄窗口下也不应折叠为 0
        assert!(AppState::split_term_width(300.0, Some(0.72)) >= 135.0);
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn win_controls_do_not_overlap_tab_bar_buttons() {
        let sw = 1200.0;
        let mut bar = TabBar::new(TAB_BAR_HEIGHT);
        bar.window_controls_reserve = WIN_CONTROLS_W;
        bar.add_tab("powershell.exe");
        let btns = bar.button_layouts(sw);
        let right_edge = btns.iter().map(|b| b.x + b.w).fold(0.0_f32, f32::max);
        let win_start = sw - WIN_CONTROLS_W;
        assert!(
            right_edge <= win_start + f32::EPSILON,
            "toolbar right edge ({right_edge}) overlaps win controls start ({win_start})"
        );
        assert_eq!(AppState::hit_win_btn(win_start - 1.0, 18.0, sw), None);
        assert_eq!(
            AppState::hit_win_btn(win_start + 5.0, 18.0, sw),
            Some(WinBtn::Minimize)
        );
        assert_eq!(
            AppState::hit_win_btn(win_start + WIN_BTN_W + 5.0, 18.0, sw),
            Some(WinBtn::Maximize)
        );
        assert_eq!(
            AppState::hit_win_btn(win_start + WIN_BTN_W * 2.0 + 5.0, 18.0, sw),
            Some(WinBtn::Close)
        );
        assert_eq!(AppState::hit_win_btn(win_start + 5.0, TAB_BAR_HEIGHT, sw), None);
    }

    #[test]
    fn sftp_path_presets_include_drives_and_remote_parents() {
        let local = build_local_path_presets();
        assert!(!local.is_empty(), "expected at least one local preset");
        #[cfg(target_os = "windows")]
        assert!(
            local.iter().any(|(l, _)| l.ends_with(":\\")),
            "expected Windows drive root in local presets: {local:?}"
        );
        let remote = build_remote_path_presets("/var/www/app/current");
        assert!(remote.iter().any(|(_, p)| p == "/"));
        assert!(remote.iter().any(|(_, p)| p == "/var/www"));
        assert!(remote.iter().any(|(_, p)| p == "/var/www/app"));
    }
}
