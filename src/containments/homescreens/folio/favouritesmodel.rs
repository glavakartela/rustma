// DEPS: serde_json = "1"
// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2023 Devin Lin &lt;devin@kde.org&gt;
// SPDX-License-Identifier: GPL-2.0-or-later

use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};

use serde_json::{Map, Value};

use crate::containments_homescreens_folio_foliodelegate::{
    FolioDelegate, FolioDelegatePtr, Type as DelegateType,
};

pub const DELEGATE_ROLE: i32 = 257;

#[derive(Clone)]
pub struct FavouritesDelegate {
    pub delegate: FolioDelegatePtr,
    pub x_position: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FavouritesBarLocation {
    #[default]
    Bottom,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FavouritesLayoutState {
    pub location: FavouritesBarLocation,
    pub page_rows: i32,
    pub page_columns: i32,
    pub view_width: f64,
    pub view_height: f64,
    pub view_top_padding: f64,
    pub view_bottom_padding: f64,
    pub view_left_padding: f64,
    pub view_right_padding: f64,
    pub page_width: f64,
    pub page_height: f64,
    pub page_cell_width: f64,
    pub page_cell_height: f64,
    pub favourites_bar_width: f64,
    pub favourites_bar_height: f64,
    pub favourites_bar_distance_from_edge: f64,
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModelIndex {
    row: i32,
    column: i32,
    valid: bool,
}

impl ModelIndex {
    pub const fn invalid() -> Self {
        Self {
            row: -1,
            column: -1,
            valid: false,
        }
    }

    pub const fn new(row: i32, column: i32) -> Self {
        Self {
            row,
            column,
            valid: row >= 0 && column >= 0,
        }
    }

    pub const fn is_valid(self) -> bool {
        self.valid
    }

    pub const fn row(self) -> i32 {
        self.row
    }

    pub const fn column(self) -> i32 {
        self.column
    }
}

#[derive(Clone)]
pub enum ModelValue {
    Invalid,
    Delegate(FolioDelegatePtr),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelEvent {
    RowsAboutToBeInserted { first: usize, last: usize },
    RowsInserted { first: usize, last: usize },
    RowsAboutToBeRemoved { first: usize, last: usize },
    RowsRemoved { first: usize, last: usize },
    RowsMoved { from: usize, destination: usize },
    DataChanged { row: usize, roles: Vec<i32> },
    ModelAboutToBeReset,
    ModelReset,
    SaveRequested,
}

/// Host integration for the parent HomeScreen. It supplies the real display state,
/// persistence, delegate JSON conversion, and application-removal notification.
pub trait FavouritesModelContext: Send + Sync + 'static {
    fn layout_state(&self) -> FavouritesLayoutState;
    fn favourites_json(&self) -> String;
    fn set_favourites_json(&self, json: &str);
    fn delegate_from_json(&self, object: &Map<String, Value>) -> Option<FolioDelegatePtr>;
    // The handler holds a `Weak` back into the model, whose delegates contain
    // UI objects (`Applet`, `FnMut` callbacks) that are not `Send`/`Sync`.
    fn on_application_removed(&self, handler: Box<dyn FnMut(String)>);
}

type SaveHandler = Box<dyn FnMut() + Send + 'static>;

struct FavouritesModelInner {
    delegates: Vec<FavouritesDelegate>,
    layout: FavouritesLayoutState,
    context: Option<Arc<dyn FavouritesModelContext>>,
    events: Vec<ModelEvent>,
    save_handlers: Vec<SaveHandler>,
}

#[derive(Clone)]
pub struct FavouritesModel {
    inner: Arc<Mutex<FavouritesModelInner>>,
}

impl Default for FavouritesModel {
    fn default() -> Self {
        Self::new()
    }
}

impl FavouritesModel {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(FavouritesModelInner {
                delegates: Vec::new(),
                layout: FavouritesLayoutState::default(),
                context: None,
                events: Vec::new(),
                save_handlers: Vec::new(),
            })),
        }
    }

    pub fn new_with_context(context: Arc<dyn FavouritesModelContext>) -> Self {
        let model = Self {
            inner: Arc::new(Mutex::new(FavouritesModelInner {
                delegates: Vec::new(),
                layout: context.layout_state(),
                context: Some(Arc::clone(&context)),
                events: Vec::new(),
                save_handlers: Vec::new(),
            })),
        };
        let weak_inner = Arc::downgrade(&model.inner);
        context.on_application_removed(Box::new(move |storage_id| {
            Self::remove_application_from_inner(&weak_inner, &storage_id);
        }));
        model
    }

    pub fn set_layout_state(&mut self, state: FavouritesLayoutState) {
        self.inner.lock().unwrap().layout = state;
    }

    pub fn row_count(&self, _parent: ModelIndex) -> i32 {
        let inner = self.inner.lock().unwrap();
        i32::try_from(inner.delegates.len()).unwrap_or(i32::MAX)
    }

    pub fn data(&self, index: ModelIndex, role: i32) -> ModelValue {
        if !index.is_valid() || role != DELEGATE_ROLE || index.row < 0 {
            return ModelValue::Invalid;
        }
        self.inner
            .lock()
            .unwrap()
            .delegates
            .get(index.row as usize)
            .map(|entry| ModelValue::Delegate(Arc::clone(&entry.delegate)))
            .unwrap_or(ModelValue::Invalid)
    }

    pub fn role_names(&self) -> HashMap<i32, String> {
        HashMap::from([(DELEGATE_ROLE, "delegate".to_owned())])
    }

    pub fn delegates(&self) -> Vec<FavouritesDelegate> {
        self.inner.lock().unwrap().delegates.clone()
    }

    pub fn take_events(&mut self) -> Vec<ModelEvent> {
        std::mem::take(&mut self.inner.lock().unwrap().events)
    }

    pub fn on_save_requested<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.inner
            .lock()
            .unwrap()
            .save_handlers
            .push(Box::new(handler));
    }

    pub fn remove_entry(&mut self, row: i32) {
        let removed = {
            let mut inner = self.inner.lock().unwrap();
            if row < 0 || row as usize >= inner.delegates.len() {
                return;
            }
            let row = row as usize;
            inner.events.push(ModelEvent::RowsAboutToBeRemoved {
                first: row,
                last: row,
            });
            inner.delegates.remove(row);
            inner.events.push(ModelEvent::RowsRemoved {
                first: row,
                last: row,
            });
            true
        };
        if removed {
            self.save();
        }
    }

    pub fn move_entry(&mut self, from_row: i32, to_row: i32) {
        let mut inner = self.inner.lock().unwrap();
        let length = inner.delegates.len();
        if from_row < 0
            || to_row < 0
            || from_row as usize >= length
            || to_row as usize >= length
            || from_row == to_row
        {
            return;
        }

        let from = from_row as usize;
        let mut destination = to_row as usize;
        if destination > from {
            destination += 1;
        }
        inner
            .events
            .push(ModelEvent::RowsMoved { from, destination });
        if destination > from {
            let entry = inner.delegates[from].clone();
            inner.delegates.insert(destination, entry);
            inner.delegates.remove(from);
        } else {
            let entry = inner.delegates.remove(from);
            inner.delegates.insert(destination, entry);
        }
        drop(inner);
        self.save();
    }

    pub fn can_add_entry(&self, row: i32, delegate: Option<&FolioDelegatePtr>) -> bool {
        let inner = self.inner.lock().unwrap();
        delegate.is_some() && row >= 0 && row as usize <= inner.delegates.len()
    }

    pub fn add_entry(&mut self, row: i32, delegate: FolioDelegatePtr) -> bool {
        if !self.can_add_entry(row, Some(&delegate)) {
            return false;
        }

        let mut inner = self.inner.lock().unwrap();
        let row = row as usize;
        if row == inner.delegates.len() {
            inner.events.push(ModelEvent::RowsAboutToBeInserted {
                first: row,
                last: row,
            });
            inner.delegates.push(FavouritesDelegate {
                delegate,
                x_position: 0.0,
            });
            inner.events.push(ModelEvent::RowsInserted {
                first: row,
                last: row,
            });
        } else if inner.delegates[row]
            .delegate
            .lock()
            .unwrap()
            .delegate_type()
            == DelegateType::None
        {
            Self::replace_ghost_in_inner(&mut inner, delegate);
        } else {
            inner.events.push(ModelEvent::RowsAboutToBeInserted {
                first: row,
                last: row,
            });
            inner.delegates.insert(
                row,
                FavouritesDelegate {
                    delegate,
                    x_position: 0.0,
                },
            );
            inner.events.push(ModelEvent::RowsInserted {
                first: row,
                last: row,
            });
        }
        drop(inner);
        self.save();
        true
    }

    pub fn get_entry_at(&self, row: i32) -> Option<FolioDelegatePtr> {
        if row < 0 {
            return None;
        }
        self.inner
            .lock()
            .unwrap()
            .delegates
            .get(row as usize)
            .map(|entry| Arc::clone(&entry.delegate))
    }

    pub fn is_full(&self) -> bool {
        let inner = self.inner.lock().unwrap();
        let capacity = match inner.layout.location {
            FavouritesBarLocation::Bottom => inner.layout.page_columns,
            FavouritesBarLocation::Left | FavouritesBarLocation::Right => inner.layout.page_rows,
        };
        let count = inner
            .delegates
            .iter()
            .filter(|entry| entry.delegate.lock().unwrap().delegate_type() != DelegateType::None)
            .count();
        count >= capacity.max(0) as usize
    }

    pub fn get_ghost_entry_position(&self) -> i32 {
        self.inner
            .lock()
            .unwrap()
            .delegates
            .iter()
            .position(|entry| entry.delegate.lock().unwrap().delegate_type() == DelegateType::None)
            .and_then(|row| i32::try_from(row).ok())
            .unwrap_or(-1)
    }

    pub fn set_ghost_entry(&mut self, row: i32) {
        let ghost_row = self.get_ghost_entry_position();
        if ghost_row >= 0 {
            if row != ghost_row {
                self.move_entry(ghost_row, row);
            }
        } else {
            let ghost = Arc::new(Mutex::new(FolioDelegate::new()));
            let _ = self.add_entry(row, ghost);
        }
    }

    pub fn replace_ghost_entry(&mut self, delegate: FolioDelegatePtr) {
        let mut inner = self.inner.lock().unwrap();
        Self::replace_ghost_in_inner(&mut inner, delegate);
    }

    fn replace_ghost_in_inner(inner: &mut FavouritesModelInner, delegate: FolioDelegatePtr) {
        if let Some((row, entry)) =
            inner.delegates.iter_mut().enumerate().find(|(_, entry)| {
                entry.delegate.lock().unwrap().delegate_type() == DelegateType::None
            })
        {
            entry.delegate = delegate;
            inner.events.push(ModelEvent::DataChanged {
                row,
                roles: vec![DELEGATE_ROLE],
            });
        }
    }

    pub fn delete_ghost_entry(&mut self) {
        let mut row = 0usize;
        loop {
            let next = {
                let inner = self.inner.lock().unwrap();
                inner.delegates[row..]
                    .iter()
                    .position(|entry| {
                        entry.delegate.lock().unwrap().delegate_type() == DelegateType::None
                    })
                    .map(|offset| row + offset)
            };
            let Some(ghost_row) = next else {
                break;
            };
            self.remove_entry(ghost_row as i32);
            row = ghost_row + 1;
            let length = self.inner.lock().unwrap().delegates.len();
            if row >= length {
                break;
            }
        }
    }

    pub fn drop_position_is_edge(&self, x: f64, y: f64) -> bool {
        let inner = self.inner.lock().unwrap();
        let state = Self::layout_state(&inner);
        let start = Self::delegate_row_start_pos(&inner, state);
        let bottom = state.location == FavouritesBarLocation::Bottom;
        let cell_length = if bottom {
            state.page_cell_width
        } else {
            state.page_cell_height
        };
        let pos = if bottom { x } else { y };
        if pos < start {
            return true;
        }

        let mut current = start;
        for _ in &inner.delegates {
            if pos >= current + cell_length * 0.15 && pos <= current + cell_length * 0.85 {
                return false;
            }
            current += cell_length;
        }
        true
    }

    pub fn drop_insert_position(&self, x: f64, y: f64) -> i32 {
        let inner = self.inner.lock().unwrap();
        let state = Self::layout_state(&inner);
        let start = Self::delegate_row_start_pos(&inner, state);
        let bottom = state.location == FavouritesBarLocation::Bottom;
        let cell_length = if bottom {
            state.page_cell_width
        } else {
            state.page_cell_height
        };
        let pos = if bottom { x } else { y };
        if pos < start {
            return Self::adjust_index(&inner, 0, state);
        }

        let mut current = start;
        for (index, _) in inner.delegates.iter().enumerate() {
            if pos < current + cell_length * 0.85 {
                return Self::adjust_index(&inner, index as i32, state);
            } else if pos < current + cell_length {
                return Self::adjust_index(&inner, index as i32 + 1, state);
            }
            current += cell_length;
        }
        Self::adjust_index(&inner, inner.delegates.len() as i32, state)
    }

    pub fn get_delegate_screen_position(&self, position: i32) -> PointF {
        let inner = self.inner.lock().unwrap();
        let state = Self::layout_state(&inner);
        let position = Self::adjust_index(&inner, position, state) as f64;
        let start = Self::delegate_row_start_pos(&inner, state);
        match state.location {
            FavouritesBarLocation::Bottom => PointF::new(
                state.view_left_padding + start + state.page_cell_width * position,
                state.view_height
                    - state.view_bottom_padding
                    - state.favourites_bar_distance_from_edge
                    - state.favourites_bar_height
                    + state.favourites_bar_height / 2.0
                    - state.page_cell_height / 2.0,
            ),
            FavouritesBarLocation::Left => PointF::new(
                state.view_left_padding
                    + state.favourites_bar_distance_from_edge
                    + state.favourites_bar_width
                    + state.favourites_bar_width / 2.0
                    - state.page_cell_width / 2.0,
                start + state.page_cell_height * position,
            ),
            FavouritesBarLocation::Right => PointF::new(
                state.view_width
                    - state.view_right_padding
                    - state.favourites_bar_distance_from_edge
                    - state.favourites_bar_width
                    + state.favourites_bar_width / 2.0
                    - state.page_cell_width / 2.0,
                start + state.page_cell_height * position,
            ),
        }
    }

    pub fn export_to_json(&self) -> Value {
        let inner = self.inner.lock().unwrap();
        Value::Array(
            inner
                .delegates
                .iter()
                .filter_map(|entry| {
                    let delegate = entry.delegate.lock().unwrap();
                    if delegate.delegate_type() == DelegateType::None {
                        None
                    } else {
                        Some(Value::Object(delegate.to_json()))
                    }
                })
                .collect(),
        )
    }

    pub fn save(&mut self) {
        let (json, context) = {
            let mut inner = self.inner.lock().unwrap();
            let json = self.export_to_json().to_string();
            inner.events.push(ModelEvent::SaveRequested);
            for handler in &mut inner.save_handlers {
                handler();
            }
            (json, inner.context.clone())
        };
        if let Some(context) = context {
            context.set_favourites_json(&json);
        }
    }

    pub fn load(&mut self) {
        let context = self.inner.lock().unwrap().context.clone();
        if let Some(context) = context {
            let json = context.favourites_json();
            let array = serde_json::from_str::<Value>(&json)
                .ok()
                .and_then(|value| value.as_array().cloned())
                .unwrap_or_default();
            self.load_from_json(array);
        }
    }

    pub fn load_from_json(&mut self, array: Vec<Value>) {
        let context = self.inner.lock().unwrap().context.clone();
        let mut delegates = Vec::new();
        if let Some(context) = context {
            for value in array {
                let Some(object) = value.as_object() else {
                    continue;
                };
                if let Some(delegate) = context.delegate_from_json(object) {
                    delegates.push(FavouritesDelegate {
                        delegate,
                        x_position: 0.0,
                    });
                }
            }
        }

        let mut inner = self.inner.lock().unwrap();
        inner.events.push(ModelEvent::ModelAboutToBeReset);
        inner.delegates = delegates;
        inner.events.push(ModelEvent::ModelReset);
    }

    pub fn on_application_removed(&mut self, storage_id: &str) {
        let weak = Arc::downgrade(&self.inner);
        Self::remove_application_from_inner(&weak, storage_id);
    }

    fn remove_application_from_inner(weak: &Weak<Mutex<FavouritesModelInner>>, storage_id: &str) {
        let Some(inner_arc) = weak.upgrade() else {
            return;
        };
        let removed = {
            let mut inner = inner_arc.lock().unwrap();
            let mut row = 0usize;
            let mut removed = false;
            while row < inner.delegates.len() {
                let matches = {
                    let delegate = inner.delegates[row].delegate.lock().unwrap();
                    delegate.delegate_type() == DelegateType::Application
                        && delegate.application().is_some_and(|application| {
                            application.lock().unwrap().storage_id() == storage_id
                        })
                };
                if matches {
                    inner.events.push(ModelEvent::RowsAboutToBeRemoved {
                        first: row,
                        last: row,
                    });
                    inner.delegates.remove(row);
                    inner.events.push(ModelEvent::RowsRemoved {
                        first: row,
                        last: row,
                    });
                    removed = true;
                } else {
                    row += 1;
                }
            }
            removed.then(|| inner.context.clone()).flatten()
        };
        if let Some(context) = removed {
            let json = {
                let inner = inner_arc.lock().unwrap();
                Value::Array(
                    inner
                        .delegates
                        .iter()
                        .filter_map(|entry| {
                            let delegate = entry.delegate.lock().unwrap();
                            (delegate.delegate_type() != DelegateType::None)
                                .then(|| Value::Object(delegate.to_json()))
                        })
                        .collect(),
                )
                .to_string()
            };
            context.set_favourites_json(&json);
        }
    }

    fn layout_state(inner: &FavouritesModelInner) -> FavouritesLayoutState {
        inner
            .context
            .as_ref()
            .map_or(inner.layout, |context| context.layout_state())
    }

    fn delegate_row_start_pos(inner: &FavouritesModelInner, state: FavouritesLayoutState) -> f64 {
        let length = inner.delegates.len() as f64;
        let bottom = state.location == FavouritesBarLocation::Bottom;
        let cell_length = if bottom {
            state.page_cell_width
        } else {
            state.page_cell_height
        };
        let page_length = if bottom {
            state.page_width
        } else {
            state.page_height
        };
        let panel_offset = if bottom {
            state.view_left_padding
        } else {
            state.view_top_padding
        };
        page_length / 2.0 - (length / 2.0) * cell_length + panel_offset
    }

    fn adjust_index(inner: &FavouritesModelInner, index: i32, state: FavouritesLayoutState) -> i32 {
        if matches!(
            state.location,
            FavouritesBarLocation::Bottom | FavouritesBarLocation::Left
        ) {
            index
        } else {
            (inner.delegates.len() as i32 - index - 1).max(0)
        }
    }
}
