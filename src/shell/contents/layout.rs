// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2014 Aaron J. Seigo
// SPDX-FileCopyrightText: 2014-2019 Marco Martin <mart@kde.org>
// SPDX-FileCopyrightText: 2015-2021 Bhushan Shah <bshah@kde.org>
// SPDX-FileCopyrightText: 2021 Aleix Pol <apol@kde.org>
// SPDX-FileCopyrightText: 2021 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::collections::BTreeMap;

/// Default panel layout template IDs loaded by `shell/contents/layout.js`.
pub const DEFAULT_NAVIGATION_PANEL_TEMPLATE: &str = "org.kde.plasma.mobile.defaultNavigationPanel";
pub const DEFAULT_STATUS_BAR_TEMPLATE: &str = "org.kde.plasma.mobile.defaultStatusBar";

/// Default wallpaper plugin and global launcher shortcut assigned to the primary desktop.
pub const DEFAULT_WALLPAPER_PLUGIN: &str = "org.kde.image";
pub const SHORTCUTS_CONFIG_GROUP: &str = "Shortcuts";
pub const GLOBAL_SHORTCUT_KEY: &str = "global";
pub const GLOBAL_SHORTCUT_VALUE: &str = "Meta+F1";

/// Represents a Plasma desktop containment exposed to layout scripts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Desktop {
    pub wallpaper_plugin: String,
    pub current_config_group: Vec<String>,
    pub config: BTreeMap<(Vec<String>, String), String>,
}

impl Desktop {
    /// Creates an empty desktop containment handle.
    pub fn new() -> Self {
        Self::default()
    }

    /// Writes `key = value` under `self.current_config_group`.
    pub fn write_config(&mut self, key: impl Into<String>, value: impl Into<String>) {
        self.config.insert(
            (self.current_config_group.clone(), key.into()),
            value.into(),
        );
    }

    /// Reads a configuration entry from the specified group and key.
    pub fn read_config(&self, group: &[String], key: &str) -> Option<&str> {
        self.config
            .get(&(group.to_vec(), key.to_string()))
            .map(String::as_str)
    }
}

/// Scripting host interface matching the Plasma shell layout JS globals.
// NOTE(port): The original JS file invokes Plasma's injected global functions
// (`loadTemplate`, `currentActivity`, `desktopsForActivity`). Abstracting them behind
// `PlasmaLayoutHost` preserves exact control flow without inventing unverified crate paths.
pub trait PlasmaLayoutHost {
    fn load_template(&mut self, template_id: &str);
    fn current_activity(&self) -> String;
    fn desktops_for_activity_mut(&mut self, activity_id: &str) -> &mut [Desktop];
}

/// In-memory `PlasmaLayoutHost` implementation for applying and inspecting shell layouts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LayoutHostState {
    pub loaded_templates: Vec<String>,
    pub active_activity: String,
    pub desktops_by_activity: BTreeMap<String, Vec<Desktop>>,
}

impl LayoutHostState {
    /// Creates a host state for `active_activity` with `desktop_count` desktop containments.
    pub fn with_desktops(active_activity: impl Into<String>, desktop_count: usize) -> Self {
        let activity = active_activity.into();
        let mut desktops_by_activity = BTreeMap::new();
        desktops_by_activity.insert(activity.clone(), vec![Desktop::new(); desktop_count]);
        Self {
            loaded_templates: Vec::new(),
            active_activity: activity,
            desktops_by_activity,
        }
    }
}

impl PlasmaLayoutHost for LayoutHostState {
    fn load_template(&mut self, template_id: &str) {
        self.loaded_templates.push(template_id.to_string());
    }

    fn current_activity(&self) -> String {
        self.active_activity.clone()
    }

    fn desktops_for_activity_mut(&mut self, activity_id: &str) -> &mut [Desktop] {
        self.desktops_by_activity
            .get_mut(activity_id)
            .map(Vec::as_mut_slice)
            .unwrap_or(&mut [])
    }
}

/// Executes the `shell/contents/layout.js` layout initialization script against `host`.
pub fn apply_layout<H: PlasmaLayoutHost>(host: &mut H) {
    // Load panel layout
    host.load_template(DEFAULT_NAVIGATION_PANEL_TEMPLATE);
    host.load_template(DEFAULT_STATUS_BAR_TEMPLATE);

    // Set wallpaper plugin
    let activity = host.current_activity();
    let desktops_array = host.desktops_for_activity_mut(&activity);
    for j in 0..desktops_array.len() {
        desktops_array[j].wallpaper_plugin = DEFAULT_WALLPAPER_PLUGIN.to_string();

        if j == 0 {
            // Add meta shortcut
            desktops_array[0].current_config_group = vec![SHORTCUTS_CONFIG_GROUP.to_string()];
            desktops_array[0].write_config(GLOBAL_SHORTCUT_KEY, GLOBAL_SHORTCUT_VALUE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_panel_templates_and_configures_desktops() {
        let mut host = LayoutHostState::with_desktops("default", 2);
        host.desktops_by_activity
            .insert("other".to_string(), vec![Desktop::new()]);

        apply_layout(&mut host);

        assert_eq!(
            host.loaded_templates,
            vec![
                "org.kde.plasma.mobile.defaultNavigationPanel".to_string(),
                "org.kde.plasma.mobile.defaultStatusBar".to_string(),
            ]
        );

        let desktops = &host.desktops_by_activity["default"];
        assert_eq!(desktops[0].wallpaper_plugin, "org.kde.image");
        assert_eq!(desktops[1].wallpaper_plugin, "org.kde.image");

        assert_eq!(
            desktops[0].current_config_group,
            vec!["Shortcuts".to_string()]
        );
        assert_eq!(
            desktops[0].read_config(&["Shortcuts".to_string()], "global"),
            Some("Meta+F1")
        );

        assert!(desktops[1].current_config_group.is_empty());
        assert_eq!(
            desktops[1].read_config(&["Shortcuts".to_string()], "global"),
            None
        );

        let other = &host.desktops_by_activity["other"];
        assert!(other[0].wallpaper_plugin.is_empty());
    }

    #[test]
    fn handles_zero_desktops_for_current_activity() {
        let mut host = LayoutHostState::with_desktops("empty", 0);

        apply_layout(&mut host);

        assert_eq!(
            host.loaded_templates,
            vec![
                DEFAULT_NAVIGATION_PANEL_TEMPLATE.to_string(),
                DEFAULT_STATUS_BAR_TEMPLATE.to_string(),
            ]
        );
        assert!(host.desktops_by_activity["empty"].is_empty());
    }
}
