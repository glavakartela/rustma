// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::collections::HashMap;
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Default)]
struct OsRelease {
    values: HashMap<String, String>,
}

impl OsRelease {
    fn system() -> Self {
        // KOSRelease uses the system os-release file, falling back to the vendor
        // file when /etc/os-release is unavailable.
        for path in ["/etc/os-release", "/usr/lib/os-release"] {
            if let Ok(contents) = fs::read_to_string(path) {
                return Self::parse(&contents);
            }
        }
        Self::default()
    }

    fn parse(contents: &str) -> Self {
        let mut values = HashMap::new();

        for line in contents.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }

            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let key = key.trim();
            if key.is_empty() {
                continue;
            }

            values.insert(key.to_owned(), unquote(value.trim()));
        }

        Self { values }
    }

    fn value(&self, key: &str) -> String {
        self.values.get(key).cloned().unwrap_or_default()
    }
}

fn unquote(value: &str) -> String {
    let bytes = value.as_bytes();
    if bytes.len() < 2 {
        return value.to_owned();
    }

    let quote = bytes[0];
    if (quote != b'\'' && quote != b'"') || bytes[bytes.len() - 1] != quote {
        return value.to_owned();
    }

    let inner = &value[1..value.len() - 1];
    if quote == b'\'' {
        return inner.to_owned();
    }

    let mut result = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('"') => result.push('"'),
                Some('\\') => result.push('\\'),
                Some('$') => result.push('$'),
                Some('`') => result.push('`'),
                Some(other) => {
                    result.push('\\');
                    result.push(other);
                }
                None => result.push('\\'),
            }
        } else {
            result.push(ch);
        }
    }
    result
}

#[derive(Debug, Clone, Default)]
pub struct DistroInfo {
    osrelease: OsRelease,
}

impl DistroInfo {
    pub fn new() -> Self {
        Self {
            osrelease: OsRelease::system(),
        }
    }

    pub fn name(&self) -> String {
        self.osrelease.value("NAME")
    }

    pub fn version(&self) -> String {
        self.osrelease.value("VERSION")
    }

    pub fn id(&self) -> String {
        self.osrelease.value("ID")
    }

    pub fn id_like(&self) -> Vec<String> {
        self.osrelease
            .value("ID_LIKE")
            .split_whitespace()
            .map(str::to_owned)
            .collect()
    }

    pub fn version_codename(&self) -> String {
        self.osrelease.value("VERSION_CODENAME")
    }

    pub fn version_id(&self) -> String {
        self.osrelease.value("VERSION_ID")
    }

    pub fn pretty_name(&self) -> String {
        self.osrelease.value("PRETTY_NAME")
    }

    pub fn ansi_color(&self) -> String {
        self.osrelease.value("ANSI_COLOR")
    }

    pub fn cpe_name(&self) -> String {
        self.osrelease.value("CPE_NAME")
    }

    pub fn home_url(&self) -> String {
        self.osrelease.value("HOME_URL")
    }

    pub fn documentation_url(&self) -> String {
        self.osrelease.value("DOCUMENTATION_URL")
    }

    pub fn support_url(&self) -> String {
        self.osrelease.value("SUPPORT_URL")
    }

    pub fn bug_report_url(&self) -> String {
        self.osrelease.value("BUG_REPORT_URL")
    }

    pub fn privacy_policy_url(&self) -> String {
        self.osrelease.value("PRIVACY_POLICY_URL")
    }

    pub fn build_id(&self) -> String {
        self.osrelease.value("BUILD_ID")
    }

    pub fn variant(&self) -> String {
        self.osrelease.value("VARIANT")
    }

    pub fn variant_id(&self) -> String {
        self.osrelease.value("VARIANT_ID")
    }

    pub fn logo(&self) -> String {
        self.osrelease.value("LOGO")
    }
}

#[cfg(test)]
mod tests {
    use super::{unquote, OsRelease};

    #[test]
    fn reads_os_release_values_and_id_like_list() {
        let release = OsRelease::parse(
            "NAME=\"Example OS\"\nID=example\nID_LIKE=\"arch linux\"\n# ignored\n",
        );

        assert_eq!(release.value("NAME"), "Example OS");
        assert_eq!(release.value("ID"), "example");
        assert_eq!(
            release
                .value("ID_LIKE")
                .split_whitespace()
                .collect::<Vec<_>>(),
            ["arch", "linux"]
        );
        assert_eq!(release.value("MISSING"), "");
    }

    #[test]
    fn unquotes_values() {
        assert_eq!(unquote("'literal value'"), "literal value");
        assert_eq!(unquote("\"a \\\"quoted\\\" value\""), "a \"quoted\" value");
        assert_eq!(unquote("unquoted"), "unquoted");
    }
}
