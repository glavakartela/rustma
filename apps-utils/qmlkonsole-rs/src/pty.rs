// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::ffi::{CStr, CString};
use std::io;
use std::os::fd::RawFd;
use std::sync::mpsc::{self, Receiver};
use std::thread;

/// A live Linux PTY shell session backed by POSIX `posix_openpt`/`fork`/`exec`.
pub struct PtySession {
    master_fd: RawFd,
    child_pid: libc::pid_t,
    rx: Receiver<Vec<u8>>,
    exited: bool,
}

fn open_pty_pair(cols: u16, rows: u16) -> io::Result<(RawFd, RawFd)> {
    unsafe {
        let master = libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY);
        if master < 0 {
            return Err(io::Error::last_os_error());
        }
        if libc::grantpt(master) != 0 || libc::unlockpt(master) != 0 {
            let err = io::Error::last_os_error();
            libc::close(master);
            return Err(err);
        }

        let mut name_buf = [0 as libc::c_char; 256];
        if libc::ptsname_r(master, name_buf.as_mut_ptr(), name_buf.len()) != 0 {
            let err = io::Error::last_os_error();
            libc::close(master);
            return Err(err);
        }

        let slave = libc::open(name_buf.as_ptr(), libc::O_RDWR | libc::O_NOCTTY);
        if slave < 0 {
            let err = io::Error::last_os_error();
            libc::close(master);
            return Err(err);
        }

        let ws = libc::winsize {
            ws_row: rows.max(2),
            ws_col: cols.max(10),
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        let _ = libc::ioctl(master, libc::TIOCSWINSZ, &ws);
        Ok((master, slave))
    }
}

impl PtySession {
    pub fn spawn(cols: u16, rows: u16, cwd: Option<&str>) -> io::Result<Self> {
        let (master, slave) = open_pty_pair(cols, rows)?;

        let shell = std::env::var("SHELL")
            .ok()
            .filter(|s| !s.is_empty() && std::path::Path::new(s).exists())
            .unwrap_or_else(|| {
                if std::path::Path::new("/bin/bash").exists() {
                    "/bin/bash".to_string()
                } else {
                    "/bin/sh".to_string()
                }
            });

        let c_shell = CString::new(shell.clone()).unwrap_or_else(|_| CString::new("/bin/sh").unwrap());
        let c_cwd = cwd.and_then(|d| CString::new(d).ok());

        let pid = unsafe { libc::fork() };
        if pid < 0 {
            let err = io::Error::last_os_error();
            unsafe {
                libc::close(master);
                libc::close(slave);
            }
            return Err(err);
        }

        if pid == 0 {
            // Child process: establish new session & controlling terminal
            unsafe {
                libc::close(master);
                libc::setsid();
                let _ = libc::ioctl(slave, libc::TIOCSCTTY as _, 0);

                libc::dup2(slave, libc::STDIN_FILENO);
                libc::dup2(slave, libc::STDOUT_FILENO);
                libc::dup2(slave, libc::STDERR_FILENO);
                if slave > libc::STDERR_FILENO {
                    libc::close(slave);
                }

                // Reset default signal handlers
                libc::signal(libc::SIGINT, libc::SIG_DFL);
                libc::signal(libc::SIGQUIT, libc::SIG_DFL);
                libc::signal(libc::SIGTSTP, libc::SIG_DFL);
                libc::signal(libc::SIGCHLD, libc::SIG_DFL);

                if let Some(ref dir) = c_cwd {
                    let _ = libc::chdir(dir.as_ptr());
                } else if let Ok(home) = std::env::var("HOME") {
                    if let Ok(c_home) = CString::new(home) {
                        let _ = libc::chdir(c_home.as_ptr());
                    }
                }

                let term_k = CStr::from_bytes_with_nul_unchecked(b"TERM\0");
                let term_v = CStr::from_bytes_with_nul_unchecked(b"xterm-256color\0");
                libc::setenv(term_k.as_ptr(), term_v.as_ptr(), 1);

                let ct_k = CStr::from_bytes_with_nul_unchecked(b"COLORTERM\0");
                let ct_v = CStr::from_bytes_with_nul_unchecked(b"truecolor\0");
                libc::setenv(ct_k.as_ptr(), ct_v.as_ptr(), 1);

                let argv: [*const libc::c_char; 2] = [c_shell.as_ptr(), std::ptr::null()];
                libc::execvp(c_shell.as_ptr(), argv.as_ptr());
                libc::_exit(127);
            }
        }

        // Parent process
        unsafe {
            libc::close(slave);
        }

        let (tx, rx) = mpsc::channel::<Vec<u8>>();
        let read_fd = master;
        thread::spawn(move || {
            let mut buf = [0u8; 4096];
            loop {
                let n = unsafe {
                    libc::read(read_fd, buf.as_mut_ptr() as *mut libc::c_void, buf.len())
                };
                if n > 0 {
                    if tx.send(buf[..n as usize].to_vec()).is_err() {
                        break;
                    }
                } else if n == 0 {
                    break;
                } else {
                    let err = io::Error::last_os_error();
                    if err.kind() == io::ErrorKind::Interrupted {
                        continue;
                    }
                    break;
                }
            }
        });

        Ok(Self {
            master_fd: master,
            child_pid: pid,
            rx,
            exited: false,
        })
    }

    pub fn write_bytes(&self, data: &[u8]) {
        if data.is_empty() || self.exited {
            return;
        }
        let mut offset = 0;
        while offset < data.len() {
            let n = unsafe {
                libc::write(
                    self.master_fd,
                    data[offset..].as_ptr() as *const libc::c_void,
                    data.len() - offset,
                )
            };
            if n > 0 {
                offset += n as usize;
            } else {
                let err = io::Error::last_os_error();
                if err.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                break;
            }
        }
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        if self.exited {
            return;
        }
        let ws = libc::winsize {
            ws_row: rows.max(2),
            ws_col: cols.max(10),
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        unsafe {
            let _ = libc::ioctl(self.master_fd, libc::TIOCSWINSZ, &ws);
        }
    }

    /// Drains all pending bytes from the PTY reader thread without blocking.
    /// Returns `(chunks, child_exited)`.
    pub fn drain(&mut self) -> (Vec<u8>, bool) {
        let mut out = Vec::new();
        loop {
            match self.rx.try_recv() {
                Ok(chunk) => out.extend_from_slice(&chunk),
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.exited = true;
                    break;
                }
            }
        }
        (out, self.exited)
    }

    pub fn is_exited(&self) -> bool {
        self.exited
    }
}

impl Drop for PtySession {
    fn drop(&mut self) {
        unsafe {
            let _ = libc::kill(self.child_pid, libc::SIGHUP);
            let _ = libc::close(self.master_fd);
            let mut status: libc::c_int = 0;
            let _ = libc::waitpid(self.child_pid, &mut status, libc::WNOHANG);
        }
    }
}
