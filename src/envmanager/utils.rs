// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2025 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Sets each config option in the config file to be immutable or not (appended
/// with `[$i]`). See https://api.kde.org/frameworks/kconfig/html/options.html
///
/// * `immutable` - whether to set options to be immutable, or to remove immutability
/// * `config_file_path` - path to the config file
/// * `options` - the options in the config file to affect
///   (format: <config group, <key, value>>)
pub fn set_options_immutable<V>(
    immutable: bool,
    config_file_path: &str,
    options: &BTreeMap<String, BTreeMap<String, V>>,
) {
    // Find ~/.config/{configFilePath}
    let Some(base_path) = config_location() else {
        return;
    };
    let full_path = base_path.join(config_file_path);

    if !full_path.exists() {
        return;
    }

    let contents = match fs::read_to_string(&full_path) {
        Ok(contents) => contents,
        Err(_) => {
            eprintln!(
                "plasma-mobile-envmanager: Unable to read from {config_file_path} to change immutability!"
            );
            return;
        }
    };

    let mut lines: Vec<String> = Vec::new();
    let mut config_group = String::new();

    // Read file line by line, and add/remove [$i] suffixes from each option
    for line in contents.lines() {
        if line.trim().starts_with("//") {
            lines.push(line.to_owned());
            continue;
        }

        // Split by first '=' sign
        let Some(equals_index) = line.find('=') else {
            lines.push(line.to_owned());

            // Is it a group?
            if line.starts_with('[') && line.ends_with(']') {
                config_group = line[1..line.len() - 1].to_owned();
            }

            continue;
        };

        let mut key = line[..equals_index].to_owned();
        let value = &line[equals_index + 1..];
        const IMMUTABLE_SUFFIX: &str = "[$i]";

        // Remove [$i] key suffix
        if key.ends_with(IMMUTABLE_SUFFIX) {
            key.truncate(key.len() - IMMUTABLE_SUFFIX.len());
        }

        // Add [$i] key suffix, only edit line if it's found in provided options
        if immutable
            && options
                .get(&config_group)
                .is_some_and(|group_options| group_options.contains_key(&key))
        {
            key.push_str(IMMUTABLE_SUFFIX);
        }

        lines.push(format!("{key}={value}"));
    }

    // Overwrite file with edited lines (one "\n" per line, as QTextStream does)
    let mut output = String::new();
    for line in &lines {
        output.push_str(line);
        output.push('\n');
    }

    if fs::write(&full_path, output).is_err() {
        eprintln!(
            "plasma-mobile-envmanager: Unable to write to {config_file_path} to change immutability!"
        );
    }
}

/// Equivalent of `QStandardPaths::writableLocation(QStandardPaths::ConfigLocation)`.
fn config_location() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("XDG_CONFIG_HOME") {
        if !path.is_empty() {
            return Some(PathBuf::from(path));
        }
    }

    std::env::var_os("HOME").map(|home| Path::new(&home).join(".config"))
}
