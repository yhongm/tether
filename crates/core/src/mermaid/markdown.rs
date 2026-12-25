//! 零依赖轻量 Markdown 块级解析器（支持内嵌任意多张 Mermaid 图表）。
//!
//! 支持块类型：
//! - H1~H6 标题（`#` .. `######`）
//! - 段落（支持内联清理 `**bold**` / `*italic*` / `` `code` `` / `[label](url)`）
//! - 无序列表（`-` / `*` / `+`）与有序列表（`1.`）
//! - 引用块（`> ...`）
//! - 围栏代码块（`` ```lang ``）
//! - 内嵌 Mermaid 图表块（`` ```mermaid ``，自动识别 flowchart / sequenceDiagram / stateDiagram）
//! - GFM 表格（`| col1 | col2 |` + `|---|---|`）
//! - 分割线（`---` / `***` / `___`）

use super::{parse_and_layout_any, ParsedDiagram};

/// 单个 Markdown 块节点。
#[derive(Debug, Clone)]
pub enum MdBlock {
    Heading {
        level: u8,
        text: String,
    },
    Paragraph(String),
    BulletItem {
        indent: usize,
        text: String,
    },
    OrderedItem {
        indent: usize,
        index: String,
        text: String,
    },
    Blockquote(String),
    CodeBlock {
        lang: String,
        code: String,
    },
    MermaidBlock {
        kind_label: String,
        diagram: Result<ParsedDiagram, String>,
        source: String,
    },
    Table {
        headers: Vec<String>,
        rows: Vec<Vec<String>>,
    },
    Rule,
}

/// 解析 Markdown 文档（或裸 `.mmd` / `.mermaid` 图表文件）。
pub fn parse_markdown_document(input: &str, force_bare_mermaid: bool) -> Vec<MdBlock> {
    let trimmed_all = input.trim();
    if trimmed_all.is_empty() {
        return Vec::new();
    }

    if force_bare_mermaid || (!input.contains("```mermaid") && looks_like_bare_mermaid(trimmed_all)) {
        return vec![build_mermaid_block(trimmed_all)];
    }

    let lines: Vec<&str> = input.lines().collect();
    let mut blocks: Vec<MdBlock> = Vec::new();
    let mut i = 0;

    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();

        if trimmed.is_empty() {
            i += 1;
            continue;
        }

        // 1. 围栏代码块 / Mermaid 图表块
        if let Some(fence_rest) = trimmed.strip_prefix("```") {
            let lang = fence_rest.trim().to_ascii_lowercase();
            i += 1;
            let mut body: Vec<&str> = Vec::new();
            while i < lines.len() && !lines[i].trim_start().starts_with("```") {
                body.push(lines[i]);
                i += 1;
            }
            if i < lines.len() {
                i += 1; // 跳过结束围栏 ```
            }
            let code = body.join("\n");
            if lang == "mermaid" {
                blocks.push(build_mermaid_block(&code));
            } else {
                blocks.push(MdBlock::CodeBlock { lang, code });
            }
            continue;
        }

        // 2. 分割线
        if is_horizontal_rule(trimmed) {
            blocks.push(MdBlock::Rule);
            i += 1;
            continue;
        }

        // 3. 标题 H1~H6
        if let Some((level, text)) = parse_heading(trimmed) {
            blocks.push(MdBlock::Heading {
                level,
                text: clean_inline_md(text),
            });
            i += 1;
            continue;
        }

        // 4. GFM 表格（当前行含 '|' 且下一行是分隔行）
        if trimmed.contains('|') && i + 1 < lines.len() && is_table_separator(lines[i + 1].trim()) {
            let headers = split_table_row(trimmed)
                .into_iter()
                .map(|c| clean_inline_md(&c))
                .collect();
            i += 2;
            let mut rows = Vec::new();
            while i < lines.len() {
                let row_trim = lines[i].trim();
                if row_trim.is_empty() || !row_trim.contains('|') {
                    break;
                }
                rows.push(
                    split_table_row(row_trim)
                        .into_iter()
                        .map(|c| clean_inline_md(&c))
                        .collect(),
                );
                i += 1;
            }
            blocks.push(MdBlock::Table { headers, rows });
            continue;
        }

        // 5. 引用块（合并连续 `>` 行）
        if trimmed.starts_with('>') {
            let mut q_lines: Vec<String> = Vec::new();
            while i < lines.len() {
                let t = lines[i].trim();
                if let Some(rest) = t.strip_prefix('>') {
                    q_lines.push(clean_inline_md(rest.trim_start()));
                    i += 1;
                } else {
                    break;
                }
            }
            blocks.push(MdBlock::Blockquote(q_lines.join("\n")));
            continue;
        }

        // 6. 无序列表项
        if let Some((indent, text)) = parse_bullet_item(line) {
            blocks.push(MdBlock::BulletItem {
                indent,
                text: clean_inline_md(text),
            });
            i += 1;
            continue;
        }

        // 7. 有序列表项
        if let Some((indent, index, text)) = parse_ordered_item(line) {
            blocks.push(MdBlock::OrderedItem {
                indent,
                index,
                text: clean_inline_md(text),
            });
            i += 1;
            continue;
        }

        // 8. 普通段落（合并连续非特殊行）
        let mut p_lines: Vec<&str> = Vec::new();
        while i < lines.len() {
            let raw = lines[i];
            let t = raw.trim();
            if t.is_empty()
                || t.starts_with("```")
                || t.starts_with('>')
                || is_horizontal_rule(t)
                || parse_heading(t).is_some()
                || parse_bullet_item(raw).is_some()
                || parse_ordered_item(raw).is_some()
                || (t.contains('|') && i + 1 < lines.len() && is_table_separator(lines[i + 1].trim()))
            {
                break;
            }
            p_lines.push(t);
            i += 1;
        }
        if !p_lines.is_empty() {
            blocks.push(MdBlock::Paragraph(clean_inline_md(&p_lines.join(" "))));
        }
    }

    blocks
}

fn build_mermaid_block(source: &str) -> MdBlock {
    let diagram = parse_and_layout_any(source).map_err(|e| format!("{e:?}"));
    let kind_label = match &diagram {
        Ok(ParsedDiagram::Sequence(_)) => "MERMAID · SEQUENCE".to_string(),
        Ok(ParsedDiagram::Flowchart(_)) => {
            let first = source
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty() && !l.starts_with("%%"))
                .unwrap_or("")
                .to_ascii_lowercase();
            if first.starts_with("statediagram") {
                "MERMAID · STATE".to_string()
            } else {
                "MERMAID · FLOWCHART".to_string()
            }
        }
        Err(_) => "MERMAID · ERROR".to_string(),
    };
    MdBlock::MermaidBlock {
        kind_label,
        diagram,
        source: source.to_string(),
    }
}

fn looks_like_bare_mermaid(text: &str) -> bool {
    let first = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with("%%"))
        .unwrap_or("")
        .to_ascii_lowercase();
    first.starts_with("flowchart")
        || first.starts_with("graph ")
        || first == "graph"
        || first.starts_with("sequencediagram")
        || first.starts_with("statediagram")
}

fn parse_heading(trimmed: &str) -> Option<(u8, &str)> {
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) {
        let rest = &trimmed[hashes..];
        if rest.starts_with(' ') || rest.starts_with('\t') {
            return Some((hashes as u8, rest.trim()));
        }
    }
    None
}

fn is_horizontal_rule(trimmed: &str) -> bool {
    let compact: String = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.len() < 3 {
        return false;
    }
    let ch = compact.chars().next().unwrap();
    matches!(ch, '-' | '*' | '_') && compact.chars().all(|c| c == ch)
}

fn parse_bullet_item(line: &str) -> Option<(usize, &str)> {
    let indent_spaces = line.bytes().take_while(|&b| b == b' ' || b == b'\t').count();
    let trimmed = line.trim_start();
    for marker in ["- ", "* ", "+ "] {
        if let Some(rest) = trimmed.strip_prefix(marker) {
            return Some((indent_spaces / 2, rest.trim()));
        }
    }
    None
}

fn parse_ordered_item(line: &str) -> Option<(usize, String, &str)> {
    let indent_spaces = line.bytes().take_while(|&b| b == b' ' || b == b'\t').count();
    let trimmed = line.trim_start();
    let digits = trimmed.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits == 0 {
        return None;
    }
    let rest = &trimmed[digits..];
    if let Some(after) = rest.strip_prefix(". ") {
        return Some((indent_spaces / 2, trimmed[..digits].to_string(), after.trim()));
    }
    None
}

fn is_table_separator(trimmed: &str) -> bool {
    if !trimmed.contains('|') || !trimmed.contains('-') {
        return false;
    }
    trimmed
        .chars()
        .all(|c| matches!(c, '|' | '-' | ':' | ' ' | '\t'))
}

fn split_table_row(trimmed: &str) -> Vec<String> {
    let inner = trimmed.trim().trim_matches('|');
    inner.split('|').map(|s| s.trim().to_string()).collect()
}

/// 清理常见内联 Markdown 语法（`[text](url)`、`*em*`、`**strong**`、`` `code` ``），保留清晰可读文字。
pub fn clean_inline_md(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        // 链接 [label](url) -> label
        if chars[i] == '[' {
            if let Some(close_br) = chars[i + 1..].iter().position(|&c| c == ']') {
                let close_idx = i + 1 + close_br;
                if close_idx + 1 < chars.len() && chars[close_idx + 1] == '(' {
                    if let Some(close_par) = chars[close_idx + 2..].iter().position(|&c| c == ')') {
                        for &c in &chars[i + 1..close_idx] {
                            out.push(c);
                        }
                        i = close_idx + 2 + close_par + 1;
                        continue;
                    }
                }
            }
        }
        // ** / __ / ` 标记直接剥离
        if i + 1 < chars.len()
            && ((chars[i] == '*' && chars[i + 1] == '*')
                || (chars[i] == '_' && chars[i + 1] == '_'))
        {
            i += 2;
            continue;
        }
        if matches!(chars[i], '`') {
            i += 1;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}
