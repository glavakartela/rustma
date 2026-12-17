// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2023 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Port of the self-contained drag-position state from
//! `containments/homescreens/folio/dragstate.cpp`.
//!
//! NOTE(port): The remaining `DragState` implementation depends on Folio's
//! HomeScreenState, page/favourites models, folder/delegate/widget types, and
//! KDE KService lookup. Those Rust modules are not present in this crate, so
//! this file does not invent replacements for them.

use std::sync::Arc;

/// The place from which a Folio delegate is dragged or where it may be dropped.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Location {
    #[default]
    Pages,
    Favourites,
    AppDrawer,
    Folder,
    WidgetList,
}

type VoidHandler = Box<dyn FnMut() + 'static>;

/// Position data shared by the source and candidate drop locations.
///
/// The folder type is generic because the corresponding Folio folder runtime
/// type has not yet been ported. `Arc` preserves the source's shared ownership;
/// equality for folder changes is by allocation identity, as with shared_ptr.
pub struct DelegateDragPosition<F: 'static> {
    location: Location,
    page: i32,
    page_row: i32,
    page_column: i32,
    favourites_position: i32,
    folder_position: i32,
    folder: Option<Arc<F>>,
    location_changed_handlers: Vec<VoidHandler>,
    page_changed_handlers: Vec<VoidHandler>,
    page_row_changed_handlers: Vec<VoidHandler>,
    page_column_changed_handlers: Vec<VoidHandler>,
    favourites_position_changed_handlers: Vec<VoidHandler>,
    folder_position_changed_handlers: Vec<VoidHandler>,
    folder_changed_handlers: Vec<VoidHandler>,
}

impl<F: 'static> DelegateDragPosition<F> {
    pub fn new() -> Self {
        Self {
            location: Location::Pages,
            page: 0,
            page_row: 0,
            page_column: 0,
            favourites_position: 0,
            folder_position: 0,
            folder: None,
            location_changed_handlers: Vec::new(),
            page_changed_handlers: Vec::new(),
            page_row_changed_handlers: Vec::new(),
            page_column_changed_handlers: Vec::new(),
            favourites_position_changed_handlers: Vec::new(),
            folder_position_changed_handlers: Vec::new(),
            folder_changed_handlers: Vec::new(),
        }
    }

    /// Copies every position field, invoking the same per-property change
    /// callbacks as setting the fields individually.
    pub fn copy_from(&mut self, position: &Self) {
        self.set_page(position.page());
        self.set_page_row(position.page_row());
        self.set_page_column(position.page_column());
        self.set_favourites_position(position.favourites_position());
        self.set_folder_position(position.folder_position());
        self.set_folder(position.folder().cloned());
        self.set_location(position.location());
    }

    pub fn location(&self) -> Location {
        self.location
    }

    pub fn set_location(&mut self, location: Location) {
        if self.location != location {
            self.location = location;
            Self::emit(&mut self.location_changed_handlers);
        }
    }

    pub fn page(&self) -> i32 {
        self.page
    }

    pub fn set_page(&mut self, page: i32) {
        if self.page != page {
            self.page = page;
            Self::emit(&mut self.page_changed_handlers);
        }
    }

    pub fn page_row(&self) -> i32 {
        self.page_row
    }

    pub fn set_page_row(&mut self, page_row: i32) {
        if self.page_row != page_row {
            self.page_row = page_row;
            Self::emit(&mut self.page_row_changed_handlers);
        }
    }

    pub fn page_column(&self) -> i32 {
        self.page_column
    }

    pub fn set_page_column(&mut self, page_column: i32) {
        if self.page_column != page_column {
            self.page_column = page_column;
            Self::emit(&mut self.page_column_changed_handlers);
        }
    }

    pub fn favourites_position(&self) -> i32 {
        self.favourites_position
    }

    pub fn set_favourites_position(&mut self, favourites_position: i32) {
        if self.favourites_position != favourites_position {
            self.favourites_position = favourites_position;
            Self::emit(&mut self.favourites_position_changed_handlers);
        }
    }

    pub fn folder_position(&self) -> i32 {
        self.folder_position
    }

    pub fn set_folder_position(&mut self, folder_position: i32) {
        if self.folder_position != folder_position {
            self.folder_position = folder_position;
            Self::emit(&mut self.folder_position_changed_handlers);
        }
    }

    pub fn folder(&self) -> Option<&Arc<F>> {
        self.folder.as_ref()
    }

    pub fn set_folder(&mut self, folder: Option<Arc<F>>) {
        let unchanged = match (&self.folder, &folder) {
            (None, None) => true,
            (Some(current), Some(next)) => Arc::ptr_eq(current, next),
            _ => false,
        };
        if !unchanged {
            self.folder = folder;
            Self::emit(&mut self.folder_changed_handlers);
        }
    }

    pub fn on_location_changed<H>(&mut self, handler: H)
    where
        H: FnMut() + 'static,
    {
        self.location_changed_handlers.push(Box::new(handler));
    }

    pub fn on_page_changed<H>(&mut self, handler: H)
    where
        H: FnMut() + 'static,
    {
        self.page_changed_handlers.push(Box::new(handler));
    }

    pub fn on_page_row_changed<H>(&mut self, handler: H)
    where
        H: FnMut() + 'static,
    {
        self.page_row_changed_handlers.push(Box::new(handler));
    }

    pub fn on_page_column_changed<H>(&mut self, handler: H)
    where
        H: FnMut() + 'static,
    {
        self.page_column_changed_handlers.push(Box::new(handler));
    }

    pub fn on_favourites_position_changed<H>(&mut self, handler: H)
    where
        H: FnMut() + 'static,
    {
        self.favourites_position_changed_handlers
            .push(Box::new(handler));
    }

    pub fn on_folder_position_changed<H>(&mut self, handler: H)
    where
        H: FnMut() + 'static,
    {
        self.folder_position_changed_handlers
            .push(Box::new(handler));
    }

    pub fn on_folder_changed<H>(&mut self, handler: H)
    where
        H: FnMut() + 'static,
    {
        self.folder_changed_handlers.push(Box::new(handler));
    }

    fn emit(handlers: &mut [VoidHandler]) {
        for handler in handlers {
            handler();
        }
    }
}

impl<F: 'static> Default for DelegateDragPosition<F> {
    fn default() -> Self {
        Self::new()
    }
}
