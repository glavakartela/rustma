// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

/// Read-only information about the running software environment.
///
/// Qt and KDE Frameworks are intentionally not linked by this Rust/Slint port.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SoftwareInfo {
    kernel_release: String,
    frameworks_version: String,
    qt_version: String,
    plasma_version: String,
    os_type: String,
}

impl SoftwareInfo {
    pub fn new() -> Self {
        Self {
            kernel_release: kernel_release(),
            // NOTE(port): KCoreAddons::versionString() and qVersion() report
            // versions of linked Qt/KDE libraries. This crate has no such
            // dependencies, and querying or loading Qt would violate the
            // no-Qt requirement, so those library-version values are absent.
            frameworks_version: String::new(),
            qt_version: String::new(),
            plasma_version: plasma_version(),
            os_type: (std::mem::size_of::<usize>() * 8).to_string(),
        }
    }

    pub fn kernel_release(&self) -> &str {
        &self.kernel_release
    }

    pub fn frameworks_version(&self) -> &str {
        &self.frameworks_version
    }

    pub fn qt_version(&self) -> &str {
        &self.qt_version
    }

    pub fn plasma_version(&self) -> &str {
        &self.plasma_version
    }

    pub fn os_type(&self) -> &str {
        &self.os_type
    }
}

fn kernel_release() -> String {
    if let Ok(release) = fs::read_to_string("/proc/sys/kernel/osrelease") {
        return release.trim_end_matches(['\r', '\n']).to_owned();
    }

    Command::new("uname")
        .arg("-r")
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .unwrap_or_default()
}

fn plasma_version() -> String {
    locate_desktop_files()
        .into_iter()
        .find_map(|path| read_desktop_version(&path))
        .unwrap_or_default()
}

fn locate_desktop_files() -> Vec<PathBuf> {
    let mut data_dirs = Vec::new();

    if let Some(data_home) = env::var_os("XDG_DATA_HOME") {
        data_dirs.push(PathBuf::from(data_home));
    } else if let Some(home) = env::var_os("HOME") {
        data_dirs.push(PathBuf::from(home).join(".local/share"));
    }

    if let Some(data_dirs_env) = env::var_os("XDG_DATA_DIRS") {
        data_dirs.extend(env::split_paths(&data_dirs_env));
    } else {
        data_dirs.push(PathBuf::from("/usr/local/share"));
        data_dirs.push(PathBuf::from("/usr/share"));
    }

    data_dirs
        .into_iter()
        .map(|directory| directory.join("wayland-sessions/plasma.desktop"))
        .filter(|path| path.is_file())
        .collect()
}

fn read_desktop_version(path: &std::path::Path) -> Option<String> {
    let contents = fs::read_to_string(path).ok()?;
    let mut in_desktop_entry = false;

    for line in contents.lines() {
        let line = line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            in_desktop_entry = line == "[Desktop Entry]";
            continue;
        }

        if in_desktop_entry {
            if let Some((key, value)) = line.split_once('=') {
                if key.trim() == "X-KDE-PluginInfo-Version" {
                    return Some(value.trim().to_owned());
                }
            }
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::read_desktop_version;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn reads_plasma_version_from_desktop_entry_group() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system time must be after the Unix epoch")
            .as_nanos();
        let path = std::env::temp_dir().join(format!("softwareinfo-{unique}.desktop"));
        fs::write(
            &path,
            "[Desktop Entry]\nName=Plasma\nX-KDE-PluginInfo-Version=6.0.0\n[Other]\nX-KDE-PluginInfo-Version=wrong\n",
        )
        .expect("temporary desktop file should be writable");

        assert_eq!(read_desktop_version(&path).as_deref(), Some("6.0.0"));
        fs::remove_file(path).expect("temporary desktop file should be removable");
    }
}
