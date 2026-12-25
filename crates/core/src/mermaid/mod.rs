//! Mermaid 解析与简易分层布局。
//!
//! 当前仅支持 `flowchart`（TD / BT / LR / RL 方向），节点形状：
//! - `id[Label]` / `id[ "Multi Label" ]`
//! - `id(Label)` / `id( "Multi Label" )` / `id((Label))`
//! - `id{Label}` / `id{ "Multi Label" }` （菱形/六边形近似为普通矩形）
//!
//! 边语法：
//! - `A --> B`
//! - `A -->|label| B`
//! - `A --- B` / `A ---|label| B` （无箭头直线）
//!
//! 不支持的子集（v1）：
//! - subgraph 子图折叠
//! - classDef / style
//! - sequenceDiagram / gantt / pie 等其它图

use std::collections::{HashMap, HashSet};

pub mod cli_render;
pub mod layout;
pub mod markdown;
pub mod parser;
pub mod sequence;
pub mod state;

pub use cli_render::{
    encode_base64, format_osc_view_inline, format_osc_view_path, render_blocks_ansi,
    render_document_ansi,
};
pub use layout::layout_diagram;
pub use markdown::{clean_inline_md, parse_markdown_document, MdBlock};
pub use parser::{parse_diagram, MermaidParseError};
pub use sequence::{is_sequence_header, parse_and_layout_sequence, SequenceDiagram, SequenceMessage, SequenceParticipant};
pub use state::{is_state_header, parse_state_diagram};

/// 统一的已解析 Mermaid 图表枚举（支持流程图、状态图与时序图）。
#[derive(Debug, Clone)]
pub enum ParsedDiagram {
    Flowchart(LaidOutDiagram),
    Sequence(SequenceDiagram),
}

/// 自动识别图类型（`sequenceDiagram` / `stateDiagram` / `flowchart` / `graph`）并完成解析与布局。
pub fn parse_and_layout_any(source: &str) -> Result<ParsedDiagram, MermaidParseError> {
    let first = source
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with("%%"))
        .ok_or(MermaidParseError::Empty)?;

    if is_sequence_header(first) {
        return parse_and_layout_sequence(source).map(ParsedDiagram::Sequence);
    }
    if is_state_header(first) {
        let raw = parse_state_diagram(source)?;
        return Ok(ParsedDiagram::Flowchart(layout_diagram(&raw)));
    }
    let raw = parse_diagram(source)?;
    Ok(ParsedDiagram::Flowchart(layout_diagram(&raw)))
}

/// 将水平 `flowchart` / `stateDiagram` 临时重排为 `TopDown` 竖向布局（供窄分屏预览自动适配）。
pub fn relayout_flowchart_vertical(source: &str) -> Option<LaidOutDiagram> {
    let first = source
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with("%%"))?;
    if is_sequence_header(first) {
        return None;
    }
    let mut raw = if is_state_header(first) {
        parse_state_diagram(source).ok()?
    } else {
        parse_diagram(source).ok()?
    };
    raw.direction = Direction::TopDown;
    Some(layout_diagram(&raw))
}

/// Mermaid 图的整体方向（Mermaid 关键字到方向的映射）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Direction {
    #[default]
    /// TopDown / TD
    TopDown,
    /// BottomTop / BT
    BottomUp,
    /// LeftRight / LR
    LeftRight,
    /// RightLeft / RL
    RightLeft,
}

impl Direction {
    /// true 表示节点按列排列（x 随 layer 增长）；false 表示按行排列（y 随 layer 增长）。
    pub fn layered_horizontal(&self) -> bool {
        matches!(self, Direction::LeftRight | Direction::RightLeft)
    }

    pub fn flip(&self) -> Self {
        match self {
            Direction::TopDown => Direction::BottomUp,
            Direction::BottomUp => Direction::TopDown,
            Direction::LeftRight => Direction::RightLeft,
            Direction::RightLeft => Direction::LeftRight,
        }
    }
}

/// 单个节点在最终画布上的尺寸与位置。
#[derive(Debug, Clone)]
pub struct LaidOutNode {
    pub id: String,
    pub label: String,
    /// 像素单位，节点矩形宽
    pub width: f32,
    /// 像素单位，节点矩形高
    pub height: f32,
    /// 节点中心点 x
    pub x: f32,
    /// 节点中心点 y
    pub y: f32,
    /// 用于渲染（圆角矩形 / 圆头椭圆 / 菱形近似）
    pub shape: NodeShape,
}

/// 节点形状（v1 仅区分矩形 / 椭圆 / 圆角矩形）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeShape {
    Rect,
    RoundRect,
    Ellipse,
    Diamond,
}

impl NodeShape {
    pub fn is_round(&self) -> bool {
        matches!(self, NodeShape::RoundRect | NodeShape::Ellipse)
    }
}

/// 单条边的渲染端点 + 可选标签（像素坐标，layout 后填）。
#[derive(Debug, Clone)]
pub struct LaidOutEdge {
    pub from: String,
    pub to: String,
    pub from_anchor: (f32, f32),
    pub to_anchor: (f32, f32),
    pub label: Option<String>,
    /// 是否有箭头（在 to 端）
    pub arrow: bool,
}

/// 完整解析+布局后的图。
#[derive(Debug, Clone, Default)]
pub struct LaidOutDiagram {
    pub direction: Direction,
    pub nodes: Vec<LaidOutNode>,
    pub edges: Vec<LaidOutEdge>,
    /// 节点 id → 索引 加速查找
    pub node_index: HashMap<String, usize>,
    /// 整体画布尺寸（取最远节点边界）
    pub canvas_w: f32,
    pub canvas_h: f32,
}

impl LaidOutDiagram {
    pub fn node(&self, id: &str) -> Option<&LaidOutNode> {
        self.node_index.get(id).map(|&i| &self.nodes[i])
    }
}

/// 估算文本宽度（像素）。Mermaid widget 使用与 UI 文本相同的 monospace 字号。
#[cfg(test)]
mod tests;

pub fn approx_text_width_px(text: &str, char_w: f32) -> f32 {
    // 多行以最长行为准；非 ASCII 一律按 2 个 char 宽。
    let mut max_w: f32 = 0.0;
    for line in text.lines() {
        let mut w: f32 = 0.0;
        for c in line.chars() {
            w += if c.is_ascii() { char_w } else { char_w * 2.0 };
        }
        max_w = max_w.max(w);
    }
    max_w
}

/// 默认 char width（适配 16~18px UI font_size，留足余量避免长标签贴边）。
pub const DEFAULT_CHAR_W: f32 = 10.8;
/// 默认节点 padding（左右内边距）。
pub const NODE_PAD_X: f32 = 22.0;
/// 默认节点 padding（上下内边距）。
pub const NODE_PAD_Y: f32 = 14.0;
/// 默认行高（节点高度基数）。
pub const NODE_LINE_H: f32 = 22.0;
/// 同一层节点间默认间距。
pub const NODE_GAP: f32 = 34.0;
/// 不同层之间的默认间距（给带胶囊的边标签留足呼吸空间）。
pub const LAYER_GAP: f32 = 72.0;
/// 图整体边距。
pub const CANVAS_PAD: f32 = 24.0;

/// 在解析后填充 node_index 与 canvas 尺寸。
pub fn finalize(diagram: &mut LaidOutDiagram) {
    diagram.node_index.clear();
    for (i, n) in diagram.nodes.iter().enumerate() {
        diagram.node_index.insert(n.id.clone(), i);
    }
    let mut max_x: f32 = 0.0;
    let mut max_y: f32 = 0.0;
    for n in &diagram.nodes {
        max_x = max_x.max(n.x + n.width * 0.5);
        max_y = max_y.max(n.y + n.height * 0.5);
    }
    for e in &diagram.edges {
        max_x = max_x.max(e.from_anchor.0.max(e.to_anchor.0));
        max_y = max_y.max(e.from_anchor.1.max(e.to_anchor.1));
    }
    diagram.canvas_w = (max_x + CANVAS_PAD).max(120.0);
    diagram.canvas_h = (max_y + CANVAS_PAD).max(80.0);
}

/// 节点端点 anchor：根据方向 + shape 计算边出/入点。
pub fn anchor(node: &LaidOutNode, side: AnchorSide, dir: Direction) -> (f32, f32) {
    let l = node.x - node.width * 0.5;
    let r = node.x + node.width * 0.5;
    let t = node.y - node.height * 0.5;
    let b = node.y + node.height * 0.5;
    if dir.layered_horizontal() {
        // 左/右
        let cx = match side {
            AnchorSide::Left => l,
            AnchorSide::Right => r,
            AnchorSide::Top => node.x,
            AnchorSide::Bottom => node.x,
        };
        let cy = match side {
            AnchorSide::Left | AnchorSide::Right => node.y,
            AnchorSide::Top => t,
            AnchorSide::Bottom => b,
        };
        (cx, cy)
    } else {
        // 上/下
        let cy = match side {
            AnchorSide::Top => t,
            AnchorSide::Bottom => b,
            AnchorSide::Left | AnchorSide::Right => node.y,
        };
        let cx = match side {
            AnchorSide::Top | AnchorSide::Bottom => node.x,
            AnchorSide::Left => l,
            AnchorSide::Right => r,
        };
        (cx, cy)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnchorSide {
    Left,
    Right,
    Top,
    Bottom,
}

/// 为一条有向边选择最合适的出/入端点（节点相对位置 + 方向决定）。
pub fn edge_endpoints(
    from: &LaidOutNode,
    to: &LaidOutNode,
    dir: Direction,
) -> ((f32, f32), (f32, f32)) {
    if dir.layered_horizontal() {
        if to.x >= from.x {
            (
                anchor(from, AnchorSide::Right, dir),
                anchor(to, AnchorSide::Left, dir),
            )
        } else {
            (
                anchor(from, AnchorSide::Left, dir),
                anchor(to, AnchorSide::Right, dir),
            )
        }
    } else if to.y >= from.y {
        (
            anchor(from, AnchorSide::Bottom, dir),
            anchor(to, AnchorSide::Top, dir),
        )
    } else {
        (
            anchor(from, AnchorSide::Top, dir),
            anchor(to, AnchorSide::Bottom, dir),
        )
    }
}

/// 从一段 Markdown 文本中提取所有 ```mermaid``` 代码块。
pub fn extract_all_mermaid_blocks(md: &str) -> Vec<&str> {
    let mut blocks = Vec::new();
    let mut in_block = false;
    let mut start_byte: usize = 0;
    let mut offset: usize = 0;
    for chunk in md.split_inclusive('\n') {
        let line = chunk.trim_end_matches(['\r', '\n']);
        let trimmed = line.trim_start();
        if !in_block {
            if trimmed.starts_with("```mermaid") {
                in_block = true;
                start_byte = offset + chunk.len();
            }
        } else if trimmed.starts_with("```") {
            blocks.push(&md[start_byte..offset]);
            in_block = false;
        }
        offset += chunk.len();
    }
    blocks
}

/// 从一段 mermaid 文本中提取首个 ```mermaid``` 代码块。
/// 不存在时返回 None。
pub fn extract_first_mermaid_block(md: &str) -> Option<&str> {
    extract_all_mermaid_blocks(md).into_iter().next()
}

/// 统计文本行数（按 \n 拆分后行数）。
pub fn line_count(text: &str) -> usize {
    if text.is_empty() {
        0
    } else {
        text.lines().count()
    }
}

/// 给定节点列表去重，保持原顺序。
pub fn dedup_ids(ids: Vec<String>) -> Vec<String> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        if seen.insert(id.clone()) {
            out.push(id);
        }
    }
    out
}
