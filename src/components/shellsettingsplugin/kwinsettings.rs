// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2025 Florian RICHER <florian.richer@protonmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Rust port of `components/shellsettingsplugin/kwinsettings.cpp`.
//!
//! QML singleton (`ShellSettings.KWinSettings`) exposing KWin's Wayland
//! double-tap wakeup setting and Plasma Mobile's screen-edge touch target
//! setting through properties and change callbacks.
//!
//! NOTE(port): the original is a `QObject` with two `Q_PROPERTY`s and two
//! `KConfigWatcher`s. The Rust port keeps the same members (`m_config`,
//! `m_overlayConfig`, `m_configWatcher`, `m_overlayConfigWatcher`), exposes the
//! properties through `double_tap_wakeup()`/`set_double_tap_wakeup()` and
//! `screen_edge_touch_target()`/`set_screen_edge_touch_target()`, and the
//! `doubleTapWakeupChanged`/`screenEdgeTouchTargetChanged` signals through the
//! `on_*_changed` callbacks. `KConfigWatcher` (KDirWatch/inotify) is emulated by
//! the polling watcher already used by the other Rust config ports; the queued
//! notifications are dispatched by [`KWinSettings::process_pending_events`].

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use zbus::blocking::Connection;

use crate::components_mobileshell_components_darkmodecontrol::{
    ConfigChangedEvent, ConfigWatcher, SharedConfig,
};

/// `CONFIG_FILE`
const CONFIG_FILE: &str = "kwinrc";
/// `OVERLAY_CONFIG_FILE`
const OVERLAY_CONFIG_FILE: &str = "plasma-mobile/kwinrc";
/// `WAYLAND_CONFIG_GROUP`
const WAYLAND_CONFIG_GROUP: &str = "Wayland";
/// `SCREEN_EDGES_CONFIG_GROUP`
const SCREEN_EDGES_CONFIG_GROUP: &str = "ScreenEdges";
/// `DoubleTapWakeup` entry of the `Wayland` group.
const DOUBLE_TAP_WAKEUP_KEY: &str = "DoubleTapWakeup";
/// `TouchTarget` entry of the `ScreenEdges` group.
const TOUCH_TARGET_KEY: &str = "TouchTarget";

/// `QDBusMessage::createSignal("/KWin", "org.kde.KWin", "reloadConfig")`
const KWIN_SERVICE_PATH: &str = "/KWin";
/// `org.kde.KWin`
const KWIN_INTERFACE: &str = "org.kde.KWin";
/// `reloadConfig`
const KWIN_RELOAD_CONFIG_SIGNAL: &str = "reloadConfig";

type ChangedHandler = Box<dyn FnMut() + Send>;

/// Port of `KWinSettings` (`QML_NAMED_ELEMENT(KWinSettings)`, `QML_SINGLETON`).
pub struct KWinSettings {
    /// `m_config` — `KSharedConfig::openConfig("kwinrc")`.
    config: SharedConfig,
    /// `m_overlayConfig` — `KSharedConfig::openConfig("plasma-mobile/kwinrc")`.
    overlay_config: SharedConfig,
    /// `m_configWatcher`
    config_watcher: ConfigWatcher,
    /// `m_overlayConfigWatcher`
    overlay_config_watcher: ConfigWatcher,
    /// `doubleTapWakeupChanged`
    double_tap_wakeup_changed: Option<ChangedHandler>,
    /// `screenEdgeTouchTargetChanged`
    screen_edge_touch_target_changed: Option<ChangedHandler>,
}

impl KWinSettings {
    /// `KWinSettings::KWinSettings(QObject *parent)`
    pub fn new() -> Self {
        let config = SharedConfig::open_config(CONFIG_FILE);
        let overlay_config = SharedConfig::open_config(OVERLAY_CONFIG_FILE);

        let config_watcher = ConfigWatcher::create(&config);
        let overlay_config_watcher = ConfigWatcher::create(&overlay_config);

        Self {
            config,
            overlay_config,
            config_watcher,
            overlay_config_watcher,
            double_tap_wakeup_changed: None,
            screen_edge_touch_target_changed: None,
        }
    }

    /// The `QML_SINGLETON` instance (`ShellSettings.KWinSettings`).
    pub fn instance() -> &'static std::sync::Mutex<KWinSettings> {
        static INSTANCE: std::sync::OnceLock<std::sync::Mutex<KWinSettings>> =
            std::sync::OnceLock::new();
        INSTANCE.get_or_init(|| std::sync::Mutex::new(KWinSettings::new()))
    }

    /// `KWinSettings::doubleTapWakeup()`
    ///
    /// Whether Double Tap to Wakeup is enabled (`Wayland/DoubleTapWakeup`,
    /// default `true`).
    pub fn double_tap_wakeup(&self) -> bool {
        self.config
            .read_entry(WAYLAND_CONFIG_GROUP, DOUBLE_TAP_WAKEUP_KEY)
            .map(|value| parse_bool(&value))
            .unwrap_or(true)
    }

    /// `KWinSettings::setDoubleTapWakeup(bool enabled)`
    pub fn set_double_tap_wakeup(&mut self, enabled: bool) {
        if enabled != self.double_tap_wakeup() {
            if let Err(error) = write_config_entry(
                &self.config.file_paths(),
                CONFIG_FILE,
                WAYLAND_CONFIG_GROUP,
                DOUBLE_TAP_WAKEUP_KEY,
                if enabled { "true" } else { "false" },
            ) {
                eprintln!("Unable to write {CONFIG_FILE}: {error}");
            }
        }
    }

    /// `KWinSettings::screenEdgeTouchTarget()`
    ///
    /// The screen edge touch target (`ScreenEdges/TouchTarget`, default `0`).
    pub fn screen_edge_touch_target(&self) -> i32 {
        self.overlay_config
            .read_entry(SCREEN_EDGES_CONFIG_GROUP, TOUCH_TARGET_KEY)
            .and_then(|value| value.trim().parse::<i32>().ok())
            .unwrap_or(0)
    }

    /// `KWinSettings::setScreenEdgeTouchTarget(int target)`
    pub fn set_screen_edge_touch_target(&mut self, target: i32) {
        // Use m_overlayConfig instead of m_config so we don't affect other shells
        if target != self.screen_edge_touch_target() {
            if let Err(error) = write_config_entry(
                &self.overlay_config.file_paths(),
                OVERLAY_CONFIG_FILE,
                SCREEN_EDGES_CONFIG_GROUP,
                TOUCH_TARGET_KEY,
                &target.to_string(),
            ) {
                eprintln!("Unable to write {OVERLAY_CONFIG_FILE}: {error}");
                return;
            }

            // Notify KWin to reload its config so screen edges are updated live
            notify_kwin_reload_config();
        }
    }

    /// Connects the `doubleTapWakeupChanged` signal.
    pub fn on_double_tap_wakeup_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.double_tap_wakeup_changed = Some(Box::new(handler));
    }

    /// Connects the `screenEdgeTouchTargetChanged` signal.
    pub fn on_screen_edge_touch_target_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.screen_edge_touch_target_changed = Some(Box::new(handler));
    }

    /// Dispatches the queued `KConfigWatcher::configChanged` notifications.
    ///
    /// NOTE(port): the original slots are invoked by the Qt event loop; the Rust
    /// port queues the notifications and dispatches them whenever the singleton
    /// is used.
    pub fn process_pending_events(&mut self) {
        for event in self.config_watcher.take_events() {
            self.config_changed(event);
        }

        for event in self.overlay_config_watcher.take_events() {
            self.overlay_config_changed(event);
        }
    }

    /// `m_configWatcher` slot: `Q_UNUSED(names)`, only the group is checked.
    fn config_changed(&mut self, event: ConfigChangedEvent) {
        if event.group == WAYLAND_CONFIG_GROUP {
            if let Some(handler) = self.double_tap_wakeup_changed.as_mut() {
                handler();
            }
        }
    }

    /// `m_overlayConfigWatcher` slot: group and changed entry names are checked.
    fn overlay_config_changed(&mut self, event: ConfigChangedEvent) {
        if event.group == SCREEN_EDGES_CONFIG_GROUP && event.entries.contains_key(TOUCH_TARGET_KEY)
        {
            if let Some(handler) = self.screen_edge_touch_target_changed.as_mut() {
                handler();
            }
        }
    }
}

impl Default for KWinSettings {
    fn default() -> Self {
        Self::new()
    }
}

/// `QDBusConnection::sessionBus().send(message)` for the `reloadConfig` signal.
fn notify_kwin_reload_config() {
    let connection = match Connection::session() {
        Ok(connection) => connection,
        Err(err) => {
            eprintln!("Failed to connect to the session bus: {err}");
            return;
        }
    };

    if let Err(err) = connection.emit_signal(
        None::<&str>,
        KWIN_SERVICE_PATH,
        KWIN_INTERFACE,
        KWIN_RELOAD_CONFIG_SIGNAL,
        &(),
    ) {
        eprintln!("Failed to send {KWIN_INTERFACE}.{KWIN_RELOAD_CONFIG_SIGNAL}: {err}");
    }
}

/// `KConfigGroup::readEntry("DoubleTapWakeup", true)` value parsing.
fn parse_bool(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "true" | "1" | "yes" | "on"
    )
}

/// `KConfigGroup::writeEntry(key, value, KConfigGroup::Notify)` followed by
/// `KSharedConfig::sync()`.
///
/// NOTE(port): KConfig writes to the user's writable config file (the first
/// entry of the XDG config search path). The Rust port edits that file in place,
/// keeping the other groups and entries untouched.
fn write_config_entry(
    search_paths: &[PathBuf],
    file_name: &str,
    group: &str,
    key: &str,
    value: &str,
) -> std::io::Result<()> {
    let path = writable_config_path(search_paths, file_name);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    let contents = fs::read_to_string(&path).unwrap_or_default();
    let mut lines: Vec<String> = contents.lines().map(str::to_owned).collect();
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

    let entry = format!("{key}={value}");
    if let Some(start) = section_start {
        let mut found = false;
        for line in &mut lines[start + 1..section_end] {
            if line
                .split_once('=')
                .is_some_and(|(existing_key, _)| existing_key.trim() == key)
            {
                if !found {
                    *line = entry.clone();
                    found = true;
                } else {
                    line.clear();
                }
            }
        }
        if !found {
            lines.insert(section_end, entry);
        }
    } else {
        if !lines.is_empty() && !lines.last().is_some_and(String::is_empty) {
            lines.push(String::new());
        }
        lines.push(format!("[{group}]"));
        lines.push(entry);
    }

    let mut output = lines.join("\n");
    output.push('\n');
    fs::write(path, output)
}

/// `[Group]` header of a KConfig line.
fn config_group_name(line: &str) -> Option<&str> {
    line.trim().strip_prefix('[')?.strip_suffix(']')
}

/// The writable config file used by `KSharedConfig::sync()`.
fn writable_config_path(search_paths: &[PathBuf], file_name: &str) -> PathBuf {
    if let Some(path) = search_paths.first() {
        return path.clone();
    }

    let base = match env::var_os("XDG_CONFIG_HOME").map(PathBuf::from) {
        Some(path) if path.is_absolute() => path,
        _ => env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| Path::new(".").to_path_buf())
            .join(".config"),
    };

    base.join(file_name)
}
