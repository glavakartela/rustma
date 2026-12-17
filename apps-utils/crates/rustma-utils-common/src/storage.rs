// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

use serde::{de::DeserializeOwned, Serialize};
use std::fs;
use std::path::PathBuf;

/// Returns `~/.local/share/rustma` (or `$XDG_DATA_HOME/rustma`), creating it if needed.
pub fn data_dir() -> PathBuf {
    let base = std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local").join("share"))
        })
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    let dir = base.join("rustma");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn load_json<T: DeserializeOwned>(filename: &str) -> Option<T> {
    let path = data_dir().join(filename);
    let raw = fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

pub fn save_json<T: Serialize>(filename: &str, value: &T) {
    let path = data_dir().join(filename);
    if let Ok(raw) = serde_json::to_string_pretty(value) {
        let _ = fs::write(path, raw);
    }
}
