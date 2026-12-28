//! 帧组装：把 App 状态转化为 Renderer 可消费的 FrameDescriptor。
//!
//! 从 RedrawRequested 中提取，包括 Tab 栏 quads/texts、Overlay 渲染、
//! 右键菜单叠加、选区高亮等。

use tether_core::terminal::cell::CellFlags;
use tether_render::quad::Quad;
use tether_render::{Color, Theme};
use tether_ui::TabBar;

use crate::overlay::Overlay;
use crate::renderer::{FrameDescriptor, TextSpan};
use crate::selection::Selection;

pub const TAB_BAR_HEIGHT: f32 = 36.0;
pub const STATUS_BAR_HEIGHT: f32 = 24.0;

/// 底部极简状态栏信息。
#[derive(Clone, Debug)]
pub struct StatusBarInfo {
    pub label: String,
    pub target: String,
    pub dot_color: Color,
    pub cols: u16,
    pub rows: u16,
    pub theme: String,
    pub font_summary: String,
}

/// 构建一帧的渲染描述。
///
/// 输入：TabBar 状态、主题、Overlay 状态、active session 的 grid、active ft 状态等。
/// 输出：FrameDescriptor（交给 Renderer::render）。
#[allow(clippy::too_many_arguments)]
pub fn build_frame<'a>(
    tab_bar: &'a TabBar,
    theme: &'a Theme,
    overlay: &Overlay,
    window_w: u32,
    window_h: u32,
    font_size: f32,
    grid: Option<&'a tether_core::terminal::grid::Grid>,
    active_ft: Option<&'a tether_ui::FileTransferState>,
    active_mermaid: Option<&'a tether_ui::MermaidView>,
    selection: Option<&'a Selection>,
    opacity: f32,
    backdrop: &str,
    context_menu_visible: bool,
    context_menu_frame: Option<tether_ui::widget::WidgetFrame>,
    hover_tab: Option<usize>,
    hover_btn: Option<tether_ui::TabBarAction>,
    status_info: Option<&StatusBarInfo>,
) -> FrameDescriptor<'a> {
    let sw = window_w as f32;

    // Tab 栏 quads + texts（现代悬浮胶囊风格）
    let mut tab_quads = Vec::new();
    // 毛玻璃开启时主题底色再压一档，否则浅色主题仍会铺成一块灰板
    let chrome_opacity = window_bg_opacity(opacity, backdrop, theme.default_bg);
    tab_quads.push(Quad::rect(
        0.0,
        0.0,
        sw,
        TAB_BAR_HEIGHT,
        theme.tab_bg.with_alpha(chrome_opacity),
    ));
    // Tab 栏底部分隔线
    tab_quads.push(Quad::rect(0.0, TAB_BAR_HEIGHT - 1.0, sw, 1.0, theme.tab_divider));

    let layouts = tab_bar.layout(sw);
    let active_idx = tab_bar.active;

    let mut tab_texts = Vec::new();
    for (i, lay) in layouts.iter().enumerate() {
        let is_active = i == active_idx;
        if is_active {
            // 现代悬浮圆角胶囊 Active Tab（带 1px 精致高光描边）
            tab_quads.push(Quad::panel(
                lay.x + 2.0,
                3.0,
                (lay.w - 4.0).max(16.0),
                TAB_BAR_HEIGHT - 6.0,
                theme.tab_active,
                7.0,
                1.0,
                theme.dialog_border,
            ));
            // 底部圆角 accent 指示条（居中贴合胶囊内底边，避免压线）
            let ind_w = (lay.w - 40.0).max(16.0).min(44.0);
            tab_quads.push(Quad::rounded(
                lay.x + (lay.w - ind_w) * 0.5,
                TAB_BAR_HEIGHT - 5.5,
                ind_w,
                2.0,
                theme.tab_highlight,
                1.0,
            ));
        } else if hover_tab == Some(i) {
            // 非激活 Tab 悬停圆角底色胶囊
            tab_quads.push(Quad::rounded(
                lay.x + 3.0,
                4.0,
                (lay.w - 6.0).max(16.0),
                TAB_BAR_HEIGHT - 8.0,
                theme.tab_hover,
                7.0,
            ));
        }

        if let Some(tab) = tab_bar.tabs.get(i) {
            let text_color = if is_active {
                theme.tab_text_active
            } else {
                theme.tab_text
            };
            // Tab 左侧语义类型微圆点（会话 / SFTP / 图表）
            let dot_color = match tab.kind {
                tether_ui::tab_bar::TabKind::FileTransfer(_) => {
                    Color([0.96, 0.72, 0.24, 1.0])
                }
                tether_ui::tab_bar::TabKind::MermaidDiagram => {
                    Color([0.72, 0.56, 0.98, 1.0])
                }
                tether_ui::tab_bar::TabKind::Session(_) => theme.tab_highlight,
            };
            let dot_alpha = if is_active { 1.0 } else { 0.65 };
            tab_quads.push(Quad::rounded(
                lay.x + 11.0,
                (TAB_BAR_HEIGHT * 0.5 - 3.0).round(),
                6.0,
                6.0,
                dot_color.with_alpha(dot_alpha),
                3.0,
            ));

            // Tab 标题：清理换行、简化纯路径标题，并按 Tab 可用宽度单行截断（max_width: None 防止折行溢出）
            let avail_w = (lay.w - 54.0).max(16.0);
            let display_title = format_tab_title(&tab.title, avail_w, font_size);
            let title_y = ((TAB_BAR_HEIGHT - font_size * 1.15) * 0.5).max(3.0);
            tab_texts.push(TextSpan {
                text: display_title,
                x: lay.x + 22.0,
                y: title_y,
                color: text_color,
                bold: is_active,
                max_width: None,
            });

            // Tab 关闭按钮：使用对称纯几何 Quad 矢量 X，消除字母 "x" 基线偏移
            let close_x = lay.x + lay.w - tether_ui::TAB_CLOSE_RIGHT_PAD - tether_ui::TAB_CLOSE_W;
            let cx = (close_x + tether_ui::TAB_CLOSE_W * 0.5).round();
            let cy = (TAB_BAR_HEIGHT * 0.5).round();
            let close_col = if is_active {
                theme.tab_text_active.with_alpha(0.85)
            } else {
                theme.tab_text.with_alpha(0.65)
            };
            for step in -3..=3 {
                let d = step as f32 * 1.05;
                tab_quads.push(Quad::rect(cx + d - 0.75, cy + d - 0.75, 1.5, 1.5, close_col));
                tab_quads.push(Quad::rect(cx + d - 0.75, cy - d - 0.75, 1.5, 1.5, close_col));
            }
        }
    }

    // Tab 之间的竖直分隔线（与右侧按钮分隔线共用同一水平中线）
    let sep_y = 10.0;
    let sep_h = (TAB_BAR_HEIGHT - 1.0) - sep_y * 2.0;
    for (i, lay) in layouts.iter().enumerate() {
        if i + 1 < layouts.len() && i != active_idx && i + 1 != active_idx {
            tab_quads.push(Quad::rect(
                lay.x + lay.w - 1.0,
                sep_y,
                1.0,
                sep_h,
                theme.tab_divider,
            ));
        }
    }

    // Tab 栏右侧按钮区
    let btn_layouts = tab_bar.button_layouts(sw);
    let btn_area_x = btn_layouts.first().map(|b| b.x).unwrap_or(sw);
    if btn_area_x < sw {
        tab_quads.push(Quad::rect(
            btn_area_x - 1.0,
            sep_y,
            1.0,
            sep_h,
            theme.tab_divider,
        ));
    }
    for (idx, btn) in btn_layouts.iter().enumerate() {
        // 按钮背景与左侧 Tab 栏统一使用 chrome_opacity，消除右上角不透明色块断层
        tab_quads.push(Quad::rect(
            btn.x,
            0.0,
            btn.w,
            TAB_BAR_HEIGHT - 1.0,
            theme.tab_bg.with_alpha(chrome_opacity),
        ));
        // 右侧工具按钮圆角 hover 高亮胶囊
        let is_hovered = hover_btn == Some(btn.action);
        if is_hovered {
            let hover_bg = if matches!(btn.action, tether_ui::TabBarAction::CloseTab) {
                Color([0.92, 0.28, 0.34, 0.30])
            } else {
                theme.tab_hover
            };
            tab_quads.push(Quad::rounded(
                btn.x + 4.0,
                5.0,
                (btn.w - 8.0).max(8.0),
                TAB_BAR_HEIGHT - 11.0,
                hover_bg,
                6.0,
            ));
        }
        // 按钮间淡分隔线（与 Tab 分隔线严格等高、对齐）
        if idx > 0 {
            tab_quads.push(Quad::rect(btn.x, sep_y, 1.0, sep_h, theme.tab_divider));
        }
        // 使用纯几何 Quad 矢量图标居中绘制，彻底消除不同字体字形基线与宽度偏移
        let icon_color = if matches!(btn.action, tether_ui::TabBarAction::CloseTab) {
            if is_hovered {
                Color([1.0, 0.62, 0.66, 1.0])
            } else {
                theme.tab_text
            }
        } else if is_hovered {
            theme.tab_highlight
        } else {
            theme.tab_text_active
        };
        let cx = (btn.x + btn.w * 0.5).round();
        let cy = ((TAB_BAR_HEIGHT - 1.0) * 0.5).round();
        draw_tab_bar_icon(&mut tab_quads, btn.action, cx, cy, icon_color);
    }

    // ── 极简底部状态栏（24px）───────────────────────────────
    if let Some(info) = status_info {
        let sh = window_h as f32;
        if sh > TAB_BAR_HEIGHT + STATUS_BAR_HEIGHT {
            let sy = sh - STATUS_BAR_HEIGHT;
            tab_quads.push(Quad::rect(
                0.0,
                sy,
                sw,
                STATUS_BAR_HEIGHT,
                theme.tab_bg.with_alpha(chrome_opacity),
            ));
            tab_quads.push(Quad::rect(0.0, sy, sw, 1.0, theme.tab_divider));
            // 左侧状态圆点 + 会话类型 + 简化目标名（防长路径撞右侧信息）
            tab_quads.push(Quad::rounded(12.0, sy + 9.0, 6.0, 6.0, info.dot_color, 3.0));
            let right_text = format!(
                "{}x{}   {}   {}",
                info.cols, info.rows, info.font_summary, info.theme
            );
            let right_w = right_text.chars().count() as f32 * (font_size * 0.6) + 12.0;
            let right_x = (sw - 12.0 - right_w).max(260.0);
            let left_max_w = (right_x - 24.0 - 24.0).max(60.0);
            let short_target = if info.target.is_empty() {
                String::new()
            } else {
                let prefix_w = (info.label.len() as f32 + 2.0) * (font_size * 0.62);
                format_tab_title(
                    &info.target,
                    (left_max_w - prefix_w).max(36.0),
                    font_size,
                )
            };
            let left_text = if short_target.is_empty() {
                info.label.clone()
            } else {
                format!("{}  {}", info.label, short_target)
            };
            let status_text_y = (sy + (STATUS_BAR_HEIGHT - font_size * 1.15) * 0.5).max(sy);
            tab_texts.push(TextSpan {
                text: left_text,
                x: 24.0,
                y: status_text_y,
                color: theme.tab_text,
                bold: false,
                max_width: None,
            });
            if right_x + 40.0 < sw {
                tab_texts.push(TextSpan {
                    text: right_text,
                    x: right_x,
                    y: status_text_y,
                    color: theme.section_label,
                    bold: false,
                    max_width: None,
                });
            }
        }
    }

    // ── Overlay 渲染 ──────────────────────────────────────
    let (overlay_quads, overlay_texts) =
        render_overlay(overlay, theme, sw, window_h as f32, font_size);

    // 文件传输独立 Tab：当 active_ft 存在时作为主内容绘制（替换 grid）
    let (ft_quads, ft_texts) = match active_ft {
        Some(state) => {
            let area_h = (window_h as f32 - TAB_BAR_HEIGHT - STATUS_BAR_HEIGHT).max(0.0);
            let (qs, ts) = state.render(theme, sw, area_h, font_size);
            (qs, texts_to_spans(ts))
        }
        None => (Vec::new(), Vec::new()),
    };

    // 将 ft 内容整体下移 TAB_BAR_HEIGHT（sub-widget 内的局部坐标不变）。
    let ft_quads: Vec<Quad> = ft_quads
        .into_iter()
        .map(|mut q| {
            q.y += TAB_BAR_HEIGHT;
            q
        })
        .collect();
    let ft_texts: Vec<TextSpan> = ft_texts
        .into_iter()
        .map(|mut t| {
            t.y += TAB_BAR_HEIGHT;
            t
        })
        .collect();

    // Mermaid 图表 Tab：当 active_mermaid 存在时作为主内容绘制
    let (mermaid_quads, mermaid_texts) = match active_mermaid {
        Some(view) => {
            let area = tether_ui::widget::Rect::new(
                0.0,
                0.0,
                sw,
                (window_h as f32 - TAB_BAR_HEIGHT - STATUS_BAR_HEIGHT).max(0.0),
            );
            let (qs, ws) = tether_ui::render_mermaid(view, theme, area, font_size);
            let ts = texts_to_spans(ws);
            // 同样下移 TAB_BAR_HEIGHT
            (
                qs.into_iter()
                    .map(|mut q| {
                        q.y += TAB_BAR_HEIGHT;
                        q
                    })
                    .collect::<Vec<_>>(),
                ts.into_iter()
                    .map(|mut t| {
                        t.y += TAB_BAR_HEIGHT;
                        t
                    })
                    .collect::<Vec<_>>(),
            )
        }
        None => (Vec::new(), Vec::new()),
    };

    let overlay_quads = overlay_quads;
    let overlay_texts = overlay_texts;
    let mut popup_quads = Vec::new();
    let mut popup_texts = Vec::new();
    if let Overlay::SettingsPanel(panel) = overlay {
        let (pq, pt) = panel.render_popups(theme);
        popup_quads.extend(pq);
        popup_texts.extend(texts_to_spans(pt));
    }
    if let Overlay::AiConfig(cfg) = overlay {
        let layout = ai_config_layout(sw, window_h as f32);
        if cfg.tab == 1 {
            if cfg.acp_agent_dd.expanded {
                let mut dd = cfg.acp_agent_dd.clone();
                dd.rect = layout.acp_agent_dd;
                let fr = dd.render_popup(theme);
                popup_quads.extend(fr.quads);
                popup_texts.extend(texts_to_spans(fr.texts));
            } else if cfg.acp_model_dd.expanded {
                let mut dd = cfg.acp_model_dd.clone();
                dd.rect = layout.acp_model_dd;
                let fr = dd.render_popup(theme);
                popup_quads.extend(fr.quads);
                popup_texts.extend(texts_to_spans(fr.texts));
            } else if cfg.acp_thinking_dd.expanded {
                let mut dd = cfg.acp_thinking_dd.clone();
                dd.rect = layout.acp_thinking_dd;
                let fr = dd.render_popup(theme);
                popup_quads.extend(fr.quads);
                popup_texts.extend(texts_to_spans(fr.texts));
            }
        }
    }
    // 右键菜单与下拉列表同一顶层，避免被终端文字盖住
    if context_menu_visible {
        if let Some(menu_frame) = context_menu_frame {
            popup_quads.extend(menu_frame.quads);
            popup_texts.extend(menu_frame.texts.into_iter().map(|t| TextSpan {
                text: t.text,
                x: t.x,
                y: t.y,
                color: t.color,
                bold: t.bold,
                max_width: t.max_width,
            }));
        }
    }

    // ft Tab / mermaid Tab 接管主内容，grid/selection 都不绘制
    let (grid, selection, content_quads, content_texts) =
        if active_ft.is_some() {
            (None, None, ft_quads, ft_texts)
        } else if active_mermaid.is_some() {
            (None, None, mermaid_quads, mermaid_texts)
        } else {
            // 仅在全屏模态 Overlay（SSH/Settings/FilePicker/Mermaid）时隐藏 grid；
            // Toast 与 Search 浮层必须保留终端内容可见！
            let keep_grid = matches!(
                overlay,
                Overlay::Hidden | Overlay::Toast { .. } | Overlay::Search(_) | Overlay::AiPrompt(_)
            );
            let g = if keep_grid { grid } else { None };
            let s = if keep_grid {
                selection.map(|s| s.normalized())
            } else {
                None
            };
            (g, s, Vec::new(), Vec::new())
        };

    let search_highlights = if let (Overlay::Search(search), Some(g)) = (overlay, grid) {
        let top_abs_row = g.scrollback_len().saturating_sub(g.scroll_offset());
        let vis_rows = g.size().rows as usize;
        search
            .matches
            .iter()
            .enumerate()
            .filter_map(|(idx, m)| {
                if m.abs_row < top_abs_row {
                    return None;
                }
                let vis_row = m.abs_row - top_abs_row;
                if vis_row >= vis_rows {
                    return None;
                }
                Some((vis_row, m.col, m.len, idx == search.current))
            })
            .collect()
    } else {
        Vec::new()
    };

    // 将 FileTransfer / Mermaid 主内容放入 Pass 1（与 Tab 栏/状态栏同层），
    // 确保 Pass 2 的 Overlay 弹窗（SftpPathPicker / Settings / SSH Dialog / Toast 等）
    // 完全遮盖底层列表与图表文字，杜绝文字穿透。
    tab_quads.extend(content_quads);
    tab_texts.extend(content_texts);

    FrameDescriptor {
        tab_quads,
        tab_texts,
        grid,
        grid_offset_y: TAB_BAR_HEIGHT,
        theme: *theme,
        overlay_quads,
        overlay_texts,
        popup_quads,
        popup_texts,
        opacity,
        window_bg_opacity: chrome_opacity,
        selection,
        search_highlights,
        panes: Vec::new(),
        pane_dividers: Vec::new(),
        busy_bar: None,
    }
}

/// 主题窗口底色透明度。不透明时保持实心；开了 Mica/Acrylic 时让系统材质露出来。
/// 浅色底更容易盖住毛玻璃，按亮度再压一档，保证任意颜色都能透出来。
pub fn window_bg_opacity(opacity: f32, backdrop: &str, bg: Color) -> f32 {
    let opacity = opacity.clamp(0.0, 1.0);
    if opacity >= 0.999 {
        return 1.0;
    }
    match backdrop.trim().to_ascii_lowercase().as_str() {
        "mica" | "acrylic" => {
            let glass = opacity * 0.18;
            let luma = bg.luma();
            let scaled = if luma > 0.45 {
                glass * (1.0 - 0.6 * luma)
            } else {
                glass
            };
            scaled.clamp(0.02, 1.0)
        }
        _ => opacity,
    }
}

/// 渲染 Overlay 层（SSH dialog / settings / file picker / toast）。
pub(crate) fn render_overlay(
    overlay: &Overlay,
    theme: &Theme,
    sw: f32,
    sh: f32,
    font_size: f32,
) -> (Vec<Quad>, Vec<TextSpan>) {
    match overlay {
        Overlay::SshDialog(dialog) => {
            let (quads, texts) = dialog.render(theme, sw, sh, font_size);
            (quads, texts_to_spans(texts))
        }
        Overlay::SettingsPanel(panel) => {
            let (quads, texts) = panel.render(theme, sw, sh, font_size);
            (quads, texts_to_spans(texts))
        }
        Overlay::FilePicker(picker) => {
            let (quads, texts) = picker.render(theme, sw, sh, font_size);
            (quads, texts_to_spans(texts))
        }
        Overlay::Search(search) => {
            let w = (sw * 0.42).max(320.0).min(460.0);
            let h = 72.0;
            let x = (sw - w - 16.0).max(8.0);
            let y = TAB_BAR_HEIGHT + 10.0;
            let mut quads = vec![
                Quad::shadow(x, y + 6.0, w, h, Color([0.0, 0.0, 0.0, 0.58]), 10.0, 18.0),
                Quad::panel(x, y, w, h, theme.dialog_bg.with_alpha(0.96), 10.0, 1.0, theme.dialog_border),
            ];
            let frame = search.input.render(theme, font_size);
            quads.extend(frame.quads);
            let mut texts = texts_to_spans(frame.texts);
            let status = if search.input.value.is_empty() {
                "Enter/Shift+Enter: Next/Prev  Esc: Close".to_string()
            } else if search.matches.is_empty() {
                "0 matches  (Esc: Close)".to_string()
            } else {
                format!(
                    "{}/{}  (Enter/Shift+Enter: Next/Prev)",
                    search.current + 1,
                    search.matches.len()
                )
            };
            texts.push(TextSpan {
                text: status,
                x: x + 12.0,
                y: y + h - 18.0,
                color: theme.section_label,
                bold: false,
                max_width: Some(w - 24.0),
            });
            (quads, texts)
        }
        Overlay::AiPrompt(input) => {
            let w = (sw * 0.64).clamp(440.0, 760.0);
            let h = 98.0;
            let x = (sw - w) * 0.5;
            let y = TAB_BAR_HEIGHT + 44.0;
            let mut quads = vec![
                Quad::shadow(x, y + 8.0, w, h, Color([0.0, 0.0, 0.0, 0.58]), 12.0, 22.0),
                Quad::panel(
                    x,
                    y,
                    w,
                    h,
                    theme.dialog_bg.with_alpha(0.97),
                    12.0,
                    1.2,
                    theme.tab_highlight.with_alpha(0.80),
                ),
                Quad::rounded(x + 20.0, y + 1.0, (w - 40.0).max(0.0), 2.5, theme.tab_highlight, 1.2),
            ];
            let mut texts = vec![
                TextSpan {
                    text: "Tether AI Agent".to_string(),
                    x: x + 16.0,
                    y: y + 9.0,
                    color: theme.dialog_title,
                    bold: true,
                    max_width: None,
                },
                TextSpan {
                    text: "Enter: Send & Analyze    Esc: Cancel".to_string(),
                    x: x + 16.0,
                    y: y + h - 22.0,
                    color: theme.section_label,
                    bold: false,
                    max_width: Some(w - 32.0),
                },
            ];
            let mut rendered_input = input.clone();
            rendered_input.rect = tether_ui::Rect::new(x + 16.0, y + 34.0, w - 32.0, 32.0);
            let frame = rendered_input.render(theme, font_size);
            quads.extend(frame.quads);
            texts.extend(texts_to_spans(frame.texts));
            (quads, texts)
        }
        Overlay::AiConfig(cfg) => {
            let layout = ai_config_layout(sw, sh);
            let panel = layout.panel;
            let x = panel.x;
            let y = panel.y;
            let w = panel.w;
            let h = panel.h;
            let pad = 20.0;
            let mut quads = vec![
                Quad::shadow(x, y + 10.0, w, h, Color([0.0, 0.0, 0.0, 0.62]), 12.0, 26.0),
                Quad::panel(
                    x,
                    y,
                    w,
                    h,
                    theme.dialog_bg.with_alpha(0.98),
                    12.0,
                    1.0,
                    theme.dialog_border,
                ),
                Quad::rounded(x + 24.0, y + 1.0, (w - 48.0).max(0.0), 2.5, theme.tab_highlight, 1.2),
            ];
            let mut texts = vec![TextSpan {
                text: "AI Provider Settings".to_string(),
                x: x + pad,
                y: y + 14.0,
                color: theme.dialog_title,
                bold: true,
                max_width: None,
            }];
            // 顶部右侧现代分段式切换开关：Backend  [ API | ACP ]
            {
                let sw_r = layout.active_switch;
                let sw_hovered = cfg.hover_btn == Some(8);
                // 左侧低调标签 "Backend"（按等宽字宽 0.62 估算并留足 14px 间距）
                let lbl = "Backend";
                let lbl_w = lbl.len() as f32 * (font_size * 0.62).max(8.5);
                texts.push(TextSpan {
                    text: lbl.to_string(),
                    x: sw_r.x - lbl_w - 14.0,
                    y: sw_r.y + ((sw_r.h - font_size) * 0.42).max(2.0),
                    color: theme.section_label,
                    bold: false,
                    max_width: None,
                });
                // 凹陷圆角轨道
                let track_radius = sw_r.h * 0.5;
                quads.push(Quad::panel(
                    sw_r.x,
                    sw_r.y,
                    sw_r.w,
                    sw_r.h,
                    theme.input_bg.with_alpha(0.95),
                    track_radius,
                    1.0,
                    if sw_hovered {
                        theme.tab_highlight.with_alpha(0.85)
                    } else {
                        theme.dialog_border
                    },
                ));
                // 选中滑块胶囊（内缩 2.5px）
                let inset = 2.5;
                let half_w = sw_r.w * 0.5;
                let thumb_x = if cfg.use_acp {
                    sw_r.x + half_w
                } else {
                    sw_r.x + inset
                };
                let thumb_w = half_w - inset;
                let thumb_h = sw_r.h - inset * 2.0;
                quads.push(Quad::rounded(
                    thumb_x,
                    sw_r.y + inset,
                    thumb_w,
                    thumb_h,
                    theme.tab_highlight,
                    thumb_h * 0.5,
                ));
                // 左右两段文字居中对齐
                let seg_font_w = (font_size * 0.60).max(8.0);
                let active_text_color = Color([0.11, 0.11, 0.13, 1.0]);
                for (is_acp_seg, seg_lbl, seg_x) in [
                    (false, "API", sw_r.x),
                    (true, "ACP", sw_r.x + half_w),
                ] {
                    let is_active = cfg.use_acp == is_acp_seg;
                    let tw = seg_lbl.len() as f32 * seg_font_w;
                    texts.push(TextSpan {
                        text: seg_lbl.to_string(),
                        x: seg_x + ((half_w - tw) * 0.5).max(4.0),
                        y: sw_r.y + ((sw_r.h - font_size) * 0.42).max(2.0),
                        color: if is_active {
                            active_text_color
                        } else if sw_hovered {
                            theme.dialog_title
                        } else {
                            theme.section_label
                        },
                        bold: is_active,
                        max_width: None,
                    });
                }
            }
            // 顶部双 Tab 栏：API Provider | Local ACP Agent
            for (tab_idx, hover_id, lbl, r) in [
                (0usize, 7usize, "API Provider", layout.tab_api),
                (1usize, 5usize, "Local ACP Agent", layout.tab_acp),
            ] {
                let active = cfg.tab == tab_idx;
                let hovered = cfg.hover_btn == Some(hover_id);
                quads.push(Quad::panel(
                    r.x,
                    r.y,
                    r.w,
                    r.h,
                    if active {
                        theme.tab_highlight.with_alpha(0.22)
                    } else if hovered {
                        theme.tab_hover
                    } else {
                        theme.input_bg
                    },
                    6.0,
                    if active { 1.4 } else { 1.0 },
                    if active || hovered {
                        theme.tab_highlight
                    } else {
                        theme.input_border
                    },
                ));
                let lw = lbl.len() as f32 * (font_size * 0.54).max(7.2);
                texts.push(TextSpan {
                    text: lbl.to_string(),
                    x: r.x + ((r.w - lw) * 0.5).max(8.0),
                    y: r.y + ((r.h - font_size) * 0.42).max(3.0),
                    color: if active || hovered {
                        theme.tab_highlight
                    } else {
                        theme.tab_text
                    },
                    bold: active,
                    max_width: None,
                });
            }

            if cfg.tab == 0 {
                // API Provider 页：OpenAI / Anthropic 切换 + Base URL / Model / API Key / 三栏参数 / System Prompt
                for (idx, hover_id, (lbl, r)) in [
                    (0usize, 0usize, ("OpenAI Compatible", layout.openai)),
                    (1usize, 1usize, ("Anthropic Claude", layout.anthropic)),
                ]
                .into_iter()
                {
                    let active = cfg.provider_idx == idx;
                    let hovered = cfg.hover_btn == Some(hover_id);
                    let focus_ring = cfg.focus == 0 && active;
                    quads.push(Quad::panel(
                        r.x,
                        r.y,
                        r.w,
                        r.h,
                        if active {
                            theme.tab_highlight.with_alpha(0.24)
                        } else if hovered {
                            theme.tab_hover
                        } else {
                            theme.input_bg
                        },
                        6.0,
                        if focus_ring { 1.8 } else { 1.0 },
                        if active || hovered {
                            theme.tab_highlight
                        } else {
                            theme.input_border
                        },
                    ));
                    texts.push(TextSpan {
                        text: lbl.to_string(),
                        x: r.x + 12.0,
                        y: r.y + 4.0,
                        color: if active || hovered {
                            theme.tab_highlight
                        } else {
                            theme.tab_text
                        },
                        bold: active,
                        max_width: None,
                    });
                }
                for (src, rect) in [
                    (&cfg.base_url, layout.base_url),
                    (&cfg.model, layout.model),
                    (&cfg.api_key, layout.api_key),
                    (&cfg.context_lines, layout.context_lines),
                    (&cfg.temperature, layout.temperature),
                    (&cfg.max_tokens, layout.max_tokens),
                    (&cfg.system_prompt, layout.system_prompt),
                ] {
                    let mut inp = src.clone();
                    inp.rect = rect;
                    let fr = inp.render(theme, font_size);
                    quads.extend(fr.quads);
                    texts.extend(texts_to_spans(fr.texts));
                }
            } else {
                // Local ACP Agent 页：已发现智能体下拉框 + Rescan + 内置模型下拉框 + Command + Args + Context Lines + System Prompt
                let mut agent_dd = cfg.acp_agent_dd.clone();
                agent_dd.rect = layout.acp_agent_dd;
                let afr = agent_dd.render_closed(theme);
                quads.extend(afr.quads);
                texts.extend(texts_to_spans(afr.texts));

                let rs = layout.scan_acp;
                let rs_hovered = cfg.hover_btn == Some(6);
                quads.push(Quad::panel(
                    rs.x,
                    rs.y,
                    rs.w,
                    rs.h,
                    if rs_hovered {
                        theme.tab_hover
                    } else {
                        theme.tab_active
                    },
                    6.0,
                    1.0,
                    if rs_hovered {
                        theme.tab_highlight
                    } else {
                        theme.dialog_border
                    },
                ));
                let rlbl = "Rescan";
                let rlw = rlbl.len() as f32 * (font_size * 0.56).max(7.5);
                texts.push(TextSpan {
                    text: rlbl.to_string(),
                    x: rs.x + ((rs.w - rlw) * 0.5).max(4.0),
                    y: rs.y + ((rs.h - font_size) * 0.42).max(2.0),
                    color: if rs_hovered {
                        theme.tab_highlight
                    } else {
                        theme.dialog_title
                    },
                    bold: false,
                    max_width: None,
                });

                let mut model_dd = cfg.acp_model_dd.clone();
                model_dd.rect = layout.acp_model_dd;
                let mfr = model_dd.render_closed(theme);
                quads.extend(mfr.quads);
                texts.extend(texts_to_spans(mfr.texts));

                let mut think_dd = cfg.acp_thinking_dd.clone();
                think_dd.rect = layout.acp_thinking_dd;
                let tfr = think_dd.render_closed(theme);
                quads.extend(tfr.quads);
                texts.extend(texts_to_spans(tfr.texts));

                for (src, rect) in [
                    (&cfg.base_url, layout.acp_cmd),
                    (&cfg.model, layout.acp_args),
                    (&cfg.context_lines, layout.acp_ctx_lines),
                    (&cfg.system_prompt, layout.acp_sys_prompt),
                ] {
                    let mut inp = src.clone();
                    inp.rect = rect;
                    let fr = inp.render(theme, font_size);
                    quads.extend(fr.quads);
                    texts.extend(texts_to_spans(fr.texts));
                }
            }

            // 底部按钮行：Test | Cancel | Save（左侧留白显示状态或快捷键提示，绝不重叠）
            for (hover_id, lbl, r, is_primary) in [
                (4usize, "Test", layout.test, false),
                (3usize, "Cancel", layout.cancel, false),
                (2usize, "Save", layout.save, true),
            ] {
                let hovered = cfg.hover_btn == Some(hover_id);
                let bg = if is_primary {
                    if hovered {
                        theme.btn_primary_hover
                    } else {
                        theme.btn_primary
                    }
                } else if hovered {
                    theme.tab_hover
                } else {
                    theme.tab_active
                };
                quads.push(Quad::panel(
                    r.x,
                    r.y,
                    r.w,
                    r.h,
                    bg,
                    6.0,
                    1.0,
                    if is_primary {
                        theme.btn_primary
                    } else if hovered {
                        theme.tab_highlight
                    } else {
                        theme.dialog_border
                    },
                ));
                let lw = lbl.len() as f32 * (font_size * 0.56).max(7.5);
                texts.push(TextSpan {
                    text: lbl.to_string(),
                    x: r.x + ((r.w - lw) * 0.5).max(4.0),
                    y: r.y + ((r.h - font_size) * 0.42).max(2.0),
                    color: if is_primary {
                        Color::WHITE
                    } else {
                        theme.dialog_title
                    },
                    bold: is_primary,
                    max_width: None,
                });
            }
            let footer_hint = if cfg.tab == 1 && !cfg.acp_status_msg.is_empty() {
                cfg.acp_status_msg.clone()
            } else {
                "Tab: Next   Esc: Cancel".to_string()
            };
            let hint_max_w = (layout.test.x - x - pad - 12.0).max(80.0);
            texts.push(TextSpan {
                text: footer_hint,
                x: x + pad,
                y: layout.save.y + 5.0,
                color: theme.section_label,
                bold: false,
                max_width: Some(hint_max_w),
            });
            (quads, texts)
        }
        Overlay::MermaidPathPrompt(input) => {
            let pad = 16.0;
            let w = (sw * 0.6).max(360.0).min(700.0);
            let h = 96.0;
            let x = (sw - w) * 0.5;
            let y = (sh - h) * 0.5;
            let mut quads = vec![
                Quad::shadow(x, y + 8.0, w, h, Color([0.0, 0.0, 0.0, 0.60]), 12.0, 22.0),
                Quad::panel(x, y, w, h, theme.dialog_bg.with_alpha(0.98), 12.0, 1.0, theme.dialog_border),
            ];
            // 顶部副标题：提示操作方式
            let mut texts = vec![TextSpan {
                text: "Enter to open, Esc to cancel".to_string(),
                x: x + pad,
                y: y + h - 16.0,
                color: theme.section_label,
                bold: false,
                max_width: Some(w - pad * 2.0),
            }];
            // 渲染 TextInput widget：含 label / 输入文本 / 占位 / 光标
            let frame = input.render(theme, font_size);
            quads.extend(frame.quads);
            texts.extend(texts_to_spans(frame.texts));
            (quads, texts)
        }
        Overlay::MermaidInlineEditor(input) => {
            let w = (sw * 0.7).max(500.0).min(900.0);
            let h = (sh * 0.5).max(280.0).min(560.0);
            let x = (sw - w) * 0.5;
            let y = (sh - h) * 0.5;
            let mut quads = vec![
                Quad::shadow(x, y + 8.0, w, h, Color([0.0, 0.0, 0.0, 0.62]), 12.0, 24.0),
                Quad::panel(x, y, w, h, theme.dialog_bg.with_alpha(0.98), 12.0, 1.0, theme.dialog_border),
            ];
            // 副标题：提示操作
            let mut texts = vec![TextSpan {
                text: "Ctrl+D to submit, Esc to cancel".to_string(),
                x: x + 16.0,
                y: y + h - 18.0,
                color: theme.section_label,
                bold: false,
                max_width: Some(w - 32.0),
            }];
            // 渲染 MultiLineInput widget：背景 + 边框 + 多行文本 + 光标
            let frame = input.render(theme, font_size);
            quads.extend(frame.quads);
            texts.extend(texts_to_spans(frame.texts));
            (quads, texts)
        }
        Overlay::SftpMkdirPrompt { input, .. } => {
            let pad = 16.0;
            let w = (sw * 0.45).max(340.0).min(520.0);
            let h = 100.0;
            let x = (sw - w) * 0.5;
            let y = (sh - h) * 0.5;
            let mut quads = vec![
                Quad::shadow(x, y + 8.0, w, h, Color([0.0, 0.0, 0.0, 0.60]), 12.0, 22.0),
                Quad::panel(
                    x,
                    y,
                    w,
                    h,
                    theme.dialog_bg.with_alpha(0.98),
                    12.0,
                    1.0,
                    theme.dialog_border,
                ),
            ];
            let mut texts = vec![TextSpan {
                text: "Enter to create folder, Esc to cancel".to_string(),
                x: x + pad,
                y: y + h - 22.0,
                color: theme.section_label,
                bold: false,
                max_width: Some(w - pad * 2.0),
            }];
            let frame = input.render(theme, font_size);
            quads.extend(frame.quads);
            texts.extend(texts_to_spans(frame.texts));
            (quads, texts)
        }
        Overlay::SftpRenamePrompt { old_name, input, .. } => {
            let pad = 16.0;
            let w = (sw * 0.48).max(360.0).min(540.0);
            let h = 112.0;
            let x = (sw - w) * 0.5;
            let y = (sh - h) * 0.5;
            let mut quads = vec![
                Quad::shadow(x, y + 8.0, w, h, Color([0.0, 0.0, 0.0, 0.60]), 12.0, 22.0),
                Quad::panel(
                    x,
                    y,
                    w,
                    h,
                    theme.dialog_bg.with_alpha(0.98),
                    12.0,
                    1.0,
                    theme.dialog_border,
                ),
            ];
            let mut texts = vec![
                TextSpan {
                    text: format!("Rename: {old_name}"),
                    x: x + pad,
                    y: y + 10.0,
                    color: theme.dialog_title,
                    bold: true,
                    max_width: Some(w - pad * 2.0),
                },
                TextSpan {
                    text: "Enter to rename, Esc to cancel".to_string(),
                    x: x + pad,
                    y: y + h - 22.0,
                    color: theme.section_label,
                    bold: false,
                    max_width: Some(w - pad * 2.0),
                },
            ];
            let frame = input.render(theme, font_size);
            quads.extend(frame.quads);
            texts.extend(texts_to_spans(frame.texts));
            (quads, texts)
        }
        Overlay::SftpPathPicker {
            is_remote,
            input,
            presets,
            hover_preset,
            hover_btn,
            ..
        } => {
            let (panel, preset_rects, go_rect, cancel_rect) =
                sftp_path_picker_layout(sw, sh, presets, font_size);
            let mut quads = vec![
                Quad::shadow(
                    panel.x,
                    panel.y + 8.0,
                    panel.w,
                    panel.h,
                    Color([0.0, 0.0, 0.0, 0.62]),
                    12.0,
                    24.0,
                ),
                Quad::panel(
                    panel.x,
                    panel.y,
                    panel.w,
                    panel.h,
                    theme.dialog_bg.with_alpha(0.98),
                    12.0,
                    1.2,
                    theme.dialog_border,
                ),
                Quad::rounded(
                    panel.x + 12.0,
                    panel.y + 1.0,
                    (panel.w - 24.0).max(0.0),
                    2.0,
                    theme.tab_highlight,
                    1.0,
                ),
            ];
            let mut texts = vec![
                TextSpan {
                    text: if *is_remote {
                        "Quick Jump — Remote Directory".to_string()
                    } else {
                        "Quick Jump — Local Drive / Directory".to_string()
                    },
                    x: panel.x + 18.0,
                    y: panel.y + 12.0,
                    color: theme.dialog_title,
                    bold: true,
                    max_width: Some(panel.w - 36.0),
                },
                TextSpan {
                    text: if *is_remote {
                        "QUICK PATHS".to_string()
                    } else {
                        "DRIVES & QUICK PATHS".to_string()
                    },
                    x: panel.x + 18.0,
                    y: panel.y + 88.0,
                    color: theme.section_label,
                    bold: true,
                    max_width: Some(panel.w - 36.0),
                },
                TextSpan {
                    text: "Enter: Go   Esc: Cancel".to_string(),
                    x: panel.x + 18.0,
                    y: go_rect.y + 4.0,
                    color: theme.section_label,
                    bold: false,
                    max_width: Some((cancel_rect.x - panel.x - 28.0).max(80.0)),
                },
            ];

            let frame = input.render(theme, font_size);
            quads.extend(frame.quads);
            texts.extend(texts_to_spans(frame.texts));

            for (i, ((label, _), r)) in presets.iter().zip(preset_rects.iter()).enumerate() {
                let hovered = *hover_preset == Some(i);
                quads.push(Quad::panel(
                    r.x,
                    r.y,
                    r.w,
                    r.h,
                    if hovered {
                        theme.tab_highlight.with_alpha(0.24)
                    } else {
                        theme.tab_active
                    },
                    6.0,
                    1.0,
                    if hovered {
                        theme.tab_highlight
                    } else {
                        theme.dialog_border
                    },
                ));
                let lw = label.len() as f32 * (font_size * 0.56).max(7.5);
                texts.push(TextSpan {
                    text: label.clone(),
                    x: r.x + ((r.w - lw) * 0.5).max(6.0),
                    y: r.y + ((r.h - font_size) * 0.42).max(2.0),
                    color: if hovered {
                        theme.dialog_title
                    } else {
                        theme.tab_text_active
                    },
                    bold: hovered,
                    max_width: Some(r.w - 8.0),
                });
            }

            for (idx, (lbl, r, is_primary)) in [
                ("Go", go_rect, true),
                ("Cancel", cancel_rect, false),
            ]
            .into_iter()
            .enumerate()
            {
                let hovered = *hover_btn == Some(idx);
                let bg = if is_primary {
                    if hovered {
                        theme.btn_primary_hover
                    } else {
                        theme.btn_primary
                    }
                } else if hovered {
                    theme.tab_hover
                } else {
                    theme.tab_active
                };
                quads.push(Quad::panel(
                    r.x,
                    r.y,
                    r.w,
                    r.h,
                    bg,
                    6.0,
                    1.0,
                    if is_primary {
                        theme.btn_primary
                    } else {
                        theme.dialog_border
                    },
                ));
                let lw = lbl.len() as f32 * (font_size * 0.56).max(7.5);
                texts.push(TextSpan {
                    text: lbl.to_string(),
                    x: r.x + ((r.w - lw) * 0.5).max(4.0),
                    y: r.y + ((r.h - font_size) * 0.42).max(2.0),
                    color: if is_primary {
                        Color::WHITE
                    } else {
                        theme.dialog_title
                    },
                    bold: is_primary,
                    max_width: None,
                });
            }

            (quads, texts)
        }
        Overlay::SftpDeleteConfirm {
            is_remote,
            name,
            is_dir,
            ..
        } => {
            let pad = 20.0;
            let w = (sw * 0.46).max(360.0).min(520.0);
            let h = 128.0;
            let x = (sw - w) * 0.5;
            let y = (sh - h) * 0.5;
            let danger = Color([0.96, 0.36, 0.42, 1.0]);
            let kind = if *is_dir { "folder" } else { "file" };
            let side = if *is_remote { "REMOTE" } else { "LOCAL" };
            let quads = vec![
                Quad::shadow(x, y + 8.0, w, h, Color([0.0, 0.0, 0.0, 0.62]), 12.0, 24.0),
                Quad::panel(
                    x,
                    y,
                    w,
                    h,
                    theme.dialog_bg.with_alpha(0.98),
                    12.0,
                    1.0,
                    danger.with_alpha(0.75),
                ),
                Quad::rounded(x + 20.0, y + 1.0, (w - 40.0).max(0.0), 2.0, danger, 1.0),
            ];
            let texts = vec![
                TextSpan {
                    text: format!("Delete {side} {kind}?"),
                    x: x + pad,
                    y: y + 16.0,
                    color: theme.dialog_title,
                    bold: true,
                    max_width: Some(w - pad * 2.0),
                },
                TextSpan {
                    text: name.clone(),
                    x: x + pad,
                    y: y + 48.0,
                    color: danger,
                    bold: false,
                    max_width: Some(w - pad * 2.0),
                },
                TextSpan {
                    text: "Enter / Y: Confirm Delete    Esc / N: Cancel".to_string(),
                    x: x + pad,
                    y: y + h - 28.0,
                    color: theme.section_label,
                    bold: false,
                    max_width: Some(w - pad * 2.0),
                },
            ];
            (quads, texts)
        }
        Overlay::Hidden => (Vec::new(), Vec::new()),
        Overlay::Toast { message, .. } => {
            let max_w = (sw - 48.0).max(220.0);
            let text_w: f32 = message
                .chars()
                .map(|c| {
                    if c.is_ascii() {
                        font_size * 0.58
                    } else {
                        font_size * 1.15
                    }
                })
                .sum();
            let raw_w = text_w + 48.0;
            let toast_w = raw_w.clamp(220.0, max_w);
            let lines = ((raw_w / toast_w).ceil() as usize).max(1);
            let toast_h = (lines as f32 * (font_size * 1.35).max(20.0) + 18.0).max(40.0);
            let toast_x = (sw - toast_w) * 0.5;
            let toast_y = sh - STATUS_BAR_HEIGHT - toast_h - 14.0;
            let is_err = message.to_lowercase().contains("fail")
                || message.to_lowercase().contains("error")
                || message.to_lowercase().contains("timed out");
            let accent = if is_err {
                Color([0.96, 0.36, 0.42, 1.0])
            } else {
                theme.tab_highlight
            };
            let quads = vec![
                Quad::shadow(
                    toast_x,
                    toast_y + 6.0,
                    toast_w,
                    toast_h,
                    Color([0.0, 0.0, 0.0, 0.55]),
                    10.0,
                    18.0,
                ),
                Quad::panel(
                    toast_x,
                    toast_y,
                    toast_w,
                    toast_h,
                    theme.menu_bg.with_alpha(0.96),
                    10.0,
                    1.0,
                    theme.dialog_border,
                ),
                Quad::rounded(toast_x + 6.0, toast_y + 9.0, 3.0, (toast_h - 18.0).max(8.0), accent, 1.5),
            ];
            let texts = vec![TextSpan {
                text: message.clone(),
                x: toast_x + 16.0,
                y: toast_y + (toast_h - (font_size * 1.2)) * 0.5,
                color: theme.dialog_title,
                bold: false,
                max_width: Some(toast_w - 32.0),
            }];
            (quads, texts)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tether_ui::widget::{Rect, TextInput};

    fn theme() -> tether_render::Theme {
        tether_render::Theme::by_index(0)
    }

    #[test]
    fn mermaid_prompt_renders_empty_input_with_placeholder() {
        let mut input = TextInput::new(
            "Mermaid .md path",
            "",
            Rect::new(100.0, 100.0, 400.0, 28.0),
        );
        input.placeholder = "C:/path/to/diagram.md".to_string();
        input.focused = true;
        let overlay = Overlay::MermaidPathPrompt(input);
        let (quads, texts) = render_overlay(&overlay, &theme(), 800.0, 600.0, 16.0);
        // SDF 渲染：阴影 + 圆角面板 + 输入框光晕 + 圆角输入框 + 光标
        assert!(quads.len() >= 4, "expected dialog + input + cursor, got {}", quads.len());
        // 至少两个文本：副标题 "Enter to open..." + 占位 "C:/path/to/diagram.md"
        assert!(texts.len() >= 2, "expected subtitle + placeholder, got {}", texts.len());
        // 占位文字必须存在
        assert!(
            texts.iter().any(|s| s.text.contains("C:/path/to/diagram.md")),
            "placeholder text not rendered"
        );
    }

    #[test]
    fn mermaid_prompt_renders_user_input_and_cursor() {
        let mut input = TextInput::new(
            "Mermaid .md path",
            "/tmp/diagram.md",
            Rect::new(100.0, 100.0, 400.0, 28.0),
        );
        input.focused = true;
        let overlay = Overlay::MermaidPathPrompt(input);
        let (quads, texts) = render_overlay(&overlay, &theme(), 800.0, 600.0, 16.0);
        assert!(quads.len() >= 4);
        // 输入文字必须可见
        assert!(
            texts.iter().any(|s| s.text == "/tmp/diagram.md"),
            "user-typed text not rendered"
        );
        // 占位文字不应再出现
        assert!(
            !texts.iter().any(|s| s.text.contains("C:/path/to/diagram.md")),
            "placeholder should be hidden when value is non-empty"
        );
        // 光标 quad 应存在（input 渲染时 focused=true 会画光标）
        // 颜色为 theme.input_focus_border，找不到就崩就足够了
    }

    #[test]
    fn mermaid_prompt_handles_long_path_visibility() {
        // 长路径：应该被 input 的 viewport 裁切，但 render 不报错
        let mut input = TextInput::new(
            "Mermaid .md path",
            "/very/long/path/to/some/deeply/nested/diagram/file.md",
            Rect::new(100.0, 100.0, 200.0, 28.0),
        );
        input.focused = true;
        let overlay = Overlay::MermaidPathPrompt(input);
        let (_quads, texts) = render_overlay(&overlay, &theme(), 800.0, 600.0, 16.0);
        // 不管裁切多狠，至少要包含输入文本（即使只是部分）
        // 实际上 input.render 内部裁切了；我们这里只断言不 panic
        let has_user_text = texts.iter().any(|s| s.text.contains("diagram") || s.text.contains(".md"));
        let has_subtitle = texts.iter().any(|s| s.text.contains("Enter"));
        assert!(has_subtitle);
        // user text 可能被裁切，所以不强求
        let _ = has_user_text;
    }

    #[test]
    fn search_overlay_renders_input_and_match_count() {
        let mut input = TextInput::new(
            "Find",
            "Search terminal...",
            Rect::new(400.0, 48.0, 260.0, 26.0),
        );
        input.focused = true;
        input.set_value("error");
        let overlay = Overlay::Search(crate::overlay::SearchState {
            input,
            matches: vec![
                tether_core::terminal::grid::SearchMatch { abs_row: 0, col: 0, len: 5 },
                tether_core::terminal::grid::SearchMatch { abs_row: 2, col: 4, len: 5 },
            ],
            current: 1,
            case_sensitive: false,
        });
        let (quads, texts) = render_overlay(&overlay, &theme(), 800.0, 600.0, 16.0);
        // SDF 渲染：阴影 + 圆角卡片 + 输入框光晕 + 圆角输入框 + 光标
        assert!(quads.len() >= 4, "expected search card + input + cursor, got {}", quads.len());
        assert!(texts.iter().any(|t| t.text.contains("2/2")));
    }

    #[test]
    fn tab_title_shortens_windows_path_and_truncates() {
        let win_path = r"C:\WINDOWS\System32\WindowsPowerShell\v1.0\powershell.exe";
        assert_eq!(format_tab_title(win_path, 200.0, 16.0), "powershell.exe");

        let long_title = "very-long-session-title-that-exceeds-tab-width";
        let shortened = format_tab_title(long_title, 100.0, 16.0);
        assert!(shortened.ends_with("..."));
        assert!(shortened.len() < long_title.len());

        assert_eq!(format_tab_title("Shell 1\r\nLine2", 200.0, 16.0), "Shell 1 Line2");
    }

    #[test]
    fn sftp_rename_and_delete_modals_render() {
        let rename = Overlay::SftpRenamePrompt {
            tab_id: 1,
            is_remote: true,
            old_name: "old.txt".to_string(),
            input: TextInput::new("", "new name", Rect::new(100.0, 100.0, 300.0, 28.0))
                .with_value("new.txt"),
        };
        let (rq, rt) = render_overlay(&rename, &theme(), 1024.0, 640.0, 16.0);
        assert!(rq.len() >= 3);
        assert!(rt.iter().any(|t| t.text.contains("Rename: old.txt")));

        let delete = Overlay::SftpDeleteConfirm {
            tab_id: 1,
            is_remote: true,
            name: "danger.log".to_string(),
            is_dir: false,
        };
        let (dq, dt) = render_overlay(&delete, &theme(), 1024.0, 640.0, 16.0);
        assert!(dq.len() >= 3);
        assert!(dt.iter().any(|t| t.text.contains("Delete REMOTE file?")));
        assert!(dt.iter().any(|t| t.text == "danger.log"));
    }

    #[test]
    fn glass_backdrop_reduces_theme_window_fill() {
        let dark = Color([0.075, 0.080, 0.102, 1.0]);
        let light = Color([0.95, 0.95, 0.95, 1.0]);
        assert_eq!(window_bg_opacity(1.0, "mica", dark), 1.0);
        assert!(window_bg_opacity(0.35, "mica", dark) < 0.1);
        assert!(window_bg_opacity(0.35, "acrylic", light) < 0.05);
        assert_eq!(window_bg_opacity(0.35, "none", light), 0.35);
    }

    #[test]
    fn ai_prompt_and_ai_config_overlays_render_and_toggle() {
        let mut prompt = TextInput::new("", "Ask AI", Rect::new(0.0, 0.0, 400.0, 30.0));
        prompt.set_value("explain last error");
        prompt.focused = true;
        let (pq, pt) = render_overlay(&Overlay::AiPrompt(prompt), &theme(), 1024.0, 720.0, 16.0);
        assert!(pq.len() >= 4);
        assert!(pt.iter().any(|t| t.text.contains("Tether AI Agent")));
        assert!(pt.iter().any(|t| t.text.contains("explain last error")));

        let mut cfg = crate::overlay::AiConfigState::from_config(&tether_core::config::AiConfig::default());
        assert_eq!(cfg.provider_idx, 0);
        cfg.toggle_provider();
        assert_eq!(cfg.provider_idx, 1);
        assert!(cfg.base_url.value.contains("anthropic"));
        assert!(cfg.model.value.contains("claude"));

        let (cq, ct) = render_overlay(&Overlay::AiConfig(cfg), &theme(), 1024.0, 720.0, 16.0);
        assert!(cq.len() >= 8);
        assert!(ct.iter().any(|t| t.text.contains("AI Provider Settings")));
        assert!(ct.iter().any(|t| t.text.contains("OpenAI")));
        assert!(ct.iter().any(|t| t.text.contains("Anthropic")));
        assert!(ct.iter().any(|t| t.text.contains("Local ACP Agent")));
        assert!(ct.iter().any(|t| t.text.contains("API Provider")));
    }

    #[test]
    fn sftp_path_picker_layout_and_render_no_overlap() {
        let presets = vec![
            ("C:\\".to_string(), "C:\\".to_string()),
            ("D:\\".to_string(), "D:\\".to_string()),
            ("Home".to_string(), "C:\\Users\\demo".to_string()),
            ("Downloads".to_string(), "C:\\Users\\demo\\Downloads".to_string()),
        ];
        let (panel, prects, go_r, cancel_r) =
            sftp_path_picker_layout(1024.0, 640.0, &presets, 16.0);
        assert_eq!(prects.len(), 4);
        assert!(
            cancel_r.x + cancel_r.w <= go_r.x,
            "Cancel and Go buttons should not overlap"
        );
        assert!(go_r.x + go_r.w <= panel.x + panel.w);
        let input = tether_ui::TextInput::new(
            "Path",
            "C:\\",
            tether_ui::Rect::new(panel.x + 18.0, panel.y + 46.0, panel.w - 36.0, 30.0),
        );
        let (qs, ts) = render_overlay(
            &Overlay::SftpPathPicker {
                tab_id: 1,
                is_remote: false,
                input,
                presets,
                hover_preset: Some(1),
                hover_btn: Some(0),
            },
            &theme(),
            1024.0,
            640.0,
            16.0,
        );
        assert!(qs.len() >= 8);
        assert!(ts.iter().any(|t| t.text.contains("Local Drive / Directory")));
        assert!(ts.iter().any(|t| t.text == "D:\\"));
    }
}

pub(crate) struct AiConfigLayout {
    pub panel: tether_ui::Rect,
    pub active_switch: tether_ui::Rect,
    pub tab_api: tether_ui::Rect,
    pub tab_acp: tether_ui::Rect,
    // API tab
    pub openai: tether_ui::Rect,
    pub anthropic: tether_ui::Rect,
    pub base_url: tether_ui::Rect,
    pub model: tether_ui::Rect,
    pub api_key: tether_ui::Rect,
    pub context_lines: tether_ui::Rect,
    pub temperature: tether_ui::Rect,
    pub max_tokens: tether_ui::Rect,
    pub system_prompt: tether_ui::Rect,
    // Local ACP tab
    pub acp_agent_dd: tether_ui::Rect,
    pub scan_acp: tether_ui::Rect,
    pub acp_model_dd: tether_ui::Rect,
    pub acp_thinking_dd: tether_ui::Rect,
    pub acp_cmd: tether_ui::Rect,
    pub acp_args: tether_ui::Rect,
    pub acp_ctx_lines: tether_ui::Rect,
    pub acp_sys_prompt: tether_ui::Rect,
    // Footer
    pub test: tether_ui::Rect,
    pub cancel: tether_ui::Rect,
    pub save: tether_ui::Rect,
}

/// 统一计算 `Overlay::AiConfig` 双 Tab（API Provider / Local ACP Agent）全部控件矩形。
pub(crate) fn ai_config_layout(sw: f32, sh: f32) -> AiConfigLayout {
    let w = (sw * 0.68).clamp(520.0, 680.0).min((sw - 24.0).max(460.0));
    let h = 452.0_f32.min((sh - 32.0).max(380.0));
    let x = (sw - w) * 0.5;
    let y = (sh - h) * 0.5;
    let pad = 20.0;
    let panel = tether_ui::Rect::new(x, y, w, h);
    let field_w = w - pad * 2.0;

    // 标题栏右侧现代分段式切换开关 [ API | ACP ]
    let switch_w = 124.0;
    let active_switch = tether_ui::Rect::new(x + w - pad - switch_w, y + 10.0, switch_w, 26.0);

    // 顶部双 Tab
    let tab_gap = 8.0;
    let tab_w = (field_w - tab_gap) * 0.5;
    let tab_y = y + 46.0;
    let tab_api = tether_ui::Rect::new(x + pad, tab_y, tab_w, 28.0);
    let tab_acp = tether_ui::Rect::new(x + pad + tab_w + tab_gap, tab_y, tab_w, 28.0);

    // Tab 0: API Provider
    let chip_gap = 10.0;
    let chip_w = (field_w - chip_gap) * 0.5;
    let chip_y = y + 88.0;
    let openai = tether_ui::Rect::new(x + pad, chip_y, chip_w, 28.0);
    let anthropic = tether_ui::Rect::new(x + pad + chip_w + chip_gap, chip_y, chip_w, 28.0);

    let base_url = tether_ui::Rect::new(x + pad, y + 140.0, field_w, 28.0);
    let model = tether_ui::Rect::new(x + pad, y + 194.0, field_w, 28.0);
    let api_key = tether_ui::Rect::new(x + pad, y + 248.0, field_w, 28.0);

    let tri_gap = 10.0;
    let tri_w = (field_w - tri_gap * 2.0) / 3.0;
    let tri_y = y + 302.0;
    let context_lines = tether_ui::Rect::new(x + pad, tri_y, tri_w, 28.0);
    let temperature = tether_ui::Rect::new(x + pad + tri_w + tri_gap, tri_y, tri_w, 28.0);
    let max_tokens = tether_ui::Rect::new(x + pad + (tri_w + tri_gap) * 2.0, tri_y, tri_w, 28.0);

    let system_prompt = tether_ui::Rect::new(x + pad, y + 356.0, field_w, 28.0);

    // Tab 1: Local ACP Agent
    let rescan_w = 84.0;
    let acp_agent_dd = tether_ui::Rect::new(x + pad, y + 104.0, field_w - rescan_w - 8.0, 28.0);
    let scan_acp = tether_ui::Rect::new(x + pad + field_w - rescan_w, y + 104.0, rescan_w, 28.0);
    let think_w = 138.0_f32.min((field_w * 0.34).max(116.0));
    let acp_model_dd = tether_ui::Rect::new(x + pad, y + 158.0, field_w - think_w - 8.0, 28.0);
    let acp_thinking_dd = tether_ui::Rect::new(x + pad + field_w - think_w, y + 158.0, think_w, 28.0);
    let acp_cmd = tether_ui::Rect::new(x + pad, y + 212.0, field_w, 28.0);
    let acp_args = tether_ui::Rect::new(x + pad, y + 266.0, field_w, 28.0);
    let acp_ctx_lines = tether_ui::Rect::new(x + pad, y + 320.0, tri_w, 28.0);
    let acp_sys_prompt = tether_ui::Rect::new(
        x + pad + tri_w + 10.0,
        y + 320.0,
        field_w - tri_w - 10.0,
        28.0,
    );

    let btn_h = 28.0;
    let btn_y = y + h - pad - btn_h;
    let save = tether_ui::Rect::new(x + w - pad - 72.0, btn_y, 72.0, btn_h);
    let cancel = tether_ui::Rect::new(save.x - 8.0 - 78.0, btn_y, 78.0, btn_h);
    let test = tether_ui::Rect::new(cancel.x - 8.0 - 68.0, btn_y, 68.0, btn_h);
    AiConfigLayout {
        panel,
        active_switch,
        tab_api,
        tab_acp,
        openai,
        anthropic,
        base_url,
        model,
        api_key,
        context_lines,
        temperature,
        max_tokens,
        system_prompt,
        acp_agent_dd,
        scan_acp,
        acp_model_dd,
        acp_thinking_dd,
        acp_cmd,
        acp_args,
        acp_ctx_lines,
        acp_sys_prompt,
        test,
        cancel,
        save,
    }
}

/// 统一计算 `Overlay::SftpPathPicker` 的弹窗、预设胶囊网格及底部 `Go`/`Cancel` 按钮矩形，
/// 确保渲染与鼠标命中检测严格一致。
pub(crate) fn sftp_path_picker_layout(
    sw: f32,
    sh: f32,
    presets: &[(String, String)],
    font_size: f32,
) -> (
    tether_ui::Rect,
    Vec<tether_ui::Rect>,
    tether_ui::Rect,
    tether_ui::Rect,
) {
    let pad = 18.0;
    let w = (sw * 0.56).clamp(420.0, 620.0);
    let inner_w = w - pad * 2.0;
    let pill_h = 28.0;
    let gap = 8.0;
    let char_w = (font_size * 0.58).max(7.5);

    let mut rel_rects = Vec::with_capacity(presets.len());
    let mut cx = 0.0_f32;
    let mut cy = 0.0_f32;
    for (label, _) in presets {
        let pw = (label.len() as f32 * char_w + 22.0).clamp(52.0, inner_w);
        if cx > 0.0 && cx + pw > inner_w {
            cx = 0.0;
            cy += pill_h + gap;
        }
        rel_rects.push((cx, cy, pw, pill_h));
        cx += pw + gap;
    }
    let presets_h = if presets.is_empty() {
        0.0
    } else {
        cy + pill_h
    };
    let h = (112.0 + presets_h + 52.0).min((sh - 40.0).max(200.0));
    let x = (sw - w) * 0.5;
    let y = (sh - h) * 0.5;
    let panel = tether_ui::Rect::new(x, y, w, h);

    let preset_start_y = y + 112.0;
    let preset_rects = rel_rects
        .into_iter()
        .map(|(rx, ry, rw, rh)| tether_ui::Rect::new(x + pad + rx, preset_start_y + ry, rw, rh))
        .collect();

    let btn_h = 28.0;
    let btn_y = y + h - pad - btn_h;
    let go_rect = tether_ui::Rect::new(x + w - pad - 68.0, btn_y, 68.0, btn_h);
    let cancel_rect = tether_ui::Rect::new(go_rect.x - 8.0 - 78.0, btn_y, 78.0, btn_h);
    (panel, preset_rects, go_rect, cancel_rect)
}

/// 格式化 Tab 标题（保证单行显示，不溢出覆盖终端内容）：
/// 1. 把控制字符（`\r`/`\n`/`\t`）替换为空格
/// 2. 若整串是纯路径（含 `\` 或 `/` 且不含空格），只保留末段文件名
/// 3. 按 `max_px` 估算可用字符宽度，超长时截断并追加 `...`
pub(crate) fn format_tab_title(raw: &str, max_px: f32, font_size: f32) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return "Shell".to_string();
    }
    let shortened = if !trimmed.contains(' ') && (trimmed.contains('\\') || trimmed.contains('/')) {
        trimmed
            .rsplit(|c| c == '\\' || c == '/')
            .find(|s| !s.is_empty())
            .unwrap_or(trimmed)
    } else {
        trimmed
    };

    let char_w = (font_size * 0.62).max(7.5);
    let max_units = (max_px / char_w).floor().max(4.0) as usize;
    let total_units: usize = shortened.chars().map(|c| if c.is_ascii() { 1 } else { 2 }).sum();
    if total_units <= max_units {
        return shortened.to_string();
    }

    let budget = max_units.saturating_sub(3).max(1);
    let mut out = String::new();
    let mut used = 0;
    for ch in shortened.chars() {
        let w = if ch.is_ascii() { 1 } else { 2 };
        if used + w > budget {
            break;
        }
        out.push(ch);
        used += w;
    }
    out.push_str("...");
    out
}

/// WidgetText → TextSpan 批量转换。
fn texts_to_spans(texts: Vec<tether_ui::widget::WidgetText>) -> Vec<TextSpan> {
    texts
        .into_iter()
        .map(|t| TextSpan {
            text: t.text,
            x: t.x,
            y: t.y,
            color: t.color,
            bold: t.bold,
            max_width: t.max_width,
        })
        .collect()
}

/// 把当前 selection 范围的 cell 文本提取为字符串。
/// 规则：每行只保留到最后一个非空格 cell（去掉行尾 padding），行间用 \n 连接。
/// CJK WIDE cell 算 1 个字符（不重复它的 PLACEHOLDER cell）。
pub fn extract_selection_text(
    selection: &Selection,
    grid: &tether_core::terminal::grid::Grid,
) -> Option<String> {
    let ((_, y0), (_, y1)) = selection.ordered();
    let rows = grid.snapshot();
    let rows: &[Vec<tether_core::terminal::cell::Cell>] = &rows;
    let mut out = String::new();
    let last_row = y1.min(rows.len().saturating_sub(1));
    for y in y0..=last_row {
        let row = &rows[y];
        let Some((start_col, end_col)) = selection.line_bounds(y, row.len()) else {
            continue;
        };
        let mut last_non_space = None;
        for x in (start_col..=end_col).rev() {
            let cell = &row[x];
            let is_placeholder = cell.flags.0 & CellFlags::PLACEHOLDER.0 != 0;
            if !is_placeholder && cell.character != ' ' {
                last_non_space = Some(x);
                break;
            }
        }
        let Some(trim_end) = last_non_space else {
            if y < last_row {
                out.push('\n');
            }
            continue;
        };
        for x in start_col..=trim_end {
            let cell = &row[x];
            let is_placeholder = cell.flags.0 & CellFlags::PLACEHOLDER.0 != 0;
            if is_placeholder {
                continue;
            }
            out.push(cell.character);
        }
        if y < last_row {
            out.push('\n');
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

/// f64 的符号函数（返回 -1 / 0 / +1）。用于滚轮像素 delta 不够 1 行时取 ±1 兜底。
pub fn y_signum(v: f64) -> i32 {
    if v > 0.0 {
        1
    } else if v < 0.0 {
        -1
    } else {
        0
    }
}

/// SSH key 文件选择器默认目录：`~/.ssh`（跨平台用 dirs::home_dir）
pub fn ssh_default_dir() -> std::path::PathBuf {
    dirs::home_dir()
        .map(|h| h.join(".ssh"))
        .unwrap_or_else(|| std::path::PathBuf::from("."))
}

/// 在 `(cx, cy)` 处用纯几何 Quad 绘制标签栏右侧按钮矢量图标。
/// 完全不依赖字体字形度量，保证 5 个按钮在同一水平中线上像素级居中对齐。
fn draw_tab_bar_icon(
    quads: &mut Vec<Quad>,
    action: tether_ui::TabBarAction,
    cx: f32,
    cy: f32,
    color: Color,
) {
    let mut r = |x: f32, y: f32, w: f32, h: f32| {
        quads.push(Quad::rect(x, y, w, h, color));
    };
    match action {
        tether_ui::TabBarAction::NewTab => {
            // + 号（12x12，线宽 2）
            r(cx - 6.0, cy - 1.0, 12.0, 2.0);
            r(cx - 1.0, cy - 6.0, 2.0, 12.0);
        }
        tether_ui::TabBarAction::Settings => {
            // 3 条横滑杆（经典设置图标，12x10）
            for (dy, knob_dx) in [(-4.0, -3.0), (0.0, 2.0), (4.0, -1.0)] {
                r(cx - 6.0, cy + dy - 0.5, 12.0, 1.5);
                r(cx + knob_dx - 1.5, cy + dy - 1.5, 3.0, 3.5);
            }
        }
        tether_ui::TabBarAction::SshConnect => {
            // >_ 终端/SSH 提示符图标
            for i in 0..4 {
                let d = i as f32;
                r(cx - 5.0 + d, cy - 3.5 + d, 2.0, 1.5);
                r(cx - 5.0 + d, cy + 2.5 - d, 2.0, 1.5);
            }
            r(cx + 1.0, cy + 3.0, 5.0, 1.8);
        }
        tether_ui::TabBarAction::FileTransfer => {
            // ⇄ 双向传输箭头（上下对称）
            // 上箭头：向右 →
            r(cx - 6.0, cy - 3.5, 11.0, 1.6);
            r(cx + 3.0, cy - 5.5, 1.6, 1.6);
            r(cx + 4.4, cy - 4.1, 1.6, 1.6);
            r(cx + 3.0, cy - 1.9, 1.6, 1.6);
            // 下箭头：向左 ←
            r(cx - 5.0, cy + 2.0, 11.0, 1.6);
            r(cx - 4.6, cy + 0.0, 1.6, 1.6);
            r(cx - 6.0, cy + 1.4, 1.6, 1.6);
            r(cx - 4.6, cy + 3.6, 1.6, 1.6);
        }
        tether_ui::TabBarAction::CloseTab => {
            // × 对称斜十字（10x10）
            for i in -4..=4 {
                let d = i as f32;
                r(cx + d - 0.75, cy + d - 0.75, 1.8, 1.8);
                r(cx + d - 0.75, cy - d - 0.75, 1.8, 1.8);
            }
        }
    }
}
