// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Rustma Zygote client & ELF prewarm helpers.
//!
//! Communicates over `$XDG_RUNTIME_DIR/rustma-zygote.sock` with the optional
//! `rustma-zygote` daemon (an Android-Zygote-inspired shared-library preloader
//! and fast app launcher). Can be enabled/disabled live via `[Performance]
//! ZygoteEnabled=true|false` in `plasmamobilerc`.

use std::env;
use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::io::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use crate::appconfig;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ZygoteStatus {
    pub pid: u32,
    pub rss_kb: u64,
    pub preloaded_libs: usize,
    pub launches: u64,
}

/// Path to the per-session Zygote Unix domain socket.
pub fn socket_path() -> PathBuf {
    if let Some(runtime) = env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(runtime).join("rustma-zygote.sock");
    }
    let uid = unsafe { libc::getuid() };
    PathBuf::from(format!("/tmp/rustma-zygote-{uid}.sock"))
}

/// Returns whether the Zygote preloader is enabled in `plasmamobilerc`.
/// Defaults to `true` unless `LowMemory=true` is set and `ZygoteEnabled` is unset.
pub fn is_enabled() -> bool {
    if let Some(raw) = appconfig::read_value("Performance", "ZygoteEnabled") {
        return matches!(raw.trim().to_ascii_lowercase().as_str(), "true" | "1" | "yes" | "on");
    }
    let low_mem = env::var_os("PLASMA_MOBILE_LOW_MEMORY").is_some()
        || appconfig::read_bool("General", "LowMemory", false);
    !low_mem
}

/// Advises the Linux kernel to pull a binary or cache file into the RAM page cache
/// ahead of time (`POSIX_FADV_WILLNEED`) so cold launch avoids blocking on slow flash I/O.
pub fn prewarm_file(path: &Path) -> bool {
    let Ok(file) = File::open(path) else {
        return false;
    };
    let fd = file.as_raw_fd();
    // SAFETY: `fd` is a valid open file descriptor for the duration of this call.
    unsafe { libc::posix_fadvise(fd, 0, 0, libc::POSIX_FADV_WILLNEED) == 0 }
}

fn send_command(line: &str, timeout_ms: u64) -> Option<String> {
    let sock = socket_path();
    let mut stream = UnixStream::connect(&sock).ok()?;
    let timeout = Duration::from_millis(timeout_ms);
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    stream.write_all(line.as_bytes()).ok()?;
    if !line.ends_with('\n') {
        stream.write_all(b"\n").ok()?;
    }
    stream.flush().ok()?;
    let mut reader = BufReader::new(stream);
    let mut reply = String::new();
    reader.read_line(&mut reply).ok()?;
    Some(reply.trim().to_owned())
}

/// Queries the running `rustma-zygote` daemon for live telemetry.
pub fn ping() -> Option<ZygoteStatus> {
    let reply = send_command("PING", 80)?;
    parse_pong(&reply)
}

pub fn parse_pong(reply: &str) -> Option<ZygoteStatus> {
    let mut parts = reply.split_whitespace();
    if parts.next()? != "PONG" {
        return None;
    }
    let pid = parts.next()?.parse().ok()?;
    let rss_kb = parts.next()?.parse().ok()?;
    let preloaded_libs = parts.next()?.parse().ok()?;
    let launches = parts.next()?.parse().ok()?;
    Some(ZygoteStatus {
        pid,
        rss_kb,
        preloaded_libs,
        launches,
    })
}

/// Requests `rustma-zygote` to prewarm a binary path into kernel page cache,
/// falling back to direct `posix_fadvise` if the daemon is disabled or offline.
pub fn prewarm_path(path: &Path) {
    if is_enabled() {
        let cmd = format!("PREWARM {}", path.to_string_lossy());
        if send_command(&cmd, 50).is_some() {
            return;
        }
    }
    let _ = prewarm_file(path);
}

/// Launches a command through `rustma-zygote` when enabled and responsive.
/// Returns the spawned child PID on success, or `None` to fall back to direct spawn.
pub fn launch_via_zygote(program: &str, args: &[String]) -> Option<u32> {
    if !is_enabled() {
        return None;
    }
    let mut argv = Vec::with_capacity(args.len() + 1);
    argv.push(program.to_owned());
    argv.extend_from_slice(args);
    let payload = serde_json::to_string(&argv).ok()?;
    let reply = send_command(&format!("LAUNCH {payload}"), 150)?;
    let pid_str = reply.strip_prefix("OK ")?;
    pid_str.trim().parse().ok()
}

/// Stops a running `rustma-zygote` daemon cleanly.
pub fn shutdown() -> bool {
    send_command("SHUTDOWN", 150).is_some()
}

/// Spawns `rustma-zygote` in the background if not already running.
pub fn ensure_started() -> bool {
    if ping().is_some() {
        return true;
    }
    let Some(bin) = find_zygote_binary() else {
        return false;
    };
    Command::new(bin)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .is_ok()
}

fn find_zygote_binary() -> Option<PathBuf> {
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join("rustma-zygote");
            if sibling.is_file() {
                return Some(sibling);
            }
        }
    }
    if let Some(home) = env::var_os("HOME") {
        let local = PathBuf::from(home).join(".local/bin/rustma-zygote");
        if local.is_file() {
            return Some(local);
        }
    }
    for sys in ["/usr/lib/rustma/rustma-zygote", "/usr/bin/rustma-zygote"] {
        let p = PathBuf::from(sys);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_pong_telemetry() {
        let st = parse_pong("PONG 4210 5120 8 17").expect("valid pong");
        assert_eq!(
            st,
            ZygoteStatus {
                pid: 4210,
                rss_kb: 5120,
                preloaded_libs: 8,
                launches: 17,
            }
        );
        assert!(parse_pong("ERR invalid").is_none());
    }

    #[test]
    fn prewarm_file_succeeds_on_existing_file() {
        let exe = env::current_exe().expect("current exe");
        assert!(prewarm_file(&exe));
        assert!(!prewarm_file(Path::new("/nonexistent/rustma-binary-xyz")));
    }
}
