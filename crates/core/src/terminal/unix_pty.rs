//! Unix PTY 实现（macOS / Linux）。
//!
//! 使用 `forkpty` 创建伪终端并启动子进程。

use std::ffi::CString;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, OwnedFd, RawFd};

use nix::pty::forkpty;
use nix::sys::signal::{kill, Signal};
use nix::sys::wait::{waitpid, WaitPidFlag, WaitStatus};
use nix::unistd::execvp;

use super::grid::Size;

/// Unix PTY 实例，管理伪终端和子进程。
pub struct UnixPty {
    master: OwnedFd,
    child_pid: nix::unistd::Pid,
}

impl UnixPty {
    /// 创建 PTY 并启动子进程。
    pub fn spawn(program: &str, size: Size) -> io::Result<Self> {
        let winsize = nix::pty::Winsize {
            ws_row: size.rows,
            ws_col: size.cols,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        let c_program = CString::new(program)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;

        let fork_result = unsafe { forkpty(Some(&winsize), None) }
            .map_err(|e| io::Error::new(io::ErrorKind::Other, format!("forkpty: {e}")))?;

        match fork_result {
            nix::pty::ForkptyResult::Parent { master, child } => Ok(Self {
                master,
                child_pid: child,
            }),
            nix::pty::ForkptyResult::Child => {
                // 仅设置必要的终端环境变量；fork 后避免复杂分配或 `?` 返回
                if std::env::var_os("TERM").is_none() {
                    unsafe {
                        let k = b"TERM\0";
                        let v = b"xterm-256color\0";
                        libc::setenv(
                            k.as_ptr() as *const libc::c_char,
                            v.as_ptr() as *const libc::c_char,
                            1,
                        );
                    }
                }
                if std::env::var_os("COLORTERM").is_none() {
                    unsafe {
                        let k = b"COLORTERM\0";
                        let v = b"truecolor\0";
                        libc::setenv(
                            k.as_ptr() as *const libc::c_char,
                            v.as_ptr() as *const libc::c_char,
                            1,
                        );
                    }
                }
                unsafe {
                    let k = b"TERM_PROGRAM\0";
                    let v = b"tether\0";
                    libc::setenv(
                        k.as_ptr() as *const libc::c_char,
                        v.as_ptr() as *const libc::c_char,
                        1,
                    );
                }
                let _ = execvp(&c_program, &[c_program.clone()]);
                unsafe { libc::_exit(127) };
            }
        }
    }

    /// 获取 reader（读取进程输出）。
    pub fn reader(&self) -> UnixPtyReader {
        UnixPtyReader {
            fd: self.master.as_raw_fd(),
        }
    }

    /// 获取 writer（写入进程输入）。
    pub fn writer(&self) -> UnixPtyWriter {
        UnixPtyWriter {
            fd: self.master.as_raw_fd(),
        }
    }

    /// 调整终端大小（macOS / Linux 通用 ioctl TIOCSWINSZ）。
    pub fn resize(&self, size: Size) -> io::Result<()> {
        let winsize = libc::winsize {
            ws_row: size.rows,
            ws_col: size.cols,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        let rc = unsafe { libc::ioctl(self.master.as_raw_fd(), libc::TIOCSWINSZ, &winsize) };
        if rc == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }

    /// 子进程是否仍在运行。
    pub fn is_alive(&self) -> bool {
        match waitpid(self.child_pid, Some(WaitPidFlag::WNOHANG)) {
            Ok(WaitStatus::StillAlive) => true,
            Ok(_) | Err(_) => false,
        }
    }
}

impl Drop for UnixPty {
    fn drop(&mut self) {
        let _ = kill(self.child_pid, Signal::SIGHUP);
        let _ = waitpid(self.child_pid, Some(WaitPidFlag::WNOHANG));
        // OwnedFd 自动关闭 master fd
    }
}

/// 从 PTY 读取输出。
pub struct UnixPtyReader {
    fd: RawFd,
}

impl Read for UnixPtyReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            let n = unsafe { libc::read(self.fd, buf.as_mut_ptr() as *mut _, buf.len()) };
            if n >= 0 {
                return Ok(n as usize);
            }
            let err = io::Error::last_os_error();
            match err.raw_os_error() {
                Some(libc::EINTR) => continue,
                // macOS/Linux 上子进程关闭 slave PTY 后 read 会返回 EIO，按正常 EOF 处理
                Some(libc::EIO) => return Ok(0),
                _ => return Err(err),
            }
        }
    }
}

unsafe impl Send for UnixPtyReader {}

/// 向 PTY 写入输入。
pub struct UnixPtyWriter {
    fd: RawFd,
}

impl Write for UnixPtyWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        loop {
            let n = unsafe { libc::write(self.fd, buf.as_ptr() as *const _, buf.len()) };
            if n >= 0 {
                return Ok(n as usize);
            }
            let err = io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            return Err(err);
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

unsafe impl Send for UnixPtyWriter {}
