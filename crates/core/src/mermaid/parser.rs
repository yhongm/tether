//! Mermaid flowchart 子集解析器。
//!
//! 输入：去除空行与 mermaid 注释的源文本（每行一句声明 / 节点定义 / 边）。
//! 输出：`RawGraph`（未布局），供 `layout` 模块进一步处理。

use std::collections::HashMap;

use super::{Direction, NodeShape};

/// 解析错误。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MermaidParseError {
    Empty,
    MissingHeader(String),
    BadEdgeSyntax(String),
}

/// 解析前的中间表示。
#[derive(Debug, Clone)]
pub struct RawGraph {
    pub direction: Direction,
    pub nodes: Vec<RawNode>,
    pub edges: Vec<RawEdge>,
}

#[derive(Debug, Clone)]
pub struct RawNode {
    pub id: String,
    pub label: String,
    pub shape: NodeShape,
}

#[derive(Debug, Clone)]
pub struct RawEdge {
    pub from: String,
    pub to: String,
    pub label: Option<String>,
    pub arrow: bool,
}

/// 解析入口。
pub fn parse_diagram(input: &str) -> Result<RawGraph, MermaidParseError> {
    let lines: Vec<&str> = input
        .lines()
        .map(str::trim_end)
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("%%"))
        .collect();
    if lines.is_empty() {
        return Err(MermaidParseError::Empty);
    }

    let direction = parse_direction(lines[0])
        .ok_or_else(|| MermaidParseError::MissingHeader(lines[0].to_string()))?;

    let mut order: Vec<String> = Vec::new();
    let mut labels: HashMap<String, String> = HashMap::new();
    let mut shapes: HashMap<String, NodeShape> = HashMap::new();
    let mut edges: Vec<RawEdge> = Vec::new();

    // 把所有非头行连接成单个 token 流（按行扫描；行间用一个虚拟边沿接续）。
    // 不跨行连接 Node 直接构造跨行边，以避免“行间 prev 状态泄漏”。
    for line in &lines[1..] {
        if matches!(
            line.split_whitespace().next().unwrap_or(""),
            "subgraph" | "end" | "classDef" | "class" | "style" | "click" | "linkStyle"
        ) {
            continue;
        }
        parse_single_line(
            line,
            &mut edges,
            &mut order,
            &mut labels,
            &mut shapes,
        )?;
    }

    // 组装 nodes（按首次出现顺序，保留最终 label/shape）
    let mut seen = std::collections::HashSet::new();
    let mut nodes: Vec<RawNode> = Vec::new();
    for id in &order {
        if seen.insert(id.clone()) {
            let label = labels.get(id).cloned().unwrap_or_else(|| id.clone());
            let shape = shapes.get(id).copied().unwrap_or(NodeShape::Rect);
            nodes.push(RawNode {
                id: id.clone(),
                label,
                shape,
            });
        }
    }
    Ok(RawGraph {
        direction,
        nodes,
        edges,
    })
}

fn parse_direction(line: &str) -> Option<Direction> {
    let lower = line.to_ascii_lowercase();
    let parts: Vec<&str> = lower.split_whitespace().collect();
    match parts.first().copied()? {
        "graph" | "flowchart" => match parts.get(1).copied().unwrap_or("td") {
            "td" | "tb" | "" => Some(Direction::TopDown),
            "bt" => Some(Direction::BottomUp),
            "lr" => Some(Direction::LeftRight),
            "rl" => Some(Direction::RightLeft),
            _ => None,
        },
        _ => None,
    }
}

fn remember_node(
    order: &mut Vec<String>,
    labels: &mut HashMap<String, String>,
    shapes: &mut HashMap<String, NodeShape>,
    node: RawNode,
) {
    let id = node.id.clone();
    order.push(id.clone());
    labels.entry(id.clone()).or_insert(node.label);
    shapes.entry(id.clone()).or_insert(node.shape);
}

/// 解析单行：先把行拆成 segments（`---> / ---`，支持 |label|），再循环拼装边。
fn parse_single_line(
    line: &str,
    edges: &mut Vec<RawEdge>,
    order: &mut Vec<String>,
    labels: &mut HashMap<String, String>,
    shapes: &mut HashMap<String, NodeShape>,
) -> Result<(), MermaidParseError> {
    enum Segment {
        NodeDef(RawNode),
        BareId(String),
        Arrow(bool, Option<String>), // (arrow_bool, optional |label|)
    }
    let mut segs: Vec<Segment> = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        // 跳过前导空白
        while i < bytes.len() && (bytes[i] as char).is_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        // 箭头：3 类，全部以 `--` 开头：
        //   `-->`  (3 字符) 有箭头
        //   `--->` (4 字符) 有箭头
        //   `---`  (3 字符) 无箭头
        // 比较顺序：先看是不是 `-->`（前 3 个 chars 为 -，-，>），再看是不是 `---`。
        let is_arrow3 = i + 2 < bytes.len()
            && bytes[i] == b'-'
            && bytes[i + 1] == b'-'
            && bytes[i + 2] == b'>';
        let is_arrow4 = !is_arrow3
            && i + 3 < bytes.len()
            && bytes[i] == b'-'
            && bytes[i + 1] == b'-'
            && bytes[i + 2] == b'-'
            && bytes[i + 3] == b'>';
        let is_noarrow = !is_arrow3
            && !is_arrow4
            && i + 2 < bytes.len()
            && bytes[i] == b'-'
            && bytes[i + 1] == b'-'
            && bytes[i + 2] == b'-';
        if is_arrow3 {
            i += 3;
            // 探测可选的 |label|
            let (advance, label) = read_edge_label(bytes, i, line);
            segs.push(Segment::Arrow(true, label));
            i += advance;
            continue;
        }
        if is_arrow4 {
            i += 4;
            let (advance, label) = read_edge_label(bytes, i, line);
            segs.push(Segment::Arrow(true, label));
            i += advance;
            continue;
        }
        if is_noarrow {
            i += 3;
            let (advance, label) = read_edge_label(bytes, i, line);
            segs.push(Segment::Arrow(false, label));
            i += advance;
            continue;
        }
        // 寻找下一处箭头
        let mut j = i;
        while j < bytes.len() {
            let at3 = j + 2 < bytes.len()
                && bytes[j] == b'-'
                && bytes[j + 1] == b'-'
                && bytes[j + 2] == b'>';
            let at4 = !at3
                && j + 3 < bytes.len()
                && bytes[j] == b'-'
                && bytes[j + 1] == b'-'
                && bytes[j + 2] == b'-'
                && bytes[j + 3] == b'>';
            let at_no = !at3
                && !at4
                && j + 2 < bytes.len()
                && bytes[j] == b'-'
                && bytes[j + 1] == b'-'
                && bytes[j + 2] == b'-';
            if at3 || at4 || at_no {
                break;
            }
            j += 1;
        }
        let raw_piece = &line[i..j];
        let piece = raw_piece.trim();
        if piece.is_empty() {
            i = j;
            continue;
        }
        // 节点定义 vs 裸 id
        match parse_node_definition(piece) {
            Some(node) => segs.push(Segment::NodeDef(node)),
            None => segs.push(Segment::BareId(piece.to_string())),
        }
        i = j;
    }

    // 循环：维护 prev / pending_arrow / pending_label
    let mut prev: Option<String> = None;
    let mut pending_arrow: bool = true; // 默认 arrow
    let mut pending_label: Option<String> = None;
    for seg in segs {
        match seg {
            Segment::Arrow(a, label) => {
                if prev.is_some() {
                    pending_arrow = a;
                }
                if label.is_some() {
                    pending_label = label;
                }
            }
            Segment::NodeDef(node) => {
                let id = node.id.clone();
                remember_node(order, labels, shapes, node);
                if let Some(pid) = prev.take() {
                    let l = pending_label.take();
                    edges.push(RawEdge {
                        from: pid,
                        to: id.clone(),
                        label: l,
                        arrow: pending_arrow,
                    });
                }
                pending_arrow = true; // 重置默认值
                prev = Some(id);
            }
            Segment::BareId(id) => {
                if !order.contains(&id) {
                    order.push(id.clone());
                    labels.entry(id.clone()).or_insert_with(|| id.clone());
                    shapes.entry(id.clone()).or_insert(NodeShape::Rect);
                }
                if let Some(pid) = prev.take() {
                    let l = pending_label.take();
                    edges.push(RawEdge {
                        from: pid,
                        to: id.clone(),
                        label: l,
                        arrow: pending_arrow,
                    });
                }
                pending_arrow = true;
                prev = Some(id);
            }
        }
    }
    // 处理末尾可选 |label|（无后续节点；忽略残留）
    Ok(())
}

/// 节点定义行：
///   - `A[Label]` / `A[ "Multi word" ]`
///   - `B(Round)` / `B((Circle))`
///   - `C{Decision}`
fn parse_node_definition(line: &str) -> Option<RawNode> {
    let bytes = line.as_bytes();
    let sep_idx = bytes.iter().position(|&b| matches!(b, b'[' | b'(' | b'{' | b'>'))?;
    let id = line[..sep_idx].trim().to_string();
    if !is_valid_id(&id) {
        return None;
    }
    let (shape, content) = match bytes[sep_idx] {
        b'[' => extract_balanced(line, sep_idx, b'[', b']').map(|(c, _)| (NodeShape::Rect, c)),
        b'(' => {
            let next = sep_idx + 1;
            if next < bytes.len() && bytes[next] == b'(' {
                extract_balanced(line, next, b'(', b')').map(|(c, _)| (NodeShape::Ellipse, c))
            } else {
                extract_balanced(line, sep_idx, b'(', b')')
                    .map(|(c, _)| (NodeShape::RoundRect, c))
            }
        }
        b'{' => extract_balanced(line, sep_idx, b'{', b'}')
            .map(|(c, _)| (NodeShape::Diamond, c)),
        b'>' => {
            let close = line[sep_idx + 1..].find(']').map(|j| sep_idx + 1 + j)?;
            Some((NodeShape::Rect, unquote(&line[sep_idx + 1..close])))
        }
        _ => None,
    }?;
    Some(RawNode {
        id,
        label: unquote(&content),
        shape,
    })
}

/// 找配对括号。
fn extract_balanced(s: &str, start_idx: usize, open: u8, close: u8) -> Option<(String, usize)> {
    let bytes = s.as_bytes();
    if start_idx >= bytes.len() || bytes[start_idx] != open {
        return None;
    }
    let mut depth: usize = 1;
    let mut i = start_idx + 1;
    while i < bytes.len() {
        if bytes[i] == open {
            depth += 1;
        } else if bytes[i] == close {
            depth -= 1;
            if depth == 0 {
                let content = s[start_idx + 1..i].to_string();
                return Some((content, i));
            }
        }
        i += 1;
    }
    None
}

fn unquote(s: &str) -> String {
    let t = s.trim();
    let inner = if t.len() >= 2 {
        let bytes = t.as_bytes();
        if (bytes[0] == b'"' && bytes[t.len() - 1] == b'"')
            || (bytes[0] == b'\'' && bytes[t.len() - 1] == b'\'')
        {
            &t[1..t.len() - 1]
        } else {
            t
        }
    } else {
        t
    };
    unescape_label(inner)
}

/// 将 Mermaid 节点标签中的 `\n` / `\r\n` 与 `<br>` / `<br/>` / `<br />` 转为真实换行。
fn unescape_label(s: &str) -> String {
    let s = s.replace("\\r\\n", "\n").replace("\\n", "\n");
    let mut out = String::with_capacity(s.len());
    let mut rest = s.as_str();
    while let Some(pos) = rest.find('<') {
        out.push_str(&rest[..pos]);
        let after = &rest[pos..];
        let lower = after.to_ascii_lowercase();
        let br_len = if lower.starts_with("<br/>") {
            Some(5)
        } else if lower.starts_with("<br />") {
            Some(6)
        } else if lower.starts_with("<br>") {
            Some(4)
        } else {
            None
        };
        if let Some(len) = br_len {
            out.push('\n');
            rest = &after[len..];
        } else {
            out.push('<');
            rest = &after[1..];
        }
    }
    out.push_str(rest);
    out
}

/// 从位置 `i` 开始尝试读出 `|label|` 段（含两层可选空白）。
/// 返回 `(advance, Option<String>)`：advance 表示向后推进的字节数。
fn read_edge_label(bytes: &[u8], i: usize, line: &str) -> (usize, Option<String>) {
    // 跳过空白
    let mut j = i;
    while j < bytes.len() && (bytes[j] as char).is_whitespace() {
        j += 1;
    }
    if j >= bytes.len() || bytes[j] != b'|' {
        return (0, None);
    }
    // 找匹配的 |
    if let Some(close_off) = line[j + 1..].find('|') {
        let label = line[j + 1..j + 1 + close_off].to_string();
        // 跳过闭合的 |，使下一轮 piece 紧接其后的内容（如 next_node）
        return (j + 1 + close_off + 1 - i, Some(label));
    }
    (0, None)
}

fn is_valid_id(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}
