//! Mermaid `sequenceDiagram` 解析与简易布局。
//!
//! 支持子集：
//! - `participant A` / `participant A as Alice` / `actor U as User`
//! - `A->>B: msg` / `A-->>B: msg` / `A->B: msg` / `A-->B: msg` / `A->>+B: msg` / `A-->>-B: msg`
//! - 自调用 `A->>A: self`
//! - 忽略 `autonumber`、`title`、`Note`、`loop`/`alt`/`else`/`opt`/`par`/`end` 等结构标记（保证不报错）

use std::collections::HashMap;

use super::parser::MermaidParseError;
use super::{approx_text_width_px, DEFAULT_CHAR_W};

/// 时序图参与者。
#[derive(Debug, Clone)]
pub struct SequenceParticipant {
    pub id: String,
    pub label: String,
    /// 中心 x 坐标（画布内像素坐标）
    pub x: f32,
    /// 参与者框宽度
    pub width: f32,
}

/// 时序图消息箭头。
#[derive(Debug, Clone)]
pub struct SequenceMessage {
    pub from_idx: usize,
    pub to_idx: usize,
    pub label: String,
    pub dashed: bool,
    pub y: f32,
}

/// 已布局的时序图。
#[derive(Debug, Clone, Default)]
pub struct SequenceDiagram {
    pub participants: Vec<SequenceParticipant>,
    pub messages: Vec<SequenceMessage>,
    pub header_y: f32,
    pub header_h: f32,
    pub lifeline_bottom_y: f32,
    pub canvas_w: f32,
    pub canvas_h: f32,
}

/// 判断是否 `sequenceDiagram` 头部。
pub fn is_sequence_header(line: &str) -> bool {
    line.trim().eq_ignore_ascii_case("sequenceDiagram")
        || line
            .trim()
            .to_ascii_lowercase()
            .starts_with("sequencediagram ")
}

/// 解析并布局 `sequenceDiagram`。
pub fn parse_and_layout_sequence(input: &str) -> Result<SequenceDiagram, MermaidParseError> {
    let lines: Vec<&str> = input
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("%%"))
        .collect();
    if lines.is_empty() {
        return Err(MermaidParseError::Empty);
    }
    if !is_sequence_header(lines[0]) {
        return Err(MermaidParseError::MissingHeader(lines[0].to_string()));
    }

    let mut p_order: Vec<String> = Vec::new();
    let mut p_labels: HashMap<String, String> = HashMap::new();
    let mut raw_msgs: Vec<(String, String, String, bool)> = Vec::new();

    let ensure_participant =
        |order: &mut Vec<String>, labels: &mut HashMap<String, String>, id: &str| {
            let trimmed = id.trim();
            if trimmed.is_empty() {
                return;
            }
            if !labels.contains_key(trimmed) {
                order.push(trimmed.to_string());
                labels.insert(trimmed.to_string(), trimmed.to_string());
            }
        };

    for &line in &lines[1..] {
        let lower = line.to_ascii_lowercase();
        if lower.starts_with("participant ") || lower.starts_with("actor ") {
            let rest = if lower.starts_with("participant ") {
                &line["participant ".len()..]
            } else {
                &line["actor ".len()..]
            }
            .trim();
            let (id, label) = if let Some(pos) = rest.to_ascii_lowercase().find(" as ") {
                (rest[..pos].trim(), rest[pos + 4..].trim())
            } else {
                (rest, rest)
            };
            if !id.is_empty() {
                if !p_labels.contains_key(id) {
                    p_order.push(id.to_string());
                }
                p_labels.insert(id.to_string(), label.to_string());
            }
            continue;
        }
        if matches!(
            lower.split_whitespace().next().unwrap_or(""),
            "autonumber" | "title" | "note" | "loop" | "alt" | "else" | "opt" | "par" | "and" | "end" | "activate" | "deactivate" | "rect"
        ) {
            continue;
        }
        if let Some((from, to, label, dashed)) = parse_message_line(line) {
            ensure_participant(&mut p_order, &mut p_labels, &from);
            ensure_participant(&mut p_order, &mut p_labels, &to);
            raw_msgs.push((from, to, label, dashed));
        }
    }

    let pad_x = 28.0;
    let pad_y = 22.0;
    let header_h = 36.0;
    let min_col_gap = 152.0;
    let msg_row_h = 50.0;

    let mut p_index: HashMap<String, usize> = HashMap::new();
    let mut p_widths: Vec<f32> = Vec::with_capacity(p_order.len());
    for (idx, id) in p_order.iter().enumerate() {
        let label = p_labels.get(id).cloned().unwrap_or_else(|| id.clone());
        let w = (approx_text_width_px(&label, DEFAULT_CHAR_W) + 38.0).max(96.0);
        p_index.insert(id.clone(), idx);
        p_widths.push(w);
    }

    // 预计算相邻列中心距，确保长消息标签（如 `parse_markdown_document()`）不超出两侧生命线
    let col_count = p_order.len();
    let mut col_dist: Vec<f32> = vec![0.0; col_count.saturating_sub(1)];
    for i in 0..col_dist.len() {
        let min_by_box = (p_widths[i] + p_widths[i + 1]) * 0.5 + 36.0;
        col_dist[i] = min_by_box.max(min_col_gap);
    }
    for (from, to, label, _) in &raw_msgs {
        if let (Some(&fi), Some(&ti)) = (p_index.get(from), p_index.get(to)) {
            if fi != ti {
                let lo = fi.min(ti);
                let hi = fi.max(ti);
                let span_needed = approx_text_width_px(label, DEFAULT_CHAR_W) + 46.0;
                let cur_span: f32 = col_dist[lo..hi].iter().sum();
                if span_needed > cur_span {
                    let add = (span_needed - cur_span) / (hi - lo) as f32;
                    for d in &mut col_dist[lo..hi] {
                        *d += add;
                    }
                }
            }
        }
    }

    let mut participants: Vec<SequenceParticipant> = Vec::with_capacity(col_count);
    let mut cursor_x = pad_x;
    for (idx, id) in p_order.iter().enumerate() {
        let label = p_labels.get(id).cloned().unwrap_or_else(|| id.clone());
        let w = p_widths[idx];
        let center_x = if idx == 0 {
            pad_x + w * 0.5
        } else {
            participants[idx - 1].x + col_dist[idx - 1]
        };
        cursor_x = center_x + w * 0.5;
        participants.push(SequenceParticipant {
            id: id.clone(),
            label,
            x: center_x,
            width: w,
        });
    }

    let header_y = pad_y;
    let mut msg_y = header_y + header_h + 42.0;
    let mut messages = Vec::with_capacity(raw_msgs.len());
    let mut max_right = cursor_x;

    for (from, to, label, dashed) in raw_msgs {
        if let (Some(&fi), Some(&ti)) = (p_index.get(&from), p_index.get(&to)) {
            if fi == ti {
                // 自调用向右留出环路宽度
                let needed = participants[fi].x + 92.0 + approx_text_width_px(&label, DEFAULT_CHAR_W);
                max_right = max_right.max(needed);
            }
            messages.push(SequenceMessage {
                from_idx: fi,
                to_idx: ti,
                label,
                dashed,
                y: msg_y,
            });
            msg_y += msg_row_h;
        }
    }

    let lifeline_bottom_y = (msg_y + 8.0).max(header_y + header_h + 64.0);
    let canvas_w = (max_right + pad_x).max(240.0);
    let canvas_h = (lifeline_bottom_y + pad_y).max(120.0);

    Ok(SequenceDiagram {
        participants,
        messages,
        header_y,
        header_h,
        lifeline_bottom_y,
        canvas_w,
        canvas_h,
    })
}

fn parse_message_line(line: &str) -> Option<(String, String, String, bool)> {
    // 按长度优先匹配常见箭头
    const ARROWS: &[(&str, bool)] = &[
        ("-->>", true),
        ("->>", false),
        ("-->", true),
        ("->", false),
        ("--x", true),
        ("-x", false),
        ("--)", true),
        ("-)", false),
    ];

    let (msg_part, label) = if let Some(colon) = line.find(':') {
        (line[..colon].trim(), line[colon + 1..].trim().to_string())
    } else {
        (line.trim(), String::new())
    };

    for &(arrow, dashed) in ARROWS {
        if let Some(pos) = msg_part.find(arrow) {
            let from = msg_part[..pos].trim().trim_end_matches(['+', '-']).trim();
            let to = msg_part[pos + arrow.len()..]
                .trim()
                .trim_start_matches(['+', '-'])
                .trim();
            if !from.is_empty() && !to.is_empty() {
                return Some((from.to_string(), to.to_string(), label, dashed));
            }
        }
    }
    None
}
