//! ACP（Agent Client Protocol）本地智能体自动发现与 JSON-RPC 2.0 stdio 客户端。
//!
//! 跨平台支持 Windows / macOS / Linux：
//! - `discover_acp_agents()`：扫描 `PATH` 与各平台常见用户工具目录
//!   （如 macOS `/opt/homebrew/bin`、`~/.local/bin`、`~/.cargo/bin`、`~/.npm-global/bin`；
//!    Windows `%APPDATA%\npm`、`%LOCALAPPDATA%\Programs`、`%USERPROFILE%\.cargo\bin`）
//! - `ask_acp_agent()`：通过 stdio JSON-RPC 2.0 执行标准 ACP 握手与提问：
//!   `initialize` → `session/new` → `session/prompt`，收集 `session/update` 文本块并
//!   复用 `parse_ai_reply()` 提取 `<tether_cmd>` 命令提案与高危护栏。

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;

use super::{build_system_prompt, parse_agent_reply, AiReply};

/// 发现到的本地 ACP 协议智能体描述。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveredAcpAgent {
    pub id: String,
    pub name: String,
    /// 可执行文件完整路径
    pub command: String,
    /// 启动为 ACP stdio 模式所需的默认参数
    pub args: Vec<String>,
    /// 发现来源目录（便于 UI 提示）
    pub source: String,
}

struct KnownAgentSpec {
    id: &'static str,
    name: &'static str,
    binaries: &'static [&'static str],
    args: &'static [&'static str],
}

const KNOWN_AGENTS: &[KnownAgentSpec] = &[
    KnownAgentSpec {
        id: "claude-code-acp",
        name: "Claude Code (ACP)",
        binaries: &["claude-code-acp", "claude-agent-acp"],
        args: &[],
    },
    KnownAgentSpec {
        id: "codex-acp",
        name: "Codex CLI (ACP)",
        binaries: &["codex-acp"],
        args: &[],
    },
    KnownAgentSpec {
        id: "gemini-acp",
        name: "Gemini CLI (ACP)",
        binaries: &["gemini"],
        args: &["--experimental-acp"],
    },
    KnownAgentSpec {
        id: "opencode-acp",
        name: "OpenCode (ACP)",
        binaries: &["opencode"],
        args: &["acp"],
    },
    KnownAgentSpec {
        id: "goose-acp",
        name: "Goose (ACP)",
        binaries: &["goose"],
        args: &["acp"],
    },
    KnownAgentSpec {
        id: "qwen-acp",
        name: "Qwen Code (ACP)",
        binaries: &["qwen"],
        args: &["--experimental-acp"],
    },
    KnownAgentSpec {
        id: "kimi-acp",
        name: "Kimi CLI (ACP)",
        binaries: &["kimi"],
        args: &["acp"],
    },
    KnownAgentSpec {
        id: "hermes-acp",
        name: "Hermes Agent (ACP)",
        binaries: &["hermes-acp"],
        args: &[],
    },
    KnownAgentSpec {
        id: "agy-acp",
        name: "Antigravity (ACP)",
        binaries: &["agy"],
        args: &["acp"],
    },
    KnownAgentSpec {
        id: "copilot-acp",
        name: "GitHub Copilot (ACP)",
        binaries: &["copilot"],
        args: &["--acp"],
    },
    KnownAgentSpec {
        id: "cline-acp",
        name: "Cline (ACP)",
        binaries: &["cline"],
        args: &["--acp"],
    },
    KnownAgentSpec {
        id: "kiro-acp",
        name: "Kiro CLI (ACP)",
        binaries: &["kiro-cli"],
        args: &["acp"],
    },
    KnownAgentSpec {
        id: "auggie-acp",
        name: "Auggie (ACP)",
        binaries: &["auggie"],
        args: &["--acp"],
    },
    KnownAgentSpec {
        id: "iflow-acp",
        name: "iFlow CLI (ACP)",
        binaries: &["iflow"],
        args: &["--experimental-acp"],
    },
    KnownAgentSpec {
        id: "codebuddy-acp",
        name: "CodeBuddy (ACP)",
        binaries: &["codebuddy"],
        args: &["--acp"],
    },
    KnownAgentSpec {
        id: "cursor-agent-acp",
        name: "Cursor Agent (ACP)",
        binaries: &["cursor-agent"],
        args: &["acp"],
    },
    KnownAgentSpec {
        id: "pi-acp",
        name: "Pi (ACP)",
        binaries: &["pi-acp"],
        args: &[],
    },
];

/// 返回当前平台下应扫描的可执行文件搜索目录（`PATH` + 常见 GUI 不可见目录）。
pub fn candidate_search_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(path_var) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path_var));
    }

    if let Some(home) = dirs::home_dir() {
        dirs.push(home.join(".local").join("bin"));
        dirs.push(home.join(".cargo").join("bin"));
        dirs.push(home.join(".npm-global").join("bin"));
        dirs.push(home.join(".volta").join("bin"));
        dirs.push(home.join(".bun").join("bin"));
        dirs.push(home.join(".asdf").join("shims"));
        dirs.push(home.join(".grok").join("bin"));
        dirs.push(home.join("scoop").join("shims"));
    }

    #[cfg(target_os = "macos")]
    {
        dirs.push(PathBuf::from("/opt/homebrew/bin"));
        dirs.push(PathBuf::from("/usr/local/bin"));
    }

    #[cfg(windows)]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            dirs.push(PathBuf::from(appdata).join("npm"));
        }
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            let l = PathBuf::from(local);
            dirs.push(l.join("Programs").join("nodejs"));
            dirs.push(l.join("pnpm"));
            dirs.push(l.join("Yarn").join("bin"));
            dirs.push(l.join("hermes").join("bin"));
            dirs.push(l.join("agy").join("bin"));
            dirs.push(l.join("Microsoft").join("WinGet").join("Links"));
        }
        if let Ok(prog_data) = std::env::var("ProgramData") {
            dirs.push(PathBuf::from(prog_data).join("chocolatey").join("bin"));
        }
    }

    // 去重并保持顺序
    let mut seen = HashSet::new();
    dirs.into_iter()
        .filter(|d| !d.as_os_str().is_empty() && seen.insert(d.clone()))
        .collect()
}

fn candidate_filenames(base: &str) -> Vec<String> {
    #[cfg(windows)]
    {
        vec![
            format!("{base}.cmd"),
            format!("{base}.exe"),
            format!("{base}.bat"),
        ]
    }
    #[cfg(not(windows))]
    {
        vec![base.to_string()]
    }
}

fn is_windows_system_dir(dir: &Path) -> bool {
    #[cfg(windows)]
    {
        let lower = dir.to_string_lossy().to_ascii_lowercase().replace('/', "\\");
        lower.contains("\\windows\\system32")
            || lower.contains("\\windows\\syswow64")
            || lower.ends_with("\\windows")
    }
    #[cfg(not(windows))]
    {
        let _ = dir;
        false
    }
}

fn is_dynamic_acp_binary(path: &Path) -> Option<String> {
    let fname = path.file_name()?.to_string_lossy();
    let lower = fname.to_ascii_lowercase();
    #[cfg(windows)]
    let stem = if let Some(s) = lower.strip_suffix(".exe") {
        s
    } else if let Some(s) = lower.strip_suffix(".cmd") {
        s
    } else if let Some(s) = lower.strip_suffix(".bat") {
        s
    } else {
        return None;
    };
    #[cfg(not(windows))]
    let stem = lower.as_str();

    if stem.ends_with("-acp") || stem.ends_with("_acp") {
        Some(stem.to_string())
    } else {
        None
    }
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// 在指定目录列表中扫描已知的 ACP 本地智能体，并动态发现 `*-acp` / `*-acp-proxy` 可执行文件。
pub fn discover_acp_agents_in_dirs(dirs: &[PathBuf]) -> Vec<DiscoveredAcpAgent> {
    let mut found = Vec::new();
    let mut seen_ids = HashSet::new();
    let mut seen_stems = HashSet::new();

    for spec in KNOWN_AGENTS {
        'spec_loop: for dir in dirs {
            if is_windows_system_dir(dir) {
                continue;
            }
            for bin in spec.binaries {
                for fname in candidate_filenames(bin) {
                    let full = dir.join(&fname);
                    if is_executable_file(&full) && seen_ids.insert(spec.id.to_string()) {
                        seen_stems.insert(bin.to_ascii_lowercase());
                        found.push(DiscoveredAcpAgent {
                            id: spec.id.to_string(),
                            name: spec.name.to_string(),
                            command: full.to_string_lossy().into_owned(),
                            args: spec.args.iter().map(|s| s.to_string()).collect(),
                            source: dir.to_string_lossy().into_owned(),
                        });
                        break 'spec_loop;
                    }
                }
            }
        }
    }

    // 动态发现第三方 *-acp / *_acp / *-acp-proxy 可执行文件
    for dir in dirs {
        if is_windows_system_dir(dir) {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let full = entry.path();
            let Some(stem) = is_dynamic_acp_binary(&full) else {
                continue;
            };
            if seen_stems.contains(&stem) || !is_executable_file(&full) {
                continue;
            }
            seen_stems.insert(stem.clone());
            let id = stem.clone();
            if seen_ids.insert(id.clone()) {
                found.push(DiscoveredAcpAgent {
                    id,
                    name: format!("{stem} (Auto-discovered)"),
                    command: full.to_string_lossy().into_owned(),
                    args: Vec::new(),
                    source: dir.to_string_lossy().into_owned(),
                });
            }
        }
    }

    found
}

/// 按 ACP 智能体 ID 或可执行文件名返回内置模型预设列表（首项始终为 `"default"`）。
pub fn built_in_models_for_agent(agent_id_or_cmd: &str) -> Vec<String> {
    let key = agent_id_or_cmd.to_ascii_lowercase();
    let presets: &[&str] = if key.contains("gemini") {
        &["default", "gemini-2.5-pro", "gemini-2.5-flash", "gemini-2.0-flash"]
    } else if key.contains("claude") {
        &[
            "default",
            "claude-sonnet-4-20250514",
            "claude-opus-4-20250514",
            "claude-3-5-haiku-20241022",
        ]
    } else if key.contains("codex") {
        &["default", "o4-mini", "o3", "gpt-4.1", "gpt-4o"]
    } else if key.contains("qwen") {
        &["default", "qwen3-coder-plus", "qwen2.5-coder-32b-instruct"]
    } else if key.contains("kimi") {
        &["default", "kimi-k2", "moonshot-v1-128k"]
    } else if key.contains("opencode") {
        &[
            "default",
            "anthropic/claude-sonnet-4-20250514",
            "openai/gpt-4.1",
            "google/gemini-2.5-pro",
        ]
    } else if key.contains("goose") {
        &["default", "claude-sonnet-4-20250514", "gpt-4.1", "gemini-2.5-pro"]
    } else {
        &["default", "gpt-4.1", "claude-sonnet-4-20250514", "gemini-2.5-pro"]
    };
    presets.iter().map(|s| s.to_string()).collect()
}

/// 当用户选择了非 `"default"` 内置模型且参数中未显式包含 `--model` / `-m` 时，
/// 自动向启动参数追加 `--model <model>`。
pub fn build_effective_acp_args(base_args: &[String], model: &str) -> Vec<String> {
    let mut out = base_args.to_vec();
    let trimmed = model.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("default") {
        return out;
    }
    let has_model_flag = out
        .iter()
        .any(|a| a == "--model" || a == "-m" || a.starts_with("--model="));
    if !has_model_flag {
        out.push("--model".to_string());
        out.push(trimmed.to_string());
    }
    out
}

/// 自动发现本机已安装的 ACP 协议智能体（Windows / macOS / Linux 通用）。
pub fn discover_acp_agents() -> Vec<DiscoveredAcpAgent> {
    discover_acp_agents_in_dirs(&candidate_search_dirs())
}

/// 将单条 ACP `session/update` 通知中的文本增量抽取出来。
pub fn extract_acp_update_text(msg: &Value) -> Option<String> {
    if msg.get("method").and_then(Value::as_str) != Some("session/update") {
        return None;
    }
    let update = msg.get("params")?.get("update")?;
    let kind = update.get("sessionUpdate").and_then(Value::as_str).unwrap_or("");
    if kind != "agent_message_chunk" && kind != "agent_message" {
        return None;
    }
    if let Some(text) = update.get("content").and_then(|c| c.get("text")).and_then(Value::as_str) {
        return Some(text.to_string());
    }
    if let Some(text) = update.get("content").and_then(Value::as_str) {
        return Some(text.to_string());
    }
    None
}

async fn send_jsonrpc(
    stdin: &mut tokio::process::ChildStdin,
    payload: &Value,
) -> Result<(), String> {
    let mut line = serde_json::to_string(payload).map_err(|e| format!("JSON encode: {e}"))?;
    line.push('\n');
    stdin
        .write_all(line.as_bytes())
        .await
        .map_err(|e| format!("ACP stdin write failed: {e}"))?;
    stdin
        .flush()
        .await
        .map_err(|e| format!("ACP stdin flush failed: {e}"))?;
    Ok(())
}

async fn read_until_response(
    reader: &mut BufReader<tokio::process::ChildStdout>,
    target_id: u64,
    timeout: Duration,
    mut on_update: Option<&mut String>,
) -> Result<Value, String> {
    let deadline = tokio::time::Instant::now() + timeout;
    let mut line = String::new();
    loop {
        line.clear();
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err("ACP agent timed out waiting for response".to_string());
        }
        let n = tokio::time::timeout(remaining, reader.read_line(&mut line))
            .await
            .map_err(|_| "ACP agent timed out waiting for response".to_string())?
            .map_err(|e| format!("ACP stdout read failed: {e}"))?;
        if n == 0 {
            return Err("ACP agent exited unexpectedly (EOF)".to_string());
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
            // 忽略非 JSON 日志行（部分 CLI 会向 stdout 打调试信息）
            continue;
        };
        if let Some(buf) = on_update.as_deref_mut() {
            if let Some(chunk) = extract_acp_update_text(&val) {
                buf.push_str(&chunk);
            }
        }
        if val.get("id").and_then(Value::as_u64) == Some(target_id) {
            if let Some(err) = val.get("error") {
                return Err(format!("ACP error: {err}"));
            }
            return Ok(val);
        }
    }
}

/// 通过 ACP `session/new` 协议响应发现到的单个模型描述。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveredAcpModel {
    pub id: String,
    pub name: String,
}

/// ACP `session/new` 模型与思考强度列表发现结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcpModelDiscovery {
    pub models: Vec<DiscoveredAcpModel>,
    pub current_model_id: Option<String>,
    /// 思考强度 / Reasoning effort 选项（若协议返回）
    pub reasoning_options: Vec<String>,
    pub current_reasoning: Option<String>,
    /// `"configOptions"` | `"models"` | `"empty"`
    pub source: String,
}

fn push_model_entry(out: &mut Vec<DiscoveredAcpModel>, seen: &mut HashSet<String>, entry: &Value) {
    let id = entry
        .get("modelId")
        .or_else(|| entry.get("value"))
        .or_else(|| entry.get("id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if id.is_empty() || !seen.insert(id.to_string()) {
        return;
    }
    let name = entry
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(id)
        .to_string();
    out.push(DiscoveredAcpModel {
        id: id.to_string(),
        name,
    });
}

fn is_reasoning_option_name(id: &str, cat: &str) -> bool {
    let id_l = id.to_ascii_lowercase();
    let cat_l = cat.to_ascii_lowercase();
    id_l.contains("reason")
        || id_l.contains("think")
        || id_l.contains("thought")
        || id_l.contains("effort")
        || cat_l.contains("reason")
        || cat_l.contains("think")
        || cat_l.contains("thought")
        || cat_l.contains("effort")
}

fn find_reasoning_config_option_id(result: &Value) -> Option<String> {
    let opts = result.get("configOptions")?.as_array()?;
    for opt in opts {
        let id = opt.get("id").and_then(Value::as_str).unwrap_or("");
        let cat = opt.get("category").and_then(Value::as_str).unwrap_or("");
        if is_reasoning_option_name(id, cat) {
            return Some(id.to_string());
        }
    }
    None
}

fn extract_reasoning_options(result: &Value) -> (Vec<String>, Option<String>) {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut current = None;
    if let Some(opts) = result.get("configOptions").and_then(Value::as_array) {
        for opt in opts {
            let id = opt.get("id").and_then(Value::as_str).unwrap_or("");
            let cat = opt.get("category").and_then(Value::as_str).unwrap_or("");
            if !is_reasoning_option_name(id, cat) {
                continue;
            }
            current = opt
                .get("currentValue")
                .and_then(Value::as_str)
                .map(|s| s.to_string());
            if let Some(arr) = opt.get("options").and_then(Value::as_array) {
                for entry in arr {
                    let val = entry
                        .get("value")
                        .or_else(|| entry.get("id"))
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .unwrap_or("");
                    if !val.is_empty() && seen.insert(val.to_string()) {
                        out.push(val.to_string());
                    }
                }
            }
            break;
        }
    }
    (out, current)
}

/// 解析 ACP `session/new` 的 `result` 字段，抽取模型列表（兼容 `configOptions` 与 `models.availableModels`）。
pub fn parse_session_new_models(result: &Value) -> AcpModelDiscovery {
    let mut models = Vec::new();
    let mut seen = HashSet::new();
    let (reasoning_options, current_reasoning) = extract_reasoning_options(result);

    // 1. OpenCode / 标准 ACP configOptions: [{ id: "model" | category: "model", currentValue, options: [...] }]
    if let Some(opts) = result.get("configOptions").and_then(Value::as_array) {
        for opt in opts {
            let id = opt.get("id").and_then(Value::as_str).unwrap_or("");
            let cat = opt.get("category").and_then(Value::as_str).unwrap_or("");
            if id.eq_ignore_ascii_case("model") || cat.eq_ignore_ascii_case("model") {
                let current = opt
                    .get("currentValue")
                    .and_then(Value::as_str)
                    .map(|s| s.to_string());
                if let Some(arr) = opt.get("options").and_then(Value::as_array) {
                    for entry in arr {
                        if let Some(group_opts) = entry.get("options").and_then(Value::as_array) {
                            for sub in group_opts {
                                push_model_entry(&mut models, &mut seen, sub);
                            }
                        } else {
                            push_model_entry(&mut models, &mut seen, entry);
                        }
                    }
                }
                if !models.is_empty() {
                    return AcpModelDiscovery {
                        models,
                        current_model_id: current,
                        reasoning_options,
                        current_reasoning,
                        source: "configOptions".to_string(),
                    };
                }
            }
        }
    }

    // 2. Hermes / Claude / Codex 风格: result.models.availableModels + currentModelId
    if let Some(models_obj) = result.get("models") {
        let current = models_obj
            .get("currentModelId")
            .and_then(Value::as_str)
            .map(|s| s.to_string());
        if let Some(arr) = models_obj.get("availableModels").and_then(Value::as_array) {
            for entry in arr {
                push_model_entry(&mut models, &mut seen, entry);
            }
        }
        if !models.is_empty() {
            return AcpModelDiscovery {
                models,
                current_model_id: current,
                reasoning_options,
                current_reasoning,
                source: "models".to_string(),
            };
        }
    }

    // 3. 兜底：顶层 availableModels
    if let Some(arr) = result.get("availableModels").and_then(Value::as_array) {
        for entry in arr {
            push_model_entry(&mut models, &mut seen, entry);
        }
        if !models.is_empty() {
            return AcpModelDiscovery {
                models,
                current_model_id: None,
                reasoning_options,
                current_reasoning,
                source: "models".to_string(),
            };
        }
    }

    AcpModelDiscovery {
        models,
        current_model_id: None,
        reasoning_options,
        current_reasoning,
        source: "empty".to_string(),
    }
}

fn find_model_config_option_id(result: &Value) -> Option<String> {
    let opts = result.get("configOptions")?.as_array()?;
    for opt in opts {
        let id = opt.get("id").and_then(Value::as_str).unwrap_or("");
        let cat = opt.get("category").and_then(Value::as_str).unwrap_or("");
        if id.eq_ignore_ascii_case("model") || cat.eq_ignore_ascii_case("model") {
            return Some(id.to_string());
        }
    }
    None
}

fn spawn_acp_process(command: &str, args: &[String], cwd: Option<&Path>) -> Result<tokio::process::Child, String> {
    let mut proc_cmd = Command::new(command);
    proc_cmd
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(dir) = cwd {
        proc_cmd.current_dir(dir);
    }
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        proc_cmd.creation_flags(CREATE_NO_WINDOW);
    }
    proc_cmd
        .spawn()
        .map_err(|e| format!("Failed to start ACP agent '{command}': {e}"))
}

/// 通过 ACP 协议（`initialize` → `session/new`）动态发现本地智能体支持的模型列表。
pub async fn discover_acp_models(
    command: &str,
    args: &[String],
    cwd: Option<&Path>,
) -> Result<AcpModelDiscovery, String> {
    let cmd_trimmed = command.trim();
    if cmd_trimmed.is_empty() {
        return Err("Empty ACP command".to_string());
    }
    let mut child = spawn_acp_process(cmd_trimmed, args, cwd)?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| "ACP stdin unavailable".to_string())?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "ACP stdout unavailable".to_string())?;
    let mut reader = BufReader::new(stdout);

    let result = async {
        let init_req = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": 1,
                "clientCapabilities": {},
                "clientInfo": {
                    "name": "tether",
                    "version": env!("CARGO_PKG_VERSION"),
                }
            }
        });
        send_jsonrpc(&mut stdin, &init_req).await?;
        let _ = read_until_response(&mut reader, 1, Duration::from_secs(15), None).await?;

        let cwd_str = cwd
            .map(|p| p.to_string_lossy().into_owned())
            .or_else(|| {
                std::env::current_dir()
                    .ok()
                    .map(|p| p.to_string_lossy().into_owned())
            })
            .unwrap_or_else(|| ".".to_string());
        let new_req = json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "session/new",
            "params": {
                "cwd": cwd_str,
                "mcpServers": [],
            }
        });
        send_jsonrpc(&mut stdin, &new_req).await?;
        let new_resp = read_until_response(&mut reader, 2, Duration::from_secs(20), None).await?;
        let empty = Value::Null;
        let res = new_resp.get("result").unwrap_or(&empty);
        Ok(parse_session_new_models(res))
    }
    .await;

    let _ = child.kill().await;
    result
}

/// 通过本地 ACP 智能体（stdio JSON-RPC 2.0）发送问题并解析回复。
pub async fn ask_acp_agent(
    command: &str,
    args: &[String],
    cwd: Option<&Path>,
    prompt: &str,
    shell_hint: &str,
    custom_system_prompt: &str,
) -> Result<AiReply, String> {
    ask_acp_agent_with_model(
        command,
        args,
        None,
        None,
        cwd,
        prompt,
        shell_hint,
        custom_system_prompt,
    )
    .await
}

/// 通过本地 ACP 智能体提问，并在 `session/new` 后通过 ACP 协议切换模型与思考强度。
pub async fn ask_acp_agent_with_model(
    command: &str,
    args: &[String],
    model_id: Option<&str>,
    reasoning_effort: Option<&str>,
    cwd: Option<&Path>,
    prompt: &str,
    shell_hint: &str,
    custom_system_prompt: &str,
) -> Result<AiReply, String> {
    let cmd_trimmed = command.trim();
    if cmd_trimmed.is_empty() {
        return Err(
            "No local ACP agent configured. Click 'Rescan' in AI Settings to discover installed agents."
                .to_string(),
        );
    }

    let mut child = spawn_acp_process(cmd_trimmed, args, cwd)?;

    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| "ACP stdin unavailable".to_string())?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "ACP stdout unavailable".to_string())?;
    let mut reader = BufReader::new(stdout);

    let result = async {
        // 1. initialize
        let init_req = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": 1,
                "clientCapabilities": {},
                "clientInfo": {
                    "name": "tether",
                    "version": env!("CARGO_PKG_VERSION"),
                }
            }
        });
        send_jsonrpc(&mut stdin, &init_req).await?;
        let _ = read_until_response(&mut reader, 1, Duration::from_secs(15), None).await?;

        // 2. session/new
        let cwd_str = cwd
            .map(|p| p.to_string_lossy().into_owned())
            .or_else(|| {
                std::env::current_dir()
                    .ok()
                    .map(|p| p.to_string_lossy().into_owned())
            })
            .unwrap_or_else(|| ".".to_string());
        let new_req = json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "session/new",
            "params": {
                "cwd": cwd_str,
                "mcpServers": [],
            }
        });
        send_jsonrpc(&mut stdin, &new_req).await?;
        let new_resp = read_until_response(&mut reader, 2, Duration::from_secs(20), None).await?;
        let new_result = new_resp.get("result");
        let session_id = new_result
            .and_then(|r| r.get("sessionId"))
            .and_then(Value::as_str)
            .ok_or_else(|| "ACP session/new response missing sessionId".to_string())?
            .to_string();

        // 2.5. 若用户指定了非 default 模型，优先通过 ACP 协议切换模型
        if let Some(target_model) = model_id
            .map(str::trim)
            .filter(|m| !m.is_empty() && !m.eq_ignore_ascii_case("default"))
        {
            if let Some(cfg_id) = new_result.and_then(find_model_config_option_id) {
                let set_req = json!({
                    "jsonrpc": "2.0",
                    "id": 99,
                    "method": "session/set_config_option",
                    "params": {
                        "sessionId": session_id,
                        "configId": cfg_id,
                        "value": target_model,
                    }
                });
                if send_jsonrpc(&mut stdin, &set_req).await.is_ok() {
                    let _ = read_until_response(&mut reader, 99, Duration::from_secs(10), None).await;
                }
            } else if new_result.and_then(|r| r.get("models")).is_some() {
                let set_req = json!({
                    "jsonrpc": "2.0",
                    "id": 99,
                    "method": "session/set_model",
                    "params": {
                        "sessionId": session_id,
                        "modelId": target_model,
                    }
                });
                if send_jsonrpc(&mut stdin, &set_req).await.is_ok() {
                    let _ = read_until_response(&mut reader, 99, Duration::from_secs(10), None).await;
                }
            }
        }

        // 2.6. 若用户指定了非 default 思考强度，尝试通过 session/set_config_option 设置
        if let Some(target_effort) = reasoning_effort
            .map(str::trim)
            .filter(|e| !e.is_empty() && !e.eq_ignore_ascii_case("default"))
        {
            if let Some(cfg_id) = new_result.and_then(find_reasoning_config_option_id) {
                let set_req = json!({
                    "jsonrpc": "2.0",
                    "id": 98,
                    "method": "session/set_config_option",
                    "params": {
                        "sessionId": session_id,
                        "configId": cfg_id,
                        "value": target_effort,
                    }
                });
                if send_jsonrpc(&mut stdin, &set_req).await.is_ok() {
                    let _ = read_until_response(&mut reader, 98, Duration::from_secs(10), None).await;
                }
            }
        }

        // 3. session/prompt
        let sys_prompt = if custom_system_prompt.trim().is_empty() {
            build_system_prompt(shell_hint)
        } else {
            custom_system_prompt.trim().to_string()
        };
        let full_prompt = format!("{sys_prompt}\n\n---\n\n{prompt}");
        let prompt_req = json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "session/prompt",
            "params": {
                "sessionId": session_id,
                "prompt": [
                    { "type": "text", "text": full_prompt }
                ]
            }
        });
        send_jsonrpc(&mut stdin, &prompt_req).await?;

        let mut acc = String::new();
        let resp =
            read_until_response(&mut reader, 3, Duration::from_secs(120), Some(&mut acc)).await?;
        if acc.trim().is_empty() {
            // 兜底：若实现把文本放在最终 result.text / result.message 中
            if let Some(t) = resp
                .get("result")
                .and_then(|r| r.get("text").or_else(|| r.get("output")))
                .and_then(Value::as_str)
            {
                acc = t.to_string();
            }
        }
        if acc.trim().is_empty() {
            return Err("ACP agent returned an empty response".to_string());
        }
        Ok(parse_agent_reply(&acc))
    }
    .await;

    let _ = child.kill().await;
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_acp_update_text_parses_chunk_and_ignores_other_methods() {
        let chunk = json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {
                "sessionId": "s1",
                "update": {
                    "sessionUpdate": "agent_message_chunk",
                    "content": { "type": "text", "text": "Hello ACP" }
                }
            }
        });
        assert_eq!(extract_acp_update_text(&chunk).as_deref(), Some("Hello ACP"));

        let tool_call = json!({
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {
                "update": {
                    "sessionUpdate": "tool_call",
                    "content": { "text": "ignored" }
                }
            }
        });
        assert_eq!(extract_acp_update_text(&tool_call), None);
    }

    #[test]
    fn discover_acp_agents_finds_mock_binary_in_temp_dir() {
        let tmp = std::env::temp_dir().join(format!("tether-acp-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        let bin_name = if cfg!(windows) {
            "gemini.cmd"
        } else {
            "gemini"
        };
        let bin_path = tmp.join(bin_name);
        std::fs::write(&bin_path, "echo ok").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = std::fs::metadata(&bin_path).unwrap().permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&bin_path, perms).unwrap();
        }

        let found = discover_acp_agents_in_dirs(&[tmp.clone()]);
        let _ = std::fs::remove_dir_all(&tmp);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, "gemini-acp");
        assert_eq!(found[0].args, vec!["--experimental-acp"]);
    }

    #[test]
    fn built_in_models_and_effective_args() {
        let gemini_models = built_in_models_for_agent("gemini.cmd");
        assert_eq!(gemini_models[0], "default");
        assert!(gemini_models.iter().any(|m| m == "gemini-2.5-pro"));

        let base = vec!["--experimental-acp".to_string()];
        assert_eq!(build_effective_acp_args(&base, "default"), base);
        assert_eq!(
            build_effective_acp_args(&base, "gemini-2.5-pro"),
            vec!["--experimental-acp", "--model", "gemini-2.5-pro"]
        );
        let with_flag = vec!["--model".to_string(), "custom".to_string()];
        assert_eq!(build_effective_acp_args(&with_flag, "gemini-2.5-pro"), with_flag);
    }

    #[test]
    fn parse_session_new_models_supports_config_options_and_models_object() {
        let opencode = json!({
            "sessionId": "s1",
            "configOptions": [{
                "id": "model",
                "category": "model",
                "type": "select",
                "currentValue": "minimax-cn/MiniMax-M4",
                "options": [
                    { "value": "minimax-cn/MiniMax-M4", "name": "MiniMax M4" },
                    { "value": "openai/gpt-4.1", "name": "GPT 4.1" }
                ]
            }]
        });
        let d1 = parse_session_new_models(&opencode);
        assert_eq!(d1.source, "configOptions");
        assert_eq!(d1.current_model_id.as_deref(), Some("minimax-cn/MiniMax-M4"));
        assert_eq!(d1.models.len(), 2);
        assert_eq!(d1.models[1].id, "openai/gpt-4.1");

        let hermes = json!({
            "models": {
                "currentModelId": "deepseek:deepseek-v4-pro",
                "availableModels": [
                    { "modelId": "deepseek:deepseek-v4-pro", "name": "DeepSeek Pro" },
                    { "modelId": "minimax-cn:MiniMax-M3", "name": "MiniMax M3" }
                ]
            }
        });
        let d2 = parse_session_new_models(&hermes);
        assert_eq!(d2.source, "models");
        assert_eq!(d2.current_model_id.as_deref(), Some("deepseek:deepseek-v4-pro"));
        assert_eq!(d2.models.len(), 2);
    }
}
