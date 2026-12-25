//! 颜色 + 主题。

use tether_core::terminal::cell::Color as CoreColor;

#[derive(Clone, Copy, Debug)]
pub struct Color(pub [f32; 4]); // RGBA 0-1

impl Color {
    pub const BLACK: Self = Self([0.0, 0.0, 0.0, 1.0]);
    pub const WHITE: Self = Self([1.0, 1.0, 1.0, 1.0]);
    pub const RED: Self = Self([1.0, 0.0, 0.0, 1.0]);
    pub const GREEN: Self = Self([0.0, 1.0, 0.0, 1.0]);
    pub const BLUE: Self = Self([0.0, 0.0, 1.0, 1.0]);
    pub const TRANSPARENT: Self = Self([0.0, 0.0, 0.0, 0.0]);
    // Tab 栏主题色
    pub const TAB_BG: Self = Self([0.12, 0.12, 0.12, 1.0]);
    pub const TAB_ACTIVE: Self = Self([0.18, 0.18, 0.18, 1.0]);
    pub const TAB_HIGHLIGHT: Self = Self([0.0, 0.48, 0.8, 1.0]);
    pub const TAB_TEXT: Self = Self([0.8, 0.8, 0.8, 1.0]);
    pub const TAB_TEXT_ACTIVE: Self = Self([1.0, 1.0, 1.0, 1.0]);

    /// 从 CoreColor (0x00RRGGBB) 构造 render Color。
    pub fn from_core(c: CoreColor) -> Self {
        let r = ((c.0 >> 16) & 0xFF) as f32 / 255.0;
        let g = ((c.0 >> 8) & 0xFF) as f32 / 255.0;
        let b = (c.0 & 0xFF) as f32 / 255.0;
        Self([r, g, b, 1.0])
    }

    /// sRGB 分量转 Linear 色彩空间（用于 sRGB surface 的 `LoadOp::Clear` 与着色器）。
    pub fn srgb_to_linear(c: f32) -> f32 {
        let c = c.clamp(0.0, 1.0);
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }

    /// 转为 wgpu::Color（带 sRGB → Linear 转换，匹配 sRGB surface）。
    pub fn to_wgpu(self) -> wgpu::Color {
        wgpu::Color {
            r: Self::srgb_to_linear(self.0[0]) as f64,
            g: Self::srgb_to_linear(self.0[1]) as f64,
            b: Self::srgb_to_linear(self.0[2]) as f64,
            a: self.0[3] as f64,
        }
    }

    /// 返回透明增强或按系数缩放 alpha 后的新颜色。
    pub fn with_alpha(self, alpha: f32) -> Self {
        Self([self.0[0], self.0[1], self.0[2], alpha.clamp(0.0, 1.0)])
    }

    /// 转为 CoreColor (0x00RRGGBB)。
    pub fn to_core(self) -> CoreColor {
        let r = (self.0[0] * 255.0).round().clamp(0.0, 255.0) as u32;
        let g = (self.0[1] * 255.0).round().clamp(0.0, 255.0) as u32;
        let b = (self.0[2] * 255.0).round().clamp(0.0, 255.0) as u32;
        CoreColor((r << 16) | (g << 8) | b)
    }

    pub fn luma(self) -> f32 {
        0.299 * self.0[0] + 0.587 * self.0[1] + 0.114 * self.0[2]
    }

    /// 解析 `#RRGGBB` / `RRGGBB`，失败返回 None。
    pub fn from_hex(s: &str) -> Option<Self> {
        let hex = s.trim().trim_start_matches('#');
        if hex.len() != 6 {
            return None;
        }
        let n = u32::from_str_radix(hex, 16).ok()?;
        Some(Self::from_core(CoreColor(n)))
    }

    pub fn to_hex(self) -> String {
        let c = self.to_core();
        format!("#{:06X}", c.0 & 0x00FF_FFFF)
    }
}

/// 主题配色方案。
#[derive(Clone, Copy, Debug)]
pub struct Theme {
    // UI chrome
    pub bg: Color,
    pub tab_bg: Color,
    pub tab_active: Color,
    pub tab_highlight: Color,
    pub tab_text: Color,
    pub tab_text_active: Color,
    /// Tab 栏分隔线色
    pub tab_divider: Color,
    /// Tab hover 背景（非 active tab 鼠标悬停时的浅色背景）
    pub tab_hover: Color,
    /// 对话框 / 右键菜单的背景色。设计目标是与 default_bg 有清晰对比但不刺眼
    /// —— 暗色主题用稍亮一档，深灰带蓝；亮色主题用纯白带浅灰阴影。
    /// 统一给 settings / ssh dialog / file picker / context menu 共用，保证视觉一致。
    pub dialog_bg: Color,
    /// 对话框边框色（与 dialog_bg 同色系但更深 / 更亮，让 dialog 边界清晰可见）
    pub dialog_border: Color,
    /// 对话框标题文字色
    pub dialog_title: Color,
    /// 对话框内分区标题色（如 "Appearance"、"Connection" 等 section header）
    pub section_label: Color,
    /// 对话框内分隔线色
    pub divider: Color,
    /// 输入框边框色（未聚焦）
    pub input_border: Color,
    /// 输入框聚焦时的高亮边框色
    pub input_focus_border: Color,
    /// 输入框背景色
    pub input_bg: Color,
    /// 主按钮（Apply/Connect 等确认动作）背景色
    pub btn_primary: Color,
    /// 主按钮 hover 背景
    pub btn_primary_hover: Color,
    /// 次按钮（Cancel 等取消动作）背景色
    pub btn_secondary: Color,
    /// 次按钮 hover 背景
    pub btn_secondary_hover: Color,
    /// 右键菜单 / 子菜单专用背景（比 dialog_bg 略亮，让菜单"浮"在 dialog 之上）
    pub menu_bg: Color,
    /// 菜单 hover 高亮色
    pub menu_hover: Color,
    // 终端 grid
    pub default_fg: Color,
    pub default_bg: Color,
    pub cursor_color: Color,
    /// ANSI 16 色: 0-7 标准色, 8-15 亮色
    pub ansi: [CoreColor; 16],
}

impl Theme {
    pub const DARK: Self = Self {
        // 现代深邃蓝黑（Zed / Ghostty 风格）：修复 sRGB→Linear 后呈现丝绒暗色层次
        bg: Color([0.075, 0.080, 0.102, 1.0]),
        tab_bg: Color([0.051, 0.055, 0.071, 1.0]),
        tab_active: Color([0.118, 0.125, 0.161, 1.0]),
        tab_highlight: Color([0.220, 0.620, 0.980, 1.0]),
        tab_text: Color([0.560, 0.590, 0.660, 1.0]),
        tab_text_active: Color([0.945, 0.955, 0.985, 1.0]),
        tab_divider: Color([0.155, 0.165, 0.210, 1.0]),
        tab_hover: Color([0.095, 0.102, 0.132, 1.0]),
        dialog_bg: Color([0.102, 0.110, 0.141, 1.0]),
        dialog_border: Color([0.225, 0.245, 0.305, 1.0]),
        dialog_title: Color([0.950, 0.960, 0.990, 1.0]),
        section_label: Color([0.540, 0.575, 0.660, 1.0]),
        divider: Color([0.180, 0.195, 0.245, 1.0]),
        input_border: Color([0.215, 0.235, 0.295, 1.0]),
        input_focus_border: Color([0.220, 0.620, 0.980, 1.0]),
        input_bg: Color([0.068, 0.074, 0.096, 1.0]),
        btn_primary: Color([0.165, 0.530, 0.940, 1.0]),
        btn_primary_hover: Color([0.245, 0.610, 0.990, 1.0]),
        btn_secondary: Color([0.155, 0.168, 0.212, 1.0]),
        btn_secondary_hover: Color([0.210, 0.226, 0.282, 1.0]),
        menu_bg: Color([0.125, 0.135, 0.175, 1.0]),
        menu_hover: Color([0.220, 0.620, 0.980, 0.24]),
        default_fg: Color([0.865, 0.885, 0.925, 1.0]),
        default_bg: Color([0.075, 0.080, 0.102, 1.0]),
        cursor_color: Color([0.220, 0.620, 0.980, 1.0]),
        ansi: [
            CoreColor(0x1E2028),
            CoreColor(0xF7768E),
            CoreColor(0x73DACA),
            CoreColor(0xE0AF68),
            CoreColor(0x56A0F5),
            CoreColor(0xC084FC),
            CoreColor(0x38BDF8),
            CoreColor(0xCDD6F4),
            CoreColor(0x5C6378),
            CoreColor(0xFF8DA3),
            CoreColor(0x94E8D9),
            CoreColor(0xF5C97E),
            CoreColor(0x7CB7FF),
            CoreColor(0xD8B4FE),
            CoreColor(0x7DD3FC),
            CoreColor(0xF1F5FF),
        ],
    };

    pub const LIGHT: Self = Self {
        bg: Color([0.95, 0.95, 0.95, 1.0]),
        tab_bg: Color([0.88, 0.88, 0.89, 1.0]),
        tab_active: Color([0.97, 0.97, 0.98, 1.0]),
        tab_highlight: Color([0.0, 0.48, 0.8, 1.0]),
        tab_text: Color([0.40, 0.40, 0.42, 1.0]),
        tab_text_active: Color([0.05, 0.05, 0.08, 1.0]),
        tab_divider: Color([0.82, 0.82, 0.83, 1.0]),
        tab_hover: Color([0.93, 0.93, 0.94, 1.0]),
        dialog_bg: Color([0.99, 0.99, 0.99, 1.0]),
        dialog_border: Color([0.78, 0.80, 0.82, 1.0]),
        dialog_title: Color([0.10, 0.10, 0.12, 1.0]),
        section_label: Color([0.45, 0.47, 0.50, 1.0]),
        divider: Color([0.90, 0.90, 0.92, 1.0]),
        input_border: Color([0.80, 0.82, 0.84, 1.0]),
        input_focus_border: Color([0.0, 0.48, 0.8, 1.0]),
        input_bg: Color([0.97, 0.97, 0.98, 1.0]),
        btn_primary: Color([0.0, 0.45, 0.78, 1.0]),
        btn_primary_hover: Color([0.0, 0.52, 0.88, 1.0]),
        btn_secondary: Color([0.92, 0.93, 0.94, 1.0]),
        btn_secondary_hover: Color([0.88, 0.89, 0.91, 1.0]),
        menu_bg: Color([0.97, 0.97, 0.97, 1.0]),
        menu_hover: Color([0.0, 0.48, 0.8, 0.20]),
        default_fg: Color([0.15, 0.15, 0.15, 1.0]),
        default_bg: Color([0.95, 0.95, 0.95, 1.0]),
        cursor_color: Color([0.15, 0.15, 0.15, 1.0]),
        ansi: [
            CoreColor(0x000000),
            CoreColor(0xAA0000),
            CoreColor(0x008800),
            CoreColor(0x888800),
            CoreColor(0x0000AA),
            CoreColor(0xAA00AA),
            CoreColor(0x008888),
            CoreColor(0x888888),
            CoreColor(0x444444),
            CoreColor(0xDD0000),
            CoreColor(0x00BB00),
            CoreColor(0xBDBD00),
            CoreColor(0x0000DD),
            CoreColor(0xDD00DD),
            CoreColor(0x00BDBD),
            CoreColor(0xBDBDBD),
        ],
    };

    pub const SOLARIZED_DARK: Self = Self {
        bg: Color([0.0, 0.17, 0.21, 1.0]),
        tab_bg: Color([0.02, 0.14, 0.18, 1.0]),
        tab_active: Color([0.03, 0.21, 0.26, 1.0]),
        tab_highlight: Color([0.15, 0.55, 0.58, 1.0]),
        tab_text: Color([0.51, 0.58, 0.59, 1.0]),
        tab_text_active: Color([0.83, 0.87, 0.82, 1.0]),
        tab_divider: Color([0.01, 0.10, 0.14, 1.0]),
        tab_hover: Color([0.04, 0.19, 0.23, 1.0]),
        dialog_bg: Color([0.04, 0.23, 0.27, 1.0]),
        dialog_border: Color([0.10, 0.32, 0.36, 1.0]),
        dialog_title: Color([0.93, 0.93, 0.87, 1.0]),
        section_label: Color([0.65, 0.71, 0.72, 1.0]),
        divider: Color([0.08, 0.28, 0.32, 1.0]),
        input_border: Color([0.12, 0.35, 0.39, 1.0]),
        input_focus_border: Color([0.15, 0.55, 0.58, 1.0]),
        input_bg: Color([0.03, 0.20, 0.24, 1.0]),
        btn_primary: Color([0.15, 0.55, 0.58, 1.0]),
        btn_primary_hover: Color([0.20, 0.62, 0.65, 1.0]),
        btn_secondary: Color([0.07, 0.27, 0.31, 1.0]),
        btn_secondary_hover: Color([0.10, 0.33, 0.37, 1.0]),
        menu_bg: Color([0.07, 0.27, 0.31, 1.0]),
        menu_hover: Color([0.15, 0.55, 0.58, 0.35]),
        default_fg: Color([0.83, 0.87, 0.82, 1.0]),
        default_bg: Color([0.0, 0.17, 0.21, 1.0]),
        cursor_color: Color([0.83, 0.87, 0.82, 1.0]),
        ansi: [
            CoreColor(0x073642),
            CoreColor(0xDC322F),
            CoreColor(0x859900),
            CoreColor(0xB58900),
            CoreColor(0x268BD2),
            CoreColor(0xD33682),
            CoreColor(0x2AA198),
            CoreColor(0xEEE8D5),
            CoreColor(0x002B36),
            CoreColor(0xCB4B16),
            CoreColor(0x586E75),
            CoreColor(0x657B83),
            CoreColor(0x839496),
            CoreColor(0x6C71C4),
            CoreColor(0x93A1A1),
            CoreColor(0xFDF6E3),
        ],
    };

    pub const CATPPUCCIN_MOCHA: Self = Self {
        bg: Color([0.118, 0.118, 0.180, 1.0]),
        tab_bg: Color([0.094, 0.094, 0.145, 1.0]),
        tab_active: Color([0.192, 0.196, 0.267, 1.0]),
        tab_highlight: Color([0.537, 0.706, 0.980, 1.0]),
        tab_text: Color([0.651, 0.678, 0.784, 1.0]),
        tab_text_active: Color([0.804, 0.839, 0.957, 1.0]),
        tab_divider: Color([0.067, 0.067, 0.106, 1.0]),
        tab_hover: Color([0.153, 0.157, 0.220, 1.0]),
        dialog_bg: Color([0.149, 0.153, 0.227, 1.0]),
        dialog_border: Color([0.271, 0.278, 0.353, 1.0]),
        dialog_title: Color([0.804, 0.839, 0.957, 1.0]),
        section_label: Color([0.651, 0.678, 0.784, 1.0]),
        divider: Color([0.231, 0.239, 0.322, 1.0]),
        input_border: Color([0.271, 0.278, 0.353, 1.0]),
        input_focus_border: Color([0.537, 0.706, 0.980, 1.0]),
        input_bg: Color([0.094, 0.094, 0.145, 1.0]),
        btn_primary: Color([0.537, 0.706, 0.980, 1.0]),
        btn_primary_hover: Color([0.631, 0.769, 0.988, 1.0]),
        btn_secondary: Color([0.192, 0.196, 0.267, 1.0]),
        btn_secondary_hover: Color([0.271, 0.278, 0.353, 1.0]),
        menu_bg: Color([0.192, 0.196, 0.267, 1.0]),
        menu_hover: Color([0.537, 0.706, 0.980, 0.30]),
        default_fg: Color([0.804, 0.839, 0.957, 1.0]),
        default_bg: Color([0.118, 0.118, 0.180, 1.0]),
        cursor_color: Color([0.961, 0.878, 0.863, 1.0]),
        ansi: [
            CoreColor(0x45475A),
            CoreColor(0xF38BA8),
            CoreColor(0xA6E3A1),
            CoreColor(0xF9E2AF),
            CoreColor(0x89B4FA),
            CoreColor(0xF5C2E7),
            CoreColor(0x94E2D5),
            CoreColor(0xBAC2DE),
            CoreColor(0x585B70),
            CoreColor(0xF38BA8),
            CoreColor(0xA6E3A1),
            CoreColor(0xF9E2AF),
            CoreColor(0x89B4FA),
            CoreColor(0xF5C2E7),
            CoreColor(0x94E2D5),
            CoreColor(0xA6ADC8),
        ],
    };

    pub const TOKYO_NIGHT: Self = Self {
        bg: Color([0.102, 0.106, 0.149, 1.0]),
        tab_bg: Color([0.086, 0.086, 0.118, 1.0]),
        tab_active: Color([0.161, 0.180, 0.259, 1.0]),
        tab_highlight: Color([0.478, 0.635, 0.969, 1.0]),
        tab_text: Color([0.471, 0.514, 0.659, 1.0]),
        tab_text_active: Color([0.753, 0.792, 0.961, 1.0]),
        tab_divider: Color([0.063, 0.063, 0.086, 1.0]),
        tab_hover: Color([0.129, 0.141, 0.200, 1.0]),
        dialog_bg: Color([0.133, 0.145, 0.212, 1.0]),
        dialog_border: Color([0.231, 0.259, 0.380, 1.0]),
        dialog_title: Color([0.753, 0.792, 0.961, 1.0]),
        section_label: Color([0.471, 0.514, 0.659, 1.0]),
        divider: Color([0.200, 0.220, 0.318, 1.0]),
        input_border: Color([0.231, 0.259, 0.380, 1.0]),
        input_focus_border: Color([0.478, 0.635, 0.969, 1.0]),
        input_bg: Color([0.086, 0.086, 0.118, 1.0]),
        btn_primary: Color([0.478, 0.635, 0.969, 1.0]),
        btn_primary_hover: Color([0.569, 0.706, 0.980, 1.0]),
        btn_secondary: Color([0.161, 0.180, 0.259, 1.0]),
        btn_secondary_hover: Color([0.231, 0.259, 0.380, 1.0]),
        menu_bg: Color([0.161, 0.180, 0.259, 1.0]),
        menu_hover: Color([0.478, 0.635, 0.969, 0.30]),
        default_fg: Color([0.753, 0.792, 0.961, 1.0]),
        default_bg: Color([0.102, 0.106, 0.149, 1.0]),
        cursor_color: Color([0.753, 0.792, 0.961, 1.0]),
        ansi: [
            CoreColor(0x15161E),
            CoreColor(0xF7768E),
            CoreColor(0x9ECE6A),
            CoreColor(0xE0AF68),
            CoreColor(0x7AA2F7),
            CoreColor(0xBB9AF7),
            CoreColor(0x7DCFFF),
            CoreColor(0xA9B1D6),
            CoreColor(0x414868),
            CoreColor(0xF7768E),
            CoreColor(0x9ECE6A),
            CoreColor(0xE0AF68),
            CoreColor(0x7AA2F7),
            CoreColor(0xBB9AF7),
            CoreColor(0x7DCFFF),
            CoreColor(0xC0CAF5),
        ],
    };

    pub const GRUVBOX_DARK: Self = Self {
        bg: Color([0.157, 0.157, 0.157, 1.0]),
        tab_bg: Color([0.114, 0.125, 0.129, 1.0]),
        tab_active: Color([0.235, 0.220, 0.212, 1.0]),
        tab_highlight: Color([0.980, 0.741, 0.184, 1.0]),
        tab_text: Color([0.659, 0.600, 0.518, 1.0]),
        tab_text_active: Color([0.922, 0.859, 0.698, 1.0]),
        tab_divider: Color([0.090, 0.098, 0.102, 1.0]),
        tab_hover: Color([0.196, 0.188, 0.184, 1.0]),
        dialog_bg: Color([0.196, 0.188, 0.184, 1.0]),
        dialog_border: Color([0.314, 0.286, 0.271, 1.0]),
        dialog_title: Color([0.922, 0.859, 0.698, 1.0]),
        section_label: Color([0.659, 0.600, 0.518, 1.0]),
        divider: Color([0.267, 0.247, 0.235, 1.0]),
        input_border: Color([0.314, 0.286, 0.271, 1.0]),
        input_focus_border: Color([0.980, 0.741, 0.184, 1.0]),
        input_bg: Color([0.114, 0.125, 0.129, 1.0]),
        btn_primary: Color([0.843, 0.600, 0.129, 1.0]),
        btn_primary_hover: Color([0.980, 0.741, 0.184, 1.0]),
        btn_secondary: Color([0.235, 0.220, 0.212, 1.0]),
        btn_secondary_hover: Color([0.314, 0.286, 0.271, 1.0]),
        menu_bg: Color([0.235, 0.220, 0.212, 1.0]),
        menu_hover: Color([0.980, 0.741, 0.184, 0.28]),
        default_fg: Color([0.922, 0.859, 0.698, 1.0]),
        default_bg: Color([0.157, 0.157, 0.157, 1.0]),
        cursor_color: Color([0.922, 0.859, 0.698, 1.0]),
        ansi: [
            CoreColor(0x282828),
            CoreColor(0xCC241D),
            CoreColor(0x98971A),
            CoreColor(0xD79921),
            CoreColor(0x458588),
            CoreColor(0xB16286),
            CoreColor(0x689D6A),
            CoreColor(0xA89984),
            CoreColor(0x928374),
            CoreColor(0xFB4934),
            CoreColor(0xB8BB26),
            CoreColor(0xFABD2F),
            CoreColor(0x83A598),
            CoreColor(0xD3869B),
            CoreColor(0x8EC07C),
            CoreColor(0xEBDBB2),
        ],
    };

    const ALL: &[(&str, Self)] = &[
        ("dark", Self::DARK),
        ("light", Self::LIGHT),
        ("solarized_dark", Self::SOLARIZED_DARK),
        ("catppuccin_mocha", Self::CATPPUCCIN_MOCHA),
        ("tokyo_night", Self::TOKYO_NIGHT),
        ("gruvbox_dark", Self::GRUVBOX_DARK),
    ];

    /// 按名称查找主题，找不到返回 DARK。
    pub fn by_name(name: &str) -> Self {
        Self::ALL
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, t)| *t)
            .unwrap_or(Self::DARK)
    }

    /// 返回当前主题名。
    pub fn name(&self) -> &str {
        let ptr = self as *const Self;
        for (name, theme) in Self::ALL {
            if std::ptr::eq(theme, ptr) {
                return name;
            }
        }
        "dark"
    }

    /// 按索引返回主题 (0=dark, 1=light, 2=solarized_dark)。
    pub fn by_index(idx: usize) -> Self {
        Self::ALL.get(idx).map(|(_, t)| *t).unwrap_or(Self::DARK)
    }

    /// 设置面板 11 色预览条：底/字/强调 + ANSI 1-6、9、12。
    pub fn palette_swatches(&self) -> [Color; 11] {
        [
            self.default_bg,
            self.default_fg,
            self.tab_highlight,
            Color::from_core(self.ansi[1]),
            Color::from_core(self.ansi[2]),
            Color::from_core(self.ansi[3]),
            Color::from_core(self.ansi[4]),
            Color::from_core(self.ansi[5]),
            Color::from_core(self.ansi[6]),
            Color::from_core(self.ansi[9]),
            Color::from_core(self.ansi[12]),
        ]
    }

    /// 覆盖窗口/终端底色，透明度与毛玻璃跟着这层颜色走。
    pub fn with_bg(mut self, bg: Color) -> Self {
        let solid = Color([bg.0[0], bg.0[1], bg.0[2], 1.0]);
        self.default_bg = solid;
        self.bg = solid;
        self
    }

    /// 覆盖终端默认字体前景色。
    pub fn with_fg(mut self, fg: Color) -> Self {
        let solid = Color([fg.0[0], fg.0[1], fg.0[2], 1.0]);
        self.default_fg = solid;
        self
    }

    /// 返回主题数量。
    pub fn count() -> usize {
        Self::ALL.len()
    }

    /// 返回所有主题名称。
    pub fn names() -> &'static [&'static str] {
        &[
            "dark",
            "light",
            "solarized_dark",
            "catppuccin_mocha",
            "tokyo_night",
            "gruvbox_dark",
        ]
    }
}

impl From<CoreColor> for Color {
    fn from(c: CoreColor) -> Self {
        Self::from_core(c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_names_match_all_and_lookup() {
        assert_eq!(Theme::count(), 6);
        assert_eq!(Theme::names().len(), Theme::count());
        for (i, name) in Theme::names().iter().enumerate() {
            let by_name = Theme::by_name(name);
            let by_idx = Theme::by_index(i);
            assert_eq!(by_name.default_bg.0, by_idx.default_bg.0);
        }
    }

    #[test]
    fn hex_round_trip_and_palette_len() {
        let c = Color::from_hex("#73DACA").expect("hex");
        assert_eq!(c.to_hex(), "#73DACA");
        assert_eq!(Theme::DARK.palette_swatches().len(), 11);
        let tinted = Theme::LIGHT.with_bg(c);
        assert_eq!(tinted.default_bg.to_hex(), "#73DACA");
    }

    #[test]
    fn with_fg_only_updates_default_fg() {
        let fg = Color::from_hex("#73DACA").expect("hex");
        let base = Theme::DARK;
        let updated = base.with_fg(fg);
        assert_eq!(updated.default_fg.to_hex(), "#73DACA");
        assert_eq!(updated.default_bg.0, base.default_bg.0);
        assert_eq!(updated.ansi[1].0, base.ansi[1].0);
    }
}
