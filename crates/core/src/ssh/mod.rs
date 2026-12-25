//! SSH 客户端：russh 封装。
//!
//! 关键设计：`SshClient` 直接持有 `client::Handle<SshHandler>`（不 Arc 包装）。
//! 通道包装（`SshChannel`、`SfcpTransport`）通过 `Arc<SshClient>` 保活。
//! 多个通道可以在同一 SSH 连接上共存（每个 `channel_open_session` 调用仅需 `&Handle`）。

use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use async_trait::async_trait;
use russh::client::{self, Handle, Handler, Msg};
use russh::keys::key::PublicKey;
use russh::{Channel, Disconnect};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};

use crate::sfcp::SfcpTransport;
use crate::terminal::grid::Size;

/// SSH 认证方式。
#[derive(Clone, Debug)]
pub enum AuthMethod {
    Password(String),
    KeyFile(PathBuf),
}

/// SSH 连接配置。
#[derive(Clone, Debug)]
pub struct SshConfig {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub auth: AuthMethod,
}

impl SshConfig {
    pub fn new(host: impl Into<String>, user: impl Into<String>, auth: AuthMethod) -> Self {
        Self {
            host: host.into(),
            port: 22,
            user: user.into(),
            auth,
        }
    }

    pub fn port(mut self, port: u16) -> Self {
        self.port = port;
        self
    }
}

/// known_hosts 校验结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KnownHostStatus {
    /// 命中已知主机且公钥一致
    Matched,
    /// 命中主机但公钥不一致（潜在 MITM，必须拒绝）
    Mismatch,
    /// 未在 known_hosts 中找到该主机
    Unknown,
}

/// 格式化 OpenSSH 风格的 `host[:port]` 查找键。
fn known_hosts_host_key(host: &str, port: u16) -> String {
    if port == 22 {
        host.to_string()
    } else {
        format!("[{host}]:{port}")
    }
}

/// 在 known_hosts 文本内容中校验目标主机的 OpenSSH 公钥字符串（`<key-type> <base64>`）。
pub fn verify_host_key_against_entries(
    known_hosts_content: &str,
    host: &str,
    port: u16,
    server_key_openssh: &str,
) -> KnownHostStatus {
    let target = known_hosts_host_key(host, port);
    let server_parts: Vec<&str> = server_key_openssh.split_whitespace().collect();
    if server_parts.len() < 2 {
        return KnownHostStatus::Unknown;
    }
    let server_type = server_parts[0];
    let server_blob = server_parts[1];

    let mut saw_host_same_type = false;
    for raw_line in known_hosts_content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 3 {
            continue;
        }
        let hosts_field = parts[0];
        let entry_type = parts[1];
        let entry_blob = parts[2];

        // 跳过 hashed host（以 `|` 开头，如 `|1|...`）
        if hosts_field.starts_with('|') {
            continue;
        }
        let matches_host = hosts_field.split(',').any(|h| {
            h.eq_ignore_ascii_case(&target) || (port == 22 && h.eq_ignore_ascii_case(host))
        });
        if !matches_host || entry_type != server_type {
            continue;
        }
        saw_host_same_type = true;
        if entry_blob == server_blob {
            return KnownHostStatus::Matched;
        }
    }

    if saw_host_same_type {
        KnownHostStatus::Mismatch
    } else {
        KnownHostStatus::Unknown
    }
}

fn known_hosts_path() -> Option<PathBuf> {
    dirs::home_dir().map(|h| h.join(".ssh").join("known_hosts"))
}

/// russh 事件处理器（持有目标 host/port 以执行 known_hosts 校验）。
struct SshHandler {
    host: String,
    port: u16,
}

#[async_trait]
impl Handler for SshHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKey,
    ) -> Result<bool, Self::Error> {
        use russh::keys::PublicKeyBase64;
        let server_openssh = format!(
            "{} {}",
            server_public_key.name(),
            server_public_key.public_key_base64()
        );
        let fingerprint = server_public_key.fingerprint();
        let status = match known_hosts_path().and_then(|p| std::fs::read_to_string(p).ok()) {
            Some(content) => {
                verify_host_key_against_entries(&content, &self.host, self.port, &server_openssh)
            }
            None => KnownHostStatus::Unknown,
        };
        match status {
            KnownHostStatus::Matched => {
                tracing::debug!(
                    host = %self.host,
                    port = self.port,
                    fp = %fingerprint,
                    "SSH host key verified against known_hosts"
                );
                Ok(true)
            }
            KnownHostStatus::Mismatch => {
                tracing::error!(
                    host = %self.host,
                    port = self.port,
                    fp = %fingerprint,
                    "SSH host key MISMATCH against known_hosts! Refusing connection."
                );
                Ok(false)
            }
            KnownHostStatus::Unknown => {
                // TOFU: 首次连接未知主机时记录告警与指纹后放行
                tracing::warn!(
                    host = %self.host,
                    port = self.port,
                    fp = %fingerprint,
                    "SSH host not found in known_hosts (TOFU accept)"
                );
                Ok(true)
            }
        }
    }
}

/// SSH 客户端。
///
/// 内部直接持有 `Handle<SshHandler>`（russh 的 handle 上有需要 `&mut self` 的方法，
/// 比如 `authenticate_password`，因此不能包成 Arc）。多个通道通过持有 `Arc<SshClient>`
/// 保活：只要还有一个通道存在，Handle 不会被 drop。
pub struct SshClient {
    handle: Handle<SshHandler>,
    user: String,
    host: String,
}

impl SshClient {
    pub async fn connect(config: &SshConfig) -> anyhow::Result<Self> {
        let addr = (&config.host[..], config.port);
        let handler = SshHandler {
            host: config.host.clone(),
            port: config.port,
        };

        let ssh_config = client::Config::default();
        let handle = client::connect(Arc::new(ssh_config), addr, handler).await?;

        Ok(Self {
            handle,
            user: config.user.clone(),
            host: config.host.clone(),
        })
    }

    pub async fn authenticate(&mut self, config: &SshConfig) -> anyhow::Result<()> {
        match &config.auth {
            AuthMethod::Password(password) => {
                let auth = self
                    .handle
                    .authenticate_password(&config.user, password)
                    .await?;
                if !auth {
                    anyhow::bail!("SSH password authentication failed");
                }
            }
            AuthMethod::KeyFile(key_path) => {
                let passphrase = std::env::var("TETHER_SSH_KEY_PASSPHRASE").ok();
                let key_pair = russh::keys::load_secret_key(key_path, passphrase.as_deref())?;
                let auth = self
                    .handle
                    .authenticate_publickey(&config.user, Arc::new(key_pair))
                    .await?;
                if !auth {
                    anyhow::bail!("SSH key authentication failed");
                }
            }
        }
        Ok(())
    }

    /// 当前用户名。
    pub fn user(&self) -> &str {
        &self.user
    }

    /// 当前主机名。
    pub fn host(&self) -> &str {
        &self.host
    }

    /// 打开 shell 通道（只需 `&self`，因为 `channel_open_session` 内部用 mpsc）。
    /// 通道包装持 `Arc<SshClient>` 保活。
    pub async fn open_shell(self: &Arc<Self>, size: Size) -> anyhow::Result<SshChannel> {
        let channel = self.handle.channel_open_session().await?;

        channel
            .request_pty(
                false,
                "xterm-256color",
                size.cols as u32,
                size.rows as u32,
                0,
                0,
                &[],
            )
            .await?;

        channel.request_shell(true).await?;

        Ok(SshChannel {
            channel,
            _keepalive: Arc::clone(self),
        })
    }

    /// 打开 SFCP subsystem 通道。
    pub async fn open_sfcp_subsystem(self: &Arc<Self>) -> anyhow::Result<SfcpTransport> {
        let channel = self.handle.channel_open_session().await?;
        channel.request_subsystem(true, "sfcp").await?;
        Ok(SfcpTransport::new(channel, Arc::clone(self)))
    }

    /// 打开 SFTP subsystem 通道，并直接返回 `russh_sftp::client::SftpSession`。
    /// 这是真正的 SFTP 客户端（不是 raw channel），走 OpenSSH 标准协议。
    pub async fn open_sftp_session(self: &Arc<Self>) -> anyhow::Result<russh_sftp::client::SftpSession> {
        let channel = self.handle.channel_open_session().await?;
        channel.request_subsystem(true, "sftp").await?;
        // bridge: russh Channel<Msg> 不是 AsyncRead+AsyncWrite，
        // 用 tokio::io::DuplexStream 桥接（和 SfcpTransport 一致）
        russh_sftp::client::SftpSession::new(SshChannelBridge::new(channel, (*self).clone()))
            .await
            .map_err(|e| anyhow::anyhow!("sftp init: {}", e))
    }

    /// 打开 SFTP 通道（保留兼容旧调用）。仅返回 raw channel，不含 SFTP 协议层。
    /// 推荐改用 `open_sftp_session()`。
    pub async fn open_sftp(self: &Arc<Self>) -> anyhow::Result<SftpChannel> {
        let channel = self.handle.channel_open_session().await?;
        channel.request_subsystem(true, "sftp").await?;
        Ok(SftpChannel {
            channel,
            _keepalive: Arc::clone(self),
        })
    }

    pub async fn disconnect(&self) -> anyhow::Result<()> {
        self.handle
            .disconnect(Disconnect::ByApplication, "", "en")
            .await?;
        Ok(())
    }
}

/// SSH 通道，用于读写远程 shell 数据。
pub struct SshChannel {
    pub(crate) channel: Channel<Msg>,
    /// 持有共享的 `Arc<SshClient>`，保证 SSH transport 在 channel 存活期间不释放。
    pub(crate) _keepalive: Arc<SshClient>,
}

impl SshChannel {
    pub async fn write(&mut self, data: &[u8]) -> anyhow::Result<()> {
        self.channel.data(data).await?;
        Ok(())
    }

    pub async fn read(&mut self) -> anyhow::Result<Option<Vec<u8>>> {
        use russh::ChannelMsg;
        match self.channel.wait().await {
            Some(ChannelMsg::Data { data }) => Ok(Some(data.to_vec())),
            Some(ChannelMsg::Eof) => Ok(None),
            Some(ChannelMsg::Close) => Ok(None),
            Some(ChannelMsg::ExitStatus { .. }) => Ok(None),
            _ => Ok(Some(Vec::new())),
        }
    }

    pub async fn resize(&mut self, size: Size) -> anyhow::Result<()> {
        self.channel
            .window_change(size.cols as u32, size.rows as u32, 0, 0)
            .await?;
        Ok(())
    }

    pub async fn close(&mut self) -> anyhow::Result<()> {
        self.channel.close().await?;
        Ok(())
    }
}

/// 把 russh `Channel<Msg>` 桥接为 `AsyncRead + AsyncWrite`，给 russh-sftp 使用。
///
/// 内部用 `tokio::io::DuplexStream` 缓冲，后台 task 双向泵数据：
/// - Channel → duplex_write（远端 → 我们）
/// - duplex_read → Channel（我们 → 远端）
pub struct SshChannelBridge {
    duplex: tokio::io::DuplexStream,
    _keepalive: Arc<SshClient>,
}

impl SshChannelBridge {
    pub fn new(channel: Channel<Msg>, keepalive: Arc<SshClient>) -> Self {
        const BUF: usize = 64 * 1024;
        let (a, b) = tokio::io::duplex(BUF);
        tokio::spawn(pump_channel_to_duplex(channel, b));
        Self {
            duplex: a,
            _keepalive: keepalive,
        }
    }
}

impl AsyncRead for SshChannelBridge {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.duplex).poll_read(cx, buf)
    }
}

impl AsyncWrite for SshChannelBridge {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.duplex).poll_write(cx, buf)
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.get_mut().duplex).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.get_mut().duplex).poll_shutdown(cx)
    }
}

/// 后台 pump：russh Channel ↔ duplex。
async fn pump_channel_to_duplex(mut channel: Channel<Msg>, duplex: tokio::io::DuplexStream) {
    use russh::ChannelMsg;
    let (mut dr, mut dw) = tokio::io::split(duplex);
    let mut read_buf = [0u8; 8192];
    loop {
        tokio::select! {
            msg = channel.wait() => {
                match msg {
                    Some(ChannelMsg::Data { data }) => {
                        if dw.write_all(&data).await.is_err() { break; }
                        let _ = dw.flush().await;
                    }
                    Some(ChannelMsg::Eof) | Some(ChannelMsg::Close) | None => break,
                    _ => continue,
                }
            }
            read = dr.read(&mut read_buf) => {
                match read {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if channel.data(&read_buf[..n]).await.is_err() { break; }
                    }
                }
            }
        }
    }
}

/// SFTP 通道封装（保留兼容旧调用）。
///
/// 注意：russh 0.44 不内置 SFTP 协议解析。本 wrapper 只暴露 raw read/write，
/// 上层如需完整 SFTP 协议（ls/get/put）应改用本 crate 的 [`crate::sfcp`] 协议
/// （通过 [`SshClient::open_sfcp_subsystem`] 开启）。
pub struct SftpChannel {
    pub(crate) channel: Channel<Msg>,
    pub(crate) _keepalive: Arc<SshClient>,
}

impl SftpChannel {
    /// 向 SFTP 通道写入数据。
    pub async fn write(&mut self, data: &[u8]) -> anyhow::Result<()> {
        self.channel.data(data).await?;
        Ok(())
    }

    /// 从 SFTP 通道读取数据。
    pub async fn read(&mut self) -> anyhow::Result<Option<Vec<u8>>> {
        use russh::ChannelMsg;
        match self.channel.wait().await {
            Some(ChannelMsg::Data { data }) => Ok(Some(data.to_vec())),
            Some(ChannelMsg::Eof) | Some(ChannelMsg::Close) => Ok(None),
            _ => Ok(Some(Vec::new())),
        }
    }

    /// 关闭 SFTP 通道。
    pub async fn close(&mut self) -> anyhow::Result<()> {
        self.channel.close().await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_hosts_matched_standard_port() {
        let kh = "example.com ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAITestKeyBlob\n";
        let status = verify_host_key_against_entries(
            kh,
            "example.com",
            22,
            "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAITestKeyBlob",
        );
        assert_eq!(status, KnownHostStatus::Matched);
    }

    #[test]
    fn known_hosts_matched_custom_port() {
        let kh = "[example.com]:2222 ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAICustomPort\n";
        assert_eq!(
            verify_host_key_against_entries(
                kh,
                "example.com",
                2222,
                "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAICustomPort",
            ),
            KnownHostStatus::Matched
        );
        assert_eq!(
            verify_host_key_against_entries(
                kh,
                "example.com",
                22,
                "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAICustomPort",
            ),
            KnownHostStatus::Unknown
        );
    }

    #[test]
    fn known_hosts_mismatch_rejected() {
        let kh = "example.com ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOriginalKey\n";
        let status = verify_host_key_against_entries(
            kh,
            "example.com",
            22,
            "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAttackerKey",
        );
        assert_eq!(status, KnownHostStatus::Mismatch);
    }

    #[test]
    fn known_hosts_unknown_and_comments_ignored() {
        let kh = "# comment line\n\nother.com ssh-ed25519 AAAABBB\n|1|hashed|key ssh-ed25519 AAAACCC\n";
        assert_eq!(
            verify_host_key_against_entries(kh, "example.com", 22, "ssh-ed25519 AAAABBB"),
            KnownHostStatus::Unknown
        );
    }
}