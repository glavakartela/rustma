// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Reader for the `[Desktop Entry]` group of a .desktop file, with `Key[lang]`
//! lookups for the current locale.

use std::collections::HashMap;

pub struct DesktopEntry {
    values: HashMap<String, String>,
}

impl DesktopEntry {
    pub fn parse(text: &str) -> Self {
        let mut values = HashMap::new();
        let mut in_entry = false;
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if line.starts_with('[') {
                in_entry = line == "[Desktop Entry]";
                continue;
            }
            if in_entry {
                if let Some((key, value)) = line.split_once('=') {
                    values.insert(key.trim().to_owned(), value.trim().to_owned());
                }
            }
        }
        Self { values }
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(String::as_str)
    }

    /// `Key[lang]` for the first matching language, else plain `Key`.
    pub fn localized(&self, key: &str, langs: &[String]) -> Option<&str> {
        for lang in langs {
            if let Some(v) = self.values.get(&format!("{key}[{lang}]")) {
                return Some(v.as_str());
            }
        }
        self.get(key)
    }
}

/// Locale candidates, most specific first: `ru_UA.UTF-8` -> `ru_UA`, `ru`.
pub fn languages() -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |raw: &str| {
        let raw = raw.split('.').next().unwrap_or("").split('@').next().unwrap_or("");
        if raw.is_empty() || raw == "C" || raw == "POSIX" {
            return;
        }
        for candidate in [raw, raw.split('_').next().unwrap_or(raw)] {
            if !out.iter().any(|o| o == candidate) {
                out.push(candidate.to_owned());
            }
        }
    };
    if let Ok(list) = std::env::var("LANGUAGE") {
        for part in list.split(':') {
            add(part);
        }
    }
    for var in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(value) = std::env::var(var) {
            add(&value);
        }
    }
    out
}
