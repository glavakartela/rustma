// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2022 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Port of `containments/homescreens/halcyon/homescreen.h` and `homescreen.cpp`.

use std::fmt;

/// Plugin metadata file associated with `K_PLUGIN_CLASS_WITH_JSON(HomeScreen, "metadata.json")`.
pub const PLUGIN_METADATA_FILE: &str = "metadata.json";

/// Lightweight representation of `KPluginMetaData` passed to `Plasma::Containment`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KPluginMetaData {
    pub plugin_id: String,
    pub name: String,
    pub metadata_file: String,
}

impl Default for KPluginMetaData {
    fn default() -> Self {
        Self {
            plugin_id: String::from("org.kde.plasma.mobile.homescreen.halcyon"),
            name: String::from("Halcyon"),
            metadata_file: String::from(PLUGIN_METADATA_FILE),
        }
    }
}

impl KPluginMetaData {
    /// Creates plugin metadata with the given identifier, display name, and JSON filename.
    pub fn new(
        plugin_id: impl Into<String>,
        name: impl Into<String>,
        metadata_file: impl Into<String>,
    ) -> Self {
        Self {
            plugin_id: plugin_id.into(),
            name: name.into(),
            metadata_file: metadata_file.into(),
        }
    }
}

/// Rust equivalent of `QVariant` elements in `QVariantList` containment arguments.
#[derive(Debug, Clone, PartialEq)]
pub enum Variant {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    String(String),
    List(Vec<Variant>),
}

// NOTE(port): `containments/homescreens/halcyon/halcyonsettings.cpp` is not ported yet in the
// module map, so `HalcyonSettings` is represented locally to preserve `HomeScreen`'s API.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HalcyonSettings {
    containment_plugin_id: String,
}

impl HalcyonSettings {
    /// Mirrors `new HalcyonSettings{this, this}` in `HomeScreen::HomeScreen`.
    pub fn new(containment_plugin_id: impl Into<String>) -> Self {
        Self {
            containment_plugin_id: containment_plugin_id.into(),
        }
    }

    /// Returns the plugin identifier of the owning containment.
    pub fn containment_plugin_id(&self) -> &str {
        &self.containment_plugin_id
    }
}

// NOTE(port): `containments/homescreens/halcyon/pinnedmodel.cpp` is not ported yet in the
// module map, so `PinnedModel` is represented locally to preserve `HomeScreen`'s API.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PinnedModel {
    settings_plugin_id: String,
}

impl PinnedModel {
    /// Mirrors `new PinnedModel{m_settings, this}` in `HomeScreen::HomeScreen`.
    pub fn new(settings: &HalcyonSettings) -> Self {
        Self {
            settings_plugin_id: settings.containment_plugin_id().to_owned(),
        }
    }

    /// Returns the plugin identifier of the associated `HalcyonSettings`.
    pub fn settings_plugin_id(&self) -> &str {
        &self.settings_plugin_id
    }
}

/// Halcyon homescreen containment (`HomeScreen : public Plasma::Containment`).
pub struct HomeScreen {
    parent_id: Option<String>,
    meta_data: KPluginMetaData,
    args: Vec<Variant>,
    has_configuration_interface: bool,
    showing_desktop: bool,
    settings: HalcyonSettings,
    pinned_model: PinnedModel,
    showing_desktop_changed_handlers: Vec<Box<dyn FnMut(bool)>>,
}

impl HomeScreen {
    /// Constructs a `HomeScreen` containment, initializing settings, pinned model,
    /// and enabling the configuration interface (`setHasConfigurationInterface(true)`).
    pub fn new(parent_id: Option<String>, data: KPluginMetaData, args: Vec<Variant>) -> Self {
        let settings = HalcyonSettings::new(data.plugin_id.clone());
        let pinned_model = PinnedModel::new(&settings);

        Self {
            parent_id,
            meta_data: data,
            args,
            has_configuration_interface: true,
            showing_desktop: false,
            settings,
            pinned_model,
            showing_desktop_changed_handlers: Vec::new(),
        }
    }

    /// Returns the optional parent object identifier passed to the containment.
    pub fn parent_id(&self) -> Option<&str> {
        self.parent_id.as_deref()
    }

    /// Returns the plugin metadata associated with this containment.
    pub fn meta_data(&self) -> &KPluginMetaData {
        &self.meta_data
    }

    /// Returns the startup arguments passed to this containment.
    pub fn args(&self) -> &[Variant] {
        &self.args
    }

    /// Returns whether the containment exposes a configuration interface.
    pub fn has_configuration_interface(&self) -> bool {
        self.has_configuration_interface
    }

    /// Sets whether the containment exposes a configuration interface.
    pub fn set_has_configuration_interface(&mut self, has_configuration_interface: bool) {
        self.has_configuration_interface = has_configuration_interface;
    }

    /// `Q_PROPERTY(HalcyonSettings *settings READ settings CONSTANT)`
    pub fn settings(&self) -> &HalcyonSettings {
        &self.settings
    }

    /// Mutable accessor for `settings`.
    pub fn settings_mut(&mut self) -> &mut HalcyonSettings {
        &mut self.settings
    }

    /// `Q_PROPERTY(PinnedModel *pinnedModel READ pinnedModel CONSTANT)`
    pub fn pinned_model(&self) -> &PinnedModel {
        &self.pinned_model
    }

    /// Mutable accessor for `pinned_model`.
    pub fn pinned_model_mut(&mut self) -> &mut PinnedModel {
        &mut self.pinned_model
    }

    /// Returns whether the desktop is currently being shown.
    pub fn showing_desktop(&self) -> bool {
        self.showing_desktop
    }

    /// Updates the showing-desktop state and emits `showingDesktopChanged` on change.
    pub fn set_showing_desktop(&mut self, showing_desktop: bool) {
        if self.showing_desktop != showing_desktop {
            self.showing_desktop = showing_desktop;
            self.emit_showing_desktop_changed(showing_desktop);
        }
    }

    /// Connects a listener to the `showingDesktopChanged(bool)` signal.
    pub fn on_showing_desktop_changed<F>(&mut self, handler: F)
    where
        F: FnMut(bool) + 'static,
    {
        self.showing_desktop_changed_handlers
            .push(Box::new(handler));
    }

    /// Emits `showingDesktopChanged(bool)` to all connected listeners.
    pub fn emit_showing_desktop_changed(&mut self, showing_desktop: bool) {
        for handler in &mut self.showing_desktop_changed_handlers {
            handler(showing_desktop);
        }
    }
}

impl fmt::Debug for HomeScreen {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HomeScreen")
            .field("parent_id", &self.parent_id)
            .field("meta_data", &self.meta_data)
            .field("args", &self.args)
            .field(
                "has_configuration_interface",
                &self.has_configuration_interface,
            )
            .field("showing_desktop", &self.showing_desktop)
            .field("settings", &self.settings)
            .field("pinned_model", &self.pinned_model)
            .field(
                "showing_desktop_changed_handlers_count",
                &self.showing_desktop_changed_handlers.len(),
            )
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    #[test]
    fn initializes_settings_pinned_model_and_config_interface() {
        let meta = KPluginMetaData::default();
        let homescreen = HomeScreen::new(
            Some(String::from("root")),
            meta.clone(),
            vec![Variant::Bool(true)],
        );

        assert_eq!(homescreen.parent_id(), Some("root"));
        assert_eq!(homescreen.meta_data(), &meta);
        assert_eq!(homescreen.args(), &[Variant::Bool(true)]);
        assert!(homescreen.has_configuration_interface());
        assert_eq!(
            homescreen.settings().containment_plugin_id(),
            meta.plugin_id
        );
        assert_eq!(
            homescreen.pinned_model().settings_plugin_id(),
            meta.plugin_id
        );
    }

    #[test]
    fn emits_showing_desktop_changed_signal() {
        let mut homescreen = HomeScreen::new(None, KPluginMetaData::default(), Vec::new());
        let observed = Rc::new(Cell::new(None));
        let observed_clone = Rc::clone(&observed);

        homescreen.on_showing_desktop_changed(move |showing| {
            observed_clone.set(Some(showing));
        });

        homescreen.set_showing_desktop(true);
        assert!(homescreen.showing_desktop());
        assert_eq!(observed.get(), Some(true));

        homescreen.set_showing_desktop(false);
        assert!(!homescreen.showing_desktop());
        assert_eq!(observed.get(), Some(false));
    }
}
