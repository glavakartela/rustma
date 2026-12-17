// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2022-2023 Devin Lin &lt;devin@kde.org&gt;
// SPDX-License-Identifier: GPL-2.0-or-later

//! Folio application-folder data and grid model.
//!
//! The original model depends on KDE's KService lookup, QObject signals, and
//! Folio's HomeScreenState. In this crate the KDE app data is represented by
//! `applicationlistmodel::FolioApplication`, and geometry is supplied through
//! `FolderLayoutState`. `None` entries represent the original empty/ghost
//! delegate used while dragging.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::containments_homescreens_folio_applicationlistmodel::{FolioApplication, FolioDelegate};

pub const DELEGATE_ROLE: i32 = 257;
pub const COLUMN_INDEX_ROLE: i32 = 258;
pub const ROW_INDEX_ROLE: i32 = 259;
pub const PAGE_INDEX_ROLE: i32 = 260;

/// Geometry inputs consumed by the original FolderModel, read from
/// `HomeScreenState` there.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FolderLayoutState {
    pub view_width: f64,
    pub view_height: f64,
    pub folder_page_width: f64,
    pub folder_page_height: f64,
    pub folder_page_content_width: f64,
    pub folder_page_content_height: f64,
    pub page_cell_width: f64,
    pub page_cell_height: f64,
    pub grid_length: i32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PointF {
    pub x: f64,
    pub y: f64,
}

impl PointF {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}

/// Persistent representation matching `FolioApplicationFolder::toJson`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FolderJson {
    pub folder_type: String,
    pub name: String,
    pub apps: Vec<String>,
}

impl FolderJson {
    pub fn new(name: impl Into<String>, apps: Vec<String>) -> Self {
        Self {
            folder_type: "folder".to_owned(),
            name: name.into(),
            apps,
        }
    }
}

/// One row in the folder. `None` is the empty drag-and-drop placeholder.
#[derive(Clone, Debug)]
pub struct ApplicationDelegate {
    pub delegate: Option<FolioDelegate>,
    pub column_index: i32,
    pub row_index: i32,
    pub page_index: i32,
}

impl ApplicationDelegate {
    fn new(delegate: Option<FolioDelegate>) -> Self {
        Self {
            delegate,
            column_index: 0,
            row_index: 0,
            page_index: 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelEvent {
    RowsAboutToBeInserted {
        first: usize,
        last: usize,
    },
    RowsInserted {
        first: usize,
        last: usize,
    },
    RowsAboutToBeRemoved {
        first: usize,
        last: usize,
    },
    RowsRemoved {
        first: usize,
        last: usize,
    },
    RowsMoved {
        from: usize,
        to: usize,
    },
    DataChanged {
        first: usize,
        last: usize,
        roles: Vec<i32>,
    },
    NumberOfPagesChanged,
    NameChanged,
    ApplicationsChanged,
    ApplicationsReset,
    SaveRequested,
}

#[derive(Clone, Debug)]
pub enum ModelValue {
    Invalid,
    Delegate(FolioDelegate),
    Integer(i32),
}

/// List-model equivalent for an application folder.
pub struct ApplicationFolderModel {
    delegates: Vec<ApplicationDelegate>,
    layout: FolderLayoutState,
    events: Vec<ModelEvent>,
}

impl ApplicationFolderModel {
    pub fn new(layout: FolderLayoutState) -> Self {
        Self {
            delegates: Vec::new(),
            layout,
            events: Vec::new(),
        }
    }

    pub fn row_count(&self, parent_is_valid: bool) -> i32 {
        if parent_is_valid {
            0
        } else {
            i32::try_from(self.delegates.len()).unwrap_or(i32::MAX)
        }
    }

    pub fn data(&self, row: i32, role: i32) -> ModelValue {
        if row < 0 {
            return ModelValue::Invalid;
        }
        let Some(entry) = self.delegates.get(row as usize) else {
            return ModelValue::Invalid;
        };
        match role {
            DELEGATE_ROLE => entry
                .delegate
                .clone()
                .map_or(ModelValue::Invalid, ModelValue::Delegate),
            COLUMN_INDEX_ROLE => ModelValue::Integer(entry.column_index),
            ROW_INDEX_ROLE => ModelValue::Integer(entry.row_index),
            PAGE_INDEX_ROLE => ModelValue::Integer(entry.page_index),
            _ => ModelValue::Invalid,
        }
    }

    pub fn role_names(&self) -> HashMap<i32, String> {
        HashMap::from([
            (DELEGATE_ROLE, "delegate".to_owned()),
            (COLUMN_INDEX_ROLE, "columnIndex".to_owned()),
            (ROW_INDEX_ROLE, "rowIndex".to_owned()),
            (PAGE_INDEX_ROLE, "pageIndex".to_owned()),
        ])
    }

    pub fn delegates(&self) -> &[ApplicationDelegate] {
        &self.delegates
    }

    pub fn get_delegate(&self, index: i32) -> Option<FolioDelegate> {
        if index < 0 {
            return None;
        }
        self.delegates.get(index as usize)?.delegate.clone()
    }

    pub fn take_events(&mut self) -> Vec<ModelEvent> {
        std::mem::take(&mut self.events)
    }

    pub fn set_layout_state(&mut self, layout: FolderLayoutState) {
        self.layout = layout;
        self.evaluate_delegate_indexes(true);
    }

    pub fn move_entry(&mut self, from_row: i32, to_row: i32) {
        let length = self.delegates.len();
        if from_row < 0
            || to_row < 0
            || from_row as usize >= length
            || to_row as usize >= length
            || from_row == to_row
        {
            return;
        }

        let from = from_row as usize;
        let to = to_row as usize;
        let entry = self.delegates.remove(from);
        self.delegates.insert(to, entry);
        self.events.push(ModelEvent::RowsMoved { from, to });
        self.evaluate_delegate_indexes(true);
        self.emit_folder_changed();
    }

    pub fn can_add_delegate(&self, delegate: Option<&FolioDelegate>, index: i32) -> bool {
        index >= 0 && index as usize <= self.delegates.len() && delegate.is_some()
    }

    pub fn add_delegate(&mut self, delegate: Option<FolioDelegate>, index: i32) -> bool {
        if !self.can_add_delegate(delegate.as_ref(), index) {
            return false;
        }
        let index = index as usize;
        if index == self.delegates.len() {
            self.events.push(ModelEvent::RowsAboutToBeInserted {
                first: index,
                last: index,
            });
            self.delegates.push(ApplicationDelegate::new(delegate));
            self.evaluate_delegate_indexes(false);
            self.events.push(ModelEvent::RowsInserted {
                first: index,
                last: index,
            });
        } else if self.delegates[index].delegate.is_none() {
            if let Some(delegate) = delegate {
                self.replace_ghost_entry(delegate);
            }
        } else {
            self.events.push(ModelEvent::RowsAboutToBeInserted {
                first: index,
                last: index,
            });
            self.delegates
                .insert(index, ApplicationDelegate::new(delegate));
            self.evaluate_delegate_indexes(false);
            self.events.push(ModelEvent::RowsInserted {
                first: index,
                last: index,
            });
        }

        self.evaluate_delegate_indexes(true);
        self.emit_folder_changed();
        true
    }

    pub fn remove_delegate(&mut self, index: i32) {
        if index < 0 || index as usize >= self.delegates.len() {
            return;
        }
        let index = index as usize;
        self.events.push(ModelEvent::RowsAboutToBeRemoved {
            first: index,
            last: index,
        });
        self.delegates.remove(index);
        self.events.push(ModelEvent::RowsRemoved {
            first: index,
            last: index,
        });
        self.evaluate_delegate_indexes(true);
        self.emit_folder_changed();
    }

    pub fn get_delegate_position(&self, index: i32) -> PointF {
        let Some(delegate) = usize::try_from(index)
            .ok()
            .and_then(|index| self.delegates.get(index))
        else {
            return PointF::new(0.0, 0.0);
        };
        let grid = self.num_grid_length_on_page();
        if grid == 0 {
            return PointF::new(0.0, 0.0);
        }
        let page_content_size = self.layout.folder_page_content_width;
        let cell_size = (page_content_size / f64::from(grid)) as i32;
        let top_margin = self.vertical_page_margin();
        let left_margin = self.horizontal_page_margin();
        let cell_width_recenter = (f64::from(cell_size) - self.layout.page_cell_width) / 2.0;
        let cell_height_recenter = (f64::from(cell_size) - self.layout.page_cell_height) / 2.0;
        PointF::new(
            cell_width_recenter
                + left_margin
                + f64::from(delegate.column_index) * f64::from(cell_size),
            cell_height_recenter
                + top_margin
                + f64::from(delegate.row_index) * f64::from(cell_size),
        )
    }

    pub fn get_ghost_entry_position(&self) -> i32 {
        self.delegates
            .iter()
            .position(|entry| entry.delegate.is_none())
            .and_then(|index| i32::try_from(index).ok())
            .unwrap_or(-1)
    }

    pub fn set_ghost_entry(&mut self, mut index: i32) {
        let mut ghost = None;
        let mut cursor = 0;
        while cursor < self.delegates.len() {
            if self.delegates[cursor].delegate.is_none() {
                ghost = self.delegates.remove(cursor).delegate;
                self.events.push(ModelEvent::RowsAboutToBeRemoved {
                    first: cursor,
                    last: cursor,
                });
                self.events.push(ModelEvent::RowsRemoved {
                    first: cursor,
                    last: cursor,
                });
                self.evaluate_delegate_indexes(true);
                self.emit_folder_changed();
                if index > cursor as i32 {
                    index -= 1;
                }
            } else {
                cursor += 1;
            }
        }
        let insertion = index.clamp(0, i32::try_from(self.delegates.len()).unwrap_or(i32::MAX));
        self.insert_entry(ApplicationDelegate::new(ghost), insertion as usize);
    }

    pub fn replace_ghost_entry(&mut self, delegate: FolioDelegate) {
        if let Some((index, entry)) = self
            .delegates
            .iter_mut()
            .enumerate()
            .find(|(_, entry)| entry.delegate.is_none())
        {
            entry.delegate = Some(delegate);
            self.events.push(ModelEvent::DataChanged {
                first: index,
                last: index,
                roles: vec![DELEGATE_ROLE],
            });
        }
    }

    pub fn delete_ghost_entry(&mut self) {
        let mut index = 0;
        while index < self.delegates.len() {
            if self.delegates[index].delegate.is_none() {
                self.remove_delegate(index as i32);
            } else {
                index += 1;
            }
        }
    }

    pub fn drop_insert_position(&self, page: i32, x: f64, y: f64) -> i32 {
        let grid = self.num_grid_length_on_page();
        if grid <= 0 {
            return 0;
        }
        let page_content_width = self.layout.folder_page_content_width;
        let cell_size = page_content_width / f64::from(grid);
        let row = ((y - self.top_margin_from_screen_edge()) / cell_size) as i32;
        let row = row.clamp(0, grid);
        let left_margin = self.left_margin_from_screen_edge();
        let left_column = ((0.0_f64).max(x - left_margin) / cell_size) as i32;
        let left_column = left_column.min(grid - 1);
        let left_column_position = f64::from(left_column) * cell_size + left_margin;
        let mut column = left_column + 1;
        if x < left_column_position + cell_size * 0.5 || left_column == grid - 1 {
            column = left_column;
        }
        let position = page
            .saturating_mul(grid)
            .saturating_mul(grid)
            .saturating_add(row.saturating_mul(grid))
            .saturating_add(column);
        position.clamp(0, i32::try_from(self.delegates.len()).unwrap_or(i32::MAX))
    }

    pub fn is_drop_position_outside(&self, x: f64, y: f64) -> bool {
        x < self.left_margin_from_screen_edge()
            || x > self.layout.view_width - self.left_margin_from_screen_edge()
            || y < self.top_margin_from_screen_edge()
            || y > self.layout.view_height - self.top_margin_from_screen_edge()
    }

    pub fn left_margin_from_screen_edge(&self) -> f64 {
        (self.layout.view_width - self.layout.folder_page_width) / 2.0
            + self.horizontal_page_margin()
    }

    pub fn top_margin_from_screen_edge(&self) -> f64 {
        (self.layout.view_height - self.layout.folder_page_height) / 2.0
            + self.vertical_page_margin()
    }

    pub fn num_total_pages(&self) -> i32 {
        let grid = self.num_grid_length_on_page();
        if grid <= 0 || self.delegates.is_empty() {
            return 0;
        }
        let per_page = i64::from(grid) * i64::from(grid);
        ((self.delegates.len() as f64) / per_page as f64).ceil() as i32
    }

    fn insert_entry(&mut self, entry: ApplicationDelegate, index: usize) {
        if index == self.delegates.len() {
            self.events.push(ModelEvent::RowsAboutToBeInserted {
                first: index,
                last: index,
            });
            self.delegates.push(entry);
            self.evaluate_delegate_indexes(false);
            self.events.push(ModelEvent::RowsInserted {
                first: index,
                last: index,
            });
        } else {
            self.events.push(ModelEvent::RowsAboutToBeInserted {
                first: index,
                last: index,
            });
            self.delegates.insert(index, entry);
            self.evaluate_delegate_indexes(false);
            self.events.push(ModelEvent::RowsInserted {
                first: index,
                last: index,
            });
        }
        self.evaluate_delegate_indexes(true);
        self.emit_folder_changed();
    }

    fn evaluate_delegate_indexes(&mut self, emit_data_changed: bool) {
        let rows = self.num_grid_length_on_page();
        let columns = rows;
        let num_delegates = self.delegates.len();
        let mut index = 0_usize;
        let mut page = 0_i32;
        while index < num_delegates {
            let previous_index = index;
            for row in 0..rows.max(0) {
                for column in 0..columns.max(0) {
                    if index >= num_delegates {
                        break;
                    }
                    self.delegates[index].column_index = column;
                    self.delegates[index].row_index = row;
                    self.delegates[index].page_index = page;
                    index += 1;
                }
                if index >= num_delegates {
                    break;
                }
            }
            if previous_index == index {
                break;
            }
            page += 1;
        }

        if emit_data_changed {
            let last = num_delegates.saturating_sub(1);
            for role in [COLUMN_INDEX_ROLE, ROW_INDEX_ROLE, PAGE_INDEX_ROLE] {
                self.events.push(ModelEvent::DataChanged {
                    first: 0,
                    last,
                    roles: vec![role],
                });
            }
        }
        self.events.push(ModelEvent::NumberOfPagesChanged);
    }

    fn num_grid_length_on_page(&self) -> i32 {
        self.layout.grid_length
    }

    fn horizontal_page_margin(&self) -> f64 {
        (self.layout.folder_page_width - self.layout.folder_page_content_width) / 2.0
    }

    fn vertical_page_margin(&self) -> f64 {
        (self.layout.folder_page_height - self.layout.folder_page_content_height) / 2.0
    }

    fn emit_folder_changed(&mut self) {
        self.events.push(ModelEvent::ApplicationsChanged);
        self.events.push(ModelEvent::SaveRequested);
    }
}

/// Folio folder properties and its list model.
pub struct FolioApplicationFolder {
    name: String,
    applications: ApplicationFolderModel,
}

impl FolioApplicationFolder {
    pub fn new(name: impl Into<String>, layout: FolderLayoutState) -> Self {
        Self {
            name: name.into(),
            applications: ApplicationFolderModel::new(layout),
        }
    }

    /// Load folder apps through the caller's real application-service resolver.
    /// Missing storage IDs are ignored, as in the KDE `KService` lookup.
    pub fn from_json_with<F>(json: &FolderJson, layout: FolderLayoutState, mut resolve: F) -> Self
    where
        F: FnMut(&str) -> Option<FolioApplication>,
    {
        let mut folder = Self::new(json.name.clone(), layout);
        for storage_id in &json.apps {
            if let Some(application) = resolve(storage_id) {
                let delegate = FolioDelegate::new(application);
                let next = i32::try_from(folder.applications.delegates.len()).unwrap_or(i32::MAX);
                folder.applications.add_delegate(Some(delegate), next);
            }
        }
        folder
    }

    pub fn to_json(&self) -> FolderJson {
        let apps = self
            .applications
            .delegates
            .iter()
            .filter_map(|entry| entry.delegate.as_ref())
            .filter_map(|delegate| {
                let application = delegate.application();
                application
                    .lock()
                    .ok()
                    .map(|application| application.storage_id().to_owned())
            })
            .collect();
        FolderJson::new(self.name.clone(), apps)
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn set_name(&mut self, name: impl Into<String>) {
        self.name = name.into();
        self.applications.events.push(ModelEvent::NameChanged);
        self.applications.events.push(ModelEvent::SaveRequested);
    }

    pub fn app_previews(&self) -> Vec<Arc<Mutex<FolioApplication>>> {
        self.applications
            .delegates
            .iter()
            .take(4)
            .filter_map(|entry| entry.delegate.as_ref())
            .map(FolioDelegate::application)
            .collect()
    }

    pub fn applications(&self) -> &ApplicationFolderModel {
        &self.applications
    }

    pub fn applications_mut(&mut self) -> &mut ApplicationFolderModel {
        &mut self.applications
    }

    pub fn set_applications(&mut self, applications: Vec<FolioApplication>) {
        self.applications.delegates.clear();
        for application in applications {
            self.applications
                .delegates
                .push(ApplicationDelegate::new(Some(FolioDelegate::new(
                    application,
                ))));
        }
        self.applications.evaluate_delegate_indexes(true);
        self.applications
            .events
            .push(ModelEvent::ApplicationsChanged);
        self.applications.events.push(ModelEvent::ApplicationsReset);
        self.applications.events.push(ModelEvent::SaveRequested);
    }

    pub fn move_entry(&mut self, from_row: i32, to_row: i32) {
        self.applications.move_entry(from_row, to_row);
    }

    pub fn add_delegate(&mut self, delegate: FolioDelegate, row: i32) -> bool {
        self.applications.add_delegate(Some(delegate), row)
    }

    pub fn remove_delegate(&mut self, row: i32) {
        self.applications.remove_delegate(row);
    }

    pub fn drop_insert_position(&self, page: i32, x: f64, y: f64) -> i32 {
        self.applications.drop_insert_position(page, x, y)
    }

    pub fn is_drop_position_outside(&self, x: f64, y: f64) -> bool {
        self.applications.is_drop_position_outside(x, y)
    }
}
