// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! `rustma-zygote` — optional Android-Zygote-inspired app preloader & fast launcher.
//!
//! Keeps core Wayland / Slint / font / graphics shared libraries hot in kernel
//! shared page cache, warms frequently used Rustma binaries with `posix_fadvise`,
//! and spawns apps directly over a local Unix socket (`$XDG_RUNTIME_DIR/rustma-zygote.sock`)
//! without spawning `gio` or re-parsing `.desktop` files on every tap.

use std::env;
use std::ffi::CString;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use plasma_mobile::zygote;

/// Shared libraries kept mapped in the daemon so their clean read-only pages
/// stay resident in kernel page cache across all Rustma apps.
const PRELOAD_LIBS: &[&str] = &[
    "libwayland-client.so.0",
    "libxkbcommon.so.0",
    "libfontconfig.so.1",
    "libfreetype.so.6",
    "libharfbuzz.so.0",
    "libEGL.so.1",
    "libdbus-1.so.3",
    "libpng16.so.16",
];

/// Frequently launched Rustma binaries warmed into kernel page cache on startup.
const WARM_BINARIES: &[&str] = &[
    "plasma-settings",
    "rustma-qmlkonsole",
    "rustma-dolphin",
    "rustma-angelfish",
    "rustma-kcalc",
    "rustma-dialer",
    "rustma-spacebar",
    "rustma-kclock",
    "rustma-koko",
    "rustma-kwrite",
];

fn configure_signals() {
    // Ignore SIGCHLD (auto-reap spawned apps without zombies) and SIGPIPE.
    // SAFETY: Standard POSIX signal disposition constants.
    unsafe {
        libc::signal(libc::SIGCHLD, libc::SIG_IGN);
        libc::signal(libc::SIGPIPE, libc::SIG_IGN);
    }
}

fn preload_shared_libraries() -> Vec<*mut libc::c_void> {
    let mut handles = Vec::new();
    for lib in PRELOAD_LIBS {
        let Ok(c_name) = CString::new(*lib) else {
            continue;
        };
        // SAFETY: `c_name` is a valid NUL-terminated string. Handles remain open
        // for the daemon's lifetime so clean shared segments stay warm in RAM.
        let handle = unsafe { libc::dlopen(c_name.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
        if !handle.is_null() {
            handles.push(handle);
        }
    }
    handles
}

fn warm_binaries_and_font_cache() {
    let mut search_dirs: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            search_dirs.push(dir.to_path_buf());
        }
    }
    if let Some(home) = env::var_os("HOME") {
        let h = PathBuf::from(&home);
        search_dirs.push(h.join(".local/bin"));
        // Warm user fontconfig cache files
        warm_dir_files(&h.join(".cache/fontconfig"), 16);
    }
    search_dirs.push(PathBuf::from("/usr/lib/rustma"));
    warm_dir_files(Path::new("/var/cache/fontconfig"), 16);

    for bin in WARM_BINARIES {
        for dir in &search_dirs {
            let candidate = dir.join(bin);
            if candidate.is_file() {
                let _ = zygote::prewarm_file(&candidate);
                break;
            }
        }
    }
}

fn warm_dir_files(dir: &Path, limit: usize) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten().take(limit) {
        let path = entry.path();
        if path.is_file() {
            let _ = zygote::prewarm_file(&path);
        }
    }
}

fn self_rss_kb() -> u64 {
    let Ok(status) = fs::read_to_string("/proc/self/status") else {
        return 0;
    };
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            return rest
                .split_whitespace()
                .next()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
        }
    }
    0
}

fn spawn_detached(argv: &[String]) -> Result<u32, String> {
    let program = argv.first().ok_or_else(|| "empty argv".to_owned())?;
    let mut cmd = Command::new(program);
    if argv.len() > 1 {
        cmd.args(&argv[1..]);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // Put child in its own session so it outlives any daemon restart cleanly.
    // SAFETY: `setsid()` is async-signal-safe and called immediately before exec.
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let child = cmd.spawn().map_err(|e| e.to_string())?;
    Ok(child.id())
}

fn handle_client(
    mut stream: UnixStream,
    preloaded_count: usize,
    launches: &Arc<AtomicU64>,
    running: &Arc<AtomicBool>,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_millis(250)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(250)));
    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    });
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return;
    }
    let trimmed = line.trim();
    if trimmed == "PING" {
        let pid = std::process::id();
        let rss = self_rss_kb();
        let count = launches.load(Ordering::Relaxed);
        let _ = writeln!(stream, "PONG {pid} {rss} {preloaded_count} {count}");
    } else if let Some(path_str) = trimmed.strip_prefix("PREWARM ") {
        let path = PathBuf::from(path_str.trim());
        thread::spawn(move || {
            let _ = zygote::prewarm_file(&path);
        });
        let _ = writeln!(stream, "OK");
    } else if let Some(json) = trimmed.strip_prefix("LAUNCH ") {
        match serde_json::from_str::<Vec<String>>(json) {
            Ok(argv) => match spawn_detached(&argv) {
                Ok(child_pid) => {
                    launches.fetch_add(1, Ordering::Relaxed);
                    let _ = writeln!(stream, "OK {child_pid}");
                }
                Err(err) => {
                    let _ = writeln!(stream, "ERR {err}");
                }
            },
            Err(err) => {
                let _ = writeln!(stream, "ERR bad json: {err}");
            }
        }
    } else if trimmed == "SHUTDOWN" {
        running.store(false, Ordering::SeqCst);
        let _ = writeln!(stream, "OK");
    } else {
        let _ = writeln!(stream, "ERR unknown command");
    }
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("Usage: rustma-zygote [--status|--shutdown|--self-test]");
        return;
    }
    if args.iter().any(|a| a == "--status") {
        match zygote::ping() {
            Some(st) => println!(
                "running pid={} rss_kb={} libs={} launches={}",
                st.pid, st.rss_kb, st.preloaded_libs, st.launches
            ),
            None => {
                println!("stopped");
                std::process::exit(1);
            }
        }
        return;
    }
    if args.iter().any(|a| a == "--shutdown") {
        if zygote::shutdown() {
            println!("stopped");
        } else {
            println!("not running");
        }
        return;
    }
    if args.iter().any(|a| a == "--self-test") {
        let handles = preload_shared_libraries();
        println!(
            "rustma-zygote self-test OK (preloaded {} libs, rss {} KB)",
            handles.len(),
            self_rss_kb()
        );
        return;
    }

    configure_signals();

    // If an instance is already alive on the socket, exit quietly.
    if zygote::ping().is_some() {
        return;
    }

    let sock_path = zygote::socket_path();
    if let Some(parent) = sock_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::remove_file(&sock_path);

    let listener = match UnixListener::bind(&sock_path) {
        Ok(l) => l,
        Err(err) => {
            eprintln!("rustma-zygote: failed to bind {}: {err}", sock_path.display());
            std::process::exit(1);
        }
    };
    let _ = fs::set_permissions(&sock_path, fs::Permissions::from_mode(0o600));

    let _handles = preload_shared_libraries();
    let preloaded_count = _handles.len();

    // Warm frequently used binaries and font caches slightly after startup so
    // the desktop shell itself paints first without I/O contention.
    thread::spawn(|| {
        thread::sleep(Duration::from_millis(600));
        warm_binaries_and_font_cache();
    });

    let running = Arc::new(AtomicBool::new(true));
    let launches = Arc::new(AtomicU64::new(0));
    let _ = listener.set_nonblocking(false);

    for incoming in listener.incoming() {
        match incoming {
            Ok(stream) => {
                handle_client(stream, preloaded_count, &launches, &running);
                if !running.load(Ordering::SeqCst) {
                    break;
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }

    let _ = fs::remove_file(&sock_path);
}
