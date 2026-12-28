//! 全局配置 + 连接配置持久化。

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::connection::ConnectionProfile;
use crate::ssh::AuthMethod;

/// 获取配置目录路径。
pub fn config_dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("tether")
}

/// 获取连接配置文件路径。
pub fn connections_path() -> PathBuf {
    config_dir().join("connections.toml")
}

/// 全局配置。
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Config {
    #[serde(default)]
    pub connections: Vec<ConnectionEntry>,
    #[serde(default)]
    pub appearance: AppearanceConfig,
    #[serde(default)]
    pub ai: AiConfig,
}

/// AI 助手与终端 Agent 配置（支持 OpenAI 兼容接口与 Anthropic Claude 原生协议）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiConfig {
    /// 协议后端："openai" | "anthropic"
    #[serde(default = "default_ai_provider")]
    pub provider: String,
    /// API 基地址（例如 `https://api.openai.com/v1`、`https://api.deepseek.com/v1`、`https://api.anthropic.com/v1`）
    #[serde(default = "default_ai_base_url")]
    pub base_url: String,
    /// 模型名称
    #[serde(default = "default_ai_model")]
    pub model: String,
    /// AES-256-GCM 加密后的 API Key（十六进制字符串，由 `vault::encrypt` 生成）
    #[serde(default)]
    pub api_key_encrypted: String,
    /// Ask 时自动附加的终端最近上下文行数（0 = 不附带终端上下文，默认 50，上限 500）
    #[serde(default = "default_ai_context_lines")]
    pub context_lines: usize,
    /// 采样温度（0.0 ~ 2.0，默认 0.2）
    #[serde(default = "default_ai_temperature")]
    pub temperature: f32,
    /// 最大输出 token 数（64 ~ 16384，默认 2048）
    #[serde(default = "default_ai_max_tokens")]
    pub max_tokens: u32,
    /// 可选自定义系统提示词（留空使用内置终端 Agent 提示词）
    #[serde(default)]
    pub system_prompt: String,
    /// 智能体模式：`"api"`（默认远程 HTTP API）| `"acp"`（本地 ACP 协议智能体）
    #[serde(default = "default_ai_agent_mode")]
    pub agent_mode: String,
    /// 本地 ACP 智能体可执行文件路径
    #[serde(default)]
    pub acp_command: String,
    /// 本地 ACP 智能体启动参数
    #[serde(default)]
    pub acp_args: Vec<String>,
    /// 本地 ACP 智能体选中的模型（`"default"` 或为空表示使用智能体默认模型）
    #[serde(default)]
    pub acp_model: String,
    /// 本地 ACP 智能体思考强度 / Reasoning Effort（`"default"` | `"low"` | `"medium"` | `"high"` | `"xhigh"`）
    #[serde(default)]
    pub acp_reasoning_effort: String,
}

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            provider: default_ai_provider(),
            base_url: default_ai_base_url(),
            model: default_ai_model(),
            api_key_encrypted: String::new(),
            context_lines: default_ai_context_lines(),
            temperature: default_ai_temperature(),
            max_tokens: default_ai_max_tokens(),
            system_prompt: String::new(),
            agent_mode: default_ai_agent_mode(),
            acp_command: String::new(),
            acp_args: Vec::new(),
            acp_model: String::new(),
            acp_reasoning_effort: String::new(),
        }
    }
}

fn default_ai_agent_mode() -> String {
    "api".to_string()
}

fn default_ai_context_lines() -> usize {
    50
}
fn default_ai_temperature() -> f32 {
    0.2
}
fn default_ai_max_tokens() -> u32 {
    2048
}

fn default_ai_provider() -> String {
    "openai".to_string()
}
fn default_ai_base_url() -> String {
    "https://api.openai.com/v1".to_string()
}
fn default_ai_model() -> String {
    "gpt-4o-mini".to_string()
}

/// 外观设置。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppearanceConfig {
    /// 主题名称: "dark" | "light" | "solarized_dark"
    #[serde(default = "default_theme")]
    pub theme: String,
    /// 字号
    #[serde(default = "default_font_size")]
    pub font_size: f32,
    /// 滚动速度（行/次）
    #[serde(default = "default_scroll_speed")]
    pub scroll_speed: usize,
    /// 窗口透明度：0.0=完全透明, 1.0=不透明。默认 1.0
    #[serde(default = "default_opacity")]
    pub opacity: f32,
    /// 窗口毛玻璃背景材质："none" | "acrylic" | "mica"。默认 "acrylic"
    #[serde(default = "default_backdrop")]
    pub backdrop: String,
    /// ASCII 字体族名（系统已安装的字体）。默认 "Cascadia Mono"，
    /// 若系统未安装则 cosmic-text 自动 fallback 到任意 monospace 字体。
    /// 典型候选：Cascadia Mono / Consolas / Menlo / DejaVu Sans Mono / Liberation Mono
    #[serde(default = "default_ascii_font")]
    pub ascii_font: String,
    /// CJK 字体族名。默认 "Microsoft YaHei UI"（Windows 自带），
    /// 跨平台候选：PingFang SC / Noto Sans CJK SC / Hiragino Sans GB / WenQuanYi Micro Hei
    #[serde(default = "default_cjk_font")]
    pub cjk_font: String,
    /// 自定义窗口底色 `#RRGGBB`。空字符串表示跟随主题 default_bg。
    #[serde(default)]
    pub bg_color: String,
    /// 自定义终端默认字体颜色 `#RRGGBB`。空字符串表示跟随主题 default_fg。
    #[serde(default)]
    pub fg_color: String,
}

impl Default for AppearanceConfig {
    fn default() -> Self {
        Self {
            theme: default_theme(),
            font_size: default_font_size(),
            scroll_speed: default_scroll_speed(),
            opacity: default_opacity(),
            backdrop: default_backdrop(),
            ascii_font: default_ascii_font(),
            cjk_font: default_cjk_font(),
            bg_color: String::new(),
            fg_color: String::new(),
        }
    }
}

fn default_theme() -> String {
    "dark".to_string()
}
fn default_font_size() -> f32 {
    16.0
}
fn default_scroll_speed() -> usize {
    0
} // 0 = 按一屏（grid.rows）
fn default_opacity() -> f32 {
    1.0
}
fn default_backdrop() -> String {
    "acrylic".to_string()
}
fn default_ascii_font() -> String {
    #[cfg(windows)]
    {
        "Cascadia Mono".to_string()
    }
    #[cfg(target_os = "macos")]
    {
        "Menlo".to_string()
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        "DejaVu Sans Mono".to_string()
    }
}
fn default_cjk_font() -> String {
    #[cfg(windows)]
    {
        "Microsoft YaHei UI".to_string()
    }
    #[cfg(target_os = "macos")]
    {
        "PingFang SC".to_string()
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        "Noto Sans CJK SC".to_string()
    }
}

/// 持久化的连接条目。
///
/// `password` 字段存储 **AES-GCM 加密后的 hex 字符串**（非明文）。
/// 加密/解密由 `crate::vault` 模块处理，master key 存储在
/// `~/.config/tether/master.key`。
/// `None` 表示未保存密码（连接时需要用户手动输入）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectionEntry {
    pub name: String,
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,
    pub user: String,
    #[serde(default)]
    pub key_file: Option<String>,
    /// 加密后的密码（AES-GCM hex）。`None` 表示未保存。
    #[serde(default)]
    pub password: Option<String>,
}

fn default_port() -> u16 {
    22
}

impl ConnectionEntry {
    /// 转换为 ConnectionProfile（解密密码）。
    /// 如果解密失败（master key 丢失/损坏），回退到空密码。
    pub fn to_profile(&self) -> ConnectionProfile {
        let auth = if let Some(ref key) = self.key_file {
            AuthMethod::KeyFile(PathBuf::from(key))
        } else if let Some(ref encrypted) = self.password {
            // 尝试解密；失败则用空密码（用户需手动重新输入）
            match crate::vault::decrypt_password(encrypted) {
                Ok(pw) => AuthMethod::Password(pw),
                Err(e) => {
                    tracing::warn!("failed to decrypt password for {}: {}", self.name, e);
                    AuthMethod::Password(String::new())
                }
            }
        } else {
            AuthMethod::Password(String::new())
        };
        ConnectionProfile {
            name: self.name.clone(),
            host: self.host.clone(),
            port: self.port,
            user: self.user.clone(),
            auth,
        }
    }

    /// 从明文密码创建 ConnectionEntry（加密后存储）。
    /// 如果 password 为空，则不存储密码。
    pub fn from_credentials(
        name: String,
        host: String,
        port: u16,
        user: String,
        key_file: Option<String>,
        password: Option<String>,
    ) -> Self {
        let encrypted_password = password.and_then(|pw| {
            if pw.is_empty() {
                None
            } else {
                match crate::vault::encrypt_password(&pw) {
                    Ok(enc) => Some(enc),
                    Err(e) => {
                        tracing::warn!("failed to encrypt password for {}: {}", name, e);
                        None
                    }
                }
            }
        });
        Self {
            name,
            host,
            port,
            user,
            key_file,
            password: encrypted_password,
        }
    }
}

impl Config {
    /// 从文件加载配置。
    pub fn load() -> Self {
        let path = connections_path();
        if path.exists() {
            match std::fs::read_to_string(&path) {
                Ok(content) => toml::from_str(&content).unwrap_or_default(),
                Err(_) => Self::default(),
            }
        } else {
            Self::default()
        }
    }

    /// 严格加载配置（用于热重载，TOML 语法错误时返回 Err 而不吞错回退默认值）。
    pub fn load_strict() -> anyhow::Result<Self> {
        let path = connections_path();
        let content = std::fs::read_to_string(&path)?;
        let cfg = toml::from_str::<Self>(&content)?;
        Ok(cfg)
    }

    /// 导出 SSH 连接列表到指定 TOML 文件（仅包含 `[[connections]]`，不覆盖外观设置）。
    pub fn export_connections_to(&self, path: &std::path::Path) -> anyhow::Result<usize> {
        #[derive(Serialize)]
        struct ConnectionsOnly<'a> {
            connections: &'a [ConnectionEntry],
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let payload = ConnectionsOnly {
            connections: &self.connections,
        };
        let content = toml::to_string_pretty(&payload)?;
        std::fs::write(path, content)?;
        Ok(self.connections.len())
    }

    /// 从 TOML 文件导入 SSH 连接列表并按 `(host, port, user)` 去重合并。
    /// 返回 `(added, updated)` 数量。
    pub fn import_connections_from(&mut self, path: &std::path::Path) -> anyhow::Result<(usize, usize)> {
        let content = std::fs::read_to_string(path)?;
        let parsed: Config = toml::from_str(&content)?;
        let mut added = 0usize;
        let mut updated = 0usize;
        for entry in parsed.connections {
            if let Some(existing) = self.connections.iter_mut().find(|c| {
                c.host == entry.host && c.port == entry.port && c.user == entry.user
            }) {
                *existing = entry;
                updated += 1;
            } else {
                self.connections.push(entry);
                added += 1;
            }
        }
        Ok((added, updated))
    }

    /// 保存配置到文件。
    pub fn save(&self) -> anyhow::Result<()> {
        let dir = config_dir();
        std::fs::create_dir_all(&dir)?;
        let path = connections_path();
        let content = toml::to_string_pretty(self)?;
        std::fs::write(path, content)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_and_import_connections_round_trip_and_dedup() {
        let tmp = std::env::temp_dir().join(format!(
            "tether-ssh-export-test-{}.toml",
            std::process::id()
        ));
        let mut src = Config::default();
        src.connections.push(ConnectionEntry::from_credentials(
            "web-prod".into(),
            "10.0.0.1".into(),
            22,
            "deploy".into(),
            Some("~/.ssh/id_ed25519".into()),
            None,
        ));
        let count = src.export_connections_to(&tmp).expect("export should succeed");
        assert_eq!(count, 1);

        let mut dst = Config::default();
        let (added, updated) = dst.import_connections_from(&tmp).expect("import should succeed");
        assert_eq!((added, updated), (1, 0));
        assert_eq!(dst.connections[0].name, "web-prod");

        // 再次导入同一条应触发更新而非重复追加
        let (added2, updated2) = dst.import_connections_from(&tmp).expect("re-import should succeed");
        assert_eq!((added2, updated2), (0, 1));
        assert_eq!(dst.connections.len(), 1);

        let _ = std::fs::remove_file(&tmp);
    }

    // ── Feature 2A: opacity 默认值 / 序列化 / 向后兼容 ─────────

    /// `AppearanceConfig::default()` 的 opacity 应为 1.0（不透明）。
    #[test]
    fn test_opacity_default_is_one() {
        let cfg = AppearanceConfig::default();
        assert!(
            (cfg.opacity - 1.0).abs() < f32::EPSILON,
            "default opacity should be 1.0, got {}",
            cfg.opacity
        );
    }

    /// opacity 字段能正确序列化到 TOML 并反序列化回来。
    /// 注：f32→TOML 可能写成 "0.699999988079071" 这种精度扩展形式，
    /// 这里用 round-trip 的值匹配来代替字面值匹配。
    #[test]
    fn test_opacity_serialize_deserialize_round_trip() {
        let cfg = AppearanceConfig {
            theme: "dark".to_string(),
            font_size: 18.0,
            scroll_speed: 5,
            opacity: 0.7,
            backdrop: "acrylic".to_string(),
            ascii_font: "Cascadia Mono".to_string(),
            cjk_font: "Microsoft YaHei UI".to_string(),
            bg_color: String::new(),
            fg_color: String::new(),
        };
        let s = toml::to_string(&cfg).expect("serialize");
        assert!(
            s.contains("opacity"),
            "TOML must contain opacity field: {}",
            s
        );

        let back: AppearanceConfig = toml::from_str(&s).expect("deserialize");
        // 接受 f32 精度误差（往返一次后 0.7 → 0.699999988079071 → 0.7 精度范围内）
        assert!(
            (back.opacity - 0.7).abs() < 1e-5,
            "round-trip opacity should preserve value, got {}",
            back.opacity
        );
        assert_eq!(back.theme, "dark");
        assert!((back.font_size - 18.0).abs() < f32::EPSILON);
    }

    /// 旧配置（无 opacity 字段）应能正常反序列化，opacity 走 default。
    /// 这是向后兼容的关键回归保护。
    #[test]
    fn test_opacity_old_config_compat() {
        let old_toml = r#"
            theme = "light"
            font_size = 20.0
            scroll_speed = 3
        "#;
        let cfg: AppearanceConfig =
            toml::from_str(old_toml).expect("old config without opacity should still parse");
        assert_eq!(cfg.theme, "light");
        assert!((cfg.font_size - 20.0).abs() < f32::EPSILON);
        assert!(
            (cfg.opacity - 1.0).abs() < f32::EPSILON,
            "missing opacity field should default to 1.0"
        );
    }

    /// 空 TOML（所有字段都缺失）也应能反序列化，所有字段走 default。
    #[test]
    fn test_empty_toml_uses_all_defaults() {
        let cfg: AppearanceConfig =
            toml::from_str("").expect("empty TOML should parse to default config");
        let default = AppearanceConfig::default();
        assert_eq!(cfg.theme, default.theme);
        assert!((cfg.font_size - default.font_size).abs() < f32::EPSILON);
        assert_eq!(cfg.scroll_speed, default.scroll_speed);
        assert!((cfg.opacity - default.opacity).abs() < f32::EPSILON);
    }

    /// opacity 接受部分字段缺失的 TOML。
    #[test]
    fn test_opacity_only_field() {
        let cfg: AppearanceConfig =
            toml::from_str("opacity = 0.5").expect("partial TOML should parse");
        assert!((cfg.opacity - 0.5).abs() < f32::EPSILON);
        // 其他字段走 default
        assert_eq!(cfg.theme, "dark");
        assert!((cfg.font_size - 16.0).abs() < f32::EPSILON);
    }

    /// scroll_speed 默认值应为 0（= 按一屏）。
    #[test]
    fn test_scroll_speed_default_is_zero() {
        let cfg = AppearanceConfig::default();
        assert_eq!(
            cfg.scroll_speed, 0,
            "scroll_speed default should be 0 (one screen), got {}",
            cfg.scroll_speed
        );
    }

    // ── ConnectionEntry: password 加密 ────────────────────────

    /// ConnectionEntry 应能序列化/反序列化 password 字段（加密 hex）
    #[test]
    fn test_connection_entry_password_round_trip() {
        let entry = ConnectionEntry::from_credentials(
            "test".to_string(),
            "example.com".to_string(),
            22,
            "alice".to_string(),
            None,
            Some("hunter2".to_string()),
        );
        assert!(
            entry.password.is_some(),
            "password should be encrypted and stored"
        );
        let stored = entry.password.as_ref().unwrap();
        assert_ne!(stored, "hunter2", "stored password must not be plaintext");

        let s = toml::to_string(&entry).expect("serialize");
        assert!(
            s.contains("password"),
            "TOML must contain password field: {}",
            s
        );

        let back: ConnectionEntry = toml::from_str(&s).expect("deserialize");
        assert_eq!(back.host, "example.com");
        assert_eq!(
            back.password, entry.password,
            "round-trip should preserve encrypted value"
        );

        let profile = back.to_profile();
        match profile.auth {
            AuthMethod::Password(p) => assert_eq!(p, "hunter2"),
            _ => panic!("expected Password auth"),
        }
    }

    /// ConnectionEntry 在旧 TOML（无 password / key_file 字段）应能解析
    #[test]
    fn test_connection_entry_old_toml_compat() {
        let old_toml = r#"
            name = "old-server"
            host = "old.example.com"
            port = 22
            user = "bob"
        "#;
        let entry: ConnectionEntry = toml::from_str(old_toml).expect("parse old entry");
        assert_eq!(entry.name, "old-server");
        assert_eq!(entry.password, None);
        assert_eq!(entry.key_file, None);
    }

    /// to_profile()：key_file 优先；否则解密 password；都没有则空 password
    #[test]
    fn test_to_profile_uses_key_file_or_password() {
        // key_file 优先
        let entry = ConnectionEntry {
            name: "n".to_string(),
            host: "h".to_string(),
            port: 22,
            user: "u".to_string(),
            key_file: Some("/tmp/id_rsa".to_string()),
            password: None,
        };
        let profile = entry.to_profile();
        assert!(
            matches!(profile.auth, AuthMethod::KeyFile(_)),
            "key_file 应优先于 password"
        );

        // password 解密
        let entry = ConnectionEntry::from_credentials(
            "n".to_string(),
            "h".to_string(),
            22,
            "u".to_string(),
            None,
            Some("secret".to_string()),
        );
        let profile = entry.to_profile();
        match profile.auth {
            AuthMethod::Password(p) => assert_eq!(p, "secret"),
            _ => panic!("expected Password auth"),
        }

        // 无密码
        let entry = ConnectionEntry {
            name: "n".to_string(),
            host: "h".to_string(),
            port: 22,
            user: "u".to_string(),
            key_file: None,
            password: None,
        };
        let profile = entry.to_profile();
        match profile.auth {
            AuthMethod::Password(p) => assert_eq!(p, ""),
            _ => panic!("expected empty Password auth"),
        }
    }

    #[test]
    fn test_ai_config_and_fg_color_round_trip_and_compat() {
        // 旧配置不含 ai 与 fg_color 时应自动填充默认值
        let old: Config = toml::from_str(
            "[appearance]\ntheme = \"tokyo_night\"\nfont_size = 15.0\n",
        )
        .expect("parse old config");
        assert_eq!(old.appearance.fg_color, "");
        assert_eq!(old.ai.provider, "openai");
        assert_eq!(old.ai.base_url, "https://api.openai.com/v1");
        assert_eq!(old.ai.model, "gpt-4o-mini");
        assert_eq!(old.ai.api_key_encrypted, "");

        // 完整往返序列化
        let mut cfg = Config::default();
        cfg.appearance.fg_color = "#73DACA".to_string();
        cfg.ai.provider = "anthropic".to_string();
        cfg.ai.base_url = "https://api.anthropic.com/v1".to_string();
        cfg.ai.model = "claude-sonnet-4-20250514".to_string();
        cfg.ai.api_key_encrypted = "deadbeef".to_string();

        let serialized = toml::to_string_pretty(&cfg).expect("serialize");
        let parsed: Config = toml::from_str(&serialized).expect("deserialize");
        assert_eq!(parsed.appearance.fg_color, "#73DACA");
        assert_eq!(parsed.ai.provider, "anthropic");
        assert_eq!(parsed.ai.base_url, "https://api.anthropic.com/v1");
        assert_eq!(parsed.ai.model, "claude-sonnet-4-20250514");
        assert_eq!(parsed.ai.api_key_encrypted, "deadbeef");
    }
}
