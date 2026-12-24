// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! True Android-style COW Zygote + USAP client and `posix_fadvise` fallback
//! prewarmer for Rustma.
//!
//! Safety guarantees:
//! - `rustma-zygote` is NEVER started before KWin: `plasma_mobile` spawns it
//!   from inside the live Wayland session with `--parent-pid <shell_pid>`, so
//!   `PR_SET_PDEATHSIG(SIGTERM)` guarantees it exits when the session ends.
//! - Every `SPAWN` request transmits the caller's live session environment
//!   (`WAYLAND_DISPLAY`, `DBUS_SESSION_BUS_ADDRESS`, `LANG`, etc.) so forked
//!   apps never inherit stale environments.
//! - If Zygote is disabled or unavailable, `spawn_cow` returns `None` and the
//!   shell transparently falls back to direct `Command::new` execution.

use std::collections::HashMap;
use std::env;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::io::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use crate::appconfig;

/// All 22 pure-Slint Rustma app binaries hosted inside `rustma-zygote` for
/// direct Copy-On-Write `fork()` without `exec()`.
pub const ZYGOTE_APPS: &[&str] = &[
    "plasma-settings",
    "rustma-kcalc",
    "rustma-dialer",
    "rustma-phonebook",
    "rustma-spacebar",
    "rustma-kclock",
    "rustma-kweather",
    "rustma-qmlkonsole",
    "rustma-ark",
    "rustma-dolphin",
    "rustma-files",
    "rustma-haruna",
    "rustma-kdeconnect",
    "rustma-koko",
    "rustma-krecorder",
    "rustma-kwrite",
    "rustma-marknote",
    "rustma-okteta",
    "rustma-partitionmanager",
    "rustma-editor",
    "rustma-spectacle",
    "rustma-sysmon",
];

/// Default binaries warmed via `posix_fadvise` into kernel page cache when
/// `WarmAtBoot=true` (primarily benefits external/GTK apps like RustFish, plus
/// standalone fallback binaries when Zygote is turned off).
pub const DEFAULT_WARM_BINARIES: &[&str] = &[
    "rustma-angelfish",
    "rustma-zygote",
    "plasma-settings",
    "rustma-qmlkonsole",
    "rustma-dolphin",
    "rustma-kcalc",
    "rustma-okteta",
];

/// Session environment variables forwarded on every `SPAWN` request so forked
/// apps always receive the live Wayland/D-Bus/locale environment.
const FORWARDED_ENV_KEYS: &[&str] = &[
    "WAYLAND_DISPLAY",
    "DISPLAY",
    "DBUS_SESSION_BUS_ADDRESS",
    "XDG_RUNTIME_DIR",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_CACHE_HOME",
    "XDG_CURRENT_DESKTOP",
    "XDG_SESSION_TYPE",
    "LANG",
    "LC_ALL",
    "LC_MESSAGES",
    "LANGUAGE",
    "SLINT_BACKEND",
    "QT_QPA_PLATFORM",
    "PATH",
    "HOME",
    "USER",
    "SHELL",
    "TERM",
    "PLASMA_MOBILE_LOW_MEMORY",
    "RUSTMA_SCALE",
];

/// Returns `true` if `program` (basename or full path) is hosted inside `rustma-zygote`.
pub fn is_zygote_app(program: &str) -> bool {
    let base = Path::new(program)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(program);
    ZYGOTE_APPS.contains(&base)
}

/// Returns whether the true COW Zygote daemon is enabled in `plasmamobilerc`.
pub fn zygote_enabled() -> bool {
    appconfig::read_bool("Performance", "ZygoteEnabled", true)
}

/// Returns whether the Android-style USAP warm standby slot is enabled.
pub fn zygote_usap_enabled() -> bool {
    appconfig::read_bool("Performance", "ZygoteUsap", true)
}

/// Returns whether touching an external app icon prewarms its ELF binary into page cache.
pub fn prewarm_on_press_enabled() -> bool {
    appconfig::read_bool("Performance", "PrewarmOnPress", true)
}

/// Returns whether configured binaries should be warmed once into page cache after login.
pub fn warm_at_boot_enabled() -> bool {
    if cfg!(feature = "lite") {
        return false;
    }
    if let Some(raw) = appconfig::read_value("Performance", "WarmAtBoot") {
        return matches!(
            raw.trim().to_ascii_lowercase().as_str(),
            "true" | "1" | "yes" | "on"
        );
    }
    let low_mem = env::var_os("PLASMA_MOBILE_LOW_MEMORY").is_some()
        || appconfig::read_bool("General", "LowMemory", false);
    !low_mem
}

/// Private per-user Unix socket path for `rustma-zygote`.
pub fn socket_path() -> PathBuf {
    if let Ok(dir) = env::var("XDG_RUNTIME_DIR") {
        if !dir.is_empty() {
            return PathBuf::from(dir).join("rustma-zygote.sock");
        }
    }
    let uid = unsafe { libc::getuid() };
    PathBuf::from(format!("/tmp/rustma-zygote-{uid}.sock"))
}

/// Path to the JSON-lines crash report file written synchronously by `rustma-zygote`.
pub fn crashes_path() -> PathBuf {
    if let Ok(dir) = env::var("XDG_RUNTIME_DIR") {
        if !dir.is_empty() {
            return PathBuf::from(dir).join("rustma-crashes.jsonl");
        }
    }
    let uid = unsafe { libc::getuid() };
    PathBuf::from(format!("/tmp/rustma-crashes-{uid}.jsonl"))
}

fn drain_crash_reports_from(path: &Path) -> Vec<(String, String)> {
    let tmp_path = path.with_extension("jsonl.draining");
    if fs::rename(path, &tmp_path).is_err() {
        return Vec::new();
    }
    let contents = fs::read_to_string(&tmp_path).unwrap_or_default();
    let _ = fs::remove_file(&tmp_path);

    let mut out = Vec::new();
    for line in contents.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) {
            let app = val
                .get("app")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let reason = val
                .get("reason")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if !app.is_empty() && !reason.is_empty() {
                out.push((app.to_owned(), reason.to_owned()));
            }
        }
    }
    out
}

/// Atomically reads and drains `$XDG_RUNTIME_DIR/rustma-crashes.jsonl`,
/// returning `(app, reason)` pairs for crashed COW-forked apps.
pub fn drain_crash_reports() -> Vec<(String, String)> {
    drain_crash_reports_from(&crashes_path())
}

/// Finds the installed `rustma-zygote` executable.
pub fn find_zygote_binary() -> Option<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            dirs.push(dir.to_path_buf());
        }
    }
    if let Some(home) = env::var_os("HOME") {
        dirs.push(PathBuf::from(home).join(".local/bin"));
    }
    dirs.push(PathBuf::from("/usr/lib/rustma"));
    dirs.push(PathBuf::from("/usr/bin"));
    dirs.into_iter()
        .map(|d| d.join("rustma-zygote"))
        .find(|p| p.is_file())
}

fn send_command(cmd: &str, timeout_ms: u64) -> Option<String> {
    let mut stream = UnixStream::connect(socket_path()).ok()?;
    let timeout = Duration::from_millis(timeout_ms);
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    stream.write_all(cmd.as_bytes()).ok()?;
    stream.write_all(b"\n").ok()?;
    stream.flush().ok()?;
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let trimmed = line.trim().to_owned();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

/// Returns `true` if `rustma-zygote` answers `PING`.
pub fn is_daemon_running() -> bool {
    send_command("PING", 150)
        .map(|r| r.starts_with("PONG "))
        .unwrap_or(false)
}

/// Stops a running `rustma-zygote` daemon cleanly.
pub fn stop_daemon() -> bool {
    send_command("SHUTDOWN", 300)
        .map(|r| r.starts_with("OK "))
        .unwrap_or(false)
}

/// Spawns `rustma-zygote` as a direct child of the current shell process
/// (`--parent-pid <self>`) if enabled and not already running.
pub fn ensure_daemon_running() {
    use std::sync::{Mutex, OnceLock};
    use std::time::Instant;

    static SYNC_LOCK: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();

    if env::var_os("RUSTMA_HEADLESS").is_some() || !zygote_enabled() {
        return;
    }
    let Ok(mut last_spawn) = SYNC_LOCK.get_or_init(|| Mutex::new(None)).lock() else {
        return;
    };
    if is_daemon_running() {
        let usap_cmd = if zygote_usap_enabled() {
            "SET_USAP 1"
        } else {
            "SET_USAP 0"
        };
        let _ = send_command(usap_cmd, 200);
        return;
    }
    if let Some(prev) = *last_spawn {
        if prev.elapsed() < Duration::from_millis(600) {
            return;
        }
    }
    let Some(bin) = find_zygote_binary() else {
        return;
    };
    let mut cmd = Command::new(bin);
    cmd.arg("--daemon")
        .arg("--parent-pid")
        .arg(std::process::id().to_string());
    if !zygote_usap_enabled() {
        cmd.arg("--no-usap");
    }
    if cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()
        .is_ok()
    {
        *last_spawn = Some(Instant::now());
    }
}

/// Synchronizes `rustma-zygote` state with `plasmamobilerc` (called on startup
/// and whenever `plasmamobilerc` changes via inotify).
pub fn sync_daemon_with_config() {
    if env::var_os("RUSTMA_HEADLESS").is_some() {
        return;
    }
    if zygote_enabled() {
        ensure_daemon_running();
    } else if is_daemon_running() {
        let _ = stop_daemon();
    }
}

/// Requests `rustma-zygote` to launch `program` via Copy-On-Write `fork()`
/// without `exec()`, transmitting the current live session environment.
/// Returns `Some(child_pid)` on success or `None` to trigger direct fallback.
pub fn spawn_cow(program: &str, args: &[String]) -> Option<u32> {
    if !zygote_enabled() || !is_zygote_app(program) {
        return None;
    }
    let base = Path::new(program)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(program);

    let mut env_map = HashMap::new();
    for &key in FORWARDED_ENV_KEYS {
        if let Ok(val) = env::var(key) {
            if !val.is_empty() {
                env_map.insert(key.to_owned(), val);
            }
        }
    }

    let payload = serde_json::json!({
        "app": base,
        "args": args,
        "env": env_map,
    });
    let cmd = format!("SPAWN {payload}");
    let reply = send_command(&cmd, 500)?;
    let rest = reply.strip_prefix("OK ")?;
    rest.split_whitespace().next()?.parse::<u32>().ok()
}

/// Returns the user-configured list of binary names to warm (or defaults).
pub fn configured_warm_binaries() -> Vec<String> {
    if let Some(raw) = appconfig::read_value("Performance", "WarmApps") {
        let list: Vec<String> = raw
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect();
        if !list.is_empty() {
            return list;
        }
    }
    DEFAULT_WARM_BINARIES
        .iter()
        .map(|s| (*s).to_owned())
        .collect()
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

/// Warms a single binary path directly into kernel page cache.
pub fn prewarm_path(path: &Path) {
    let _ = prewarm_file(path);
}

fn warm_dir_files(dir: &Path, limit: usize) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten().take(limit) {
        let path = entry.path();
        if path.is_file() {
            let _ = prewarm_file(&path);
        }
    }
}

/// Pulls configured binaries and fontconfig caches into the kernel page cache.
/// Returns the number of binaries warmed.
pub fn warm_configured_apps() -> usize {
    let mut search_dirs: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            search_dirs.push(dir.to_path_buf());
        }
    }
    if let Some(home) = env::var_os("HOME") {
        let h = PathBuf::from(&home);
        search_dirs.push(h.join(".local/bin"));
        warm_dir_files(&h.join(".cache/fontconfig"), 16);
    }
    search_dirs.push(PathBuf::from("/usr/lib/rustma"));
    search_dirs.push(PathBuf::from("/usr/bin"));
    warm_dir_files(Path::new("/var/cache/fontconfig"), 16);

    let mut warmed = 0usize;
    for bin in configured_warm_binaries() {
        for dir in &search_dirs {
            let candidate = dir.join(&bin);
            if candidate.is_file() {
                if prewarm_file(&candidate) {
                    warmed += 1;
                }
                break;
            }
        }
    }
    warmed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prewarm_file_succeeds_on_existing_file() {
        let exe = env::current_exe().expect("current exe");
        assert!(prewarm_file(&exe));
        assert!(!prewarm_file(Path::new("/nonexistent/rustma-binary-xyz")));
    }

    #[test]
    fn zygote_app_classification_is_accurate() {
        assert!(is_zygote_app("plasma-settings"));
        assert!(is_zygote_app("/home/evgeniy/.local/bin/rustma-okteta"));
        assert!(is_zygote_app("rustma-qmlkonsole"));
        assert!(!is_zygote_app("rustma-angelfish"));
        assert!(!is_zygote_app("firefox"));
    }

    #[test]
    fn drain_crash_reports_reads_and_clears_jsonl() {
        let dir = env::temp_dir().join(format!("rustma-zygote-drain-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let path = dir.join("rustma-crashes.jsonl");
        let _ = fs::remove_file(&path);

        assert!(drain_crash_reports_from(&path).is_empty());

        fs::write(
            &path,
            "{\"app\":\"rustma-kcalc\",\"reason\":\"SIGSEGV\",\"pid\":1234}\n\
             not-json\n\
             {\"app\":\"rustma-files\",\"reason\":\"Exited with code 1\",\"pid\":5678}\n",
        )
        .expect("write crash jsonl");

        let reports = drain_crash_reports_from(&path);
        assert_eq!(
            reports,
            vec![
                ("rustma-kcalc".to_owned(), "SIGSEGV".to_owned()),
                ("rustma-files".to_owned(), "Exited with code 1".to_owned()),
            ]
        );
        assert!(drain_crash_reports_from(&path).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}
