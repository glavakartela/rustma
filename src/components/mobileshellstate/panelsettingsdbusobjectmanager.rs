// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2025 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Port of `components/mobileshellstate/panelsettingsdbusobjectmanager.cpp`.
//!
//! The manager mirrors the original output lifecycle and panel-setting
//! calculations. KScreen and the generated Qt D-Bus adaptor are not available
//! in this Rust crate, so their requests and object registration are exposed
//! through `PanelSettingsBackend`; callers feed configuration/output events
//! back through the corresponding methods.

use std::fs;

use crate::components_mobileshell_components_darkmodecontrol::{ConfigWatcher, SharedConfig};
use crate::components_rotationplugin_rotationutil::OutputRotation;

const CONFIG_FILE: &str = "plasmamobilerc";
const PANELS_CONFIG_GROUP: &str = "Panels";

const TOP_CONFIG_GROUP: &str = "WhenOnTop";
const LEFT_CONFIG_GROUP: &str = "WhenOnLeft";
const RIGHT_CONFIG_GROUP: &str = "WhenOnRight";
const BOTTOM_CONFIG_GROUP: &str = "WhenOnBottom";

/// KScreen output data used by panel settings.
#[derive(Clone, Debug)]
pub struct PanelOutput {
    pub id: i32,
    pub name: String,
    pub rotation: OutputRotation,
    pub scale: f64,
}

impl PanelOutput {
    pub fn new(id: i32, name: impl Into<String>, rotation: OutputRotation, scale: f64) -> Self {
        Self {
            id,
            name: name.into(),
            rotation,
            scale,
        }
    }
}

/// Adapter for the KScreen configuration operation, config monitor, and
/// per-output session-bus object registration.
pub trait PanelSettingsBackend {
    /// Starts the source-equivalent asynchronous `GetConfigOperation`.
    fn request_config(&mut self);

    /// Adds the retrieved config to the source-equivalent `ConfigMonitor`.
    fn add_config_monitor(&mut self);

    /// Registers the output's `/Mobile/Panels/<name-without-dashes>` object.
    fn register_object(&mut self, object_path: &str);

    /// Removes a previously registered output object.
    fn unregister_object(&mut self, object_path: &str);
}

/// Rust-side counterpart to `PanelSettingsDBusObjectManager`.
pub struct PanelSettingsDBusObjectManager {
    initialized: bool,
    backend: Box<dyn PanelSettingsBackend>,
    dbus_objects: Vec<PanelSettingsDBusObject>,
}

impl PanelSettingsDBusObjectManager {
    pub fn new<B: PanelSettingsBackend + 'static>(backend: B) -> Self {
        Self {
            initialized: false,
            backend: Box::new(backend),
            dbus_objects: Vec::new(),
        }
    }

    /// Called by the UI to begin the one-time asynchronous output discovery.
    pub fn register_objects(&mut self) {
        if self.initialized {
            return;
        }
        self.backend.request_config();
    }

    /// Delivers the result of the asynchronous KScreen configuration request.
    ///
    /// A missing config retries the request, matching the original completion
    /// callback. Null output entries are skipped as in the source.
    pub fn config_retrieved(&mut self, outputs: Option<Vec<Option<PanelOutput>>>) {
        if self.initialized {
            return;
        }

        let Some(outputs) = outputs else {
            eprintln!(
                "PanelSettingsDBusObjectManager: Failed to get kscreen config, attempting again"
            );
            self.register_objects();
            return;
        };

        self.initialized = true;
        self.backend.add_config_monitor();

        for output in outputs.into_iter().flatten() {
            self.add_output(output);
        }
    }

    /// Handles KScreen's `outputAdded` notification.
    pub fn output_added(&mut self, output: Option<PanelOutput>) {
        if let Some(output) = output {
            self.add_output(output);
        }
    }

    /// Handles KScreen's `outputRemoved` notification, removing the first
    /// matching object as the original manager does.
    pub fn output_removed(&mut self, output_id: i32) {
        if let Some(index) = self
            .dbus_objects
            .iter()
            .position(|object| object.output_id() == output_id)
        {
            let object = self.dbus_objects.remove(index);
            self.backend.unregister_object(object.object_path());
        }
    }

    pub fn is_initialized(&self) -> bool {
        self.initialized
    }

    pub fn dbus_objects(&self) -> &[PanelSettingsDBusObject] {
        &self.dbus_objects
    }

    /// Dispatches config-file change events for every output object.
    pub fn process_pending_events(&mut self) {
        for object in &mut self.dbus_objects {
            object.process_pending_events();
        }
    }

    fn add_output(&mut self, output: PanelOutput) {
        let mut object = PanelSettingsDBusObject::new();
        if let Some(object_path) = object.register_object(Some(output)) {
            self.backend.register_object(&object_path);
            self.dbus_objects.push(object);
        }
    }
}

/// Rust-side counterpart to the generated `PanelSettingsDBusObject`.
pub struct PanelSettingsDBusObject {
    config: SharedConfig,
    config_watcher: ConfigWatcher,
    output: Option<PanelOutput>,
    object_path: String,
    output_id: i32,
    output_name: String,

    status_bar_height: f64,
    status_bar_left_padding: f64,
    status_bar_right_padding: f64,
    status_bar_center_spacing: f64,
    navigation_panel_height: f64,
    navigation_panel_left_padding: f64,
    navigation_panel_right_padding: f64,

    status_bar_height_changed: Vec<Box<dyn FnMut()>>,
    status_bar_left_padding_changed: Vec<Box<dyn FnMut()>>,
    status_bar_right_padding_changed: Vec<Box<dyn FnMut()>>,
    status_bar_center_spacing_changed: Vec<Box<dyn FnMut()>>,
    navigation_panel_height_changed: Vec<Box<dyn FnMut()>>,
    navigation_panel_left_padding_changed: Vec<Box<dyn FnMut()>>,
    navigation_panel_right_padding_changed: Vec<Box<dyn FnMut()>>,
}

impl PanelSettingsDBusObject {
    pub fn new() -> Self {
        let config = SharedConfig::open_config(CONFIG_FILE);
        let config_watcher = ConfigWatcher::create(&config);
        Self {
            config,
            config_watcher,
            output: None,
            object_path: String::new(),
            output_id: -1,
            output_name: String::new(),
            status_bar_height: -1.0,
            status_bar_left_padding: 0.0,
            status_bar_right_padding: 0.0,
            status_bar_center_spacing: 0.0,
            navigation_panel_height: -1.0,
            navigation_panel_left_padding: 0.0,
            navigation_panel_right_padding: 0.0,
            status_bar_height_changed: Vec::new(),
            status_bar_left_padding_changed: Vec::new(),
            status_bar_right_padding_changed: Vec::new(),
            status_bar_center_spacing_changed: Vec::new(),
            navigation_panel_height_changed: Vec::new(),
            navigation_panel_left_padding_changed: Vec::new(),
            navigation_panel_right_padding_changed: Vec::new(),
        }
    }

    /// Associates an output and returns its D-Bus object path when non-null.
    pub fn register_object(&mut self, output: Option<PanelOutput>) -> Option<String> {
        let output = output?;
        self.output_id = output.id;
        self.output_name = output.name.clone();
        self.object_path = format!("/Mobile/Panels/{}", output.name.replace('-', ""));
        self.output = Some(output);
        self.update_fields();
        Some(self.object_path.clone())
    }

    pub fn output_id(&self) -> i32 {
        self.output_id
    }

    pub fn output_name(&self) -> &str {
        &self.output_name
    }

    pub fn object_path(&self) -> &str {
        &self.object_path
    }

    pub fn status_bar_height(&self) -> f64 {
        self.status_bar_height
    }

    pub fn status_bar_left_padding(&self) -> f64 {
        self.status_bar_left_padding
    }

    pub fn status_bar_right_padding(&self) -> f64 {
        self.status_bar_right_padding
    }

    pub fn status_bar_center_spacing(&self) -> f64 {
        self.status_bar_center_spacing
    }

    pub fn navigation_panel_height(&self) -> f64 {
        self.navigation_panel_height
    }

    pub fn navigation_panel_left_padding(&self) -> f64 {
        self.navigation_panel_left_padding
    }

    pub fn navigation_panel_right_padding(&self) -> f64 {
        self.navigation_panel_right_padding
    }

    pub fn on_status_bar_height_changed<F: FnMut() + 'static>(&mut self, handler: F) {
        self.status_bar_height_changed.push(Box::new(handler));
    }

    pub fn on_status_bar_left_padding_changed<F: FnMut() + 'static>(&mut self, handler: F) {
        self.status_bar_left_padding_changed.push(Box::new(handler));
    }

    pub fn on_status_bar_right_padding_changed<F: FnMut() + 'static>(&mut self, handler: F) {
        self.status_bar_right_padding_changed
            .push(Box::new(handler));
    }

    pub fn on_status_bar_center_spacing_changed<F: FnMut() + 'static>(&mut self, handler: F) {
        self.status_bar_center_spacing_changed
            .push(Box::new(handler));
    }

    pub fn on_navigation_panel_height_changed<F: FnMut() + 'static>(&mut self, handler: F) {
        self.navigation_panel_height_changed.push(Box::new(handler));
    }

    pub fn on_navigation_panel_left_padding_changed<F: FnMut() + 'static>(&mut self, handler: F) {
        self.navigation_panel_left_padding_changed
            .push(Box::new(handler));
    }

    pub fn on_navigation_panel_right_padding_changed<F: FnMut() + 'static>(&mut self, handler: F) {
        self.navigation_panel_right_padding_changed
            .push(Box::new(handler));
    }

    /// Applies a changed KScreen rotation or scale and refreshes the fields.
    pub fn output_changed(&mut self, output: PanelOutput) {
        if self.output_id != output.id {
            return;
        }
        self.output_name = output.name.clone();
        self.object_path = format!("/Mobile/Panels/{}", output.name.replace('-', ""));
        self.output = Some(output);
        self.update_fields();
    }

    /// Dispatches pending `KConfigWatcher::configChanged` notifications.
    pub fn process_pending_events(&mut self) {
        // The shared watcher reports first-level groups, while panel settings
        // live in nested `[Panels][WhenOn...]` groups. Refresh even if no event
        // was reported so changes to those nested entries are observed.
        let _events = self.config_watcher.take_events();
        self.update_fields();
    }

    fn update_fields(&mut self) {
        let Some(output) = self.output.as_ref() else {
            return;
        };

        let scale = output.scale;
        let top_group = map_rotation_to_top_position(output.rotation);
        let bottom_group = map_rotation_to_bottom_position(output.rotation);

        // Divide values by the display's scale for scaling-independent sizing.
        let status_bar_height =
            read_panel_entry(&self.config, &top_group, "statusBarHeight", -1.0) / scale;
        let status_bar_left_padding =
            read_panel_entry(&self.config, &top_group, "statusBarLeftPadding", 0.0) / scale;
        let status_bar_right_padding =
            read_panel_entry(&self.config, &top_group, "statusBarRightPadding", 0.0) / scale;
        let status_bar_center_spacing =
            read_panel_entry(&self.config, &top_group, "statusBarCenterSpacing", 0.0) / scale;
        let navigation_panel_height =
            read_panel_entry(&self.config, &bottom_group, "navigationPanelHeight", -1.0) / scale;
        let navigation_panel_left_padding = read_panel_entry(
            &self.config,
            &bottom_group,
            "navigationPanelLeftPadding",
            0.0,
        ) / scale;
        let navigation_panel_right_padding = read_panel_entry(
            &self.config,
            &bottom_group,
            "navigationPanelRightPadding",
            0.0,
        ) / scale;

        set_field(
            &mut self.status_bar_height,
            status_bar_height,
            &mut self.status_bar_height_changed,
        );
        set_field(
            &mut self.status_bar_left_padding,
            status_bar_left_padding,
            &mut self.status_bar_left_padding_changed,
        );
        set_field(
            &mut self.status_bar_right_padding,
            status_bar_right_padding,
            &mut self.status_bar_right_padding_changed,
        );
        set_field(
            &mut self.status_bar_center_spacing,
            status_bar_center_spacing,
            &mut self.status_bar_center_spacing_changed,
        );
        set_field(
            &mut self.navigation_panel_height,
            navigation_panel_height,
            &mut self.navigation_panel_height_changed,
        );
        set_field(
            &mut self.navigation_panel_left_padding,
            navigation_panel_left_padding,
            &mut self.navigation_panel_left_padding_changed,
        );
        set_field(
            &mut self.navigation_panel_right_padding,
            navigation_panel_right_padding,
            &mut self.navigation_panel_right_padding_changed,
        );
    }
}

impl Default for PanelSettingsDBusObject {
    fn default() -> Self {
        Self::new()
    }
}

fn map_rotation_to_top_position(rotation: OutputRotation) -> &'static str {
    match rotation {
        OutputRotation::Left => RIGHT_CONFIG_GROUP,
        OutputRotation::Inverted => BOTTOM_CONFIG_GROUP,
        OutputRotation::Right => LEFT_CONFIG_GROUP,
        _ => TOP_CONFIG_GROUP,
    }
}

fn map_rotation_to_bottom_position(rotation: OutputRotation) -> &'static str {
    match rotation {
        OutputRotation::Left => LEFT_CONFIG_GROUP,
        OutputRotation::Inverted => TOP_CONFIG_GROUP,
        OutputRotation::Right => RIGHT_CONFIG_GROUP,
        _ => BOTTOM_CONFIG_GROUP,
    }
}

fn set_field(current: &mut f64, value: f64, handlers: &mut [Box<dyn FnMut()>]) {
    if *current == value {
        return;
    }
    *current = value;
    for handler in handlers {
        handler();
    }
}

/// Reads a numeric entry from `[Panels][<orientation>]` using KConfig's
/// config-file search order. The first matching value takes precedence.
fn read_panel_entry(config: &SharedConfig, orientation: &str, key: &str, default: f64) -> f64 {
    let group = format!("{PANELS_CONFIG_GROUP}][{orientation}");
    for path in config.file_paths() {
        let Ok(contents) = fs::read_to_string(path) else {
            continue;
        };
        if let Some(value) = parse_nested_config_entry(&contents, &group, key) {
            if let Ok(value) = value.parse::<f64>() {
                return value;
            }
        }
    }
    default
}

fn parse_nested_config_entry(contents: &str, group: &str, key: &str) -> Option<String> {
    let mut current_group = String::new();

    for line in contents.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        if let Some(section) = line.strip_prefix('[') {
            let end = section.find(']')?;
            current_group = section[..end].to_string();
            let mut remainder = &section[end + 1..];
            while let Some(nested) = remainder.strip_prefix('[') {
                let end = nested.find(']')?;
                current_group.push_str("][");
                current_group.push_str(&nested[..end]);
                remainder = &nested[end + 1..];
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
