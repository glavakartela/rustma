// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Tiny INI reader/writer for `plasmamobilerc`.
//!
//! The shell must keep working without KDE's `kreadconfig6` / `kwriteconfig6`
//! helpers, so the settings that belong to the shell itself live in a plain
//! INI file read and written here.

use std::env;
use std::fs;
use std::path::PathBuf;

pub fn config_dir() -> PathBuf {
    env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn config_file() -> PathBuf {
    config_dir().join("plasmamobilerc")
}

pub fn read_value(group: &str, key: &str) -> Option<String> {
    read_value_in(&config_file(), group, key)
}

pub fn read_value_in(path: &std::path::Path, group: &str, key: &str) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    let mut current = String::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some(name) = line
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            current = name.trim().to_string();
            continue;
        }
        if current == group {
            if let Some((name, value)) = line.split_once('=') {
                if name.trim() == key {
                    return Some(value.trim().to_string());
                }
            }
        }
    }
    None
}

pub fn read_bool(group: &str, key: &str, default: bool) -> bool {
    read_bool_in(&config_file(), group, key, default)
}

pub fn read_bool_in(path: &std::path::Path, group: &str, key: &str, default: bool) -> bool {
    match read_value_in(path, group, key).as_deref().map(str::trim) {
        Some("true") | Some("1") | Some("yes") => true,
        Some("false") | Some("0") | Some("no") => false,
        _ => default,
    }
}

pub fn write_bool_in(path: &std::path::Path, group: &str, key: &str, value: bool) -> bool {
    write_value_in(path, group, key, if value { "true" } else { "false" })
}

pub fn write_value(group: &str, key: &str, value: &str) -> bool {
    write_value_in(&config_file(), group, key, value)
}

/// Same as `write_value` for an arbitrary KConfig-style file (e.g. kdeglobals).
pub fn write_value_in(path: &std::path::Path, group: &str, key: &str, value: &str) -> bool {
    let path = path.to_path_buf();
    if let Some(parent) = path.parent() {
        if fs::create_dir_all(parent).is_err() {
            return false;
        }
    }
    let original = fs::read_to_string(&path).unwrap_or_default();
    let mut lines: Vec<String> = original.lines().map(str::to_string).collect();
    let mut current = String::new();
    let mut section_start: Option<usize> = None;
    let mut section_end = lines.len();
    let mut key_index: Option<usize> = None;

    for (index, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if let Some(name) = trimmed
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            if current == group {
                section_end = index;
                break;
            }
            current = name.trim().to_string();
            if current == group {
                section_start = Some(index);
            }
            continue;
        }
        if current == group {
            if let Some((name, _)) = trimmed.split_once('=') {
                if name.trim() == key {
                    key_index = Some(index);
                    break;
                }
            }
        }
    }

    let new_line = format!("{key}={value}");
    if let Some(index) = key_index {
        lines[index] = new_line;
    } else if let Some(start) = section_start {
        // Insert after the last non-empty line of this section.
        let mut insert_at = section_end;
        while insert_at > start + 1 && lines[insert_at - 1].trim().is_empty() {
            insert_at -= 1;
        }
        lines.insert(insert_at, new_line);
    } else {
        if !lines.is_empty() && !lines.last().map_or(true, |line| line.trim().is_empty()) {
            lines.push(String::new());
        }
        lines.push(format!("[{group}]"));
        lines.push(new_line);
    }

    let mut output = lines.join("\n");
    output.push('\n');
    fs::write(path, output).is_ok()
}

pub fn write_bool(group: &str, key: &str, value: bool) -> bool {
    write_value(group, key, if value { "true" } else { "false" })
}
