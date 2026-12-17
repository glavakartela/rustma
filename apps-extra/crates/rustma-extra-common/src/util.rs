// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

/// Returns the user's home directory from `$HOME`.
pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// Formats a byte size in human-readable IEC units (B, KB, MB, GB, TB).
pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    const TB: f64 = GB * 1024.0;
    let b = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if b < MB {
        format!("{:.1} KB", b / KB)
    } else if b < GB {
        format!("{:.1} MB", b / MB)
    } else if b < TB {
        format!("{:.2} GB", b / GB)
    } else {
        format!("{:.2} TB", b / TB)
    }
}

/// Formats a `SystemTime` as local `"YYYY-MM-DD HH:MM"` using `libc::localtime_r`.
pub fn format_system_time(time: SystemTime) -> String {
    let secs = time
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as libc::time_t)
        .unwrap_or(0);
    format_unix_time(secs)
}

/// Formats a Unix timestamp as local `"YYYY-MM-DD HH:MM"`.
pub fn format_unix_time(secs: libc::time_t) -> String {
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&secs, &mut tm).is_null() {
            return String::from("1970-01-01 00:00");
        }
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}",
            tm.tm_year + 1900,
            tm.tm_mon + 1,
            tm.tm_mday,
            tm.tm_hour,
            tm.tm_min
        )
    }
}

/// Formats a Unix timestamp as `"YYYYMMDD_HHMMSS"` for filenames (e.g. voice recordings).
pub fn format_filename_timestamp(time: SystemTime) -> String {
    let secs = time
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as libc::time_t)
        .unwrap_or(0);
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&secs, &mut tm).is_null() {
            return String::from("19700101_000000");
        }
        format!(
            "{:04}{:02}{:02}_{:02}{:02}{:02}",
            tm.tm_year + 1900,
            tm.tm_mon + 1,
            tm.tm_mday,
            tm.tm_hour,
            tm.tm_min,
            tm.tm_sec
        )
    }
}

/// Applies a key event string from `VirtualKeyboard` (`"backspace"`, `"space"`, `"enter"`,
/// `"lang"`, or regular UTF-8 character) to a mutable `String`. Returns `true` if Enter was pressed.
pub fn apply_virtual_key(target: &mut String, key: &str, allow_newline: bool) -> bool {
    match key {
        "backspace" | "\u{8}" | "Backspace" => {
            target.pop();
            false
        }
        "space" => {
            target.push(' ');
            false
        }
        "enter" | "\n" | "\r" | "Return" | "Enter" => {
            if allow_newline {
                target.push('\n');
            }
            true
        }
        "lang" => false,
        _ => {
            target.push_str(key);
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_bytes() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1024), "1.0 KB");
        assert_eq!(format_bytes(1536), "1.5 KB");
        assert_eq!(format_bytes(1024 * 1024 * 5), "5.0 MB");
        assert_eq!(format_bytes(1024 * 1024 * 1024 * 2), "2.00 GB");
    }

    #[test]
    fn test_apply_virtual_key() {
        let mut s = String::from("Hi");
        assert!(!apply_virtual_key(&mut s, "!", false));
        assert_eq!(s, "Hi!");
        assert!(!apply_virtual_key(&mut s, "\u{8}", false));
        assert_eq!(s, "Hi");
        assert!(apply_virtual_key(&mut s, "\n", true));
        assert_eq!(s, "Hi\n");
    }
}
