// DEPS: serde_json = "1"
// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2022-2023 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};

// NOTE(port): Qt::UserRole is 0x0100 (256); Roles::DelegateRole = Qt::UserRole + 1.
pub const DELEGATE_ROLE: i32 = 257;
pub const X_POSITION_ROLE: i32 = 258;
pub const Y_POSITION_ROLE: i32 = 259;
pub const SHOWN_ROLE: i32 = 260;

/// Identifier corresponding to a `Plasma::Applet` instance.
pub type AppletId = u64;

/// Callback type used for `saveRequested` notifications.
pub type SaveCallback = Box<dyn FnMut() + Send + Sync>;

/// Model index mirroring `QModelIndex` for `PageModel`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ModelIndex {
    row: i32,
    column: i32,
    valid: bool,
}

impl ModelIndex {
    /// Returns an invalid model index.
    pub const fn invalid() -> Self {
        Self {
            row: -1,
            column: -1,
            valid: false,
        }
    }

    /// Creates a valid model index at `(row, column)`.
    pub const fn new(row: i32, column: i32) -> Self {
        Self {
            row,
            column,
            valid: row >= 0 && column >= 0,
        }
    }

    /// Returns whether this index is valid.
    pub const fn is_valid(self) -> bool {
        self.valid
    }

    /// Returns the row index.
    pub const fn row(self) -> i32 {
        self.row
    }

    /// Returns the column index.
    pub const fn column(self) -> i32 {
        self.column
    }
}

/// Values returned by `PageModel::data`.
#[derive(Clone)]
pub enum ModelValue {
    Invalid,
    Delegate(Arc<dyn FolioPageDelegateLike>),
}

/// Structural row change events replacing `QAbstractItemModel` signals.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelEvent {
    RowsAboutToBeInserted { first: i32, last: i32 },
    RowsInserted { first: i32, last: i32 },
    RowsAboutToBeRemoved { first: i32, last: i32 },
    RowsRemoved { first: i32, last: i32 },
}

/// Mirror of `FolioDelegate::Type`.
// NOTE(port): `foliodelegate.h/.cpp` is not yet ported and its header was not provided;
// this enum captures the delegate types referenced in `pagemodel.cpp`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DelegateType {
    None,
    Application,
    Folder,
    Widget,
}

/// Interface for `HomeScreenState` methods used by `PageModel`.
// NOTE(port): `homescreenstate.cpp` is not yet ported; abstracted via trait.
pub trait HomeScreenStateLike: Send + Sync {
    fn page_rows(&self) -> i32;
    fn page_columns(&self) -> i32;
}

/// Interface for `FolioWidget` methods used by `PageModel`.
// NOTE(port): The real Rust API of `crate::containments_homescreens_folio_foliowidget`
// was not visible in the truncated context; abstracted via trait for compilation.
pub trait FolioWidgetLike: Send + Sync {
    fn applet_id(&self) -> Option<AppletId>;
    fn grid_width(&self) -> i32;
    fn grid_height(&self) -> i32;
    fn set_grid_width(&self, width: i32);
    fn set_grid_height(&self, height: i32);
    fn is_in_bounds(&self, widget_row: i32, widget_col: i32, row: i32, col: i32) -> bool;
    fn overlaps_widget(
        &self,
        self_row: i32,
        self_col: i32,
        other: &dyn FolioWidgetLike,
        other_row: i32,
        other_col: i32,
    ) -> bool;
    fn on_save_requested(&self, handler: SaveCallback);
}

/// Interface for `FolioApplication` methods used by `PageModel`.
// NOTE(port): `folioapplication.cpp` is not yet ported; abstracted via trait.
pub trait FolioApplicationLike: Send + Sync {
    fn storage_id(&self) -> String;
}

/// Interface for `FolioApplicationFolder` methods used by `PageModel`.
// NOTE(port): The real Rust API of `crate::containments_homescreens_folio_folioapplicationfolder`
// was not visible in the truncated context; abstracted via trait.
pub trait FolioFolderLike: Send + Sync {
    fn on_save_requested(&self, handler: SaveCallback);
}

/// Interface for `FolioPageDelegate` / `FolioDelegate` methods used by `PageModel`.
// NOTE(port): `foliodelegate.cpp` is not yet ported; abstracted via trait.
pub trait FolioPageDelegateLike: Send + Sync {
    fn delegate_type(&self) -> DelegateType;
    fn row(&self) -> i32;
    fn column(&self) -> i32;
    fn set_row(&self, row: i32);
    fn set_column(&self, column: i32);
    fn widget(&self) -> Option<Arc<dyn FolioWidgetLike>>;
    fn application(&self) -> Option<Arc<dyn FolioApplicationLike>>;
    fn folder(&self) -> Option<Arc<dyn FolioFolderLike>>;
    fn to_json(&self) -> serde_json::Value;
}

/// Interface for `HomeScreen` (and its `WidgetsManager`, `ApplicationListModel`,
/// and `HomeScreenState`) used by `PageModel`.
// NOTE(port): The real Rust APIs of `homescreen` and `applicationlistmodel` were not
// visible in the truncated context, and `widgetsmanager`/`homescreenstate` are not yet ported.
pub trait HomeScreenLike: Send + Sync {
    fn home_screen_state(&self) -> Arc<dyn HomeScreenStateLike>;
    fn create_test_widget(&self, grid_width: i32, grid_height: i32) -> Arc<dyn FolioWidgetLike>;
    fn create_test_widget_delegate(
        &self,
        widget: Arc<dyn FolioWidgetLike>,
    ) -> Arc<dyn FolioPageDelegateLike>;
    fn page_delegate_from_json(
        &self,
        obj: &serde_json::Map<String, serde_json::Value>,
    ) -> Option<Arc<dyn FolioPageDelegateLike>>;
    fn on_widget_removed(&self, handler: Box<dyn FnMut(Option<AppletId>) + Send + Sync>);
    fn on_application_removed(&self, handler: Box<dyn FnMut(&str) + Send + Sync>);
}

struct PageModelInner {
    home_screen: Option<Arc<dyn HomeScreenLike>>,
    delegates: Vec<Arc<dyn FolioPageDelegateLike>>,
    events: Vec<ModelEvent>,
}

/// Port of `PageModel` from `containments/homescreens/folio/pagemodel.{h,cpp}`.
#[derive(Clone)]
pub struct PageModel {
    inner: Arc<Mutex<PageModelInner>>,
    save_handlers: Arc<Mutex<Vec<SaveCallback>>>,
}

impl PageModel {
    /// Creates a new `PageModel` and connects widget/application removal listeners on `home_screen`.
    pub fn new(
        delegates: Vec<Arc<dyn FolioPageDelegateLike>>,
        home_screen: Option<Arc<dyn HomeScreenLike>>,
    ) -> Self {
        let inner = Arc::new(Mutex::new(PageModelInner {
            home_screen: home_screen.clone(),
            delegates,
            events: Vec::new(),
        }));
        let save_handlers = Arc::new(Mutex::new(Vec::new()));

        if let Some(hs) = home_screen {
            // Listen to widget removal events and delete delegates
            let weak_inner = Arc::downgrade(&inner);
            let weak_savers = Arc::downgrade(&save_handlers);
            hs.on_widget_removed(Box::new(move |applet| {
                let Some(applet_id) = applet else {
                    return;
                };
                let (Some(inner_arc), Some(savers_arc)) =
                    (weak_inner.upgrade(), weak_savers.upgrade())
                else {
                    return;
                };

                let match_index = {
                    let guard = inner_arc.lock().unwrap_or_else(|e| e.into_inner());
                    guard.delegates.iter().position(|delegate| {
                        delegate.delegate_type() == DelegateType::Widget
                            && delegate
                                .widget()
                                .and_then(|w| w.applet_id())
                                .map(|id| id == applet_id)
                                .unwrap_or(false)
                    })
                };

                if let Some(idx) = match_index {
                    Self::remove_delegate_at_shared(&inner_arc, &savers_arc, idx as i32);
                }
            }));

            // Listen to application removal events and delete delegates
            let weak_inner = Arc::downgrade(&inner);
            let weak_savers = Arc::downgrade(&save_handlers);
            hs.on_application_removed(Box::new(move |storage_id| {
                let (Some(inner_arc), Some(savers_arc)) =
                    (weak_inner.upgrade(), weak_savers.upgrade())
                else {
                    return;
                };

                let mut i = 0usize;
                loop {
                    let should_remove = {
                        let guard = inner_arc.lock().unwrap_or_else(|e| e.into_inner());
                        if i >= guard.delegates.len() {
                            break;
                        }
                        let delegate = &guard.delegates[i];
                        delegate.delegate_type() == DelegateType::Application
                            && delegate
                                .application()
                                .map(|app| app.storage_id() == storage_id)
                                .unwrap_or(false)
                    };

                    if should_remove {
                        Self::remove_delegate_at_shared(&inner_arc, &savers_arc, i as i32);
                    }
                    i += 1;
                }
            }));
        }

        Self {
            inner,
            save_handlers,
        }
    }

    /// Reconstructs a `PageModel` from a JSON array value.
    pub fn from_json(
        arr: &serde_json::Value,
        home_screen: Option<Arc<dyn HomeScreenLike>>,
    ) -> Self {
        let mut delegates = Vec::new();
        let empty_obj = serde_json::Map::new();

        if let (Some(items), Some(hs)) = (arr.as_array(), home_screen.as_ref()) {
            for r in items {
                let obj = r.as_object().unwrap_or(&empty_obj);
                if let Some(delegate) = hs.page_delegate_from_json(obj) {
                    delegates.push(delegate);
                }
            }
        }

        let model = Self::new(delegates, home_screen);

        // Ensure delegates can request saves
        let existing_delegates = {
            let guard = model.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.delegates.clone()
        };
        for delegate in &existing_delegates {
            model.connect_save_requests(delegate);
        }

        model
    }

    /// Serializes all delegates in this page to a JSON array value.
    pub fn to_json(&self) -> serde_json::Value {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let arr = guard.delegates.iter().map(|d| d.to_json()).collect();
        serde_json::Value::Array(arr)
    }

    /// Returns the number of delegates on this page.
    pub fn row_count(&self, _parent: ModelIndex) -> i32 {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.delegates.len() as i32
    }

    /// Returns model data for the given index and role.
    pub fn data(&self, index: ModelIndex, role: i32) -> ModelValue {
        if !index.is_valid() || index.row() < 0 {
            return ModelValue::Invalid;
        }

        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        match role {
            DELEGATE_ROLE => guard
                .delegates
                .get(index.row() as usize)
                .cloned()
                .map(ModelValue::Delegate)
                .unwrap_or(ModelValue::Invalid),
            _ => ModelValue::Invalid,
        }
    }

    /// Returns the model role names matching `PageModel::roleNames`.
    pub fn role_names(&self) -> HashMap<i32, String> {
        let mut roles = HashMap::new();
        roles.insert(DELEGATE_ROLE, "delegate".to_string());
        roles
    }

    /// Removes the first delegate whose position matches `(row, col)`.
    pub fn remove_delegate(&mut self, row: i32, col: i32) {
        let index = {
            let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard
                .delegates
                .iter()
                .position(|d| d.row() == row && d.column() == col)
        };
        if let Some(i) = index {
            self.remove_delegate_at(i as i32);
        }
    }

    /// Removes the delegate at `index` if in range, emits removal events, and requests a save.
    pub fn remove_delegate_at(&mut self, index: i32) {
        Self::remove_delegate_at_shared(&self.inner, &self.save_handlers, index);
    }

    /// Checks whether `delegate` can be placed at `(row, column)` without going out of bounds or overlapping.
    pub fn can_add_delegate(
        &self,
        row: i32,
        column: i32,
        delegate: &dyn FolioPageDelegateLike,
    ) -> bool {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let Some(hs) = guard.home_screen.as_ref() else {
            return false;
        };
        let home_screen_state = hs.home_screen_state();
        let page_rows = home_screen_state.page_rows();
        let page_columns = home_screen_state.page_columns();

        if row < 0 || row >= page_rows || column < 0 || column >= page_columns {
            return false;
        }

        if delegate.delegate_type() == DelegateType::Widget {
            // Inserting a widget
            let Some(widget) = delegate.widget() else {
                return false;
            };

            let max_row = row + widget.grid_height() - 1;
            let max_column = column + widget.grid_width() - 1;

            if row < 0
                || row >= page_rows
                || max_row < 0
                || max_row >= page_rows
                || column < 0
                || column >= page_columns
                || max_column < 0
                || max_column >= page_columns
            {
                return false;
            }

            // Check if any delegate exists at any of the spots where the widget is being added
            for d in &guard.delegates {
                if widget.is_in_bounds(row, column, d.row(), d.column()) {
                    return false;
                } else if d.delegate_type() == DelegateType::Widget {
                    if let Some(d_widget) = d.widget() {
                        if d_widget.overlaps_widget(
                            d.row(),
                            d.column(),
                            widget.as_ref(),
                            row,
                            column,
                        ) {
                            return false;
                        }
                    }
                }
            }
        } else {
            // Inserting app or folder
            for d in &guard.delegates {
                if d.row() == row && d.column() == column {
                    return false;
                } else if d.delegate_type() == DelegateType::Widget {
                    if let Some(d_widget) = d.widget() {
                        if d_widget.is_in_bounds(d.row(), d.column(), row, column) {
                            return false;
                        }
                    }
                }
            }
        }

        true
    }

    /// Adds `delegate` to the page if space is available, connects save requests, and saves.
    pub fn add_delegate(&mut self, delegate: Arc<dyn FolioPageDelegateLike>) -> bool {
        if !self.can_add_delegate(delegate.row(), delegate.column(), delegate.as_ref()) {
            return false;
        }

        {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let insert_idx = guard.delegates.len() as i32;
            guard.events.push(ModelEvent::RowsAboutToBeInserted {
                first: insert_idx,
                last: insert_idx,
            });
            guard.delegates.push(Arc::clone(&delegate));
            guard.events.push(ModelEvent::RowsInserted {
                first: insert_idx,
                last: insert_idx,
            });
        }

        // Ensure the delegate requests saves
        self.connect_save_requests(&delegate);
        self.save();

        true
    }

    /// Returns the delegate occupying `(row, col)`, including multi-cell widgets.
    pub fn get_delegate(&self, row: i32, col: i32) -> Option<Arc<dyn FolioPageDelegateLike>> {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        for d in &guard.delegates {
            if d.row() == row && d.column() == col {
                return Some(Arc::clone(d));
            }

            // Check if this is in a widget's space
            if d.delegate_type() == DelegateType::Widget {
                if let Some(w) = d.widget() {
                    if w.is_in_bounds(d.row(), d.column(), row, col) {
                        return Some(Arc::clone(d));
                    }
                }
            }
        }
        None
    }

    /// Moves and resizes a widget delegate if the target rectangle is valid and unoccupied.
    pub fn move_and_resize_widget_delegate(
        &mut self,
        delegate: &Arc<dyn FolioPageDelegateLike>,
        new_row: i32,
        new_column: i32,
        new_grid_width: i32,
        new_grid_height: i32,
    ) {
        if delegate.delegate_type() != DelegateType::Widget {
            return;
        }

        if new_grid_width < 1 || new_grid_height < 1 {
            return;
        }

        let (test_delegate, index) = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let Some(hs) = guard.home_screen.as_ref() else {
                return;
            };
            let test_widget = hs.create_test_widget(new_grid_width, new_grid_height);
            let test_delegate = hs.create_test_widget_delegate(test_widget);

            let Some(idx) = guard
                .delegates
                .iter()
                .position(|d| Arc::ptr_eq(d, delegate))
            else {
                return;
            };
            // Remove the delegate temporarily so it does not overlap-check against itself
            guard.delegates.remove(idx);
            (test_delegate, idx)
        };

        let can_add = self.can_add_delegate(new_row, new_column, test_delegate.as_ref());

        {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.delegates.insert(index, Arc::clone(delegate));
        }

        if !can_add {
            return;
        }

        delegate.set_row(new_row);
        delegate.set_column(new_column);
        if let Some(widget) = delegate.widget() {
            widget.set_grid_width(new_grid_width);
            widget.set_grid_height(new_grid_height);
        }
    }

    /// Returns `true` if there are no delegates on this page.
    pub fn is_page_empty(&self) -> bool {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.delegates.is_empty()
    }

    /// Emits `saveRequested` to all registered handlers.
    pub fn save(&self) {
        Self::emit_save(&self.save_handlers);
    }

    /// Registers a handler to be invoked whenever `save()` is called.
    pub fn on_save_requested<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + Sync + 'static,
    {
        let mut guard = self.save_handlers.lock().unwrap_or_else(|e| e.into_inner());
        guard.push(Box::new(handler));
    }

    /// Drains pending `ModelEvent` notifications produced by insertions and removals.
    pub fn take_events(&mut self) -> Vec<ModelEvent> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut guard.events)
    }

    fn connect_save_requests(&self, delegate: &Arc<dyn FolioPageDelegateLike>) {
        let weak_savers: Weak<Mutex<Vec<SaveCallback>>> = Arc::downgrade(&self.save_handlers);
        let callback: SaveCallback = Box::new(move || {
            if let Some(savers) = weak_savers.upgrade() {
                Self::emit_save(&savers);
            }
        });

        if delegate.delegate_type() == DelegateType::Folder {
            if let Some(folder) = delegate.folder() {
                folder.on_save_requested(callback);
            }
        } else if delegate.delegate_type() == DelegateType::Widget {
            if let Some(widget) = delegate.widget() {
                widget.on_save_requested(callback);
            }
        }
    }

    fn remove_delegate_at_shared(
        inner: &Arc<Mutex<PageModelInner>>,
        save_handlers: &Arc<Mutex<Vec<SaveCallback>>>,
        index: i32,
    ) {
        {
            let mut guard = inner.lock().unwrap_or_else(|e| e.into_inner());
            if index < 0 || (index as usize) >= guard.delegates.len() {
                return;
            }
            guard.events.push(ModelEvent::RowsAboutToBeRemoved {
                first: index,
                last: index,
            });
            guard.delegates.remove(index as usize);
            guard.events.push(ModelEvent::RowsRemoved {
                first: index,
                last: index,
            });
        }
        Self::emit_save(save_handlers);
    }

    fn emit_save(save_handlers: &Arc<Mutex<Vec<SaveCallback>>>) {
        let mut handlers = {
            let mut guard = save_handlers.lock().unwrap_or_else(|e| e.into_inner());
            std::mem::take(&mut *guard)
        };
        for handler in &mut handlers {
            handler();
        }
        let mut guard = save_handlers.lock().unwrap_or_else(|e| e.into_inner());
        handlers.append(&mut *guard);
        *guard = handlers;
    }
}
