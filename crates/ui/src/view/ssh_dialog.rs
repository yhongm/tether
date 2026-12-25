//! SSH 连接管理配置页面（左右双栏：左侧已保存连接列表 + 管理操作，右侧编辑表单）。

use tether_core::config::ConnectionEntry;
use tether_core::ssh::{AuthMethod, SshConfig};
use tether_render::quad::Quad;
use tether_render::{Color, Theme};

use crate::layout::{Align, FlexNode, LayoutResult, Padding, SizeSpec};
use crate::widget::{Button, List, Rect, TextInput, Toggle, WidgetKey, WidgetText};

/// SSH 管理页面布局槽位 ID。
mod slot {
    pub const DIALOG: usize = 0;
    pub const HEADER: usize = 1;
    pub const HEADER_DIV: usize = 2;
    pub const LEFT_LABEL: usize = 3;
    pub const SAVED_LIST: usize = 4;
    pub const BTN_NEW: usize = 5;
    pub const BTN_DELETE: usize = 6;
    pub const BTN_IMPORT: usize = 7;
    pub const BTN_EXPORT: usize = 8;
    pub const PANE_DIV: usize = 9;
    pub const RIGHT_LABEL: usize = 10;
    pub const ALIAS: usize = 11;
    pub const HOST: usize = 12;
    pub const PORT: usize = 13;
    pub const USER: usize = 14;
    pub const AUTH_TOGGLE: usize = 15;
    pub const KEYFILE: usize = 16;
    pub const BROWSE_BTN: usize = 17;
    pub const STATUS_LINE: usize = 18;
    pub const FOOTER_DIV: usize = 19;
    pub const FOOTER_HINT: usize = 20;
    pub const SAVE_BTN: usize = 21;
    pub const CONNECT_BTN: usize = 22;
    pub const CANCEL_BTN: usize = 23;
}

/// SSH 管理页面动作。
#[derive(Debug)]
pub enum SshAction {
    None,
    /// 保存并连接。携带 `(config, alias)`。
    Connect(SshConfig, String),
    /// 仅保存/更新配置到 `connections.toml`（不立即连接）。
    Save(SshConfig, String),
    /// 删除指定索引的已保存连接（app 同步持久化到 `connections.toml`）。
    Delete(usize),
    /// 打开文件选择器导入 SSH 连接 TOML。
    Import,
    /// 导出当前 SSH 连接列表到 TOML 文件。
    Export,
    /// 点击 "Browse..." 按钮打开 SSH 密钥文件选择器。
    Browse,
    Cancel,
}

/// SSH 连接管理页面状态。
pub struct SshDialogState {
    pub saved_list: List,
    pub alias_input: TextInput,
    pub host_input: TextInput,
    pub port_input: TextInput,
    pub user_input: TextInput,
    pub auth_toggle: Toggle,
    pub password_input: TextInput,
    pub keyfile_input: TextInput,
    pub new_btn: Button,
    pub delete_btn: Button,
    pub import_btn: Button,
    pub export_btn: Button,
    pub browse_btn: Button,
    pub save_btn: Button,
    pub connect_btn: Button,
    pub cancel_btn: Button,
    pub error_msg: Option<String>,
    pub status_msg: Option<String>,
    pub connecting: bool,
    saved_entries: Vec<ConnectionEntry>,
    /// 当前正在编辑的已保存条目索引；`None` 表示新建连接。
    selected_idx: Option<usize>,
    /// 当前聚焦: 0=list, 1=alias, 2=host, 3=port, 4=user, 5=toggle, 6=cred, 7=save, 8=connect, 9=cancel
    focus: usize,
    screen_w: f32,
    screen_h: f32,
    layout: LayoutResult,
}

impl SshDialogState {
    fn compute_dialog_rect(screen_w: f32, screen_h: f32) -> Rect {
        let dialog_w = (screen_w * 0.80)
            .clamp(680.0, 860.0)
            .min((screen_w - 24.0).max(380.0));
        let dialog_h = 520.0_f32.min((screen_h - 24.0).max(440.0));
        let dx = ((screen_w - dialog_w) * 0.5).max(8.0);
        let dy = ((screen_h - dialog_h) * 0.5).max(8.0);
        Rect::new(dx, dy, dialog_w, dialog_h)
    }

    fn solve_layout(screen_w: f32, screen_h: f32) -> LayoutResult {
        let dialog_rect = Self::compute_dialog_rect(screen_w, screen_h);
        let pad = 20.0;
        let input_h = 28.0;
        let small_btn_h = 28.0;

        let left_pane = FlexNode::col()
            .gap(8.0)
            .slot(slot::LEFT_LABEL, SizeSpec::Fixed(18.0))
            .slot(slot::SAVED_LIST, SizeSpec::Grow(1.0))
            .child(
                FlexNode::row()
                    .gap(8.0)
                    .slot(slot::BTN_NEW, SizeSpec::Grow(1.0))
                    .slot(slot::BTN_DELETE, SizeSpec::Grow(1.0)),
                SizeSpec::Fixed(small_btn_h),
            )
            .child(
                FlexNode::row()
                    .gap(8.0)
                    .slot(slot::BTN_IMPORT, SizeSpec::Grow(1.0))
                    .slot(slot::BTN_EXPORT, SizeSpec::Grow(1.0)),
                SizeSpec::Fixed(small_btn_h),
            );

        let right_pane = FlexNode::col()
            .gap(6.0)
            .slot(slot::RIGHT_LABEL, SizeSpec::Fixed(18.0))
            .spacer(SizeSpec::Fixed(16.0))
            .slot(slot::ALIAS, SizeSpec::Fixed(input_h))
            .spacer(SizeSpec::Fixed(18.0))
            .child(
                FlexNode::row()
                    .gap(10.0)
                    .slot(slot::HOST, SizeSpec::Grow(1.0))
                    .slot(slot::PORT, SizeSpec::Fixed(86.0)),
                SizeSpec::Fixed(input_h),
            )
            .spacer(SizeSpec::Fixed(18.0))
            .slot(slot::USER, SizeSpec::Fixed(input_h))
            .spacer(SizeSpec::Fixed(6.0))
            .slot(slot::AUTH_TOGGLE, SizeSpec::Fixed(input_h))
            .spacer(SizeSpec::Fixed(16.0))
            .child(
                FlexNode::row()
                    .gap(8.0)
                    .slot(slot::KEYFILE, SizeSpec::Grow(1.0))
                    .slot(slot::BROWSE_BTN, SizeSpec::Fixed(104.0)),
                SizeSpec::Fixed(input_h),
            )
            .spacer(SizeSpec::Grow(1.0))
            .slot(slot::STATUS_LINE, SizeSpec::Fixed(20.0));

        let body = FlexNode::row()
            .padding(Padding::new(14.0, pad, 12.0, pad))
            .gap(16.0)
            .child(left_pane, SizeSpec::Fixed(304.0))
            .slot(slot::PANE_DIV, SizeSpec::Fixed(1.0))
            .child(right_pane, SizeSpec::Grow(1.0));

        let tree = FlexNode::col()
            .id(slot::DIALOG)
            .slot(slot::HEADER, SizeSpec::Fixed(42.0))
            .slot(slot::HEADER_DIV, SizeSpec::Fixed(1.0))
            .child(body, SizeSpec::Grow(1.0))
            .slot(slot::FOOTER_DIV, SizeSpec::Fixed(1.0))
            .child(
                FlexNode::row()
                    .padding(Padding::xy(pad, 12.0))
                    .gap(10.0)
                    .align(Align::Center)
                    .slot_sized(slot::FOOTER_HINT, SizeSpec::Fixed(220.0), 20.0)
                    .spacer(SizeSpec::Grow(1.0))
                    .slot_sized(slot::SAVE_BTN, SizeSpec::Fixed(92.0), 30.0)
                    .slot_sized(slot::CONNECT_BTN, SizeSpec::Fixed(106.0), 30.0)
                    .slot_sized(slot::CANCEL_BTN, SizeSpec::Fixed(92.0), 30.0),
                SizeSpec::Fixed(54.0),
            );

        tree.solve(dialog_rect)
    }

    fn format_saved_items(entries: &[ConnectionEntry], list_w: f32) -> Vec<String> {
        let max_chars = ((list_w - 28.0) / 10.8).floor().max(12.0) as usize;
        entries
            .iter()
            .map(|e| {
                let kind = if e.key_file.is_some() { "key" } else { "pwd" };
                let label = format!("{} [{}]", e.name, kind);
                if label.chars().count() <= max_chars {
                    label
                } else {
                    let keep = max_chars.saturating_sub(3);
                    let mut out: String = label.chars().take(keep).collect();
                    out.push_str("...");
                    out
                }
            })
            .collect()
    }

    pub fn new(saved: &[ConnectionEntry], screen_w: f32, screen_h: f32) -> Self {
        let layout = Self::solve_layout(screen_w, screen_h);
        let list_rect = layout.get(slot::SAVED_LIST);
        let saved_items = Self::format_saved_items(saved, list_rect.w);

        let key_rect = layout.get(slot::KEYFILE);
        let browse_rect = layout.get(slot::BROWSE_BTN);
        let pw_rect = Rect::new(
            key_rect.x,
            key_rect.y,
            (browse_rect.x + browse_rect.w - key_rect.x).max(key_rect.w),
            key_rect.h,
        );

        let mut list = List::new(saved_items, list_rect);
        let selected_idx = if saved.is_empty() { None } else { Some(0) };
        list.selected = selected_idx;

        let mut state = Self {
            saved_list: list,
            alias_input: TextInput::new("Alias / Name", "prod-server", layout.get(slot::ALIAS)),
            host_input: TextInput::new("Host", "example.com", layout.get(slot::HOST)),
            port_input: TextInput::new("Port", "22", layout.get(slot::PORT)).with_value("22"),
            user_input: TextInput::new("User", "root", layout.get(slot::USER)),
            auth_toggle: Toggle::new("Use Key File", false, layout.get(slot::AUTH_TOGGLE)),
            password_input: TextInput::new("Password", "", pw_rect).with_password(true),
            keyfile_input: TextInput::new("Key File Path", "~/.ssh/id_rsa", key_rect),
            new_btn: Button::new("+ New", layout.get(slot::BTN_NEW)),
            delete_btn: Button::new("Delete", layout.get(slot::BTN_DELETE)),
            import_btn: Button::new("Import", layout.get(slot::BTN_IMPORT)),
            export_btn: Button::new("Export", layout.get(slot::BTN_EXPORT)),
            browse_btn: Button::new("Browse...", browse_rect),
            save_btn: Button::new("Save", layout.get(slot::SAVE_BTN)),
            connect_btn: Button::new("Connect", layout.get(slot::CONNECT_BTN)).primary(),
            cancel_btn: Button::new("Cancel", layout.get(slot::CANCEL_BTN)),
            error_msg: None,
            status_msg: None,
            connecting: false,
            saved_entries: saved.to_vec(),
            selected_idx,
            focus: if saved.is_empty() { 1 } else { 0 },
            screen_w,
            screen_h,
            layout,
        };
        if let Some(0) = selected_idx {
            state.select_saved(0);
        }
        state.delete_btn.enabled = selected_idx.is_some();
        state.apply_focus();
        state
    }

    /// 当外部（Save / Delete / Import）更新 `config.connections` 后刷新左侧列表。
    pub fn sync_saved_entries(&mut self, saved: &[ConnectionEntry], select: Option<usize>) {
        self.saved_entries = saved.to_vec();
        let items = Self::format_saved_items(&self.saved_entries, self.saved_list.rect.w);
        self.saved_list.set_items(items);
        let next_sel = match select {
            Some(i) if !self.saved_entries.is_empty() => Some(i.min(self.saved_entries.len() - 1)),
            _ if !self.saved_entries.is_empty() => Some(0),
            _ => None,
        };
        self.selected_idx = next_sel;
        self.saved_list.selected = next_sel;
        self.delete_btn.enabled = next_sel.is_some();
        if let Some(idx) = next_sel {
            self.select_saved(idx);
        } else {
            self.clear_form();
        }
    }

    pub fn set_status(&mut self, msg: impl Into<String>) {
        self.error_msg = None;
        self.status_msg = Some(msg.into());
    }

    pub fn set_error(&mut self, msg: impl Into<String>) {
        self.status_msg = None;
        self.error_msg = Some(msg.into());
    }

    fn clear_form(&mut self) {
        self.selected_idx = None;
        self.saved_list.selected = None;
        self.alias_input.set_value("");
        self.host_input.set_value("");
        self.port_input.set_value("22");
        self.user_input.set_value("");
        self.password_input.set_value("");
        self.keyfile_input.set_value("");
        self.auth_toggle.value = false;
        self.delete_btn.enabled = false;
        self.error_msg = None;
        self.status_msg = Some("New connection".to_string());
        self.focus = 1;
        self.apply_focus();
    }

    fn apply_focus(&mut self) {
        self.alias_input.focused = self.focus == 1;
        self.host_input.focused = self.focus == 2;
        self.port_input.focused = self.focus == 3;
        self.user_input.focused = self.focus == 4;
        self.password_input.focused = self.focus == 6 && !self.auth_toggle.value;
        self.keyfile_input.focused = self.focus == 6 && self.auth_toggle.value;
    }

    fn next_focus(&mut self) {
        self.focus = (self.focus + 1) % 10;
        self.apply_focus();
    }

    /// 处理字符输入。
    pub fn handle_char(&mut self, c: char) {
        match self.focus {
            1 => {
                self.alias_input.handle_char(c);
            }
            2 => {
                self.host_input.handle_char(c);
            }
            3 => {
                self.port_input.handle_char(c);
            }
            4 => {
                self.user_input.handle_char(c);
            }
            6 => {
                if self.auth_toggle.value {
                    self.keyfile_input.handle_char(c);
                } else {
                    self.password_input.handle_char(c);
                }
            }
            _ => {}
        }
    }

    /// 处理键盘输入。
    pub fn handle_key(&mut self, key: WidgetKey) -> SshAction {
        match key {
            WidgetKey::Escape => return SshAction::Cancel,
            WidgetKey::Tab => {
                if !self.connecting {
                    self.next_focus();
                }
                return SshAction::None;
            }
            WidgetKey::Enter => {
                if self.connecting {
                    return SshAction::None;
                }
                return match self.focus {
                    0 => {
                        if let Some(idx) = self.saved_list.selected {
                            self.select_saved(idx);
                        }
                        SshAction::None
                    }
                    5 => {
                        self.auth_toggle.value = !self.auth_toggle.value;
                        self.apply_focus();
                        SshAction::None
                    }
                    7 => self.build_save_action(),
                    8 => self.activate_connect(),
                    9 => SshAction::Cancel,
                    _ => SshAction::None,
                };
            }
            WidgetKey::Delete if self.focus == 0 => {
                if let Some(idx) = self.selected_idx {
                    return SshAction::Delete(idx);
                }
                return SshAction::None;
            }
            _ => {}
        }

        match self.focus {
            0 => {
                if self.saved_list.handle_key(key) {
                    if let Some(idx) = self.saved_list.selected {
                        self.select_saved(idx);
                    }
                }
            }
            1 => {
                self.alias_input.handle_key(key);
            }
            2 => {
                self.host_input.handle_key(key);
            }
            3 => {
                self.port_input.handle_key(key);
            }
            4 => {
                self.user_input.handle_key(key);
            }
            6 => {
                if self.auth_toggle.value {
                    self.keyfile_input.handle_key(key);
                } else {
                    self.password_input.handle_key(key);
                }
            }
            _ => {}
        }
        SshAction::None
    }

    pub fn handle_arrow(&mut self, up: bool) {
        if self.focus == 0 {
            self.saved_list.handle_arrow(up);
            if let Some(idx) = self.saved_list.selected {
                self.select_saved(idx);
            }
        }
    }

    pub fn handle_click(&mut self, x: f32, y: f32) -> SshAction {
        if self.connecting {
            return SshAction::None;
        }

        // 左栏管理按钮
        if self.new_btn.handle_click(x, y) {
            self.clear_form();
            return SshAction::None;
        }
        if self.delete_btn.handle_click(x, y) {
            if let Some(idx) = self.selected_idx {
                return SshAction::Delete(idx);
            }
            return SshAction::None;
        }
        if self.import_btn.handle_click(x, y) {
            return SshAction::Import;
        }
        if self.export_btn.handle_click(x, y) {
            return SshAction::Export;
        }

        // 底部按钮
        if self.save_btn.handle_click(x, y) {
            return self.build_save_action();
        }
        if self.connect_btn.handle_click(x, y) {
            return self.activate_connect();
        }
        if self.cancel_btn.handle_click(x, y) {
            return SshAction::Cancel;
        }
        if self.auth_toggle.value && self.browse_btn.handle_click(x, y) {
            return SshAction::Browse;
        }

        // 输入框
        if self.alias_input.handle_click(x, y) {
            self.focus = 1;
            self.apply_focus();
            return SshAction::None;
        }
        if self.host_input.handle_click(x, y) {
            self.focus = 2;
            self.apply_focus();
            return SshAction::None;
        }
        if self.port_input.handle_click(x, y) {
            self.focus = 3;
            self.apply_focus();
            return SshAction::None;
        }
        if self.user_input.handle_click(x, y) {
            self.focus = 4;
            self.apply_focus();
            return SshAction::None;
        }
        if self.auth_toggle.handle_click(x, y) {
            self.focus = 5;
            self.apply_focus();
            return SshAction::None;
        }
        if self.auth_toggle.value {
            if self.keyfile_input.handle_click(x, y) {
                self.focus = 6;
                self.apply_focus();
                return SshAction::None;
            }
        } else if self.password_input.handle_click(x, y) {
            self.focus = 6;
            self.apply_focus();
            return SshAction::None;
        }

        // 已保存连接列表
        if let Some(idx) = self.saved_list.handle_click(x, y) {
            self.focus = 0;
            self.select_saved(idx);
            self.apply_focus();
            return SshAction::None;
        }

        SshAction::None
    }

    pub fn handle_mouse_move(&mut self, x: f32, y: f32) {
        for btn in [
            &mut self.new_btn,
            &mut self.delete_btn,
            &mut self.import_btn,
            &mut self.export_btn,
            &mut self.browse_btn,
            &mut self.save_btn,
            &mut self.connect_btn,
            &mut self.cancel_btn,
        ] {
            btn.handle_mouse_move(x, y);
        }
    }

    fn select_saved(&mut self, idx: usize) {
        if let Some(entry) = self.saved_entries.get(idx) {
            self.selected_idx = Some(idx);
            self.saved_list.selected = Some(idx);
            self.delete_btn.enabled = true;
            self.alias_input.set_value(&entry.name);
            self.host_input.set_value(&entry.host);
            self.port_input.set_value(&entry.port.to_string());
            self.user_input.set_value(&entry.user);
            match entry.to_profile().auth {
                AuthMethod::KeyFile(path) => {
                    self.auth_toggle.value = true;
                    self.keyfile_input.set_value(&path.to_string_lossy());
                    self.password_input.set_value("");
                }
                AuthMethod::Password(pw) => {
                    self.auth_toggle.value = false;
                    self.password_input.set_value(&pw);
                    self.keyfile_input.set_value("");
                }
            }
            self.error_msg = None;
            self.status_msg = None;
        }
    }

    fn collect_config(&mut self, check_key_exists: bool) -> Option<(SshConfig, String)> {
        let host = self.host_input.value.trim().to_string();
        let port: u16 = self.port_input.value.trim().parse().unwrap_or(22);
        let user = self.user_input.value.trim().to_string();
        let raw_alias = self.alias_input.value.trim();
        let alias = if raw_alias.is_empty() {
            format!("{user}@{host}")
        } else {
            raw_alias.to_string()
        };

        if host.is_empty() {
            self.set_error("Host is required");
            return None;
        }
        if user.is_empty() {
            self.set_error("User is required");
            return None;
        }

        let auth = if self.auth_toggle.value {
            let key_path = self.keyfile_input.value.trim().to_string();
            if key_path.is_empty() {
                self.set_error("Key file path is required");
                return None;
            }
            let expanded = if key_path.starts_with('~') {
                if let Some(home) =
                    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))
                {
                    format!("{}{}", home.to_string_lossy(), &key_path[1..])
                } else {
                    key_path.clone()
                }
            } else {
                key_path.clone()
            };
            let path = std::path::PathBuf::from(expanded);
            if check_key_exists && !path.exists() {
                self.set_error(format!("Key file not found: {key_path}"));
                return None;
            }
            AuthMethod::KeyFile(path)
        } else {
            AuthMethod::Password(self.password_input.value.clone())
        };

        Some((SshConfig::new(&host, &user, auth).port(port), alias))
    }

    fn build_save_action(&mut self) -> SshAction {
        match self.collect_config(false) {
            Some((cfg, alias)) => SshAction::Save(cfg, alias),
            None => SshAction::None,
        }
    }

    fn activate_connect(&mut self) -> SshAction {
        if self.connecting {
            return SshAction::None;
        }
        match self.collect_config(true) {
            Some((cfg, alias)) => {
                self.connecting = true;
                self.error_msg = None;
                self.status_msg = Some("Connecting...".to_string());
                SshAction::Connect(cfg, alias)
            }
            None => SshAction::None,
        }
    }

    pub fn render(
        &self,
        theme: &Theme,
        screen_w: f32,
        screen_h: f32,
        font_size: f32,
    ) -> (Vec<Quad>, Vec<WidgetText>) {
        let _ = (self.screen_w, self.screen_h);
        let dialog = self.layout.get(slot::DIALOG);
        let header = self.layout.get(slot::HEADER);
        let header_div = self.layout.get(slot::HEADER_DIV);
        let left_label = self.layout.get(slot::LEFT_LABEL);
        let pane_div = self.layout.get(slot::PANE_DIV);
        let right_label = self.layout.get(slot::RIGHT_LABEL);
        let status_rect = self.layout.get(slot::STATUS_LINE);
        let footer_div = self.layout.get(slot::FOOTER_DIV);
        let footer_hint = self.layout.get(slot::FOOTER_HINT);

        let mut all_quads = Vec::new();
        let mut all_texts = Vec::new();

        // 遮罩
        all_quads.push(Quad::rect(
            0.0,
            0.0,
            screen_w,
            screen_h,
            Color([0.0, 0.0, 0.0, 0.56]),
        ));

        // SDF 柔阴影 + 圆角主面板 + 顶部 accent 细条
        all_quads.push(Quad::shadow(
            dialog.x,
            dialog.y + 10.0,
            dialog.w,
            dialog.h,
            Color([0.0, 0.0, 0.0, 0.65]),
            12.0,
            26.0,
        ));
        all_quads.push(Quad::panel(
            dialog.x,
            dialog.y,
            dialog.w,
            dialog.h,
            theme.dialog_bg,
            12.0,
            1.0,
            theme.dialog_border,
        ));
        all_quads.push(Quad::rounded(
            dialog.x + 20.0,
            dialog.y + 1.0,
            (dialog.w - 40.0).max(0.0),
            2.0,
            theme.tab_highlight,
            1.0,
        ));

        // 标题 + 右侧统计徽标
        all_texts.push(WidgetText {
            text: "SSH Connections".to_string(),
            x: header.x + 20.0,
            y: header.y + 10.0,
            color: theme.dialog_title,
            bold: true,
            max_width: None,
        });
        let badge = format!("{} saved", self.saved_entries.len());
        let badge_w = badge.len() as f32 * 9.8 + 8.0;
        all_texts.push(WidgetText {
            text: badge,
            x: (header.x + header.w - 20.0 - badge_w).max(header.x + 200.0),
            y: header.y + 11.0,
            color: theme.section_label,
            bold: false,
            max_width: None,
        });

        // 分隔线
        all_quads.push(Quad::rect(
            header_div.x + 1.0,
            header_div.y,
            (header_div.w - 2.0).max(0.0),
            header_div.h,
            theme.divider,
        ));
        all_quads.push(Quad::rect(
            pane_div.x,
            pane_div.y,
            pane_div.w,
            pane_div.h,
            theme.divider,
        ));
        all_quads.push(Quad::rect(
            footer_div.x + 1.0,
            footer_div.y,
            (footer_div.w - 2.0).max(0.0),
            footer_div.h,
            theme.divider,
        ));

        // 左栏：已保存列表 + 管理按钮
        all_texts.push(WidgetText {
            text: "SAVED PROFILES".to_string(),
            x: left_label.x,
            y: left_label.y,
            color: theme.section_label,
            bold: true,
            max_width: None,
        });
        let list_f = self.saved_list.render(theme);
        all_quads.extend(list_f.quads);
        all_texts.extend(list_f.texts);

        for btn in [
            &self.new_btn,
            &self.delete_btn,
            &self.import_btn,
            &self.export_btn,
        ] {
            let f = btn.render(theme);
            all_quads.extend(f.quads);
            all_texts.extend(f.texts);
        }

        // 右栏：配置表单
        all_texts.push(WidgetText {
            text: if self.selected_idx.is_some() {
                "EDIT CONNECTION"
            } else {
                "NEW CONNECTION"
            }
            .to_string(),
            x: right_label.x,
            y: right_label.y,
            color: theme.section_label,
            bold: true,
            max_width: None,
        });

        for inp in [
            &self.alias_input,
            &self.host_input,
            &self.port_input,
            &self.user_input,
        ] {
            let f = inp.render(theme, font_size);
            all_quads.extend(f.quads);
            all_texts.extend(f.texts);
        }

        let tf = self.auth_toggle.render(theme);
        all_quads.extend(tf.quads);
        all_texts.extend(tf.texts);

        if self.auth_toggle.value {
            let kf = self.keyfile_input.render(theme, font_size);
            all_quads.extend(kf.quads);
            all_texts.extend(kf.texts);
            let bf = self.browse_btn.render(theme);
            all_quads.extend(bf.quads);
            all_texts.extend(bf.texts);
        } else {
            let pf = self.password_input.render(theme, font_size);
            all_quads.extend(pf.quads);
            all_texts.extend(pf.texts);
        }

        // 状态/错误提示
        if let Some(ref err) = self.error_msg {
            all_texts.push(WidgetText {
                text: err.clone(),
                x: status_rect.x,
                y: status_rect.y,
                color: Color([0.98, 0.42, 0.46, 1.0]),
                bold: false,
                max_width: Some(status_rect.w.max(120.0)),
            });
        } else if let Some(ref msg) = self.status_msg {
            all_texts.push(WidgetText {
                text: msg.clone(),
                x: status_rect.x,
                y: status_rect.y,
                color: theme.tab_highlight,
                bold: false,
                max_width: Some(status_rect.w.max(120.0)),
            });
        }

        // 底部栏
        all_texts.push(WidgetText {
            text: "Tab: Next   Del: Remove   Esc: Close".to_string(),
            x: footer_hint.x,
            y: footer_hint.y,
            color: theme.section_label,
            bold: false,
            max_width: None,
        });
        for btn in [&self.save_btn, &self.connect_btn, &self.cancel_btn] {
            let f = btn.render(theme);
            all_quads.extend(f.quads);
            all_texts.extend(f.texts);
        }

        (all_quads, all_texts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn select_saved_decrypts_password_and_preserves_key_path() {
        let pwd_entry = ConnectionEntry::from_credentials(
            "pwd-host".to_string(),
            "10.0.0.1".to_string(),
            22,
            "alice".to_string(),
            None,
            Some("s3cr3t!".to_string()),
        );
        let key_entry = ConnectionEntry::from_credentials(
            "key-host".to_string(),
            "10.0.0.2".to_string(),
            2222,
            "bob".to_string(),
            Some("C:/keys/id_ed25519".to_string()),
            None,
        );
        let mut dialog = SshDialogState::new(&[pwd_entry, key_entry], 1024.0, 768.0);

        dialog.select_saved(0);
        assert_eq!(dialog.alias_input.value, "pwd-host");
        assert!(!dialog.auth_toggle.value);
        assert_eq!(dialog.password_input.value, "s3cr3t!");
        assert_eq!(dialog.keyfile_input.value, "");

        dialog.select_saved(1);
        assert_eq!(dialog.alias_input.value, "key-host");
        assert!(dialog.auth_toggle.value);
        assert_eq!(dialog.keyfile_input.value, "C:/keys/id_ed25519");
        assert_eq!(dialog.password_input.value, "");
    }

    #[test]
    fn delete_button_and_sync_update_list() {
        let e1 = ConnectionEntry::from_credentials(
            "one".into(),
            "1.1.1.1".into(),
            22,
            "root".into(),
            None,
            Some("pw".into()),
        );
        let e2 = ConnectionEntry::from_credentials(
            "two".into(),
            "2.2.2.2".into(),
            22,
            "ubuntu".into(),
            None,
            Some("pw2".into()),
        );
        let mut dialog = SshDialogState::new(&[e1, e2.clone()], 1024.0, 768.0);
        assert!(dialog.delete_btn.enabled);
        let r = dialog.delete_btn.rect;
        assert!(matches!(dialog.handle_click(r.x + 10.0, r.y + 10.0), SshAction::Delete(0)));

        dialog.sync_saved_entries(&[e2], Some(0));
        assert_eq!(dialog.saved_list.items.len(), 1);
        assert_eq!(dialog.alias_input.value, "two");

        dialog.sync_saved_entries(&[], None);
        assert!(!dialog.delete_btn.enabled);
        assert!(dialog.saved_list.items.is_empty());
    }
}
