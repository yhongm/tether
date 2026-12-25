//! Markdown 与多图 Mermaid 渲染视图（零新依赖，基于 SDF Quad 与 GPU 文本管线）。
//!
//! 支持：
//! - **Markdown 文档流**：H1~H6 标题、段落（CJK 感知自动换行）、无序/有序列表、引用块、围栏代码块、GFM 表格、分割线
//! - **任意多张内嵌 Mermaid 图表**：`flowchart`/`graph`（TD/BT/LR/RL 正交折线连线）、`stateDiagram`、`sequenceDiagram`（参与者/虚实生命线/消息箭头/自调用环路）
//! - **单图隔离容错**：某张 Mermaid 语法有误时仅该卡片显示错误详情，不阻塞文档其他部分
//! - **垂直滚动 + 视口裁剪 + 胶囊滚动条**，完整适配深色/浅色主题

use tether_core::mermaid::{
    LaidOutDiagram, MdBlock, NodeShape, ParsedDiagram, SequenceDiagram,
};
use tether_render::quad::Quad;
use tether_render::{Color, Theme};

use crate::widget::{Rect, WidgetKey, WidgetText};

/// 文档最大阅读栏宽度（避免超宽屏文字行过长，同时容纳 4 层 LR 流程图）。
const DOC_MAX_W: f32 = 1160.0;
/// 文档左右内边距。
const DOC_PAD_X: f32 = 28.0;
/// 文档顶部/底部留白。
const DOC_PAD_Y: f32 = 24.0;
/// Mermaid 卡片头部高度。
const CARD_HEADER_H: f32 = 30.0;
/// Mermaid 卡片内部留白。
const CARD_INNER_PAD: f32 = 16.0;

/// Mermaid / Markdown 视图状态。
#[derive(Debug, Clone)]
pub struct MermaidView {
    /// 兼容旧的单图模式（当 `doc` 为 `None` 时使用）。
    pub diagram: LaidOutDiagram,
    /// Markdown + 多图文档模式（优先使用）。
    pub doc: Option<Vec<MdBlock>>,
    /// 错误信息（文件加载失败或无内容时填入）。
    pub error: Option<String>,
    /// 当前滚动偏移（像素；文档模式 `scroll_y <= 0`，向下滚动减小）。
    pub scroll_x: f32,
    pub scroll_y: f32,
    /// 是否自动等比缩放超宽 Mermaid 图表以适应当前面板宽度。
    pub fit_width: bool,
    /// 最近一次渲染时的参考字体大小（用于 `clamp_scroll` 准确估算文档高度）。
    ref_font_size: f32,
}

impl MermaidView {
    /// 从单个已布局好的 flowchart diagram 构造（保持旧 API 兼容）。
    pub fn new(diagram: LaidOutDiagram) -> Self {
        Self {
            diagram,
            doc: None,
            error: None,
            scroll_x: 0.0,
            scroll_y: 0.0,
            fit_width: false,
            ref_font_size: 16.0,
        }
    }

    /// 从 Markdown + 多图 Mermaid 文档块列表构造。
    pub fn from_document(blocks: Vec<MdBlock>) -> Self {
        Self {
            diagram: LaidOutDiagram::default(),
            doc: Some(blocks),
            error: None,
            scroll_x: 0.0,
            scroll_y: 0.0,
            fit_width: false,
            ref_font_size: 16.0,
        }
    }

    /// 从单个 `ParsedDiagram`（流程图/状态图/时序图）构造卡片化视图。
    pub fn from_parsed(kind_label: impl Into<String>, source: impl Into<String>, diagram: ParsedDiagram) -> Self {
        Self::from_document(vec![MdBlock::MermaidBlock {
            kind_label: kind_label.into(),
            diagram: Ok(diagram),
            source: source.into(),
        }])
    }

    /// 显示错误信息（例如加载失败、解析失败）的轻量 view。
    pub fn error(msg: impl Into<String>) -> Self {
        Self {
            diagram: LaidOutDiagram::default(),
            doc: None,
            error: Some(msg.into()),
            scroll_x: 0.0,
            scroll_y: 0.0,
            fit_width: false,
            ref_font_size: 16.0,
        }
    }

    /// 切换超宽 Mermaid 图表「适应宽度」自动缩放模式。
    pub fn toggle_fit_width(&mut self) {
        self.fit_width = !self.fit_width;
        if self.fit_width {
            self.scroll_x = 0.0;
        }
    }

    /// 回到顶部 / 居中显示。
    pub fn fit_to_area(&mut self, area_w: f32, area_h: f32) {
        let _ = (area_w, area_h);
        self.scroll_x = 0.0;
        self.scroll_y = 0.0;
    }

    /// 更新参考字体大小（供外部按需同步）。
    pub fn set_font_size(&mut self, font_size: f32) {
        self.ref_font_size = font_size.max(10.0);
    }

    /// 把 scroll 限制在合理范围。
    pub fn clamp_scroll(&mut self, area_w: f32, area_h: f32) {
        if area_w <= 0.0 || area_h <= 0.0 {
            self.scroll_x = 0.0;
            self.scroll_y = 0.0;
            return;
        }
        if let Some(blocks) = &self.doc {
            let content_w = (area_w - DOC_PAD_X * 2.0).clamp(240.0, DOC_MAX_W);
            let total_h = measure_document_height(blocks, content_w, self.ref_font_size);
            let max_scroll_down = (total_h - area_h).max(0.0);
            self.scroll_y = self.scroll_y.clamp(-max_scroll_down, 0.0);
            let max_pan_x = (max_diagram_width(blocks) + CARD_INNER_PAD * 2.0 - content_w).max(0.0) * 0.6;
            self.scroll_x = self.scroll_x.clamp(-max_pan_x, max_pan_x);
            return;
        }

        let cw = self.diagram.canvas_w;
        let ch = self.diagram.canvas_h;
        if cw <= 0.0 || ch <= 0.0 {
            self.scroll_x = 0.0;
            self.scroll_y = 0.0;
            return;
        }
        let limit_x = ((cw - area_w).max(0.0) * 0.8).max(area_w * 0.5);
        let limit_y = ((ch - area_h).max(0.0) * 0.8).max(area_h * 0.5);
        self.scroll_x = self.scroll_x.clamp(-limit_x, limit_x);
        self.scroll_y = self.scroll_y.clamp(-limit_y, limit_y);
    }

    /// 处理鼠标滚轮事件。`delta_y` 单位为 line（正数向下滚）。
    pub fn on_wheel(&mut self, delta_y: f32, area_w: f32, area_h: f32) {
        let step = (area_h * 0.09).max(32.0);
        self.scroll_y -= delta_y.signum() * step * delta_y.abs().min(8.0);
        self.clamp_scroll(area_w, area_h);
    }

    /// 处理键盘 pan / 滚动。返回 true 表示状态有变化。
    pub fn on_key(&mut self, key: WidgetKey, area_w: f32, area_h: f32) -> bool {
        let step_x = (area_w * 0.16).max(40.0);
        let step_y = (area_h * 0.16).max(48.0);
        let page_y = (area_h * 0.82).max(120.0);
        let mut changed = false;
        match key {
            WidgetKey::ArrowLeft => {
                self.scroll_x += step_x;
                changed = true;
            }
            WidgetKey::ArrowRight => {
                self.scroll_x -= step_x;
                changed = true;
            }
            WidgetKey::ArrowUp => {
                self.scroll_y += step_y;
                changed = true;
            }
            WidgetKey::ArrowDown => {
                self.scroll_y -= step_y;
                changed = true;
            }
            WidgetKey::PageUp => {
                self.scroll_y += page_y;
                changed = true;
            }
            WidgetKey::PageDown => {
                self.scroll_y -= page_y;
                changed = true;
            }
            WidgetKey::Home => {
                self.fit_to_area(area_w, area_h);
                self.clamp_scroll(area_w, area_h);
                changed = true;
            }
            _ => {}
        }
        if changed {
            self.clamp_scroll(area_w, area_h);
        }
        changed
    }
}

/// 将错误文案按面板可用宽度显式折行（支持长无空格路径按字符断行），
/// 配合动态 `card_h` 确保错误文案绝不溢出红框。
fn wrap_error_text(err: &str, max_w: f32, font_size: f32) -> Vec<String> {
    let char_w = (font_size * 0.56).max(6.0);
    let max_units = (max_w / char_w).floor().max(12.0) as usize;
    let mut out = Vec::new();
    for raw_line in err.lines() {
        if raw_line.is_empty() {
            out.push(String::new());
            continue;
        }
        let mut cur = String::new();
        let mut cur_units = 0usize;
        for ch in raw_line.chars() {
            let u = if ch.is_ascii() { 1 } else { 2 };
            if cur_units + u > max_units && !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
                cur_units = 0;
            }
            cur.push(ch);
            cur_units += u;
        }
        if !cur.is_empty() {
            out.push(cur);
        }
    }
    if out.is_empty() {
        out.push(err.to_string());
    }
    out
}

/// 渲染主入口：在 tab 内容区 (`area`) 内绘制 Markdown 文档流或单张 Mermaid 图表。
pub fn render_mermaid(
    view: &MermaidView,
    theme: &Theme,
    area: Rect,
    font_size: f32,
) -> (Vec<Quad>, Vec<WidgetText>) {
    let mut quads: Vec<Quad> = Vec::new();
    let mut texts: Vec<WidgetText> = Vec::new();
    let fs = font_size.max(10.0);

    // 主背景（轻微保留透明度质感，但不影响图表可读性）
    let bg = theme.default_bg;
    quads.push(Quad::rect(area.x, area.y, area.w, area.h, bg));

    if let Some(err) = &view.error {
        let card_w = (area.w - 48.0).clamp(240.0, 760.0);
        let card_x = area.x + (area.w - card_w) * 0.5;
        let card_y = area.y + 40.0;
        let inner_w = (card_w - 32.0).max(120.0);
        let lines = wrap_error_text(err, inner_w, fs);
        let line_h = (fs * 1.4).max(18.0);
        let card_h = (44.0 + lines.len().max(1) as f32 * line_h + 16.0).max(88.0);
        quads.push(Quad::panel(
            card_x,
            card_y,
            card_w,
            card_h,
            Color([0.24, 0.08, 0.10, 0.92]),
            8.0,
            1.5,
            Color([0.92, 0.36, 0.42, 0.95]),
        ));
        texts.push(WidgetText {
            text: "Mermaid / Markdown Error".to_string(),
            x: card_x + 16.0,
            y: card_y + 14.0,
            color: Color([1.0, 0.58, 0.62, 1.0]),
            bold: true,
            max_width: None,
        });
        for (idx, line) in lines.iter().enumerate() {
            texts.push(WidgetText {
                text: line.clone(),
                x: card_x + 16.0,
                y: card_y + 42.0 + idx as f32 * line_h,
                color: theme.default_fg,
                bold: false,
                max_width: None,
            });
        }
        return (quads, texts);
    }

    if let Some(blocks) = &view.doc {
        if blocks.is_empty() {
            texts.push(WidgetText {
                text: "(empty document)".to_string(),
                x: area.x + 24.0,
                y: area.y + 24.0,
                color: theme.section_label,
                bold: false,
                max_width: None,
            });
            return (quads, texts);
        }
        render_document_flow(
            blocks,
            view.scroll_x,
            view.scroll_y,
            view.fit_width,
            theme,
            area,
            fs,
            &mut quads,
            &mut texts,
        );
        return (quads, texts);
    }

    if view.diagram.nodes.is_empty() {
        texts.push(WidgetText {
            text: "(empty diagram)".to_string(),
            x: area.x + 24.0,
            y: area.y + 24.0,
            color: theme.section_label,
            bold: false,
            max_width: None,
        });
        return (quads, texts);
    }

    // 旧的单图模式：居中绘制升级后的正交折线流程图
    let cx_off = area.x + area.w * 0.5 - view.diagram.canvas_w * 0.5 + view.scroll_x;
    let cy_off = area.y + area.h * 0.5 - view.diagram.canvas_h * 0.5 + view.scroll_y;
    render_flowchart_diagram(
        &view.diagram,
        cx_off,
        cy_off,
        1.0,
        theme,
        fs,
        area,
        &mut quads,
        &mut texts,
    );
    texts.push(WidgetText {
        text: "Mermaid".to_string(),
        x: area.x + 12.0,
        y: area.y + 8.0,
        color: theme.section_label,
        bold: true,
        max_width: None,
    });
    (quads, texts)
}

/// 渲染 Markdown 文档流与多张内嵌 Mermaid 卡片。
#[allow(clippy::too_many_arguments)]
fn render_document_flow(
    blocks: &[MdBlock],
    scroll_x: f32,
    scroll_y: f32,
    fit_width: bool,
    theme: &Theme,
    area: Rect,
    fs: f32,
    quads: &mut Vec<Quad>,
    texts: &mut Vec<WidgetText>,
) {
    let content_w = (area.w - DOC_PAD_X * 2.0).clamp(240.0, DOC_MAX_W);
    let content_x = area.x + (area.w - content_w) * 0.5;
    let line_h = (fs * 1.42).max(18.0);
    let char_w = ascii_char_w(fs);

    let total_h = measure_document_height(blocks, content_w, fs);
    let max_scroll = (total_h - area.h).max(0.0);
    let scroll_top = (-scroll_y).clamp(0.0, max_scroll);
    let mut y = area.y + DOC_PAD_Y - scroll_top;

    let clip_top = area.y;
    let clip_bottom = area.y + area.h;
    let is_light = theme.default_bg.luma() > 0.5;

    let push_quad_clipped = |q: Quad, out: &mut Vec<Quad>| {
        let y0 = q.y.max(clip_top);
        let y1 = (q.y + q.h).min(clip_bottom);
        if y1 > y0 && q.w > 0.0 {
            let mut cq = q;
            cq.y = y0;
            cq.h = y1 - y0;
            out.push(cq);
        }
    };

    let push_text_visible = |t: WidgetText, out: &mut Vec<WidgetText>| {
        if t.y >= clip_top - 2.0 && t.y + line_h * 0.72 <= clip_bottom {
            out.push(t);
        }
    };

    for block in blocks {
        match block {
            MdBlock::Heading { level, text } => {
                let top_gap = match level {
                    1 => 14.0,
                    2 => 16.0,
                    _ => 10.0,
                };
                y += top_gap;
                let wrapped = wrap_text(text, content_w, char_w);
                let color = match level {
                    1 | 2 => theme.dialog_title,
                    3 => theme.tab_highlight,
                    _ => theme.section_label,
                };
                let prefix = match level {
                    1 => "",
                    2 => "",
                    3 => "▪ ",
                    _ => "› ",
                };
                for (idx, line) in wrapped.iter().enumerate() {
                    let rendered = if idx == 0 && !prefix.is_empty() {
                        format!("{prefix}{line}")
                    } else {
                        line.clone()
                    };
                    push_text_visible(
                        WidgetText {
                            text: rendered,
                            x: content_x,
                            y,
                            color,
                            bold: true,
                            max_width: None,
                        },
                        texts,
                    );
                    y += line_h * 1.12;
                }
                if *level == 1 {
                    y += 4.0;
                    push_quad_clipped(
                        Quad::rect(content_x, y, content_w, 2.0, theme.tab_highlight),
                        quads,
                    );
                    y += 14.0;
                } else if *level == 2 {
                    y += 3.0;
                    push_quad_clipped(
                        Quad::rect(content_x, y, content_w, 1.0, theme.divider),
                        quads,
                    );
                    y += 11.0;
                } else {
                    y += 6.0;
                }
            }
            MdBlock::Paragraph(text) => {
                let wrapped = wrap_text(text, content_w, char_w);
                for line in &wrapped {
                    push_text_visible(
                        WidgetText {
                            text: line.clone(),
                            x: content_x,
                            y,
                            color: theme.default_fg,
                            bold: false,
                            max_width: None,
                        },
                        texts,
                    );
                    y += line_h;
                }
                y += 10.0;
            }
            MdBlock::BulletItem { indent, text } => {
                let ix = content_x + (*indent as f32 * 20.0) + 18.0;
                let max_w = (content_w - (*indent as f32 * 20.0) - 22.0).max(120.0);
                let dot_y = y + fs * 0.48;
                push_quad_clipped(
                    Quad::rounded(ix - 12.0, dot_y, 5.0, 5.0, theme.tab_highlight, 2.5),
                    quads,
                );
                let wrapped = wrap_text(text, max_w, char_w);
                for line in &wrapped {
                    push_text_visible(
                        WidgetText {
                            text: line.clone(),
                            x: ix,
                            y,
                            color: theme.default_fg,
                            bold: false,
                            max_width: None,
                        },
                        texts,
                    );
                    y += line_h;
                }
                y += 5.0;
            }
            MdBlock::OrderedItem {
                indent,
                index,
                text,
            } => {
                let num_x = content_x + (*indent as f32 * 20.0);
                let marker = format!("{index}.");
                let marker_w = (approx_text_w(&marker, char_w) + 8.0).max(24.0);
                let ix = num_x + marker_w;
                let max_w = (content_w - (ix - content_x) - 4.0).max(120.0);
                push_text_visible(
                    WidgetText {
                        text: marker,
                        x: num_x,
                        y,
                        color: theme.tab_highlight,
                        bold: true,
                        max_width: None,
                    },
                    texts,
                );
                let wrapped = wrap_text(text, max_w, char_w);
                for line in &wrapped {
                    push_text_visible(
                        WidgetText {
                            text: line.clone(),
                            x: ix,
                            y,
                            color: theme.default_fg,
                            bold: false,
                            max_width: None,
                        },
                        texts,
                    );
                    y += line_h;
                }
                y += 5.0;
            }
            MdBlock::Blockquote(text) => {
                let pad_y = 10.0;
                let inner_w = (content_w - 32.0).max(120.0);
                let mut lines = Vec::new();
                for para in text.lines() {
                    lines.extend(wrap_text(para, inner_w, char_w));
                }
                if lines.is_empty() {
                    lines.push(String::new());
                }
                let box_h = pad_y * 2.0 + lines.len() as f32 * line_h;
                let q_bg = if is_light {
                    Color([0.92, 0.94, 0.97, 0.95])
                } else {
                    theme.dialog_bg.with_alpha(0.75)
                };
                if y + box_h >= clip_top && y <= clip_bottom {
                    push_quad_clipped(Quad::rounded(content_x, y, content_w, box_h, q_bg, 6.0), quads);
                    push_quad_clipped(
                        Quad::rounded(content_x, y, 4.0, box_h, theme.tab_highlight, 2.0),
                        quads,
                    );
                }
                let mut ly = y + pad_y;
                for line in &lines {
                    push_text_visible(
                        WidgetText {
                            text: line.clone(),
                            x: content_x + 16.0,
                            y: ly,
                            color: theme.section_label,
                            bold: false,
                            max_width: None,
                        },
                        texts,
                    );
                    ly += line_h;
                }
                y += box_h + 12.0;
            }
            MdBlock::CodeBlock { lang, code } => {
                let header_h = if lang.is_empty() { 0.0 } else { 24.0 };
                let pad_y = 10.0;
                let code_lines: Vec<&str> = if code.is_empty() {
                    vec![""]
                } else {
                    code.lines().collect()
                };
                let code_line_h = (fs * 1.28).max(16.0);
                let box_h = header_h + pad_y * 2.0 + code_lines.len() as f32 * code_line_h;
                if y + box_h >= clip_top && y <= clip_bottom {
                    push_quad_clipped(
                        Quad::panel(
                            content_x,
                            y,
                            content_w,
                            box_h,
                            theme.input_bg,
                            8.0,
                            1.0,
                            theme.divider,
                        ),
                        quads,
                    );
                    if !lang.is_empty() {
                        push_quad_clipped(
                            Quad::rounded(content_x + 1.0, y + 1.0, content_w - 2.0, header_h, theme.tab_active, 7.0),
                            quads,
                        );
                        push_text_visible(
                            WidgetText {
                                text: lang.to_ascii_uppercase(),
                                x: content_x + 12.0,
                                y: y + 4.0,
                                color: theme.section_label,
                                bold: true,
                                max_width: None,
                            },
                            texts,
                        );
                    }
                    let mut ly = y + header_h + pad_y;
                    let code_color = if is_light {
                        theme.default_fg
                    } else {
                        Color([0.82, 0.87, 0.96, 1.0])
                    };
                    for cl in &code_lines {
                        let clipped = truncate_to_width(cl, content_w - 28.0, char_w);
                        push_text_visible(
                            WidgetText {
                                text: clipped,
                                x: content_x + 14.0,
                                y: ly,
                                color: code_color,
                                bold: false,
                                max_width: None,
                            },
                            texts,
                        );
                        ly += code_line_h;
                    }
                }
                y += box_h + 12.0;
            }
            MdBlock::Table { headers, rows } => {
                let col_count = headers
                    .len()
                    .max(rows.iter().map(Vec::len).max().unwrap_or(0))
                    .max(1);
                let col_w = content_w / col_count as f32;
                let row_h = (line_h + 10.0).max(28.0);
                let table_h = (1 + rows.len()) as f32 * row_h;

                if y + table_h >= clip_top && y <= clip_bottom {
                    push_quad_clipped(
                        Quad::panel(
                            content_x,
                            y,
                            content_w,
                            table_h,
                            theme.dialog_bg.with_alpha(0.55),
                            6.0,
                            1.0,
                            theme.divider,
                        ),
                        quads,
                    );
                    // 表头背景
                    push_quad_clipped(
                        Quad::rounded(content_x + 1.0, y + 1.0, content_w - 2.0, row_h - 1.0, theme.tab_active, 5.0),
                        quads,
                    );
                    for (ci, h) in headers.iter().enumerate() {
                        let tx = content_x + ci as f32 * col_w + 10.0;
                        let clipped = truncate_to_width(h, col_w - 18.0, char_w);
                        push_text_visible(
                            WidgetText {
                                text: clipped,
                                x: tx,
                                y: y + (row_h - fs) * 0.30,
                                color: theme.dialog_title,
                                bold: true,
                                max_width: None,
                            },
                            texts,
                        );
                    }
                    // 数据行
                    for (ri, row) in rows.iter().enumerate() {
                        let ry = y + (ri + 1) as f32 * row_h;
                        if ri % 2 == 1 {
                            let zebra = if is_light {
                                Color([0.0, 0.0, 0.0, 0.03])
                            } else {
                                Color([1.0, 1.0, 1.0, 0.03])
                            };
                            push_quad_clipped(
                                Quad::rect(content_x + 1.0, ry, content_w - 2.0, row_h, zebra),
                                quads,
                            );
                        }
                        push_quad_clipped(
                            Quad::rect(content_x, ry, content_w, 1.0, theme.divider.with_alpha(0.6)),
                            quads,
                        );
                        for (ci, cell) in row.iter().enumerate().take(col_count) {
                            let tx = content_x + ci as f32 * col_w + 10.0;
                            let clipped = truncate_to_width(cell, col_w - 18.0, char_w);
                            push_text_visible(
                                WidgetText {
                                    text: clipped,
                                    x: tx,
                                    y: ry + (row_h - fs) * 0.30,
                                    color: theme.default_fg,
                                    bold: false,
                                    max_width: None,
                                },
                                texts,
                            );
                        }
                    }
                    // 列分隔线
                    for ci in 1..col_count {
                        let lx = content_x + ci as f32 * col_w;
                        push_quad_clipped(
                            Quad::rect(lx, y + 1.0, 1.0, table_h - 2.0, theme.divider.with_alpha(0.5)),
                            quads,
                        );
                    }
                }
                y += table_h + 14.0;
            }
            MdBlock::Rule => {
                y += 8.0;
                push_quad_clipped(
                    Quad::rect(content_x, y, content_w, 1.0, theme.divider),
                    quads,
                );
                y += 14.0;
            }
            MdBlock::MermaidBlock {
                kind_label,
                diagram,
                source,
            } => {
                let (inner_w, inner_h) = mermaid_block_size(diagram, source, content_w, fs, fit_width);
                let card_h = CARD_HEADER_H + CARD_INNER_PAD * 2.0 + inner_h;

                if y + card_h >= clip_top && y <= clip_bottom {
                    let is_err = diagram.is_err();
                    let border_col = if is_err {
                        Color([0.92, 0.36, 0.42, 0.90])
                    } else {
                        theme.dialog_border
                    };
                    let dot_col = if is_err {
                        Color([0.97, 0.46, 0.56, 1.0])
                    } else if kind_label.contains("SEQUENCE") {
                        Color([0.45, 0.85, 0.79, 1.0])
                    } else if kind_label.contains("STATE") {
                        Color([0.88, 0.69, 0.41, 1.0])
                    } else {
                        theme.tab_highlight
                    };

                    push_quad_clipped(
                        Quad::panel(
                            content_x,
                            y,
                            content_w,
                            card_h,
                            theme.dialog_bg,
                            10.0,
                            1.2,
                            border_col,
                        ),
                        quads,
                    );
                    push_quad_clipped(
                        Quad::rounded(
                            content_x + 1.0,
                            y + 1.0,
                            content_w - 2.0,
                            CARD_HEADER_H,
                            theme.tab_active,
                            9.0,
                        ),
                        quads,
                    );
                    push_quad_clipped(
                        Quad::rect(
                            content_x + 1.0,
                            y + CARD_HEADER_H,
                            content_w - 2.0,
                            1.0,
                            theme.divider,
                        ),
                        quads,
                    );
                    push_quad_clipped(
                        Quad::rounded(content_x + 12.0, y + 11.0, 8.0, 8.0, dot_col, 4.0),
                        quads,
                    );
                    push_text_visible(
                        WidgetText {
                            text: kind_label.clone(),
                            x: content_x + 26.0,
                            y: y + 6.0,
                            color: theme.dialog_title,
                            bold: true,
                            max_width: None,
                        },
                        texts,
                    );

                    let diagram_clip = Rect::new(
                        content_x + 2.0,
                        (y + CARD_HEADER_H + 2.0).max(clip_top),
                        (content_w - 4.0).max(0.0),
                        ((y + card_h - 2.0).min(clip_bottom)
                            - (y + CARD_HEADER_H + 2.0).max(clip_top))
                            .max(0.0),
                    );

                    let scale = if fit_width && inner_w > (content_w - 24.0).max(120.0) {
                        ((content_w - 24.0) / inner_w).clamp(0.45, 1.0)
                    } else {
                        1.0
                    };
                    let scaled_w = inner_w * scale;
                    // 超宽图表默认左对齐（避免居中导致首节点直接切出左边界），Fit 或正常宽度居中显示
                    let origin_x = if scaled_w > content_w - 24.0 {
                        content_x + 12.0 + scroll_x
                    } else {
                        content_x + (content_w - scaled_w) * 0.5 + scroll_x
                    };
                    let origin_y = y + CARD_HEADER_H + CARD_INNER_PAD;

                    match diagram {
                        Ok(ParsedDiagram::Flowchart(fc)) => {
                            let resolved =
                                resolve_flowchart_for_width(fc, source, content_w, fit_width);
                            render_flowchart_diagram(
                                resolved.as_ref(),
                                origin_x,
                                origin_y,
                                scale,
                                theme,
                                fs,
                                diagram_clip,
                                quads,
                                texts,
                            );
                        }
                        Ok(ParsedDiagram::Sequence(seq)) => {
                            render_sequence_diagram(
                                seq,
                                origin_x,
                                origin_y,
                                scale,
                                theme,
                                fs,
                                diagram_clip,
                                quads,
                                texts,
                            );
                        }
                        Err(err_msg) => {
                            push_text_visible(
                                WidgetText {
                                    text: format!("Parse error: {err_msg}"),
                                    x: content_x + 16.0,
                                    y: origin_y,
                                    color: Color([1.0, 0.58, 0.62, 1.0]),
                                    bold: true,
                                    max_width: None,
                                },
                                texts,
                            );
                            let mut sy = origin_y + line_h + 4.0;
                            for sl in source.lines().take(5) {
                                push_text_visible(
                                    WidgetText {
                                        text: truncate_to_width(sl, content_w - 32.0, char_w),
                                        x: content_x + 16.0,
                                        y: sy,
                                        color: theme.section_label,
                                        bold: false,
                                        max_width: None,
                                    },
                                    texts,
                                );
                                sy += (fs * 1.25).max(15.0);
                            }
                        }
                    }
                }
                y += card_h + 18.0;
            }
        }
    }

    // 胶囊滚动条（仅内容超出视口高度时显示）
    if total_h > area.h + 1.0 {
        let track_x = area.x + area.w - 9.0;
        let track_y = area.y + 6.0;
        let track_h = (area.h - 12.0).max(24.0);
        let ratio = (area.h / total_h).clamp(0.06, 1.0);
        let thumb_h = (track_h * ratio).max(28.0);
        let progress = (scroll_top / max_scroll).clamp(0.0, 1.0);
        let thumb_y = track_y + (track_h - thumb_h) * progress;
        quads.push(Quad::rounded(
            track_x,
            track_y,
            5.0,
            track_h,
            theme.divider.with_alpha(0.32),
            2.5,
        ));
        quads.push(Quad::rounded(
            track_x,
            thumb_y,
            5.0,
            thumb_h,
            theme.tab_highlight.with_alpha(0.85),
            2.5,
        ));
    }
}

/// 渲染 Flowchart / StateDiagram（正交折线连线 + 清晰三角箭头 + SDF 节点卡片）。
#[allow(clippy::too_many_arguments)]
fn render_flowchart_diagram(
    diagram: &LaidOutDiagram,
    cx_off: f32,
    cy_off: f32,
    scale: f32,
    theme: &Theme,
    font_size: f32,
    clip: Rect,
    quads: &mut Vec<Quad>,
    texts: &mut Vec<WidgetText>,
) {
    if clip.h <= 0.0 || clip.w <= 0.0 {
        return;
    }
    let clip_top = clip.y;
    let clip_bottom = clip.y + clip.h;
    let clip_left = clip.x;
    let clip_right = clip.x + clip.w;
    let char_w = ascii_char_w(font_size);
    let is_light = theme.default_bg.luma() > 0.5;

    let edge_color = if is_light {
        Color([0.36, 0.42, 0.52, 0.95])
    } else {
        Color([0.56, 0.64, 0.78, 0.95])
    };
    let arrow_color = theme.tab_highlight;
    let node_bg = if is_light {
        Color([0.96, 0.97, 0.99, 1.0])
    } else {
        Color([0.145, 0.160, 0.210, 1.0])
    };
    let node_border = theme.tab_highlight.with_alpha(0.75);
    let node_text = theme.dialog_title;

    let push_q = |q: Quad, out: &mut Vec<Quad>| {
        let x0 = q.x.max(clip_left);
        let y0 = q.y.max(clip_top);
        let x1 = (q.x + q.w).min(clip_right);
        let y1 = (q.y + q.h).min(clip_bottom);
        if x1 > x0 && y1 > y0 {
            let mut cq = q;
            cq.x = x0;
            cq.y = y0;
            cq.w = x1 - x0;
            cq.h = y1 - y0;
            out.push(cq);
        }
    };

    // 1. 先绘制正交折线边
    for e in &diagram.edges {
        let from = (cx_off + e.from_anchor.0 * scale, cy_off + e.from_anchor.1 * scale);
        let to = (cx_off + e.to_anchor.0 * scale, cy_off + e.to_anchor.1 * scale);
        let stroke = 2.0;

        if diagram.direction.layered_horizontal() {
            let mid_x = (from.0 + to.0) * 0.5;
            if (from.1 - to.1).abs() < 1.0 {
                push_q(hline(from.0, to.0, from.1, stroke, edge_color), quads);
            } else {
                push_q(hline(from.0, mid_x, from.1, stroke, edge_color), quads);
                push_q(vline(mid_x, from.1, to.1, stroke, edge_color), quads);
                push_q(hline(mid_x, to.0, to.1, stroke, edge_color), quads);
            }
            if e.arrow {
                let dir_right = to.0 >= mid_x;
                draw_arrowhead_h(to.0, to.1, dir_right, arrow_color, clip, quads);
            }
        } else {
            let mid_y = (from.1 + to.1) * 0.5;
            if (from.0 - to.0).abs() < 1.0 {
                push_q(vline(from.0, from.1, to.1, stroke, edge_color), quads);
            } else {
                push_q(vline(from.0, from.1, mid_y, stroke, edge_color), quads);
                push_q(hline(from.0, to.0, mid_y, stroke, edge_color), quads);
                push_q(vline(to.0, mid_y, to.1, stroke, edge_color), quads);
            }
            if e.arrow {
                let dir_down = to.1 >= mid_y;
                draw_arrowhead_v(to.0, to.1, dir_down, arrow_color, clip, quads);
            }
        }
    }

    // 2. 绘制节点
    for n in &diagram.nodes {
        let nw = n.width * scale;
        let nh = n.height * scale;
        let nx = n.x * scale + cx_off;
        let ny = n.y * scale + cy_off;
        let l = nx - nw * 0.5;
        let t = ny - nh * 0.5;
        let radius = match n.shape {
            NodeShape::Ellipse => nw.min(nh) * 0.5,
            NodeShape::RoundRect => 10.0 * scale,
            NodeShape::Diamond => 6.0 * scale,
            NodeShape::Rect => 5.0 * scale,
        };
        let border = match n.shape {
            NodeShape::Diamond => Color([0.88, 0.69, 0.41, 0.95]),
            NodeShape::Ellipse => Color([0.45, 0.85, 0.79, 0.95]),
            _ => node_border,
        };
        let fill = if n.id == "__start__" || n.id == "__end__" {
            theme.tab_highlight.with_alpha(0.28)
        } else {
            node_bg
        };
        push_q(
            Quad::panel(l, t, nw, nh, fill, radius, 1.5, border),
            quads,
        );

        let lines: Vec<&str> = if n.label.is_empty() {
            vec![""]
        } else {
            n.label.lines().collect()
        };
        let line_h = (font_size + 2.0).max(16.0);
        let total_h = line_h * lines.len() as f32;
        let mut ty = ny - total_h * 0.5;
        for line in lines {
            let max_lbl_w = (nw - 10.0).min(clip.w - 8.0).max(18.0);
            let display_line = if scale < 0.99 || approx_text_w(line, char_w) > max_lbl_w {
                truncate_to_width(line, max_lbl_w, char_w)
            } else {
                line.to_string()
            };
            let lw = approx_text_w(&display_line, char_w);
            let tx = (nx - lw * 0.5).max(clip_left + 2.0);
            let avail_right = (clip_right - tx - 2.0).max(0.0);
            if ty >= clip_top - 2.0 && ty + font_size * 0.8 <= clip_bottom && avail_right > 12.0 {
                let final_line = if lw > avail_right {
                    truncate_to_width(&display_line, avail_right, char_w)
                } else {
                    display_line
                };
                if !final_line.is_empty() {
                    texts.push(WidgetText {
                        text: final_line,
                        x: tx,
                        y: ty,
                        color: node_text,
                        bold: false,
                        max_width: None,
                    });
                }
            }
            ty += line_h;
        }
    }

    // 3. 绘制边标签（带小背景胶囊；缩放较小时若节点间距放不下则跳过，避免压住节点框）
    let pill_bg = if is_light {
        Color([1.0, 1.0, 1.0, 0.94])
    } else {
        theme.dialog_bg.with_alpha(0.95)
    };
    for e in &diagram.edges {
        if let Some(label) = &e.label {
            let sx = e.from_anchor.0 * scale;
            let sy = e.from_anchor.1 * scale;
            let tx = e.to_anchor.0 * scale;
            let ty = e.to_anchor.1 * scale;
            let gap = if diagram.direction.layered_horizontal() {
                (tx - sx).abs()
            } else {
                (ty - sy).abs()
            };
            let lw = approx_text_w(label, char_w);
            let pw = lw + 10.0;
            if scale < 0.95 && gap < pw + 6.0 {
                continue;
            }
            let mx = (sx + tx) * 0.5 + cx_off;
            let my = (sy + ty) * 0.5 + cy_off;
            let ph = font_size + 4.0;
            let px = mx - pw * 0.5;
            let py = my - ph * 0.5;
            push_q(
                Quad::panel(px, py, pw, ph, pill_bg, 4.0, 1.0, theme.divider),
                quads,
            );
            let lx = mx - lw * 0.5;
            if py + 1.0 >= clip_top - 2.0
                && py + font_size * 0.8 <= clip_bottom
                && lx >= clip_left
                && lx + lw <= clip_right
            {
                texts.push(WidgetText {
                    text: label.clone(),
                    x: lx,
                    y: py + 1.0,
                    color: if is_light {
                        Color([0.48, 0.32, 0.05, 1.0])
                    } else {
                        Color([0.96, 0.84, 0.48, 1.0])
                    },
                    bold: false,
                    max_width: None,
                });
            }
        }
    }
}

/// 渲染 `sequenceDiagram`（参与者头部/虚线生命线/实虚消息箭头/自调用环路）。
#[allow(clippy::too_many_arguments)]
fn render_sequence_diagram(
    seq: &SequenceDiagram,
    ox: f32,
    oy: f32,
    scale: f32,
    theme: &Theme,
    font_size: f32,
    clip: Rect,
    quads: &mut Vec<Quad>,
    texts: &mut Vec<WidgetText>,
) {
    if clip.h <= 0.0 || clip.w <= 0.0 || seq.participants.is_empty() {
        return;
    }
    let clip_top = clip.y;
    let clip_bottom = clip.y + clip.h;
    let clip_left = clip.x;
    let clip_right = clip.x + clip.w;
    let char_w = ascii_char_w(font_size);
    let is_light = theme.default_bg.luma() > 0.5;
    let accent = Color([0.45, 0.85, 0.79, 1.0]);
    let line_col = if is_light {
        Color([0.36, 0.42, 0.52, 0.90])
    } else {
        Color([0.62, 0.70, 0.82, 0.90])
    };
    let box_bg = if is_light {
        Color([0.96, 0.98, 0.98, 1.0])
    } else {
        Color([0.135, 0.165, 0.195, 1.0])
    };

    let push_q = |q: Quad, out: &mut Vec<Quad>| {
        let x0 = q.x.max(clip_left);
        let y0 = q.y.max(clip_top);
        let x1 = (q.x + q.w).min(clip_right);
        let y1 = (q.y + q.h).min(clip_bottom);
        if x1 > x0 && y1 > y0 {
            let mut cq = q;
            cq.x = x0;
            cq.y = y0;
            cq.w = x1 - x0;
            cq.h = y1 - y0;
            out.push(cq);
        }
    };

    // 1. 生命线（虚线）
    let life_top = oy + (seq.header_y + seq.header_h) * scale;
    let life_bottom = oy + seq.lifeline_bottom_y * scale;
    for p in &seq.participants {
        let px = ox + p.x * scale;
        let mut ly = life_top + 4.0;
        while ly < life_bottom {
            let end_y = (ly + 7.0).min(life_bottom);
            push_q(
                Quad::rect(px - 0.75, ly, 1.5, end_y - ly, theme.divider),
                quads,
            );
            ly += 12.0;
        }
    }

    // 2. 参与者头部框
    let hy = oy + seq.header_y * scale;
    let hh = seq.header_h * scale;
    for p in &seq.participants {
        let pw = p.width * scale;
        let px = ox + p.x * scale;
        let bx = px - pw * 0.5;
        push_q(
            Quad::panel(bx, hy, pw, hh, box_bg, 7.0 * scale, 1.5, accent),
            quads,
        );
        let display_lbl = if scale < 0.99 {
            truncate_to_width(&p.label, (pw - 8.0).max(20.0), char_w)
        } else {
            p.label.clone()
        };
        let lw = approx_text_w(&display_lbl, char_w);
        let ty = hy + (hh - font_size) * 0.28;
        let tx = px - lw * 0.5;
        if ty >= clip_top - 2.0
            && ty + font_size * 0.8 <= clip_bottom
            && tx >= clip_left
            && tx + lw <= clip_right
        {
            texts.push(WidgetText {
                text: display_lbl,
                x: tx,
                y: ty,
                color: theme.dialog_title,
                bold: true,
                max_width: None,
            });
        }
    }

    let label_bg = theme.dialog_bg.with_alpha(0.95);
    // 3. 消息箭头与标签
    for m in &seq.messages {
        let fx = ox + seq.participants[m.from_idx].x * scale;
        let tx = ox + seq.participants[m.to_idx].x * scale;
        let my = oy + m.y * scale;

        if m.from_idx == m.to_idx {
            let loop_w = 34.0 * scale;
            let loop_h = 20.0 * scale;
            draw_dashed_or_solid_h(fx, fx + loop_w, my - 4.0, 1.8, m.dashed, line_col, clip, quads);
            push_q(vline(fx + loop_w, my - 4.0, my + loop_h - 4.0, 1.8, line_col), quads);
            draw_dashed_or_solid_h(fx, fx + loop_w, my + loop_h - 4.0, 1.8, m.dashed, line_col, clip, quads);
            draw_arrowhead_h(fx, my + loop_h - 4.0, false, accent, clip, quads);
            if !m.label.is_empty() && my - 8.0 >= clip_top - 2.0 && my + font_size * 0.8 <= clip_bottom {
                let lw = approx_text_w(&m.label, char_w);
                let lx = fx + loop_w + 9.0;
                if lx >= clip_left && lx + lw <= clip_right {
                    push_q(
                        Quad::rounded(fx + loop_w + 5.0, my - 5.0, lw + 8.0, font_size + 4.0, label_bg, 4.0),
                        quads,
                    );
                    texts.push(WidgetText {
                        text: m.label.clone(),
                        x: lx,
                        y: my - 4.0,
                        color: theme.default_fg,
                        bold: false,
                        max_width: None,
                    });
                }
            }
        } else {
            let going_right = tx > fx;
            draw_dashed_or_solid_h(fx, tx, my, 1.8, m.dashed, line_col, clip, quads);
            draw_arrowhead_h(tx, my, going_right, accent, clip, quads);
            if !m.label.is_empty() {
                let span_w = ((tx - fx).abs() - 10.0).max(24.0);
                let display_lbl = if scale < 0.99 {
                    truncate_to_width(&m.label, span_w, char_w)
                } else {
                    m.label.clone()
                };
                let lw = approx_text_w(&display_lbl, char_w);
                let lx = (fx + tx) * 0.5 - lw * 0.5;
                let ly = my - font_size - 6.0;
                if ly >= clip_top - 2.0
                    && ly + font_size * 0.8 <= clip_bottom
                    && lx >= clip_left
                    && lx + lw <= clip_right
                {
                    push_q(
                        Quad::rounded(lx - 4.0, ly - 1.0, lw + 8.0, font_size + 4.0, label_bg, 4.0),
                        quads,
                    );
                    texts.push(WidgetText {
                        text: display_lbl,
                        x: lx,
                        y: ly,
                        color: theme.default_fg,
                        bold: false,
                        max_width: None,
                    });
                }
            }
        }
    }
}

fn hline(x1: f32, x2: f32, y: f32, thickness: f32, color: Color) -> Quad {
    let min_x = x1.min(x2);
    let w = (x2 - x1).abs().max(thickness);
    Quad::rect(min_x, y - thickness * 0.5, w, thickness, color)
}

fn vline(x: f32, y1: f32, y2: f32, thickness: f32, color: Color) -> Quad {
    let min_y = y1.min(y2);
    let h = (y2 - y1).abs().max(thickness);
    Quad::rect(x - thickness * 0.5, min_y, thickness, h, color)
}

fn draw_dashed_or_solid_h(
    x1: f32,
    x2: f32,
    y: f32,
    thickness: f32,
    dashed: bool,
    color: Color,
    clip: Rect,
    quads: &mut Vec<Quad>,
) {
    let clip_q = |q: Quad, out: &mut Vec<Quad>| {
        let x0 = q.x.max(clip.x);
        let y0 = q.y.max(clip.y);
        let ex = (q.x + q.w).min(clip.x + clip.w);
        let ey = (q.y + q.h).min(clip.y + clip.h);
        if ex > x0 && ey > y0 {
            let mut cq = q;
            cq.x = x0;
            cq.y = y0;
            cq.w = ex - x0;
            cq.h = ey - y0;
            out.push(cq);
        }
    };
    if !dashed {
        clip_q(hline(x1, x2, y, thickness, color), quads);
        return;
    }
    let min_x = x1.min(x2);
    let max_x = x1.max(x2);
    let mut cx = min_x;
    while cx < max_x {
        let ex = (cx + 7.0).min(max_x);
        clip_q(Quad::rect(cx, y - thickness * 0.5, ex - cx, thickness, color), quads);
        cx += 12.0;
    }
}

/// 竖直方向的阶梯三角形箭头（朝下或朝上）。
fn draw_arrowhead_v(x: f32, tip_y: f32, down: bool, color: Color, clip: Rect, quads: &mut Vec<Quad>) {
    for step in 0..5 {
        let hw = step as f32 * 1.3 + 1.0;
        let y = if down {
            tip_y - (step as f32 * 1.6) - 1.5
        } else {
            tip_y + (step as f32 * 1.6)
        };
        if y + 2.0 >= clip.y && y <= clip.y + clip.h && x + hw >= clip.x && x - hw <= clip.x + clip.w {
            quads.push(Quad::rect(x - hw, y, hw * 2.0, 2.0, color));
        }
    }
}

/// 水平方向的阶梯三角形箭头（朝右或朝左）。
fn draw_arrowhead_h(tip_x: f32, y: f32, right: bool, color: Color, clip: Rect, quads: &mut Vec<Quad>) {
    for step in 0..5 {
        let hh = step as f32 * 1.3 + 1.0;
        let x = if right {
            tip_x - (step as f32 * 1.6) - 1.5
        } else {
            tip_x + (step as f32 * 1.6)
        };
        if y + hh >= clip.y && y - hh <= clip.y + clip.h && x + 2.0 >= clip.x && x <= clip.x + clip.w {
            quads.push(Quad::rect(x, y - hh, 2.0, hh * 2.0, color));
        }
    }
}

fn resolve_flowchart_for_width<'a>(
    fc: &'a LaidOutDiagram,
    source: &str,
    content_w: f32,
    fit_width: bool,
) -> std::borrow::Cow<'a, LaidOutDiagram> {
    if !fit_width
        && fc.direction.layered_horizontal()
        && fc.canvas_w > (content_w - 24.0).max(160.0)
    {
        if let Some(vertical) = tether_core::mermaid::relayout_flowchart_vertical(source) {
            if vertical.canvas_w < fc.canvas_w {
                return std::borrow::Cow::Owned(vertical);
            }
        }
    }
    std::borrow::Cow::Borrowed(fc)
}

fn mermaid_block_size(
    diagram: &Result<ParsedDiagram, String>,
    source: &str,
    content_w: f32,
    fs: f32,
    fit_width: bool,
) -> (f32, f32) {
    match diagram {
        Ok(ParsedDiagram::Flowchart(d)) => {
            let resolved = resolve_flowchart_for_width(d, source, content_w, fit_width);
            (resolved.canvas_w, resolved.canvas_h)
        }
        Ok(ParsedDiagram::Sequence(s)) => (s.canvas_w, s.canvas_h),
        Err(_) => {
            let line_h = (fs * 1.25).max(15.0);
            let lines = source.lines().count().clamp(1, 5) as f32;
            (content_w - 32.0, (fs * 1.42).max(18.0) + 6.0 + lines * line_h)
        }
    }
}

fn max_diagram_width(blocks: &[MdBlock]) -> f32 {
    blocks
        .iter()
        .map(|b| match b {
            MdBlock::MermaidBlock { diagram, .. } => match diagram {
                Ok(ParsedDiagram::Flowchart(d)) => d.canvas_w,
                Ok(ParsedDiagram::Sequence(s)) => s.canvas_w,
                Err(_) => 0.0,
            },
            _ => 0.0,
        })
        .fold(0.0_f32, f32::max)
}

/// 计算 Markdown 文档总高度（与 `render_document_flow` 保持严格一致）。
pub fn measure_document_height(blocks: &[MdBlock], content_w: f32, fs: f32) -> f32 {
    let line_h = (fs * 1.42).max(18.0);
    let char_w = ascii_char_w(fs);
    let mut h = DOC_PAD_Y * 2.0;

    for block in blocks {
        match block {
            MdBlock::Heading { level, text } => {
                let top_gap = match level {
                    1 => 14.0,
                    2 => 16.0,
                    _ => 10.0,
                };
                h += top_gap;
                let lines = wrap_text(text, content_w, char_w).len().max(1);
                h += lines as f32 * line_h * 1.12;
                h += match level {
                    1 => 18.0,
                    2 => 14.0,
                    _ => 6.0,
                };
            }
            MdBlock::Paragraph(text) => {
                h += wrap_text(text, content_w, char_w).len().max(1) as f32 * line_h + 10.0;
            }
            MdBlock::BulletItem { indent, text } => {
                let max_w = (content_w - (*indent as f32 * 20.0) - 22.0).max(120.0);
                h += wrap_text(text, max_w, char_w).len().max(1) as f32 * line_h + 5.0;
            }
            MdBlock::OrderedItem {
                indent,
                index,
                text,
            } => {
                let marker = format!("{index}.");
                let marker_w = (approx_text_w(&marker, char_w) + 8.0).max(24.0);
                let max_w = (content_w - (*indent as f32 * 20.0) - marker_w - 4.0).max(120.0);
                h += wrap_text(text, max_w, char_w).len().max(1) as f32 * line_h + 5.0;
            }
            MdBlock::Blockquote(text) => {
                let inner_w = (content_w - 32.0).max(120.0);
                let mut count = 0usize;
                for para in text.lines() {
                    count += wrap_text(para, inner_w, char_w).len();
                }
                let lines = count.max(1);
                h += 20.0 + lines as f32 * line_h + 12.0;
            }
            MdBlock::CodeBlock { lang, code } => {
                let header_h = if lang.is_empty() { 0.0 } else { 24.0 };
                let code_lines = code.lines().count().max(1);
                let code_line_h = (fs * 1.28).max(16.0);
                h += header_h + 20.0 + code_lines as f32 * code_line_h + 12.0;
            }
            MdBlock::Table { rows, .. } => {
                let row_h = (line_h + 10.0).max(28.0);
                h += (1 + rows.len()) as f32 * row_h + 14.0;
            }
            MdBlock::Rule => {
                h += 22.0;
            }
            MdBlock::MermaidBlock {
                diagram, source, ..
            } => {
                let (_, inner_h) = mermaid_block_size(diagram, source, content_w, fs, false);
                h += CARD_HEADER_H + CARD_INNER_PAD * 2.0 + inner_h + 18.0;
            }
        }
    }
    h
}

fn ascii_char_w(font_size: f32) -> f32 {
    (font_size * 0.56).max(6.0)
}

fn glyph_w(c: char, char_w: f32) -> f32 {
    if c.is_ascii() {
        char_w
    } else {
        char_w * 1.9
    }
}

fn approx_text_w(s: &str, char_w: f32) -> f32 {
    s.chars().map(|c| glyph_w(c, char_w)).sum()
}

/// CJK 感知自动换行。
fn wrap_text(text: &str, max_w: f32, char_w: f32) -> Vec<String> {
    if text.is_empty() {
        return vec![String::new()];
    }
    let limit = max_w.max(char_w * 6.0);
    let mut lines = Vec::new();
    let mut cur = String::new();
    let mut cur_w = 0.0;

    for ch in text.chars() {
        if ch == '\n' {
            lines.push(cur);
            cur = String::new();
            cur_w = 0.0;
            continue;
        }
        let cw = glyph_w(ch, char_w);
        if !cur.is_empty() && cur_w + cw > limit {
            if let Some(sp) = cur.rfind(' ') {
                if sp > cur.len() / 2 {
                    let rest = cur[sp + 1..].to_string();
                    cur.truncate(sp);
                    lines.push(cur);
                    cur = rest;
                    cur_w = approx_text_w(&cur, char_w);
                } else {
                    lines.push(cur);
                    cur = String::new();
                    cur_w = 0.0;
                }
            } else {
                lines.push(cur);
                cur = String::new();
                cur_w = 0.0;
            }
            if ch == ' ' && cur.is_empty() {
                continue;
            }
        }
        cur.push(ch);
        cur_w += cw;
    }
    if !cur.is_empty() || lines.is_empty() {
        lines.push(cur);
    }
    lines
}

fn truncate_to_width(s: &str, max_w: f32, char_w: f32) -> String {
    if approx_text_w(s, char_w) <= max_w {
        return s.to_string();
    }
    let mut out = String::new();
    let mut w = 0.0;
    let ell_w = char_w * 2.0;
    for c in s.chars() {
        let cw = glyph_w(c, char_w);
        if w + cw + ell_w > max_w {
            out.push('…');
            break;
        }
        out.push(c);
        w += cw;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widget::WidgetKey;

    fn simple_view() -> MermaidView {
        let src = "flowchart TD\n    A[Start] --> B[Middle] --> C[End]";
        let raw = tether_core::mermaid::parse_diagram(src).unwrap();
        MermaidView::new(tether_core::mermaid::layout_diagram(&raw))
    }

    #[test]
    fn test_fit_to_area_resets_scroll() {
        let mut view = simple_view();
        view.scroll_x = 100.0;
        view.scroll_y = -100.0;
        view.fit_to_area(800.0, 600.0);
        assert_eq!(view.scroll_x, 0.0);
        assert_eq!(view.scroll_y, 0.0);
    }

    #[test]
    fn test_clamp_keeps_canvas_roughly_visible() {
        let mut view = simple_view();
        view.scroll_x = 1_000_000.0;
        view.scroll_y = -1_000_000.0;
        view.clamp_scroll(800.0, 600.0);
        assert!(view.scroll_x.is_finite());
        assert!(view.scroll_y.is_finite());
        assert!(view.scroll_x < 10_000.0);
        assert!(view.scroll_y > -10_000.0);
    }

    #[test]
    fn test_on_wheel_pans_vertically() {
        let mut view = simple_view();
        view.fit_to_area(800.0, 600.0);
        let initial = view.scroll_y;
        view.on_wheel(1.0, 800.0, 600.0);
        assert!(view.scroll_y < initial, "scroll_y 应减少（向下滚）");
    }

    #[test]
    fn test_on_key_arrow_keys_pan() {
        let mut view = simple_view();
        view.fit_to_area(800.0, 600.0);
        view.on_key(WidgetKey::ArrowDown, 800.0, 600.0);
        let sy = view.scroll_y;
        assert!(sy < 0.0, "ArrowDown 应下移画布 → scroll_y 变小");
        view.on_key(WidgetKey::ArrowUp, 800.0, 600.0);
        assert_eq!(view.scroll_y, 0.0);
    }

    #[test]
    fn test_on_key_home_resets() {
        let mut view = simple_view();
        view.scroll_y = 200.0;
        view.on_key(WidgetKey::Home, 800.0, 600.0);
        assert_eq!(view.scroll_y, 0.0);
    }

    #[test]
    fn test_on_key_other_keys_no_change() {
        let mut view = simple_view();
        view.scroll_x = 42.0;
        let changed = view.on_key(WidgetKey::Enter, 800.0, 600.0);
        assert!(!changed);
        assert_eq!(view.scroll_x, 42.0);
    }

    #[test]
    fn test_render_with_scroll_shifts() {
        let view = simple_view();
        let area = Rect::new(0.0, 0.0, 1024.0, 768.0);
        let theme = tether_render::Theme::by_index(0);
        let (qs, ts) = render_mermaid(&view, &theme, area, 16.0);
        assert!(!qs.is_empty(), "应有背景 quad");
        assert!(!ts.is_empty(), "应有标题文本");
    }

    #[test]
    fn test_render_markdown_multi_mermaid_and_sequence() {
        let md = r#"# Architecture Doc

Intro **bold** text with `code` and [link](https://example.com).

## Flow
```mermaid
flowchart LR
    A[Client] -->|REQ| B[Server]
```

## Sequence
```mermaid
sequenceDiagram
    participant C as Client
    participant S as Server
    C->>S: Connect
    S-->>C: Ready
    S->>S: Warmup
```

## Broken
```mermaid
unknownDiagram
    foo -> bar
```

| Module | Status |
|--------|--------|
| Core   | OK     |

> Quote line
"#;
        let blocks = tether_core::mermaid::parse_markdown_document(md, false);
        let mut view = MermaidView::from_document(blocks);
        let theme = tether_render::Theme::by_index(0);
        let area = Rect::new(0.0, 0.0, 1100.0, 1600.0);
        let (qs, ts) = render_mermaid(&view, &theme, area, 16.0);
        assert!(qs.len() > 20, "应绘制多卡片/表格/箭头/生命线");
        assert!(ts.iter().any(|t| t.text.contains("FLOWCHART")));
        assert!(ts.iter().any(|t| t.text.contains("SEQUENCE")));
        assert!(ts.iter().any(|t| t.text.contains("ERROR")));
        assert!(ts.iter().any(|t| t.text.contains("Connect")));

        // 滚动到顶部/底部边界不应超出 [-(total-area), 0]
        view.on_wheel(10.0, 1100.0, 400.0);
        assert!(view.scroll_y <= 0.0);
        view.on_key(WidgetKey::Home, 1100.0, 400.0);
        assert_eq!(view.scroll_y, 0.0);
    }

    #[test]
    fn test_fit_width_toggle_and_strict_horizontal_clipping() {
        let md = r#"```mermaid
flowchart LR
    A[Markdown 文件] -->|parse| B[块级 AST]
    B -->|layout| C[SDF Quad + Glyphon]
    C --> D[屏幕呈现]
```"#;
        let blocks = tether_core::mermaid::parse_markdown_document(md, false);
        let mut view = MermaidView::from_document(blocks);
        assert!(!view.fit_width);
        let narrow = Rect::new(400.0, 30.0, 420.0, 500.0);
        let theme = tether_render::Theme::by_index(0);

        // 非 Fit 模式下超宽图也绝不能把文字绘制到面板左边界之外
        let (_, ts_normal) = render_mermaid(&view, &theme, narrow, 16.0);
        assert!(
            ts_normal.iter().all(|t| t.x >= narrow.x),
            "文字不应越过左边界漏到终端区"
        );

        // 开启 Fit 模式后应等比缩放且仍严格受裁剪边界约束
        view.scroll_x = 120.0;
        view.toggle_fit_width();
        assert!(view.fit_width);
        assert_eq!(view.scroll_x, 0.0);
        let (qs_fit, ts_fit) = render_mermaid(&view, &theme, narrow, 16.0);
        assert!(qs_fit.len() > 4);
        assert!(
            ts_fit.iter().all(|t| t.x >= narrow.x),
            "Fit 模式文字也不应越界"
        );
    }

    #[test]
    fn error_card_wraps_long_path_and_expands_height() {
        let err = "Failed to read D:\\codeRepo\\tether\\target\\release\\memory_7-29.md: 系统找不到指定的文件。 (os error 2)";
        let view = MermaidView::error(err);
        let area = Rect::new(500.0, 36.0, 420.0, 500.0);
        let theme = tether_render::Theme::by_index(0);
        let (qs, ts) = render_mermaid(&view, &theme, area, 18.0);
        let card = &qs[1];
        assert!(
            card.h > 88.0,
            "expected dynamic card height > 88.0 for wrapped error, got {}",
            card.h
        );
        // 所有错误行都必须严格落在卡片内部（留出底部内边距）
        let max_text_y = ts.iter().skip(1).map(|t| t.y).fold(0.0_f32, f32::max);
        assert!(
            max_text_y + 18.0 <= card.y + card.h,
            "error text ({max_text_y}) overflows card bottom ({})",
            card.y + card.h
        );
        assert!(ts.len() >= 4, "expected long error to wrap into multiple lines");
    }

    #[test]
    fn readme_multiline_flowchart_lr_renders_all_nodes_in_narrow_pane() {
        let md = r#"```mermaid
flowchart LR
    Core["tether-core\n(Grid / VT / ConPTY / Unix PTY\nSSH / SFTP / Vault / Mermaid)"]
    Render["tether-render\n(wgpu / glyphon / SDF Quad / Theme)"]
    UI["tether-ui\n(Flex Layout / Widgets / Split Tree\nSettings / SSH / SFTP / Markdown View)"]
    App["tether (app)\n(winit Event Loop / Preview Pane\nCLI render & view / IPC)"]

    Core --> Render --> UI --> App
    Core --> UI
    Core --> App
```"#;
        let blocks = tether_core::mermaid::parse_markdown_document(md, false);
        assert_eq!(blocks.len(), 1);
        match &blocks[0] {
            MdBlock::MermaidBlock { diagram: Ok(ParsedDiagram::Flowchart(fc)), .. } => {
                assert_eq!(fc.nodes.len(), 4);
                assert!(fc.nodes[0].label.contains('\n'), "literal \\n should be unescaped");
                assert!(!fc.nodes[0].label.contains("\\n"));
            }
            other => panic!("expected parsed flowchart, got {other:?}"),
        }
        let view = MermaidView::from_document(blocks);
        let pane = Rect::new(500.0, 36.0, 500.0, 900.0);
        let theme = tether_render::Theme::by_index(0);
        let (_, ts) = render_mermaid(&view, &theme, pane, 18.0);
        for needle in ["tether-core", "tether-render", "tether-ui", "tether (app)"] {
            assert!(
                ts.iter().any(|t| t.text.contains(needle)),
                "missing node label `{needle}` in rendered texts: {:?}",
                ts.iter().map(|t| &t.text).collect::<Vec<_>>()
            );
        }
    }
}
