//! Tether 入口。

#![cfg_attr(all(not(debug_assertions), target_os = "windows"), windows_subsystem = "windows")]

use std::fs::OpenOptions;
use std::path::PathBuf;

use anyhow::Result;
use tether_core::config::Config;
use tether_core::session::SessionBuilder;
use tether_core::ssh::{AuthMethod, SshConfig};
use tracing::{info, warn};
use tracing_subscriber::{fmt, layer::SubscriberExt, util::SubscriberInitExt, EnvFilter};

mod app;
mod frame_builder;
mod keymap;
mod overlay;
mod renderer;
mod selection;

use app::App;

fn main() -> Result<()> {
    #[cfg(target_os = "windows")]
    {
        // 设置显式 AppUserModelID，避免 Windows 11 任务栏沿用父进程/通用默认空白图标缓存
        #[link(name = "shell32")]
        extern "system" {
            fn SetCurrentProcessExplicitAppUserModelID(app_id: *const u16) -> i32;
        }
        let app_id: Vec<u16> = "com.tether.terminal\0".encode_utf16().collect();
        unsafe {
            let _ = SetCurrentProcessExplicitAppUserModelID(app_id.as_ptr());
        }
    }

    // ── CLI 快速通道（render / view / help，不创建日志、不启动 GUI） ──
    let raw_args: Vec<String> = std::env::args().collect();
    if let Some(cmd) = raw_args.get(1).map(String::as_str) {
        match cmd {
            "render" | "view" => {
                #[cfg(all(not(debug_assertions), target_os = "windows"))]
                attach_parent_console();
                return run_cli_preview(cmd, &raw_args[2..]);
            }
            "--help" | "-h" => {
                #[cfg(all(not(debug_assertions), target_os = "windows"))]
                attach_parent_console();
                print_usage();
                return Ok(());
            }
            _ => {}
        }
    }

    // ── 日志基础设施 ────────────────────────────────────────────
    // 1. stderr（仅 Debug 构建输出到终端；Release 构建静默运行，避免刷屏）
    // 2. logs/tether-{timestamp}.log 文件（永久记录，方便事后排查卡顿/崩溃）
    let logs_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.to_path_buf()))
        .map(|p| p.join("logs"))
        .unwrap_or_else(|| PathBuf::from("logs"));
    let _ = std::fs::create_dir_all(&logs_dir);
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let log_path = logs_dir.join(format!("tether-{timestamp}.log"));

    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info,tether=debug"));

    // stderr 层（Release 不输出到终端）
    let stderr_layer = if cfg!(debug_assertions) {
        Some(fmt::layer().with_writer(std::io::stderr))
    } else {
        None
    };

    // 文件层（非阻塞，append 模式）
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .ok();
    let file_layer = file.map(|f| {
        fmt::layer()
            .with_ansi(false)
            .with_writer(move || f.try_clone().expect("clone log file for tracing writer"))
    });

    tracing_subscriber::registry()
        .with(filter)
        .with(stderr_layer)
        .with(file_layer)
        .init();

    info!(target: "tether", "tether starting... log file: {}", log_path.display());

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let _guard = runtime.enter();

    // 解析 CLI 参数
    let args: Vec<String> = std::env::args().collect();
    let mut mock_sftp_dir: Option<PathBuf> = None;
    let mut mermaid_paths: Vec<PathBuf> = Vec::new();
    let mut ssh_target: Option<String> = None;
    let mut ssh_key: Option<PathBuf> = None;
    let mut shell_spec: Option<String> = None;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--mock-sftp" => {
                if i + 1 < args.len() && !args[i + 1].starts_with("--") {
                    mock_sftp_dir = Some(PathBuf::from(&args[i + 1]));
                    i += 2;
                } else {
                    mock_sftp_dir = Some(std::env::temp_dir().join(format!(
                        "tether-mock-sftp-{}",
                        std::process::id()
                    )));
                    i += 1;
                }
            }
            "--mermaid" => {
                if i + 1 < args.len() {
                    mermaid_paths.push(PathBuf::from(&args[i + 1]));
                    i += 2;
                } else {
                    eprintln!("--mermaid requires a path argument");
                    i += 1;
                }
            }
            "--ssh" => {
                if i + 1 < args.len() {
                    ssh_target = Some(args[i + 1].clone());
                    i += 2;
                } else {
                    ssh_target = Some(String::new());
                    i += 1;
                }
            }
            "--ssh-key" => {
                if i + 1 < args.len() {
                    ssh_key = Some(PathBuf::from(&args[i + 1]));
                    i += 2;
                } else {
                    eprintln!("--ssh-key requires a path argument");
                    i += 1;
                }
            }
            "--shell" => {
                if i + 1 < args.len() {
                    shell_spec = Some(args[i + 1].clone());
                    i += 2;
                } else {
                    eprintln!("--shell requires a profile name or path argument");
                    i += 1;
                }
            }
            _ => {
                eprintln!("unknown arg: {}", args[i]);
                i += 1;
            }
        }
    }

    let config = Config::load();
    let default_size = tether_core::terminal::grid::Size { rows: 24, cols: 80 };
    let profiles = tether_core::session::detect_shell_profiles();
    info!(
        "detected {} shell profile(s): {}",
        profiles.len(),
        profiles
            .iter()
            .map(|p| p.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    );
    let make_local = || {
        let mut builder = SessionBuilder::new().size(default_size);
        if let Some(ref spec) = shell_spec {
            let program = tether_core::session::resolve_shell_program(spec);
            info!("using shell profile: {}", program);
            builder = builder.shell(program);
        }
        builder.spawn_local()
    };

    let (session, is_remote) = if let Some(target) = ssh_target.as_deref() {
        if target.is_empty() {
            warn!("--ssh provided without target; starting local shell");
            (make_local(), false)
        } else {
            let (user, host, port) = parse_ssh_target(target);
            let auth = resolve_ssh_auth(&config, &user, &host, port, ssh_key.clone());
            if let Some(auth) = auth {
                let ssh_config = SshConfig::new(&host, &user, auth).port(port);
                info!("connecting to SSH: {}@{}:{}", user, host, port);
                match runtime.block_on(SessionBuilder::new().size(default_size).spawn_remote(ssh_config)) {
                    Ok(remote) => (remote, true),
                    Err(e) => {
                        warn!("SSH connection failed ({}); falling back to local shell", e);
                        (make_local(), false)
                    }
                }
            } else {
                warn!(
                    "no credentials found for {}@{}:{} (pass --ssh-key, set TETHER_SSH_PASSWORD, or save in connections.toml); falling back to local shell",
                    user, host, port
                );
                (make_local(), false)
            }
        }
    } else {
        (make_local(), false)
    };

    if is_remote {
        info!("remote SSH session started, id = {}", session.session.id);
    } else {
        info!("local shell session started, id = {}", session.session.id);
    }

    let mut app = App::new(session, config);
    if let Some(dir) = mock_sftp_dir.take() {
        std::fs::create_dir_all(&dir).expect("create mock dir");
        info!("mock-sftp: serving directory {}", dir.display());
        app.set_mock_sftp(dir);
    }

    // App::run 是一个消费 self 的方法，会在事件循环里挂起。我们先在事件循环启动前
    // 准备好 mermaid tabs；这里把 mermaid 打开延后到 run 内部通过一个 hook 方法。
    // 简化做法：先收集路径到 app 的 mermaid_pre_open 列表，再由 AppState 在 resumed() 里消费。
    for p in mermaid_paths {
        app.queue_mermaid_open(p);
    }

    app.run()?;

    // 显式后台关闭 Tokio runtime 并立即退出进程，避免被阻塞在 ConPTY 同步 ReadFile 的
    // 后台读线程拖住导致关闭窗口后进程驻留无法退出。
    runtime.shutdown_background();
    std::process::exit(0);
}

/// 解析 `user@host[:port]` 格式。
fn parse_ssh_target(target: &str) -> (String, String, u16) {
    let (user, rest) = target.split_once('@').unwrap_or(("root", target));
    let (host, port) = if let Some((h, p)) = rest.split_once(':') {
        (h, p.parse().unwrap_or(22))
    } else {
        (rest, 22)
    };
    (user.to_string(), host.to_string(), port)
}

/// 按优先级解析 CLI `--ssh` 认证方式：
/// 1. 显式 `--ssh-key <path>`
/// 2. 环境变量 `TETHER_SSH_PASSWORD`
/// 3. `connections.toml` 中匹配 `host/user/port` 的已保存配置
fn resolve_ssh_auth(
    config: &Config,
    user: &str,
    host: &str,
    port: u16,
    cli_key: Option<PathBuf>,
) -> Option<AuthMethod> {
    if let Some(key) = cli_key {
        return Some(AuthMethod::KeyFile(key));
    }
    if let Ok(pw) = std::env::var("TETHER_SSH_PASSWORD") {
        if !pw.is_empty() {
            return Some(AuthMethod::Password(pw));
        }
    }
    config
        .connections
        .iter()
        .find(|c| c.host == host && c.user == user && c.port == port)
        .map(|entry| entry.to_profile().auth)
}

fn print_usage() {
    println!(
        "Tether - GPU Terminal Manager\n\n\
         USAGE:\n\
         \x20 tether [OPTIONS]\n\
         \x20 tether render [file|-] [--width N] [--no-color]   直接在命令行渲染 Markdown / Mermaid\n\
         \x20 tether view   [file|-] [--inline] [--width N] [--no-color]\n\
         \x20                                                     在 Tether 内开新 Tab 高清渲染；外部终端自动回退至 render\n\n\
         OPTIONS:\n\
         \x20 --mermaid <path>      启动时打开 Markdown / Mermaid 渲染 Tab\n\
         \x20 --ssh <user@host>     启动时连接 SSH 远程主机\n\
         \x20 --ssh-key <path>      SSH 私钥路径\n\
         \x20 --shell <name|path>   指定本地 Shell 配置\n\
         \x20 --mock-sftp [dir]     使用本地目录模拟 SFTP\n\
         \x20 -h, --help            显示帮助"
    );
}

fn run_cli_preview(cmd: &str, args: &[String]) -> Result<()> {
    use std::io::{IsTerminal, Read, Write};

    let mut path_arg: Option<String> = None;
    let mut inline = false;
    let mut no_color = false;
    let mut max_cols: Option<usize> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--inline" => {
                inline = true;
                i += 1;
            }
            "--no-color" => {
                no_color = true;
                i += 1;
            }
            "--width" | "-w" => {
                if let Some(val) = args.get(i + 1) {
                    if let Ok(n) = val.parse::<usize>() {
                        max_cols = Some(n);
                    }
                    i += 2;
                } else {
                    anyhow::bail!("--width requires a numeric argument");
                }
            }
            "-h" | "--help" => {
                print_usage();
                return Ok(());
            }
            other if path_arg.is_none() => {
                path_arg = Some(other.to_string());
                i += 1;
            }
            other => anyhow::bail!("unexpected argument: {other}"),
        }
    }

    let in_tether = std::env::var("TERM_PROGRAM")
        .map(|v| v.eq_ignore_ascii_case("tether"))
        .unwrap_or(false);

    // `tether view <local-file>` 在 Tether 内部终端直接发 OSC path 零拷贝打开渲染 Tab
    if cmd == "view" && in_tether && !inline {
        if let Some(ref p) = path_arg {
            if p != "-" {
                let pb = PathBuf::from(p);
                let abs = std::fs::canonicalize(&pb).unwrap_or_else(|_| {
                    if pb.is_absolute() {
                        pb
                    } else {
                        std::env::current_dir()
                            .map(|cwd| cwd.join(&pb))
                            .unwrap_or(pb)
                    }
                });
                let abs_str = abs.to_string_lossy();
                let clean_path = abs_str.strip_prefix(r"\\?\").unwrap_or(&abs_str);
                let seq = tether_core::mermaid::format_osc_view_path(clean_path);
                let mut stdout = std::io::stdout().lock();
                stdout.write_all(seq.as_bytes())?;
                stdout.flush()?;
                return Ok(());
            }
        }
    }

    // 读取文件内容或标准输入
    let (title, content, is_bare_mermaid) = match path_arg.as_deref() {
        Some("-") | None => {
            if std::io::stdin().is_terminal() && path_arg.is_none() {
                print_usage();
                return Ok(());
            }
            let mut buf = String::new();
            std::io::stdin().read_to_string(&mut buf)?;
            ("stdin.md".to_string(), buf, false)
        }
        Some(p) => {
            let pb = PathBuf::from(p);
            let text = std::fs::read_to_string(&pb)
                .map_err(|e| anyhow::anyhow!("failed to read {}: {e}", pb.display()))?;
            let is_mmd = pb
                .extension()
                .and_then(|s| s.to_str())
                .map(|ext| matches!(ext.to_ascii_lowercase().as_str(), "mmd" | "mermaid"))
                .unwrap_or(false);
            let name = pb
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("preview.md")
                .to_string();
            (name, text, is_mmd)
        }
    };

    if cmd == "view" && in_tether {
        let seq = tether_core::mermaid::format_osc_view_inline(&title, &content, is_bare_mermaid);
        let mut stdout = std::io::stdout().lock();
        stdout.write_all(seq.as_bytes())?;
        stdout.flush()?;
        return Ok(());
    }

    // `tether render` 或外部终端下的 `tether view` 回退：直接在 stdout 输出 ANSI/Unicode 排版
    let width = max_cols
        .or_else(|| {
            std::env::var("COLUMNS")
                .ok()
                .and_then(|v| v.parse::<usize>().ok())
        })
        .unwrap_or(92);
    let use_ansi = !no_color;
    let rendered = tether_core::mermaid::render_document_ansi(&content, is_bare_mermaid, width, use_ansi);
    let mut stdout = std::io::stdout().lock();
    stdout.write_all(rendered.as_bytes())?;
    stdout.flush()?;
    Ok(())
}

/// Windows Release 使用 `windows_subsystem = "windows"` 避免弹出控制台黑窗；
/// 当用户主动从终端执行 `tether render` / `view` / `--help` 时附加父进程控制台。
#[cfg(all(not(debug_assertions), target_os = "windows"))]
fn attach_parent_console() {
    #[link(name = "kernel32")]
    extern "system" {
        fn AttachConsole(dw_process_id: u32) -> i32;
    }
    const ATTACH_PARENT_PROCESS: u32 = 0xFFFF_FFFF;
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}
