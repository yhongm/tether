//! Tether Android JNI Bridge — exposes `tether-core` (SSH + Grid) to Kotlin/Java UI.

#![allow(non_snake_case)]

use std::collections::HashMap;
use std::ffi::{CStr, CString};
#[cfg(target_os = "android")]
use std::os::raw::{c_char, c_int};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, OnceLock};

use jni_sys::{jbyte, jbyteArray, jclass, jint, jlong, jsize, jstring, JNIEnv};
use parking_lot::Mutex;
use tether_core::session::{Session, SessionBuilder};
use tether_core::ssh::{AuthMethod, SshConfig};
use tether_core::terminal::cell::{CellFlags, Color as CoreColor};
use tether_core::terminal::driver::{InputEvent, TerminalEvent};
use tether_core::terminal::grid::Size;
use tokio::runtime::Runtime;

const DEFAULT_FG: CoreColor = CoreColor(0xCDD6F4);
const DEFAULT_BG: CoreColor = CoreColor(0x1E1E2E);

enum SessionState {
    Connecting,
    Connected(Arc<Session>),
    Closed,
    Error(String),
}

struct SessionSlot {
    state: Arc<Mutex<SessionState>>,
    sftp: Arc<tokio::sync::Mutex<Option<Arc<russh_sftp::client::SftpSession>>>>,
}

struct BridgeGlobals {
    runtime: Runtime,
    next_id: AtomicI64,
    sessions: Mutex<HashMap<i64, SessionSlot>>,
}

static GLOBALS: OnceLock<BridgeGlobals> = OnceLock::new();

fn globals() -> &'static BridgeGlobals {
    GLOBALS.get_or_init(|| {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("create tokio runtime");
        BridgeGlobals {
            runtime,
            next_id: AtomicI64::new(1),
            sessions: Mutex::new(HashMap::new()),
        }
    })
}

fn log_info(msg: &str) {
    #[cfg(target_os = "android")]
    {
        #[link(name = "log")]
        extern "C" {
            fn __android_log_write(prio: c_int, tag: *const c_char, text: *const c_char) -> c_int;
        }
        if let (Ok(tag), Ok(text)) = (CString::new("Tether"), CString::new(msg)) {
            unsafe {
                let _ = __android_log_write(4, tag.as_ptr(), text.as_ptr());
            }
        }
    }
    #[cfg(not(target_os = "android"))]
    let _ = msg;
}

unsafe fn jstring_to_rust(env: *mut JNIEnv, s: jstring) -> String {
    if s.is_null() {
        return String::new();
    }
    let get_utf = (**env).GetStringUTFChars.expect("GetStringUTFChars");
    let rel_utf = (**env).ReleaseStringUTFChars.expect("ReleaseStringUTFChars");
    let ptr = get_utf(env, s, std::ptr::null_mut());
    if ptr.is_null() {
        return String::new();
    }
    let out = CStr::from_ptr(ptr).to_string_lossy().into_owned();
    rel_utf(env, s, ptr);
    out
}

unsafe fn rust_to_jstring(env: *mut JNIEnv, s: &str) -> jstring {
    let new_utf = (**env).NewStringUTF.expect("NewStringUTF");
    let c = CString::new(s).unwrap_or_else(|_| CString::new("").unwrap());
    new_utf(env, c.as_ptr())
}

unsafe fn jbytes_to_vec(env: *mut JNIEnv, arr: jbyteArray) -> Vec<u8> {
    if arr.is_null() {
        return Vec::new();
    }
    let get_len = (**env).GetArrayLength.expect("GetArrayLength");
    let get_region = (**env).GetByteArrayRegion.expect("GetByteArrayRegion");
    let len = get_len(env, arr) as usize;
    if len == 0 {
        return Vec::new();
    }
    let mut buf = vec![0i8; len];
    get_region(env, arr, 0, len as jsize, buf.as_mut_ptr());
    buf.into_iter().map(|b| b as u8).collect()
}

unsafe fn vec_to_jbytes(env: *mut JNIEnv, data: &[u8]) -> jbyteArray {
    let new_arr = (**env).NewByteArray.expect("NewByteArray");
    let set_region = (**env).SetByteArrayRegion.expect("SetByteArrayRegion");
    let arr = new_arr(env, data.len() as jsize);
    if arr.is_null() {
        return std::ptr::null_mut();
    }
    if !data.is_empty() {
        set_region(
            env,
            arr,
            0,
            data.len() as jsize,
            data.as_ptr() as *const jbyte,
        );
    }
    arr
}

fn spawn_event_drain(
    session: Arc<Session>,
    mut events_rx: tokio::sync::mpsc::UnboundedReceiver<TerminalEvent>,
    state: Arc<Mutex<SessionState>>,
) {
    globals().runtime.spawn(async move {
        while let Some(ev) = events_rx.recv().await {
            match ev {
                TerminalEvent::Response(bytes) => {
                    let _ = session.input_tx.try_send(InputEvent::Data(bytes));
                }
                TerminalEvent::Closed => {
                    let mut st = state.lock();
                    if matches!(*st, SessionState::Connected(_)) {
                        *st = SessionState::Closed;
                    }
                    break;
                }
                _ => {}
            }
        }
    });
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_yhongm_tether_NativeBridge_connectSsh(
    env: *mut JNIEnv,
    _cls: jclass,
    host: jstring,
    port: jint,
    user: jstring,
    password: jstring,
    cols: jint,
    rows: jint,
) -> jlong {
    let host = jstring_to_rust(env, host);
    let user = jstring_to_rust(env, user);
    let password = jstring_to_rust(env, password);
    let port = port.clamp(1, 65535) as u16;
    let size = Size {
        cols: cols.clamp(16, 240) as u16,
        rows: rows.clamp(4, 120) as u16,
    };

    let g = globals();
    let id = g.next_id.fetch_add(1, Ordering::Relaxed);
    let state = Arc::new(Mutex::new(SessionState::Connecting));
    g.sessions.lock().insert(
        id,
        SessionSlot {
            state: Arc::clone(&state),
            sftp: Arc::new(tokio::sync::Mutex::new(None)),
        },
    );

    log_info(&format!("Connecting SSH {user}@{host}:{port} ({}x{})", size.cols, size.rows));
    let state_bg = Arc::clone(&state);
    g.runtime.spawn(async move {
        let cfg = SshConfig::new(host.clone(), user.clone(), AuthMethod::Password(password)).port(port);
        match SessionBuilder::new()
            .size(size)
            .theme_defaults(DEFAULT_FG, DEFAULT_BG)
            .spawn_remote(cfg)
            .await
        {
            Ok(handle) => {
                let session = Arc::new(handle.session);
                *state_bg.lock() = SessionState::Connected(Arc::clone(&session));
                log_info(&format!("SSH connected: {user}@{host}:{port}"));
                spawn_event_drain(session, handle.events_rx, state_bg);
            }
            Err(e) => {
                let msg = format!("{e}");
                log_info(&format!("SSH failed: {msg}"));
                *state_bg.lock() = SessionState::Error(msg);
            }
        }
    });

    id
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_yhongm_tether_NativeBridge_connectSshKey(
    env: *mut JNIEnv,
    _cls: jclass,
    host: jstring,
    port: jint,
    user: jstring,
    key_path: jstring,
    cols: jint,
    rows: jint,
) -> jlong {
    let host = jstring_to_rust(env, host);
    let user = jstring_to_rust(env, user);
    let key_path = jstring_to_rust(env, key_path);
    let port = port.clamp(1, 65535) as u16;
    let size = Size {
        cols: cols.clamp(16, 240) as u16,
        rows: rows.clamp(4, 120) as u16,
    };

    let g = globals();
    let id = g.next_id.fetch_add(1, Ordering::Relaxed);
    let state = Arc::new(Mutex::new(SessionState::Connecting));
    g.sessions.lock().insert(
        id,
        SessionSlot {
            state: Arc::clone(&state),
            sftp: Arc::new(tokio::sync::Mutex::new(None)),
        },
    );

    log_info(&format!(
        "Connecting SSH (key) {user}@{host}:{port} ({}x{})",
        size.cols, size.rows
    ));
    let state_bg = Arc::clone(&state);
    g.runtime.spawn(async move {
        let cfg = SshConfig::new(
            host.clone(),
            user.clone(),
            AuthMethod::KeyFile(std::path::PathBuf::from(key_path)),
        )
        .port(port);
        match SessionBuilder::new()
            .size(size)
            .theme_defaults(DEFAULT_FG, DEFAULT_BG)
            .spawn_remote(cfg)
            .await
        {
            Ok(handle) => {
                let session = Arc::new(handle.session);
                *state_bg.lock() = SessionState::Connected(Arc::clone(&session));
                log_info(&format!("SSH (key) connected: {user}@{host}:{port}"));
                spawn_event_drain(session, handle.events_rx, state_bg);
            }
            Err(e) => {
                let msg = format!("{e}");
                log_info(&format!("SSH (key) failed: {msg}"));
                *state_bg.lock() = SessionState::Error(msg);
            }
        }
    });

    id
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_yhongm_tether_NativeBridge_connectLocal(
    _env: *mut JNIEnv,
    _cls: jclass,
    cols: jint,
    rows: jint,
) -> jlong {
    let size = Size {
        cols: cols.clamp(16, 240) as u16,
        rows: rows.clamp(4, 120) as u16,
    };
    let g = globals();
    let _guard = g.runtime.enter();
    let id = g.next_id.fetch_add(1, Ordering::Relaxed);
    let handle = SessionBuilder::new()
        .size(size)
        .theme_defaults(DEFAULT_FG, DEFAULT_BG)
        .spawn_local();
    let session = Arc::new(handle.session);
    let state = Arc::new(Mutex::new(SessionState::Connected(Arc::clone(&session))));
    g.sessions.lock().insert(
        id,
        SessionSlot {
            state: Arc::clone(&state),
            sftp: Arc::new(tokio::sync::Mutex::new(None)),
        },
    );
    spawn_event_drain(session, handle.events_rx, state);
    log_info(&format!("Local shell started ({}x{})", size.cols, size.rows));
    id
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_yhongm_tether_NativeBridge_getStatus(
    env: *mut JNIEnv,
    _cls: jclass,
    handle: jlong,
) -> jstring {
    let msg = {
        let map = globals().sessions.lock();
        match map.get(&handle) {
            None => "closed".to_string(),
            Some(slot) => match &*slot.state.lock() {
                SessionState::Connecting => "connecting".to_string(),
                SessionState::Connected(_) => "connected".to_string(),
                SessionState::Closed => "closed".to_string(),
                SessionState::Error(e) => format!("error:{e}"),
            },
        }
    };
    rust_to_jstring(env, &msg)
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_yhongm_tether_NativeBridge_sendBytes(
    env: *mut JNIEnv,
    _cls: jclass,
    handle: jlong,
    data: jbyteArray,
) {
    let bytes = jbytes_to_vec(env, data);
    if bytes.is_empty() {
        return;
    }
    let session = {
        let map = globals().sessions.lock();
        map.get(&handle).and_then(|slot| match &*slot.state.lock() {
            SessionState::Connected(s) => Some(Arc::clone(s)),
            _ => None,
        })
    };
    if let Some(s) = session {
        let _ = s.input_tx.try_send(InputEvent::Data(bytes));
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_yhongm_tether_NativeBridge_resize(
    _env: *mut JNIEnv,
    _cls: jclass,
    handle: jlong,
    cols: jint,
    rows: jint,
) {
    let size = Size {
        cols: cols.clamp(16, 240) as u16,
        rows: rows.clamp(4, 120) as u16,
    };
    let session = {
        let map = globals().sessions.lock();
        map.get(&handle).and_then(|slot| match &*slot.state.lock() {
            SessionState::Connected(s) => Some(Arc::clone(s)),
            _ => None,
        })
    };
    if let Some(s) = session {
        s.grid.resize(size);
        let _ = s.input_tx.try_send(InputEvent::Resize(size));
    }
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_yhongm_tether_NativeBridge_scroll(
    _env: *mut JNIEnv,
    _cls: jclass,
    handle: jlong,
    delta_lines: jint,
) {
    let session = {
        let map = globals().sessions.lock();
        map.get(&handle).and_then(|slot| match &*slot.state.lock() {
            SessionState::Connected(s) => Some(Arc::clone(s)),
            _ => None,
        })
    };
    if let Some(s) = session {
        if delta_lines > 0 {
            s.grid.scroll_up(delta_lines as usize);
        } else if delta_lines < 0 {
            s.grid.scroll_down((-delta_lines) as usize);
        }
    }
}

/// Binary snapshot format (little-endian):
///   Header (20 bytes): rows:u32, cols:u32, cursor_x:u32, cursor_y:u32, flags:u32
///     flags bit0 = cursor_visible
///   Cells (rows * cols * 12 bytes):
///     codepoint:u32, fg_and_flags:u32 ((cell.flags << 24) | (fg & 0xFFFFFF)), bg:u32
#[no_mangle]
pub unsafe extern "system" fn Java_com_yhongm_tether_NativeBridge_snapshot(
    env: *mut JNIEnv,
    _cls: jclass,
    handle: jlong,
) -> jbyteArray {
    let session = {
        let map = globals().sessions.lock();
        map.get(&handle).and_then(|slot| match &*slot.state.lock() {
            SessionState::Connected(s) => Some(Arc::clone(s)),
            _ => None,
        })
    };
    let Some(s) = session else {
        return std::ptr::null_mut();
    };

    let rows = s.grid.snapshot();
    let row_count = rows.len() as u32;
    let col_count = rows.first().map(|r| r.len()).unwrap_or(0) as u32;
    let (cx, cy) = s.grid.cursor();
    let cursor_vis = s.grid.cursor_visible() && s.grid.scroll_offset() == 0;
    let flags: u32 = if cursor_vis { 1 } else { 0 };

    let mut out = Vec::with_capacity(20 + (row_count as usize * col_count as usize * 12));
    out.extend_from_slice(&row_count.to_le_bytes());
    out.extend_from_slice(&col_count.to_le_bytes());
    out.extend_from_slice(&(cx as u32).to_le_bytes());
    out.extend_from_slice(&(cy as u32).to_le_bytes());
    out.extend_from_slice(&flags.to_le_bytes());

    for row in rows.iter() {
        for cell in row.iter() {
            let mut fg = cell.fg.0 & 0x00FF_FFFF;
            let mut bg = cell.bg.0 & 0x00FF_FFFF;
            if cell.flags.0 & CellFlags::INVERSE.0 != 0 {
                std::mem::swap(&mut fg, &mut bg);
            }
            let cp = cell.character as u32;
            let fg_packed = ((cell.flags.0 as u32) << 24) | fg;
            out.extend_from_slice(&cp.to_le_bytes());
            out.extend_from_slice(&fg_packed.to_le_bytes());
            out.extend_from_slice(&bg.to_le_bytes());
        }
    }

    vec_to_jbytes(env, &out)
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_yhongm_tether_NativeBridge_close(
    _env: *mut JNIEnv,
    _cls: jclass,
    handle: jlong,
) {
    let slot = globals().sessions.lock().remove(&handle);
    if let Some(slot) = slot {
        *slot.state.lock() = SessionState::Closed;
    }
    log_info(&format!("Closed session {handle}"));
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

async fn get_or_open_sftp(
    handle: i64,
) -> Result<Arc<russh_sftp::client::SftpSession>, String> {
    let (session, sftp_slot) = {
        let map = globals().sessions.lock();
        let slot = map.get(&handle).ok_or_else(|| "会话已关闭".to_string())?;
        let session = match &*slot.state.lock() {
            SessionState::Connected(s) => Arc::clone(s),
            SessionState::Connecting => return Err("SSH 正在连接中".to_string()),
            SessionState::Error(e) => return Err(format!("SSH 连接失败: {e}")),
            SessionState::Closed => return Err("会话已断开".to_string()),
        };
        (session, Arc::clone(&slot.sftp))
    };

    let mut guard = sftp_slot.lock().await;
    if let Some(existing) = guard.as_ref() {
        return Ok(Arc::clone(existing));
    }
    let opened = session
        .open_sftp()
        .await
        .map_err(|e| format!("打开 SFTP 子系统失败: {e}"))?;
    let arc = Arc::new(opened);
    *guard = Some(Arc::clone(&arc));
    Ok(arc)
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_yhongm_tether_NativeBridge_sftpList(
    env: *mut JNIEnv,
    _cls: jclass,
    handle: jlong,
    path: jstring,
) -> jstring {
    let req_path = jstring_to_rust(env, path);
    let res = globals().runtime.block_on(async move {
        let sftp = get_or_open_sftp(handle).await?;
        let target = if req_path.trim().is_empty() || req_path.trim() == "~" {
            sftp.canonicalize(".")
                .await
                .unwrap_or_else(|_| "/".to_string())
        } else {
            req_path.trim().to_string()
        };
        let entries = sftp
            .read_dir(&target)
            .await
            .map_err(|e| format!("读取目录失败: {e}"))?;
        let mut items: Vec<(String, bool, u64)> = Vec::new();
        for entry in entries {
            let name = entry.file_name();
            if name == "." || name == ".." {
                continue;
            }
            let meta = entry.metadata();
            let is_dir = meta.is_dir();
            let size = meta.size.unwrap_or(0);
            items.push((name, is_dir, size));
        }
        items.sort_by(|a, b| match (a.1, b.1) {
            (true, false) => std::cmp::Ordering::Less,
            (false, true) => std::cmp::Ordering::Greater,
            _ => a.0.to_lowercase().cmp(&b.0.to_lowercase()),
        });
        let mut json = format!("{{\"path\":\"{}\",\"entries\":[", json_escape(&target));
        for (i, (name, is_dir, size)) in items.iter().enumerate() {
            if i > 0 {
                json.push(',');
            }
            json.push_str(&format!(
                "{{\"name\":\"{}\",\"isDir\":{},\"size\":{}}}",
                json_escape(name),
                is_dir,
                size
            ));
        }
        json.push_str("]}");
        Ok::<String, String>(json)
    });
    let out = match res {
        Ok(json) => json,
        Err(e) => format!("error:{e}"),
    };
    rust_to_jstring(env, &out)
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_yhongm_tether_NativeBridge_sftpDownload(
    env: *mut JNIEnv,
    _cls: jclass,
    handle: jlong,
    remote_path: jstring,
    local_path: jstring,
) -> jstring {
    let remote = jstring_to_rust(env, remote_path);
    let local = jstring_to_rust(env, local_path);
    let res = globals().runtime.block_on(async move {
        let sftp = get_or_open_sftp(handle).await?;
        let data = sftp
            .read(&remote)
            .await
            .map_err(|e| format!("读取远程文件失败: {e}"))?;
        if let Some(parent) = std::path::Path::new(&local).parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        std::fs::write(&local, &data).map_err(|e| format!("写入本地文件失败: {e}"))?;
        Ok::<(), String>(())
    });
    let out = match res {
        Ok(()) => "ok".to_string(),
        Err(e) => format!("error:{e}"),
    };
    rust_to_jstring(env, &out)
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_yhongm_tether_NativeBridge_sftpUpload(
    env: *mut JNIEnv,
    _cls: jclass,
    handle: jlong,
    local_path: jstring,
    remote_path: jstring,
) -> jstring {
    let local = jstring_to_rust(env, local_path);
    let remote = jstring_to_rust(env, remote_path);
    let res = globals().runtime.block_on(async move {
        let data = std::fs::read(&local).map_err(|e| format!("读取本地文件失败: {e}"))?;
        let sftp = get_or_open_sftp(handle).await?;
        sftp.write(&remote, &data)
            .await
            .map_err(|e| format!("上传至远程失败: {e}"))?;
        Ok::<(), String>(())
    });
    let out = match res {
        Ok(()) => "ok".to_string(),
        Err(e) => format!("error:{e}"),
    };
    rust_to_jstring(env, &out)
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_yhongm_tether_NativeBridge_sftpMkdir(
    env: *mut JNIEnv,
    _cls: jclass,
    handle: jlong,
    remote_path: jstring,
) -> jstring {
    let remote = jstring_to_rust(env, remote_path);
    let res = globals().runtime.block_on(async move {
        let sftp = get_or_open_sftp(handle).await?;
        sftp.create_dir(&remote)
            .await
            .map_err(|e| format!("创建目录失败: {e}"))?;
        Ok::<(), String>(())
    });
    let out = match res {
        Ok(()) => "ok".to_string(),
        Err(e) => format!("error:{e}"),
    };
    rust_to_jstring(env, &out)
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_yhongm_tether_NativeBridge_sftpDelete(
    env: *mut JNIEnv,
    _cls: jclass,
    handle: jlong,
    remote_path: jstring,
    is_dir: jint,
) -> jstring {
    let remote = jstring_to_rust(env, remote_path);
    let res = globals().runtime.block_on(async move {
        let sftp = get_or_open_sftp(handle).await?;
        if is_dir != 0 {
            sftp.remove_dir(&remote)
                .await
                .map_err(|e| format!("删除目录失败: {e}"))?;
        } else {
            sftp.remove_file(&remote)
                .await
                .map_err(|e| format!("删除文件失败: {e}"))?;
        }
        Ok::<(), String>(())
    });
    let out = match res {
        Ok(()) => "ok".to_string(),
        Err(e) => format!("error:{e}"),
    };
    rust_to_jstring(env, &out)
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_yhongm_tether_NativeBridge_sftpRename(
    env: *mut JNIEnv,
    _cls: jclass,
    handle: jlong,
    old_path: jstring,
    new_path: jstring,
) -> jstring {
    let old_p = jstring_to_rust(env, old_path);
    let new_p = jstring_to_rust(env, new_path);
    let res = globals().runtime.block_on(async move {
        let sftp = get_or_open_sftp(handle).await?;
        sftp.rename(&old_p, &new_p)
            .await
            .map_err(|e| format!("重命名失败: {e}"))?;
        Ok::<(), String>(())
    });
    let out = match res {
        Ok(()) => "ok".to_string(),
        Err(e) => format!("error:{e}"),
    };
    rust_to_jstring(env, &out)
}


#[no_mangle]
pub unsafe extern "system" fn Java_com_yhongm_tether_NativeBridge_askAi(
    env: *mut JNIEnv,
    _cls: jclass,
    provider: jstring,
    base_url: jstring,
    model: jstring,
    api_key: jstring,
    temperature_x100: jint,
    max_tokens: jint,
    system_prompt: jstring,
    prompt: jstring,
    shell_hint: jstring,
) -> jstring {
    let cfg = tether_core::config::AiConfig {
        provider: jstring_to_rust(env, provider),
        base_url: jstring_to_rust(env, base_url),
        model: jstring_to_rust(env, model),
        temperature: ((temperature_x100 as f32) / 100.0).clamp(0.0, 2.0),
        max_tokens: (max_tokens.max(64) as u32).min(16384),
        system_prompt: jstring_to_rust(env, system_prompt),
        ..Default::default()
    };
    let raw_key = jstring_to_rust(env, api_key);
    let user_prompt = jstring_to_rust(env, prompt);
    let hint = jstring_to_rust(env, shell_hint);
    let messages = vec![tether_core::ai::AiMessage {
        role: "user".to_string(),
        content: user_prompt,
    }];
    let res = globals().runtime.block_on(async move {
        let key_opt = if raw_key.trim().is_empty() {
            None
        } else {
            Some(raw_key.as_str())
        };
        tether_core::ai::ask_ai_with_key(&cfg, key_opt, &messages, &hint).await
    });
    let json = match res {
        Ok(reply) => serde_json::json!({
            "ok": true,
            "markdown": reply.markdown,
            "proposedCmd": reply.proposed_command,
            "isDangerous": reply.is_dangerous,
        }),
        Err(err) => serde_json::json!({
            "ok": false,
            "error": err,
        }),
    };
    rust_to_jstring(env, &json.to_string())
}

#[no_mangle]
pub unsafe extern "system" fn Java_com_yhongm_tether_NativeBridge_renderMermaidJson(
    env: *mut JNIEnv,
    _cls: jclass,
    source: jstring,
) -> jstring {
    let src = jstring_to_rust(env, source);
    let json = match tether_core::mermaid::parse_and_layout_any(&src) {
        Ok(tether_core::mermaid::ParsedDiagram::Flowchart(diag)) => {
            let nodes: Vec<serde_json::Value> = diag
                .nodes
                .iter()
                .map(|n| {
                    let shape = match n.shape {
                        tether_core::mermaid::NodeShape::Rect => "rect",
                        tether_core::mermaid::NodeShape::RoundRect => "round",
                        tether_core::mermaid::NodeShape::Ellipse => "ellipse",
                        tether_core::mermaid::NodeShape::Diamond => "diamond",
                    };
                    serde_json::json!({
                        "id": n.id,
                        "label": n.label,
                        "x": n.x,
                        "y": n.y,
                        "w": n.width,
                        "h": n.height,
                        "shape": shape,
                    })
                })
                .collect();
            let edges: Vec<serde_json::Value> = diag
                .edges
                .iter()
                .map(|e| {
                    serde_json::json!({
                        "x1": e.from_anchor.0,
                        "y1": e.from_anchor.1,
                        "x2": e.to_anchor.0,
                        "y2": e.to_anchor.1,
                        "label": e.label,
                        "arrow": e.arrow,
                    })
                })
                .collect();
            serde_json::json!({
                "ok": true,
                "type": "flowchart",
                "w": diag.canvas_w,
                "h": diag.canvas_h,
                "nodes": nodes,
                "edges": edges,
            })
        }
        Ok(tether_core::mermaid::ParsedDiagram::Sequence(seq)) => {
            let participants: Vec<serde_json::Value> = seq
                .participants
                .iter()
                .map(|p| {
                    serde_json::json!({
                        "id": p.id,
                        "label": p.label,
                        "x": p.x,
                        "w": p.width,
                    })
                })
                .collect();
            let messages: Vec<serde_json::Value> = seq
                .messages
                .iter()
                .map(|m| {
                    serde_json::json!({
                        "from": m.from_idx,
                        "to": m.to_idx,
                        "label": m.label,
                        "dashed": m.dashed,
                        "y": m.y,
                    })
                })
                .collect();
            serde_json::json!({
                "ok": true,
                "type": "sequence",
                "w": seq.canvas_w,
                "h": seq.canvas_h,
                "headerY": seq.header_y,
                "headerH": seq.header_h,
                "lifelineBottomY": seq.lifeline_bottom_y,
                "participants": participants,
                "messages": messages,
            })
        }
        Err(err) => serde_json::json!({
            "ok": false,
            "error": format!("{err:?}"),
        }),
    };
    rust_to_jstring(env, &json.to_string())
}
