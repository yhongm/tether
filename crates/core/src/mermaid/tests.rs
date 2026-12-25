//! Mermaid 解析 + 布局的单元测试。

use crate::mermaid::{
    extract_first_mermaid_block, layout_diagram, parse_diagram, Direction, MermaidParseError,
    NodeShape,
};
#[test]
fn test_parse_simple_flowchart_td() {
    let input = "flowchart TD\n    A[Start] --> B[Step 1]\n    B --> C[Step 2]";
    let raw = parse_diagram(input).expect("parse failed");
    assert_eq!(raw.direction, Direction::TopDown);
    assert_eq!(raw.nodes.len(), 3);
    assert_eq!(raw.nodes[0].id, "A");
    assert_eq!(raw.nodes[0].label, "Start");
    assert_eq!(raw.nodes[0].shape, NodeShape::Rect);
    assert_eq!(raw.edges.len(), 2);
    assert_eq!(raw.edges[0].from, "A");
    assert_eq!(raw.edges[0].to, "B");
}

#[test]
fn test_parse_lr_direction() {
    let input = "flowchart LR\n    A --> B --> C";
    let raw = parse_diagram(input).expect("parse");
    assert_eq!(raw.direction, Direction::LeftRight);
    // A, B, C 都应被注册
    assert_eq!(raw.nodes.len(), 3);
    assert_eq!(raw.edges.len(), 2);
}

#[test]
fn test_parse_with_label_in_edge() {
    let input = "flowchart TD\n    A -->|yes| B\n    A -->|no| C";
    let raw = parse_diagram(input).expect("parse");
    assert_eq!(raw.edges.len(), 2);
    let yes_edge = raw.edges.iter().find(|e| e.to == "B").unwrap();
    assert_eq!(yes_edge.label.as_deref(), Some("yes"));
}

#[test]
fn test_parse_quote_in_label() {
    let input = "flowchart TD\n    A[\"Multi Word Label\"]";
    let raw = parse_diagram(input).expect("parse");
    assert_eq!(raw.nodes.len(), 1);
    assert_eq!(raw.nodes[0].label, "Multi Word Label");
}

#[test]
fn test_parse_ellipse_node() {
    let input = "flowchart TD\n    A((Circle Here))";
    let raw = parse_diagram(input).expect("parse");
    assert_eq!(raw.nodes[0].shape, NodeShape::Ellipse);
}

#[test]
fn test_parse_diamond_node() {
    let input = "flowchart TD\n    D{Decision?}";
    let raw = parse_diagram(input).expect("parse");
    assert_eq!(raw.nodes[0].shape, NodeShape::Diamond);
}

#[test]
fn test_parse_unlabeled_line() {
    let input = "flowchart TD\n    X\n    A --> X";
    let raw = parse_diagram(input).expect("parse");
    assert_eq!(raw.nodes.len(), 2);
    // X 是第一个出现的（裸 id 行），随后 A 在边行中被注册
    assert_eq!(raw.nodes[0].id, "X");
    assert_eq!(raw.nodes[0].label, "X"); // 默认 label = id
    assert_eq!(raw.nodes[1].id, "A");
}

#[test]
fn test_parse_missing_header() {
    let input = "A --> B";
    match parse_diagram(input) {
        Err(MermaidParseError::MissingHeader(_)) => {}
        other => panic!("expected MissingHeader, got {:?}", other),
    }
}

#[test]
fn test_parse_empty() {
    assert!(matches!(parse_diagram(""), Err(MermaidParseError::Empty)));
    assert!(matches!(
        parse_diagram("   \n\n   "),
        Err(MermaidParseError::Empty)
    ));
}

#[test]
fn test_extract_first_mermaid_block_from_md() {
    let md = "# Title\n\nIntro text.\n\n```mermaid\nflowchart TD\n    A --> B\n```\n\nMore text.\n\n```mermaid\nflowchart LR\n    X --> Y\n```\n";
    let block = extract_first_mermaid_block(md).expect("found block");
    assert!(block.contains("A --> B"));
    assert!(!block.contains("X --> Y"));
}

#[test]
fn test_extract_first_mermaid_block_no_block() {
    let md = "# Title\nJust plain text, no diagram.";
    assert!(extract_first_mermaid_block(md).is_none());
}

#[test]
fn test_layout_simple_td() {
    let input = "flowchart TD\n    A[Start] --> B[Middle] --> C[End]";
    let raw = parse_diagram(input).expect("parse");
    let diagram = layout_diagram(&raw);
    assert_eq!(diagram.direction, Direction::TopDown);
    assert_eq!(diagram.nodes.len(), 3);
    // 3 个节点应分配到不同 layer：A=0, B=1, C=2
    // 节点 y 单调递增
    let ys: Vec<f32> = diagram.nodes.iter().map(|n| n.y).collect();
    assert!(ys[0] < ys[1]);
    assert!(ys[1] < ys[2]);
    // canvas_w / canvas_h 应有合理值
    assert!(diagram.canvas_w > 100.0);
    assert!(diagram.canvas_h > 100.0);
}

#[test]
fn test_layout_lr_x_increases() {
    let input = "flowchart LR\n    A[Start] --> B[Middle] --> C[End]";
    let raw = parse_diagram(input).expect("parse");
    let diagram = layout_diagram(&raw);
    assert_eq!(diagram.direction, Direction::LeftRight);
    let xs: Vec<f32> = diagram.nodes.iter().map(|n| n.x).collect();
    assert!(xs[0] < xs[1]);
    assert!(xs[1] < xs[2]);
}

#[test]
fn test_layout_edges_have_endpoints() {
    let input = "flowchart TD\n    A --> B";
    let raw = parse_diagram(input).expect("parse");
    let diagram = layout_diagram(&raw);
    assert_eq!(diagram.edges.len(), 1);
    let e = &diagram.edges[0];
    // from_anchor 应在 from 节点上
    let a = diagram.node("A").unwrap();
    assert!((e.from_anchor.0 - a.x).abs() < 1.0);
    // to_anchor 应在 to 节点上
    let b = diagram.node("B").unwrap();
    assert!((e.to_anchor.0 - b.x).abs() < 1.0);
}

#[test]
fn test_layout_diamond_in_chain() {
    // 含菱形分支：A,B -> D -> E
    let input = "flowchart TD\n    A --> D\n    B --> D\n    D{Decision?} --> E[OK]";
    let raw = parse_diagram(input).expect("parse");
    let diagram = layout_diagram(&raw);
    // 3 节点都在图里
    assert_eq!(diagram.nodes.len(), 4);
    // D 应该在 layer >= 1（B 在 layer 0，D 在 1）
    // 仅测试不发生 panic；详细 layer 关系交给 layout 算法
    for n in &diagram.nodes {
        assert!(n.width > 40.0);
        assert!(n.height > 20.0);
    }
}

#[test]
fn test_extract_all_mermaid_blocks_multiple() {
    let md = "# Doc\n\n```mermaid\nflowchart TD\nA --> B\n```\n\nMiddle\n\n```mermaid\nsequenceDiagram\nA->>B: hi\n```\n";
    let blocks = crate::mermaid::extract_all_mermaid_blocks(md);
    assert_eq!(blocks.len(), 2);
    assert!(blocks[0].contains("flowchart TD"));
    assert!(blocks[1].contains("sequenceDiagram"));
}

#[test]
fn test_parse_sequence_diagram_participants_and_messages() {
    let input = r#"sequenceDiagram
    autonumber
    participant C as Client
    participant S as Server
    Note over C,S: handshake
    C->>S: Hello
    S-->>C: World
    S->>S: SelfCheck
"#;
    let seq = crate::mermaid::parse_and_layout_sequence(input).expect("sequence parse");
    assert_eq!(seq.participants.len(), 2);
    assert_eq!(seq.participants[0].label, "Client");
    assert_eq!(seq.participants[1].label, "Server");
    assert_eq!(seq.messages.len(), 3);
    assert!(!seq.messages[0].dashed);
    assert!(seq.messages[1].dashed);
    assert_eq!(seq.messages[2].from_idx, seq.messages[2].to_idx);
    assert!(seq.canvas_w > 240.0);
    assert!(seq.canvas_h > 120.0);
}

#[test]
fn test_parse_state_diagram_and_layout() {
    let input = r#"stateDiagram-v2
    direction LR
    state "Running Task" as Run
    [*] --> Idle
    Idle --> Run : start
    Run --> [*]
"#;
    let raw = crate::mermaid::parse_state_diagram(input).expect("state parse");
    assert_eq!(raw.direction, Direction::LeftRight);
    let run_node = raw.nodes.iter().find(|n| n.id == "Run").unwrap();
    assert_eq!(run_node.label, "Running Task");
    assert_eq!(raw.edges.len(), 3);
    let laid = layout_diagram(&raw);
    assert!(laid.canvas_w > 120.0);
    assert!(laid.canvas_h > 80.0);
}

#[test]
fn test_parse_markdown_document_all_blocks() {
    let md = r#"# Main Title
## Sub Title

Paragraph with **bold**, `code`, and [Tether](https://example.com).

- Item A
  - Nested B
1. First step

> Important quote line
> Second quote line

```rust
fn main() {}
```

| Col1 | Col2 |
|------|------|
| V1   | V2   |

---

```mermaid
flowchart TD
    A[Start] --> B[Done]
```

```mermaid
sequenceDiagram
    U->>App: Open
    App-->>U: Render
```

```mermaid
stateDiagram-v2
    [*] --> Active
    Active --> [*]
```
"#;
    let blocks = crate::mermaid::parse_markdown_document(md, false);
    assert!(blocks.iter().any(|b| matches!(b, crate::mermaid::MdBlock::Heading { level: 1, text } if text == "Main Title")));
    assert!(blocks.iter().any(|b| matches!(b, crate::mermaid::MdBlock::Paragraph(p) if p == "Paragraph with bold, code, and Tether.")));
    assert!(blocks.iter().any(|b| matches!(b, crate::mermaid::MdBlock::BulletItem { indent: 1, .. })));
    assert!(blocks.iter().any(|b| matches!(b, crate::mermaid::MdBlock::OrderedItem { index, .. } if index == "1")));
    assert!(blocks.iter().any(|b| matches!(b, crate::mermaid::MdBlock::Blockquote(q) if q.contains("Second quote"))));
    assert!(blocks.iter().any(|b| matches!(b, crate::mermaid::MdBlock::CodeBlock { lang, .. } if lang == "rust")));
    assert!(blocks.iter().any(|b| matches!(b, crate::mermaid::MdBlock::Table { headers, rows } if headers.len() == 2 && rows.len() == 1)));
    assert!(blocks.iter().any(|b| matches!(b, crate::mermaid::MdBlock::Rule)));
    let mermaid_count = blocks
        .iter()
        .filter(|b| matches!(b, crate::mermaid::MdBlock::MermaidBlock { diagram: Ok(_), .. }))
        .count();
    assert_eq!(mermaid_count, 3);
}

#[test]
fn test_parse_markdown_bare_mermaid_fallback() {
    let bare = "sequenceDiagram\n    A->>B: Ping\n    B-->>A: Pong";
    let blocks = crate::mermaid::parse_markdown_document(bare, false);
    assert_eq!(blocks.len(), 1);
    assert!(matches!(
        &blocks[0],
        crate::mermaid::MdBlock::MermaidBlock {
            kind_label,
            diagram: Ok(crate::mermaid::ParsedDiagram::Sequence(_)),
            ..
        } if kind_label == "MERMAID · SEQUENCE"
    ));
}

#[test]
fn test_clean_inline_md() {
    let out = crate::mermaid::clean_inline_md("Use **bold**, __under__, `cmd`, and [Docs](https://a.b).");
    assert_eq!(out, "Use bold, under, cmd, and Docs.");
}

#[test]
fn test_cli_render_markdown_and_diagrams() {
    let md = r#"# CLI 渲染测试

正文 **加粗** 与 `code`。

| 模块 | 状态 |
|------|------|
| Core | OK   |

```mermaid
flowchart LR
    A[输入] -->|解析| B[输出]
```

```mermaid
sequenceDiagram
    U->>App: view
    App-->>U: tab
    App->>App: draw
```

```mermaid
stateDiagram-v2
    [*] --> Idle
    Idle --> [*]
```
"#;
    let rendered = crate::mermaid::render_document_ansi(md, false, 88, false);
    assert!(rendered.contains("CLI 渲染测试"));
    assert!(rendered.contains("━━━"));
    assert!(rendered.contains("┌"));
    assert!(rendered.contains("输入"));
    assert!(rendered.contains("解析"));
    assert!(rendered.contains("MERMAID · FLOWCHART"));
    assert!(rendered.contains("MERMAID · SEQUENCE"));
    assert!(rendered.contains("MERMAID · STATE"));
    assert!(rendered.contains("├───┐"));
    assert!(rendered.contains("view"));
    assert!(rendered.contains("▶"));
}

#[test]
fn test_osc_view_base64_format() {
    let path_seq = crate::mermaid::format_osc_view_path("D:\\demo\\a.md");
    assert!(path_seq.starts_with("\x1b]777;tether-view;path;"));
    assert!(path_seq.ends_with('\x07'));

    let inline_seq = crate::mermaid::format_osc_view_inline("test.md", "# Hi\n", false);
    assert!(inline_seq.contains(";begin;"));
    assert!(inline_seq.contains(";chunk;"));
    assert!(inline_seq.ends_with("\x1b]777;tether-view;end\x07"));
}

#[test]
fn test_cli_render_ansi_and_error_isolation() {
    let md = r#"# 标题

```mermaid
unknownDiagram
    bad syntax
```

```mermaid
flowchart LR
    A[开始] -->|运行| B[完成]
```
"#;
    let ansi = crate::mermaid::render_document_ansi(md, false, 80, true);
    assert!(ansi.contains("\x1b["), "ANSI 模式应输出转义色码");
    assert!(ansi.contains("MERMAID · ERROR"));
    assert!(ansi.contains("MERMAID · FLOWCHART"));
    assert!(ansi.contains("开始"));
    assert!(ansi.contains("完成"));
}

#[test]
fn test_sequence_dynamic_col_gap_expands_for_long_message() {
    let input = r#"sequenceDiagram
    participant A as User
    participant B as Service
    A->>B: very_long_message_label_exceeding_default_gap()
"#;
    let seq = crate::mermaid::parse_and_layout_sequence(input).expect("parse sequence");
    let gap = seq.participants[1].x - seq.participants[0].x;
    assert!(gap > 300.0, "长消息应自动扩宽生命线间距，实际 gap={gap}");
}

#[test]
fn test_cli_display_width_cjk_and_ascii() {
    assert_eq!(crate::mermaid::cli_render::display_width("abc"), 3);
    assert_eq!(crate::mermaid::cli_render::display_width("中文"), 4);
    assert_eq!(crate::mermaid::cli_render::display_width("A中B"), 4);
}
