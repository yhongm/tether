//! Overlay 状态机 + 异步事件类型。
//!
//! Overlay 是覆盖在终端 grid 之上的 UI 层（SSH 对话框、设置面板、文件选择器、Toast）。
//! 文件传输已迁移到独立 Tab，Mermaid 图表也是独立 Tab（见 `FileTransferTab` / `MermaidDiagramTab`）。
//! 同时定义异步 session 创建 / 错误 / 传输进度事件通过 mpsc channel 传回 App 的消息类型。

use std::sync::Arc;

use tether_core::session::Session;
use tether_core::transfer::TransferEvent;
use tether_ui::{FilePickerState, MermaidView, SettingsState, SshDialogState};

/// 终端内搜索浮层状态（Ctrl+Shift+S 触发）。
pub struct SearchState {
    pub input: tether_ui::TextInput,
    pub matches: Vec<tether_core::terminal::grid::SearchMatch>,
    pub current: usize,
    pub case_sensitive: bool,
}

/// AI 提供商配置弹窗状态（支持 OpenAI 兼容与 Anthropic Claude 原生双协议）。
pub struct AiConfigState {
    /// `0` = OpenAI Compatible, `1` = Anthropic Claude
    pub provider_idx: usize,
    pub base_url: tether_ui::TextInput,
    pub model: tether_ui::TextInput,
    pub api_key: tether_ui::TextInput,
    pub context_lines: tether_ui::TextInput,
    pub temperature: tether_ui::TextInput,
    pub max_tokens: tether_ui::TextInput,
    pub system_prompt: tether_ui::TextInput,
    /// `0` = provider, `1` = base_url, `2` = model, `3` = api_key,
    /// `4` = context_lines, `5` = temperature, `6` = max_tokens, `7` = system_prompt
    pub focus: usize,
    /// 悬停按钮下标：`0=OpenAI`, `1=Anthropic`, `2=Save`, `3=Cancel`, `4=Test`
    pub hover_btn: Option<usize>,
}

impl AiConfigState {
    pub fn from_config(cfg: &tether_core::config::AiConfig) -> Self {
        let provider_idx = match tether_core::ai::AiProviderKind::from_str_lossy(&cfg.provider) {
            tether_core::ai::AiProviderKind::Anthropic => 1,
            tether_core::ai::AiProviderKind::OpenAi => 0,
        };
        let mut base_url = tether_ui::TextInput::new(
            "Base URL",
            "https://api.openai.com/v1",
            tether_ui::Rect::new(0.0, 0.0, 420.0, 28.0),
        );
        base_url.set_value(&cfg.base_url);
        let mut model = tether_ui::TextInput::new(
            "Model",
            "gpt-4o-mini / deepseek-chat / claude-sonnet-4-20250514",
            tether_ui::Rect::new(0.0, 0.0, 420.0, 28.0),
        );
        model.set_value(&cfg.model);
        let key_ph = if cfg.api_key_encrypted.is_empty() {
            "sk-... (or env OPENAI_API_KEY / ANTHROPIC_API_KEY)"
        } else {
            "saved encrypted; enter new key to replace"
        };
        let mut api_key = tether_ui::TextInput::new(
            "API Key (leave blank to keep existing)",
            key_ph,
            tether_ui::Rect::new(0.0, 0.0, 420.0, 28.0),
        );
        api_key.password = true;
        let mut context_lines = tether_ui::TextInput::new(
            "Context Lines",
            "50",
            tether_ui::Rect::new(0.0, 0.0, 120.0, 28.0),
        );
        context_lines.set_value(&cfg.context_lines.to_string());
        let mut temperature = tether_ui::TextInput::new(
            "Temperature",
            "0.2",
            tether_ui::Rect::new(0.0, 0.0, 120.0, 28.0),
        );
        temperature.set_value(&format!("{:.2}", cfg.temperature));
        let mut max_tokens = tether_ui::TextInput::new(
            "Max Tokens",
            "2048",
            tether_ui::Rect::new(0.0, 0.0, 120.0, 28.0),
        );
        max_tokens.set_value(&cfg.max_tokens.to_string());
        let mut system_prompt = tether_ui::TextInput::new(
            "System Prompt (optional extra instructions)",
            "e.g. Reply in Chinese; prefer PowerShell syntax",
            tether_ui::Rect::new(0.0, 0.0, 420.0, 28.0),
        );
        system_prompt.set_value(&cfg.system_prompt);
        base_url.focused = true;
        Self {
            provider_idx,
            base_url,
            model,
            api_key,
            context_lines,
            temperature,
            max_tokens,
            system_prompt,
            focus: 1,
            hover_btn: None,
        }
    }

    pub fn set_provider(&mut self, idx: usize) {
        let clamped = idx.min(1);
        if self.provider_idx == clamped {
            return;
        }
        self.provider_idx = clamped;
        let kind = if self.provider_idx == 1 {
            tether_core::ai::AiProviderKind::Anthropic
        } else {
            tether_core::ai::AiProviderKind::OpenAi
        };
        self.base_url.set_value(kind.default_base_url());
        self.model.set_value(kind.default_model());
    }

    pub fn sync_focus(&mut self) {
        self.base_url.focused = self.focus == 1;
        self.model.focused = self.focus == 2;
        self.api_key.focused = self.focus == 3;
        self.context_lines.focused = self.focus == 4;
        self.temperature.focused = self.focus == 5;
        self.max_tokens.focused = self.focus == 6;
        self.system_prompt.focused = self.focus == 7;
    }

    pub fn active_input_mut(&mut self) -> Option<&mut tether_ui::TextInput> {
        match self.focus {
            1 => Some(&mut self.base_url),
            2 => Some(&mut self.model),
            3 => Some(&mut self.api_key),
            4 => Some(&mut self.context_lines),
            5 => Some(&mut self.temperature),
            6 => Some(&mut self.max_tokens),
            7 => Some(&mut self.system_prompt),
            _ => None,
        }
    }

    pub fn toggle_provider(&mut self) {
        self.provider_idx = 1 - self.provider_idx;
        let kind = if self.provider_idx == 1 {
            tether_core::ai::AiProviderKind::Anthropic
        } else {
            tether_core::ai::AiProviderKind::OpenAi
        };
        self.base_url.set_value(kind.default_base_url());
        self.model.set_value(kind.default_model());
    }
}

/// Overlay 状态机。
#[allow(nonstandard_style)]
pub enum Overlay {
    Hidden,
    SshDialog(SshDialogState),
    SettingsPanel(SettingsState),
    /// 文件选择器（保留兼容；文件选择已切换至系统原生 `rfd::FileDialog`）
    #[allow(dead_code)]
    FilePicker(FilePickerState),
    /// 终端内搜索条（Ctrl+Shift+S 触发）
    Search(SearchState),
    /// AI Agent 命令/提问输入浮层（Ctrl+Shift+A / Cmd+Shift+A 触发）
    AiPrompt(tether_ui::TextInput),
    /// AI 提供商配置弹窗（OpenAI 兼容 / Anthropic 原生双协议）
    AiConfig(AiConfigState),
    /// Mermaid 文件路径输入提示（保留供单元测试；交互已切换至系统原生文件选择器）
    #[allow(dead_code)]
    MermaidPathPrompt(tether_ui::TextInput),
    /// Mermaid 源码 inline editor（用户在 shell 输入 `mermaid` 后弹出，多行输入后回车提交）
    MermaidInlineEditor(tether_ui::MultiLineInput),
    /// SFTP 新建文件夹名称输入弹窗
    SftpMkdirPrompt {
        tab_id: usize,
        input: tether_ui::TextInput,
    },
    /// SFTP 重命名弹窗
    SftpRenamePrompt {
        tab_id: usize,
        is_remote: bool,
        old_name: String,
        input: tether_ui::TextInput,
    },
    /// SFTP 删除确认弹窗
    SftpDeleteConfirm {
        tab_id: usize,
        is_remote: bool,
        name: String,
        is_dir: bool,
    },
    /// SFTP 目录/磁盘快速切换弹窗（支持可编辑路径输入框 + 盘符/常用目录一键直切）
    SftpPathPicker {
        tab_id: usize,
        is_remote: bool,
        input: tether_ui::TextInput,
        presets: Vec<(String, String)>,
        hover_preset: Option<usize>,
        hover_btn: Option<usize>, // 0=Go, 1=Cancel
    },
    /// 屏幕底部居中显示的提示信息，`shown_at` 用于 4 秒后自动消失。
    /// SSH 连接失败等异步错误通过 `PendingMsg::Error` 推到这里。
    Toast {
        message: String,
        shown_at: std::time::Instant,
    },
}

pub struct SessionEntry {
    /// `Arc<Session>` 让 Session 能 clone 进 tokio task（比如 SFCP 异步打开）。
    pub session: Arc<Session>,
    /// 终端事件接收端（独立于 Session，因为 try_recv 需要 &mut）。
    pub events_rx: tokio::sync::mpsc::UnboundedReceiver<tether_core::terminal::driver::TerminalEvent>,
    pub tab_id: usize,
    /// 当前正在输入但未 Enter 的命令缓冲（仅用于检测 `mermaid` 之类的 tether 命令）。
    /// printable char 追加；Enter 清空或拦截；Backspace 删除。
    pub input_line_buffer: String,
}

/// 文件传输独立 Tab。
/// 每个 SSH 会话最多有一个对应的 FileTransferTab；mock 模式下 owner_session_id = None。
pub struct FileTransferTab {
    /// 与 TabBar 中对应 tab 的 id 一致，用于路由。
    pub tab_id: usize,
    /// 归属 SSH session id；mock 模式为 None。
    pub owner_session_id: Option<uuid::Uuid>,
    /// mock 模式：直接走 std::fs，不经过 SFTP。
    pub mock: bool,
    /// UI 状态（双栏 + 队列 + 进度条）。
    pub state: tether_ui::FileTransferState,
}

/// Mermaid 图表预览独立 Tab。
pub struct MermaidDiagramTab {
    pub tab_id: usize,
    /// 源文件路径（保留供错误提示 / 重新加载）。
    #[allow(dead_code)]
    pub path: std::path::PathBuf,
    pub view: MermaidView,
}

/// 异步创建的 session 通过这个 channel 传回 App。
pub struct PendingSession {
    pub session: Arc<Session>,
    pub events_rx: tokio::sync::mpsc::UnboundedReceiver<tether_core::terminal::driver::TerminalEvent>,
    pub title: String,
}

/// 异步事件的统一枚举。
pub enum PendingMsg {
    Session(PendingSession),
    Error(String),
    /// 文件传输进度事件
    TransferUpdate(TransferEvent),
    /// SFCP 客户端准备好（handshake 完成），用于打开文件传输 Tab
    SftpReady {
        session_id: uuid::Uuid,
        client: Arc<russh_sftp::client::SftpSession>,
    },
    /// 远端目录列表就绪（异步 read_dir 完成）。
    /// `tab_id` 标识该列表归属哪个 FileTransferTab。
    RemoteListReady {
        tab_id: usize,
        path: String,
        entries: Vec<tether_ui::FsEntry>,
    },
    /// 远端目录创建完成，触发自动刷新
    MkdirDone {
        tab_id: usize,
        session_id: uuid::Uuid,
        remote_dir: String,
        created_path: String,
    },
    /// SFTP 操作完成提示并触发目录刷新
    SftpOpDone {
        tab_id: usize,
        session_id: uuid::Uuid,
        remote_dir: String,
        message: String,
    },
    /// `connections.toml` 外部变更后热重载的新配置
    ConfigReloaded(tether_core::config::Config),
    /// 右侧分屏预览文件变更后自动热重载
    PreviewReloaded {
        path: std::path::PathBuf,
        content: String,
    },
    /// AI 请求成功返回结构化结果
    AiReplyReady {
        title: String,
        reply: tether_core::ai::AiReply,
        user_msg: String,
    },
    /// AI 请求失败
    AiError(String),
}
