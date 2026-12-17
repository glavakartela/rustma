// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2023 Méven Car <meven@kde.org>
// SPDX-FileCopyrightText: 2023 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Rust port of `components/wallpaperimageplugin/wallpaperplugin.cpp`.
//!
//! The original object is a QML singleton. This module preserves its settings,
//! plugin discovery, signal notifications and Plasma D-Bus operations without
//! introducing Qt/QML. Callback registrations stand in for Qt signals.
//!
//! NOTE(port): Qt's `QApplication::screens()` is not exposed by this crate's
//! Slint integration. The screen count therefore defaults to one and can be
//! supplied by the host through `set_screen_count` before setting/saving a
//! wallpaper. Package metadata/config files are read from standard XDG data
//! locations; no KPackage or KConfig runtime is required.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;
use std::time::Duration;

use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{OwnedValue, Value};

const PLASMASHELL_SERVICE: &str = "org.kde.plasmashell";
const PLASMASHELL_PATH: &str = "/PlasmaShell";
const PLASMASHELL_INTERFACE: &str = "org.kde.PlasmaShell";
const HOMESCREEN_CONFIG_FILE: &str = "plasma-org.kde.plasma.mobileshell-appletsrc";
const LOCKSCREEN_CONFIG_FILE: &str = "kscreenlockerrc";
const WALLPAPER_PACKAGE_TYPE: &str = "Plasma/Wallpaper";
const WALLPAPER_PACKAGE_SUBDIR: &str = "plasma/wallpapers";
const IMAGE_PLUGIN: &str = "org.kde.image";
const WATCH_INTERVAL: Duration = Duration::from_millis(500);

/// One category in the source `PlasmaQuick::ConfigModel`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WallpaperPluginEntry {
    pub icon: String,
    pub name: String,
    pub source: String,
    pub plugin_name: String,
}

/// Port of the source `WallpaperConfigModel`.
#[derive(Default)]
pub struct WallpaperConfigModel {
    entries: Vec<WallpaperPluginEntry>,
}

impl WallpaperConfigModel {
    pub fn new() -> Self {
        let mut model = Self::default();
        model.repopulate();
        model
    }

    /// Rebuilds the model from installed Plasma wallpaper packages.
    pub fn repopulate(&mut self) {
        self.entries.clear();
        for package_dir in wallpaper_package_dirs() {
            let metadata_path = package_dir.join("metadata.json");
            let Ok(metadata) = fs::read_to_string(&metadata_path) else {
                continue;
            };
            let plugin = json_object(&metadata, "KPlugin").unwrap_or_else(|| metadata.clone());
            let plugin_name = json_string(&plugin, "Id").unwrap_or_default();
            if plugin_name.is_empty() {
                continue;
            }
            let name = json_string(&plugin, "Name").unwrap_or_else(|| plugin_name.clone());
            let icon = json_string(&plugin, "Icon").unwrap_or_default();
            let config_path = package_dir.join("contents/ui/config.qml");
            let source = if config_path.exists() {
                file_url(&config_path)
            } else {
                String::new()
            };
            self.entries.push(WallpaperPluginEntry {
                icon,
                name,
                source,
                plugin_name,
            });
        }
        self.entries
            .sort_by(|a, b| a.plugin_name.cmp(&b.plugin_name));
    }

    pub fn count(&self) -> usize {
        self.entries.len()
    }

    pub fn entries(&self) -> &[WallpaperPluginEntry] {
        &self.entries
    }

    pub fn entry(&self, index: usize) -> Option<&WallpaperPluginEntry> {
        self.entries.get(index)
    }
}

enum WallpaperEvent {
    WallpaperChanged,
    LockscreenConfigChanged,
}

/// Port of the QML-singleton `WallpaperPlugin`.
pub struct WallpaperPlugin {
    homescreen_wallpaper_plugin: String,
    lockscreen_wallpaper_plugin: String,
    homescreen_wallpaper_path: String,
    lockscreen_wallpaper_path: String,
    homescreen_config: BTreeMap<String, String>,
    lockscreen_config: BTreeMap<String, String>,
    homescreen_config_file: PathBuf,
    lockscreen_config_file: PathBuf,
    wallpaper_plugin_model: Option<WallpaperConfigModel>,
    connection: Option<Connection>,
    events: Receiver<WallpaperEvent>,
    sender: Sender<WallpaperEvent>,
    screen_count: usize,
    homescreen_wallpaper_path_changed: Vec<Box<dyn FnMut()>>,
    lockscreen_wallpaper_path_changed: Vec<Box<dyn FnMut()>>,
    homescreen_configuration_changed: Vec<Box<dyn FnMut()>>,
    lockscreen_configuration_changed: Vec<Box<dyn FnMut()>>,
    current_wallpaper_plugin_changed: Vec<Box<dyn FnMut()>>,
    homescreen_wallpaper_plugin_changed: Vec<Box<dyn FnMut()>>,
    lockscreen_wallpaper_plugin_changed: Vec<Box<dyn FnMut()>>,
}

impl WallpaperPlugin {
    pub fn new() -> Self {
        let (sender, events) = mpsc::channel();
        let homescreen_config_file = config_file_paths(HOMESCREEN_CONFIG_FILE)
            .into_iter()
            .next()
            .unwrap_or_else(|| PathBuf::from(HOMESCREEN_CONFIG_FILE));
        let lockscreen_config_file = config_file_paths(LOCKSCREEN_CONFIG_FILE)
            .into_iter()
            .next()
            .unwrap_or_else(|| PathBuf::from(LOCKSCREEN_CONFIG_FILE));
        let mut plugin = Self {
            homescreen_wallpaper_plugin: String::new(),
            lockscreen_wallpaper_plugin: String::new(),
            homescreen_wallpaper_path: String::new(),
            lockscreen_wallpaper_path: String::new(),
            homescreen_config: BTreeMap::new(),
            lockscreen_config: BTreeMap::new(),
            homescreen_config_file,
            lockscreen_config_file,
            wallpaper_plugin_model: None,
            connection: None,
            events,
            sender,
            screen_count: 1,
            homescreen_wallpaper_path_changed: Vec::new(),
            lockscreen_wallpaper_path_changed: Vec::new(),
            homescreen_configuration_changed: Vec::new(),
            lockscreen_configuration_changed: Vec::new(),
            current_wallpaper_plugin_changed: Vec::new(),
            homescreen_wallpaper_plugin_changed: Vec::new(),
            lockscreen_wallpaper_plugin_changed: Vec::new(),
        };
        plugin.start_watchers();
        plugin.load_lockscreen_settings();
        plugin.load_homescreen_settings();
        plugin
    }

    pub fn wallpaper_plugin_model(&mut self) -> &WallpaperConfigModel {
        self.wallpaper_plugin_model
            .get_or_insert_with(WallpaperConfigModel::new)
    }

    pub fn homescreen_configuration(&self) -> &BTreeMap<String, String> {
        &self.homescreen_config
    }

    pub fn lockscreen_configuration(&self) -> &BTreeMap<String, String> {
        &self.lockscreen_config
    }

    pub fn homescreen_wallpaper_plugin(&self) -> &str {
        &self.homescreen_wallpaper_plugin
    }

    pub fn homescreen_wallpaper_plugin_source(&mut self) -> String {
        self.plugin_source(&self.homescreen_wallpaper_plugin.clone())
    }

    pub fn set_homescreen_wallpaper_plugin(&mut self, wallpaper_plugin: impl Into<String>) {
        let wallpaper_plugin = wallpaper_plugin.into();
        let containments = read_config(&self.homescreen_config_file);
        let Some(containment) =
            containments.first_nonempty_child_group(&["Containments"], "activityId")
        else {
            self.emit_homescreen_wallpaper_plugin_changed();
            return;
        };
        self.homescreen_config = self
            .load_configuration(
                &containment,
                &wallpaper_plugin,
                true,
                &self.homescreen_config_file,
            )
            .unwrap_or_default();
        self.homescreen_wallpaper_plugin = wallpaper_plugin;
        // The C++ source intentionally leaves saveHomescreenSettings() commented out.
        self.emit_homescreen_wallpaper_plugin_changed();
    }

    pub fn lockscreen_wallpaper_plugin(&self) -> &str {
        &self.lockscreen_wallpaper_plugin
    }

    pub fn lockscreen_wallpaper_plugin_source(&mut self) -> String {
        self.plugin_source(&self.lockscreen_wallpaper_plugin.clone())
    }

    pub fn set_lockscreen_wallpaper_plugin(&mut self, wallpaper_plugin: impl Into<String>) {
        let wallpaper_plugin = wallpaper_plugin.into();
        let group = vec![
            "Greeter".to_string(),
            "Wallpaper".to_string(),
            wallpaper_plugin.clone(),
        ];
        self.lockscreen_config = self
            .load_configuration(
                &group,
                &wallpaper_plugin,
                true,
                &self.lockscreen_config_file,
            )
            .unwrap_or_default();
        self.lockscreen_wallpaper_plugin = wallpaper_plugin;
        self.save_lockscreen_settings();
        self.emit_lockscreen_wallpaper_plugin_changed();
    }

    /// Supplies the number of screens reported by the host UI/display integration.
    pub fn set_screen_count(&mut self, screen_count: usize) {
        self.screen_count = screen_count;
    }

    /// Selects the image plugin for the homescreen and applies its image on each screen.
    pub fn set_homescreen_wallpaper(&mut self, path: impl Into<String>) {
        let path = path.into();
        let Some(connection) = self.session_bus() else {
            return;
        };
        let image_value = match OwnedValue::try_from(Value::new(path)) {
            Ok(value) => value,
            Err(error) => {
                eprintln!("Failed to encode wallpaper image path: {error}");
                return;
            }
        };
        let params = BTreeMap::from([("Image".to_string(), image_value)]);
        for screen in 0..self.screen_count {
            let Some(params) = clone_params(&params) else {
                eprintln!("Failed to clone wallpaper parameters");
                return;
            };
            let call = connection.call_method(
                Some(PLASMASHELL_SERVICE),
                PLASMASHELL_PATH,
                Some(PLASMASHELL_INTERFACE),
                "setWallpaper",
                &(IMAGE_PLUGIN, params, screen as u32),
            );
            if let Err(error) = call {
                eprintln!("Failed to set wallpaper for screen {screen}: {error}");
            }
        }
    }

    pub fn set_lockscreen_wallpaper(&mut self, path: impl Into<String>) {
        let mut config = read_config(&self.lockscreen_config_file);
        config.write_entry(
            &["Greeter", "Wallpaper", IMAGE_PLUGIN, "General"],
            "Image",
            &path.into(),
        );
        config.write_entry(&["Greeter"], "WallpaperPlugin", IMAGE_PLUGIN);
        if let Err(error) = config.sync(&self.lockscreen_config_file) {
            eprintln!(
                "Unable to write {}: {error}",
                self.lockscreen_config_file.display()
            );
        }
    }

    pub fn homescreen_wallpaper_path(&self) -> &str {
        &self.homescreen_wallpaper_path
    }

    pub fn lockscreen_wallpaper_path(&self) -> &str {
        &self.lockscreen_wallpaper_path
    }

    /// Retrieves homescreen wallpaper state from Plasma (`wallpaper(0)`).
    pub fn load_homescreen_settings(&mut self) {
        let Some(connection) = self.session_bus() else {
            return;
        };
        let reply = connection.call_method(
            Some(PLASMASHELL_SERVICE),
            PLASMASHELL_PATH,
            Some(PLASMASHELL_INTERFACE),
            "wallpaper",
            &(0u32,),
        );
        let message = match reply {
            Ok(message) => message,
            Err(error) => {
                eprintln!("unable to load homescreen wallpaper settings: {error}");
                return;
            }
        };
        let body = message.body();
        let values = match body.deserialize::<BTreeMap<String, Value<'_>>>() {
            Ok(values) => values,
            Err(error) => {
                eprintln!("unable to load homescreen wallpaper settings: {error}");
                return;
            }
        };
        self.homescreen_wallpaper_path.clear();
        let Some(plugin) = values.get("wallpaperPlugin").and_then(value_to_string) else {
            eprintln!("wallpaperPlugin not found in response from org.kde.PlasmaShell wallpaper(), could not retrieve wallpaper");
            self.emit_homescreen_wallpaper_path_changed();
            return;
        };
        self.homescreen_config = values
            .iter()
            .filter(|(key, _)| key.as_str() != "wallpaperPlugin")
            .map(|(key, value)| (key.clone(), value_to_string(value).unwrap_or_default()))
            .collect();
        self.homescreen_wallpaper_plugin = plugin;
        if self.homescreen_wallpaper_plugin == IMAGE_PLUGIN {
            self.homescreen_wallpaper_path = self
                .homescreen_config
                .get("Image")
                .cloned()
                .unwrap_or_default();
        }
        self.emit_homescreen_configuration_changed();
        self.emit_homescreen_wallpaper_plugin_changed();
        self.emit_homescreen_wallpaper_path_changed();
    }

    pub fn load_lockscreen_settings(&mut self) {
        let config = read_config(&self.lockscreen_config_file);
        self.lockscreen_wallpaper_plugin = config
            .read_entry(&["Greeter"], "WallpaperPlugin")
            .unwrap_or_default();
        self.lockscreen_wallpaper_path.clear();
        let group = vec![
            "Greeter".to_string(),
            "Wallpaper".to_string(),
            self.lockscreen_wallpaper_plugin.clone(),
        ];
        self.lockscreen_config = self
            .load_configuration(
                &group,
                &self.lockscreen_wallpaper_plugin.clone(),
                true,
                &self.lockscreen_config_file,
            )
            .unwrap_or_default();
        if self.lockscreen_wallpaper_plugin == IMAGE_PLUGIN {
            self.lockscreen_wallpaper_path = config
                .read_entry(&["Greeter", "Wallpaper", IMAGE_PLUGIN, "General"], "Image")
                .unwrap_or_default();
        }
        self.emit_lockscreen_wallpaper_plugin_changed();
        self.emit_lockscreen_configuration_changed();
        self.emit_lockscreen_wallpaper_path_changed();
    }

    /// Persists the current homescreen config via Plasma on every screen.
    pub fn save_homescreen_settings(&mut self) {
        let Some(connection) = self.session_bus() else {
            eprintln!("Failed to connect to wallpaper dbus: session bus unavailable");
            return;
        };
        let mut params = BTreeMap::<String, OwnedValue>::new();
        for (key, value) in &self.homescreen_config {
            match OwnedValue::try_from(Value::new(value.clone())) {
                Ok(value) => {
                    params.insert(key.clone(), value);
                }
                Err(error) => {
                    eprintln!("Failed to encode wallpaper setting {key}: {error}");
                    return;
                }
            }
        }
        if self.homescreen_wallpaper_plugin == IMAGE_PLUGIN {
            params.remove("PreviewImage");
        }
        for screen in 0..self.screen_count {
            let Some(screen_params) = clone_params(&params) else {
                eprintln!("Failed to clone wallpaper parameters");
                return;
            };
            if let Err(error) = connection.call_method(
                Some(PLASMASHELL_SERVICE),
                PLASMASHELL_PATH,
                Some(PLASMASHELL_INTERFACE),
                "setWallpaper",
                &(
                    self.homescreen_wallpaper_plugin.as_str(),
                    screen_params,
                    screen as u32,
                ),
            ) {
                eprintln!("Failed to set wallpaper: {error}");
            }
        }
    }

    pub fn save_lockscreen_settings(&mut self) {
        let mut config = read_config(&self.lockscreen_config_file);
        let group = [
            "Greeter",
            "Wallpaper",
            self.lockscreen_wallpaper_plugin.as_str(),
            "General",
        ];
        for (key, value) in &self.lockscreen_config {
            config.write_entry(&group, key, value);
        }
        config.write_entry(
            &["Greeter"],
            "WallpaperPlugin",
            &self.lockscreen_wallpaper_plugin,
        );
        if let Err(error) = config.sync(&self.lockscreen_config_file) {
            eprintln!(
                "Unable to write {}: {error}",
                self.lockscreen_config_file.display()
            );
        }
    }

    pub fn on_homescreen_wallpaper_path_changed<F: FnMut() + 'static>(&mut self, handler: F) {
        self.homescreen_wallpaper_path_changed
            .push(Box::new(handler));
    }
    pub fn on_lockscreen_wallpaper_path_changed<F: FnMut() + 'static>(&mut self, handler: F) {
        self.lockscreen_wallpaper_path_changed
            .push(Box::new(handler));
    }
    pub fn on_homescreen_configuration_changed<F: FnMut() + 'static>(&mut self, handler: F) {
        self.homescreen_configuration_changed
            .push(Box::new(handler));
    }
    pub fn on_lockscreen_configuration_changed<F: FnMut() + 'static>(&mut self, handler: F) {
        self.lockscreen_configuration_changed
            .push(Box::new(handler));
    }
    pub fn on_current_wallpaper_plugin_changed<F: FnMut() + 'static>(&mut self, handler: F) {
        self.current_wallpaper_plugin_changed
            .push(Box::new(handler));
    }
    pub fn on_homescreen_wallpaper_plugin_changed<F: FnMut() + 'static>(&mut self, handler: F) {
        self.homescreen_wallpaper_plugin_changed
            .push(Box::new(handler));
    }
    pub fn on_lockscreen_wallpaper_plugin_changed<F: FnMut() + 'static>(&mut self, handler: F) {
        self.lockscreen_wallpaper_plugin_changed
            .push(Box::new(handler));
    }

    /// Dispatches wallpaper D-Bus and lockscreen-config watcher events.
    pub fn process_pending_events(&mut self) {
        loop {
            match self.events.try_recv() {
                Ok(WallpaperEvent::WallpaperChanged) => self.load_homescreen_settings(),
                Ok(WallpaperEvent::LockscreenConfigChanged) => self.load_lockscreen_settings(),
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            }
        }
    }

    fn plugin_source(&mut self, plugin_name: &str) -> String {
        if plugin_name.is_empty() {
            return String::new();
        }
        self.wallpaper_plugin_model()
            .entries()
            .iter()
            .find(|entry| entry.plugin_name == plugin_name)
            .map(|entry| entry.source.clone())
            .unwrap_or_default()
    }

    fn load_configuration(
        &self,
        group: &[String],
        wallpaper_plugin: &str,
        load_defaults: bool,
        config_file: &Path,
    ) -> Option<BTreeMap<String, String>> {
        let package = wallpaper_package_dirs().into_iter().find(|directory| {
            let metadata = fs::read_to_string(directory.join("metadata.json")).unwrap_or_default();
            let plugin = json_object(&metadata, "KPlugin").unwrap_or(metadata);
            json_string(&plugin, "Id").as_deref() == Some(wallpaper_plugin)
        });
        let Some(package) = package else {
            eprintln!("Could not find wallpaper plugin {wallpaper_plugin}");
            return None;
        };
        let xml_path = package.join("contents/config/main.xml");
        let xml = fs::read_to_string(xml_path).unwrap_or_default();
        let mut settings = BTreeMap::new();
        if load_defaults {
            settings.extend(xml_defaults(&xml));
        }
        let config = read_config(config_file);
        for (key, value) in config.entries(group) {
            settings.insert(key, value);
        }
        let mut general_group = group.to_vec();
        general_group.push("General".to_string());
        for (key, value) in config.entries(&general_group) {
            settings.insert(key, value);
        }
        Some(settings)
    }

    fn session_bus(&mut self) -> Option<Connection> {
        if self.connection.is_none() {
            match Connection::session() {
                Ok(connection) => self.connection = Some(connection),
                Err(error) => {
                    eprintln!("Failed to connect to the session bus: {error}");
                    return None;
                }
            }
        }
        self.connection.clone()
    }

    fn start_watchers(&self) {
        match Connection::session() {
            Ok(connection) => {
                spawn_wallpaper_signal_watcher(connection, self.sender.clone());
            }
            Err(error) => eprintln!("Failed to connect to the session bus: {error}"),
        }
        let path = self.lockscreen_config_file.clone();
        let sender = self.sender.clone();
        thread::spawn(move || {
            let mut previous = fs::read(&path).unwrap_or_default();
            loop {
                thread::sleep(WATCH_INTERVAL);
                let current = fs::read(&path).unwrap_or_default();
                if current != previous {
                    previous = current;
                    if sender
                        .send(WallpaperEvent::LockscreenConfigChanged)
                        .is_err()
                    {
                        break;
                    }
                }
            }
        });
    }

    fn emit_homescreen_wallpaper_path_changed(&mut self) {
        for handler in &mut self.homescreen_wallpaper_path_changed {
            handler();
        }
    }
    fn emit_lockscreen_wallpaper_path_changed(&mut self) {
        for handler in &mut self.lockscreen_wallpaper_path_changed {
            handler();
        }
    }
    fn emit_homescreen_configuration_changed(&mut self) {
        for handler in &mut self.homescreen_configuration_changed {
            handler();
        }
    }
    fn emit_lockscreen_configuration_changed(&mut self) {
        for handler in &mut self.lockscreen_configuration_changed {
            handler();
        }
    }
    fn emit_homescreen_wallpaper_plugin_changed(&mut self) {
        for handler in &mut self.homescreen_wallpaper_plugin_changed {
            handler();
        }
        for handler in &mut self.current_wallpaper_plugin_changed {
            handler();
        }
    }
    fn emit_lockscreen_wallpaper_plugin_changed(&mut self) {
        for handler in &mut self.lockscreen_wallpaper_plugin_changed {
            handler();
        }
    }
}

impl Default for WallpaperPlugin {
    fn default() -> Self {
        Self::new()
    }
}

fn spawn_wallpaper_signal_watcher(connection: Connection, sender: Sender<WallpaperEvent>) {
    thread::spawn(move || loop {
        let proxy = match Proxy::new_owned(
            connection.clone(),
            PLASMASHELL_SERVICE,
            PLASMASHELL_PATH,
            PLASMASHELL_INTERFACE,
        ) {
            Ok(proxy) => proxy,
            Err(_) => {
                thread::sleep(WATCH_INTERVAL);
                continue;
            }
        };
        let mut signals = match proxy.receive_signal("wallpaperChanged") {
            Ok(signals) => signals,
            Err(_) => {
                thread::sleep(WATCH_INTERVAL);
                continue;
            }
        };
        while signals.next().is_some() {
            if sender.send(WallpaperEvent::WallpaperChanged).is_err() {
                return;
            }
        }
        thread::sleep(WATCH_INTERVAL);
    });
}

/// `OwnedValue` deliberately does not implement `Clone`; D-Bus values that
/// contain file descriptors must be duplicated fallibly.
fn clone_params(params: &BTreeMap<String, OwnedValue>) -> Option<BTreeMap<String, OwnedValue>> {
    params
        .iter()
        .map(|(key, value)| value.try_clone().ok().map(|value| (key.clone(), value)))
        .collect()
}

fn value_to_string(value: &Value<'_>) -> Option<String> {
    if let Ok(value) = value.downcast_ref::<&str>() {
        return Some(value.to_string());
    }
    if let Ok(value) = value.downcast_ref::<String>() {
        return Some(value.clone());
    }
    if let Ok(value) = value.downcast_ref::<bool>() {
        return Some(value.to_string());
    }
    if let Ok(value) = value.downcast_ref::<i32>() {
        return Some(value.to_string());
    }
    if let Ok(value) = value.downcast_ref::<u32>() {
        return Some(value.to_string());
    }
    if let Ok(value) = value.downcast_ref::<i64>() {
        return Some(value.to_string());
    }
    if let Ok(value) = value.downcast_ref::<f64>() {
        return Some(value.to_string());
    }
    None
}

#[derive(Default)]
struct ConfigFile {
    entries: BTreeMap<Vec<String>, BTreeMap<String, String>>,
    lines: Vec<String>,
}

impl ConfigFile {
    fn read_entry(&self, group: &[&str], key: &str) -> Option<String> {
        self.entries
            .get(
                &group
                    .iter()
                    .map(|part| (*part).to_string())
                    .collect::<Vec<_>>(),
            )?
            .get(key)
            .cloned()
    }

    fn entries(&self, group: &[String]) -> Vec<(String, String)> {
        self.entries
            .get(group)
            .map(|entries| {
                entries
                    .iter()
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn first_nonempty_child_group(&self, parent: &[&str], key: &str) -> Option<Vec<String>> {
        let parent = parent
            .iter()
            .map(|part| (*part).to_string())
            .collect::<Vec<_>>();
        self.entries
            .iter()
            .filter(|(group, _)| group.len() == parent.len() + 1 && group.starts_with(&parent))
            .find(|(_, entries)| entries.get(key).is_some_and(|value| !value.is_empty()))
            .map(|(group, _)| group.clone())
    }

    fn write_entry(&mut self, group: &[&str], key: &str, value: &str) {
        let group = group
            .iter()
            .map(|part| (*part).to_string())
            .collect::<Vec<_>>();
        self.entries
            .entry(group.clone())
            .or_default()
            .insert(key.to_string(), value.to_string());
        let header = config_group_header(&group);
        let section_start = self.lines.iter().position(|line| line.trim() == header);
        if let Some(start) = section_start {
            let end = self
                .lines
                .iter()
                .enumerate()
                .skip(start + 1)
                .find(|(_, line)| is_group_header(line))
                .map(|(index, _)| index)
                .unwrap_or(self.lines.len());
            if let Some(index) = (start + 1..end).find(|index| {
                self.lines[*index]
                    .split_once('=')
                    .is_some_and(|(existing, _)| existing.trim() == key)
            }) {
                self.lines[index] = format!("{key}={value}");
            } else {
                self.lines.insert(end, format!("{key}={value}"));
            }
        } else {
            if self.lines.last().is_some_and(|line| !line.is_empty()) {
                self.lines.push(String::new());
            }
            self.lines.push(header);
            self.lines.push(format!("{key}={value}"));
        }
    }

    fn sync(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut output = self.lines.join("\n");
        output.push('\n');
        fs::write(path, output)
    }
}

fn read_config(path: &Path) -> ConfigFile {
    let contents = fs::read_to_string(path).unwrap_or_default();
    let mut config = ConfigFile {
        lines: contents.lines().map(str::to_string).collect(),
        ..ConfigFile::default()
    };
    let mut group = Vec::new();
    for line in &config.lines {
        let trimmed = line.trim();
        if is_group_header(trimmed) {
            group = parse_group_header(trimmed);
        } else if !trimmed.is_empty() && !trimmed.starts_with('#') && !trimmed.starts_with(';') {
            if let Some((key, value)) = trimmed.split_once('=') {
                config
                    .entries
                    .entry(group.clone())
                    .or_default()
                    .insert(key.trim().to_string(), unescape_config(value.trim()));
            }
        }
    }
    config
}

fn config_file_paths(file_name: &str) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    match env::var_os("XDG_CONFIG_HOME").map(PathBuf::from) {
        Some(path) if path.is_absolute() => dirs.push(path),
        _ => {
            if let Some(home) = env::var_os("HOME") {
                dirs.push(PathBuf::from(home).join(".config"));
            }
        }
    }
    match env::var_os("XDG_CONFIG_DIRS") {
        Some(paths) => dirs.extend(env::split_paths(&paths).filter(|path| path.is_absolute())),
        None => dirs.push(PathBuf::from("/etc/xdg")),
    }
    if let Some(home) = env::var_os("HOME") {
        dirs.push(PathBuf::from(home).join(".config/plasma-mobile"));
    }
    dirs.into_iter().map(|dir| dir.join(file_name)).collect()
}

fn wallpaper_package_dirs() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(home) = env::var_os("XDG_DATA_HOME").map(PathBuf::from) {
        if home.is_absolute() {
            roots.push(home);
        }
    } else if let Some(home) = env::var_os("HOME") {
        roots.push(PathBuf::from(home).join(".local/share"));
    }
    match env::var_os("XDG_DATA_DIRS") {
        Some(paths) => roots.extend(env::split_paths(&paths).filter(|path| path.is_absolute())),
        None => roots.extend([
            PathBuf::from("/usr/local/share"),
            PathBuf::from("/usr/share"),
        ]),
    }
    let mut packages = Vec::new();
    for root in roots {
        let directory = root.join(WALLPAPER_PACKAGE_SUBDIR);
        let Ok(entries) = fs::read_dir(directory) else {
            continue;
        };
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                packages.push(entry.path());
            }
        }
    }
    packages
}

fn file_url(path: &Path) -> String {
    let path = path.to_string_lossy();
    format!("file://{}", path.replace(' ', "%20"))
}

fn json_object(text: &str, key: &str) -> Option<String> {
    let key_position = text.find(&format!("\"{key}\""))?;
    let open = text[key_position..].find('{')? + key_position;
    let mut depth = 0usize;
    let mut quoted = false;
    let mut escaped = false;
    for (offset, character) in text[open..].char_indices() {
        if quoted {
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == '"' {
                quoted = false;
            }
            continue;
        }
        match character {
            '"' => quoted = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(text[open..open + offset + 1].to_string());
                }
            }
            _ => {}
        }
    }
    None
}

fn json_string(text: &str, key: &str) -> Option<String> {
    let key_position = text.find(&format!("\"{key}\""))?;
    let rest = text[key_position + key.len() + 2..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let mut output = String::new();
    let mut escaped = false;
    for character in rest.chars() {
        if escaped {
            output.push(match character {
                'n' => '\n',
                'r' => '\r',
                't' => '\t',
                other => other,
            });
            escaped = false;
        } else if character == '\\' {
            escaped = true;
        } else if character == '"' {
            return Some(output);
        } else {
            output.push(character);
        }
    }
    None
}

fn xml_defaults(xml: &str) -> BTreeMap<String, String> {
    let mut defaults = BTreeMap::new();
    let mut remaining = xml;
    while let Some(start) = remaining.find("<entry") {
        remaining = &remaining[start..];
        let Some(tag_end) = remaining.find('>') else {
            break;
        };
        let tag = &remaining[..=tag_end];
        let Some(name) = xml_attribute(tag, "name") else {
            remaining = &remaining[tag_end + 1..];
            continue;
        };
        let Some(end) = remaining.find("</entry>") else {
            break;
        };
        let body = &remaining[tag_end + 1..end];
        if let Some(default_start) = body.find("<default>") {
            let value_start = default_start + "<default>".len();
            if let Some(default_end) = body[value_start..].find("</default>") {
                defaults.insert(
                    name,
                    xml_unescape(body[value_start..value_start + default_end].trim()),
                );
            }
        }
        remaining = &remaining[end + "</entry>".len()..];
    }
    defaults
}

fn xml_attribute(tag: &str, name: &str) -> Option<String> {
    let needle = format!("{name}=\"");
    let start = tag.find(&needle)? + needle.len();
    let end = tag[start..].find('"')? + start;
    Some(tag[start..end].to_string())
}
fn xml_unescape(value: &str) -> String {
    value
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}
fn unescape_config(value: &str) -> String {
    let mut output = String::new();
    let mut chars = value.chars();
    while let Some(character) = chars.next() {
        if character == '\\' {
            if let Some(next) = chars.next() {
                output.push(next);
            }
        } else {
            output.push(character);
        }
    }
    output
}
fn config_group_header(group: &[String]) -> String {
    group.iter().map(|part| format!("[{part}]")).collect()
}
fn is_group_header(line: &str) -> bool {
    line.starts_with('[') && line.ends_with(']')
}
fn parse_group_header(line: &str) -> Vec<String> {
    line.split(']')
        .filter_map(|part| part.strip_prefix('['))
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_kconfig_nested_groups_and_writes_values() {
        let mut config = ConfigFile::default();
        config.write_entry(
            &["Greeter", "Wallpaper", "org.kde.image", "General"],
            "Image",
            "/tmp/a.png",
        );
        assert_eq!(
            config
                .entries
                .get(&vec![
                    "Greeter".into(),
                    "Wallpaper".into(),
                    "org.kde.image".into(),
                    "General".into()
                ])
                .unwrap()["Image"],
            "/tmp/a.png"
        );
    }

    #[test]
    fn reads_metadata_object_fields() {
        let text = r#"{"KPlugin":{"Id":"org.kde.image","Name":"Image"}}"#;
        let object = json_object(text, "KPlugin").unwrap();
        assert_eq!(json_string(&object, "Id").as_deref(), Some("org.kde.image"));
        assert_eq!(json_string(&object, "Name").as_deref(), Some("Image"));
    }
}
