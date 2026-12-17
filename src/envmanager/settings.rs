// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2023 Devin Lin <devin@kde.org>
// SPDX-FileCopyrightText: 2024 Luis Büchi <luis.buechi@kdemail.net>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Rust port of `envmanager/settings.cpp`.
//!
//! Configuration is read and written as KConfig-style files. KWin reload,
//! effect, and script requests use the session D-Bus.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use zbus::blocking::Connection;

pub const CONFIG_FILE: &str = "plasmamobilerc";
pub const SAVED_CONFIG_GROUP: &str = "SavedConfig";
pub const MOBILE_KWINRC_FILE: &str = "plasma-mobile/kwinrc";
pub const MOBILE_KSMSERVERRC_FILE: &str = "plasma-mobile/ksmserverrc";
pub const MOBILE_KDEGLOBALS_FILE: &str = "plasma-mobile/kdeglobals";
pub const MOBILE_APPLICATIONS_BLACKLIST_FILE: &str = "plasma-mobile/applications-blacklistrc";
pub const DESKTOP_KWINRC_FILE: &str = "kwinrc";

const KWIN_EFFECTS: [&str; 3] = ["blur", "mobiletaskswitcher", "screenedge"];
const KWIN_SCRIPTS: [&str; 1] = ["convergentwindows"];

/// A scalar setting value represented in KConfig.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingValue {
    Bool(bool),
    String(String),
}

impl SettingValue {
    fn as_config_value(&self) -> String {
        match self {
            Self::Bool(value) => value.to_string(),
            Self::String(value) => value.clone(),
        }
    }

    fn as_bool(&self) -> bool {
        match self {
            Self::Bool(value) => *value,
            Self::String(value) => matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "true" | "1" | "yes" | "on"
            ),
        }
    }
}

pub type ConfigurationSettings = BTreeMap<String, BTreeMap<String, SettingValue>>;

/// Settings service. `mobile_platform` is explicitly supplied because this
/// crate does not contain a Rust equivalent of KDE's `KRuntimePlatform`.
// BLOCKED(port): automatic KRuntimePlatform::runtimePlatform() detection is unavailable in the Rust crate; callers must supply the mobile-platform result.
pub struct Settings {
    mobile_platform: Option<bool>,
}

impl Settings {
    /// Constructs a settings service with the platform decision supplied by
    /// the caller.
    pub fn new(mobile_platform: bool) -> Self {
        Self {
            mobile_platform: Some(mobile_platform),
        }
    }

    /// Process-wide service corresponding to `Settings::self()`.
    ///
    /// Set the platform result with [`Settings::set_mobile_platform`] before
    /// applying configuration; KDE's `KRuntimePlatform` is not available in
    /// this Rust crate.
    pub fn self_() -> &'static Mutex<Settings> {
        static INSTANCE: OnceLock<Mutex<Settings>> = OnceLock::new();
        INSTANCE.get_or_init(|| {
            Mutex::new(Settings {
                mobile_platform: None,
            })
        })
    }

    pub fn set_mobile_platform(&mut self, is_mobile: bool) {
        self.mobile_platform = Some(is_mobile);
    }

    /// Apply the mobile configuration or restore the saved desktop settings.
    pub fn apply_configuration(&mut self) -> io::Result<()> {
        match self.mobile_platform {
            Some(false) => self.load_saved_configuration(),
            Some(true) => self.apply_mobile_configuration(),
            None => Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "KRuntimePlatform::runtimePlatform() is unavailable; set the platform result before applying configuration",
            )),
        }
    }

    /// Save the existing setting once, as used when moving to the mobile
    /// configuration. A previously saved value is never overwritten.
    pub fn save_config_setting(
        &mut self,
        file_name: &str,
        group: &str,
        key: &str,
        value: SettingValue,
    ) -> io::Result<()> {
        let saved_group = saved_group_name(file_name, group);
        let config_path = writable_config_path(CONFIG_FILE);
        if read_config_entry(&config_path, &saved_group, key)?.is_none() {
            write_config_entry(&config_path, &saved_group, key, &value.as_config_value())?;
        }
        Ok(())
    }

    /// Load a saved setting to its original configuration and remove the
    /// saved copy. A blank saved string deletes the original key.
    pub fn load_saved_config_setting(
        &mut self,
        file_name: &str,
        group: &str,
        key: &str,
        write: bool,
    ) -> io::Result<Option<String>> {
        load_saved_config_setting(file_name, group, key, write)
    }

    fn load_saved_configuration(&mut self) -> io::Result<()> {
        let kwin_settings = kwinrc_settings()?;
        load_keys(DESKTOP_KWINRC_FILE, &kwin_settings)?;
        sync_config(DESKTOP_KWINRC_FILE)?;
        reload_kwin_config(DESKTOP_KWINRC_FILE);

        let kdeglobals = kdeglobals_settings();
        load_keys("kdeglobals", &kdeglobals)?;
        sync_config("kdeglobals")?;

        sync_config(CONFIG_FILE)
    }

    fn apply_mobile_configuration(&mut self) -> io::Result<()> {
        let kwin_settings = kwinrc_settings()?;
        crate::envmanager_utils::set_options_immutable(false, MOBILE_KWINRC_FILE, &kwin_settings);

        write_keys(MOBILE_KWINRC_FILE, &kwin_settings)?;
        write_keys(MOBILE_KWINRC_FILE, &kwinrc_default_settings())?;
        sync_config(MOBILE_KWINRC_FILE)?;
        reload_kwin_config(MOBILE_KWINRC_FILE);

        crate::envmanager_utils::set_options_immutable(true, MOBILE_KWINRC_FILE, &kwin_settings);

        write_keys(
            MOBILE_APPLICATIONS_BLACKLIST_FILE,
            &applications_blacklist_default_settings(),
        )?;
        sync_config(MOBILE_APPLICATIONS_BLACKLIST_FILE)?;

        let kdeglobals = kdeglobals_settings();
        crate::envmanager_utils::set_options_immutable(false, MOBILE_KDEGLOBALS_FILE, &kdeglobals);
        write_keys(MOBILE_KDEGLOBALS_FILE, &kdeglobals_default_settings())?;
        write_keys(MOBILE_KDEGLOBALS_FILE, &kdeglobals)?;
        sync_config(MOBILE_KDEGLOBALS_FILE)?;
        crate::envmanager_utils::set_options_immutable(true, MOBILE_KDEGLOBALS_FILE, &kdeglobals);

        let ksmserver = ksmserver_settings();
        crate::envmanager_utils::set_options_immutable(false, MOBILE_KSMSERVERRC_FILE, &ksmserver);
        write_keys(MOBILE_KSMSERVERRC_FILE, &ksmserver)?;
        sync_config(MOBILE_KSMSERVERRC_FILE)?;
        crate::envmanager_utils::set_options_immutable(true, MOBILE_KSMSERVERRC_FILE, &ksmserver);

        sync_config(CONFIG_FILE)?;

        // The C++ source invokes initialize() and ignores its return value.
        let _ = crate::envmanager_devicepresets::DevicePresets::new().initialize();
        Ok(())
    }
}

fn load_keys(file_name: &str, settings: &ConfigurationSettings) -> io::Result<()> {
    for (group, keys) in settings {
        for key in keys.keys() {
            let _ = load_saved_config_setting(file_name, group, key, true)?;
        }
    }
    Ok(())
}

fn load_saved_config_setting(
    file_name: &str,
    group: &str,
    key: &str,
    write: bool,
) -> io::Result<Option<String>> {
    let saved_file = writable_config_path(CONFIG_FILE);
    let saved_group = saved_group_name(file_name, group);
    let Some(value) = read_config_entry(&saved_file, &saved_group, key)? else {
        return Ok(None);
    };

    let destination = writable_config_path(file_name);
    let current = read_config_entry(&destination, group, key)?;
    if write && current.as_deref() != Some(value.as_str()) {
        if value.is_empty() {
            delete_config_entry(&destination, group, key)?;
        } else {
            write_config_entry(&destination, group, key, &value)?;
        }
    }

    delete_config_entry(&saved_file, &saved_group, key)?;
    Ok(Some(value))
}

fn saved_group_name(file_name: &str, group: &str) -> String {
    format!("{SAVED_CONFIG_GROUP}][{file_name}][{group}")
}

fn write_keys(file_name: &str, settings: &ConfigurationSettings) -> io::Result<()> {
    let path = writable_config_path(file_name);
    for (group, entries) in settings {
        for (key, value) in entries {
            write_config_entry(&path, group, key, &value.as_config_value())?;
        }
    }
    Ok(())
}

fn sync_config(file_name: &str) -> io::Result<()> {
    let path = writable_config_path(file_name);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    if !path.exists() {
        fs::write(path, "")?;
    }
    Ok(())
}

fn kwinrc_settings() -> io::Result<ConfigurationSettings> {
    let mobile_config =
        crate::components_mobileshell_components_darkmodecontrol::SharedConfig::open_config(
            CONFIG_FILE,
        );
    let convergence = mobile_config
        .read_entry("General", "convergenceModeEnabled")
        .as_deref()
        .is_some_and(parse_bool);

    let mut settings = ConfigurationSettings::new();
    insert_group(
        &mut settings,
        "Windows",
        [
            (
                "BorderlessMaximizedWindows",
                SettingValue::Bool(!convergence),
            ),
            (
                "Placement",
                SettingValue::String(
                    if convergence {
                        "Centered"
                    } else {
                        "Maximizing"
                    }
                    .to_owned(),
                ),
            ),
            (
                "InteractiveWindowMoveEnabled",
                SettingValue::Bool(convergence),
            ),
        ],
    );
    insert_group(
        &mut settings,
        "Plugins",
        [
            ("blurEnabled", SettingValue::Bool(false)),
            ("convergentwindowsEnabled", SettingValue::Bool(true)),
            ("mobiletaskswitcherEnabled", SettingValue::Bool(true)),
            ("screenedgeEnabled", SettingValue::Bool(false)),
        ],
    );
    insert_group(
        &mut settings,
        "Wayland",
        [("VirtualKeyboardEnabled", SettingValue::Bool(true))],
    );
    insert_group(
        &mut settings,
        "org.kde.kdecoration2",
        [
            (
                "ButtonsOnRight",
                SettingValue::String(if convergence { "HIAX" } else { "H" }.to_owned()),
            ),
            ("NoPlugin", SettingValue::Bool(false)),
        ],
    );
    insert_group(
        &mut settings,
        "Input",
        [(
            "TabletMode",
            SettingValue::String(if convergence { "off" } else { "auto" }.to_owned()),
        )],
    );
    Ok(settings)
}

fn kwinrc_default_settings() -> ConfigurationSettings {
    let mut settings = ConfigurationSettings::new();
    insert_group(
        &mut settings,
        "Wayland",
        [(
            "InputMethod",
            SettingValue::String(
                "/usr/share/applications/org.kde.plasma.keyboard.desktop".to_owned(),
            ),
        )],
    );
    settings
}

fn applications_blacklist_default_settings() -> ConfigurationSettings {
    let mut settings = ConfigurationSettings::new();
    insert_group(
        &mut settings,
        "Applications",
        [(
            "blacklist",
            SettingValue::String(concat!(
                "assistant,assistant-qt5,avahi-discover,bssh,bvnc,ciborium,cuttlefish,designer,designer-qt5,htop,ktelnetservice5,linguist,linguist-qt5,",
                "org.kde.kcharselect,org.kde.kfind,org.kde.klipper,org.kde.kmag,org.kde.kmenuedit,org.kde.kmousetool,org.kde.krfb,",
                "org.kde.kuserfeedback-console,org.kde.kwalletmanager5,org.kde.okular,org.kde.perusecreator,org.kde.plasma.themeexplorer,org.kde.plasma-welcome,",
                "nvtop,qt5-qdbusviewer,qv4l2,qvidcap,syncmonitorhelper,UserFeedbackConsole,waydroid.com.android.calculator2,waydroid.com.android.camera2,",
                "waydroid.com.android.contacts,waydroid.com.android.deskclock,waydroid.com.android.documentsui,waydroid.com.android.gallery3d,",
                "waydroid.com.android.inputmethod.latin,waydroid.com.android.settings,waydroid.org.lineageos.eleven,waydroid.org.lineageos.etar,",
                "waydroid.org.lineageos.jelly,waydroid.org.lineageos.recorder,wordview,org.kde.drkonqi.coredump.gui,org.kde.kdeconnect.sms"
            ).to_owned(),
        ))],
    );
    settings
}

fn kdeglobals_default_settings() -> ConfigurationSettings {
    let mut settings = ConfigurationSettings::new();
    insert_group(
        &mut settings,
        "General",
        [(
            "BrowserApplication",
            SettingValue::String("angelfish".to_owned()),
        )],
    );
    settings
}

fn kdeglobals_settings() -> ConfigurationSettings {
    let mut settings = ConfigurationSettings::new();
    insert_group(
        &mut settings,
        "KDE",
        [(
            "LookAndFeelPackage",
            SettingValue::String("org.kde.breeze.mobile".to_owned()),
        )],
    );
    settings
}

fn ksmserver_settings() -> ConfigurationSettings {
    let mut settings = ConfigurationSettings::new();
    insert_group(
        &mut settings,
        "General",
        [("loginMode", SettingValue::String("emptySession".to_owned()))],
    );
    settings
}

fn insert_group<const N: usize>(
    settings: &mut ConfigurationSettings,
    group: &str,
    values: [(&str, SettingValue); N],
) {
    let entries = settings.entry(group.to_owned()).or_default();
    for (key, value) in values {
        entries.insert(key.to_owned(), value);
    }
}

fn reload_kwin_config(file_name: &str) {
    let Ok(connection) = Connection::session() else {
        return;
    };

    let _ = connection.emit_signal(None::<&str>, "/KWin", "org.kde.KWin", "reloadConfig", &());

    for effect in KWIN_EFFECTS {
        let enabled = read_config_entry(
            &writable_config_path(file_name),
            "Plugins",
            &format!("{effect}Enabled"),
        )
        .ok()
        .flatten()
        .as_deref()
        .is_some_and(parse_bool);
        let method = if enabled {
            "loadEffect"
        } else {
            "unloadEffect"
        };
        let _ = connection.call_method(
            Some("org.kde.KWin"),
            "/Effects",
            Some("org.kde.kwin.Effects"),
            method,
            &(effect,),
        );
    }

    for script in KWIN_SCRIPTS {
        let enabled = read_config_entry(
            &writable_config_path(file_name),
            "Plugins",
            &format!("{script}Enabled"),
        )
        .ok()
        .flatten()
        .as_deref()
        .is_some_and(parse_bool);

        if !enabled {
            let _ = connection.call_method(
                Some("org.kde.KWin"),
                "/Scripting",
                Some("org.kde.kwin.Scripting"),
                "unloadScript",
                &(script,),
            );
        }
    }

    let _ = connection.call_method(
        Some("org.kde.KWin"),
        "/Scripting",
        Some("org.kde.kwin.Scripting"),
        "start",
        &(),
    );
    let _ = connection.emit_signal(None::<&str>, "/KWin", "org.kde.KWin", "reconfigure", &());
}

fn parse_bool(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "true" | "1" | "yes" | "on"
    )
}

fn config_home() -> PathBuf {
    if let Some(path) = env::var_os("XDG_CONFIG_HOME").map(PathBuf::from) {
        if path.is_absolute() {
            return path;
        }
    }
    env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".config")
}

fn writable_config_path(file_name: &str) -> PathBuf {
    config_home().join(file_name)
}

fn read_config_entry(path: &Path, group: &str, key: &str) -> io::Result<Option<String>> {
    let contents = match fs::read_to_string(path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };

    let mut active_group = "";
    for line in contents.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            active_group = &trimmed[1..trimmed.len() - 1];
        } else if active_group == group && !trimmed.starts_with('#') && !trimmed.starts_with(';') {
            if let Some((entry_key, value)) = trimmed.split_once('=') {
                if entry_key.trim().trim_end_matches("[$i]") == key {
                    return Ok(Some(value.trim().to_owned()));
                }
            }
        }
    }
    Ok(None)
}

fn write_config_entry(path: &Path, group: &str, key: &str, value: &str) -> io::Result<()> {
    let contents = match fs::read_to_string(path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error),
    };
    write_or_delete_entry(path, &contents, group, key, Some(value))
}

fn delete_config_entry(path: &Path, group: &str, key: &str) -> io::Result<()> {
    let contents = match fs::read_to_string(path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    write_or_delete_entry(path, &contents, group, key, None)
}

fn write_or_delete_entry(
    path: &Path,
    contents: &str,
    group: &str,
    key: &str,
    value: Option<&str>,
) -> io::Result<()> {
    let mut lines = contents.lines().map(str::to_owned).collect::<Vec<_>>();
    let mut section_start = None;
    let mut section_end = lines.len();

    for (index, line) in lines.iter().enumerate() {
        if let Some(name) = config_group_name(line) {
            if section_start.is_some() {
                section_end = index;
                break;
            }
            if name == group {
                section_start = Some(index);
            }
        }
    }

    if let Some(start) = section_start {
        let mut found = false;
        let mut index = start + 1;
        while index < section_end {
            let matches_key = lines[index]
                .split_once('=')
                .is_some_and(|(existing_key, _)| {
                    existing_key.trim().trim_end_matches("[$i]") == key
                });
            if matches_key {
                if let Some(value) = value {
                    if !found {
                        lines[index] = format!("{key}={value}");
                        found = true;
                        index += 1;
                    } else {
                        lines.remove(index);
                        section_end -= 1;
                    }
                } else {
                    lines.remove(index);
                    section_end -= 1;
                }
            } else {
                index += 1;
            }
        }

        if let Some(value) = value {
            if !found {
                lines.insert(section_end, format!("{key}={value}"));
            }
        }
    } else if let Some(value) = value {
        if !lines.is_empty() && !lines.last().is_some_and(String::is_empty) {
            lines.push(String::new());
        }
        lines.push(format!("[{group}]"));
        lines.push(format!("{key}={value}"));
    }

    let mut output = lines.join("\n");
    if !output.is_empty() || !contents.is_empty() {
        output.push('\n');
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, output)
}

fn config_group_name(line: &str) -> Option<&str> {
    line.trim().strip_prefix('[')?.strip_suffix(']')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_configuration_tables_keep_exact_values() {
        let settings = kwinrc_settings().expect("read config with default when absent");
        assert_eq!(
            settings["Windows"]["Placement"],
            SettingValue::String("Maximizing".to_owned())
        );
        assert_eq!(
            settings["Plugins"]["convergentwindowsEnabled"],
            SettingValue::Bool(true)
        );
        assert_eq!(
            kdeglobals_default_settings()["General"]["BrowserApplication"],
            SettingValue::String("angelfish".to_owned())
        );
        assert_eq!(
            ksmserver_settings()["General"]["loginMode"],
            SettingValue::String("emptySession".to_owned())
        );
    }

    #[test]
    fn nested_saved_configuration_group_is_constructed_as_kconfig_path() {
        assert_eq!(
            saved_group_name("kwinrc", "Windows"),
            "SavedConfig][kwinrc][Windows"
        );
    }
}
