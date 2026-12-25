//! 简易右键菜单：竖直一列菜单项。
//!
//! 用法：
//! - 调 `set_items` 设置菜单项
//! - 调 `show(x, y)` 在屏幕坐标 (x, y) 弹出菜单（菜单从该点向下展开）
//! - 调 `handle_click(x, y)` 处理左键点击 → 命中项返回 Some(MenuAction)，
//!   未命中返回 None（应隐藏菜单）
//! - 调 `handle_mouse_move(x, y)` 更新 hover 状态
//! - 调 `render` 拿 quads + texts 列表
//! - Esc 由调用方处理，调 `hide()` 关闭

use tether_render::quad::Quad;
use tether_render::{Color, Theme};

use super::common::{Rect, WidgetFrame, WidgetText};

/// 菜单项动作。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuAction {
    Copy,
    Paste,
    SelectAll,
    PreviewSelection,
    AskAi,
    ConfigureAi,
    NewShellProfile { name: String, program: String },
}

/// 单个菜单项。
#[derive(Debug, Clone)]
pub struct MenuItem {
    pub label: String,
    pub action: MenuAction,
    /// label 估算宽度（像素）。由 set_items 根据 label 字符数自动算出，
    /// 也可外部覆盖（如 label 含宽字符时手动调宽）。
    pub approx_label_w: f32,
}

impl MenuItem {
    pub fn new(label: impl Into<String>, action: MenuAction) -> Self {
        let label = label.into();
        let approx_label_w = label.chars().count() as f32 * 8.0 + 32.0;
        Self {
            label,
            action,
            approx_label_w,
        }
    }
}

/// 右键菜单状态。
pub struct ContextMenu {
    items: Vec<MenuItem>,
    /// 菜单位置（屏幕坐标）。菜单从 (x, y) 展开；show() 时根据屏幕边界自动调整方向。
    position: (f32, f32),
    /// 屏幕尺寸（用于自适应定位/缩放），由 show() 设置。
    screen_size: (f32, f32),
    /// 当前字号（用于按真实字符宽度计算菜单宽度，避免长项溢出）。
    font_size: f32,
    /// 当前 hover 的项下标。None = 没 hover 任何项。
    hover: Option<usize>,
    visible: bool,
}

const ITEM_H: f32 = 30.0;
const MENU_MIN_W: f32 = 180.0;
const MENU_MAX_W: f32 = 460.0;
const MENU_PADDING_X: f32 = 14.0;

impl ContextMenu {
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            position: (0.0, 0.0),
            screen_size: (0.0, 0.0),
            font_size: 16.0,
            hover: None,
            visible: false,
        }
    }

    /// 同步当前渲染字号，确保菜单宽度随字号动态适配。
    pub fn set_font_size(&mut self, font_size: f32) {
        self.font_size = font_size.clamp(8.0, 32.0);
    }

    /// 设置菜单项。每次显示菜单前调用（或固定一次）。
    pub fn set_items(&mut self, items: Vec<MenuItem>) {
        self.items = items;
    }

    /// 在屏幕坐标 (x, y) 弹出菜单。
    /// - 自动按 label 长度计算菜单宽度（clamp 到 [MENU_MIN_W, MENU_MAX_W]）
    /// - 菜单宽度受屏幕宽度限制，必要时改向左展开
    /// - 高度受屏幕高度限制，必要时改向上展开
    pub fn show(&mut self, x: f32, y: f32, screen_w: f32, screen_h: f32) {
        self.screen_size = (screen_w, screen_h);
        self.hover = None;
        self.visible = true;

        // 计算菜单尺寸
        let w = self
            .preferred_width()
            .clamp(MENU_MIN_W, MENU_MAX_W)
            .min(screen_w * 0.6);
        let h = self.preferred_height();

        // 自适应位置：右边出界则向左展开；下边出界则向上展开
        let (px, py) = self.adjust_position(x, y, w, h, screen_w, screen_h);
        self.position = (px, py);
    }

    /// 根据 items 的 label 与当前字号动态估算菜单宽度（取最长 label + padding）。
    fn preferred_width(&self) -> f32 {
        let ascii_w = self.font_size * 0.64;
        let cjk_w = self.font_size * 1.24;
        self.items
            .iter()
            .map(|i| {
                let text_w: f32 = i
                    .label
                    .chars()
                    .map(|c| if c.is_ascii() { ascii_w } else { cjk_w })
                    .sum();
                (text_w + MENU_PADDING_X * 2.0 + 16.0).max(i.approx_label_w)
            })
            .fold(MENU_MIN_W, f32::max)
    }

    fn preferred_height(&self) -> f32 {
        self.items.len() as f32 * ITEM_H + 6.0 // 上下 3px 边距
    }

    /// 调整位置避免菜单出屏幕边界。
    fn adjust_position(
        &self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        screen_w: f32,
        screen_h: f32,
    ) -> (f32, f32) {
        let mut px = x;
        let mut py = y;
        // 右边出界 → 改为向左展开（菜单右边缘 = 原 x）
        if px + w > screen_w - 4.0 {
            px = (x - w).max(4.0);
        }
        // 下边出界 → 改为向上展开（菜单底边 = 原 y）
        if py + h > screen_h - 4.0 {
            py = (y - h).max(4.0);
        }
        // 顶部也不要顶到 tab 栏（虽然右键不会在 tab 上触发，但位置要稳）
        // 留 4px 边距
        (px.max(4.0), py.max(4.0))
    }

    pub fn hide(&mut self) {
        self.visible = false;
        self.hover = None;
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    /// 返回菜单的 bounding rect（用于点击命中测试）。
    fn menu_rect(&self) -> Rect {
        let w = self
            .preferred_width()
            .clamp(MENU_MIN_W, MENU_MAX_W)
            .min(self.screen_size.0 * 0.6);
        let h = self.preferred_height();
        Rect::new(self.position.0, self.position.1, w, h)
    }

    fn item_rect(&self, idx: usize) -> Rect {
        let w = self
            .preferred_width()
            .clamp(MENU_MIN_W, MENU_MAX_W)
            .min(self.screen_size.0 * 0.6);
        Rect::new(
            self.position.0,
            self.position.1 + 3.0 + idx as f32 * ITEM_H,
            w,
            ITEM_H,
        )
    }

    /// 处理左键点击。返回 Some(action) 表示命中菜单项；None 表示点击在菜单外（应隐藏）。
    pub fn handle_click(&mut self, x: f32, y: f32) -> Option<MenuAction> {
        if !self.visible {
            return None;
        }
        if !self.menu_rect().contains(x, y) {
            self.hide();
            return None;
        }
        // 先确定命中的项（不动借用），再隐藏并返回 action。
        let hit = self
            .items
            .iter()
            .enumerate()
            .find(|(idx, _)| self.item_rect(*idx).contains(x, y))
            .map(|(_, item)| item.action.clone());
        if hit.is_some() {
            self.hide();
        }
        hit
    }

    /// 更新 hover 状态。
    pub fn handle_mouse_move(&mut self, x: f32, y: f32) {
        if !self.visible {
            return;
        }
        let mut new_hover = None;
        for idx in 0..self.items.len() {
            if self.item_rect(idx).contains(x, y) {
                new_hover = Some(idx);
                break;
            }
        }
        self.hover = new_hover;
    }

    /// 渲染菜单：背景 quad + 边框 + 每项文字 + hover 项高亮。
    pub fn render(&self, theme: &Theme) -> WidgetFrame {
        let mut quads = Vec::new();
        let mut texts = Vec::new();

        if !self.visible || self.items.is_empty() {
            return WidgetFrame { quads, texts };
        }

        let menu_rect = self.menu_rect();

        // 柔和 SDF 阴影 + 圆角毛玻璃菜单面板
        quads.push(Quad::shadow(
            menu_rect.x,
            menu_rect.y + 4.0,
            menu_rect.w,
            menu_rect.h,
            Color([0.0, 0.0, 0.0, 0.55]),
            8.0,
            14.0,
        ));
        quads.push(Quad::panel(
            menu_rect.x,
            menu_rect.y,
            menu_rect.w,
            menu_rect.h,
            theme.menu_bg,
            8.0,
            1.0,
            theme.dialog_border,
        ));

        // 每个菜单项：分组细线 + 圆角 hover 胶囊 + 文字
        let mut saw_profile = false;
        for (idx, item) in self.items.iter().enumerate() {
            let r = self.item_rect(idx);
            if matches!(item.action, MenuAction::NewShellProfile { .. }) && !saw_profile && idx > 0 {
                saw_profile = true;
                quads.push(Quad::rect(
                    r.x + 10.0,
                    r.y,
                    (r.w - 20.0).max(0.0),
                    1.0,
                    theme.divider,
                ));
            }
            if Some(idx) == self.hover {
                quads.push(Quad::rounded(
                    r.x + 4.0,
                    r.y + 1.0,
                    (r.w - 8.0).max(0.0),
                    (r.h - 2.0).max(0.0),
                    theme.menu_hover,
                    5.0,
                ));
                quads.push(Quad::rounded(
                    r.x + 6.0,
                    r.y + 5.0,
                    2.5,
                    (r.h - 10.0).max(4.0),
                    theme.tab_highlight,
                    1.25,
                ));
            }
            // 文字（垂直居中于行高内）
            texts.push(WidgetText {
                text: item.label.to_string(),
                x: r.x + MENU_PADDING_X,
                y: r.y + (ITEM_H - (self.font_size * 1.2).round()) * 0.5,
                color: if Some(idx) == self.hover {
                    theme.tab_text_active
                } else {
                    theme.default_fg
                },
                bold: Some(idx) == self.hover,
                max_width: None,
            });
        }

        WidgetFrame { quads, texts }
    }
}

impl Default for ContextMenu {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_menu_scales_width_with_font_size_for_long_labels() {
        let mut menu = ContextMenu::new();
        menu.set_items(vec![
            MenuItem::new("Copy", MenuAction::Copy),
            MenuItem::new(
                "New: Windows PowerShell",
                MenuAction::NewShellProfile {
                    name: "Windows PowerShell".into(),
                    program: "powershell.exe".into(),
                },
            ),
        ]);
        menu.set_font_size(18.0);
        menu.show(100.0, 100.0, 1024.0, 640.0);
        let w = menu.menu_rect().w;
        assert!(
            w >= 285.0,
            "expected menu width to fit 'New: Windows PowerShell' at 18px, got {w}"
        );
    }
}
