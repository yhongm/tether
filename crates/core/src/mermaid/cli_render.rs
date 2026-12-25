//! 零依赖命令行 ANSI / Unicode 渲染器（直接在终端 stdout 输出 Markdown 与 Mermaid 图表）。
//!
//! 复用 `parse_markdown_document` / `ParsedDiagram` 解析结果，使用 `unicode-width`
//! 精确对齐 CJK 中文宽字符与 Unicode 框线。

use unicode_width::UnicodeWidthChar;

use super::{
    parse_markdown_document, LaidOutDiagram, MdBlock, ParsedDiagram, SequenceDiagram,
};

const RESET: &str = "\x1b[0m";
const BOLD: &str = "\x1b[1m";
const DIM: &str = "\x1b[2m";
const FG_CYAN: &str = "\x1b[38;2;115;218;202m";
const FG_BLUE: &str = "\x1b[38;2;122;162;247m";
const FG_YELLOW: &str = "\x1b[38;2;224;175;104m";
const FG_RED: &str = "\x1b[38;2;247;118;142m";
const FG_MUTED: &str = "\x1b[38;2;130;140;165m";
const FG_WHITE: &str = "\x1b[38;2;225;232;245m";

/// 将 Markdown 或裸 Mermaid 文本直接渲染为适合终端 stdout 的 ANSI / Unicode 字符串。
pub fn render_document_ansi(input: &str, force_bare_mermaid: bool, max_cols: usize, use_ansi: bool) -> String {
    let blocks = parse_markdown_document(input, force_bare_mermaid);
    render_blocks_ansi(&blocks, max_cols, use_ansi)
}

/// 将已解析的 `Vec<MdBlock>` 渲染为终端 ANSI / Unicode 字符串。
pub fn render_blocks_ansi(blocks: &[MdBlock], max_cols: usize, use_ansi: bool) -> String {
    if blocks.is_empty() {
        return String::new();
    }
    let cols = max_cols.max(36);
    let paint = |code: &str, text: &str| -> String {
        if use_ansi {
            format!("{code}{text}{RESET}")
        } else {
            text.to_string()
        }
    };
    let mut out = String::new();

    for block in blocks {
        match block {
            MdBlock::Heading { level, text } => {
                let (color, rule_ch) = match level {
                    1 => (FG_CYAN, Some('━')),
                    2 => (FG_BLUE, Some('─')),
                    3 => (FG_YELLOW, None),
                    _ => (FG_MUTED, None),
                };
                let prefix = match level {
                    1 | 2 => "",
                    3 => "▪ ",
                    _ => "› ",
                };
                let heading = format!("{prefix}{text}");
                if use_ansi {
                    out.push_str(&format!("{BOLD}{color}{heading}{RESET}\n"));
                } else {
                    out.push_str(&format!("{heading}\n"));
                }
                if let Some(ch) = rule_ch {
                    let w = display_width(&heading).clamp(12, cols);
                    let line: String = std::iter::repeat_n(ch, w).collect();
                    out.push_str(&paint(color, &line));
                    out.push('\n');
                }
                out.push('\n');
            }
            MdBlock::Paragraph(text) => {
                for line in wrap_unicode(text, cols) {
                    out.push_str(&paint(FG_WHITE, &line));
                    out.push('\n');
                }
                out.push('\n');
            }
            MdBlock::BulletItem { indent, text } => {
                let pad = "  ".repeat(*indent);
                let bullet = paint(FG_CYAN, "•");
                let prefix_w = indent * 2 + 2;
                let lines = wrap_unicode(text, cols.saturating_sub(prefix_w).max(20));
                for (i, line) in lines.iter().enumerate() {
                    if i == 0 {
                        out.push_str(&format!("{pad}{bullet} {}\n", paint(FG_WHITE, line)));
                    } else {
                        out.push_str(&format!("{pad}  {}\n", paint(FG_WHITE, line)));
                    }
                }
            }
            MdBlock::OrderedItem {
                indent,
                index,
                text,
            } => {
                let pad = "  ".repeat(*indent);
                let num = format!("{index}.");
                let num_styled = if use_ansi {
                    format!("{BOLD}{FG_BLUE}{num}{RESET}")
                } else {
                    num.clone()
                };
                let prefix_w = indent * 2 + display_width(&num) + 1;
                let lines = wrap_unicode(text, cols.saturating_sub(prefix_w).max(20));
                let cont_pad = " ".repeat(display_width(&num) + 1);
                for (i, line) in lines.iter().enumerate() {
                    if i == 0 {
                        out.push_str(&format!("{pad}{num_styled} {}\n", paint(FG_WHITE, line)));
                    } else {
                        out.push_str(&format!("{pad}{cont_pad}{}\n", paint(FG_WHITE, line)));
                    }
                }
            }
            MdBlock::Blockquote(text) => {
                let bar = paint(FG_BLUE, "│ ");
                for para in text.lines() {
                    for line in wrap_unicode(para, cols.saturating_sub(2).max(20)) {
                        if use_ansi {
                            out.push_str(&format!("{bar}{DIM}{FG_MUTED}{line}{RESET}\n"));
                        } else {
                            out.push_str(&format!("{bar}{line}\n"));
                        }
                    }
                }
                out.push('\n');
            }
            MdBlock::CodeBlock { lang, code } => {
                let title = if lang.is_empty() {
                    "CODE".to_string()
                } else {
                    lang.to_ascii_uppercase()
                };
                render_framed_lines(&mut out, &title, code.lines(), cols, FG_MUTED, FG_WHITE, use_ansi);
                out.push('\n');
            }
            MdBlock::Table { headers, rows } => {
                render_table_unicode(&mut out, headers, rows, cols, use_ansi);
                out.push('\n');
            }
            MdBlock::Rule => {
                let line: String = std::iter::repeat_n('─', cols.min(72)).collect();
                out.push_str(&paint(FG_MUTED, &line));
                out.push_str("\n\n");
            }
            MdBlock::MermaidBlock {
                kind_label,
                diagram,
                source,
            } => {
                match diagram {
                    Ok(ParsedDiagram::Flowchart(fc)) => {
                        let color = if kind_label.contains("STATE") {
                            FG_YELLOW
                        } else {
                            FG_BLUE
                        };
                        let lines = render_flowchart_unicode(fc, cols.saturating_sub(4).max(32));
                        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
                        render_framed_lines(&mut out, kind_label, refs, cols, color, FG_WHITE, use_ansi);
                    }
                    Ok(ParsedDiagram::Sequence(seq)) => {
                        let lines = render_sequence_unicode(seq, cols.saturating_sub(4).max(32));
                        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
                        render_framed_lines(&mut out, kind_label, refs, cols, FG_CYAN, FG_WHITE, use_ansi);
                    }
                    Err(err) => {
                        let mut lines = vec![format!("Parse error: {err}")];
                        for sl in source.lines().take(4) {
                            lines.push(sl.to_string());
                        }
                        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
                        render_framed_lines(&mut out, kind_label, refs, cols, FG_RED, FG_RED, use_ansi);
                    }
                }
                out.push('\n');
            }
        }
    }

    out
}

fn render_framed_lines<'a>(
    out: &mut String,
    title: &str,
    lines: impl IntoIterator<Item = &'a str>,
    max_cols: usize,
    border_color: &str,
    text_color: &str,
    use_ansi: bool,
) {
    let paint = |code: &str, s: &str| -> String {
        if use_ansi {
            format!("{code}{s}{RESET}")
        } else {
            s.to_string()
        }
    };
    let collected: Vec<String> = lines.into_iter().map(str::to_string).collect();
    let max_body_w = collected
        .iter()
        .map(|l| display_width(l))
        .max()
        .unwrap_or(0);
    let title_w = display_width(title) + 4;
    let inner_w = max_body_w.max(title_w).max(24).min(max_cols.saturating_sub(4).max(24));

    let dash_fill = inner_w.saturating_sub(display_width(title) + 2);
    let top = format!(
        "╭─ {title} {}╮",
        "─".repeat(dash_fill + 1)
    );
    out.push_str(&paint(border_color, &top));
    out.push('\n');

    if collected.is_empty() {
        let empty = format!("│ {} │", " ".repeat(inner_w));
        out.push_str(&paint(border_color, "│ "));
        out.push_str(&" ".repeat(inner_w));
        out.push_str(&paint(border_color, " │"));
        out.push('\n');
        let _ = empty;
    } else {
        for line in &collected {
            let clipped = truncate_unicode(line, inner_w);
            let pad = inner_w.saturating_sub(display_width(&clipped));
            out.push_str(&paint(border_color, "│ "));
            out.push_str(&paint(text_color, &clipped));
            if pad > 0 {
                out.push_str(&" ".repeat(pad));
            }
            out.push_str(&paint(border_color, " │"));
            out.push('\n');
        }
    }

    let bottom = format!("╰{}╯", "─".repeat(inner_w + 2));
    out.push_str(&paint(border_color, &bottom));
    out.push('\n');
}

fn render_table_unicode(
    out: &mut String,
    headers: &[String],
    rows: &[Vec<String>],
    max_cols: usize,
    use_ansi: bool,
) {
    let col_count = headers
        .len()
        .max(rows.iter().map(Vec::len).max().unwrap_or(0));
    if col_count == 0 {
        return;
    }
    let mut widths = vec![3usize; col_count];
    for (i, h) in headers.iter().enumerate() {
        widths[i] = widths[i].max(display_width(h));
    }
    for row in rows {
        for (i, cell) in row.iter().enumerate().take(col_count) {
            widths[i] = widths[i].max(display_width(cell));
        }
    }

    // 表格过宽时按比例压缩列宽
    let borders_w = col_count * 3 + 1;
    let avail = max_cols.saturating_sub(borders_w).max(col_count * 3);
    let total_w: usize = widths.iter().sum();
    if total_w > avail {
        let scale = avail as f64 / total_w as f64;
        for w in &mut widths {
            *w = ((*w as f64 * scale).floor() as usize).max(3);
        }
    }

    let make_sep = |l: &str, m: &str, r: &str| -> String {
        let segs: Vec<String> = widths.iter().map(|&w| "─".repeat(w + 2)).collect();
        format!("{l}{}{r}", segs.join(m))
    };
    let paint = |code: &str, s: &str| -> String {
        if use_ansi {
            format!("{code}{s}{RESET}")
        } else {
            s.to_string()
        }
    };

    out.push_str(&paint(FG_MUTED, &make_sep("┌", "┬", "┐")));
    out.push('\n');

    // 表头
    for (i, &w) in widths.iter().enumerate() {
        let cell = headers.get(i).map(String::as_str).unwrap_or("");
        let clipped = truncate_unicode(cell, w);
        let pad = w.saturating_sub(display_width(&clipped));
        out.push_str(&paint(FG_MUTED, "│ "));
        if use_ansi {
            out.push_str(&format!("{BOLD}{FG_CYAN}{clipped}{RESET}"));
        } else {
            out.push_str(&clipped);
        }
        out.push_str(&" ".repeat(pad));
        out.push(' ');
    }
    out.push_str(&paint(FG_MUTED, "│"));
    out.push('\n');

    out.push_str(&paint(FG_MUTED, &make_sep("├", "┼", "┤")));
    out.push('\n');

    for row in rows {
        for (i, &w) in widths.iter().enumerate() {
            let cell = row.get(i).map(String::as_str).unwrap_or("");
            let clipped = truncate_unicode(cell, w);
            let pad = w.saturating_sub(display_width(&clipped));
            out.push_str(&paint(FG_MUTED, "│ "));
            out.push_str(&paint(FG_WHITE, &clipped));
            out.push_str(&" ".repeat(pad));
            out.push(' ');
        }
        out.push_str(&paint(FG_MUTED, "│"));
        out.push('\n');
    }

    out.push_str(&paint(FG_MUTED, &make_sep("└", "┴", "┘")));
    out.push('\n');
}

/// 将 Flowchart / StateDiagram 渲染为 Unicode 字符画（支持水平链式与竖直分层）。
fn render_flowchart_unicode(diagram: &LaidOutDiagram, max_w: usize) -> Vec<String> {
    if diagram.nodes.is_empty() {
        return vec!["(empty diagram)".to_string()];
    }

    // 检查是否近似单链（每个节点入度<=1且出度<=1）
    let mut is_chain = diagram.edges.len() + 1 == diagram.nodes.len();
    if is_chain {
        for n in &diagram.nodes {
            let out_c = diagram.edges.iter().filter(|e| e.from == n.id).count();
            let in_c = diagram.edges.iter().filter(|e| e.to == n.id).count();
            if out_c > 1 || in_c > 1 {
                is_chain = false;
                break;
            }
        }
    }

    if is_chain && diagram.direction.layered_horizontal() {
        if let Some(ordered) = order_chain(diagram) {
            let lines = render_horizontal_chain(&ordered, diagram);
            let widest = lines.iter().map(|l| display_width(l)).max().unwrap_or(0);
            if widest <= max_w {
                return lines;
            }
        }
    }

    // 竖直分层渲染（适用于 TD/BT、分支图、或过宽的 LR 链）
    let mut ordered: Vec<&super::LaidOutNode> = diagram.nodes.iter().collect();
    ordered.sort_by(|a, b| {
        a.y.total_cmp(&b.y)
            .then_with(|| a.x.total_cmp(&b.x))
    });

    if is_chain {
        if let Some(chain) = order_chain(diagram) {
            return render_vertical_chain(&chain, diagram);
        }
    }

    // 通用分支图：上方节点概览 + 下方有向边列表
    let mut out = Vec::new();
    let max_lbl = ordered
        .iter()
        .map(|n| display_width(&n.label))
        .max()
        .unwrap_or(4);
    for e in &diagram.edges {
        let from_lbl = diagram
            .node(&e.from)
            .map(|n| n.label.as_str())
            .unwrap_or(&e.from);
        let to_lbl = diagram
            .node(&e.to)
            .map(|n| n.label.as_str())
            .unwrap_or(&e.to);
        let from_box = format!("[{from_lbl}]");
        let to_box = format!("[{to_lbl}]");
        let pad = max_lbl.saturating_sub(display_width(from_lbl));
        let arrow = if let Some(lbl) = &e.label {
            format!("── {lbl} ──▶")
        } else if e.arrow {
            "──────▶".to_string()
        } else {
            "───────".to_string()
        };
        out.push(format!("{from_box}{} {arrow} {to_box}", " ".repeat(pad)));
    }
    if out.is_empty() {
        for n in ordered {
            out.push(format!("[{}]", n.label));
        }
    }
    out
}

fn order_chain<'a>(diagram: &'a LaidOutDiagram) -> Option<Vec<&'a super::LaidOutNode>> {
    if diagram.nodes.is_empty() {
        return None;
    }
    let start = diagram
        .nodes
        .iter()
        .find(|n| !diagram.edges.iter().any(|e| e.to == n.id))?;
    let mut ordered = vec![start];
    let mut cur = start.id.as_str();
    let mut steps = 0;
    while steps < diagram.nodes.len() {
        if let Some(edge) = diagram.edges.iter().find(|e| e.from == cur) {
            let next = diagram.node(&edge.to)?;
            if ordered.iter().any(|n| n.id == next.id) {
                return None;
            }
            ordered.push(next);
            cur = next.id.as_str();
        } else {
            break;
        }
        steps += 1;
    }
    if ordered.len() == diagram.nodes.len() {
        Some(ordered)
    } else {
        None
    }
}

fn render_horizontal_chain(nodes: &[&super::LaidOutNode], diagram: &LaidOutDiagram) -> Vec<String> {
    let mut top = String::new();
    let mut mid = String::new();
    let mut bot = String::new();

    for (i, n) in nodes.iter().enumerate() {
        let lbl_w = display_width(&n.label).max(2);
        let box_w = lbl_w + 2;
        top.push_str(&format!("┌{}┐", "─".repeat(box_w)));
        mid.push_str(&format!("│ {} │", center_pad(&n.label, lbl_w)));
        bot.push_str(&format!("└{}┘", "─".repeat(box_w)));

        if i + 1 < nodes.len() {
            let next_id = &nodes[i + 1].id;
            let edge = diagram
                .edges
                .iter()
                .find(|e| e.from == n.id && e.to == *next_id);
            let label = edge.and_then(|e| e.label.as_deref()).unwrap_or("");
            let arrow_w = display_width(label).max(3) + 6;
            top.push_str(&" ".repeat(arrow_w));
            if label.is_empty() {
                let line = format!("{}▶", "─".repeat(arrow_w - 1));
                mid.push_str(&line);
            } else {
                let dashes = arrow_w.saturating_sub(display_width(label) + 3);
                let l_dash = (dashes / 2).max(1);
                let r_dash = dashes.saturating_sub(l_dash).max(1);
                mid.push_str(&format!(
                    "{} {label} {}▶",
                    "─".repeat(l_dash),
                    "─".repeat(r_dash)
                ));
            }
            bot.push_str(&" ".repeat(arrow_w));
        }
    }

    vec![top, mid, bot]
}

fn render_vertical_chain(nodes: &[&super::LaidOutNode], diagram: &LaidOutDiagram) -> Vec<String> {
    let inner_w = nodes
        .iter()
        .map(|n| display_width(&n.label))
        .max()
        .unwrap_or(4)
        .max(6);
    let box_w = inner_w + 2;
    let center = (box_w + 2) / 2;
    let mut out = Vec::new();

    for (i, n) in nodes.iter().enumerate() {
        out.push(format!("┌{}┐", "─".repeat(box_w)));
        out.push(format!("│ {} │", center_pad(&n.label, inner_w)));
        if i + 1 < nodes.len() {
            let next_id = &nodes[i + 1].id;
            let edge = diagram
                .edges
                .iter()
                .find(|e| e.from == n.id && e.to == *next_id);
            let label = edge.and_then(|e| e.label.as_deref()).unwrap_or("");
            let left = "─".repeat(center.saturating_sub(1));
            let right = "─".repeat(box_w.saturating_sub(center));
            out.push(format!("└{left}┬{right}┘"));
            let stem_pad = " ".repeat(center);
            if label.is_empty() {
                out.push(format!("{stem_pad}│"));
            } else {
                out.push(format!("{stem_pad}│ {label}"));
            }
            out.push(format!("{stem_pad}▼"));
        } else {
            out.push(format!("└{}┘", "─".repeat(box_w)));
        }
    }
    out
}

/// 将 `sequenceDiagram` 渲染为 Unicode 字符画（参与者/生命线/实虚箭头/自调用环路）。
fn render_sequence_unicode(seq: &SequenceDiagram, _max_w: usize) -> Vec<String> {
    let n = seq.participants.len();
    if n == 0 {
        return vec!["(empty sequence)".to_string()];
    }

    let box_inner_w: Vec<usize> = seq
        .participants
        .iter()
        .map(|p| display_width(&p.label).max(4) + 2)
        .collect();

    // 相邻列生命线中心距
    let mut col_gap: Vec<usize> = vec![0; n.saturating_sub(1)];
    for i in 0..col_gap.len() {
        let min_by_box = (box_inner_w[i] + 2) / 2 + (box_inner_w[i + 1] + 2) / 2 + 4;
        col_gap[i] = min_by_box.max(14);
    }
    for m in &seq.messages {
        if m.from_idx != m.to_idx {
            let lo = m.from_idx.min(m.to_idx);
            let hi = m.from_idx.max(m.to_idx);
            let need = display_width(&m.label) + 6;
            let cur: usize = col_gap[lo..hi].iter().sum();
            if need > cur {
                let extra = (need - cur).div_ceil(hi - lo);
                for g in &mut col_gap[lo..hi] {
                    *g += extra;
                }
            }
        }
    }

    let mut centers = vec![0usize; n];
    centers[0] = (box_inner_w[0] + 2) / 2;
    for i in 1..n {
        centers[i] = centers[i - 1] + col_gap[i - 1];
    }

    let mut total_w = centers[n - 1] + (box_inner_w[n - 1] + 2) / 2 + 2;
    for m in &seq.messages {
        if m.from_idx == m.to_idx {
            let need = centers[m.from_idx] + 8 + display_width(&m.label);
            total_w = total_w.max(need);
        }
    }

    let mut out = Vec::new();
    let mut top = vec![' '; total_w];
    let mut mid = vec![' '; total_w];
    let mut bot = vec![' '; total_w];
    for (i, p) in seq.participants.iter().enumerate() {
        let iw = box_inner_w[i];
        let bw = iw + 2;
        let x0 = centers[i].saturating_sub(bw / 2);
        put_str(&mut top, x0, &format!("┌{}┐", "─".repeat(iw)));
        put_str(&mut mid, x0, &format!("│{}│", center_pad(&p.label, iw)));
        put_str(&mut bot, x0, &format!("└{}┘", "─".repeat(iw)));
    }
    out.push(chars_to_trimmed(&top));
    out.push(chars_to_trimmed(&mid));
    out.push(chars_to_trimmed(&bot));

    let make_lifelines = |w: usize, cs: &[usize]| -> Vec<char> {
        let mut row = vec![' '; w];
        for &c in cs {
            if c < row.len() {
                row[c] = '│';
            }
        }
        row
    };

    for m in &seq.messages {
        if m.from_idx == m.to_idx {
            let cx = centers[m.from_idx];
            let mut r1 = make_lifelines(total_w, &centers);
            put_str(&mut r1, cx, "├───┐");
            if !m.label.is_empty() {
                put_str(&mut r1, cx + 6, &m.label);
            }
            let mut r2 = make_lifelines(total_w, &centers);
            put_str(&mut r2, cx, "◀───┘");
            out.push(chars_to_trimmed(&r1));
            out.push(chars_to_trimmed(&r2));
        } else {
            let fx = centers[m.from_idx];
            let tx = centers[m.to_idx];
            let lo = fx.min(tx);
            let hi = fx.max(tx);

            // 标签行
            if !m.label.is_empty() {
                let mut lrow = make_lifelines(total_w, &centers);
                let lw = display_width(&m.label);
                let lx = lo + (hi - lo).saturating_sub(lw) / 2;
                put_str(&mut lrow, lx.max(lo + 1), &m.label);
                out.push(chars_to_trimmed(&lrow));
            }

            // 箭头行
            let mut arow = make_lifelines(total_w, &centers);
            if tx > fx {
                for x in (fx + 1)..tx {
                    arow[x] = if m.dashed && (x - fx) % 2 == 0 {
                        ' '
                    } else {
                        '─'
                    };
                }
                arow[tx.saturating_sub(1)] = '▶';
            } else {
                for x in (tx + 1)..fx {
                    arow[x] = if m.dashed && (x - tx) % 2 == 0 {
                        ' '
                    } else {
                        '─'
                    };
                }
                arow[tx + 1] = '◀';
            }
            out.push(chars_to_trimmed(&arow));
        }
    }

    // 底部生命线收尾
    out.push(chars_to_trimmed(&make_lifelines(total_w, &centers)));
    out
}

/// 在字符画缓冲中按**显示列位置**安全写入 UTF-8 字符串（正确处理宽字符占位）。
fn put_str(buf: &mut [char], col_start: usize, text: &str) {
    let mut col = col_start;
    for ch in text.chars() {
        let w = ch.width().unwrap_or(1).max(1);
        if col >= buf.len() {
            break;
        }
        buf[col] = ch;
        if w == 2 && col + 1 < buf.len() {
            buf[col + 1] = '\0';
        }
        col += w;
    }
}

fn chars_to_trimmed(buf: &[char]) -> String {
    let s: String = buf.iter().copied().filter(|&c| c != '\0').collect();
    s.trim_end().to_string()
}

/// 计算字符串在等宽终端中的显示列宽（CJK = 2）。
pub fn display_width(s: &str) -> usize {
    s.chars().map(|c| c.width().unwrap_or(0)).sum()
}

fn center_pad(s: &str, target_w: usize) -> String {
    let w = display_width(s);
    if w >= target_w {
        return s.to_string();
    }
    let total = target_w - w;
    let left = total / 2;
    let right = total - left;
    format!("{}{s}{}", " ".repeat(left), " ".repeat(right))
}

fn truncate_unicode(s: &str, max_w: usize) -> String {
    if display_width(s) <= max_w {
        return s.to_string();
    }
    let mut out = String::new();
    let mut w = 0;
    for c in s.chars() {
        let cw = c.width().unwrap_or(0);
        if w + cw + 1 > max_w {
            out.push('…');
            break;
        }
        out.push(c);
        w += cw;
    }
    out
}

fn wrap_unicode(text: &str, max_w: usize) -> Vec<String> {
    if text.is_empty() {
        return vec![String::new()];
    }
    let limit = max_w.max(12);
    let mut lines = Vec::new();
    let mut cur = String::new();
    let mut cur_w = 0;

    for ch in text.chars() {
        if ch == '\n' {
            lines.push(cur);
            cur = String::new();
            cur_w = 0;
            continue;
        }
        let cw = ch.width().unwrap_or(0);
        if !cur.is_empty() && cur_w + cw > limit {
            // 优先在行尾附近的空格/中文标点处断行，避免截断英文单词
            if ch.is_ascii_alphanumeric() {
                if let Some(sp) = cur.rfind(' ') {
                    if sp > cur.len() / 2 {
                        let rest = cur[sp + 1..].to_string();
                        cur.truncate(sp);
                        lines.push(cur);
                        cur = rest;
                        cur_w = display_width(&cur);
                        cur.push(ch);
                        cur_w += cw;
                        continue;
                    }
                }
            }
            lines.push(cur);
            cur = String::new();
            cur_w = 0;
            if ch == ' ' {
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

/// 标准 Base64 编码（零依赖，用于 `OSC 777;tether-view;...` 协议载荷）。
pub fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0];
        let b1 = chunk.get(1).copied().unwrap_or(0);
        let b2 = chunk.get(2).copied().unwrap_or(0);
        let n = ((b0 as u32) << 16) | ((b1 as u32) << 8) | (b2 as u32);
        out.push(TABLE[((n >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// 生成发送到 Tether 终端的 `OSC 777;tether-view` 文件路径打开序列。
pub fn format_osc_view_path(abs_path: &str) -> String {
    let b64 = encode_base64(abs_path.as_bytes());
    format!("\x1b]777;tether-view;path;{b64}\x07")
}

/// 生成发送到 Tether 终端的分块 `OSC 777;tether-view` 内联预览序列（兼容 `vte` 缓冲上限与 SSH 远端）。
pub fn format_osc_view_inline(title: &str, content: &str, is_bare_mermaid: bool) -> String {
    let title_b64 = encode_base64(title.as_bytes());
    let kind = if is_bare_mermaid { "mmd" } else { "md" };
    let content_b64 = encode_base64(content.as_bytes());
    let mut seq = format!("\x1b]777;tether-view;begin;{title_b64};{kind}\x07");
    for chunk in content_b64.as_bytes().chunks(512) {
        let s = std::str::from_utf8(chunk).unwrap_or("");
        seq.push_str(&format!("\x1b]777;tether-view;chunk;{s}\x07"));
    }
    seq.push_str("\x1b]777;tether-view;end\x07");
    seq
}
