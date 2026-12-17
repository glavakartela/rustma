// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2023 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::fs;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

const OS_RELEASE_PATHS: [&str; 2] = ["/etc/os-release", "/usr/lib/os-release"];

/// Rust equivalent of KDE's `KOSRelease` for reading os-release metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OsRelease {
    name: String,
}

impl Default for OsRelease {
    fn default() -> Self {
        Self::new()
    }
}

impl OsRelease {
    /// Reads os-release metadata from `/etc/os-release` or falls back to `/usr/lib/os-release`.
    pub fn new() -> Self {
        for path in OS_RELEASE_PATHS {
            if let Ok(contents) = fs::read_to_string(path) {
                return Self::parse(&contents);
            }
        }
        Self {
            name: "Linux".to_string(),
        }
    }

    /// Reads os-release metadata from a specific file path.
    pub fn from_path(path: impl AsRef<Path>) -> Self {
        match fs::read_to_string(path) {
            Ok(contents) => Self::parse(&contents),
            Err(_) => Self {
                name: "Linux".to_string(),
            },
        }
    }

    /// Parses the contents of an `os-release` file.
    pub fn parse(contents: &str) -> Self {
        let mut name = "Linux".to_string();

        for raw_line in contents.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((key, value)) = line.split_once('=') {
                if key.trim() == "NAME" {
                    name = unquote_os_release_value(value);
                }
            }
        }

        Self { name }
    }

    /// Returns the distribution name (`NAME` field in os-release).
    pub fn name(&self) -> &str {
        &self.name
    }
}

fn unquote_os_release_value(raw: &str) -> String {
    let trimmed = raw.trim();
    let is_double_quoted = trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"');
    let is_single_quoted =
        trimmed.len() >= 2 && trimmed.starts_with('\'') && trimmed.ends_with('\'');

    if !is_double_quoted && !is_single_quoted {
        return trimmed.to_string();
    }

    let inner = &trimmed[1..trimmed.len() - 1];
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            if let Some(escaped) = chars.next() {
                out.push(escaped);
            }
        } else {
            out.push(ch);
        }
    }
    out
}

/// Utility exposing initial-start distribution information (QML singleton port).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InitialStartUtil {
    osrelease: OsRelease,
}

impl Default for InitialStartUtil {
    fn default() -> Self {
        Self::new()
    }
}

impl InitialStartUtil {
    /// Creates a new `InitialStartUtil` reading the system os-release file.
    pub fn new() -> Self {
        Self {
            osrelease: OsRelease::new(),
        }
    }

    /// Creates an `InitialStartUtil` backed by the provided `OsRelease` data.
    pub fn with_os_release(osrelease: OsRelease) -> Self {
        Self { osrelease }
    }

    /// Returns the process-wide singleton instance of `InitialStartUtil`.
    pub fn instance() -> &'static Mutex<InitialStartUtil> {
        static INSTANCE: OnceLock<Mutex<InitialStartUtil>> = OnceLock::new();
        INSTANCE.get_or_init(|| Mutex::new(InitialStartUtil::new()))
    }

    /// Returns the distribution name from os-release.
    pub fn distro_name(&self) -> String {
        self.osrelease.name().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::{InitialStartUtil, OsRelease};

    #[test]
    fn parses_quoted_and_escaped_distro_name() {
        let os_release =
            OsRelease::parse("# comment\nNAME=\"KDE \\\"Plasma\\\" Mobile\"\nID=plasma-mobile\n");
        let util = InitialStartUtil::with_os_release(os_release);
        assert_eq!(util.distro_name(), "KDE \"Plasma\" Mobile");
    }

    #[test]
    fn parses_single_quoted_and_unquoted_values() {
        let single = OsRelease::parse("NAME='PostmarketOS'\n");
        assert_eq!(single.name(), "PostmarketOS");

        let unquoted = OsRelease::parse("NAME=Fedora\n");
        assert_eq!(unquoted.name(), "Fedora");
    }

    #[test]
    fn defaults_to_linux_when_name_missing() {
        let missing = OsRelease::parse("ID=custom\n");
        let util = InitialStartUtil::with_os_release(missing);
        assert_eq!(util.distro_name(), "Linux");
    }
}
