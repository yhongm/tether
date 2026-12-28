//! AI 助手与终端 Agent 核心客户端（支持 OpenAI 兼容 + Anthropic Claude 原生双协议）。
//!
//! 特性：
//! - 双协议支持：`OpenAi`（`POST {base_url}/chat/completions`，兼容 OpenAI / DeepSeek / Qwen / Ollama / OneAPI）
//!   与 `Anthropic`（`POST {base_url}/messages`，原生 `x-api-key` + `anthropic-version`）
//! - 安全凭据：`vault` AES-256-GCM 解密优先，缺失时自动回退至环境变量
//!   `TETHER_AI_API_KEY` / `OPENAI_API_KEY` / `ANTHROPIC_API_KEY`
//! - 终端 Agent 提案提取：自动从 `<tether_cmd>...</tether_cmd>` 或围栏 Shell 代码块中提取可执行命令
//! - 高危命令护栏：`is_dangerous_command()` 标注高危操作，UI 强制红色警示与人工确认

pub mod acp;

pub use acp::{
    ask_acp_agent, ask_acp_agent_with_model, build_effective_acp_args, built_in_models_for_agent,
    discover_acp_agents, discover_acp_models, parse_session_new_models, AcpModelDiscovery,
    DiscoveredAcpAgent, DiscoveredAcpModel,
};

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::config::AiConfig;
use crate::vault;

/// 支持的原生 AI 协议后端。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiProviderKind {
    OpenAi,
    Anthropic,
}

impl AiProviderKind {
    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "anthropic" | "claude" => Self::Anthropic,
            _ => Self::OpenAi,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::OpenAi => "openai",
            Self::Anthropic => "anthropic",
        }
    }

    pub fn default_base_url(self) -> &'static str {
        match self {
            Self::OpenAi => "https://api.openai.com/v1",
            Self::Anthropic => "https://api.anthropic.com/v1",
        }
    }

    pub fn default_model(self) -> &'static str {
        match self {
            Self::OpenAi => "gpt-4o-mini",
            Self::Anthropic => "claude-sonnet-4-20250514",
        }
    }
}

/// 单条对话消息。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AiMessage {
    pub role: String,
    pub content: String,
}

/// AI 返回并解析后的结构化结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiReply {
    /// 可直接交给 `MermaidView` 渲染的 Markdown 正文（剥离内部 `<tether_cmd>` 标签）。
    pub markdown: String,
    /// 提取出的建议执行命令（供 UI 展示 Run / Insert / Dismiss 确认条）。
    pub proposed_command: Option<String>,
    /// 该命令是否命中高危操作护栏。
    pub is_dangerous: bool,
}

/// 默认终端 Agent 系统提示词（要求简明中文/英文 Markdown 回答，并将建议命令包裹在 `<tether_cmd>` 中）。
pub fn build_system_prompt(shell_hint: &str) -> String {
    format!(
        "You are Tether AI, an expert terminal agent embedded in a cross-platform GPU terminal (current shell: {shell_hint}).\n\
         Respond concisely in clean Markdown (headings, bullets, short code blocks). Match the user's language.\n\
         When analyzing terminal errors, explain the root cause first and then provide the exact fix.\n\
         Whenever you want to propose a single shell command for the user to run in the terminal, \
         include it inside `<tether_cmd>COMMAND</tether_cmd>` tags (one runnable command, no markdown fences inside the tag).\n\
         Never propose destructive commands unnecessarily; if a command is risky, clearly warn the user."
    )
}

/// 按优先级解析可用 API Key：
/// 1. `connections.toml` 中 AES-256-GCM 加密的 `api_key_encrypted`
/// 2. 环境变量 `TETHER_AI_API_KEY`
/// 3. 对应协议环境变量（`ANTHROPIC_API_KEY` 或 `OPENAI_API_KEY`）
pub fn resolve_api_key(config: &AiConfig) -> Option<String> {
    if !config.api_key_encrypted.trim().is_empty() {
        if let Ok(key) = vault::decrypt_password(&config.api_key_encrypted) {
            let trimmed = key.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    if let Ok(k) = std::env::var("TETHER_AI_API_KEY") {
        let trimmed = k.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    let env_name = match AiProviderKind::from_str_lossy(&config.provider) {
        AiProviderKind::Anthropic => "ANTHROPIC_API_KEY",
        AiProviderKind::OpenAi => "OPENAI_API_KEY",
    };
    std::env::var(env_name)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// 构建 OpenAI 兼容 `/chat/completions` 请求 JSON（默认参数）。
pub fn build_openai_payload(model: &str, system_prompt: &str, messages: &[AiMessage]) -> Value {
    build_openai_payload_with(model, system_prompt, messages, 0.2, 2048)
}

/// 构建 OpenAI 兼容 `/chat/completions` 请求 JSON（带 temperature 与 max_tokens）。
pub fn build_openai_payload_with(
    model: &str,
    system_prompt: &str,
    messages: &[AiMessage],
    temperature: f32,
    max_tokens: u32,
) -> Value {
    let mut all_msgs = Vec::with_capacity(messages.len() + 1);
    all_msgs.push(json!({
        "role": "system",
        "content": system_prompt,
    }));
    for m in messages {
        all_msgs.push(json!({
            "role": m.role,
            "content": m.content,
        }));
    }
    json!({
        "model": model,
        "messages": all_msgs,
        "temperature": temperature.clamp(0.0, 2.0),
        "max_tokens": max_tokens.clamp(64, 16384),
    })
}

/// 构建 Anthropic 原生 `/messages` 请求 JSON（默认参数）。
pub fn build_anthropic_payload(model: &str, system_prompt: &str, messages: &[AiMessage]) -> Value {
    build_anthropic_payload_with(model, system_prompt, messages, 0.2, 2048)
}

/// 构建 Anthropic 原生 `/messages` 请求 JSON（带 temperature 与 max_tokens）。
pub fn build_anthropic_payload_with(
    model: &str,
    system_prompt: &str,
    messages: &[AiMessage],
    temperature: f32,
    max_tokens: u32,
) -> Value {
    let all_msgs: Vec<Value> = messages
        .iter()
        .map(|m| {
            let role = if m.role == "assistant" {
                "assistant"
            } else {
                "user"
            };
            json!({
                "role": role,
                "content": m.content,
            })
        })
        .collect();
    json!({
        "model": model,
        "max_tokens": max_tokens.clamp(64, 16384),
        "temperature": temperature.clamp(0.0, 1.0),
        "system": system_prompt,
        "messages": all_msgs,
    })
}

/// 解析 OpenAI 兼容响应 JSON，提取文本内容。
pub fn parse_openai_response(body: &Value) -> std::result::Result<String, String> {
    if let Some(err) = body.get("error").and_then(|e| e.get("message")).and_then(Value::as_str) {
        return Err(err.to_string());
    }
    body.get("choices")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(|c| c.get("message"))
        .and_then(|m| m.get("content"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| "Unexpected OpenAI response format (missing choices[0].message.content)".to_string())
}

/// 解析 Anthropic 原生 `/messages` 响应 JSON，合并所有 `text` block。
pub fn parse_anthropic_response(body: &Value) -> std::result::Result<String, String> {
    if let Some(err) = body.get("error").and_then(|e| e.get("message")).and_then(Value::as_str) {
        return Err(err.to_string());
    }
    let blocks = body
        .get("content")
        .and_then(Value::as_array)
        .ok_or_else(|| "Unexpected Anthropic response format (missing content array)".to_string())?;
    let mut parts = Vec::new();
    for b in blocks {
        if b.get("type").and_then(Value::as_str) == Some("text") {
            if let Some(t) = b.get("text").and_then(Value::as_str) {
                parts.push(t);
            }
        }
    }
    if parts.is_empty() {
        Err("Anthropic response contained no text blocks".to_string())
    } else {
        Ok(parts.join("\n"))
    }
}

/// 从 AI 回复中提取建议执行的单条命令，并清理内部 `<tether_cmd>` 标签。
pub fn parse_agent_reply(raw: &str) -> AiReply {
    let mut markdown = raw.to_string();
    let mut proposed: Option<String> = None;

    if let (Some(start), Some(end)) = (raw.find("<tether_cmd>"), raw.find("</tether_cmd>")) {
        if end > start + "<tether_cmd>".len() {
            let cmd = raw[start + "<tether_cmd>".len()..end].trim();
            if !cmd.is_empty() {
                proposed = Some(cmd.to_string());
            }
            let before = raw[..start].trim_end();
            let after = raw[end + "</tether_cmd>".len()..].trim_start();
            markdown = match (before.is_empty(), after.is_empty()) {
                (true, true) => format!("```sh\n{}\n```", cmd),
                (false, true) => format!("{before}\n\n```sh\n{cmd}\n```"),
                (true, false) => format!("```sh\n{cmd}\n```\n\n{after}"),
                (false, false) => format!("{before}\n\n```sh\n{cmd}\n```\n\n{after}"),
            };
        }
    }

    if proposed.is_none() {
        proposed = extract_first_shell_block(raw);
    }

    let is_dangerous = proposed
        .as_deref()
        .map(is_dangerous_command)
        .unwrap_or(false);

    AiReply {
        markdown,
        proposed_command: proposed,
        is_dangerous,
    }
}

fn extract_first_shell_block(md: &str) -> Option<String> {
    let mut in_shell = false;
    let mut lines: Vec<&str> = Vec::new();
    for raw in md.lines() {
        let trimmed = raw.trim();
        if !in_shell {
            if let Some(rest) = trimmed.strip_prefix("```") {
                let lang = rest.trim().to_ascii_lowercase();
                if matches!(
                    lang.as_str(),
                    "sh" | "bash" | "zsh" | "shell" | "powershell" | "pwsh" | "ps1" | "cmd" | "bat"
                ) {
                    in_shell = true;
                    lines.clear();
                }
            }
        } else if trimmed.starts_with("```") {
            let joined = lines
                .iter()
                .map(|l| l.trim())
                .filter(|l| !l.is_empty() && !l.starts_with('#'))
                .collect::<Vec<_>>()
                .join(" ; ");
            return if joined.is_empty() {
                None
            } else {
                Some(joined)
            };
        } else {
            lines.push(raw);
        }
    }
    None
}

/// 识别潜在高危/破坏性命令（命中后 UI 显示红色告警并需明确确认）。
pub fn is_dangerous_command(cmd: &str) -> bool {
    let lower = cmd.to_ascii_lowercase();
    const PATTERNS: &[&str] = &[
        "rm -rf /",
        "rm -rf ~",
        "rm -rf *",
        "rm -fr /",
        "del /s /q",
        "rd /s /q",
        "rmdir /s /q",
        "remove-item -recurse -force",
        "format ",
        "mkfs",
        "dd if=",
        "shutdown",
        "reboot",
        "chmod -r 777 /",
        ":(){",
        "git reset --hard",
        "git push --force",
        "drop database",
        "drop table",
    ];
    PATTERNS.iter().any(|p| lower.contains(p))
}

/// 异步调用配置的 OpenAI 兼容或 Anthropic 原生模型。
pub async fn ask_ai(
    config: &AiConfig,
    messages: &[AiMessage],
    shell_hint: &str,
) -> std::result::Result<AiReply, String> {
    ask_ai_with_key(config, None, messages, shell_hint).await
}

/// 异步调用配置的模型，允许直接传入明文 API Key（供移动端沙箱配置调用，无需写入环境变量或磁盘密钥）。
pub async fn ask_ai_with_key(
    config: &AiConfig,
    api_key_override: Option<&str>,
    messages: &[AiMessage],
    shell_hint: &str,
) -> std::result::Result<AiReply, String> {
    let provider = AiProviderKind::from_str_lossy(&config.provider);
    let base_url = if config.base_url.trim().is_empty() {
        provider.default_base_url().to_string()
    } else {
        config.base_url.trim().trim_end_matches('/').to_string()
    };
    let model = if config.model.trim().is_empty() {
        provider.default_model().to_string()
    } else {
        config.model.trim().to_string()
    };
    let api_key = api_key_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .or_else(|| resolve_api_key(config));
    // 允许本地 Ollama 等免 Key 地址；其余云端地址缺失 Key 时提前给出清晰提示
    let is_local = base_url.contains("localhost") || base_url.contains("127.0.0.1");
    if api_key.is_none() && !is_local {
        return Err(
            "AI API key is not configured. Open right-click -> Configure AI Provider (or set OPENAI_API_KEY / ANTHROPIC_API_KEY / TETHER_AI_API_KEY)."
                .to_string(),
        );
    }

    let system_prompt = if config.system_prompt.trim().is_empty() {
        build_system_prompt(shell_hint)
    } else {
        format!(
            "{}\n\nAdditional user instructions:\n{}",
            build_system_prompt(shell_hint),
            config.system_prompt.trim()
        )
    };
    let temperature = config.temperature;
    let max_tokens = config.max_tokens;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(|e| format!("Failed to initialize HTTP client: {e}"))?;

    let raw_text = match provider {
        AiProviderKind::OpenAi => {
            let url = format!("{base_url}/chat/completions");
            let payload =
                build_openai_payload_with(&model, &system_prompt, messages, temperature, max_tokens);
            let mut req = client.post(&url).json(&payload);
            if let Some(key) = &api_key {
                req = req.bearer_auth(key);
            }
            let resp = req
                .send()
                .await
                .map_err(|e| format!("OpenAI request failed: {e}"))?;
            let status = resp.status();
            let body: Value = resp
                .json()
                .await
                .map_err(|e| format!("Invalid JSON response ({status}): {e}"))?;
            if !status.is_success() {
                let msg = body
                    .get("error")
                    .and_then(|e| e.get("message"))
                    .and_then(Value::as_str)
                    .unwrap_or("request rejected");
                return Err(format!("HTTP {status}: {msg}"));
            }
            parse_openai_response(&body)?
        }
        AiProviderKind::Anthropic => {
            let url = format!("{base_url}/messages");
            let payload = build_anthropic_payload_with(
                &model,
                &system_prompt,
                messages,
                temperature,
                max_tokens,
            );
            let mut req = client
                .post(&url)
                .header("anthropic-version", "2023-06-01")
                .json(&payload);
            if let Some(key) = &api_key {
                req = req.header("x-api-key", key);
            }
            let resp = req
                .send()
                .await
                .map_err(|e| format!("Anthropic request failed: {e}"))?;
            let status = resp.status();
            let body: Value = resp
                .json()
                .await
                .map_err(|e| format!("Invalid JSON response ({status}): {e}"))?;
            if !status.is_success() {
                let msg = body
                    .get("error")
                    .and_then(|e| e.get("message"))
                    .and_then(Value::as_str)
                    .unwrap_or("request rejected");
                return Err(format!("HTTP {status}: {msg}"));
            }
            parse_anthropic_response(&body)?
        }
    };

    Ok(parse_agent_reply(&raw_text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_openai_payload_and_response() {
        let msgs = vec![AiMessage {
            role: "user".to_string(),
            content: "list files".to_string(),
        }];
        let p = build_openai_payload("gpt-4o-mini", "sys", &msgs);
        assert_eq!(p["model"], "gpt-4o-mini");
        assert_eq!(p["messages"][0]["role"], "system");
        assert_eq!(p["messages"][1]["content"], "list files");

        let ok_body = json!({
            "choices": [{
                "message": { "content": "Try <tether_cmd>dir</tether_cmd>" }
            }]
        });
        assert_eq!(
            parse_openai_response(&ok_body).unwrap(),
            "Try <tether_cmd>dir</tether_cmd>"
        );
    }

    #[test]
    fn test_anthropic_payload_and_response() {
        let msgs = vec![AiMessage {
            role: "user".to_string(),
            content: "why failed?".to_string(),
        }];
        let p = build_anthropic_payload("claude-sonnet-4-20250514", "sys", &msgs);
        assert_eq!(p["system"], "sys");
        assert_eq!(p["messages"][0]["role"], "user");

        let ok_body = json!({
            "content": [
                { "type": "text", "text": "Root cause: missing crate." },
                { "type": "text", "text": "<tether_cmd>cargo add serde</tether_cmd>" }
            ]
        });
        let text = parse_anthropic_response(&ok_body).unwrap();
        assert!(text.contains("missing crate"));
        assert!(text.contains("cargo add serde"));
    }

    #[test]
    fn test_extract_command_and_danger_guard() {
        let reply = parse_agent_reply("问题已定位：\n<tether_cmd>cargo check</tether_cmd>");
        assert_eq!(reply.proposed_command.as_deref(), Some("cargo check"));
        assert!(!reply.is_dangerous);
        assert!(!reply.markdown.contains("<tether_cmd>"));
        assert!(reply.markdown.contains("```sh"));

        let fallback = parse_agent_reply("请执行：\n```powershell\nGet-Process tether\n```");
        assert_eq!(
            fallback.proposed_command.as_deref(),
            Some("Get-Process tether")
        );

        let dangerous = parse_agent_reply("<tether_cmd>rm -rf /tmp/foo; rm -rf /</tether_cmd>");
        assert!(dangerous.is_dangerous);
        assert!(is_dangerous_command("git push --force origin main"));
    }

    #[test]
    fn test_provider_kind_and_error_responses() {
        assert_eq!(AiProviderKind::from_str_lossy("claude"), AiProviderKind::Anthropic);
        assert_eq!(AiProviderKind::from_str_lossy("ANTHROPIC"), AiProviderKind::Anthropic);
        assert_eq!(AiProviderKind::from_str_lossy("deepseek"), AiProviderKind::OpenAi);

        let err_oa = json!({ "error": { "message": "invalid api key" } });
        assert_eq!(parse_openai_response(&err_oa).unwrap_err(), "invalid api key");
        assert!(parse_openai_response(&json!({})).is_err());

        let err_an = json!({ "error": { "message": "overloaded" } });
        assert_eq!(parse_anthropic_response(&err_an).unwrap_err(), "overloaded");
        assert!(parse_anthropic_response(&json!({ "content": [] })).is_err());
    }

    #[test]
    fn test_extract_shell_block_ignores_comments_and_non_shell() {
        let rust_only = "示例：\n```rust\nfn main() {}\n```";
        assert!(parse_agent_reply(rust_only).proposed_command.is_none());

        let commented = "```bash\n# comment\nls -la\npwd\n```";
        assert_eq!(
            parse_agent_reply(commented).proposed_command.as_deref(),
            Some("ls -la ; pwd")
        );
    }

    #[test]
    fn test_resolve_api_key_from_encrypted_vault() {
        let enc = crate::vault::encrypt_password("sk-unit-test-123").expect("encrypt");
        let cfg = AiConfig {
            provider: "openai".to_string(),
            base_url: "https://api.openai.com/v1".to_string(),
            model: "gpt-4o-mini".to_string(),
            api_key_encrypted: enc,
            ..AiConfig::default()
        };
        assert_eq!(resolve_api_key(&cfg).as_deref(), Some("sk-unit-test-123"));
    }

    async fn spawn_mock_http_server(status_line: &'static str, body: &'static str) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            if let Ok((mut socket, _)) = listener.accept().await {
                let mut buf = [0u8; 4096];
                let _ = socket.read(&mut buf).await;
                let resp = format!(
                    "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(resp.as_bytes()).await;
                let _ = socket.shutdown().await;
            }
        });
        format!("http://{addr}/v1")
    }

    #[tokio::test]
    async fn test_ask_ai_openai_and_anthropic_end_to_end_mock() {
        let msgs = vec![AiMessage {
            role: "user".to_string(),
            content: "check status".to_string(),
        }];

        // OpenAI mock 200
        let oa_url = spawn_mock_http_server(
            "200 OK",
            r#"{"choices":[{"message":{"content":"Run this:\n<tether_cmd>git status</tether_cmd>"}}]}"#,
        )
        .await;
        let oa_cfg = AiConfig {
            provider: "openai".to_string(),
            base_url: oa_url,
            model: "gpt-4o-mini".to_string(),
            api_key_encrypted: String::new(),
            ..AiConfig::default()
        };
        let oa_reply = ask_ai(&oa_cfg, &msgs, "bash").await.expect("openai mock");
        assert_eq!(oa_reply.proposed_command.as_deref(), Some("git status"));
        assert!(!oa_reply.is_dangerous);

        // Anthropic mock 200
        let an_url = spawn_mock_http_server(
            "200 OK",
            r#"{"content":[{"type":"text","text":"Use:\n<tether_cmd>cargo test</tether_cmd>"}]}"#,
        )
        .await;
        let an_cfg = AiConfig {
            provider: "anthropic".to_string(),
            base_url: an_url,
            model: "claude-sonnet-4-20250514".to_string(),
            api_key_encrypted: String::new(),
            ..AiConfig::default()
        };
        let an_reply = ask_ai(&an_cfg, &msgs, "powershell")
            .await
            .expect("anthropic mock");
        assert_eq!(an_reply.proposed_command.as_deref(), Some("cargo test"));

        // HTTP 401 error propagation
        let err_url = spawn_mock_http_server(
            "401 Unauthorized",
            r#"{"error":{"message":"bad token"}}"#,
        )
        .await;
        let err_cfg = AiConfig {
            provider: "openai".to_string(),
            base_url: err_url,
            model: "gpt-4o-mini".to_string(),
            api_key_encrypted: String::new(),
            ..AiConfig::default()
        };
        let err = ask_ai(&err_cfg, &msgs, "bash").await.unwrap_err();
        assert!(err.contains("401") && err.contains("bad token"), "got: {err}");
    }

    #[tokio::test]
    async fn test_ask_ai_missing_key_for_remote_fails_fast() {
        let cfg = AiConfig {
            provider: "openai".to_string(),
            base_url: "https://example.invalid/v1".to_string(),
            model: "gpt-4o-mini".to_string(),
            api_key_encrypted: String::new(),
            ..AiConfig::default()
        };
        let msgs = vec![AiMessage {
            role: "user".to_string(),
            content: "hi".to_string(),
        }];
        // 如果宿主环境未设置 OPENAI_API_KEY / TETHER_AI_API_KEY，应提前本地拦截报错
        if resolve_api_key(&cfg).is_none() {
            let err = ask_ai(&cfg, &msgs, "bash").await.unwrap_err();
            assert!(err.contains("API key"), "got: {err}");
        }
    }
}
