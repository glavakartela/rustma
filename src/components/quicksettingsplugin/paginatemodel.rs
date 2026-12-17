/*
// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
 *   SPDX-FileCopyrightText: 2014 Aleix Pol Gonzalez <aleixpol@blue-systems.com>
 *
 *   SPDX-License-Identifier: LGPL-2.0-or-later
 */

use std::collections::HashMap;
use std::sync::Arc;

/// The model index operations used by PaginateModel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModelIndex {
    pub row: i32,
    pub column: i32,
    pub parent_valid: bool,
    pub valid: bool,
}

impl ModelIndex {
    pub const fn invalid() -> Self {
        Self {
            row: -1,
            column: -1,
            parent_valid: false,
            valid: false,
        }
    }

    pub const fn new(row: i32, column: i32) -> Self {
        Self {
            row,
            column,
            parent_valid: false,
            valid: true,
        }
    }

    pub const fn with_parent(row: i32, column: i32) -> Self {
        Self {
            row,
            column,
            parent_valid: true,
            valid: true,
        }
    }
}

/// A simplified QVariant value returned by a source model.
#[derive(Clone, Debug, PartialEq)]
pub enum ModelValue {
    Invalid,
    Bool(bool),
    Integer(i64),
    Float(f64),
    String(String),
    Bytes(Vec<u8>),
}

/// Source-model interface consumed by PaginateModel.
pub trait SourceModel: Send + Sync {
    fn row_count(&self) -> i32;

    fn role_names(&self) -> HashMap<i32, String> {
        HashMap::new()
    }

    fn data(&self, index: ModelIndex, role: i32) -> ModelValue;

    fn index(&self, row: i32, column: i32) -> ModelIndex {
        if row >= 0 && row < self.row_count() && column >= 0 {
            ModelIndex::new(row, column)
        } else {
            ModelIndex::invalid()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Orientation {
    Horizontal,
    Vertical,
}

/// Model notifications corresponding to QAbstractItemModel's begin/end calls
/// and PaginateModel's Qt property signals.
#[derive(Clone, Debug, PartialEq)]
pub enum ModelEvent {
    BeginReset,
    EndReset,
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
    DataChanged {
        top_left: ModelIndex,
        bottom_right: ModelIndex,
        roles: Vec<i32>,
    },
    HeaderDataChanged {
        orientation: Orientation,
        first: i32,
        last: i32,
    },
    PageSizeChanged,
    FirstItemChanged,
    SourceModelChanged,
    PageCountChanged,
    StaticRowCountChanged,
}

/// Rust counterpart of the Qt PaginateModel list-model proxy.
///
/// The source model's structural notifications are passed to the corresponding
/// `source_*` methods, which record the proxy notifications in `events`.
pub struct PaginateModel {
    first_item: i32,
    page_size: i32,
    source_model: Option<Arc<dyn SourceModel>>,
    has_static_row_count: bool,
    events: Vec<ModelEvent>,
}

impl Default for PaginateModel {
    fn default() -> Self {
        Self::new()
    }
}

impl PaginateModel {
    pub fn new() -> Self {
        Self {
            first_item: 0,
            page_size: 0,
            source_model: None,
            has_static_row_count: false,
            events: Vec::new(),
        }
    }

    pub fn take_events(&mut self) -> Vec<ModelEvent> {
        std::mem::take(&mut self.events)
    }

    pub fn page_size(&self) -> i32 {
        self.page_size
    }

    pub fn set_page_size(&mut self, count: i32) {
        // Negative sizes make row insertions/removals invalid.
        let count = count.max(0);
        if count == self.page_size {
            return;
        }

        let old_size = self.rows_by_page_size(self.page_size);
        let new_size = self.rows_by_page_size(count);
        let difference = new_size - old_size;
        if difference == 0 {
            self.page_size = count;
        } else if difference > 0 {
            self.events.push(ModelEvent::BeginInsertRows {
                first: old_size,
                last: old_size + difference - 1,
            });
            self.page_size = count;
            self.events.push(ModelEvent::EndInsertRows);
        } else {
            self.events.push(ModelEvent::BeginRemoveRows {
                first: old_size + difference,
                last: old_size - 1,
            });
            self.page_size = count;
            self.events.push(ModelEvent::EndRemoveRows);
        }
        self.events.push(ModelEvent::PageSizeChanged);
    }

    pub fn first_item(&self) -> i32 {
        self.first_item
    }

    pub fn set_first_item(&mut self, row: i32) {
        let source_row_count = self
            .source_model
            .as_ref()
            .expect("set_first_item requires a source model")
            .row_count();
        assert!(row >= 0 && row < source_row_count);
        if row != self.first_item {
            self.events.push(ModelEvent::BeginReset);
            self.first_item = row;
            self.events.push(ModelEvent::EndReset);
            self.events.push(ModelEvent::FirstItemChanged);
        }
    }

    /// Convenience value matching the source's `firstItem + rowCount()`.
    pub fn last_item(&self) -> i32 {
        self.first_item + self.row_count(ModelIndex::invalid())
    }

    pub fn source_model(&self) -> Option<Arc<dyn SourceModel>> {
        self.source_model.clone()
    }

    pub fn set_source_model(&mut self, model: Option<Arc<dyn SourceModel>>) {
        let unchanged = match (&self.source_model, &model) {
            (None, None) => true,
            (Some(current), Some(next)) => Arc::ptr_eq(current, next),
            _ => false,
        };
        if unchanged {
            return;
        }

        self.events.push(ModelEvent::BeginReset);
        self.source_model = model;
        self.events.push(ModelEvent::EndReset);
        self.events.push(ModelEvent::SourceModelChanged);
    }

    pub fn role_names(&self) -> HashMap<i32, String> {
        self.source_model
            .as_ref()
            .map_or_else(HashMap::new, |model| model.role_names())
    }

    fn rows_by_page_size(&self, size: i32) -> i32 {
        if self.has_static_row_count {
            size.max(0)
        } else {
            self.source_model.as_ref().map_or(0, |model| {
                (model.row_count() - self.first_item).min(size).max(0)
            })
        }
    }

    fn own_index(&self, row: i32, column: i32) -> ModelIndex {
        if row >= 0 && row < self.row_count(ModelIndex::invalid()) && column == 0 {
            ModelIndex::new(row, column)
        } else {
            ModelIndex::invalid()
        }
    }

    pub fn row_count(&self, parent: ModelIndex) -> i32 {
        if parent.valid {
            0
        } else {
            self.rows_by_page_size(self.page_size)
        }
    }

    pub fn map_to_source(&self, index: ModelIndex) -> ModelIndex {
        let Some(model) = self.source_model.as_ref() else {
            return ModelIndex::invalid();
        };
        model.index(index.row + self.first_item, index.column)
    }

    pub fn map_from_source(&self, index: ModelIndex) -> ModelIndex {
        assert!(self.source_model.is_some());
        if self.source_model.is_none() || !index.valid {
            return ModelIndex::invalid();
        }

        let row = index.row - self.first_item;
        self.own_index(row, index.column)
    }

    pub fn data(&self, index: ModelIndex, role: i32) -> ModelValue {
        let Some(model) = self.source_model.as_ref() else {
            return ModelValue::Invalid;
        };
        model.data(self.map_to_source(index), role)
    }

    pub fn current_page(&self) -> i32 {
        if self.page_size == 0 {
            0
        } else {
            self.first_item / self.page_size
        }
    }

    pub fn page_count(&self) -> i32 {
        let Some(model) = self.source_model.as_ref() else {
            return 0;
        };
        if self.page_size == 0 {
            return 0;
        }

        let row_count = model.row_count();
        let exact_page = i32::from(row_count % self.page_size == 0);
        (((row_count as f32) / (self.page_size as f32)).ceil() as i32 - exact_page).max(1)
    }

    pub fn has_static_row_count(&self) -> bool {
        self.has_static_row_count
    }

    pub fn set_static_row_count(&mut self, value: bool) {
        if value == self.has_static_row_count {
            return;
        }
        self.events.push(ModelEvent::BeginReset);
        self.has_static_row_count = value;
        self.events.push(ModelEvent::EndReset);
        self.events.push(ModelEvent::StaticRowCountChanged);
    }

    pub fn first_page(&mut self) {
        self.set_first_item(0);
    }

    pub fn next_page(&mut self) {
        self.set_first_item(self.first_item + self.page_size);
    }

    pub fn previous_page(&mut self) {
        self.set_first_item(self.first_item - self.page_size);
    }

    pub fn last_page(&mut self) {
        self.set_first_item((self.page_count() - 1) * self.page_size);
    }

    fn is_interval_valid(&self, parent: ModelIndex, start: i32, _end: i32) -> bool {
        !parent.valid && start <= self.last_item()
    }

    fn can_size_change(&self) -> bool {
        !self.has_static_row_count && self.current_page() == self.page_count() - 1
    }

    pub fn source_rows_about_to_be_inserted(&mut self, parent: ModelIndex, start: i32, end: i32) {
        if !self.is_interval_valid(parent, start, end) {
            return;
        }

        if self.can_size_change() {
            let new_start = (start - self.first_item).max(0);
            let inserted_count = (end - start).min(self.page_size - new_start - 1);
            self.events.push(ModelEvent::BeginInsertRows {
                first: new_start,
                last: new_start + inserted_count,
            });
        } else {
            self.events.push(ModelEvent::BeginReset);
        }
    }

    pub fn source_rows_inserted(&mut self, parent: ModelIndex, start: i32, end: i32) {
        if self.is_interval_valid(parent, start, end) {
            if self.can_size_change() {
                self.events.push(ModelEvent::EndInsertRows);
            } else {
                self.events.push(ModelEvent::EndReset);
            }
        }
        // Qt connects pageCountChanged directly to rowsInserted, regardless of
        // whether the proxy's structural-change slot accepts this interval.
        self.events.push(ModelEvent::PageCountChanged);
    }

    pub fn source_rows_about_to_be_removed(&mut self, parent: ModelIndex, start: i32, end: i32) {
        if !self.is_interval_valid(parent, start, end) {
            return;
        }

        if self.can_size_change() {
            let removed_count = end - start;
            let new_start = (start - self.first_item).max(0);
            self.events.push(ModelEvent::BeginRemoveRows {
                first: new_start,
                last: new_start + removed_count,
            });
        } else {
            self.events.push(ModelEvent::BeginReset);
        }
    }

    pub fn source_rows_removed(&mut self, parent: ModelIndex, start: i32, end: i32) {
        if self.is_interval_valid(parent, start, end) {
            if self.can_size_change() {
                self.events.push(ModelEvent::EndRemoveRows);
            } else {
                self.events.push(ModelEvent::EndReset);
            }
        }
        self.events.push(ModelEvent::PageCountChanged);
    }

    pub fn source_rows_about_to_be_moved(&mut self) {
        self.events.push(ModelEvent::BeginReset);
    }

    pub fn source_rows_moved(&mut self) {
        self.events.push(ModelEvent::EndReset);
    }

    pub fn source_columns_about_to_be_inserted(&mut self, parent: ModelIndex, start: i32) {
        if !parent.valid && start == 0 {
            self.events.push(ModelEvent::BeginReset);
        }
    }

    pub fn source_columns_inserted(&mut self, parent: ModelIndex, start: i32) {
        if !parent.valid && start == 0 {
            self.events.push(ModelEvent::EndReset);
        }
    }

    pub fn source_columns_about_to_be_removed(&mut self, parent: ModelIndex, start: i32) {
        if !parent.valid && start == 0 {
            self.events.push(ModelEvent::BeginReset);
        }
    }

    pub fn source_columns_removed(&mut self, parent: ModelIndex, start: i32) {
        if !parent.valid && start == 0 {
            self.events.push(ModelEvent::EndReset);
        }
    }

    pub fn source_columns_about_to_be_moved(&mut self) {
        self.events.push(ModelEvent::BeginReset);
    }

    pub fn source_columns_moved(&mut self) {
        self.events.push(ModelEvent::EndReset);
    }

    pub fn source_data_changed(
        &mut self,
        top_left: ModelIndex,
        bottom_right: ModelIndex,
        roles: &[i32],
    ) {
        if top_left.parent_valid
            || bottom_right.row < self.first_item
            || top_left.row > self.last_item()
        {
            return;
        }

        let mut mapped_top = self.map_from_source(top_left);
        let mut mapped_bottom = self.map_from_source(bottom_right);
        if !mapped_top.valid {
            mapped_top = self.own_index(0, 0);
        }
        if !mapped_bottom.valid {
            mapped_bottom = self.own_index(self.row_count(ModelIndex::invalid()) - 1, 0);
        }
        self.events.push(ModelEvent::DataChanged {
            top_left: mapped_top,
            bottom_right: mapped_bottom,
            roles: roles.to_vec(),
        });
    }

    pub fn source_header_data_changed(&mut self, orientation: Orientation, first: i32, _last: i32) {
        if first == 0 {
            self.events.push(ModelEvent::HeaderDataChanged {
                orientation,
                first: 0,
                last: 0,
            });
        }
    }

    pub fn source_model_about_to_be_reset(&mut self) {
        self.events.push(ModelEvent::BeginReset);
    }

    pub fn source_model_reset(&mut self) {
        self.events.push(ModelEvent::EndReset);
        self.events.push(ModelEvent::PageCountChanged);
    }
}
