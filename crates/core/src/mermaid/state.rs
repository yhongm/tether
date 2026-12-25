//! Mermaid `stateDiagram` / `stateDiagram-v2` 解析器（复用 `RawGraph` + `layout_diagram`）。
//!
//! 支持子集：
//! - `state "Display Name" as id`
//! - `A --> B` / `A --> B : label`
//! - `[*] --> A`（起始状态） / `A --> [*]`（结束状态）

use std::collections::{HashMap, HashSet};

use super::parser::{MermaidParseError, RawEdge, RawGraph, RawNode};
use super::{Direction, NodeShape};

/// 判断是否 `stateDiagram` / `stateDiagram-v2` 头部。
pub fn is_state_header(line: &str) -> bool {
    let lower = line.trim().to_ascii_lowercase();
    lower == "statediagram"
        || lower == "statediagram-v2"
        || lower.starts_with("statediagram ")
        || lower.starts_with("statediagram-v2 ")
}

/// 解析状态图为 `RawGraph`，直接复用 `layout_diagram()` 排版。
pub fn parse_state_diagram(input: &str) -> Result<RawGraph, MermaidParseError> {
    let lines: Vec<&str> = input
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("%%"))
        .collect();
    if lines.is_empty() {
        return Err(MermaidParseError::Empty);
    }
    if !is_state_header(lines[0]) {
        return Err(MermaidParseError::MissingHeader(lines[0].to_string()));
    }

    let mut direction = Direction::TopDown;
    let mut order: Vec<String> = Vec::new();
    let mut labels: HashMap<String, String> = HashMap::new();
    let mut shapes: HashMap<String, NodeShape> = HashMap::new();
    let mut edges: Vec<RawEdge> = Vec::new();

    let ensure_node = |id: &str,
                       label: Option<&str>,
                       shape: Option<NodeShape>,
                       order: &mut Vec<String>,
                       labels: &mut HashMap<String, String>,
                       shapes: &mut HashMap<String, NodeShape>| {
        if !labels.contains_key(id) {
            order.push(id.to_string());
            labels.insert(id.to_string(), label.unwrap_or(id).to_string());
            shapes.insert(id.to_string(), shape.unwrap_or(NodeShape::RoundRect));
        } else {
            if let Some(l) = label {
                labels.insert(id.to_string(), l.to_string());
            }
            if let Some(s) = shape {
                shapes.insert(id.to_string(), s);
            }
        }
    };

    for &line in &lines[1..] {
        let lower = line.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("direction ") {
            direction = match rest.trim() {
                "lr" => Direction::LeftRight,
                "rl" => Direction::RightLeft,
                "bt" => Direction::BottomUp,
                _ => Direction::TopDown,
            };
            continue;
        }
        if lower.starts_with("state ") {
            let rest = line["state ".len()..].trim();
            if let Some(as_pos) = rest.to_ascii_lowercase().find(" as ") {
                let raw_label = rest[..as_pos].trim().trim_matches('"');
                let id = rest[as_pos + 4..].trim().trim_end_matches('{').trim();
                if !id.is_empty() {
                    ensure_node(
                        id,
                        Some(raw_label),
                        Some(NodeShape::RoundRect),
                        &mut order,
                        &mut labels,
                        &mut shapes,
                    );
                }
            }
            continue;
        }
        if matches!(lower.as_str(), "}" | "note" | "end") || lower.starts_with("note ") {
            continue;
        }
        if let Some(arrow_pos) = line.find("-->") {
            let from_raw = line[..arrow_pos].trim();
            let rhs = line[arrow_pos + 3..].trim();
            let (to_raw, edge_label) = if let Some(colon) = rhs.find(':') {
                let lbl = rhs[colon + 1..].trim();
                (
                    rhs[..colon].trim(),
                    if lbl.is_empty() {
                        None
                    } else {
                        Some(lbl.to_string())
                    },
                )
            } else {
                (rhs, None)
            };

            let (from_id, from_label, from_shape) = if from_raw == "[*]" {
                ("__start__", Some("●"), Some(NodeShape::Ellipse))
            } else {
                (from_raw, None, None)
            };
            let (to_id, to_label, to_shape) = if to_raw == "[*]" {
                ("__end__", Some("◉"), Some(NodeShape::Ellipse))
            } else {
                (to_raw, None, None)
            };

            if !from_id.is_empty() && !to_id.is_empty() {
                ensure_node(
                    from_id,
                    from_label,
                    from_shape,
                    &mut order,
                    &mut labels,
                    &mut shapes,
                );
                ensure_node(
                    to_id,
                    to_label,
                    to_shape,
                    &mut order,
                    &mut labels,
                    &mut shapes,
                );
                edges.push(RawEdge {
                    from: from_id.to_string(),
                    to: to_id.to_string(),
                    label: edge_label,
                    arrow: true,
                });
            }
        }
    }

    let mut seen = HashSet::new();
    let mut nodes = Vec::new();
    for id in order {
        if seen.insert(id.clone()) {
            let label = labels.get(&id).cloned().unwrap_or_else(|| id.clone());
            let shape = shapes.get(&id).copied().unwrap_or(NodeShape::RoundRect);
            nodes.push(RawNode { id, label, shape });
        }
    }

    Ok(RawGraph {
        direction,
        nodes,
        edges,
    })
}
