// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2022 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: LGPL-2.0-or-later

use std::collections::HashMap;

pub const NAME_ROLE: i32 = 0;
pub const ID_ROLE: i32 = 1;
pub const ICON_ROLE: i32 = 2;

/// Metadata for a quick setting plugin entry.
// NOTE(port): Modeled locally with the fields used by SavedQuickSettingsModel
// (`name`, `plugin_id`, `icon_name`) since the source header relies on KPluginMetaData
// and other modules' internal field layouts were not read.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct KPluginMetaData {
    name: String,
    plugin_id: String,
    icon_name: String,
}

impl KPluginMetaData {
    pub fn new(
        name: impl Into<String>,
        plugin_id: impl Into<String>,
        icon_name: impl Into<String>,
    ) -> Self {
        Self {
            name: name.into(),
            plugin_id: plugin_id.into(),
            icon_name: icon_name.into(),
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn plugin_id(&self) -> &str {
        &self.plugin_id
    }

    pub fn icon_name(&self) -> &str {
        &self.icon_name
    }
}

/// Model index corresponding to `QModelIndex`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelIndex {
    row: i32,
    column: i32,
}

impl Default for ModelIndex {
    fn default() -> Self {
        Self::invalid()
    }
}

impl ModelIndex {
    pub const fn invalid() -> Self {
        Self {
            row: -1,
            column: -1,
        }
    }

    pub const fn new(row: i32, column: i32) -> Self {
        Self { row, column }
    }

    pub fn is_valid(&self) -> bool {
        self.row >= 0 && self.column >= 0
    }

    pub fn row(&self) -> i32 {
        self.row
    }

    pub fn column(&self) -> i32 {
        self.column
    }
}

/// Value returned by `SavedQuickSettingsModel::data`, replacing `QVariant`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ModelValue {
    #[default]
    Invalid,
    String(String),
}

/// Model change notifications corresponding to `QAbstractItemModel` and `SavedQuickSettingsModel` signals.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelEvent {
    BeginMoveRows {
        source_first: i32,
        source_last: i32,
        destination_row: i32,
    },
    EndMoveRows,
    BeginInsertRows {
        first: i32,
        last: i32,
    },
    EndInsertRows,
    BeginRemoveRows {
        first: i32,
        last: i32,
    },
    EndRemoveRows,
    BeginResetModel,
    EndResetModel,
    DataUpdated(Vec<KPluginMetaData>),
}

/// A list model for serving quick settings metadata.
pub struct SavedQuickSettingsModel {
    data: Vec<KPluginMetaData>,
    events: Vec<ModelEvent>,
    data_updated_handlers: Vec<Box<dyn FnMut(Vec<KPluginMetaData>)>>,
}

impl Default for SavedQuickSettingsModel {
    fn default() -> Self {
        Self::new()
    }
}

impl SavedQuickSettingsModel {
    pub fn new() -> Self {
        Self {
            data: Vec::new(),
            events: Vec::new(),
            data_updated_handlers: Vec::new(),
        }
    }

    pub fn data(&self, index: ModelIndex, role: i32) -> ModelValue {
        if !index.is_valid() || index.row() < 0 || (index.row() as usize) >= self.data.len() {
            return ModelValue::Invalid;
        }

        let item = &self.data[index.row() as usize];
        if role == NAME_ROLE {
            ModelValue::String(item.name().to_string())
        } else if role == ICON_ROLE {
            ModelValue::String(item.icon_name().to_string())
        } else if role == ID_ROLE {
            ModelValue::String(item.plugin_id().to_string())
        } else {
            ModelValue::Invalid
        }
    }

    pub fn row_count(&self, _parent: ModelIndex) -> i32 {
        self.data.len() as i32
    }

    pub fn role_names(&self) -> HashMap<i32, String> {
        let mut roles = HashMap::new();
        roles.insert(NAME_ROLE, "name".to_string());
        roles.insert(ID_ROLE, "id".to_string());
        roles.insert(ICON_ROLE, "icon".to_string());
        roles
    }

    pub fn move_row(&mut self, old_index: i32, new_index: i32) {
        let len = self.data.len() as i32;
        if old_index < 0 || old_index >= len || new_index < 0 || new_index >= len {
            return;
        }

        let destination_row = new_index + if old_index < new_index { 1 } else { 0 };
        self.events.push(ModelEvent::BeginMoveRows {
            source_first: old_index,
            source_last: old_index,
            destination_row,
        });

        let item = self.data.remove(old_index as usize);
        self.data.insert(new_index as usize, item);

        self.events.push(ModelEvent::EndMoveRows);
        self.emit_data_updated();
    }

    pub fn insert_row(&mut self, meta_data: KPluginMetaData, index: i32) {
        let clamped_index = index.clamp(0, self.data.len() as i32);
        self.events.push(ModelEvent::BeginInsertRows {
            first: clamped_index,
            last: clamped_index,
        });
        self.data.insert(clamped_index as usize, meta_data);
        self.events.push(ModelEvent::EndInsertRows);

        self.emit_data_updated();
    }

    pub fn take_row(&mut self, index: i32) -> Option<KPluginMetaData> {
        if index < 0 || (index as usize) >= self.data.len() {
            return None;
        }

        self.events.push(ModelEvent::BeginRemoveRows {
            first: index,
            last: index,
        });
        let tmp = self.data.remove(index as usize);
        self.events.push(ModelEvent::EndRemoveRows);

        self.emit_data_updated();

        Some(tmp)
    }

    pub fn remove_row(&mut self, index: i32) {
        if index < 0 || (index as usize) >= self.data.len() {
            return;
        }

        self.events.push(ModelEvent::BeginRemoveRows {
            first: index,
            last: index,
        });
        self.data.remove(index as usize);
        self.events.push(ModelEvent::EndRemoveRows);

        self.emit_data_updated();
    }

    pub fn list(&self) -> &[KPluginMetaData] {
        &self.data
    }

    pub fn update_data(&mut self, data: Vec<KPluginMetaData>) {
        if self.data == data {
            return;
        }

        self.events.push(ModelEvent::BeginResetModel);
        self.data = data;
        self.events.push(ModelEvent::EndResetModel);
        self.emit_data_updated();
    }

    pub fn take_events(&mut self) -> Vec<ModelEvent> {
        std::mem::take(&mut self.events)
    }

    pub fn on_data_updated<F>(&mut self, handler: F)
    where
        F: FnMut(Vec<KPluginMetaData>) + 'static,
    {
        self.data_updated_handlers.push(Box::new(handler));
    }

    fn emit_data_updated(&mut self) {
        self.events.push(ModelEvent::DataUpdated(self.data.clone()));
        for handler in &mut self.data_updated_handlers {
            handler(self.data.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn crud_and_roles() {
        let mut model = SavedQuickSettingsModel::new();
        let updates = Rc::new(RefCell::new(0usize));
        let updates_clone = Rc::clone(&updates);
        model.on_data_updated(move |_| {
            *updates_clone.borrow_mut() += 1;
        });

        let wifi = KPluginMetaData::new(
            "Wi-Fi",
            "org.kde.plasma.quicksetting.wifi",
            "network-wireless",
        );
        let bt = KPluginMetaData::new(
            "Bluetooth",
            "org.kde.plasma.quicksetting.bluetooth",
            "preferences-system-bluetooth",
        );

        model.insert_row(wifi.clone(), 0);
        model.insert_row(bt.clone(), 1);
        assert_eq!(model.row_count(ModelIndex::invalid()), 2);
        assert_eq!(
            model.data(ModelIndex::new(0, 0), NAME_ROLE),
            ModelValue::String("Wi-Fi".to_string())
        );
        assert_eq!(
            model.data(ModelIndex::new(1, 0), ID_ROLE),
            ModelValue::String("org.kde.plasma.quicksetting.bluetooth".to_string())
        );
        assert_eq!(
            model.data(ModelIndex::new(0, 0), ICON_ROLE),
            ModelValue::String("network-wireless".to_string())
        );
        assert_eq!(
            model.data(ModelIndex::new(5, 0), NAME_ROLE),
            ModelValue::Invalid
        );

        let roles = model.role_names();
        assert_eq!(roles.get(&NAME_ROLE).map(String::as_str), Some("name"));
        assert_eq!(roles.get(&ID_ROLE).map(String::as_str), Some("id"));
        assert_eq!(roles.get(&ICON_ROLE).map(String::as_str), Some("icon"));

        model.move_row(0, 1);
        assert_eq!(model.list(), &[bt.clone(), wifi.clone()]);

        assert_eq!(model.take_row(0), Some(bt));
        assert_eq!(model.list(), &[wifi.clone()]);

        model.remove_row(0);
        assert!(model.list().is_empty());

        model.update_data(vec![wifi.clone()]);
        model.update_data(vec![wifi]);
        assert_eq!(*updates.borrow(), 6);
    }
}
