// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Android 10+ USAP (Unspecialized App Process) warm standby slot.
//!
//! Keeps one pre-forked idle process parked on a private `socketpair` with 0% CPU
//! and ~100% COW shared pages. When a `SPAWN` arrives, the parent writes the JSON
//! launch payload over the socketpair (~50-150 us) instead of paying `fork()`
//! latency on the user's tap critical path, then refills a new standby slot
//! shortly after.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::unix::io::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::dispatch;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpawnPayload {
    pub app: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: HashMap<String, String>,
}

/// Environment variables cleared when absent from the caller's live session env
/// so stale values can never leak into a forked child.
const SESSION_ENV_KEYS: &[&str] = &[
    "WAYLAND_DISPLAY",
    "DISPLAY",
    "DBUS_SESSION_BUS_ADDRESS",
    "SLINT_BACKEND",
    "LANG",
    "LC_ALL",
    "LC_MESSAGES",
    "LANGUAGE",
    "PLASMA_MOBILE_LOW_MEMORY",
    "RUSTMA_SNAPSHOT",
    "RUSTMA_HEADLESS",
    "RUSTMA_SCALE",
];

/// Restores default POSIX signal dispositions in a forked child (`SIGCHLD`,
/// `SIGPIPE`, `SIGTERM`, `SIGINT`, `SIGHUP` -> `SIG_DFL`) so child apps like
/// `rustma-qmlkonsole` never inherit `SIG_IGN` or parent signal handlers.
pub fn reset_child_signals() {
    unsafe {
        libc::signal(libc::SIGCHLD, libc::SIG_DFL);
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
        libc::signal(libc::SIGTERM, libc::SIG_DFL);
        libc::signal(libc::SIGINT, libc::SIG_DFL);
        libc::signal(libc::SIGHUP, libc::SIG_DFL);
    }
}

/// Closes parent-owned file descriptors in a forked child (required because we
/// do NOT call `exec()`, so `FD_CLOEXEC` alone does not close them).
pub fn close_fds(fds: &[RawFd]) {
    for &fd in fds {
        if fd >= 0 {
            unsafe {
                libc::close(fd);
            }
        }
    }
}

/// Redirects child stdin (fd 0) to `/dev/null` so background-launched GUI apps
/// never block or interfere with a terminal.
fn detach_stdin() {
    unsafe {
        let devnull = libc::open(c"/dev/null".as_ptr(), libc::O_RDONLY);
        if devnull > 0 {
            libc::dup2(devnull, 0);
            libc::close(devnull);
        }
    }
}

/// Applies the live session environment sent by `plasma_mobile` inside the
/// forked child right before entering the app crate.
pub fn apply_session_env(env: &HashMap<String, String>) {
    if !env.is_empty() {
        for &key in SESSION_ENV_KEYS {
            if !env.contains_key(key) {
                std::env::remove_var(key);
            }
        }
        for (k, v) in env {
            std::env::set_var(k, v);
        }
    }
}

/// Specializes the current child process into the requested app and exits via
/// `libc::_exit` without returning.
pub fn specialize_and_run(payload: SpawnPayload) -> ! {
    // Clear parent-death signal and detach into our own session so restarting
    // rustma-zygote does not terminate already-running apps.
    unsafe {
        libc::prctl(libc::PR_SET_PDEATHSIG, 0, 0, 0, 0);
        libc::setsid();
    }
    detach_stdin();
    apply_session_env(&payload.env);
    let comm = dispatch::canonical_app_name(&payload.app);
    dispatch::set_process_name(comm);

    let code = dispatch::dispatch_app(&payload.app, &payload.args);
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    unsafe { libc::_exit(code) }
}

pub struct UsapSlot {
    pub pid: libc::pid_t,
    pipe: UnixStream,
}

impl UsapSlot {
    /// Pre-forks one idle USAP standby child. Must only be called when the
    /// parent process is strictly single-threaded!
    pub fn spawn(parent_fds_to_close: &[RawFd]) -> Result<Self, String> {
        let (parent_sock, mut child_sock) =
            UnixStream::pair().map_err(|e| format!("socketpair failed: {e}"))?;
        let parent_pid = unsafe { libc::getpid() };

        // SAFETY: Parent is verified single-threaded before fork.
        let pid = unsafe { libc::fork() };
        if pid < 0 {
            return Err(format!("fork failed: {}", std::io::Error::last_os_error()));
        }
        if pid == 0 {
            // === USAP standby child ===
            reset_child_signals();
            // While idle, tie standby lifetime strictly to the Zygote parent so
            // it can NEVER become an orphan if Zygote exits or crashes.
            unsafe {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM, 0, 0, 0);
                if libc::getppid() != parent_pid {
                    libc::_exit(0);
                }
            }
            drop(parent_sock);
            close_fds(parent_fds_to_close);
            dispatch::set_process_name("rustma-usap");

            // Wait quietly (0% CPU) for a length-prefixed JSON SpawnPayload.
            let mut len_buf = [0u8; 4];
            if child_sock.read_exact(&mut len_buf).is_err() {
                unsafe { libc::_exit(0) };
            }
            let len = u32::from_le_bytes(len_buf) as usize;
            if len == 0 || len > 512 * 1024 {
                unsafe { libc::_exit(0) };
            }
            let mut body = vec![0u8; len];
            if child_sock.read_exact(&mut body).is_err() {
                unsafe { libc::_exit(0) };
            }
            let Ok(payload) = serde_json::from_slice::<SpawnPayload>(&body) else {
                unsafe { libc::_exit(1) };
            };
            // Acknowledge handoff and close pipe before specializing.
            let _ = child_sock.write_all(b"K");
            let _ = child_sock.flush();
            drop(child_sock);

            specialize_and_run(payload);
        }

        // === Parent ===
        drop(child_sock);
        let _ = parent_sock.set_read_timeout(Some(Duration::from_millis(800)));
        let _ = parent_sock.set_write_timeout(Some(Duration::from_millis(800)));
        Ok(Self {
            pid,
            pipe: parent_sock,
        })
    }

    pub fn raw_fd(&self) -> RawFd {
        self.pipe.as_raw_fd()
    }

    /// Hands off a `SpawnPayload` to this pre-forked standby child.
    /// Consumes the slot and returns the child PID on success.
    pub fn dispatch(mut self, payload: &SpawnPayload) -> Result<libc::pid_t, String> {
        let bytes =
            serde_json::to_vec(payload).map_err(|e| format!("serialize payload failed: {e}"))?;
        let len_buf = (bytes.len() as u32).to_le_bytes();
        self.pipe
            .write_all(&len_buf)
            .and_then(|_| self.pipe.write_all(&bytes))
            .and_then(|_| self.pipe.flush())
            .map_err(|e| format!("usap write failed: {e}"))?;
        let mut ack = [0u8; 1];
        self.pipe
            .read_exact(&mut ack)
            .map_err(|e| format!("usap ack failed: {e}"))?;
        if ack[0] != b'K' {
            return Err("usap bad ack".into());
        }
        Ok(self.pid)
    }

    /// Terminates an idle USAP standby cleanly during shutdown or config toggle.
    pub fn terminate(self) {
        let pid = self.pid;
        drop(self.pipe); // EOF makes the standby exit immediately
        unsafe {
            libc::kill(pid, libc::SIGTERM);
        }
    }
}
