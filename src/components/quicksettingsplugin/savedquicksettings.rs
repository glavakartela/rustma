// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2022 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: LGPL-2.0-or-later

//! Port of `components/quicksettingsplugin/savedquicksettings.cpp`.
//!
//! NOTE(port): the upstream KPackage package discovery and validity check are
//! Qt/KPackage services and have no equivalent in this Slint-only crate. The
//! runtime must provide the packages that its package loader has validated via
//! [`SavedQuickSettings::new_with_packages`].

use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use crate::components_quicksettingsplugin_quicksettingsconfig::QuickSettingsConfig;
use crate::components_quicksettingsplugin_quicksettingsmodel::KPluginMetaData;

const UPDATE_INTERVAL: Duration = Duration::from_millis(2_000);
const SAVE_INTERVAL: Duration = Duration::from_millis(1_000);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SavedQuickSettingsModelEvent {
    ModelAboutToBeReset,
    ModelReset,
    RowsAboutToBeMoved {
        old_index: usize,
        destination: usize,
    },
    RowsMoved {
        old_index: usize,
        new_index: usize,
    },
    RowsAboutToBeInserted {
        index: usize,
    },
    RowsInserted {
        index: usize,
    },
    RowsAboutToBeRemoved {
        index: usize,
    },
    RowsRemoved {
        index: usize,
    },
    DataUpdated(Vec<KPluginMetaData>),
}

/// Ordered model of the package metadata shown in either the enabled or
/// disabled quick-settings list.
pub struct SavedQuickSettingsModel {
    data: Vec<KPluginMetaData>,
    events: Vec<SavedQuickSettingsModelEvent>,
}

impl SavedQuickSettingsModel {
    pub fn new() -> Self {
        Self {
            data: Vec::new(),
            events: Vec::new(),
        }
    }

    pub fn row_count(&self) -> usize {
        self.data.len()
    }

    pub fn list(&self) -> &[KPluginMetaData] {
        &self.data
    }

    pub fn take_events(&mut self) -> Vec<SavedQuickSettingsModelEvent> {
        std::mem::take(&mut self.events)
    }

    pub fn move_row(&mut self, old_index: i32, new_index: i32) -> bool {
        if old_index < 0
            || new_index < 0
            || old_index as usize >= self.data.len()
            || new_index as usize >= self.data.len()
        {
            return false;
        }

        let old_index = old_index as usize;
        let new_index = new_index as usize;
        self.events
            .push(SavedQuickSettingsModelEvent::RowsAboutToBeMoved {
                old_index,
                destination: new_index + usize::from(old_index < new_index),
            });
        let metadata = self.data.remove(old_index);
        self.data.insert(new_index, metadata);
        self.events.push(SavedQuickSettingsModelEvent::RowsMoved {
            old_index,
            new_index,
        });
        self.emit_data_updated();
        true
    }

    pub fn insert_row(&mut self, metadata: KPluginMetaData, index: usize) -> bool {
        if index > self.data.len() {
            return false;
        }

        self.events
            .push(SavedQuickSettingsModelEvent::RowsAboutToBeInserted { index });
        self.data.insert(index, metadata);
        self.events
            .push(SavedQuickSettingsModelEvent::RowsInserted { index });
        self.emit_data_updated();
        true
    }

    pub fn take_row(&mut self, index: i32) -> Option<KPluginMetaData> {
        if index < 0 || index as usize >= self.data.len() {
            return None;
        }

        let index = index as usize;
        self.events
            .push(SavedQuickSettingsModelEvent::RowsAboutToBeRemoved { index });
        let metadata = self.data.remove(index);
        self.events
            .push(SavedQuickSettingsModelEvent::RowsRemoved { index });
        self.emit_data_updated();
        Some(metadata)
    }

    pub fn remove_row(&mut self, index: i32) -> bool {
        self.take_row(index).is_some()
    }

    pub fn update_data(&mut self, data: Vec<KPluginMetaData>) -> bool {
        if self.data == data {
            return false;
        }

        self.events
            .push(SavedQuickSettingsModelEvent::ModelAboutToBeReset);
        self.data = data;
        self.events.push(SavedQuickSettingsModelEvent::ModelReset);
        self.emit_data_updated();
        true
    }

    fn emit_data_updated(&mut self) {
        self.events
            .push(SavedQuickSettingsModelEvent::DataUpdated(self.data.clone()));
    }
}

impl Default for SavedQuickSettingsModel {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy)]
enum ConfigChange {
    Enabled,
    Disabled,
}

/// Reads and writes the configured order of available quick-setting packages.
pub struct SavedQuickSettings {
    settings: QuickSettingsConfig,
    valid_packages: Vec<KPluginMetaData>,
    enabled_packages: Vec<KPluginMetaData>,
    disabled_packages: Vec<KPluginMetaData>,
    enabled_model: SavedQuickSettingsModel,
    disabled_model: SavedQuickSettingsModel,
    config_events: Receiver<ConfigChange>,
    update_deadline: Option<Instant>,
    save_deadline: Option<Instant>,
}

impl SavedQuickSettings {
    /// Creates the object with an empty package catalog.
    ///
    /// Use `new_with_packages` after the host's non-Qt package loader has
    /// discovered and validated the installed quick-setting packages.
    pub fn new() -> Self {
        Self::new_with_packages(Vec::new())
    }

    /// Creates the object using package metadata validated by the host loader.
    pub fn new_with_packages(valid_packages: Vec<KPluginMetaData>) -> Self {
        let (sender, config_events) = mpsc::channel();
        let mut settings = QuickSettingsConfig::new();

        let enabled_sender = sender.clone();
        settings.on_enabled_quick_settings_changed(move || {
            let _ = enabled_sender.send(ConfigChange::Enabled);
        });
        settings.on_disabled_quick_settings_changed(move || {
            let _ = sender.send(ConfigChange::Disabled);
        });

        let mut saved = Self {
            settings,
            valid_packages,
            enabled_packages: Vec::new(),
            disabled_packages: Vec::new(),
            enabled_model: SavedQuickSettingsModel::new(),
            disabled_model: SavedQuickSettingsModel::new(),
            config_events,
            update_deadline: None,
            save_deadline: None,
        };
        saved.refresh_model();
        saved
    }

    pub fn enabled_quick_settings_model(&self) -> &SavedQuickSettingsModel {
        &self.enabled_model
    }

    pub fn disabled_quick_settings_model(&self) -> &SavedQuickSettingsModel {
        &self.disabled_model
    }

    pub fn enabled_quick_settings_model_mut(&mut self) -> &mut SavedQuickSettingsModel {
        &mut self.enabled_model
    }

    pub fn disabled_quick_settings_model_mut(&mut self) -> &mut SavedQuickSettingsModel {
        &mut self.disabled_model
    }

    pub fn enable_qs(&mut self, index: i32) {
        let Some(metadata) = self.disabled_model.take_row(index) else {
            return;
        };
        self.disabled_packages = self.disabled_model.list().to_vec();
        self.model_data_updated();
        let insertion = self.enabled_model.row_count();
        if self.enabled_model.insert_row(metadata, insertion) {
            self.enabled_packages = self.enabled_model.list().to_vec();
            self.model_data_updated();
        }
    }

    pub fn disable_qs(&mut self, index: i32) {
        let Some(metadata) = self.enabled_model.take_row(index) else {
            return;
        };
        self.enabled_packages = self.enabled_model.list().to_vec();
        self.model_data_updated();
        let insertion = self.disabled_model.row_count();
        if self.disabled_model.insert_row(metadata, insertion) {
            self.disabled_packages = self.disabled_model.list().to_vec();
            self.model_data_updated();
        }
    }

    /// Dispatches model/config notifications and fires due single-shot timers.
    pub fn process_pending_events(&mut self) {
        self.sync_model_changes();
        self.settings.process_pending_events();
        loop {
            match self.config_events.try_recv() {
                Ok(ConfigChange::Enabled | ConfigChange::Disabled) => {
                    self.update_deadline = Some(Instant::now() + UPDATE_INTERVAL);
                }
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            }
        }

        let now = Instant::now();
        if self.update_deadline.is_some_and(|deadline| now >= deadline) {
            self.update_deadline = None;
            self.refresh_model();
        }
        if self.save_deadline.is_some_and(|deadline| now >= deadline) {
            self.save_deadline = None;
            self.save_model();
        }
    }

    fn sync_model_changes(&mut self) {
        let enabled = self.enabled_model.list();
        if enabled != self.enabled_packages.as_slice() {
            self.enabled_packages = enabled.to_vec();
            self.model_data_updated();
        }
        let disabled = self.disabled_model.list();
        if disabled != self.disabled_packages.as_slice() {
            self.disabled_packages = disabled.to_vec();
            self.model_data_updated();
        }
    }

    fn model_data_updated(&mut self) {
        self.save_deadline = Some(Instant::now() + SAVE_INTERVAL);
        if self.update_deadline.is_some() {
            self.update_deadline = Some(Instant::now() + UPDATE_INTERVAL);
        }
    }

    fn refresh_model(&mut self) {
        let enabled_ids = self.settings.enabled_quick_settings();
        let disabled_ids = self.settings.disabled_quick_settings();

        self.enabled_packages.clear();
        self.disabled_packages.clear();

        // Add enabled quick settings in the configured order.
        for plugin_id in &enabled_ids {
            if let Some(metadata) = self
                .valid_packages
                .iter()
                .find(|metadata| metadata.plugin_id == *plugin_id)
            {
                self.enabled_packages.push(metadata.clone());
            }
        }

        // Add disabled quick settings in the configured order.
        for plugin_id in &disabled_ids {
            if let Some(metadata) = self
                .valid_packages
                .iter()
                .find(|metadata| metadata.plugin_id == *plugin_id)
            {
                self.disabled_packages.push(metadata.clone());
            }
        }

        // Packages not mentioned in either config list are enabled at the end.
        for metadata in &self.valid_packages {
            if !enabled_ids.contains(&metadata.plugin_id)
                && !disabled_ids.contains(&metadata.plugin_id)
            {
                self.enabled_packages.push(metadata.clone());
            }
        }

        let enabled_changed = self
            .enabled_model
            .update_data(self.enabled_packages.clone());
        let disabled_changed = self
            .disabled_model
            .update_data(self.disabled_packages.clone());
        if enabled_changed || disabled_changed {
            self.model_data_updated();
        }
    }

    fn save_model(&mut self) {
        let mut enabled_ids = self
            .enabled_packages
            .iter()
            .map(|metadata| metadata.plugin_id.clone())
            .collect::<Vec<_>>();
        let mut disabled_ids = self
            .disabled_packages
            .iter()
            .map(|metadata| metadata.plugin_id.clone())
            .collect::<Vec<_>>();
        self.settings.set_enabled_quick_settings(&mut enabled_ids);
        self.settings.set_disabled_quick_settings(&mut disabled_ids);
    }
}

impl Default for SavedQuickSettings {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for SavedQuickSettings {
    fn drop(&mut self) {
        if self.save_deadline.is_some() {
            self.save_model();
        }
    }
}
