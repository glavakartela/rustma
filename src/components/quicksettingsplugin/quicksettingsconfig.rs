// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2022 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Rust port of `components/quicksettingsplugin/quicksettingsconfig.cpp`.
//!
//! `KConfigWatcher` notifications are polled and dispatched by
//! [`QuickSettingsConfig::process_pending_events`], matching the event-queue
//! approach used by the other Rust config ports.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

const CONFIG_FILE: &str = "plasmamobilerc";
const QUICKSETTINGS_CONFIG_GROUP: &str = "QuickSettings";
const ENABLED_QUICK_SETTINGS: &str = "enabledQuickSettings";
const DISABLED_QUICK_SETTINGS: &str = "disabledQuickSettings";
const WATCHER_POLL_INTERVAL: Duration = Duration::from_millis(500);

const DEFAULT_ENABLED_QUICK_SETTINGS: [&str; 17] = [
    "org.kde.plasma.quicksetting.wifi",
    "org.kde.plasma.quicksetting.mobiledata",
    "org.kde.plasma.quicksetting.bluetooth",
    "org.kde.plasma.quicksetting.flashlight",
    "org.kde.plasma.quicksetting.screenrotation",
    "org.kde.plasma.quicksetting.settingsapp",
    "org.kde.plasma.quicksetting.airplanemode",
    "org.kde.plasma.quicksetting.audio",
    "org.kde.plasma.quicksetting.battery",
    "org.kde.plasma.quicksetting.record",
    "org.kde.plasma.quicksetting.nightcolor",
    "org.kde.plasma.quicksetting.screenshot",
    "org.kde.plasma.quicksetting.powermenu",
    "org.kde.plasma.quicksetting.donotdisturb",
    "org.kde.plasma.quicksetting.caffeine",
    "org.kde.plasma.quicksetting.keyboardtoggle",
    "org.kde.plasma.quicksetting.hotspot",
];

/// Wrapper for the mobile-shell quick-settings configuration.
pub struct QuickSettingsConfig {
    config_path: PathBuf,
    watcher: ConfigWatcher,
    enabled_quick_settings_changed: Option<Box<dyn FnMut()>>,
    disabled_quick_settings_changed: Option<Box<dyn FnMut()>>,
}

impl QuickSettingsConfig {
    /// Opens `plasmamobilerc` and begins watching the `QuickSettings` group.
    pub fn new() -> Self {
        let config_path = config_file_paths()
            .into_iter()
            .next()
            .unwrap_or_else(|| PathBuf::from(CONFIG_FILE));
        let watcher = ConfigWatcher::new(config_path.clone());

        Self {
            config_path,
            watcher,
            enabled_quick_settings_changed: None,
            disabled_quick_settings_changed: None,
        }
    }

    /// Returns the enabled quick-setting IDs, using the source-defined defaults
    /// when the config entry is absent.
    pub fn enabled_quick_settings(&self) -> Vec<String> {
        read_entry(&self.config_path, ENABLED_QUICK_SETTINGS)
            .map(|value| decode_list(&value))
            .unwrap_or_else(|| {
                DEFAULT_ENABLED_QUICK_SETTINGS
                    .iter()
                    .map(|value| (*value).to_string())
                    .collect()
            })
    }

    /// Stores enabled quick-setting IDs and synchronizes the config file.
    pub fn set_enabled_quick_settings(&mut self, list: &mut Vec<String>) {
        self.write_entry(ENABLED_QUICK_SETTINGS, list);
    }

    /// Returns the disabled quick-setting IDs, or an empty list if absent.
    pub fn disabled_quick_settings(&self) -> Vec<String> {
        read_entry(&self.config_path, DISABLED_QUICK_SETTINGS)
            .map(|value| decode_list(&value))
            .unwrap_or_default()
    }

    /// Stores disabled quick-setting IDs and synchronizes the config file.
    pub fn set_disabled_quick_settings(&mut self, list: &mut Vec<String>) {
        self.write_entry(DISABLED_QUICK_SETTINGS, list);
    }

    /// Connects a handler for `enabledQuickSettingsChanged`.
    pub fn on_enabled_quick_settings_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.enabled_quick_settings_changed = Some(Box::new(handler));
    }

    /// Connects a handler for `disabledQuickSettingsChanged`.
    pub fn on_disabled_quick_settings_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.disabled_quick_settings_changed = Some(Box::new(handler));
    }

    /// Dispatches config-change notifications queued by the watcher thread.
    pub fn process_pending_events(&mut self) {
        if self.watcher.take_changed() {
            if let Some(handler) = self.enabled_quick_settings_changed.as_mut() {
                handler();
            }
            if let Some(handler) = self.disabled_quick_settings_changed.as_mut() {
                handler();
            }
        }
    }

    fn write_entry(&mut self, key: &str, list: &[String]) {
        let value = encode_list(list);
        if let Err(error) = write_config_entry(&self.config_path, key, &value) {
            eprintln!("Unable to write {}: {error}", self.config_path.display());
        }
    }
}

impl Default for QuickSettingsConfig {
    fn default() -> Self {
        Self::new()
    }
}

struct ConfigWatcher {
    events: Receiver<()>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl ConfigWatcher {
    fn new(path: PathBuf) -> Self {
        let (sender, events) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let handle = thread::spawn(move || watch_config(path, sender, thread_stop));
        Self {
            events,
            stop,
            handle: Some(handle),
        }
    }

    fn take_changed(&self) -> bool {
        let mut changed = false;
        loop {
            match self.events.try_recv() {
                Ok(()) => changed = true,
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            }
        }
        changed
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

fn watch_config(path: PathBuf, sender: Sender<()>, stop: Arc<AtomicBool>) {
    let mut previous = read_group(&path);
    while !stop.load(Ordering::Relaxed) {
        thread::sleep(WATCHER_POLL_INTERVAL);
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let current = read_group(&path);
        if current != previous {
            if sender.send(()).is_err() {
                break;
            }
            previous = current;
        }
    }
}

fn read_group(path: &PathBuf) -> BTreeMap<String, String> {
    let Ok(contents) = fs::read_to_string(path) else {
        return BTreeMap::new();
    };
    let mut in_group = false;
    let mut entries = BTreeMap::new();
    for line in contents.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some(group) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            in_group = group == QUICKSETTINGS_CONFIG_GROUP;
            continue;
        }
        if in_group {
            if let Some((key, value)) = line.split_once('=') {
                entries.insert(key.trim().to_string(), value.trim().to_string());
            }
        }
    }
    entries
}

fn read_entry(path: &PathBuf, key: &str) -> Option<String> {
    read_group(path).remove(key)
}

fn write_config_entry(path: &PathBuf, key: &str, value: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let contents = fs::read_to_string(path).unwrap_or_default();
    let mut lines: Vec<String> = contents.lines().map(str::to_string).collect();
    let mut section_start = None;
    let mut section_end = lines.len();

    for (index, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if let Some(group) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            if section_start.is_some() {
                section_end = index;
                break;
            }
            if group == QUICKSETTINGS_CONFIG_GROUP {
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
        lines.push(format!("[{QUICKSETTINGS_CONFIG_GROUP}]"));
        lines.push(entry);
    }

    let mut output = lines.join("\n");
    output.push('\n');
    fs::write(path, output)
}

fn encode_list(values: &[String]) -> String {
    let mut encoded = String::new();
    for value in values {
        for character in value.chars() {
            if character == '\\' || character == ';' {
                encoded.push('\\');
            }
            encoded.push(character);
        }
        encoded.push(';');
    }
    encoded
}

fn decode_list(value: &str) -> Vec<String> {
    let mut result = Vec::new();
    let mut item = String::new();
    let mut escaped = false;
    for character in value.chars() {
        if escaped {
            item.push(character);
            escaped = false;
        } else if character == '\\' {
            escaped = true;
        } else if character == ';' {
            result.push(std::mem::take(&mut item));
        } else {
            item.push(character);
        }
    }
    if escaped {
        item.push('\\');
    }
    if !item.is_empty() {
        result.push(item);
    }
    result
}

fn config_file_paths() -> Vec<PathBuf> {
    let mut directories = Vec::new();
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
            directories.extend(env::split_paths(&paths).filter(|path| path.is_absolute()))
        }
        None => directories.push(PathBuf::from("/etc/xdg")),
    }
    if let Some(home) = env::var_os("HOME") {
        directories.push(PathBuf::from(home).join(".config").join("plasma-mobile"));
    }
    directories
        .into_iter()
        .map(|directory| directory.join(CONFIG_FILE))
        .collect()
}
