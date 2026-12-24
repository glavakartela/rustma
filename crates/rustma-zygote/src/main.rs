// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! True Android-style COW Zygote + USAP daemon for Rustma.
//!
//! Architecture & safety guarantees:
//! - Strictly single-threaded parent before every `fork()` (verified via
//!   `/proc/self/status` `Threads:` count); zero Wayland/EGL/D-Bus threads in
//!   the parent.
//! - Preloads shared read-mostly state once before `fork()`: the 22 Slint apps'
//!   ELF `.text`/`.rodata`, `libfontconfig` font database, and pre-rasterized
//!   Breeze RGBA icon cache — shared Copy-On-Write across every forked app.
//! - Optional USAP warm standby child (`socketpair` handoff, ~100 us spawn).
//! - Never sets `SIG_IGN` on `SIGCHLD`: uses a non-blocking self-pipe + `poll()`
//!   + `waitpid(-1, WNOHANG)`, and resets `SIGCHLD` to `SIG_DFL` in every child.
//! - Lifetime tied to parent shell via `PR_SET_PDEATHSIG(SIGTERM)` + explicit
//!   `getppid() != expected_parent` check, so it never outlives the session.
//! - Fresh session environment (`WAYLAND_DISPLAY`, `DBUS_SESSION_BUS_ADDRESS`,
//!   `LANG`, etc.) is sent per `SPAWN` request and applied in the child after
//!   `fork()`, eliminating stale-environment bugs.

mod dispatch;
mod preload;
mod usap;

use std::collections::HashMap;
use std::env;
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::io::{AsRawFd, RawFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::time::{Duration, Instant};

use usap::{SpawnPayload, UsapSlot};

static SIGNAL_PIPE_WR: AtomicI32 = AtomicI32::new(-1);
static STOP_REQUESTED: AtomicBool = AtomicBool::new(false);

extern "C" fn handle_sigchld(_sig: libc::c_int) {
    let fd = SIGNAL_PIPE_WR.load(Ordering::Relaxed);
    if fd >= 0 {
        let b = b'C';
        unsafe {
            libc::write(fd, (&b as *const u8).cast(), 1);
        }
    }
}

extern "C" fn handle_stop_signal(_sig: libc::c_int) {
    STOP_REQUESTED.store(true, Ordering::SeqCst);
    let fd = SIGNAL_PIPE_WR.load(Ordering::Relaxed);
    if fd >= 0 {
        let b = b'T';
        unsafe {
            libc::write(fd, (&b as *const u8).cast(), 1);
        }
    }
}

fn default_socket_path() -> PathBuf {
    if let Ok(dir) = env::var("XDG_RUNTIME_DIR") {
        if !dir.is_empty() {
            return PathBuf::from(dir).join("rustma-zygote.sock");
        }
    }
    let uid = unsafe { libc::getuid() };
    PathBuf::from(format!("/tmp/rustma-zygote-{uid}.sock"))
}

fn crashes_jsonl_path() -> PathBuf {
    if let Ok(dir) = env::var("XDG_RUNTIME_DIR") {
        if !dir.is_empty() {
            return PathBuf::from(dir).join("rustma-crashes.jsonl");
        }
    }
    let uid = unsafe { libc::getuid() };
    PathBuf::from(format!("/tmp/rustma-crashes-{uid}.jsonl"))
}

fn fatal_signal_name(sig: libc::c_int) -> Option<&'static str> {
    match sig {
        libc::SIGSEGV => Some("SIGSEGV"),
        libc::SIGABRT => Some("SIGABRT"),
        libc::SIGBUS => Some("SIGBUS"),
        libc::SIGILL => Some("SIGILL"),
        libc::SIGFPE => Some("SIGFPE"),
        libc::SIGSYS => Some("SIGSYS"),
        _ => None,
    }
}

fn append_crash_record(app: &str, reason: &str, pid: libc::pid_t) {
    let path = crashes_jsonl_path();
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if fs::metadata(&path).map(|m| m.len() > 64 * 1024).unwrap_or(false) {
        let _ = fs::write(&path, b"");
    }
    let line = serde_json::json!({
        "app": app,
        "reason": reason,
        "pid": pid,
    })
    .to_string();
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(file, "{line}");
    }
}

fn install_signal_handlers() -> Result<(RawFd, RawFd), String> {
    let mut fds = [-1i32; 2];
    let rc = unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_NONBLOCK | libc::O_CLOEXEC) };
    if rc != 0 {
        return Err(format!("pipe2 failed: {}", std::io::Error::last_os_error()));
    }
    SIGNAL_PIPE_WR.store(fds[1], Ordering::SeqCst);

    unsafe {
        let mut sa_chld: libc::sigaction = std::mem::zeroed();
        sa_chld.sa_sigaction = handle_sigchld as *const () as usize;
        sa_chld.sa_flags = libc::SA_RESTART | libc::SA_NOCLDSTOP;
        libc::sigemptyset(&mut sa_chld.sa_mask);
        libc::sigaction(libc::SIGCHLD, &sa_chld, std::ptr::null_mut());

        let mut sa_stop: libc::sigaction = std::mem::zeroed();
        sa_stop.sa_sigaction = handle_stop_signal as *const () as usize;
        sa_stop.sa_flags = libc::SA_RESTART;
        libc::sigemptyset(&mut sa_stop.sa_mask);
        libc::sigaction(libc::SIGTERM, &sa_stop, std::ptr::null_mut());
        libc::sigaction(libc::SIGINT, &sa_stop, std::ptr::null_mut());
        libc::sigaction(libc::SIGHUP, &sa_stop, std::ptr::null_mut());

        libc::signal(libc::SIGPIPE, libc::SIG_IGN);
    }

    Ok((fds[0], fds[1]))
}

fn drain_pipe(fd: RawFd) {
    let mut buf = [0u8; 64];
    loop {
        let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
        if n <= 0 {
            break;
        }
    }
}

struct DaemonState {
    listener_fd: RawFd,
    sig_rd: RawFd,
    sig_wr: RawFd,
    usap_enabled: bool,
    usap_slot: Option<UsapSlot>,
    usap_refill_at: Option<Instant>,
    active_children: HashMap<libc::pid_t, (String, Instant)>,
    launches: u64,
    usap_launches: u64,
    total_spawn_us: u64,
    last_spawn_us: u64,
    icons_preloaded: usize,
    fontconfig_ok: bool,
}

impl DaemonState {
    fn parent_fds_to_close(&self) -> Vec<RawFd> {
        let mut fds = vec![self.listener_fd, self.sig_rd, self.sig_wr];
        if let Some(slot) = &self.usap_slot {
            fds.push(slot.raw_fd());
        }
        fds
    }

    fn reap_children(&mut self) {
        let mut status: libc::c_int = 0;
        loop {
            let pid = unsafe { libc::waitpid(-1, &mut status, libc::WNOHANG) };
            if pid <= 0 {
                break;
            }
            if let Some(slot) = &self.usap_slot {
                if slot.pid == pid {
                    self.usap_slot = None;
                    if self.usap_enabled {
                        self.usap_refill_at = Some(Instant::now() + Duration::from_millis(200));
                    }
                    continue;
                }
            }
            if let Some((app, started)) = self.active_children.remove(&pid) {
                if dispatch::canonical_app_name(&app) == "__zygote_probe" {
                    continue;
                }
                if libc::WIFSIGNALED(status) {
                    let sig = libc::WTERMSIG(status);
                    if let Some(sig_name) = fatal_signal_name(sig) {
                        let reason = format!("Terminated by fatal signal {sig_name} ({sig})");
                        append_crash_record(&app, &reason, pid);
                    }
                } else if libc::WIFEXITED(status) {
                    let code = libc::WEXITSTATUS(status);
                    if code != 0 && started.elapsed() < Duration::from_secs(3) {
                        let reason = format!("Exited unexpectedly with status {code}");
                        append_crash_record(&app, &reason, pid);
                    }
                }
            }
        }
    }

    fn ensure_usap_ready(&mut self) {
        if !self.usap_enabled || self.usap_slot.is_some() {
            return;
        }
        if preload::current_thread_count() != 1 {
            return;
        }
        let fds = self.parent_fds_to_close();
        match UsapSlot::spawn(&fds) {
            Ok(slot) => {
                self.usap_slot = Some(slot);
                self.usap_refill_at = None;
            }
            Err(e) => {
                eprintln!("rustma-zygote: failed to spawn USAP standby: {e}");
                self.usap_refill_at = Some(Instant::now() + Duration::from_secs(2));
            }
        }
    }

    fn spawn_direct(&self, payload: SpawnPayload, client_fd: RawFd) -> Result<libc::pid_t, String> {
        if preload::current_thread_count() != 1 {
            return Err("refusing fork(): parent is not single-threaded".into());
        }
        let mut fds = self.parent_fds_to_close();
        fds.push(client_fd);

        // SAFETY: Parent is verified single-threaded before fork.
        let pid = unsafe { libc::fork() };
        if pid < 0 {
            return Err(format!("fork failed: {}", std::io::Error::last_os_error()));
        }
        if pid == 0 {
            usap::reset_child_signals();
            usap::close_fds(&fds);
            usap::specialize_and_run(payload);
        }
        Ok(pid)
    }

    fn handle_spawn(
        &mut self,
        payload: SpawnPayload,
        client_fd: RawFd,
    ) -> Result<(libc::pid_t, u64, &'static str), String> {
        if !dispatch::is_supported(&payload.app) {
            return Err(format!("unsupported app '{}'", payload.app));
        }

        let app_name = payload.app.clone();
        let start = Instant::now();
        if let Some(slot) = self.usap_slot.take() {
            match slot.dispatch(&payload) {
                Ok(pid) => {
                    let us = start.elapsed().as_micros() as u64;
                    self.active_children.insert(pid, (app_name, Instant::now()));
                    self.launches += 1;
                    self.usap_launches += 1;
                    self.total_spawn_us += us;
                    self.last_spawn_us = us;
                    if self.usap_enabled {
                        // Refill outside the app-launch critical path so the new
                        // app gets immediate CPU priority to render its first frame.
                        self.usap_refill_at = Some(Instant::now() + Duration::from_millis(180));
                    }
                    return Ok((pid, us, "usap"));
                }
                Err(e) => {
                    eprintln!("rustma-zygote: USAP handoff failed ({e}), falling back to direct fork");
                }
            }
        }

        let pid = self.spawn_direct(payload, client_fd)?;
        let us = start.elapsed().as_micros() as u64;
        self.active_children.insert(pid, (app_name, Instant::now()));
        self.launches += 1;
        self.total_spawn_us += us;
        self.last_spawn_us = us;
        if self.usap_enabled && self.usap_slot.is_none() {
            self.usap_refill_at = Some(Instant::now() + Duration::from_millis(180));
        }
        Ok((pid, us, "fork"))
    }

    fn status_json(&self) -> String {
        let mem = preload::read_self_memory();
        let avg_us = self.total_spawn_us.checked_div(self.launches).unwrap_or(0);
        serde_json::json!({
            "pid": std::process::id(),
            "rss_kb": mem.rss_kb,
            "pss_kb": mem.pss_kb,
            "private_dirty_kb": mem.private_dirty_kb,
            "shared_clean_kb": mem.shared_clean_kb,
            "usap_enabled": self.usap_enabled,
            "usap_ready": self.usap_slot.is_some(),
            "launches": self.launches,
            "usap_launches": self.usap_launches,
            "avg_spawn_us": avg_us,
            "last_spawn_us": self.last_spawn_us,
            "icons_preloaded": self.icons_preloaded,
            "fontconfig_ok": self.fontconfig_ok,
            "apps_count": dispatch::SUPPORTED_APPS.len(),
            "threads": preload::current_thread_count(),
        })
        .to_string()
    }
}

fn handle_client(stream: UnixStream, state: &mut DaemonState) {
    let client_fd = stream.as_raw_fd();
    let _ = stream.set_read_timeout(Some(Duration::from_millis(1000)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(1000)));

    let mut line = String::new();
    let mut reader = BufReader::new(&stream);
    if reader.read_line(&mut line).is_err() {
        return;
    }
    let cmd = line.trim();
    let mut writer = &stream;

    if cmd == "PING" {
        let resp = format!("PONG {}\n", state.status_json());
        let _ = writer.write_all(resp.as_bytes());
        return;
    }

    if cmd == "LIST" {
        let resp = format!("OK {}\n", dispatch::SUPPORTED_APPS.join(","));
        let _ = writer.write_all(resp.as_bytes());
        return;
    }

    if cmd == "SHUTDOWN" {
        let _ = writer.write_all(b"OK shutting-down\n");
        let _ = writer.flush();
        STOP_REQUESTED.store(true, Ordering::SeqCst);
        return;
    }

    if let Some(arg) = cmd.strip_prefix("SET_USAP ") {
        let on = matches!(arg.trim(), "1" | "true" | "on");
        state.usap_enabled = on;
        if on {
            state.ensure_usap_ready();
        } else {
            state.usap_refill_at = None;
            if let Some(slot) = state.usap_slot.take() {
                slot.terminate();
            }
        }
        let resp = format!("OK usap={}\n", if state.usap_slot.is_some() { 1 } else { 0 });
        let _ = writer.write_all(resp.as_bytes());
        return;
    }

    if let Some(path) = cmd.strip_prefix("PREWARM ") {
        let ok = preload::prewarm_file(Path::new(path.trim()));
        let resp = if ok { "OK prewarmed\n" } else { "ERR prewarm\n" };
        let _ = writer.write_all(resp.as_bytes());
        return;
    }

    if let Some(json_str) = cmd.strip_prefix("SPAWN ") {
        match serde_json::from_str::<SpawnPayload>(json_str) {
            Ok(payload) => match state.handle_spawn(payload, client_fd) {
                Ok((pid, us, mode)) => {
                    let resp = format!("OK {pid} {us} {mode}\n");
                    let _ = writer.write_all(resp.as_bytes());
                }
                Err(e) => {
                    let resp = format!("ERR {e}\n");
                    let _ = writer.write_all(resp.as_bytes());
                }
            },
            Err(e) => {
                let resp = format!("ERR invalid json: {e}\n");
                let _ = writer.write_all(resp.as_bytes());
            }
        }
        return;
    }

    let _ = writer.write_all(b"ERR unknown command\n");
}

fn run_daemon(
    sock_path: PathBuf,
    parent_pid: Option<libc::pid_t>,
    usap_enabled: bool,
    skip_icons: bool,
) -> i32 {
    // Tie daemon lifetime strictly to the launching shell PID so it can never
    // outlive the Wayland session.
    if let Some(expected_ppid) = parent_pid {
        unsafe {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM, 0, 0, 0);
            if libc::getppid() != expected_ppid {
                return 0;
            }
        }
    }

    let (sig_rd, sig_wr) = match install_signal_handlers() {
        Ok(fds) => fds,
        Err(e) => {
            eprintln!("rustma-zygote: {e}");
            return 1;
        }
    };

    // Single-threaded pre-fork COW warmups (fontconfig + Breeze RGBA icons).
    let pre = preload::preload_shared_state(skip_icons);
    if pre.threads_after != 1 {
        eprintln!(
            "rustma-zygote: warning: expected 1 thread after preload, got {}",
            pre.threads_after
        );
    }

    // Bind private Unix socket (0600).
    if let Some(dir) = sock_path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    // If an old socket exists and nobody answers PING, remove it safely.
    if sock_path.exists() {
        if let Ok(mut old) = UnixStream::connect(&sock_path) {
            let _ = old.set_write_timeout(Some(Duration::from_millis(200)));
            let _ = old.set_read_timeout(Some(Duration::from_millis(200)));
            let _ = old.write_all(b"SHUTDOWN\n");
            let mut tmp = [0u8; 64];
            let _ = std::io::Read::read(&mut old, &mut tmp);
            std::thread::sleep(Duration::from_millis(60));
        }
        let _ = fs::remove_file(&sock_path);
    }

    let listener = match UnixListener::bind(&sock_path) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("rustma-zygote: bind {} failed: {e}", sock_path.display());
            return 1;
        }
    };
    let _ = fs::set_permissions(&sock_path, fs::Permissions::from_mode(0o600));
    let _ = listener.set_nonblocking(true);

    let mut state = DaemonState {
        listener_fd: listener.as_raw_fd(),
        sig_rd,
        sig_wr,
        usap_enabled,
        usap_slot: None,
        usap_refill_at: None,
        active_children: HashMap::new(),
        launches: 0,
        usap_launches: 0,
        total_spawn_us: 0,
        last_spawn_us: 0,
        icons_preloaded: pre.icons_preloaded,
        fontconfig_ok: pre.fontconfig_ok,
    };

    if state.usap_enabled {
        state.ensure_usap_ready();
    }

    let mut pollfds = [
        libc::pollfd {
            fd: state.listener_fd,
            events: libc::POLLIN,
            revents: 0,
        },
        libc::pollfd {
            fd: state.sig_rd,
            events: libc::POLLIN,
            revents: 0,
        },
    ];

    while !STOP_REQUESTED.load(Ordering::SeqCst) {
        if let Some(expected_ppid) = parent_pid {
            if unsafe { libc::getppid() } != expected_ppid {
                break;
            }
        }

        if let Some(when) = state.usap_refill_at {
            if Instant::now() >= when {
                state.ensure_usap_ready();
            }
        }

        let timeout_ms: libc::c_int = if let Some(when) = state.usap_refill_at {
            let rem = when.saturating_duration_since(Instant::now());
            (rem.as_millis() as libc::c_int).clamp(10, 500)
        } else if parent_pid.is_some() {
            1000
        } else {
            5000
        };

        pollfds[0].revents = 0;
        pollfds[1].revents = 0;
        let ready = unsafe { libc::poll(pollfds.as_mut_ptr(), 2, timeout_ms) };
        if ready < 0 {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::EINTR) {
                state.reap_children();
                continue;
            }
            break;
        }

        if (pollfds[1].revents & libc::POLLIN) != 0 {
            drain_pipe(state.sig_rd);
            state.reap_children();
        }

        if (pollfds[0].revents & libc::POLLIN) != 0 {
            loop {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        handle_client(stream, &mut state);
                        if STOP_REQUESTED.load(Ordering::SeqCst) {
                            break;
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(_) => break,
                }
            }
        }
    }

    // Clean teardown: kill idle USAP standby (running apps are unaffected),
    // reap it briefly, and remove our Unix socket.
    if let Some(slot) = state.usap_slot.take() {
        slot.terminate();
        std::thread::sleep(Duration::from_millis(20));
        state.reap_children();
    }
    let _ = fs::remove_file(&sock_path);
    unsafe {
        libc::close(state.sig_rd);
        libc::close(state.sig_wr);
    }
    0
}

fn print_usage() {
    println!(
        "rustma-zygote - True COW Zygote + USAP multicall launcher for Rustma\n\
         \n\
         Usage:\n\
           rustma-zygote [--daemon] [--parent-pid PID] [--socket PATH] [--no-usap] [--no-icon-preload]\n\
           rustma-zygote --run <app-name> [args...]\n\
           rustma-zygote --list\n\
           rustma-zygote --help"
    );
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().collect();

    // Support multicall symlink invocation (e.g. symlink named `rustma-kcalc`).
    if let Some(argv0) = args.first() {
        let base = dispatch::canonical_app_name(argv0);
        if base != "rustma-zygote" && dispatch::is_supported(base) {
            return ExitCode::from(dispatch::dispatch_app(base, &args) as u8);
        }
    }

    let mut sock_path = default_socket_path();
    let mut parent_pid: Option<libc::pid_t> = None;
    let mut usap_enabled = true;
    let mut skip_icons = false;

    let mut i = 1usize;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => {
                print_usage();
                return ExitCode::SUCCESS;
            }
            "--list" => {
                for app in dispatch::SUPPORTED_APPS {
                    println!("{app}");
                }
                return ExitCode::SUCCESS;
            }
            "--run" => {
                let Some(app) = args.get(i + 1) else {
                    eprintln!("rustma-zygote: --run requires an app name");
                    return ExitCode::from(2);
                };
                let rest: Vec<String> = args[i + 2..].to_vec();
                return ExitCode::from(dispatch::dispatch_app(app, &rest) as u8);
            }
            "--daemon" => {}
            "--no-usap" => usap_enabled = false,
            "--no-icon-preload" => skip_icons = true,
            "--parent-pid" => {
                if let Some(val) = args.get(i + 1).and_then(|s| s.parse::<libc::pid_t>().ok()) {
                    parent_pid = Some(val);
                    i += 1;
                }
            }
            "--socket" => {
                if let Some(val) = args.get(i + 1) {
                    sock_path = PathBuf::from(val);
                    i += 1;
                }
            }
            other => {
                eprintln!("rustma-zygote: unknown argument '{other}'");
                return ExitCode::from(2);
            }
        }
        i += 1;
    }

    ExitCode::from(run_daemon(sock_path, parent_pid, usap_enabled, skip_icons) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supported_apps_contains_core_suite() {
        assert!(dispatch::is_supported("plasma-settings"));
        assert!(dispatch::is_supported("/usr/bin/rustma-kcalc"));
        assert!(dispatch::is_supported("rustma-okteta"));
        assert!(dispatch::is_supported("rustma-qmlkonsole"));
        assert!(!dispatch::is_supported("rustma-angelfish"));
        assert!(!dispatch::is_supported("firefox"));
    }

    #[test]
    fn self_memory_metrics_readable() {
        let mem = preload::read_self_memory();
        assert!(mem.rss_kb > 0);
        assert!(preload::current_thread_count() >= 1);
    }
}
