// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2022 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Rust port of `components/shellsettingsplugin/mobileshellsettings.cpp`.
//!
//! Provides the `plasmamobilerc` settings and change callbacks used by the
//! mobile shell. The settings are read and written as KConfig-compatible INI.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};
use std::thread;

use crate::components_mobileshell_components_darkmodecontrol::{
    ConfigChangedEvent, ConfigWatcher, SharedConfig,
};
use zbus::blocking::{Connection, Proxy};

const CONFIG_FILE: &str = "plasmamobilerc";
const GENERAL_CONFIG_GROUP: &str = "General";
const LOCKSCREEN_CONFIG_GROUP: &str = "Lockscreen";
const QUICKSETTINGS_CONFIG_GROUP: &str = "QuickSettings";
const HAPTICS_CONFIG_GROUP: &str = "Haptics";

const PLASMASHELL_SERVICE: &str = "org.kde.plasmashell";
const PLASMASHELL_PATH: &str = "/PlasmaShell";
const PLASMASHELL_INTERFACE: &str = "org.kde.PlasmaShell";
const EVALUATE_SCRIPT: &str = "evaluateScript";

type ChangedHandler = Box<dyn FnMut() + Send + 'static>;

/// The action drawer mode used when swiping down from a screen corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum ActionDrawerMode {
    /// The drawer is pinned; a second swipe fully expands it.
    Pinned = 0,
    /// The drawer is fully expanded when pulled down.
    Expanded = 1,
}

impl ActionDrawerMode {
    fn from_config(value: i32, default: Self) -> Self {
        match value {
            0 => Self::Pinned,
            1 => Self::Expanded,
            _ => default,
        }
    }
}

/// The action assigned to a lock-screen shortcut button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum LockscreenButtonAction {
    /// Hide the button.
    None = 0,
    /// Toggle flashlight/torch.
    Flashlight = 1,
    /// Open the camera.
    Camera = 2,
    /// Open an app (not currently selectable or supported).
    OpenApp = 3,
}

impl LockscreenButtonAction {
    fn from_config(value: i32) -> Self {
        match value {
            1 => Self::Flashlight,
            2 => Self::Camera,
            3 => Self::OpenApp,
            _ => Self::None,
        }
    }
}

/// Property change callbacks corresponding to the original Qt signals.
#[derive(Default)]
struct SettingsCallbacks {
    vibrations_enabled_changed: Vec<ChangedHandler>,
    vibration_duration_changed: Vec<ChangedHandler>,
    navigation_panel_enabled_changed: Vec<ChangedHandler>,
    gesture_panel_enabled_changed: Vec<ChangedHandler>,
    always_show_keyboard_toggle_on_navigation_panel_changed: Vec<ChangedHandler>,
    keyboard_button_enabled_changed: Vec<ChangedHandler>,
    animations_enabled_changed: Vec<ChangedHandler>,
    date_in_status_bar_changed: Vec<ChangedHandler>,
    status_bar_scale_factor_changed: Vec<ChangedHandler>,
    show_battery_percentage_changed: Vec<ChangedHandler>,
    task_switcher_previews_enabled_changed: Vec<ChangedHandler>,
    action_drawer_top_left_mode_changed: Vec<ChangedHandler>,
    action_drawer_top_right_mode_changed: Vec<ChangedHandler>,
    quick_settings_columns_changed: Vec<ChangedHandler>,
    convergence_mode_enabled_changed: Vec<ChangedHandler>,
    auto_hide_panels_enabled_changed: Vec<ChangedHandler>,
    confirm_close_all_enabled_changed: Vec<ChangedHandler>,
    allow_logout_changed: Vec<ChangedHandler>,
    lockscreen_left_button_action_changed: Vec<ChangedHandler>,
    lockscreen_right_button_action_changed: Vec<ChangedHandler>,
}

/// Port of `MobileShellSettings` (`QML_SINGLETON`).
pub struct MobileShellSettings {
    config: SharedConfig,
    config_watcher: ConfigWatcher,
    callbacks: SettingsCallbacks,
}

impl MobileShellSettings {
    /// Opens the shared `plasmamobilerc` config and starts watching it.
    pub fn new() -> Self {
        let config = SharedConfig::open_config(CONFIG_FILE);
        let config_watcher = ConfigWatcher::create(&config);
        Self {
            config,
            config_watcher,
            callbacks: SettingsCallbacks::default(),
        }
    }

    /// The singleton settings object.
    pub fn instance() -> &'static Mutex<MobileShellSettings> {
        static INSTANCE: OnceLock<Mutex<MobileShellSettings>> = OnceLock::new();
        INSTANCE.get_or_init(|| Mutex::new(MobileShellSettings::new()))
    }

    /// Whether shell vibrations are enabled (default `true`).
    pub fn vibrations_enabled(&self) -> bool {
        self.read_bool(GENERAL_CONFIG_GROUP, "vibrationsEnabled", true)
    }

    /// Sets whether shell vibrations are enabled.
    pub fn set_vibrations_enabled(&mut self, enabled: bool) {
        self.write_entry(
            GENERAL_CONFIG_GROUP,
            "vibrationsEnabled",
            bool_value(enabled),
        );
    }

    /// Standard vibration duration in milliseconds (default `10`).
    pub fn vibration_duration(&self) -> i32 {
        self.read_i32(HAPTICS_CONFIG_GROUP, "duration", 10)
    }

    /// Sets the standard vibration duration in milliseconds.
    pub fn set_vibration_duration(&mut self, duration: i32) {
        self.write_entry(HAPTICS_CONFIG_GROUP, "duration", &duration.to_string());
    }

    /// Removes the user vibration duration, returning to the KConfig default.
    pub fn reset_vibration_duration(&mut self) {
        self.remove_entry(HAPTICS_CONFIG_GROUP, "duration");
    }

    /// Whether shell animations are enabled (default `true`).
    pub fn animations_enabled(&self) -> bool {
        self.read_bool(GENERAL_CONFIG_GROUP, "animationsEnabled", true)
    }

    /// Sets whether shell animations are enabled.
    pub fn set_animations_enabled(&mut self, enabled: bool) {
        self.write_entry(
            GENERAL_CONFIG_GROUP,
            "animationsEnabled",
            bool_value(enabled),
        );
    }

    /// Whether the date is shown in the status bar (default `false`).
    pub fn date_in_status_bar(&self) -> bool {
        self.read_bool(GENERAL_CONFIG_GROUP, "dateInStatusBar", false)
    }

    /// Sets whether the date is shown in the status bar.
    pub fn set_date_in_status_bar(&mut self, enabled: bool) {
        self.write_entry(GENERAL_CONFIG_GROUP, "dateInStatusBar", bool_value(enabled));
    }

    /// Status bar height scale factor (default `1.0`).
    pub fn status_bar_scale_factor(&self) -> f32 {
        self.read_f32(GENERAL_CONFIG_GROUP, "statusBarScaleFactor", 1.0)
    }

    /// Sets the status bar height scale factor.
    pub fn set_status_bar_scale_factor(&mut self, scale_factor: f32) {
        self.write_entry(
            GENERAL_CONFIG_GROUP,
            "statusBarScaleFactor",
            &scale_factor.to_string(),
        );
    }

    /// Whether the battery percentage is shown (default `true`).
    pub fn show_battery_percentage(&self) -> bool {
        self.read_bool(GENERAL_CONFIG_GROUP, "showBatteryPercentage", true)
    }

    /// Sets whether the battery percentage is shown.
    pub fn set_show_battery_percentage(&mut self, enabled: bool) {
        self.write_entry(
            GENERAL_CONFIG_GROUP,
            "showBatteryPercentage",
            bool_value(enabled),
        );
    }

    /// Whether the navigation panel is enabled (default `true`).
    pub fn navigation_panel_enabled(&self) -> bool {
        self.read_bool(GENERAL_CONFIG_GROUP, "navigationPanelEnabled", true)
    }

    /// Sets the navigation panel state and updates the Plasma panel layout.
    pub fn set_navigation_panel_enabled(&mut self, enabled: bool) {
        self.write_entry(
            GENERAL_CONFIG_GROUP,
            "navigationPanelEnabled",
            bool_value(enabled),
        );
        self.update_navigation_bars_in_plasma();
    }

    /// Whether the gesture panel is enabled (default `true`).
    pub fn gesture_panel_enabled(&self) -> bool {
        self.read_bool(GENERAL_CONFIG_GROUP, "gesturePanelEnabled", true)
    }

    /// Sets the gesture panel state and updates the Plasma panel layout.
    pub fn set_gesture_panel_enabled(&mut self, enabled: bool) {
        self.write_entry(
            GENERAL_CONFIG_GROUP,
            "gesturePanelEnabled",
            bool_value(enabled),
        );
        self.update_navigation_bars_in_plasma();
    }

    /// Whether the keyboard toggle is always shown on the navigation panel
    /// (default `false`).
    pub fn always_show_keyboard_toggle_on_navigation_panel(&self) -> bool {
        self.read_bool(
            GENERAL_CONFIG_GROUP,
            "alwaysShowKeyboardToggleOnNavigationPanel",
            false,
        )
    }

    /// Sets whether the keyboard toggle is always shown on the navigation panel.
    pub fn set_always_show_keyboard_toggle_on_navigation_panel(&mut self, enabled: bool) {
        self.write_entry(
            GENERAL_CONFIG_GROUP,
            "alwaysShowKeyboardToggleOnNavigationPanel",
            bool_value(enabled),
        );
    }

    /// The action drawer mode for a swipe down from the top-left corner
    /// (default `Pinned`).
    pub fn action_drawer_top_left_mode(&self) -> ActionDrawerMode {
        ActionDrawerMode::from_config(
            self.read_i32(GENERAL_CONFIG_GROUP, "actionDrawerTopLeftMode", 0),
            ActionDrawerMode::Pinned,
        )
    }

    /// Sets the action drawer mode for the top-left corner.
    pub fn set_action_drawer_top_left_mode(&mut self, mode: ActionDrawerMode) {
        self.write_entry(
            GENERAL_CONFIG_GROUP,
            "actionDrawerTopLeftMode",
            &(mode as i32).to_string(),
        );
    }

    /// The action drawer mode for a swipe down from the top-right corner
    /// (default `Expanded`).
    pub fn action_drawer_top_right_mode(&self) -> ActionDrawerMode {
        ActionDrawerMode::from_config(
            self.read_i32(GENERAL_CONFIG_GROUP, "actionDrawerTopRightMode", 1),
            ActionDrawerMode::Expanded,
        )
    }

    /// Sets the action drawer mode for the top-right corner.
    pub fn set_action_drawer_top_right_mode(&mut self, mode: ActionDrawerMode) {
        self.write_entry(
            GENERAL_CONFIG_GROUP,
            "actionDrawerTopRightMode",
            &(mode as i32).to_string(),
        );
    }

    /// The number of columns in the QuickSettings drawer (default `3`).
    pub fn quick_settings_columns(&self) -> i32 {
        self.read_i32(QUICKSETTINGS_CONFIG_GROUP, "quickSettingsColumns", 3)
    }

    /// Sets the number of columns in the QuickSettings drawer.
    pub fn set_quick_settings_columns(&mut self, columns: i32) {
        self.write_entry(
            QUICKSETTINGS_CONFIG_GROUP,
            "quickSettingsColumns",
            &columns.to_string(),
        );
    }

    /// Whether convergence/docked mode is enabled (default `false`).
    pub fn convergence_mode_enabled(&self) -> bool {
        self.read_bool(GENERAL_CONFIG_GROUP, "convergenceModeEnabled", false)
    }

    /// Sets convergence mode and launches the original environment update command.
    pub fn set_convergence_mode_enabled(&mut self, enabled: bool) {
        self.write_entry(
            GENERAL_CONFIG_GROUP,
            "convergenceModeEnabled",
            bool_value(enabled),
        );

        if let Err(error) = Command::new("plasma-mobile-envmanager")
            .arg("--apply-settings")
            .spawn()
        {
            eprintln!("Could not execute plasma-mobile-envmanager --apply-settings: {error}");
        }
    }

    /// Whether Auto Hide Panels is enabled (default `false`).
    pub fn auto_hide_panels_enabled(&self) -> bool {
        self.read_bool(GENERAL_CONFIG_GROUP, "autoHidePanelsEnabled", false)
    }

    /// Sets Auto Hide Panels.
    pub fn set_auto_hide_panels_enabled(&mut self, enabled: bool) {
        self.write_entry(
            GENERAL_CONFIG_GROUP,
            "autoHidePanelsEnabled",
            bool_value(enabled),
        );
    }

    /// Whether Confirm Close All is enabled (default `false`).
    pub fn confirm_close_all_enabled(&self) -> bool {
        self.read_bool(GENERAL_CONFIG_GROUP, "confirmCloseAllEnabled", false)
    }

    /// Sets Confirm Close All.
    pub fn set_confirm_close_all_enabled(&mut self, enabled: bool) {
        self.write_entry(
            GENERAL_CONFIG_GROUP,
            "confirmCloseAllEnabled",
            bool_value(enabled),
        );
    }

    /// Whether the logout button is shown in the logout/shutdown dialog
    /// (default `true`).
    pub fn allow_logout(&self) -> bool {
        self.read_bool(GENERAL_CONFIG_GROUP, "allowLogout", true)
    }

    /// The action assigned to the left lock-screen shortcut (default `None`).
    pub fn lockscreen_left_button_action(&self) -> LockscreenButtonAction {
        LockscreenButtonAction::from_config(self.read_i32(
            LOCKSCREEN_CONFIG_GROUP,
            "lockscreenLeftButtonAction",
            0,
        ))
    }

    /// Sets the action assigned to the left lock-screen shortcut.
    pub fn set_lockscreen_left_button_action(&mut self, action: LockscreenButtonAction) {
        self.write_entry(
            LOCKSCREEN_CONFIG_GROUP,
            "lockscreenLeftButtonAction",
            &(action as i32).to_string(),
        );
    }

    /// The action assigned to the right lock-screen shortcut (default `None`).
    pub fn lockscreen_right_button_action(&self) -> LockscreenButtonAction {
        LockscreenButtonAction::from_config(self.read_i32(
            LOCKSCREEN_CONFIG_GROUP,
            "lockscreenRightButtonAction",
            0,
        ))
    }

    /// Sets the action assigned to the right lock-screen shortcut.
    pub fn set_lockscreen_right_button_action(&mut self, action: LockscreenButtonAction) {
        self.write_entry(
            LOCKSCREEN_CONFIG_GROUP,
            "lockscreenRightButtonAction",
            &(action as i32).to_string(),
        );
    }

    pub fn on_vibrations_enabled_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.callbacks
            .vibrations_enabled_changed
            .push(Box::new(handler));
    }

    pub fn on_vibration_duration_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.callbacks
            .vibration_duration_changed
            .push(Box::new(handler));
    }

    pub fn on_navigation_panel_enabled_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.callbacks
            .navigation_panel_enabled_changed
            .push(Box::new(handler));
    }

    pub fn on_gesture_panel_enabled_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.callbacks
            .gesture_panel_enabled_changed
            .push(Box::new(handler));
    }

    pub fn on_always_show_keyboard_toggle_on_navigation_panel_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.callbacks
            .always_show_keyboard_toggle_on_navigation_panel_changed
            .push(Box::new(handler));
    }

    pub fn on_keyboard_button_enabled_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.callbacks
            .keyboard_button_enabled_changed
            .push(Box::new(handler));
    }

    pub fn on_animations_enabled_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.callbacks
            .animations_enabled_changed
            .push(Box::new(handler));
    }

    pub fn on_date_in_status_bar_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.callbacks
            .date_in_status_bar_changed
            .push(Box::new(handler));
    }

    pub fn on_status_bar_scale_factor_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.callbacks
            .status_bar_scale_factor_changed
            .push(Box::new(handler));
    }

    pub fn on_show_battery_percentage_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.callbacks
            .show_battery_percentage_changed
            .push(Box::new(handler));
    }

    pub fn on_task_switcher_previews_enabled_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.callbacks
            .task_switcher_previews_enabled_changed
            .push(Box::new(handler));
    }

    pub fn on_action_drawer_top_left_mode_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.callbacks
            .action_drawer_top_left_mode_changed
            .push(Box::new(handler));
    }

    pub fn on_action_drawer_top_right_mode_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.callbacks
            .action_drawer_top_right_mode_changed
            .push(Box::new(handler));
    }

    pub fn on_quick_settings_columns_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.callbacks
            .quick_settings_columns_changed
            .push(Box::new(handler));
    }

    pub fn on_convergence_mode_enabled_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.callbacks
            .convergence_mode_enabled_changed
            .push(Box::new(handler));
    }

    pub fn on_auto_hide_panels_enabled_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.callbacks
            .auto_hide_panels_enabled_changed
            .push(Box::new(handler));
    }

    pub fn on_confirm_close_all_enabled_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.callbacks
            .confirm_close_all_enabled_changed
            .push(Box::new(handler));
    }

    pub fn on_allow_logout_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.callbacks.allow_logout_changed.push(Box::new(handler));
    }

    pub fn on_lockscreen_left_button_action_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.callbacks
            .lockscreen_left_button_action_changed
            .push(Box::new(handler));
    }

    pub fn on_lockscreen_right_button_action_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.callbacks
            .lockscreen_right_button_action_changed
            .push(Box::new(handler));
    }

    /// Dispatches config watcher notifications to the matching property callbacks.
    pub fn process_pending_events(&mut self) {
        let events = self.config_watcher.take_events();
        for event in events {
            self.config_changed(event);
        }
    }

    fn config_changed(&mut self, event: ConfigChangedEvent) {
        if event.group == GENERAL_CONFIG_GROUP {
            emit(&mut self.callbacks.vibrations_enabled_changed);
            emit(&mut self.callbacks.animations_enabled_changed);
            emit(&mut self.callbacks.date_in_status_bar_changed);
            emit(&mut self.callbacks.status_bar_scale_factor_changed);
            emit(&mut self.callbacks.show_battery_percentage_changed);
            emit(&mut self.callbacks.navigation_panel_enabled_changed);
            emit(&mut self.callbacks.gesture_panel_enabled_changed);
            emit(
                &mut self
                    .callbacks
                    .always_show_keyboard_toggle_on_navigation_panel_changed,
            );
            emit(&mut self.callbacks.keyboard_button_enabled_changed);
            emit(&mut self.callbacks.task_switcher_previews_enabled_changed);
            emit(&mut self.callbacks.action_drawer_top_left_mode_changed);
            emit(&mut self.callbacks.action_drawer_top_right_mode_changed);
            emit(&mut self.callbacks.convergence_mode_enabled_changed);
            emit(&mut self.callbacks.auto_hide_panels_enabled_changed);
            emit(&mut self.callbacks.confirm_close_all_enabled_changed);
            emit(&mut self.callbacks.allow_logout_changed);
        }
        if event.group == LOCKSCREEN_CONFIG_GROUP {
            emit(&mut self.callbacks.lockscreen_left_button_action_changed);
            emit(&mut self.callbacks.lockscreen_right_button_action_changed);
        }
        if event.group == HAPTICS_CONFIG_GROUP {
            emit(&mut self.callbacks.vibration_duration_changed);
        }
        if event.group == QUICKSETTINGS_CONFIG_GROUP {
            emit(&mut self.callbacks.quick_settings_columns_changed);
        }
    }

    fn read_bool(&self, group: &str, key: &str, default: bool) -> bool {
        self.config
            .read_entry(group, key)
            .map(|value| parse_bool(&value))
            .unwrap_or(default)
    }

    fn read_i32(&self, group: &str, key: &str, default: i32) -> i32 {
        self.config
            .read_entry(group, key)
            .and_then(|value| value.trim().parse::<i32>().ok())
            .unwrap_or(default)
    }

    fn read_f32(&self, group: &str, key: &str, default: f32) -> f32 {
        self.config
            .read_entry(group, key)
            .and_then(|value| value.trim().parse::<f32>().ok())
            .unwrap_or(default)
    }

    fn write_entry(&self, group: &str, key: &str, value: &str) {
        if let Err(error) =
            write_config_entry(&self.config.file_paths(), CONFIG_FILE, group, key, value)
        {
            eprintln!("Unable to write {CONFIG_FILE}: {error}");
        }
    }

    fn remove_entry(&self, group: &str, key: &str) {
        if let Err(error) = remove_config_entry(&self.config.file_paths(), CONFIG_FILE, group, key)
        {
            eprintln!("Unable to update {CONFIG_FILE}: {error}");
        }
    }

    fn update_navigation_bars_in_plasma(&self) {
        // NOTE(port): KRuntimePlatform has no non-Qt equivalent in the ported API.
        // This settings plugin belongs to Plasma Mobile, so keep the original
        // panel update request and its exact Plasma script without adding Qt.
        let script = if self.navigation_panel_enabled() || self.gesture_panel_enabled() {
            r#"
            let allPanels = panels();
            let foundPanel = false;
            for (var i = 0; i < allPanels.length; i++) {
                if (allPanels[i].type === "org.kde.plasma.mobile.taskpanel") {
                    foundPanel = true;
                }
            }

            if (!foundPanel) {
                loadTemplate("org.kde.plasma.mobile.defaultNavigationPanel");
            }
        "#
        } else {
            r#"
            let allPanels = panels();
            for (var i = 0; i < allPanels.length; i++) {
                if (allPanels[i].type === "org.kde.plasma.mobile.taskpanel") {
                    allPanels[i].remove();
                }
            }
        "#
        };

        thread::spawn(move || {
            let connection = match Connection::session() {
                Ok(connection) => connection,
                Err(error) => {
                    eprintln!("Failed to connect to the session bus: {error}");
                    return;
                }
            };

            let proxy = match Proxy::new(
                &connection,
                PLASMASHELL_SERVICE,
                PLASMASHELL_PATH,
                PLASMASHELL_INTERFACE,
            ) {
                Ok(proxy) => proxy,
                Err(error) => {
                    eprintln!("Failed to create PlasmaShell D-Bus proxy: {error}");
                    return;
                }
            };

            if let Err(error) = proxy.call::<_, _, ()>(EVALUATE_SCRIPT, &(script,)) {
                eprintln!("Failed to evaluate Plasma panel script: {error}");
            }
        });
    }
}

impl Default for MobileShellSettings {
    fn default() -> Self {
        Self::new()
    }
}

fn emit(handlers: &mut [ChangedHandler]) {
    for handler in handlers {
        handler();
    }
}

fn bool_value(value: bool) -> &'static str {
    if value {
        "true"
    } else {
        "false"
    }
}

fn parse_bool(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "true" | "1" | "yes" | "on"
    )
}

/// Writes a KConfig key in the first writable XDG config file.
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
    let (section_start, section_end) = config_section(&lines, group);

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

/// Removes a key from the writable config file so lower-priority KConfig
/// defaults can supply its value.
fn remove_config_entry(
    search_paths: &[PathBuf],
    file_name: &str,
    group: &str,
    key: &str,
) -> std::io::Result<()> {
    let path = writable_config_path(search_paths, file_name);
    let contents = match fs::read_to_string(&path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };

    let mut lines: Vec<String> = contents.lines().map(str::to_owned).collect();
    let (section_start, mut section_end) = config_section(&lines, group);
    if let Some(start) = section_start {
        let mut index = start + 1;
        while index < section_end {
            if lines[index]
                .split_once('=')
                .is_some_and(|(entry_key, _)| entry_key.trim() == key)
            {
                lines.remove(index);
                section_end -= 1;
            } else {
                index += 1;
            }
        }
    }

    let mut output = lines.join("\n");
    if !output.is_empty() {
        output.push('\n');
    }
    fs::write(path, output)
}

fn config_section(lines: &[String], group: &str) -> (Option<usize>, usize) {
    let mut start = None;
    for (index, line) in lines.iter().enumerate() {
        if config_group_name(line) == Some(group) {
            start = Some(index);
            break;
        }
    }

    let Some(start_index) = start else {
        return (None, lines.len());
    };
    let end = lines
        .iter()
        .enumerate()
        .skip(start_index + 1)
        .find_map(|(index, line)| config_group_name(line).map(|_| index))
        .unwrap_or(lines.len());
    (Some(start_index), end)
}

fn config_group_name(line: &str) -> Option<&str> {
    line.trim().strip_prefix('[')?.strip_suffix(']')
}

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
