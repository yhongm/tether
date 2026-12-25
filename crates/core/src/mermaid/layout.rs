//! 分层布局（简化版 Sugiyama）。
//!
//! 算法步骤：
//! 1. 计算每个节点的 label 像素宽 → 得到 width/height。
//! 2. 构造邻接表；Kahn 拓扑 + longest-path layering。
//! 3. 把同一 layer 的节点按首次出现顺序排版，按 layer 计算坐标（TD/BT 按行；LR/RL 按列）。
//! 4. 为每条边找最佳端点（基于方向的 anchor）+ 记录 `arrow` 标志。
//! 5. finalize() 填充 canvas 尺寸 + node_index。

use std::collections::{HashMap, HashSet};

use super::parser::RawGraph;
use super::{
    approx_text_width_px, edge_endpoints, finalize, LaidOutDiagram, LaidOutEdge, LaidOutNode,
    NodeShape, DEFAULT_CHAR_W, LAYER_GAP, NODE_GAP, NODE_LINE_H, NODE_PAD_X, NODE_PAD_Y,
};

/// 把 `RawGraph` 转成带坐标的 `LaidOutDiagram`。
pub fn layout_diagram(raw: &RawGraph) -> LaidOutDiagram {
    layout_diagram_with(raw, DEFAULT_CHAR_W)
}

pub fn layout_diagram_with(raw: &RawGraph, char_w: f32) -> LaidOutDiagram {
    let direction = raw.direction;
    let mut diagram = LaidOutDiagram {
        direction,
        nodes: Vec::new(),
        edges: Vec::new(),
        node_index: HashMap::new(),
        canvas_w: 0.0,
        canvas_h: 0.0,
    };
    if raw.nodes.is_empty() {
        finalize(&mut diagram);
        return diagram;
    }

    // 1. 节点尺寸（label 宽 + padding）
    let mut node_size: HashMap<&str, (f32, f32)> = HashMap::new();
    for n in &raw.nodes {
        let text_w = approx_text_width_px(&n.label, char_w);
        let lines = if n.label.is_empty() {
            1
        } else {
            n.label.lines().count().max(1)
        };
        let h = NODE_LINE_H * lines as f32 + NODE_PAD_Y * 2.0;
        let w = (text_w + NODE_PAD_X * 2.0).max(48.0);
        node_size.insert(n.id.as_str(), (w, h));
    }

    // 2. 出/入邻接表
    let mut out_edges: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut in_edges: HashMap<&str, Vec<&str>> = HashMap::new();
    for e in &raw.edges {
        out_edges.entry(e.from.as_str()).or_default().push(&e.to);
        in_edges.entry(e.to.as_str()).or_default().push(&e.from);
    }
    for v in &raw.nodes {
        out_edges.entry(v.id.as_str()).or_default();
        in_edges.entry(v.id.as_str()).or_default();
    }

    // 3. Longest-path layering（Kahn 拓扑）
    let mut in_deg: HashMap<&str, usize> = HashMap::new();
    for n in &raw.nodes {
        in_deg.insert(n.id.as_str(), in_edges[n.id.as_str()].len());
    }
    let mut layer: HashMap<&str, usize> = HashMap::new();
    let mut queue: std::collections::VecDeque<&str> = in_deg
        .iter()
        .filter_map(|(k, &d)| if d == 0 { Some(*k) } else { None })
        .collect();
    while let Some(v) = queue.pop_front() {
        let l = layer.get(v).copied().unwrap_or(0);
        if let Some(succs) = out_edges.get(v) {
            for &u in succs {
                let l_u = layer.get(u).copied().unwrap_or(0);
                if l + 1 > l_u {
                    layer.insert(u, l + 1);
                }
                if let Some(d) = in_deg.get_mut(u) {
                    if *d > 0 {
                        *d -= 1;
                        if *d == 0 {
                            queue.push_back(u);
                        }
                    }
                }
            }
        }
    }
    // 环中未触达的节点：放第 0 层
    for n in &raw.nodes {
        layer.entry(n.id.as_str()).or_insert(0);
    }

    // 4. 按 layer 分桶
    let max_layer = layer.values().copied().max().unwrap_or(0);
    let mut layers: Vec<Vec<&str>> = vec![Vec::new(); max_layer + 1];
    for n in &raw.nodes {
        let l = layer[n.id.as_str()];
        layers[l].push(n.id.as_str());
    }

    let horizontal = direction.layered_horizontal();
    // 每层独立计算主轴厚度（避免单个超宽节点把整张图所有层间距撑爆）。
    let layer_primary_sizes: Vec<f32> = layers
        .iter()
        .map(|ids| {
            ids.iter()
                .filter_map(|id| node_size.get(id))
                .map(|s| if horizontal { s.0 } else { s.1 })
                .fold(if horizontal { 48.0_f32 } else { 32.0_f32 }, f32::max)
        })
        .collect();

    // 5. 每层带宽（用于整体居中）
    let layer_span: Vec<f32> = layers
        .iter()
        .map(|ids| {
            let sum_w: f32 = ids.iter().filter_map(|id| node_size.get(id).map(|s| s.0)).sum();
            let sum_h: f32 = ids.iter().filter_map(|id| node_size.get(id).map(|s| s.1)).sum();
            (if horizontal { sum_h } else { sum_w })
                + (ids.len().saturating_sub(1)) as f32 * NODE_GAP
        })
        .collect();
    let max_span = layer_span.iter().copied().fold(0.0_f32, f32::max);
    let layer_offset_within_max: Vec<f32> = layer_span
        .iter()
        .map(|&s| ((max_span - s) * 0.5).max(0.0))
        .collect();

    // 6. 计算每个节点中心点（四周留出对称边距 CANVAS_PAD）
    let mut nodes_out: Vec<LaidOutNode> = Vec::new();
    let mut layer_primary_start = super::CANVAS_PAD;
    for (i, ids) in layers.iter().enumerate() {
        let mut cursor = super::CANVAS_PAD + layer_offset_within_max[i];
        let layer_size = layer_primary_sizes[i];
        for id in ids {
            let (w, h) = node_size[id];
            // 沿主轴的 offset（layer 内并排）
            let (cx, cy) = if horizontal {
                (layer_primary_start + layer_size * 0.5, cursor + h * 0.5)
            } else {
                (cursor + w * 0.5, layer_primary_start + layer_size * 0.5)
            };
            let raw_node = raw.nodes.iter().find(|n| n.id == *id);
            nodes_out.push(LaidOutNode {
                id: id.to_string(),
                label: raw_node.map(|n| n.label.clone()).unwrap_or_default(),
                width: w,
                height: h,
                x: cx,
                y: cy,
                shape: raw_node.map(|n| n.shape).unwrap_or(NodeShape::Rect),
            });
            cursor += if horizontal { h } else { w } + NODE_GAP;
        }
        layer_primary_start += layer_size + LAYER_GAP;
    }

    // 7. 边端点
    let node_by_id: HashMap<&str, &LaidOutNode> = nodes_out
        .iter()
        .map(|n| (n.id.as_str(), n))
        .collect();
    let mut edges_out: Vec<LaidOutEdge> = Vec::new();
    for e in &raw.edges {
        let from = node_by_id.get(e.from.as_str()).copied();
        let to = node_by_id.get(e.to.as_str()).copied();
        if let (Some(from_n), Some(to_n)) = (from, to) {
            let (fa, ta) = edge_endpoints(from_n, to_n, direction);
            edges_out.push(LaidOutEdge {
                from: e.from.clone(),
                to: e.to.clone(),
                from_anchor: fa,
                to_anchor: ta,
                label: e.label.clone(),
                arrow: e.arrow,
            });
        }
    }

    diagram.nodes = nodes_out;
    diagram.edges = edges_out;
    finalize(&mut diagram);
    // 抑制未用变量警告
    let _ = HashSet::<String>::new();
    diagram
}
