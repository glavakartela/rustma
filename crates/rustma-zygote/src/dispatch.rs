// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Multicall app dispatcher for COW-forked Rustma Slint applications.

use std::ffi::CString;
use std::fs;
use std::path::Path;
use std::process::Command;

use crate::preload;

/// All binary names supported by direct COW `fork()` without `exec()`.
pub const SUPPORTED_APPS: &[&str] = &[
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

/// Normalizes a full binary path or basename to its canonical multicall app name.
pub fn canonical_app_name(raw: &str) -> &str {
    Path::new(raw)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(raw)
}

/// Returns `true` if `app` can be launched directly via COW `fork()` without `exec()`.
pub fn is_supported(app: &str) -> bool {
    let name = canonical_app_name(app);
    name == "__zygote_probe" || SUPPORTED_APPS.contains(&name)
}

/// Sets the Linux kernel task name (`/proc/self/comm`, max 15 bytes) so `ps`,
/// `top`, and `rustma-sysmon` identify the forked child by its real app name.
pub fn set_process_name(name: &str) {
    let trimmed: String = name.chars().take(15).collect();
    if let Ok(cstr) = CString::new(trimmed) {
        // SAFETY: PR_SET_NAME takes a NUL-terminated string pointer (truncated to 15 bytes by kernel).
        unsafe {
            libc::prctl(libc::PR_SET_NAME, cstr.as_ptr(), 0, 0, 0);
        }
    }
}

/// Dispatches directly into the requested Slint app crate's entrypoint.
/// `args` should follow `argv` convention (`args[0]` = program name, `args[1..]` = CLI args).
pub fn dispatch_app(app: &str, args: &[String]) -> i32 {
    let name = canonical_app_name(app);
    let mut full_args = Vec::with_capacity(args.len() + 1);
    if args.first().map(|s| canonical_app_name(s)) == Some(name) {
        full_args.extend(args.iter().cloned());
    } else {
        full_args.push(name.to_owned());
        full_args.extend(args.iter().cloned());
    }

    match name {
        "plasma-settings" => plasma_settings::run_with_args(&full_args),
        "rustma-kcalc" => kcalc_rs::run_with_args(&full_args),
        "rustma-dialer" => plasma_dialer_rs::run_with_args(&full_args),
        "rustma-phonebook" => plasma_phonebook_rs::run_with_args(&full_args),
        "rustma-spacebar" => spacebar_rs::run_with_args(&full_args),
        "rustma-kclock" => kclock_rs::run_with_args(&full_args),
        "rustma-kweather" => kweather_rs::run_with_args(&full_args),
        "rustma-qmlkonsole" => qmlkonsole_rs::run_with_args(&full_args),
        "rustma-ark" => ark_rs::run_with_args(&full_args),
        "rustma-dolphin" => dolphin_rs::run_with_args(&full_args),
        "rustma-files" => files_rs::run_with_args(&full_args),
        "rustma-haruna" => haruna_rs::run_with_args(&full_args),
        "rustma-kdeconnect" => kdeconnect_rs::run_with_args(&full_args),
        "rustma-koko" => koko_rs::run_with_args(&full_args),
        "rustma-krecorder" => krecorder_rs::run_with_args(&full_args),
        "rustma-kwrite" => kwrite_rs::run_with_args(&full_args),
        "rustma-marknote" => marknote_rs::run_with_args(&full_args),
        "rustma-okteta" => okteta_rs::run_with_args(&full_args),
        "rustma-partitionmanager" => partitionmanager_rs::run_with_args(&full_args),
        "rustma-editor" => rustma_editor::run_with_args(&full_args),
        "rustma-spectacle" => spectacle_rs::run_with_args(&full_args),
        "rustma-sysmon" => sysmon_rs::run_with_args(&full_args),
        "__zygote_probe" => run_zygote_probe(&full_args),
        _ => {
            eprintln!("rustma-zygote: unsupported app '{name}'");
            127
        }
    }
}

/// Internal probe target used by automated tests to verify on the live kernel:
/// 1. True fork-without-exec (`/proc/self/exe` is still `rustma-zygote`),
/// 2. Fresh session environment propagation (`WAYLAND_DISPLAY`, `DBUS_SESSION_BUS_ADDRESS`, etc.),
/// 3. `SIGCHLD` is `SIG_DFL` and `waitpid` (`Command::new("/bin/true").status()`) succeeds,
/// 4. Real `Private_Dirty` vs `Shared_Clean` COW memory accounting.
fn run_zygote_probe(args: &[String]) -> i32 {
    let Some(out_path) = args.get(1) else {
        eprintln!("__zygote_probe requires an output path");
        return 2;
    };

    let mut old_act: libc::sigaction = unsafe { std::mem::zeroed() };
    let sig_ok = unsafe { libc::sigaction(libc::SIGCHLD, std::ptr::null(), &mut old_act) == 0 };
    let sigchld_is_dfl = sig_ok && old_act.sa_sigaction == libc::SIG_DFL;

    let waitpid_ok = Command::new("/bin/true")
        .status()
        .map(|s| s.success())
        .unwrap_or(false);

    let exe = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_default();
    let comm = fs::read_to_string("/proc/self/comm")
        .unwrap_or_default()
        .trim()
        .to_owned();
    let mem = preload::read_self_memory();

    let payload = serde_json::json!({
        "pid": std::process::id(),
        "exe": exe,
        "comm": comm,
        "wayland_display": std::env::var("WAYLAND_DISPLAY").unwrap_or_default(),
        "dbus_addr": std::env::var("DBUS_SESSION_BUS_ADDRESS").unwrap_or_default(),
        "test_token": std::env::var("RUSTMA_TEST_TOKEN").unwrap_or_default(),
        "sigchld_is_dfl": sigchld_is_dfl,
        "waitpid_ok": waitpid_ok,
        "rss_kb": mem.rss_kb,
        "pss_kb": mem.pss_kb,
        "private_dirty_kb": mem.private_dirty_kb,
        "shared_clean_kb": mem.shared_clean_kb,
        "args": args,
    });

    match fs::write(out_path, payload.to_string()) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("__zygote_probe failed to write {out_path}: {e}");
            1
        }
    }
}
