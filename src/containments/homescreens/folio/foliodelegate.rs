// DEPS: serde_json = "1"
// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2023 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::sync::{Arc, Mutex, Weak};

use serde_json::{Map, Value};

use crate::containments_homescreens_folio_applicationlistmodel::FolioApplication;
use crate::containments_homescreens_folio_folioapplicationfolder::{
    FolderJson, FolderLayoutState, FolioApplicationFolder,
};
use crate::containments_homescreens_folio_foliosettings::FolioSettings;
use crate::containments_homescreens_folio_foliowidget::{FolioWidget, PageOrientation};
use crate::containments_homescreens_folio_homescreen::{HomeScreen, HomeScreenState};

pub type JsonObject = Map<String, Value>;
pub type FolioDelegatePtr = Arc<Mutex<FolioDelegate>>;
pub type FolioPageDelegatePtr = Arc<Mutex<FolioPageDelegate>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Type {
    #[default]
    None,
    Application,
    Folder,
    Widget,
}

// `FolioApplicationFolder` and `FolioWidget` wrap UI/applet state that has no
// meaningful `Debug` representation, so the delegate cannot derive it either.
#[derive(Clone)]
pub struct FolioDelegate {
    m_type: Type,
    m_application: Option<Arc<Mutex<FolioApplication>>>,
    m_folder: Option<Arc<Mutex<FolioApplicationFolder>>>,
    m_widget: Option<Arc<Mutex<FolioWidget>>>,
}

impl Default for FolioDelegate {
    fn default() -> Self {
        Self::new()
    }
}

impl FolioDelegate {
    pub fn new() -> Self {
        Self {
            m_type: Type::None,
            m_application: None,
            m_folder: None,
            m_widget: None,
        }
    }

    pub fn from_application(application: Arc<Mutex<FolioApplication>>) -> Self {
        Self {
            m_type: Type::Application,
            m_application: Some(application),
            m_folder: None,
            m_widget: None,
        }
    }

    pub fn from_folder(folder: Arc<Mutex<FolioApplicationFolder>>) -> Self {
        Self {
            m_type: Type::Folder,
            m_application: None,
            m_folder: Some(folder),
            m_widget: None,
        }
    }

    pub fn from_widget(widget: Arc<Mutex<FolioWidget>>) -> Self {
        Self {
            m_type: Type::Widget,
            m_application: None,
            m_folder: None,
            m_widget: Some(widget),
        }
    }

    /// Port of `FolioDelegate::fromJson`.
    ///
    /// `home_screen` is only needed by the original for object parentage; the
    /// Rust port resolves folder applications through the storage ids carried in
    /// the JSON instead.
    pub fn from_json(
        obj: &JsonObject,
        _home_screen: &Arc<Mutex<HomeScreen>>,
    ) -> Option<FolioDelegatePtr> {
        let delegate_type = obj.get("type").and_then(Value::as_str).unwrap_or("");
        if delegate_type == "application" {
            // read application
            if let Some(app) = FolioApplication::from_json(obj) {
                return Some(Arc::new(Mutex::new(Self::from_application(app))));
            }
        } else if delegate_type == "folder" {
            // read folder
            let name = obj
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let apps = obj
                .get("apps")
                .and_then(Value::as_array)
                .map(|apps| {
                    apps.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            let folder = FolioApplicationFolder::from_json_with(
                &FolderJson::new(name, apps),
                FolderLayoutState::default(),
                |storage_id| Some(FolioApplication::new(storage_id, storage_id, Vec::new())),
            );
            return Some(Arc::new(Mutex::new(Self::from_folder(Arc::new(
                Mutex::new(folder),
            )))));
        } else if delegate_type == "widget" {
            // read widget
            let value = Value::Object(obj.clone());
            let widget = FolioWidget::from_json(&value, None);
            return Some(Arc::new(Mutex::new(Self::from_widget(Arc::new(
                Mutex::new(widget),
            )))));
        } else if delegate_type == "none" {
            return Some(Arc::new(Mutex::new(Self::new())));
        }

        None
    }

    pub fn to_json(&self) -> JsonObject {
        match self.m_type {
            Type::Application => {
                if let Some(app) = &self.m_application {
                    return app.lock().unwrap().to_json();
                }
            }
            Type::Folder => {
                if let Some(folder) = &self.m_folder {
                    let folder = folder.lock().unwrap().to_json();
                    let mut obj = JsonObject::new();
                    obj.insert("type".to_owned(), Value::String(folder.folder_type));
                    obj.insert("name".to_owned(), Value::String(folder.name));
                    obj.insert(
                        "apps".to_owned(),
                        Value::Array(folder.apps.into_iter().map(Value::String).collect()),
                    );
                    return obj;
                }
            }
            Type::Widget => {
                if let Some(widget) = &self.m_widget {
                    if let Value::Object(obj) = widget.lock().unwrap().to_json() {
                        return obj;
                    }
                }
            }
            Type::None => {
                let mut obj = JsonObject::new();
                obj.insert("type".to_string(), Value::String("none".to_string()));
                return obj;
            }
        }
        JsonObject::new()
    }

    pub fn delegate_type(&self) -> Type {
        self.m_type
    }

    pub fn application(&self) -> Option<Arc<Mutex<FolioApplication>>> {
        self.m_application.clone()
    }

    pub fn folder(&self) -> Option<Arc<Mutex<FolioApplicationFolder>>> {
        self.m_folder.clone()
    }

    pub fn widget(&self) -> Option<Arc<Mutex<FolioWidget>>> {
        self.m_widget.clone()
    }
}

pub struct FolioPageDelegate {
    base: FolioDelegate,
    m_home_screen: Option<Arc<Mutex<HomeScreen>>>,
    m_real_row: i32,
    m_real_column: i32,
    m_row: i32,
    m_column: i32,
    row_changed_handlers: Vec<Box<dyn FnMut() + Send + 'static>>,
    column_changed_handlers: Vec<Box<dyn FnMut() + Send + 'static>>,
    self_weak: Weak<Mutex<FolioPageDelegate>>,
}

impl FolioPageDelegate {
    pub fn new(
        row: i32,
        column: i32,
        home_screen: Option<Arc<Mutex<HomeScreen>>>,
    ) -> FolioPageDelegatePtr {
        let arc = Arc::new(Mutex::new(Self {
            base: FolioDelegate::new(),
            m_home_screen: home_screen,
            m_real_row: 0,
            m_real_column: 0,
            m_row: row,
            m_column: column,
            row_changed_handlers: Vec::new(),
            column_changed_handlers: Vec::new(),
            self_weak: Weak::new(),
        }));
        Self::init(&arc);
        arc
    }

    pub fn from_application(
        row: i32,
        column: i32,
        application: Arc<Mutex<FolioApplication>>,
        home_screen: Option<Arc<Mutex<HomeScreen>>>,
    ) -> FolioPageDelegatePtr {
        let arc = Arc::new(Mutex::new(Self {
            base: FolioDelegate::from_application(application),
            m_home_screen: home_screen,
            m_real_row: 0,
            m_real_column: 0,
            m_row: row,
            m_column: column,
            row_changed_handlers: Vec::new(),
            column_changed_handlers: Vec::new(),
            self_weak: Weak::new(),
        }));
        Self::init(&arc);
        arc
    }

    pub fn from_folder(
        row: i32,
        column: i32,
        folder: Arc<Mutex<FolioApplicationFolder>>,
        home_screen: Option<Arc<Mutex<HomeScreen>>>,
    ) -> FolioPageDelegatePtr {
        let arc = Arc::new(Mutex::new(Self {
            base: FolioDelegate::from_folder(folder),
            m_home_screen: home_screen,
            m_real_row: 0,
            m_real_column: 0,
            m_row: row,
            m_column: column,
            row_changed_handlers: Vec::new(),
            column_changed_handlers: Vec::new(),
            self_weak: Weak::new(),
        }));
        Self::init(&arc);
        arc
    }

    pub fn from_widget(
        row: i32,
        column: i32,
        widget: Arc<Mutex<FolioWidget>>,
        home_screen: Option<Arc<Mutex<HomeScreen>>>,
    ) -> FolioPageDelegatePtr {
        let arc = Arc::new(Mutex::new(Self {
            base: FolioDelegate::from_widget(widget),
            m_home_screen: home_screen,
            m_real_row: 0,
            m_real_column: 0,
            m_row: row,
            m_column: column,
            row_changed_handlers: Vec::new(),
            column_changed_handlers: Vec::new(),
            self_weak: Weak::new(),
        }));
        Self::init(&arc);
        arc
    }

    pub fn from_delegate(
        row: i32,
        column: i32,
        delegate: &FolioDelegatePtr,
        home_screen: Option<Arc<Mutex<HomeScreen>>>,
    ) -> FolioPageDelegatePtr {
        let base = delegate.lock().unwrap().clone();
        let arc = Arc::new(Mutex::new(Self {
            base,
            m_home_screen: home_screen,
            m_real_row: 0,
            m_real_column: 0,
            m_row: row,
            m_column: column,
            row_changed_handlers: Vec::new(),
            column_changed_handlers: Vec::new(),
            self_weak: Weak::new(),
        }));
        Self::init(&arc);
        arc
    }

    fn init(arc: &FolioPageDelegatePtr) {
        let weak = Arc::downgrade(arc);
        let (home_screen, widget) = {
            let mut guard = arc.lock().unwrap();
            guard.self_weak = weak.clone();

            let Some(home_screen) = guard.m_home_screen.clone() else {
                return;
            };
            let home_screen_state_arc = home_screen.lock().unwrap().home_screen_state();
            let (orientation, page_rows, page_columns) = {
                let state = home_screen_state_arc.lock().unwrap();
                (
                    state.page_orientation(),
                    state.page_rows(),
                    state.page_columns(),
                )
            };

            let (widget_grid_height, widget_grid_width) = if let Some(w) = &guard.base.m_widget {
                let w_guard = w.lock().unwrap();
                (w_guard.real_grid_height(), w_guard.real_grid_width())
            } else {
                (0, 0)
            };
            let has_widget = guard.base.m_widget.is_some();

            // we have to use the "real" rows and columns, so fetch them from FolioSettings instead of HomeScreenState
            match orientation {
                PageOrientation::RegularPosition => {
                    guard.m_real_row = guard.m_row;
                    guard.m_real_column = guard.m_column;
                }
                PageOrientation::RotateClockwise => {
                    guard.m_real_row = page_columns - guard.m_column - 1;
                    guard.m_real_column = guard.m_row;

                    if has_widget {
                        // since top-left in cw is bottom-left in portrait
                        guard.m_real_row -= widget_grid_height - 1;
                    }
                }
                PageOrientation::RotateCounterClockwise => {
                    guard.m_real_row = guard.m_column;
                    guard.m_real_column = page_rows - guard.m_row - 1;

                    if has_widget {
                        // since top-left in ccw is top-right in portrait
                        guard.m_real_column -= widget_grid_width - 1;
                    }
                }
                PageOrientation::RotateUpsideDown => {
                    guard.m_real_row = page_rows - guard.m_row - 1;
                    guard.m_real_column = page_columns - guard.m_column - 1;

                    if has_widget {
                        // since top-left in upside-down is bottom-right in portrait
                        guard.m_real_row -= widget_grid_height - 1;
                        guard.m_real_column -= widget_grid_width - 1;
                    }
                }
            }

            (home_screen, guard.base.m_widget.clone())
        };

        if let Some(widget_arc) = widget {
            let weak_for_widget = weak.clone();
            widget_arc
                .lock()
                .unwrap()
                .on_real_top_left_position_changed(move |row_offset, column_offset| {
                    if let Some(this_arc) = weak_for_widget.upgrade() {
                        let mut this = this_arc.lock().unwrap();
                        this.m_real_row += row_offset;
                        this.m_real_column += column_offset;
                    }
                });
        }

        let home_screen_state_arc = home_screen.lock().unwrap().home_screen_state();
        home_screen_state_arc
            .lock()
            .unwrap()
            .on_page_orientation_changed(move || {
                if let Some(this_arc) = weak.upgrade() {
                    let (hs_opt, real_row, real_column, delegate_snapshot) = {
                        let this = this_arc.lock().unwrap();
                        (
                            this.m_home_screen.clone(),
                            this.m_real_row,
                            this.m_real_column,
                            this.base.clone(),
                        )
                    };
                    if let Some(hs) = hs_opt {
                        let new_row = Self::get_translated_top_left_row(
                            &hs,
                            real_row,
                            real_column,
                            &delegate_snapshot,
                        );
                        let new_col = Self::get_translated_top_left_column(
                            &hs,
                            real_row,
                            real_column,
                            &delegate_snapshot,
                        );
                        let mut this = this_arc.lock().unwrap();
                        this.set_row_only(new_row);
                        this.set_column_only(new_col);
                    }
                }
            });
    }

    pub fn from_json(
        obj: &JsonObject,
        home_screen: &Arc<Mutex<HomeScreen>>,
    ) -> Option<FolioPageDelegatePtr> {
        let fd = FolioDelegate::from_json(obj, home_screen)?;

        let real_row = obj.get("row").and_then(Value::as_i64).unwrap_or(0) as i32;
        let real_column = obj.get("column").and_then(Value::as_i64).unwrap_or(0) as i32;

        let (row, column) = {
            let fd_guard = fd.lock().unwrap();
            let row =
                Self::get_translated_top_left_row(home_screen, real_row, real_column, &fd_guard);
            let column =
                Self::get_translated_top_left_column(home_screen, real_row, real_column, &fd_guard);
            (row, column)
        };

        let delegate = Self::from_delegate(row, column, &fd, Some(Arc::clone(home_screen)));
        drop(fd);

        Some(delegate)
    }

    pub fn get_translated_top_left_row(
        home_screen: &Arc<Mutex<HomeScreen>>,
        real_row: i32,
        real_column: i32,
        fd: &FolioDelegate,
    ) -> i32 {
        let row = Self::get_translated_row(home_screen, real_row, real_column);
        let column = Self::get_translated_column(home_screen, real_row, real_column);

        // special logic to return "top left" for widgets, since they take more than one tile
        if fd.delegate_type() == Type::Widget {
            if let Some(widget) = &fd.m_widget {
                return widget.lock().unwrap().top_left_corner(row, column).row;
            }
        }
        row
    }

    pub fn get_translated_top_left_column(
        home_screen: &Arc<Mutex<HomeScreen>>,
        real_row: i32,
        real_column: i32,
        fd: &FolioDelegate,
    ) -> i32 {
        let row = Self::get_translated_row(home_screen, real_row, real_column);
        let column = Self::get_translated_column(home_screen, real_row, real_column);

        // special logic to return "top left" for widgets, since they take more than one tile
        if fd.delegate_type() == Type::Widget {
            if let Some(widget) = &fd.m_widget {
                return widget.lock().unwrap().top_left_corner(row, column).column;
            }
        }
        column
    }

    pub fn get_translated_row(
        home_screen: &Arc<Mutex<HomeScreen>>,
        real_row: i32,
        real_column: i32,
    ) -> i32 {
        let (home_screen_state, folio_settings): (
            Arc<Mutex<HomeScreenState>>,
            Arc<Mutex<FolioSettings>>,
        ) = {
            let hs = home_screen.lock().unwrap();
            (hs.home_screen_state(), hs.folio_settings())
        };

        let orientation = home_screen_state.lock().unwrap().page_orientation();

        // we have to use the "real" rows and columns, so fetch them from FolioSettings instead of HomeScreenState
        match orientation {
            PageOrientation::RegularPosition => real_row,
            PageOrientation::RotateClockwise => real_column,
            PageOrientation::RotateCounterClockwise => {
                folio_settings.lock().unwrap().home_screen_columns() - real_column - 1
            }
            PageOrientation::RotateUpsideDown => {
                folio_settings.lock().unwrap().home_screen_rows() - real_row - 1
            }
        }
    }

    pub fn get_translated_column(
        home_screen: &Arc<Mutex<HomeScreen>>,
        real_row: i32,
        real_column: i32,
    ) -> i32 {
        let (home_screen_state, folio_settings): (
            Arc<Mutex<HomeScreenState>>,
            Arc<Mutex<FolioSettings>>,
        ) = {
            let hs = home_screen.lock().unwrap();
            (hs.home_screen_state(), hs.folio_settings())
        };

        let orientation = home_screen_state.lock().unwrap().page_orientation();

        // we have to use the "real" rows and columns, so fetch them from FolioSettings instead of HomeScreenState
        match orientation {
            PageOrientation::RegularPosition => real_column,
            PageOrientation::RotateClockwise => {
                folio_settings.lock().unwrap().home_screen_rows() - real_row - 1
            }
            PageOrientation::RotateCounterClockwise => real_row,
            PageOrientation::RotateUpsideDown => {
                folio_settings.lock().unwrap().home_screen_columns() - real_column - 1
            }
        }
    }

    pub fn to_json(&self) -> JsonObject {
        let mut o = self.base.to_json();
        o.insert("row".to_string(), Value::from(self.m_real_row));
        o.insert("column".to_string(), Value::from(self.m_real_column));
        o
    }

    pub fn delegate_type(&self) -> Type {
        self.base.delegate_type()
    }

    pub fn application(&self) -> Option<Arc<Mutex<FolioApplication>>> {
        self.base.application()
    }

    pub fn folder(&self) -> Option<Arc<Mutex<FolioApplicationFolder>>> {
        self.base.folder()
    }

    pub fn widget(&self) -> Option<Arc<Mutex<FolioWidget>>> {
        self.base.widget()
    }

    pub fn as_delegate(&self) -> &FolioDelegate {
        &self.base
    }

    pub fn row(&self) -> i32 {
        self.m_row
    }

    pub fn set_row(&mut self, row: i32) {
        if self.m_row != row {
            if let Some(home_screen) = &self.m_home_screen {
                let home_screen_state = home_screen.lock().unwrap().home_screen_state();
                let orientation = home_screen_state.lock().unwrap().page_orientation();

                // adjust stored data too
                match orientation {
                    PageOrientation::RegularPosition => {
                        self.m_real_row = row;
                    }
                    PageOrientation::RotateClockwise => {
                        self.m_real_column += row - self.m_row;
                    }
                    PageOrientation::RotateCounterClockwise => {
                        self.m_real_column += self.m_row - row;
                    }
                    PageOrientation::RotateUpsideDown => {
                        self.m_real_row += self.m_row - row;
                    }
                }
            }

            self.set_row_only(row);
        }
    }

    fn set_row_only(&mut self, row: i32) {
        if self.m_row != row {
            self.m_row = row;
            for handler in &mut self.row_changed_handlers {
                handler();
            }
        }
    }

    pub fn column(&self) -> i32 {
        self.m_column
    }

    pub fn set_column(&mut self, column: i32) {
        if self.m_column != column {
            if let Some(home_screen) = &self.m_home_screen {
                let home_screen_state = home_screen.lock().unwrap().home_screen_state();
                let orientation = home_screen_state.lock().unwrap().page_orientation();

                // adjust stored data too
                match orientation {
                    PageOrientation::RegularPosition => {
                        self.m_real_column = column;
                    }
                    PageOrientation::RotateClockwise => {
                        self.m_real_row += self.m_column - column;
                    }
                    PageOrientation::RotateCounterClockwise => {
                        self.m_real_row += column - self.m_column;
                    }
                    PageOrientation::RotateUpsideDown => {
                        self.m_real_column += self.m_column - column;
                    }
                }
            }

            self.set_column_only(column);
        }
    }

    fn set_column_only(&mut self, column: i32) {
        if self.m_column != column {
            self.m_column = column;
            for handler in &mut self.column_changed_handlers {
                handler();
            }
        }
    }

    pub fn shared_page_delegate(&self) -> Option<FolioPageDelegatePtr> {
        self.self_weak.upgrade()
    }

    pub fn on_row_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.row_changed_handlers.push(Box::new(handler));
    }

    pub fn on_column_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.column_changed_handlers.push(Box::new(handler));
    }
}
