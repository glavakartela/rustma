// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2022 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

// NOTE(port): Preserves K_PLUGIN_CLASS_WITH_JSON(KCMMobileShell, "kcm_navigation.json")
// plugin metadata filename without Qt/KPluginFactory macros.
pub const PLUGIN_METADATA_FILE: &str = "kcm_navigation.json";

/// Standard KCM action buttons corresponding to `KQuickManagedConfigModule::Button`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Button {
    Help,
    Default,
    Apply,
    RestoreDefaults,
}

/// Set of enabled KCM action buttons (mirrors `KAbstractConfigModule::Buttons`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Buttons(BTreeSet<Button>);

impl Buttons {
    /// Creates an empty button set (equivalent to `{}` in C++).
    pub fn empty() -> Self {
        Self(BTreeSet::new())
    }

    /// Creates a button set from an iterator of `Button` values.
    pub fn from_buttons<I>(buttons: I) -> Self
    where
        I: IntoIterator<Item = Button>,
    {
        Self(buttons.into_iter().collect())
    }

    /// Returns `true` when no buttons are enabled.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Returns `true` if `button` is present in the set.
    pub fn contains(&self, button: Button) -> bool {
        self.0.contains(&button)
    }

    /// Inserts `button` into the set.
    pub fn insert(&mut self, button: Button) -> bool {
        self.0.insert(button)
    }

    /// Removes `button` from the set.
    pub fn remove(&mut self, button: Button) -> bool {
        self.0.remove(&button)
    }

    /// Returns the underlying button set.
    pub fn as_set(&self) -> &BTreeSet<Button> {
        &self.0
    }
}

/// Metadata passed when instantiating a plugin module (mirrors `KPluginMetaData`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct KPluginMetaData {
    pub plugin_id: String,
    pub name: String,
    pub description: String,
    pub icon_name: String,
}

impl KPluginMetaData {
    /// Creates new plugin metadata.
    pub fn new(
        plugin_id: impl Into<String>,
        name: impl Into<String>,
        description: impl Into<String>,
        icon_name: impl Into<String>,
    ) -> Self {
        Self {
            plugin_id: plugin_id.into(),
            name: name.into(),
            description: description.into(),
            icon_name: icon_name.into(),
        }
    }
}

/// Key-value configuration group mirroring `KConfigGroup`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ConfigGroup {
    name: String,
    entries: BTreeMap<String, String>,
}

impl ConfigGroup {
    /// Creates a named configuration group.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            entries: BTreeMap::new(),
        }
    }

    /// Returns the group name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Reads an entry or returns `default` if missing.
    pub fn read_entry(&self, key: &str, default: &str) -> String {
        self.entries
            .get(key)
            .cloned()
            .unwrap_or_else(|| default.to_string())
    }

    /// Writes a configuration entry.
    pub fn write_entry(&mut self, key: impl Into<String>, value: impl Into<String>) {
        self.entries.insert(key.into(), value.into());
    }
}

/// Shared configuration container mirroring `KSharedConfig`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SharedConfig {
    file_name: String,
    groups: BTreeMap<String, ConfigGroup>,
}

impl SharedConfig {
    /// Opens or initializes a shared config handle for `file_name`.
    pub fn open_config(file_name: impl Into<String>) -> Arc<Self> {
        Arc::new(Self {
            file_name: file_name.into(),
            groups: BTreeMap::new(),
        })
    }

    /// Returns the backing config file name.
    pub fn file_name(&self) -> &str {
        &self.file_name
    }

    /// Returns a group by name if present.
    pub fn group(&self, name: &str) -> Option<&ConfigGroup> {
        self.groups.get(name)
    }

    /// Returns a mutable group, inserting an empty one if missing.
    pub fn group_mut(&mut self, name: &str) -> &mut ConfigGroup {
        self.groups
            .entry(name.to_string())
            .or_insert_with(|| ConfigGroup::new(name))
    }
}

/// Port of `KCMMobileShell` (`KQuickManagedConfigModule` subclass) from `kcms/navigation/kcm.cpp`.
#[allow(clippy::upper_case_acronyms)]
pub struct KCMMobileShell {
    meta_data: KPluginMetaData,
    buttons: Buttons,
    m_config: Option<Arc<SharedConfig>>,
    navigation_panel_enabled_changed_handlers: Vec<Box<dyn FnMut() + Send>>,
}

impl fmt::Debug for KCMMobileShell {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KCMMobileShell")
            .field("meta_data", &self.meta_data)
            .field("buttons", &self.buttons)
            .field("m_config", &self.m_config)
            .field(
                "navigation_panel_enabled_changed_handlers_len",
                &self.navigation_panel_enabled_changed_handlers.len(),
            )
            .finish()
    }
}

impl Default for KCMMobileShell {
    fn default() -> Self {
        Self::new(KPluginMetaData::default())
    }
}

impl KCMMobileShell {
    /// Constructs `KCMMobileShell` with plugin metadata and clears KCM buttons (`setButtons({})`).
    pub fn new(data: KPluginMetaData) -> Self {
        let mut module = Self {
            meta_data: data,
            buttons: Buttons::empty(),
            m_config: None,
            navigation_panel_enabled_changed_handlers: Vec::new(),
        };
        module.set_buttons(Buttons::empty());
        module
    }

    /// Plugin factory entrypoint mirroring `K_PLUGIN_CLASS_WITH_JSON(KCMMobileShell, "kcm_navigation.json")`.
    // NOTE(port): Replaces Qt `KPluginFactory` macro registration with an explicit constructor.
    pub fn create_plugin(data: KPluginMetaData) -> Self {
        Self::new(data)
    }

    /// Returns the plugin metadata associated with this KCM.
    pub fn meta_data(&self) -> &KPluginMetaData {
        &self.meta_data
    }

    /// Returns the active KCM dialog buttons.
    pub fn buttons(&self) -> &Buttons {
        &self.buttons
    }

    /// Sets the active KCM dialog buttons (mirrors `KQuickManagedConfigModule::setButtons`).
    pub fn set_buttons(&mut self, buttons: Buttons) {
        self.buttons = buttons;
    }

    /// Returns the shared config handle (`m_config`), if initialized.
    pub fn config(&self) -> Option<&Arc<SharedConfig>> {
        self.m_config.as_ref()
    }

    /// Sets the shared config handle (`m_config`).
    pub fn set_config(&mut self, config: Option<Arc<SharedConfig>>) {
        self.m_config = config;
    }

    /// Connects a handler to the `navigationPanelEnabledChanged` signal.
    pub fn on_navigation_panel_enabled_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.navigation_panel_enabled_changed_handlers
            .push(Box::new(handler));
    }

    /// Emits the `navigationPanelEnabledChanged` signal to all registered listeners.
    pub fn emit_navigation_panel_enabled_changed(&mut self) {
        for handler in &mut self.navigation_panel_enabled_changed_handlers {
            handler();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn constructor_clears_buttons_and_config_is_none() {
        let meta = KPluginMetaData::new(
            "kcm_navigation",
            "Navigation",
            "Configure navigation bar",
            "preferences-system",
        );
        let kcm = KCMMobileShell::create_plugin(meta.clone());

        assert_eq!(kcm.meta_data(), &meta);
        assert!(kcm.buttons().is_empty());
        assert!(kcm.config().is_none());
        assert_eq!(PLUGIN_METADATA_FILE, "kcm_navigation.json");
    }

    #[test]
    fn emits_navigation_panel_enabled_changed() {
        let mut kcm = KCMMobileShell::default();
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_clone = Arc::clone(&calls);

        kcm.on_navigation_panel_enabled_changed(move || {
            calls_clone.fetch_add(1, Ordering::SeqCst);
        });
        kcm.emit_navigation_panel_enabled_changed();

        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }
}
