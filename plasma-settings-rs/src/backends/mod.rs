// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Real Linux / KDE backends for all native settings pages inside `plasma-settings-rs`.

pub mod audio;
pub mod bluetooth;
pub mod display;
pub mod input_notif;
pub mod network;
pub mod power;
pub mod system_extra;

use crate::config;
use std::path::PathBuf;
use std::process::{Command, Stdio};

pub fn kconfig_path(filename: &str) -> PathBuf {
    config::config_dir().join(filename)
}

pub fn has_tool(name: &str) -> bool {
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|dir| dir.join(name).is_file()))
        .unwrap_or(false)
}

/// Runs a CLI tool with `LC_ALL=C` and returns `(success, stdout, stderr)`.
pub fn run_cmd(program: &str, args: &[&str]) -> (bool, String, String) {
    match Command::new(program)
        .args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .output()
    {
        Ok(out) => (
            out.status.success(),
            String::from_utf8_lossy(&out.stdout).to_string(),
            String::from_utf8_lossy(&out.stderr).to_string(),
        ),
        Err(err) => (false, String::new(), err.to_string()),
    }
}

/// Strip ANSI escape codes (used by `kscreen-doctor` and `bluetoothctl`).
pub fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for ch in chars.by_ref() {
                    if ch.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Call KWin reconfigure via qdbus6 or dbus-send (non-blocking best-effort).
pub fn kwin_reconfigure() {
    if has_tool("qdbus6") {
        let _ = Command::new("qdbus6")
            .args(["org.kde.KWin", "/KWin", "reconfigure"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    } else if has_tool("dbus-send") {
        let _ = Command::new("dbus-send")
            .args([
                "--session",
                "--type=method_call",
                "--dest=org.kde.KWin",
                "/KWin",
                "org.kde.KWin.reconfigure",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}
