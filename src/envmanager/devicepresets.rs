// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2025 Devin Lin &lt;devin@kde.org&gt;
// SPDX-License-Identifier: GPL-2.0-or-later

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const GENERAL_CONFIG_FILE: &str = "plasmamobilerc";
const WRITE_TO_CONFIG_FILE: &str = "plasma-mobile/plasmamobilerc";
const DEVICE_CONFIG_GROUP: &str = "Device";
const PRESET_DATA_DIRECTORY: &str = "plasma-mobile-device-presets";

/// Reads a device preset and writes the resulting panel and haptics settings
/// to the per-user Plasma Mobile configuration.
pub struct DevicePresets {
    mobile_config: PathBuf,
}

impl DevicePresets {
    pub fn new() -> Self {
        Self {
            mobile_config: config_home().join(WRITE_TO_CONFIG_FILE),
        }
    }

    /// Apply the preset selected by the configured device or by the device-tree
    /// compatible strings.
    pub fn initialize(&mut self) -> io::Result<()> {
        // Read the effective configuration, including system-wide and user
        // configuration locations.
        let device = read_effective_entry(DEVICE_CONFIG_GROUP, "device").unwrap_or_default();

        let mut preset_file =
            locate_data_file(&format!("{PRESET_DATA_DIRECTORY}/default.conf")).unwrap_or_default();

        // Loop over detected devices and see if file exists.
        for detected_device in detect_device_string()? {
            if let Some(candidate) =
                locate_data_file(&format!("{PRESET_DATA_DIRECTORY}/{detected_device}.conf"))
            {
                preset_file = candidate;
                break;
            }
        }

        // Config-specified device has highest priority.
        if let Some(candidate) = locate_data_file(&format!("{PRESET_DATA_DIRECTORY}/{device}.conf"))
        {
            preset_file = candidate;
        } else if !device.is_empty() {
            eprintln!("Failed to find device preset file for {device} as defined in config");
        }

        if preset_file.is_file() {
            eprintln!("Using device preset file at {}", preset_file.display());
        } else {
            eprintln!("No device preset file could be found.");
            return Ok(());
        }

        // Read the preset as a simple, standalone configuration file.
        let preset_config = read_config(&preset_file)?;
        let mut mobile_config = read_config(&self.mobile_config)?;

        // Convert preset file settings into plasmamobilerc settings.
        let group_pairs = [
            ("Top", "WhenOnTop"),
            ("Bottom", "WhenOnBottom"),
            ("Left", "WhenOnLeft"),
            ("Right", "WhenOnRight"),
        ];

        for (preset_group, output_group) in group_pairs {
            for (from_key, to_key) in [
                ("statusBarHeight", "statusBarHeight"),
                ("navigationPanelHeight", "navigationPanelHeight"),
                ("leftPadding", "statusBarLeftPadding"),
                ("leftPadding", "navigationPanelLeftPadding"),
                ("rightPadding", "statusBarRightPadding"),
                ("rightPadding", "navigationPanelRightPadding"),
                ("centerSpacing", "statusBarCenterSpacing"),
            ] {
                let value = read_group_entry(&preset_config, "Panels", preset_group, from_key)
                    .or_else(|| read_group_entry(&preset_config, "Panels", "", from_key));
                set_group_entry(
                    &mut mobile_config,
                    "Panels",
                    output_group,
                    to_key,
                    value.as_deref(),
                );
            }
        }

        // Haptics tuning.
        for key in ["amplitude", "duration"] {
            let value = read_group_entry(&preset_config, "Haptics", "", key);
            set_group_entry(&mut mobile_config, "Haptics", "", key, value.as_deref());
        }

        if let Some(parent) = self.mobile_config.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&self.mobile_config, mobile_config)
    }
}

impl Default for DevicePresets {
    fn default() -> Self {
        Self::new()
    }
}

fn config_home() -> PathBuf {
    env::var_os("XDG_CONFIG_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .unwrap_or_else(|| PathBuf::from(".config"))
}

fn config_search_paths() -> Vec<PathBuf> {
    let mut paths =
        env::split_paths(&env::var_os("XDG_CONFIG_DIRS").unwrap_or_else(|| "/etc/xdg".into()))
            .collect::<Vec<_>>();
    paths.retain(|path| path.is_absolute());
    paths.push(config_home());
    paths
}

fn data_search_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(home) = env::var_os("XDG_DATA_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
    {
        paths.push(home);
    } else if let Some(home) = env::var_os("HOME") {
        paths.push(PathBuf::from(home).join(".local/share"));
    }

    let xdg_data_dirs =
        env::var_os("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let system_paths = env::split_paths(&xdg_data_dirs);
    paths.extend(system_paths.filter(|path| path.is_absolute()));
    paths
}

fn locate_data_file(relative_path: &str) -> Option<PathBuf> {
    data_search_paths()
        .into_iter()
        .map(|root| root.join(relative_path))
        .find(|path| path.is_file())
}

fn read_effective_entry(group: &str, key: &str) -> Option<String> {
    // Apply lower-priority locations first, then let the user's configuration
    // override them.
    let mut result = None;
    for path in config_search_paths() {
        if let Ok(contents) = fs::read_to_string(path.join(GENERAL_CONFIG_FILE)) {
            if let Some(value) = read_group_entry(&contents, group, "", key) {
                result = Some(value);
            }
        }
    }
    result
}

fn detect_device_string() -> io::Result<Vec<String>> {
    let path = Path::new("/sys/firmware/devicetree/base/compatible");
    let data = match fs::read(path) {
        Ok(data) => data,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(_) => return Ok(Vec::new()),
    };

    Ok(data
        .split(|byte| *byte == 0)
        .filter(|part| !part.is_empty())
        .map(|part| String::from_utf8_lossy(part).into_owned())
        .collect())
}

fn read_config(path: &Path) -> io::Result<String> {
    match fs::read_to_string(path) {
        Ok(contents) => Ok(contents),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(error),
    }
}

fn section_name(group: &str, subgroup: &str) -> String {
    if subgroup.is_empty() {
        group.to_owned()
    } else {
        format!("{group}][{subgroup}")
    }
}

fn read_group_entry(config: &str, group: &str, subgroup: &str, key: &str) -> Option<String> {
    let wanted_section = section_name(group, subgroup);
    let mut current_section = String::new();

    for raw_line in config.lines() {
        let line = raw_line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            current_section = line[1..line.len() - 1].to_owned();
        } else if current_section == wanted_section
            && !line.starts_with('#')
            && !line.starts_with(';')
        {
            if let Some((entry_key, value)) = line.split_once('=') {
                if entry_key.trim() == key {
                    return Some(value.trim().to_owned());
                }
            }
        }
    }

    None
}

fn set_group_entry(
    config: &mut String,
    group: &str,
    subgroup: &str,
    key: &str,
    value: Option<&str>,
) {
    let wanted_section = section_name(group, subgroup);
    let mut lines = config.lines().map(str::to_owned).collect::<Vec<_>>();
    let mut current_section = String::new();
    let mut section_found = false;
    let mut key_written = false;
    let mut section_end = lines.len();
    let mut index = 0;

    while index < lines.len() {
        let trimmed = lines[index].trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if section_found {
                section_end = index;
                break;
            }
            current_section = trimmed[1..trimmed.len() - 1].to_owned();
            if current_section == wanted_section {
                section_found = true;
            }
        } else if section_found && current_section == wanted_section {
            if let Some((entry_key, _)) = trimmed.split_once('=') {
                if entry_key.trim() == key {
                    if let Some(value) = value {
                        lines[index] = format!("{key}={value}");
                        key_written = true;
                        index += 1;
                    } else {
                        lines.remove(index);
                    }
                    continue;
                }
            }
        }
        index += 1;
    }

    if let Some(value) = value {
        if !key_written {
            if section_found {
                if section_end == lines.len() {
                    section_end = lines.len();
                }
                lines.insert(section_end, format!("{key}={value}"));
            } else {
                if !lines.is_empty() && !lines.last().is_some_and(String::is_empty) {
                    lines.push(String::new());
                }
                lines.push(format!("[{wanted_section}]"));
                lines.push(format!("{key}={value}"));
            }
        }
    }

    *config = lines.join("\n");
    if !config.is_empty() {
        config.push('\n');
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_panel_value_is_read() {
        let config = "[Panels]\nleftPadding=4\n[Panels][Top]\nleftPadding=8\n";
        assert_eq!(
            read_group_entry(config, "Panels", "Top", "leftPadding").as_deref(),
            Some("8")
        );
        assert_eq!(
            read_group_entry(config, "Panels", "", "leftPadding").as_deref(),
            Some("4")
        );
    }

    #[test]
    fn missing_value_deletes_only_the_target_entry() {
        let mut config =
            "[Panels][WhenOnTop]\nstatusBarHeight=7\nother=1\n[Other]\nvalue=2\n".to_owned();
        set_group_entry(&mut config, "Panels", "WhenOnTop", "statusBarHeight", None);
        assert!(!config.contains("statusBarHeight=7"));
        assert!(config.contains("other=1"));
        assert!(config.contains("[Other]"));
    }
}
