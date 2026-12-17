// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2023 by Devin Lin <devin@kde.org>
// SPDX-FileCopyrightText: 2026 Florian Richer <florian.richer@protonmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Port of `components/mobileshell/components/darkmodecontrol.cpp`.
//!
//! QML singleton (`MobileShell.DarkModeControl`) exposing the `darkMode`
//! property: it reports whether the current Plasma color scheme is
//! `BreezeDark` and switches between `BreezeDark`/`BreezeLight` through
//! `plasma-apply-colorscheme`.
//!
//! NOTE(port): the original is a `QObject` with a `Q_PROPERTY` and a
//! `KConfigWatcher`. The Rust port keeps the same members (`m_globalConfigWatcher`,
//! `m_colorsSettings`, `m_darkMode`) as fields, exposes the property through
//! `dark_mode()`/`set_dark_mode()` and the `darkModeChanged` signal through the
//! `on_dark_mode_changed` callback. `KConfigWatcher` (KDirWatch/inotify) is
//! emulated by a polling thread that reports the changed config groups.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

/// `GROUP_NAME`
pub const GROUP_NAME: &str = "General";
/// `GROUP_ENTRY`
pub const GROUP_ENTRY: &str = "ColorScheme";
/// Color scheme applied when `darkMode` is enabled.
pub const DARK_COLOR_SCHEME: &str = "BreezeDark";
/// Color scheme applied when `darkMode` is disabled.
pub const LIGHT_COLOR_SCHEME: &str = "BreezeLight";
/// `plasma-apply-colorscheme`
pub const COLOR_SCHEME_COMMAND: &str = "plasma-apply-colorscheme";
/// `<kcfgfile name="kdeglobals"/>` from `colorssettings.kcfg`.
pub const KDE_GLOBALS_FILE: &str = "kdeglobals";
/// Default value of the `ColorScheme` entry (`colorssettings.kcfg`).
pub const DEFAULT_COLOR_SCHEME: &str = "BreezeLight";

/// Poll interval used to emulate `KConfigWatcher` (KDirWatch/inotify).
const WATCHER_POLL_INTERVAL: Duration = Duration::from_millis(500);

/// Port of `KSharedConfig::openConfig("kdeglobals")`.
///
/// NOTE(port): `KSharedConfig` merges every `kdeglobals` found in the XDG config
/// search path; the Rust port reads the same files in the same order and returns
/// the first value found, which is the value KConfig would report.
#[derive(Clone, Debug)]
pub struct SharedConfig {
    file_name: String,
}

impl SharedConfig {
    /// `KSharedConfig::openConfig(fileName)`
    pub fn open_config(file_name: &str) -> Self {
        Self {
            file_name: file_name.to_string(),
        }
    }

    /// Name of the config file (`kdeglobals`).
    pub fn file_name(&self) -> &str {
        &self.file_name
    }

    /// Config files searched by `KSharedConfig::openConfig`.
    pub fn file_paths(&self) -> Vec<PathBuf> {
        config_file_paths(&self.file_name)
    }

    /// `KConfigGroup::readEntry` for a string entry.
    pub fn read_entry(&self, group: &str, key: &str) -> Option<String> {
        for path in self.file_paths() {
            let Ok(contents) = fs::read_to_string(&path) else {
                continue;
            };

            if let Some(value) = parse_config_entry(&contents, group, key) {
                return Some(value);
            }
        }

        None
    }

    /// `KConfigGroup::readEntry(key, defaultValue)`.
    pub fn read_entry_or(&self, group: &str, key: &str, default: &str) -> String {
        self.read_entry(group, key)
            .unwrap_or_else(|| default.to_string())
    }
}

/// Port of the generated `ColorsSettings` singleton (`colorssettings.kcfgc`).
///
/// Only the members used by `DarkModeControl` are ported: `self()`,
/// `sharedConfig()` and the `colorScheme` property.
pub struct ColorsSettings {
    config: SharedConfig,
}

impl ColorsSettings {
    /// `ColorsSettings::self()`
    pub fn self_() -> Self {
        Self {
            config: SharedConfig::open_config(KDE_GLOBALS_FILE),
        }
    }

    /// `ColorsSettings::sharedConfig()`
    pub fn shared_config(&self) -> &SharedConfig {
        &self.config
    }

    /// `ColorsSettings::colorScheme()`
    pub fn color_scheme(&self) -> String {
        self.config
            .read_entry_or(GROUP_NAME, GROUP_ENTRY, DEFAULT_COLOR_SCHEME)
    }
}

/// Payload of `KConfigWatcher::configChanged(group, names)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigChangedEvent {
    /// `KConfigGroup::name()` of the group that changed.
    pub group: String,
    /// Entries of the changed `KConfigGroup` (`group.readEntry(...)`).
    pub entries: BTreeMap<String, String>,
}

impl ConfigChangedEvent {
    /// `KConfigGroup::readEntry(key)` for the changed group.
    pub fn read_entry(&self, key: &str) -> Option<&str> {
        self.entries.get(key).map(String::as_str)
    }
}

/// Port of `KConfigWatcher`.
///
/// NOTE(port): the original relies on KDirWatch (inotify) and delivers
/// `configChanged` from the Qt event loop. The Rust port polls the config files
/// on a background thread and queues the changed groups; they are dispatched by
/// [`ConfigWatcher::take_events`] (called from
/// [`DarkModeControl::process_pending_events`]).
pub struct ConfigWatcher {
    events: Option<Receiver<ConfigChangedEvent>>,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl ConfigWatcher {
    /// `KConfigWatcher::create(config)`
    pub fn create(config: &SharedConfig) -> Self {
        let (sender, receiver) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let handle = spawn_config_watcher(config.file_paths(), sender, stop.clone());

        Self {
            events: Some(receiver),
            stop,
            handle: Some(handle),
        }
    }

    /// Drains the pending `configChanged` notifications.
    pub fn take_events(&mut self) -> Vec<ConfigChangedEvent> {
        let mut events = Vec::new();
        let mut disconnected = false;

        if let Some(receiver) = self.events.as_ref() {
            loop {
                match receiver.try_recv() {
                    Ok(event) => events.push(event),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }
        }

        if disconnected {
            self.events = None;
        }

        events
    }
}

impl Drop for ConfigWatcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

/// Port of `DarkModeControl` (`QML_SINGLETON`).
pub struct DarkModeControl {
    global_config_watcher: ConfigWatcher,
    /// `m_colorsSettings` — kept as a member like in the original; it is only
    /// read in the constructor (`sharedConfig()`/`colorScheme()`).
    #[allow(dead_code)]
    colors_settings: ColorsSettings,
    dark_mode: bool,
    dark_mode_changed: Option<Box<dyn FnMut() + Send>>,
}

impl DarkModeControl {
    /// `DarkModeControl::DarkModeControl(QObject *parent)`
    pub fn new() -> Self {
        let colors_settings = ColorsSettings::self_();
        let global_config_watcher = ConfigWatcher::create(colors_settings.shared_config());

        // set property initially
        let dark_mode = colors_settings.color_scheme() == DARK_COLOR_SCHEME;

        Self {
            global_config_watcher,
            colors_settings,
            dark_mode,
            dark_mode_changed: None,
        }
    }

    /// The `QML_SINGLETON` instance (`MobileShell.DarkModeControl`).
    pub fn instance() -> &'static Mutex<DarkModeControl> {
        static INSTANCE: OnceLock<Mutex<DarkModeControl>> = OnceLock::new();
        INSTANCE.get_or_init(|| Mutex::new(DarkModeControl::new()))
    }

    /// `DarkModeControl::darkMode()`
    pub fn dark_mode(&self) -> bool {
        self.dark_mode
    }

    /// Connects the `darkModeChanged` signal.
    pub fn on_dark_mode_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.dark_mode_changed = Some(Box::new(handler));
    }

    /// `DarkModeControl::setDarkMode(bool)`
    pub fn set_dark_mode(&mut self, dark_mode: bool) {
        // use plasma-apply-colorscheme since it has logic for notifying the shell of changes
        let color_scheme = if dark_mode {
            DARK_COLOR_SCHEME
        } else {
            LIGHT_COLOR_SCHEME
        };
        let _ = Command::new(COLOR_SCHEME_COMMAND)
            .arg(color_scheme)
            .status();

        self.dark_mode = dark_mode;
        self.emit_dark_mode_changed();
    }

    /// Dispatches the queued `KConfigWatcher::configChanged` notifications.
    ///
    /// NOTE(port): the original slot is invoked by the Qt event loop; the Rust
    /// port queues the notifications and dispatches them whenever the singleton
    /// is used.
    pub fn process_pending_events(&mut self) {
        for event in self.global_config_watcher.take_events() {
            if event.group == GROUP_NAME {
                // `group.readEntry(GROUP_ENTRY) == "BreezeDark"`
                self.dark_mode = event.read_entry(GROUP_ENTRY) == Some(DARK_COLOR_SCHEME);
                self.emit_dark_mode_changed();
            }
        }
    }

    /// `Q_EMIT darkModeChanged()`
    fn emit_dark_mode_changed(&mut self) {
        if let Some(handler) = self.dark_mode_changed.as_mut() {
            handler();
        }
    }
}

impl Default for DarkModeControl {
    fn default() -> Self {
        Self::new()
    }
}

/// Watches the config files and reports the groups whose entries changed.
fn spawn_config_watcher(
    paths: Vec<PathBuf>,
    sender: Sender<ConfigChangedEvent>,
    stop: Arc<AtomicBool>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let mut previous = read_config_groups(&paths);

        while !stop.load(Ordering::Relaxed) {
            thread::sleep(WATCHER_POLL_INTERVAL);

            if stop.load(Ordering::Relaxed) {
                break;
            }

            let current = read_config_groups(&paths);

            for (group, entries) in &current {
                if previous.get(group) != Some(entries)
                    && sender
                        .send(ConfigChangedEvent {
                            group: group.clone(),
                            entries: entries.clone(),
                        })
                        .is_err()
                {
                    return;
                }
            }

            for group in previous.keys() {
                if !current.contains_key(group)
                    && sender
                        .send(ConfigChangedEvent {
                            group: group.clone(),
                            entries: BTreeMap::new(),
                        })
                        .is_err()
                {
                    return;
                }
            }

            previous = current;
        }
    })
}

/// Reads every group of every config file, first value found wins (KConfig merge order).
fn read_config_groups(paths: &[PathBuf]) -> BTreeMap<String, BTreeMap<String, String>> {
    let mut groups: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();

    for path in paths {
        let Ok(contents) = fs::read_to_string(path) else {
            continue;
        };

        let mut current_group = String::new();

        for line in contents.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }

            if let Some(rest) = line.strip_prefix('[') {
                if let Some(end) = rest.find(']') {
                    current_group = rest[..end].to_string();
                }
                continue;
            }

            if let Some((key, value)) = line.split_once('=') {
                groups
                    .entry(current_group.clone())
                    .or_default()
                    .entry(key.trim().to_string())
                    .or_insert_with(|| value.trim().to_string());
            }
        }
    }

    groups
}

/// Parses a KConfig file and returns the `group`/`key` entry if present.
fn parse_config_entry(contents: &str, group: &str, key: &str) -> Option<String> {
    let mut current_group = String::new();

    for line in contents.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        if let Some(rest) = line.strip_prefix('[') {
            if let Some(end) = rest.find(']') {
                current_group = rest[..end].to_string();
            }
            continue;
        }

        if current_group != group {
            continue;
        }

        if let Some((entry_key, entry_value)) = line.split_once('=') {
            if entry_key.trim() == key {
                return Some(entry_value.trim().to_string());
            }
        }
    }

    None
}

/// Config files searched by `KSharedConfig::openConfig("kdeglobals")`.
fn config_file_paths(file_name: &str) -> Vec<PathBuf> {
    let mut directories: Vec<PathBuf> = Vec::new();

    match env::var_os("XDG_CONFIG_HOME").map(PathBuf::from) {
        Some(path) if path.is_absolute() => directories.push(path),
        _ => {
            if let Some(home) = env::var_os("HOME") {
                directories.push(PathBuf::from(home).join(".config"));
            }
        }
    }

    match env::var_os("XDG_CONFIG_DIRS") {
        Some(paths) => {
            for path in env::split_paths(&paths) {
                if path.is_absolute() {
                    directories.push(path);
                }
            }
        }
        None => directories.push(PathBuf::from("/etc/xdg")),
    }

    // In bin/startplasmamobile, `~/.config/plasma-mobile` is added to XDG_CONFIG_DIRS
    if let Some(home) = env::var_os("HOME") {
        directories.push(PathBuf::from(home).join(".config").join("plasma-mobile"));
    }

    directories
        .into_iter()
        .map(|directory| directory.join(file_name))
        .collect()
}
