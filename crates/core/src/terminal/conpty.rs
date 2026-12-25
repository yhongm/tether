//! Windows ConPTY 实现。
//!
//! 绕过 portable-pty 的 CreateProcessW bug，直接调用 Windows ConPTY API。

use std::io::{self, Read, Write};

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::Console::*;
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::System::Threading::*;

use super::grid::Size;

/// ConPTY 实例，管理伪终端和子进程。
pub struct ConPty {
    hpc: HPCON,
    conin_w: HANDLE,
    conout_r: HANDLE,
    process_info: PROCESS_INFORMATION,
    attr_list: LPPROC_THREAD_ATTRIBUTE_LIST,
    _attr_data: Vec<u8>,
}

unsafe impl Send for ConPty {}
unsafe impl Sync for ConPty {}

impl ConPty {
    /// 创建 ConPTY 并启动子进程。
    pub fn spawn(program: &str, size: Size) -> io::Result<Self> {
        let (conin_r, conin_w) = create_pipe()?;
        let (conout_r, conout_w) = create_pipe()?;

        let coord = COORD {
            X: size.cols as i16,
            Y: size.rows as i16,
        };
        let hpc =
            unsafe { CreatePseudoConsole(coord, conin_r, conout_w, PSEUDOCONSOLE_INHERIT_CURSOR) }
                .map_err(|e| io::Error::other(format!("CreatePseudoConsole: {e}")))?;

        unsafe {
            let _ = CloseHandle(conin_r);
            let _ = CloseHandle(conout_w);
        }

        let mut si: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
        si.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
        si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;

        // 初始化属性列表
        let mut bytes_required: usize = 0;
        unsafe {
            let _ = InitializeProcThreadAttributeList(
                LPPROC_THREAD_ATTRIBUTE_LIST(std::ptr::null_mut()),
                1,
                0,
                &mut bytes_required,
            );
        }
        let mut attr_data = vec![0u8; bytes_required];
        let attr_list = LPPROC_THREAD_ATTRIBUTE_LIST(attr_data.as_mut_ptr() as *mut _);
        unsafe {
            InitializeProcThreadAttributeList(attr_list, 1, 0, &mut bytes_required)
                .map_err(|e| io::Error::other(format!("InitProcThreadAttrList: {e}")))?;
        }

        unsafe {
            UpdateProcThreadAttribute(
                attr_list,
                0,
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
                Some(hpc.0 as *const _),
                std::mem::size_of::<HPCON>(),
                None,
                None,
            )
            .map_err(|e| io::Error::other(format!("UpdateProcThreadAttr: {e}")))?;
        }

        si.lpAttributeList = attr_list;

        // 构建子进程环境块：始终确保 TERM=xterm-256color 与 COLORTERM=truecolor，
        // 避免父进程带有 TERM=dumb 时导致 Claude Code / Ink 等 TUI 禁用颜色并降级布局。
        let mut env_block = build_child_env_block();

        // 启动子进程：程序名放 lpCommandLine，让 Windows 搜索 PATH
        let mut pi: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
        let mut cmdline: Vec<u16> = format!("{program}\0").encode_utf16().collect();

        let res = unsafe {
            CreateProcessW(
                PCWSTR::null(),
                PWSTR(cmdline.as_mut_ptr()),
                None,
                None,
                false,
                EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
                Some(env_block.as_mut_ptr() as *const _),
                None,
                &si.StartupInfo,
                &mut pi,
            )
        };

        if res.is_err() {
            unsafe {
                DeleteProcThreadAttributeList(attr_list);
                ClosePseudoConsole(hpc);
                let _ = CloseHandle(conin_w);
                let _ = CloseHandle(conout_r);
            }
            return Err(io::Error::other(format!(
                "CreateProcessW: {}",
                io::Error::last_os_error()
            )));
        }

        Ok(Self {
            hpc,
            conin_w,
            conout_r,
            process_info: pi,
            attr_list,
            _attr_data: attr_data,
        })
    }

    /// 获取 reader（读取进程输出）。
    pub fn reader(&self) -> ConPtyReader {
        ConPtyReader {
            handle: self.conout_r,
        }
    }

    /// 获取 writer（写入进程输入）。
    pub fn writer(&self) -> ConPtyWriter {
        ConPtyWriter {
            handle: self.conin_w,
        }
    }

    /// 调整终端大小。
    pub fn resize(&self, size: Size) -> io::Result<()> {
        let coord = COORD {
            X: size.cols as i16,
            Y: size.rows as i16,
        };
        unsafe {
            let _ = ResizePseudoConsole(self.hpc, coord);
        }
        Ok(())
    }

    /// 子进程是否仍在运行。
    pub fn is_alive(&self) -> bool {
        let mut exit_code: u32 = 0;
        unsafe {
            if GetExitCodeProcess(self.process_info.hProcess, &mut exit_code).is_ok() {
                exit_code == STILL_ACTIVE.0 as u32
            } else {
                false
            }
        }
    }
}

impl Drop for ConPty {
    fn drop(&mut self) {
        unsafe {
            let _ = TerminateProcess(self.process_info.hProcess, 0);
            let _ = CloseHandle(self.process_info.hProcess);
            let _ = CloseHandle(self.process_info.hThread);
            DeleteProcThreadAttributeList(self.attr_list);
            ClosePseudoConsole(self.hpc);
            let _ = CloseHandle(self.conin_w);
            let _ = CloseHandle(self.conout_r);
        }
    }
}

/// 从 ConPTY 读取输出。
pub struct ConPtyReader {
    handle: HANDLE,
}

impl Read for ConPtyReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut bytes_read: u32 = 0;
        unsafe {
            windows::Win32::Storage::FileSystem::ReadFile(
                self.handle,
                Some(buf),
                Some(&mut bytes_read),
                None,
            )
            .map_err(|e| io::Error::other(format!("ReadFile: {e}")))?;
        }
        Ok(bytes_read as usize)
    }
}

unsafe impl Send for ConPtyReader {}

/// 向 ConPTY 写入输入。
pub struct ConPtyWriter {
    handle: HANDLE,
}

impl Write for ConPtyWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut bytes_written: u32 = 0;
        unsafe {
            windows::Win32::Storage::FileSystem::WriteFile(
                self.handle,
                Some(buf),
                Some(&mut bytes_written),
                None,
            )
            .map_err(|e| io::Error::other(format!("WriteFile: {e}")))?;
        }
        Ok(bytes_written as usize)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

unsafe impl Send for ConPtyWriter {}

/// 构建 Windows `CREATE_UNICODE_ENVIRONMENT` 所需的 UTF-16 双 NUL 结尾环境块：
/// 继承当前进程环境变量，并强制设置 `TERM=xterm-256color` 与 `COLORTERM=truecolor`。
fn build_child_env_block() -> Vec<u16> {
    let mut vars: Vec<(String, String)> = std::env::vars_os()
        .filter_map(|(k, v)| {
            let ks = k.to_str()?.to_string();
            // 忽略以 '=' 开头的 Windows 内部伪变量（如 `=C:`），或由我们覆盖的变量
            if ks.is_empty()
                || ks.eq_ignore_ascii_case("TERM")
                || ks.eq_ignore_ascii_case("COLORTERM")
                || ks.eq_ignore_ascii_case("TERM_PROGRAM")
            {
                return None;
            }
            Some((ks, v.to_string_lossy().into_owned()))
        })
        .collect();
    vars.push(("TERM".to_string(), "xterm-256color".to_string()));
    vars.push(("COLORTERM".to_string(), "truecolor".to_string()));
    vars.push(("TERM_PROGRAM".to_string(), "tether".to_string()));
    vars.sort_by(|a, b| a.0.to_ascii_lowercase().cmp(&b.0.to_ascii_lowercase()));

    let mut block: Vec<u16> = Vec::new();
    for (k, v) in vars {
        block.extend(format!("{k}={v}\0").encode_utf16());
    }
    block.push(0);
    block
}

fn create_pipe() -> io::Result<(HANDLE, HANDLE)> {
    let mut r = HANDLE::default();
    let mut w = HANDLE::default();
    unsafe {
        CreatePipe(&mut r, &mut w, None, 0)
            .map_err(|e| io::Error::other(format!("CreatePipe: {e}")))?;
    }
    Ok((r, w))
}
