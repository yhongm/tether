//! 设置面板（基于声明式 Flexbox 布局引擎 `crate::layout`）。

use tether_core::config::AppearanceConfig;
use tether_render::quad::Quad;
use tether_render::{Color, Theme};

use crate::layout::{Align, FlexNode, LayoutResult, Padding, SizeSpec};
use crate::widget::{Button, Dropdown, DropdownEvent, List, Rect, TextInput, WidgetKey, WidgetText};

/// 设置面板布局槽位 ID。
mod slot {
    pub const DIALOG: usize = 0;
    pub const HEADER: usize = 1;
    pub const HEADER_DIV: usize = 2;
    pub const THEME_LABEL: usize = 3;
    pub const THEME_LIST: usize = 4;
    pub const PALETTE_LABEL: usize = 5;
    pub const PALETTE_BAR: usize = 6;
    pub const FG_LABEL: usize = 7;
    pub const FG_BAR: usize = 8;
    pub const TERM_DIV: usize = 9;
    pub const TERM_LABEL: usize = 10;
    pub const FONT_SIZE: usize = 11;
    pub const SCROLL_SPEED: usize = 12;
    pub const OPACITY: usize = 13;
    pub const BACKDROP: usize = 14;
    pub const FONTS_DIV: usize = 15;
    pub const FONTS_LABEL: usize = 16;
    pub const ASCII_FONT: usize = 17;
    pub const CJK_FONT: usize = 18;
    pub const FOOTER_DIV: usize = 19;
    pub const FOOTER_HINT: usize = 20;
    pub const BTN_APPLY: usize = 21;
    pub const BTN_CANCEL: usize = 22;
    pub const BTN_AI: usize = 23;
}

/// 设置面板动作。
#[derive(Debug)]
pub enum SettingsAction {
    None,
    Apply(AppearanceConfig),
    Close,
    /// 打开 AI 提供商设置弹窗（OpenAI 兼容 / Anthropic Claude）。
    OpenAiConfig,
    /// 实时预览主题（传入主题索引）。
    PreviewTheme(usize),
    /// 实时预览透明度（0.0-1.0）。
    PreviewOpacity(f32),
    /// 实时预览毛玻璃材质（"none" | "acrylic" | "mica"）。
    PreviewBackdrop(String),
    /// 实时预览色板选出的窗口底色。
    PreviewBg(Color),
    /// 实时预览色板选出的终端默认字体颜色。
    PreviewFg(Color),
}

const PALETTE_SWATCH_COUNT: usize = 11;
const PALETTE_SWATCH_GAP: f32 = 6.0;
const PALETTE_SWATCH_MIN_W: f32 = 10.0;

fn palette_swatch_width(bar_w: f32) -> f32 {
    ((bar_w - PALETTE_SWATCH_GAP * (PALETTE_SWATCH_COUNT as f32 - 1.0))
        / PALETTE_SWATCH_COUNT as f32)
        .max(PALETTE_SWATCH_MIN_W)
}

fn palette_swatch_rect(bar: Rect, idx: usize) -> Rect {
    let swatch_w = palette_swatch_width(bar.w);
    Rect::new(
        bar.x + idx as f32 * (swatch_w + PALETTE_SWATCH_GAP),
        bar.y,
        swatch_w,
        bar.h,
    )
}

fn hit_palette_swatch(bar: Rect, x: f32, y: f32) -> Option<usize> {
    (0..PALETTE_SWATCH_COUNT).find(|&i| palette_swatch_rect(bar, i).contains(x, y))
}

/// 设置面板状态。
pub struct SettingsState {
    pub theme_list: List,
    pub font_size_input: TextInput,
    pub scroll_speed_input: TextInput,
    pub opacity_input: TextInput,
    /// 毛玻璃背景材质下拉选择器（"none" | "acrylic" | "mica"）。
    pub backdrop_dropdown: Dropdown,
    /// ASCII 等宽字体下拉选择器（从系统字体枚举）。
    pub ascii_font_dropdown: Dropdown,
    /// CJK 字体下拉选择器（从系统字体枚举）。
    pub cjk_font_dropdown: Dropdown,
    pub apply_btn: Button,
    pub cancel_btn: Button,
    pub ai_btn: Button,
    /// 当前聚焦的 widget:
    /// 0=theme_list, 1=font_size, 2=scroll_speed, 3=opacity,
    /// 4=backdrop, 5=ascii_font, 6=cjk_font, 7=apply, 8=cancel
    focus: usize,
    original_theme_idx: usize,
    original_opacity: f32,
    original_backdrop: String,
    original_ascii_font: String,
    original_cjk_font: String,
    original_bg_color: String,
    original_fg_color: String,
    /// 当前色板选中的底色；空表示跟随主题 default_bg。
    bg_color: String,
    /// 当前色板选中的字体前景色；空表示跟随主题 default_fg。
    fg_color: String,
    selected_swatch: usize,
    selected_fg_swatch: usize,
    /// 打开面板时的屏幕尺寸（frozen，避免 resize 时背景与控件脱节）。
    screen_w: f32,
    screen_h: f32,
    /// 求解后的缓存布局。
    layout: LayoutResult,
}

impl SettingsState {
    fn compute_dialog_rect(screen_w: f32, screen_h: f32) -> Rect {
        let dialog_w = (screen_w * 0.62)
            .clamp(540.0, 700.0)
            .min((screen_w - 24.0).max(320.0));
        let dialog_h = 620.0_f32.min((screen_h - 24.0).max(480.0));
        let dx = ((screen_w - dialog_w) * 0.5).max(8.0);
        let dy = ((screen_h - dialog_h) * 0.5).max(8.0);
        Rect::new(dx, dy, dialog_w, dialog_h)
    }

    fn solve_layout(screen_w: f32, screen_h: f32, theme_count: usize) -> LayoutResult {
        let dialog_rect = Self::compute_dialog_rect(screen_w, screen_h);
        let list_h = ((theme_count as f32) * 24.0 + 4.0).clamp(96.0, 148.0);
        let input_h = 28.0;
        let label_offset = 18.0;
        let pad_x = 24.0;

        let tree = FlexNode::col()
            .id(slot::DIALOG)
            // 标题栏（全宽）
            .slot(slot::HEADER, SizeSpec::Fixed(40.0))
            .slot(slot::HEADER_DIV, SizeSpec::Fixed(1.0))
            // 主体内容区
            .child(
                FlexNode::col()
                    .padding(Padding::new(10.0, pad_x, 12.0, pad_x))
                    .gap(8.0)
                    // THEME
                    .slot(slot::THEME_LABEL, SizeSpec::Fixed(18.0))
                    .slot(slot::THEME_LIST, SizeSpec::Fixed(list_h))
                    // 底色色板条（label + 11 个色块同行）
                    .child(
                        FlexNode::row()
                            .gap(10.0)
                            .align(Align::Center)
                            .slot_sized(slot::PALETTE_LABEL, SizeSpec::Fixed(76.0), 18.0)
                            .slot_sized(slot::PALETTE_BAR, SizeSpec::Grow(1.0), 18.0),
                        SizeSpec::Fixed(22.0),
                    )
                    // 字体前景色色板条（label + 11 个色块同行）
                    .child(
                        FlexNode::row()
                            .gap(10.0)
                            .align(Align::Center)
                            .slot_sized(slot::FG_LABEL, SizeSpec::Fixed(76.0), 18.0)
                            .slot_sized(slot::FG_BAR, SizeSpec::Grow(1.0), 18.0),
                        SizeSpec::Fixed(22.0),
                    )
                    .spacer(SizeSpec::Fixed(4.0))
                    .slot(slot::TERM_DIV, SizeSpec::Fixed(1.0))
                    // TERMINAL
                    .slot(slot::TERM_LABEL, SizeSpec::Fixed(18.0))
                    .spacer(SizeSpec::Fixed(label_offset - 6.0))
                    .child(
                        FlexNode::row()
                            .gap(12.0)
                            .slot(slot::FONT_SIZE, SizeSpec::Grow(1.0))
                            .slot(slot::SCROLL_SPEED, SizeSpec::Grow(1.0))
                            .slot(slot::OPACITY, SizeSpec::Grow(1.0))
                            .slot(slot::BACKDROP, SizeSpec::Grow(1.1)),
                        SizeSpec::Fixed(input_h),
                    )
                    .spacer(SizeSpec::Fixed(4.0))
                    .slot(slot::FONTS_DIV, SizeSpec::Fixed(1.0))
                    // FONTS（下拉选择器）
                    .slot(slot::FONTS_LABEL, SizeSpec::Fixed(18.0))
                    .spacer(SizeSpec::Fixed(label_offset - 6.0))
                    .slot(slot::ASCII_FONT, SizeSpec::Fixed(input_h))
                    .spacer(SizeSpec::Fixed(label_offset + 2.0))
                    .slot(slot::CJK_FONT, SizeSpec::Fixed(input_h))
                    .spacer(SizeSpec::Grow(1.0)),
                SizeSpec::Grow(1.0),
            )
            // 底部栏（全宽）
            .slot(slot::FOOTER_DIV, SizeSpec::Fixed(1.0))
            .child(
                FlexNode::row()
                    .padding(Padding::xy(pad_x, 12.0))
                    .gap(12.0)
                    .align(Align::Center)
                    .slot_sized(slot::FOOTER_HINT, SizeSpec::Fixed(180.0), 20.0)
                    .spacer(SizeSpec::Grow(1.0))
                    .slot_sized(slot::BTN_AI, SizeSpec::Fixed(104.0), 30.0)
                    .slot_sized(slot::BTN_APPLY, SizeSpec::Fixed(96.0), 30.0)
                    .slot_sized(slot::BTN_CANCEL, SizeSpec::Fixed(96.0), 30.0),
                SizeSpec::Fixed(54.0),
            );

        tree.solve(dialog_rect)
    }

    pub fn new(config: &AppearanceConfig, screen_w: f32, screen_h: f32) -> Self {
        let theme_names: Vec<String> = Theme::names().iter().map(|n| n.to_string()).collect();
        let theme_idx = Theme::names()
            .iter()
            .position(|n| *n == config.theme)
            .unwrap_or(0);
        let layout = Self::solve_layout(screen_w, screen_h, theme_names.len());

        let mut theme_list = List::new(theme_names, layout.get(slot::THEME_LIST));
        theme_list.selected = Some(theme_idx);

        let backdrop_options = vec![
            "none".to_string(),
            "acrylic".to_string(),
            "mica".to_string(),
        ];
        let mut backdrop_dropdown =
            Dropdown::new("Backdrop", backdrop_options, layout.get(slot::BACKDROP));
        backdrop_dropdown.set_selected_value(&config.backdrop);

        let ascii_fonts = tether_render::list_monospace_fonts();
        let cjk_fonts = tether_render::list_cjk_fonts();

        let mut ascii_font_dropdown =
            Dropdown::new("ASCII Font", ascii_fonts, layout.get(slot::ASCII_FONT));
        if ascii_font_dropdown
            .options
            .iter()
            .any(|o| o.eq_ignore_ascii_case(&config.ascii_font))
        {
            ascii_font_dropdown.set_selected_value(&config.ascii_font);
        }
        // 位于面板下半区，向上展开避免超出弹窗底部边界
        ascii_font_dropdown.open_upward = true;

        let mut cjk_font_dropdown =
            Dropdown::new("CJK Font", cjk_fonts, layout.get(slot::CJK_FONT));
        cjk_font_dropdown.set_selected_value(&config.cjk_font);
        cjk_font_dropdown.open_upward = true;

        let mut state = Self {
            theme_list,
            font_size_input: TextInput::new("Font", "16", layout.get(slot::FONT_SIZE))
                .with_value(&config.font_size.to_string()),
            scroll_speed_input: TextInput::new("Scroll", "0", layout.get(slot::SCROLL_SPEED))
                .with_value(&config.scroll_speed.to_string()),
            opacity_input: TextInput::new("Opacity %", "100", layout.get(slot::OPACITY))
                .with_value(&((config.opacity * 100.0).round() as i32).to_string()),
            backdrop_dropdown,
            ascii_font_dropdown,
            cjk_font_dropdown,
            apply_btn: Button::new("Apply", layout.get(slot::BTN_APPLY)).primary(),
            cancel_btn: Button::new("Cancel", layout.get(slot::BTN_CANCEL)),
            ai_btn: Button::new("AI...", layout.get(slot::BTN_AI)),
            focus: 0,
            original_theme_idx: theme_idx,
            original_opacity: config.opacity,
            original_backdrop: config.backdrop.clone(),
            original_ascii_font: config.ascii_font.clone(),
            original_cjk_font: config.cjk_font.clone(),
            original_bg_color: config.bg_color.clone(),
            original_fg_color: config.fg_color.clone(),
            bg_color: config.bg_color.clone(),
            fg_color: config.fg_color.clone(),
            selected_swatch: 0,
            selected_fg_swatch: 1,
            screen_w,
            screen_h,
            layout,
        };
        state.sync_selected_swatch();
        state
    }

    fn sync_selected_swatch(&mut self) {
        let swatches = Theme::by_index(self.theme_list.selected.unwrap_or(self.original_theme_idx))
            .palette_swatches();
        if let Some(bg) = Color::from_hex(&self.bg_color) {
            self.selected_swatch = swatches
                .iter()
                .position(|c| c.to_hex() == bg.to_hex())
                .unwrap_or(0);
        } else {
            self.selected_swatch = 0;
        }
        if let Some(fg) = Color::from_hex(&self.fg_color) {
            self.selected_fg_swatch = swatches
                .iter()
                .position(|c| c.to_hex() == fg.to_hex())
                .unwrap_or(1);
        } else {
            self.selected_fg_swatch = 1;
        }
    }

    fn select_theme(&mut self, idx: usize) -> SettingsAction {
        self.theme_list.selected = Some(idx);
        // 换主题后底色/字体色均回到新主题默认
        self.bg_color.clear();
        self.fg_color.clear();
        self.selected_swatch = 0;
        self.selected_fg_swatch = 1;
        SettingsAction::PreviewTheme(idx)
    }

    fn select_fg_swatch(&mut self, idx: usize) -> SettingsAction {
        let theme = Theme::by_index(self.theme_list.selected.unwrap_or(self.original_theme_idx));
        let swatches = theme.palette_swatches();
        let color = swatches[idx];
        self.selected_fg_swatch = idx;
        self.fg_color = if idx == 1 {
            String::new()
        } else {
            color.to_hex()
        };
        SettingsAction::PreviewFg(if idx == 1 { theme.default_fg } else { color })
    }

    fn select_swatch(&mut self, idx: usize) -> SettingsAction {
        let theme = Theme::by_index(self.theme_list.selected.unwrap_or(self.original_theme_idx));
        let swatches = theme.palette_swatches();
        let Some(color) = swatches.get(idx).copied() else {
            return SettingsAction::None;
        };
        self.selected_swatch = idx;
        self.bg_color = if idx == 0 {
            String::new()
        } else {
            color.to_hex()
        };
        SettingsAction::PreviewBg(if idx == 0 { theme.default_bg } else { color })
    }

    pub fn original_ascii_font(&self) -> &str {
        &self.original_ascii_font
    }

    pub fn original_cjk_font(&self) -> &str {
        &self.original_cjk_font
    }

    pub fn original_opacity(&self) -> f32 {
        self.original_opacity
    }

    pub fn original_backdrop(&self) -> &str {
        &self.original_backdrop
    }

    pub fn original_bg_color(&self) -> &str {
        &self.original_bg_color
    }

    pub fn original_fg_color(&self) -> &str {
        &self.original_fg_color
    }

    fn apply_focus(&mut self) {
        self.font_size_input.focused = self.focus == 1;
        self.scroll_speed_input.focused = self.focus == 2;
        self.opacity_input.focused = self.focus == 3;
        self.backdrop_dropdown.focused = self.focus == 4;
        self.ascii_font_dropdown.focused = self.focus == 5;
        self.cjk_font_dropdown.focused = self.focus == 6;
        if self.focus != 4 {
            self.backdrop_dropdown.close();
        }
        if self.focus != 5 {
            self.ascii_font_dropdown.close();
        }
        if self.focus != 6 {
            self.cjk_font_dropdown.close();
        }
    }

    fn next_focus(&mut self) {
        self.focus = (self.focus + 1) % 9;
        self.apply_focus();
    }

    pub fn has_open_dropdown(&self) -> bool {
        self.backdrop_dropdown.expanded
            || self.ascii_font_dropdown.expanded
            || self.cjk_font_dropdown.expanded
    }

    /// 处理字符输入（opacity 输入框实时预览）。
    pub fn handle_char(&mut self, c: char) -> SettingsAction {
        match self.focus {
            1 => {
                self.font_size_input.handle_char(c);
            }
            2 => {
                self.scroll_speed_input.handle_char(c);
            }
            3 => {
                self.opacity_input.handle_char(c);
                let pct: f32 = self.opacity_input.value.trim().parse().unwrap_or(100.0);
                return SettingsAction::PreviewOpacity((pct.clamp(20.0, 100.0)) / 100.0);
            }
            _ => {}
        }
        SettingsAction::None
    }

    /// 处理键盘输入。展开的下拉框优先消费方向键 / Enter / Esc。
    pub fn handle_key(&mut self, key: WidgetKey) -> SettingsAction {
        if self.backdrop_dropdown.expanded {
            let ev = self.backdrop_dropdown.handle_key(key);
            if let DropdownEvent::Changed(_) = ev {
                return SettingsAction::PreviewBackdrop(
                    self.backdrop_dropdown.selected_value().to_string(),
                );
            }
            if ev != DropdownEvent::None {
                return SettingsAction::None;
            }
        }
        if self.ascii_font_dropdown.expanded {
            let ev = self.ascii_font_dropdown.handle_key(key);
            if ev != DropdownEvent::None {
                return SettingsAction::None;
            }
        }
        if self.cjk_font_dropdown.expanded {
            let ev = self.cjk_font_dropdown.handle_key(key);
            if ev != DropdownEvent::None {
                return SettingsAction::None;
            }
        }

        match key {
            WidgetKey::Escape => return SettingsAction::Close,
            WidgetKey::Tab => {
                self.next_focus();
                return SettingsAction::None;
            }
            WidgetKey::Enter => match self.focus {
                0 => {
                    if let Some(idx) = self.theme_list.selected {
                        return self.select_theme(idx);
                    }
                    return SettingsAction::None;
                }
                4 => {
                    self.backdrop_dropdown.handle_key(WidgetKey::Enter);
                    return SettingsAction::None;
                }
                5 => {
                    self.ascii_font_dropdown.handle_key(WidgetKey::Enter);
                    return SettingsAction::None;
                }
                6 => {
                    self.cjk_font_dropdown.handle_key(WidgetKey::Enter);
                    return SettingsAction::None;
                }
                7 => return self.activate_apply(),
                8 => return SettingsAction::Close,
                _ => return SettingsAction::None,
            },
            _ => {}
        }

        match self.focus {
            0 => {
                if self.theme_list.handle_key(key) {
                    if let Some(idx) = self.theme_list.selected {
                        return self.select_theme(idx);
                    }
                }
            }
            1 => {
                self.font_size_input.handle_key(key);
            }
            2 => {
                self.scroll_speed_input.handle_key(key);
            }
            3 => {
                self.opacity_input.handle_key(key);
                let pct: f32 = self.opacity_input.value.trim().parse().unwrap_or(100.0);
                return SettingsAction::PreviewOpacity((pct.clamp(20.0, 100.0)) / 100.0);
            }
            4 => {
                self.backdrop_dropdown.handle_key(key);
            }
            5 => {
                self.ascii_font_dropdown.handle_key(key);
            }
            6 => {
                self.cjk_font_dropdown.handle_key(key);
            }
            _ => {}
        }
        SettingsAction::None
    }

    /// 处理鼠标滚轮（展开的字体下拉框可滚动列表）。
    pub fn handle_scroll(&mut self, delta_y: f32) -> bool {
        if self.backdrop_dropdown.expanded {
            return self.backdrop_dropdown.handle_scroll(delta_y);
        }
        if self.ascii_font_dropdown.expanded {
            return self.ascii_font_dropdown.handle_scroll(delta_y);
        }
        if self.cjk_font_dropdown.expanded {
            return self.cjk_font_dropdown.handle_scroll(delta_y);
        }
        false
    }

    /// 处理鼠标点击。展开的下拉框最先拦截点击，防止穿透误点 Apply/Cancel。
    pub fn handle_click(&mut self, x: f32, y: f32) -> SettingsAction {
        if self.backdrop_dropdown.expanded {
            if let DropdownEvent::Changed(_) = self.backdrop_dropdown.handle_click(x, y) {
                return SettingsAction::PreviewBackdrop(
                    self.backdrop_dropdown.selected_value().to_string(),
                );
            }
            return SettingsAction::None;
        }
        if self.ascii_font_dropdown.expanded {
            self.ascii_font_dropdown.handle_click(x, y);
            return SettingsAction::None;
        }
        if self.cjk_font_dropdown.expanded {
            self.cjk_font_dropdown.handle_click(x, y);
            return SettingsAction::None;
        }

        if self.backdrop_dropdown.handle_click(x, y) != DropdownEvent::None {
            self.focus = 4;
            self.apply_focus();
            return SettingsAction::None;
        }
        if self.ascii_font_dropdown.handle_click(x, y) != DropdownEvent::None {
            self.focus = 5;
            self.apply_focus();
            return SettingsAction::None;
        }
        if self.cjk_font_dropdown.handle_click(x, y) != DropdownEvent::None {
            self.focus = 6;
            self.apply_focus();
            return SettingsAction::None;
        }

        if self.ai_btn.handle_click(x, y) {
            return SettingsAction::OpenAiConfig;
        }
        if self.apply_btn.handle_click(x, y) {
            return self.activate_apply();
        }
        if self.cancel_btn.handle_click(x, y) {
            return SettingsAction::Close;
        }

        if self.font_size_input.handle_click(x, y) {
            self.focus = 1;
            self.apply_focus();
            return SettingsAction::None;
        }
        if self.scroll_speed_input.handle_click(x, y) {
            self.focus = 2;
            self.apply_focus();
            return SettingsAction::None;
        }
        if self.opacity_input.handle_click(x, y) {
            self.focus = 3;
            self.apply_focus();
            return SettingsAction::None;
        }
        if let Some(idx) = self.theme_list.handle_click(x, y) {
            self.focus = 0;
            self.apply_focus();
            return self.select_theme(idx);
        }
        if let Some(idx) = hit_palette_swatch(self.layout.get(slot::PALETTE_BAR), x, y) {
            return self.select_swatch(idx);
        }
        if let Some(idx) = hit_palette_swatch(self.layout.get(slot::FG_BAR), x, y) {
            return self.select_fg_swatch(idx);
        }

        SettingsAction::None
    }

    pub fn handle_mouse_move(&mut self, x: f32, y: f32) {
        self.backdrop_dropdown.handle_mouse_move(x, y);
        self.ascii_font_dropdown.handle_mouse_move(x, y);
        self.cjk_font_dropdown.handle_mouse_move(x, y);
        self.ai_btn.handle_mouse_move(x, y);
        self.apply_btn.handle_mouse_move(x, y);
        self.cancel_btn.handle_mouse_move(x, y);
    }

    fn activate_apply(&mut self) -> SettingsAction {
        let font_size: f32 = self.font_size_input.value.trim().parse().unwrap_or(16.0);
        let scroll_speed: usize = self.scroll_speed_input.value.trim().parse().unwrap_or(0);
        let opacity_pct: f32 = self.opacity_input.value.trim().parse().unwrap_or(100.0);
        let opacity = (opacity_pct.clamp(20.0, 100.0)) / 100.0;
        let theme_name = Theme::names()
            .get(self.theme_list.selected.unwrap_or(self.original_theme_idx))
            .unwrap_or(&"dark")
            .to_string();

        let ascii_font = {
            let s = self.ascii_font_dropdown.selected_value().trim();
            if s.is_empty() {
                tether_render::DEFAULT_ASCII_FONT.to_string()
            } else {
                s.to_string()
            }
        };
        let cjk_font = {
            let s = self.cjk_font_dropdown.selected_value().trim();
            if s.is_empty() {
                tether_render::DEFAULT_CJK_FONT.to_string()
            } else {
                s.to_string()
            }
        };

        let backdrop = {
            let s = self.backdrop_dropdown.selected_value().trim();
            if s.is_empty() {
                "acrylic".to_string()
            } else {
                s.to_string()
            }
        };

        SettingsAction::Apply(AppearanceConfig {
            theme: theme_name,
            font_size: font_size.clamp(8.0, 32.0),
            scroll_speed: scroll_speed.clamp(0, 50),
            opacity,
            backdrop,
            ascii_font,
            cjk_font,
            bg_color: self.bg_color.clone(),
            fg_color: self.fg_color.clone(),
        })
    }

    /// 渲染面板本体。展开的下拉列表由 `render_popups` 单独输出。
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
        let theme_label = self.layout.get(slot::THEME_LABEL);
        let pal_label = self.layout.get(slot::PALETTE_LABEL);
        let pal_bar = self.layout.get(slot::PALETTE_BAR);
        let fg_label = self.layout.get(slot::FG_LABEL);
        let fg_bar = self.layout.get(slot::FG_BAR);
        let term_div = self.layout.get(slot::TERM_DIV);
        let term_label = self.layout.get(slot::TERM_LABEL);
        let fonts_div = self.layout.get(slot::FONTS_DIV);
        let fonts_label = self.layout.get(slot::FONTS_LABEL);
        let footer_div = self.layout.get(slot::FOOTER_DIV);
        let footer_hint = self.layout.get(slot::FOOTER_HINT);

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

        // 现代柔阴影 + 圆角对话框面板 + 顶部微妙 accent 条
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

        // 标题 + 右侧主题徽标
        all_texts.push(WidgetText {
            text: "Settings".to_string(),
            x: header.x + 24.0,
            y: header.y + 11.0,
            color: theme.dialog_title,
            bold: true,
            max_width: None,
        });
        let selected_idx = self.theme_list.selected.unwrap_or(self.original_theme_idx);
        let selected_name = Theme::names().get(selected_idx).copied().unwrap_or("dark");
        let badge = format!("Theme: {selected_name}");
        let badge_w = badge.len() as f32 * 9.8 + 4.0;
        all_texts.push(WidgetText {
            text: badge,
            x: (header.x + header.w - 24.0 - badge_w).max(header.x + 140.0),
            y: header.y + 11.0,
            color: theme.section_label,
            bold: false,
            max_width: None,
        });
        all_quads.push(Quad::rect(
            header_div.x + 1.0,
            header_div.y,
            (header_div.w - 2.0).max(0.0),
            header_div.h,
            theme.divider,
        ));

        // THEME 分区
        all_texts.push(WidgetText {
            text: "THEME".to_string(),
            x: theme_label.x,
            y: theme_label.y,
            color: theme.section_label,
            bold: true,
            max_width: None,
        });
        let tf = self.theme_list.render(theme);
        all_quads.extend(tf.quads);
        all_texts.extend(tf.texts);

        // Bg Color 与 Fg Color 标签及各自 11 色块（由 FlexNode 精确切分，绝不重叠）
        all_texts.push(WidgetText {
            text: "Bg Color".to_string(),
            x: pal_label.x,
            y: pal_label.y,
            color: theme.section_label,
            bold: false,
            max_width: None,
        });
        let swatches = Theme::by_index(selected_idx).palette_swatches();
        for (i, c) in swatches.iter().enumerate() {
            let rect = palette_swatch_rect(pal_bar, i);
            let selected = i == self.selected_swatch;
            all_quads.push(Quad::panel(
                rect.x,
                rect.y,
                rect.w,
                rect.h,
                *c,
                4.0,
                if selected { 2.0 } else { 1.0 },
                if selected {
                    theme.tab_highlight
                } else {
                    theme.dialog_border
                },
            ));
        }

        all_texts.push(WidgetText {
            text: "Fg Color".to_string(),
            x: fg_label.x,
            y: fg_label.y,
            color: theme.section_label,
            bold: false,
            max_width: None,
        });
        for (i, c) in swatches.iter().enumerate() {
            let rect = palette_swatch_rect(fg_bar, i);
            let selected = i == self.selected_fg_swatch;
            all_quads.push(Quad::panel(
                rect.x,
                rect.y,
                rect.w,
                rect.h,
                *c,
                4.0,
                if selected { 2.0 } else { 1.0 },
                if selected {
                    theme.tab_highlight
                } else {
                    theme.dialog_border
                },
            ));
        }

        // TERMINAL 分区
        all_quads.push(Quad::rect(
            term_div.x,
            term_div.y,
            term_div.w,
            term_div.h,
            theme.divider,
        ));
        all_texts.push(WidgetText {
            text: "TERMINAL".to_string(),
            x: term_label.x,
            y: term_label.y,
            color: theme.section_label,
            bold: true,
            max_width: None,
        });
        for inp in [
            &self.font_size_input,
            &self.scroll_speed_input,
            &self.opacity_input,
        ] {
            let f = inp.render(theme, font_size);
            all_quads.extend(f.quads);
            all_texts.extend(f.texts);
        }
        let bf = self.backdrop_dropdown.render_closed(theme);
        all_quads.extend(bf.quads);
        all_texts.extend(bf.texts);

        // FONTS 分区（下拉选择器收起态）
        all_quads.push(Quad::rect(
            fonts_div.x,
            fonts_div.y,
            fonts_div.w,
            fonts_div.h,
            theme.divider,
        ));
        all_texts.push(WidgetText {
            text: "FONTS".to_string(),
            x: fonts_label.x,
            y: fonts_label.y,
            color: theme.section_label,
            bold: true,
            max_width: None,
        });
        let af = self.ascii_font_dropdown.render_closed(theme);
        all_quads.extend(af.quads);
        all_texts.extend(af.texts);
        let cf = self.cjk_font_dropdown.render_closed(theme);
        all_quads.extend(cf.quads);
        all_texts.extend(cf.texts);

        // 底部栏
        all_quads.push(Quad::rect(
            footer_div.x + 1.0,
            footer_div.y,
            (footer_div.w - 2.0).max(0.0),
            footer_div.h,
            theme.divider,
        ));
        all_texts.push(WidgetText {
            text: "Tab: Next  Esc: Cancel".to_string(),
            x: footer_hint.x,
            y: footer_hint.y,
            color: theme.section_label,
            bold: false,
            max_width: None,
        });
        let ai_f = self.ai_btn.render(theme);
        all_quads.extend(ai_f.quads);
        all_texts.extend(ai_f.texts);
        let apply_f = self.apply_btn.render(theme);
        all_quads.extend(apply_f.quads);
        all_texts.extend(apply_f.texts);
        let cancel_f = self.cancel_btn.render(theme);
        all_quads.extend(cancel_f.quads);
        all_texts.extend(cancel_f.texts);

        (all_quads, all_texts)
    }

    /// 下拉列表单独成层，避免被面板文字盖住。
    pub fn render_popups(&self, theme: &Theme) -> (Vec<Quad>, Vec<WidgetText>) {
        let mut quads = Vec::new();
        let mut texts = Vec::new();
        for popup in [
            self.backdrop_dropdown.render_popup(theme),
            self.ascii_font_dropdown.render_popup(theme),
            self.cjk_font_dropdown.render_popup(theme),
        ] {
            quads.extend(popup.quads);
            texts.extend(popup.texts);
        }
        (quads, texts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_renders_all_sections_and_palette_swatches() {
        let cfg = AppearanceConfig::default();
        let state = SettingsState::new(&cfg, 1024.0, 768.0);
        let (quads, texts) = state.render(&Theme::CATPPUCCIN_MOCHA, 1024.0, 768.0, 16.0);
        assert!(quads.len() >= 20, "expected swatches + chrome + widgets, got {}", quads.len());
        assert!(texts.iter().any(|t| t.text == "THEME"));
        assert!(texts.iter().any(|t| t.text == "TERMINAL"));
        assert!(texts.iter().any(|t| t.text == "FONTS"));
        assert!(texts.iter().any(|t| t.text == "Bg Color"));
        assert!(texts.iter().any(|t| t.text == "Fg Color"));
        let (popup_quads, _) = state.render_popups(&Theme::CATPPUCCIN_MOCHA);
        assert!(popup_quads.is_empty());
    }

    #[test]
    fn settings_palette_click_selects_swatch_after_theme_change() {
        let cfg = AppearanceConfig::default();
        let mut state = SettingsState::new(&cfg, 1024.0, 768.0);
        state.theme_list.selected = Some(1);
        let action = state.handle_click(
            state.theme_list.rect.x + 8.0,
            state.theme_list.rect.y + 8.0 + 24.0,
        );
        assert!(matches!(action, SettingsAction::PreviewTheme(1)));
        assert!(state.bg_color.is_empty());

        let bar = state.layout.get(slot::PALETTE_BAR);
        let red = palette_swatch_rect(bar, 3);
        let action = state.handle_click(red.x + 2.0, red.y + 2.0);
        match action {
            SettingsAction::PreviewBg(color) => {
                assert_eq!(color.to_hex(), Theme::LIGHT.palette_swatches()[3].to_hex());
            }
            other => panic!("expected PreviewBg, got {other:?}"),
        }
        assert_eq!(state.selected_swatch, 3);
        assert!(!state.bg_color.is_empty());

        let fg_bar = state.layout.get(slot::FG_BAR);
        let fg_sw = palette_swatch_rect(fg_bar, 4);
        let fg_action = state.handle_click(fg_sw.x + 2.0, fg_sw.y + 2.0);
        match fg_action {
            SettingsAction::PreviewFg(color) => {
                assert_eq!(color.to_hex(), Theme::LIGHT.palette_swatches()[4].to_hex());
            }
            other => panic!("expected PreviewFg, got {other:?}"),
        }
        assert_eq!(state.selected_fg_swatch, 4);
        assert!(!state.fg_color.is_empty());
    }

    #[test]
    fn settings_font_dropdown_popup_is_opaque() {
        let cfg = AppearanceConfig::default();
        let mut state = SettingsState::new(&cfg, 1024.0, 768.0);
        let dd_rect = state.ascii_font_dropdown.rect;
        state.handle_click(dd_rect.x + 10.0, dd_rect.y + 10.0);
        let (quads, texts) = state.render_popups(&Theme::LIGHT);
        assert!(!texts.is_empty());
        assert!(
            quads.iter().any(|q| q.color.0[3] >= 0.99 && q.w > 40.0 && q.h > 20.0),
            "dropdown popup background must stay opaque"
        );
        let (panel_quads, panel_texts) = state.render(&Theme::LIGHT, 1024.0, 768.0, 16.0);
        assert!(!panel_quads.is_empty());
        assert!(panel_texts.iter().any(|t| t.text == "FONTS"));
    }

    #[test]
    fn settings_font_dropdown_opens_and_swallows_outside_clicks() {
        let cfg = AppearanceConfig::default();
        let mut state = SettingsState::new(&cfg, 1024.0, 768.0);
        let dd_rect = state.ascii_font_dropdown.rect;
        state.handle_click(dd_rect.x + 10.0, dd_rect.y + 10.0);
        assert!(state.ascii_font_dropdown.expanded);

        // 展开时点击 Apply 位置只应关闭下拉框，不得直接提交 Close/Apply
        let apply_rect = state.apply_btn.rect;
        let action = state.handle_click(apply_rect.x + 10.0, apply_rect.y + 10.0);
        assert!(matches!(action, SettingsAction::None));
        assert!(!state.ascii_font_dropdown.expanded);
    }

    #[test]
    fn settings_preserves_theme_selection_when_tabbing_to_fonts() {
        let cfg = AppearanceConfig::default();
        let mut state = SettingsState::new(&cfg, 1024.0, 768.0);
        state.theme_list.selected = Some(2);
        for _ in 0..5 {
            state.handle_key(WidgetKey::Tab);
        }
        assert_eq!(state.focus, 5);
        assert_eq!(state.theme_list.selected, Some(2));
        state.handle_key(WidgetKey::Enter);
        assert!(state.ascii_font_dropdown.expanded);
    }
}
