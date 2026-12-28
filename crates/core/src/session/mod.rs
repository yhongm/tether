//! 会话状态：把 grid + driver + 事件流绑在一起。

use std::io::Write;
use std::sync::Arc;

use parking_lot::Mutex;
use tokio::sync::mpsc;

use crate::ssh::{SshClient, SshConfig};
use crate::terminal::driver::{InputEvent, TerminalDriver, TerminalEvent};
use crate::terminal::grid::{Grid, Size};
use crate::terminal::local::LocalDriver;
use crate::terminal::remote::RemoteDriver;

/// 窗口重绘请求抽象，PTY/SSH 读线程用它唤醒主事件循环。
pub trait WindowWaker: Send + Sync + 'static {
    fn request_redraw(&self);
}

/// 无操作实现，用于不需要唤醒的场景。
pub struct NoopWaker;
impl WindowWaker for NoopWaker {
    fn request_redraw(&self) {}
}

/// 可动态更新的 waker 包装，读线程始终使用最新的 waker。
pub(crate) struct SharedWaker {
    inner: Arc<parking_lot::Mutex<Arc<dyn WindowWaker>>>,
}

impl SharedWaker {
    pub fn new(
        waker: Arc<dyn WindowWaker>,
    ) -> (Self, Arc<parking_lot::Mutex<Arc<dyn WindowWaker>>>) {
        let inner = Arc::new(parking_lot::Mutex::new(waker));
        (
            Self {
                inner: Arc::clone(&inner),
            },
            inner,
        )
    }
}

impl WindowWaker for SharedWaker {
    fn request_redraw(&self) {
        self.inner.lock().request_redraw();
    }
}

pub struct Session {
    pub id: uuid::Uuid,
    pub grid: Arc<Grid>,
    /// 容量 256 的 bounded 通道：PTY/SSH 死掉但 writer 还在写时不再无限堆积。
    /// send 现在是 await 的，调用方需要在 tokio runtime 内（AppState 已在）。
    pub input_tx: mpsc::Sender<InputEvent>,
    /// 读线程持有的 waker 引用，用于动态更新。
    waker_ref: Arc<parking_lot::Mutex<Arc<dyn WindowWaker>>>,
    /// 仅 SSH 会话持有：让上层能开 sfcp subsystem / 文件传输面板。
    /// 本地会话为 None。
    ssh_client: Option<Arc<SshClient>>,
}

/// `Session` + 事件接收端。`events_rx` 不放在 `Session` 内，因为 App 需要
/// `&mut UnboundedReceiver`，而 `Session` 通常被 `Arc<Session>` 共享（为了让
/// SFCP subsystem 等异步 task 能 clone）。
pub struct SessionHandle {
    pub session: Session,
    pub events_rx: mpsc::UnboundedReceiver<TerminalEvent>,
}

impl Session {
    /// 更新窗口唤醒器（窗口创建后调用）。
    pub fn set_waker(&self, waker: Arc<dyn WindowWaker>) {
        *self.waker_ref.lock() = waker;
    }
}

pub struct SessionBuilder {
    grid_size: Size,
    shell: String,
    waker: Arc<dyn WindowWaker>,
    theme_defaults: Option<(crate::terminal::cell::Color, crate::terminal::cell::Color)>,
}

impl SessionBuilder {
    pub fn new() -> Self {
        Self {
            grid_size: Size { rows: 24, cols: 80 },
            shell: default_shell(),
            waker: Arc::new(NoopWaker),
            theme_defaults: None,
        }
    }

    pub fn size(mut self, size: Size) -> Self {
        self.grid_size = size;
        self
    }

    pub fn shell(mut self, shell: String) -> Self {
        self.shell = shell;
        self
    }

    pub fn waker(mut self, waker: Arc<dyn WindowWaker>) -> Self {
        self.waker = waker;
        self
    }

    /// 在启动 PTY / SSH 读线程之前预置默认前景色/背景色，避免首屏输出（如 SSH MOTD）
    /// 以 `0x000000` 纯黑背景写入而产生黑色行底色。
    pub fn theme_defaults(
        mut self,
        fg: crate::terminal::cell::Color,
        bg: crate::terminal::cell::Color,
    ) -> Self {
        self.theme_defaults = Some((fg, bg));
        self
    }

    /// 启动一个本地 PTY 会话。
    pub fn spawn_local(self) -> SessionHandle {
        let grid = Arc::new(Grid::new(self.grid_size, 10_000));
        if let Some((fg, bg)) = self.theme_defaults {
            grid.set_theme_defaults(fg, bg);
        }

        // 平台特定的 PTY 创建
        #[cfg(windows)]
        let (pty, reader, writer) = {
            let pty = crate::terminal::conpty::ConPty::spawn(&self.shell, self.grid_size)
                .expect("failed to create ConPTY");
            let reader = pty.reader();
            let writer = pty.writer();
            (
                pty,
                Box::new(reader) as Box<dyn std::io::Read + Send>,
                Box::new(writer) as Box<dyn std::io::Write + Send>,
            )
        };

        #[cfg(unix)]
        let (pty, reader, writer) = {
            let pty = crate::terminal::unix_pty::UnixPty::spawn(&self.shell, self.grid_size)
                .expect("failed to create PTY");
            let reader = pty.reader();
            let writer = pty.writer();
            (
                pty,
                Box::new(reader) as Box<dyn std::io::Read + Send>,
                Box::new(writer) as Box<dyn std::io::Write + Send>,
            )
        };

        let writer: Arc<Mutex<Option<Box<dyn std::io::Write + Send>>>> =
            Arc::new(Mutex::new(Some(writer)));

        // 共享 PTY 实例（用于 resize + 保持存活）
        let pty = Arc::new(Mutex::new(pty));

        // SharedWaker：读线程通过它访问最新的 waker
        let (shared_waker, waker_ref) = SharedWaker::new(Arc::clone(&self.waker));

        // 驱动器（只负责读）
        let driver: Box<dyn TerminalDriver> = Box::new(LocalDriver::new(
            Arc::clone(&grid),
            reader,
            Arc::new(shared_waker),
        ));
        let (events_tx, events_rx) = mpsc::unbounded_channel();
        // bounded 256：PTY 死掉时不会无限堆积；send 是 await 的，主循环在 tokio runtime 内。
        let (input_tx, mut input_rx) = mpsc::channel(256);

        // tokio task: 跑驱动器
        let pty_for_driver = Arc::clone(&pty);
        tokio::spawn(async move {
            let _pty = pty_for_driver; // 保持 PTY 存活
            driver.run(events_tx).await.ok();
        });

        // tokio task: 转发 UI 输入到 PTY writer
        let writer_for_input = Arc::clone(&writer);
        let pty_for_input = Arc::clone(&pty);
        let grid_for_input = Arc::clone(&grid);
        tokio::spawn(async move {
            while let Some(input) = input_rx.recv().await {
                match input {
                    InputEvent::Data(bytes) => {
                        let mut guard = writer_for_input.lock();
                        if let Some(w) = guard.as_mut() {
                            let _ = w.write_all(&bytes);
                        }
                    }
                    InputEvent::Resize(new_size) => {
                        let guard = pty_for_input.lock();
                        let _ = guard.resize(new_size);
                        drop(guard);
                        grid_for_input.resize(new_size);
                    }
                    InputEvent::Close => break,
                    _ => {}
                }
            }
        });

        SessionHandle {
            session: Session {
                id: uuid::Uuid::new_v4(),
                grid,
                input_tx,
                waker_ref,
                ssh_client: None,
            },
            events_rx,
        }
    }

    /// 启动一个 SSH 远程会话。
    pub async fn spawn_remote(self, config: SshConfig) -> crate::error::Result<SessionHandle> {
        let grid = Arc::new(Grid::new(self.grid_size, 10_000));
        if let Some((fg, bg)) = self.theme_defaults {
            grid.set_theme_defaults(fg, bg);
        }

        // 连接 SSH（connect → authenticate 后再 Arc 包装，因为 authenticate 要 &mut client）
        let mut client = SshClient::connect(&config)
            .await
            .map_err(|e| crate::error::Error::Ssh(e.to_string()))?;
        client
            .authenticate(&config)
            .await
            .map_err(|e| crate::error::Error::Ssh(e.to_string()))?;

        // 包成 Arc，让后续 open_sfcp_subsystem 能用
        let client = Arc::new(client);

        // 打开 shell 通道
        let channel = client
            .open_shell(self.grid_size)
            .await
            .map_err(|e| crate::error::Error::Ssh(e.to_string()))?;

        // 创建命令 channel（输入转发 → 驱动器）
        let (cmd_tx, cmd_rx) = mpsc::channel(256);

        // SharedWaker
        let (shared_waker, waker_ref) = SharedWaker::new(Arc::clone(&self.waker));

        // 创建远程驱动
        let driver = RemoteDriver::new(Arc::clone(&grid), channel, cmd_rx, Arc::new(shared_waker));
        let driver: Box<dyn TerminalDriver> = Box::new(driver);

        let (events_tx, events_rx) = mpsc::unbounded_channel();
        let (input_tx, mut input_rx) = mpsc::channel(256);

        // tokio task: 跑驱动器（读 SSH channel + 处理写入命令）
        tokio::spawn(async move {
            driver.run(events_tx).await.ok();
        });

        // tokio task: 转发 UI 输入到驱动器（通过 cmd channel，无锁）
        tokio::spawn(async move {
            while let Some(input) = input_rx.recv().await {
                match input {
                    InputEvent::Data(bytes) => {
                        let _ = cmd_tx
                            .send(crate::terminal::remote::ChannelCommand::Write(bytes))
                            .await;
                    }
                    InputEvent::Resize(new_size) => {
                        let _ = cmd_tx
                            .send(crate::terminal::remote::ChannelCommand::Resize(new_size))
                            .await;
                    }
                    InputEvent::Close => break,
                    _ => {}
                }
            }
        });

        Ok(SessionHandle {
            session: Session {
                id: uuid::Uuid::new_v4(),
                grid,
                input_tx,
                waker_ref,
                ssh_client: Some(client),
            },
            events_rx,
        })
    }
}

impl Default for SessionBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl Session {
    /// 打开 SFTP subsystem（仅 SSH 会话可调用）。
    /// 同一 SSH 连接可以同时跑 shell 和 SFTP（handle 是 Arc 共享的）。
    /// 调用方负责在不再需要时关闭返回的 [`SftpSession`]。
    pub async fn open_sftp(&self) -> crate::error::Result<russh_sftp::client::SftpSession> {
        let client = self
            .ssh_client
            .as_ref()
            .ok_or_else(|| crate::error::Error::Ssh("not an SSH session".to_string()))?;
        client
            .open_sftp_session()
            .await
            .map_err(|e| crate::error::Error::Ssh(e.to_string()))
    }

    /// 是否是 SSH 会话。
    pub fn is_ssh(&self) -> bool {
        self.ssh_client.is_some()
    }

    /// SSH 用户名（如果是 SSH 会话）。
    pub fn ssh_user(&self) -> Option<&str> {
        self.ssh_client.as_ref().map(|c| c.user())
    }

    /// SSH 主机名（如果是 SSH 会话）。
    pub fn ssh_host(&self) -> Option<&str> {
        self.ssh_client.as_ref().map(|c| c.host())
    }
}

/// 本地 Shell Profile 描述（用于自动发现与新建会话选择）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellProfile {
    pub name: String,
    pub program: String,
}

/// 自动探测当前系统中可用的本地 Shell Profile 列表。
pub fn detect_shell_profiles() -> Vec<ShellProfile> {
    let mut profiles = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut push_unique = |name: &str, program: String| {
        let key = program.to_lowercase();
        if seen.insert(key) {
            profiles.push(ShellProfile {
                name: name.to_string(),
                program,
            });
        }
    };

    #[cfg(windows)]
    {
        if let Some(p) = find_in_path("pwsh.exe") {
            push_unique("PowerShell 7", p);
        }
        if let Some(p) = find_in_path("powershell.exe") {
            push_unique("Windows PowerShell", p);
        } else {
            push_unique("Windows PowerShell", "powershell.exe".to_string());
        }
        if let Some(p) = find_in_path("cmd.exe") {
            push_unique("Command Prompt", p);
        } else {
            push_unique("Command Prompt", "cmd.exe".to_string());
        }
        for candidate in [
            r"C:\Program Files\Git\bin\bash.exe",
            r"C:\Program Files (x86)\Git\bin\bash.exe",
        ] {
            if std::path::Path::new(candidate).exists() {
                push_unique("Git Bash", candidate.to_string());
                break;
            }
        }
        if let Some(p) = find_in_path("wsl.exe") {
            push_unique("WSL", p);
        }
    }

    #[cfg(unix)]
    {
        if let Ok(env_shell) = std::env::var("SHELL") {
            if !env_shell.is_empty() && std::path::Path::new(&env_shell).exists() {
                let name = std::path::Path::new(&env_shell)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("Default Shell")
                    .to_string();
                push_unique(&name, env_shell);
            }
        }
        for (name, path) in [
            ("Bash", "/bin/bash"),
            ("Zsh", "/bin/zsh"),
            ("Fish", "/usr/bin/fish"),
            ("sh", "/bin/sh"),
        ] {
            if std::path::Path::new(path).exists() {
                push_unique(name, path.to_string());
            }
        }
    }

    drop(push_unique);
    if profiles.is_empty() {
        profiles.push(ShellProfile {
            name: "Default Shell".to_string(),
            program: default_shell(),
        });
    }
    profiles
}

/// 按 Profile 名称（不区分大小写，支持子串匹配）或直接路径解析 shell 可执行文件。
pub fn resolve_shell_program(spec: &str) -> String {
    let trimmed = spec.trim();
    if trimmed.is_empty() {
        return default_shell();
    }
    let needle = trimmed.to_lowercase();
    let profiles = detect_shell_profiles();
    if let Some(p) = profiles.iter().find(|p| p.name.to_lowercase() == needle) {
        return p.program.clone();
    }
    if let Some(p) = profiles.iter().find(|p| {
        p.name.to_lowercase().contains(&needle) || p.program.to_lowercase().contains(&needle)
    }) {
        return p.program.clone();
    }
    trimmed.to_string()
}

#[cfg(windows)]
fn find_in_path(exe: &str) -> Option<String> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(exe);
        if candidate.is_file() {
            return Some(candidate.to_string_lossy().into_owned());
        }
    }
    None
}

fn default_shell() -> String {
    if cfg!(windows) {
        "powershell.exe".to_string()
    } else if cfg!(target_os = "android") {
        std::env::var("SHELL").unwrap_or_else(|_| "/system/bin/sh".to_string())
    } else {
        std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_shell_profiles_returns_non_empty_unique() {
        let profiles = detect_shell_profiles();
        assert!(!profiles.is_empty(), "should detect at least one shell profile");
        let mut seen = std::collections::HashSet::new();
        for p in &profiles {
            assert!(!p.name.is_empty());
            assert!(!p.program.is_empty());
            assert!(
                seen.insert(p.program.to_lowercase()),
                "duplicate shell profile program: {}",
                p.program
            );
        }
    }

    #[test]
    fn resolve_shell_program_matches_or_passes_through() {
        assert_eq!(resolve_shell_program(""), default_shell());
        let custom = "my-custom-shell.exe";
        assert_eq!(resolve_shell_program(custom), custom);
    }
}
