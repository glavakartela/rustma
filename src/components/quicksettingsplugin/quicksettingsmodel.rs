/*
// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
 *   SPDX-FileCopyrightText: 2021 Aleix Pol Gonzalez <aleixpol@kde.org>
 *   SPDX-FileCopyrightText: 2022-2024 Devin Lin <devin@kde.org>
 *
 *   SPDX-License-Identifier: LGPL-2.0-or-later
 */

use std::sync::Arc;

/// The package metadata used to identify a quick setting.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KPluginMetaData {
    pub plugin_id: String,
    pub file_name: String,
}

/// A loaded quick-setting component.
pub trait QuickSetting {
    fn is_available(&self) -> bool;
}

/// Loader boundary for the platform-specific package/component integration.
///
/// The upstream implementation loads a QML package through KPackage and
/// QQmlComponent. This Rust port deliberately does not use Qt or QML; the host
/// supplies the Slint-compatible component loader here.
pub trait QuickSettingLoader {
    fn load_quick_setting_component(
        &mut self,
        metadata: &KPluginMetaData,
    ) -> Option<Arc<dyn QuickSetting>>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelEvent {
    ModelAboutToBeReset,
    ModelReset,
    RowsAboutToBeInserted { first: usize, last: usize },
    RowsInserted { first: usize, last: usize },
    RowsAboutToBeRemoved { first: usize, last: usize },
    RowsRemoved { first: usize, last: usize },
    CountChanged,
}

/// Rust port of the source QAbstractListModel.
pub struct QuickSettingsModel {
    loaded: bool,
    quick_settings: Vec<Arc<dyn QuickSetting>>,
    quick_settings_metadata: Vec<KPluginMetaData>,
    enabled_quick_settings: Vec<KPluginMetaData>,
    loader: Option<Box<dyn QuickSettingLoader>>,
    events: Vec<ModelEvent>,
}

impl Default for QuickSettingsModel {
    fn default() -> Self {
        Self::new()
    }
}

impl QuickSettingsModel {
    pub fn new() -> Self {
        Self {
            loaded: false,
            quick_settings: Vec::new(),
            quick_settings_metadata: Vec::new(),
            enabled_quick_settings: Vec::new(),
            loader: None,
            events: Vec::new(),
        }
    }

    pub fn set_loader(&mut self, loader: Box<dyn QuickSettingLoader>) {
        self.loader = Some(loader);
        if self.loaded {
            self.load_quick_settings();
        }
    }

    /// Equivalent to QQmlParserStatus::classBegin.
    pub fn class_begin(&mut self) {
        self.loaded = true;
        self.load_quick_settings();
    }

    /// Equivalent to QQmlParserStatus::componentComplete.
    pub fn component_complete(&mut self) {}

    pub fn role_names() -> Vec<(i32, &'static str)> {
        vec![(256, "modelData")]
    }

    pub fn row_count(&self) -> usize {
        self.quick_settings.len()
    }

    pub fn count(&self) -> usize {
        self.row_count()
    }

    /// Returns the modelData role for a valid row; Qt::UserRole is 256.
    pub fn data(&self, row: i32, role: i32) -> Option<Arc<dyn QuickSetting>> {
        if row < 0 || role != 256 {
            return None;
        }
        self.quick_settings.get(row as usize).cloned()
    }

    pub fn quick_settings(&self) -> &[Arc<dyn QuickSetting>] {
        &self.quick_settings
    }

    pub fn quick_settings_metadata(&self) -> &[KPluginMetaData] {
        &self.quick_settings_metadata
    }

    pub fn enabled_quick_settings(&self) -> &[KPluginMetaData] {
        &self.enabled_quick_settings
    }

    pub fn take_events(&mut self) -> Vec<ModelEvent> {
        std::mem::take(&mut self.events)
    }

    /// Replace the enabled metadata list, corresponding to the saved model's
    /// modelReset notification.
    pub fn set_enabled_quick_settings(&mut self, metadata: Vec<KPluginMetaData>) {
        self.enabled_quick_settings = metadata;
        self.load_quick_settings();
    }

    /// Apply the resulting enabled-list contents before handling its
    /// rowsInserted notification.
    pub fn enabled_rows_inserted(&mut self, first: usize, metadata: Vec<KPluginMetaData>) {
        let insertion = first.min(self.enabled_quick_settings.len());
        self.enabled_quick_settings
            .splice(insertion..insertion, metadata.iter().cloned());
        for entry in metadata {
            self.load_quick_setting(entry, true);
        }
    }

    /// Apply the resulting enabled-list contents and remove the corresponding
    /// quick settings, as the source's rowsAboutToBeRemoved handler does.
    pub fn enabled_rows_removed(&mut self, first: usize, count: usize) {
        if count == 0 || first >= self.enabled_quick_settings.len() {
            return;
        }
        let end = first
            .saturating_add(count)
            .min(self.enabled_quick_settings.len());
        let removed = self
            .enabled_quick_settings
            .drain(first..end)
            .collect::<Vec<_>>();
        for metadata in removed {
            if let Some(index) = self
                .quick_settings_metadata
                .iter()
                .position(|candidate| candidate == &metadata)
            {
                self.remove_quick_setting(index);
            }
        }
    }

    /// Update saved ordering, then remove and reload each moved package in that
    /// order, matching the source rowsMoved connection's behavior.
    pub fn enabled_rows_moved(&mut self, source_first: usize, count: usize, destination: usize) {
        if count == 0 || source_first >= self.enabled_quick_settings.len() {
            return;
        }
        let end = source_first
            .saturating_add(count)
            .min(self.enabled_quick_settings.len());
        let moved = self
            .enabled_quick_settings
            .drain(source_first..end)
            .collect::<Vec<_>>();
        let insertion = if destination > source_first {
            destination.saturating_sub(moved.len())
        } else {
            destination
        }
        .min(self.enabled_quick_settings.len());
        self.enabled_quick_settings
            .splice(insertion..insertion, moved.iter().cloned());

        for metadata in moved {
            if let Some(index) = self
                .quick_settings_metadata
                .iter()
                .position(|candidate| candidate == &metadata)
            {
                self.remove_quick_setting(index);
            }
            self.load_quick_setting(metadata, true);
        }
    }

    fn load_quick_settings(&mut self) {
        if !self.loaded {
            return;
        }

        self.events.push(ModelEvent::ModelAboutToBeReset);
        self.quick_settings.clear();
        self.quick_settings_metadata.clear();

        for index in 0..self.enabled_quick_settings.len() {
            let metadata = self.enabled_quick_settings[index].clone();
            let setting = self
                .loader
                .as_mut()
                .and_then(|loader| loader.load_quick_setting_component(&metadata));
            if let Some(setting) = setting {
                // Source accepts only available components at initial load.
                if setting.is_available() {
                    self.quick_settings.push(setting);
                    self.quick_settings_metadata.push(metadata);
                }
            }
        }

        self.events.push(ModelEvent::ModelReset);
        self.events.push(ModelEvent::CountChanged);
    }

    fn load_quick_setting(&mut self, metadata: KPluginMetaData, emit_insert_signal: bool) {
        if !self.loaded {
            return;
        }
        let setting = self
            .loader
            .as_mut()
            .and_then(|loader| loader.load_quick_setting_component(&metadata));
        if let Some(setting) = setting {
            if setting.is_available() {
                self.insert_quick_setting_to_model(metadata, setting, emit_insert_signal);
            }
        }
    }

    fn remove_quick_setting(&mut self, index: usize) {
        if index >= self.quick_settings.len() {
            return;
        }
        self.events.push(ModelEvent::RowsAboutToBeRemoved {
            first: index,
            last: index,
        });
        self.quick_settings.remove(index);
        self.quick_settings_metadata.remove(index);
        self.events.push(ModelEvent::RowsRemoved {
            first: index,
            last: index,
        });
        self.events.push(ModelEvent::CountChanged);
    }

    fn insert_quick_setting_to_model(
        &mut self,
        metadata: KPluginMetaData,
        quick_setting: Arc<dyn QuickSetting>,
        emit_insert_signal: bool,
    ) {
        // Insert in the ordering maintained by the saved quick-settings model.
        let mut insert_index = 0;
        for saved in &self.enabled_quick_settings {
            if insert_index >= self.quick_settings_metadata.len() {
                break;
            }
            if saved.plugin_id == self.quick_settings_metadata[insert_index].plugin_id {
                if metadata.plugin_id == saved.plugin_id {
                    break;
                }
                insert_index += 1;
            }
        }

        if emit_insert_signal {
            self.events.push(ModelEvent::RowsAboutToBeInserted {
                first: insert_index,
                last: insert_index,
            });
        }
        self.quick_settings.insert(insert_index, quick_setting);
        self.quick_settings_metadata.insert(insert_index, metadata);
        if emit_insert_signal {
            self.events.push(ModelEvent::RowsInserted {
                first: insert_index,
                last: insert_index,
            });
        }
        self.events.push(ModelEvent::CountChanged);
    }

    /// Handle the component's availableChanged notification.
    pub fn availability_changed(
        &mut self,
        metadata: KPluginMetaData,
        quick_setting: &Arc<dyn QuickSetting>,
    ) {
        if quick_setting.is_available() {
            if !self
                .quick_settings
                .iter()
                .any(|loaded| Arc::ptr_eq(loaded, quick_setting))
            {
                self.insert_quick_setting_to_model(metadata, Arc::clone(quick_setting), true);
            }
        } else if let Some(index) = self
            .quick_settings
            .iter()
            .position(|loaded| Arc::ptr_eq(loaded, quick_setting))
        {
            self.remove_quick_setting(index);
        }
    }
}
