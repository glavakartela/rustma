// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2021 Vlad Zahorodnii <vlad.zahorodnii@kde.org>
// SPDX-FileCopyrightText: 2024 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{SystemTime, UNIX_EPOCH};

pub const DISPLAY_ROLE: i32 = 0;
pub const USER_ROLE: i32 = 0x0100;

pub const WINDOW_ROLE: i32 = Roles::WindowRole as i32;
pub const OUTPUT_ROLE: i32 = Roles::OutputRole as i32;
pub const DESKTOP_ROLE: i32 = Roles::DesktopRole as i32;
pub const ACTIVITY_ROLE: i32 = Roles::ActivityRole as i32;
pub const LAST_ACTIVATED_ROLE: i32 = Roles::LastActivatedRole as i32;

static NEXT_WINDOW_ID: AtomicU64 = AtomicU64::new(1);

fn current_msecs_since_epoch() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum Roles {
    WindowRole = USER_ROLE + 1,
    OutputRole = USER_ROLE + 2,
    DesktopRole = USER_ROLE + 3,
    ActivityRole = USER_ROLE + 4,
    LastActivatedRole = USER_ROLE + 5,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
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
        if row >= 0 && column >= 0 {
            Self {
                row,
                column,
                valid: true,
            }
        } else {
            Self::invalid()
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

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Output {
    pub id: String,
    pub name: String,
}

impl Output {
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct VirtualDesktop {
    pub id: String,
    pub name: String,
    pub x11_desktop_number: u32,
}

impl VirtualDesktop {
    pub fn new(id: impl Into<String>, name: impl Into<String>, x11_desktop_number: u32) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            x11_desktop_number,
        }
    }
}

type NotifyCallback = Arc<Mutex<dyn FnMut() + Send>>;
type WindowCallback = Arc<Mutex<dyn FnMut(Arc<Window>) + Send>>;

pub struct Window {
    id: u64,
    output: Mutex<Option<Arc<Output>>>,
    desktops: Mutex<Vec<Arc<VirtualDesktop>>>,
    activities: Mutex<Vec<String>>,
    desktops_changed_callbacks: Mutex<Vec<NotifyCallback>>,
    output_changed_callbacks: Mutex<Vec<NotifyCallback>>,
    activities_changed_callbacks: Mutex<Vec<NotifyCallback>>,
}

impl fmt::Debug for Window {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Window")
            .field("id", &self.id)
            .field("output", &self.output())
            .field("desktops", &self.desktops())
            .field("activities", &self.activities())
            .finish()
    }
}

impl PartialEq for Window {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for Window {}

impl Default for Window {
    fn default() -> Self {
        Self::new()
    }
}

impl Window {
    pub fn new() -> Self {
        Self {
            id: NEXT_WINDOW_ID.fetch_add(1, Ordering::Relaxed),
            output: Mutex::new(None),
            desktops: Mutex::new(Vec::new()),
            activities: Mutex::new(Vec::new()),
            desktops_changed_callbacks: Mutex::new(Vec::new()),
            output_changed_callbacks: Mutex::new(Vec::new()),
            activities_changed_callbacks: Mutex::new(Vec::new()),
        }
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn output(&self) -> Option<Arc<Output>> {
        self.output.lock().unwrap().clone()
    }

    pub fn set_output(&self, output: Option<Arc<Output>>) {
        {
            let mut guard = self.output.lock().unwrap();
            if *guard == output {
                return;
            }
            *guard = output;
        }
        Self::emit_callbacks(&self.output_changed_callbacks);
    }

    pub fn desktops(&self) -> Vec<Arc<VirtualDesktop>> {
        self.desktops.lock().unwrap().clone()
    }

    pub fn set_desktops(&self, desktops: Vec<Arc<VirtualDesktop>>) {
        {
            let mut guard = self.desktops.lock().unwrap();
            if *guard == desktops {
                return;
            }
            *guard = desktops;
        }
        Self::emit_callbacks(&self.desktops_changed_callbacks);
    }

    pub fn activities(&self) -> Vec<String> {
        self.activities.lock().unwrap().clone()
    }

    pub fn set_activities(&self, activities: Vec<String>) {
        {
            let mut guard = self.activities.lock().unwrap();
            if *guard == activities {
                return;
            }
            *guard = activities;
        }
        Self::emit_callbacks(&self.activities_changed_callbacks);
    }

    pub fn on_desktops_changed<F>(&self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.desktops_changed_callbacks
            .lock()
            .unwrap()
            .push(Arc::new(Mutex::new(handler)));
    }

    pub fn on_output_changed<F>(&self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.output_changed_callbacks
            .lock()
            .unwrap()
            .push(Arc::new(Mutex::new(handler)));
    }

    pub fn on_activities_changed<F>(&self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.activities_changed_callbacks
            .lock()
            .unwrap()
            .push(Arc::new(Mutex::new(handler)));
    }

    fn emit_callbacks(list: &Mutex<Vec<NotifyCallback>>) {
        let callbacks = list.lock().unwrap().clone();
        for cb in callbacks {
            (cb.lock().unwrap())();
        }
    }
}

pub struct Workspace {
    windows: Mutex<Vec<Arc<Window>>>,
    active_window: Mutex<Option<Arc<Window>>>,
    window_added_callbacks: Mutex<Vec<WindowCallback>>,
    window_removed_callbacks: Mutex<Vec<WindowCallback>>,
    window_activated_callbacks: Mutex<Vec<NotifyCallback>>,
}

impl fmt::Debug for Workspace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Workspace")
            .field("windows", &self.windows())
            .field("active_window", &self.active_window())
            .finish()
    }
}

impl Default for Workspace {
    fn default() -> Self {
        Self::new()
    }
}

impl Workspace {
    pub fn new() -> Self {
        Self {
            windows: Mutex::new(Vec::new()),
            active_window: Mutex::new(None),
            window_added_callbacks: Mutex::new(Vec::new()),
            window_removed_callbacks: Mutex::new(Vec::new()),
            window_activated_callbacks: Mutex::new(Vec::new()),
        }
    }

    pub fn windows(&self) -> Vec<Arc<Window>> {
        self.windows.lock().unwrap().clone()
    }

    pub fn active_window(&self) -> Option<Arc<Window>> {
        self.active_window.lock().unwrap().clone()
    }

    pub fn add_window(&self, window: Arc<Window>) {
        self.windows.lock().unwrap().push(Arc::clone(&window));
        let callbacks = self.window_added_callbacks.lock().unwrap().clone();
        for cb in callbacks {
            (cb.lock().unwrap())(Arc::clone(&window));
        }
    }

    pub fn remove_window(&self, window: &Window) {
        let removed = {
            let mut windows = self.windows.lock().unwrap();
            windows
                .iter()
                .position(|w| w.id() == window.id())
                .map(|idx| windows.remove(idx))
        };

        if let Some(removed_window) = removed {
            {
                let mut active = self.active_window.lock().unwrap();
                if active
                    .as_ref()
                    .is_some_and(|w| w.id() == removed_window.id())
                {
                    *active = None;
                }
            }
            let callbacks = self.window_removed_callbacks.lock().unwrap().clone();
            for cb in callbacks {
                (cb.lock().unwrap())(Arc::clone(&removed_window));
            }
        }
    }

    pub fn set_active_window(&self, window: Option<Arc<Window>>) {
        *self.active_window.lock().unwrap() = window;
        let callbacks = self.window_activated_callbacks.lock().unwrap().clone();
        for cb in callbacks {
            (cb.lock().unwrap())();
        }
    }

    pub fn on_window_added<F>(&self, handler: F)
    where
        F: FnMut(Arc<Window>) + Send + 'static,
    {
        self.window_added_callbacks
            .lock()
            .unwrap()
            .push(Arc::new(Mutex::new(handler)));
    }

    pub fn on_window_removed<F>(&self, handler: F)
    where
        F: FnMut(Arc<Window>) + Send + 'static,
    {
        self.window_removed_callbacks
            .lock()
            .unwrap()
            .push(Arc::new(Mutex::new(handler)));
    }

    pub fn on_window_activated<F>(&self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.window_activated_callbacks
            .lock()
            .unwrap()
            .push(Arc::new(Mutex::new(handler)));
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ModelValue {
    None,
    Window(Arc<Window>),
    Output(Option<Arc<Output>>),
    Desktops(Vec<Arc<VirtualDesktop>>),
    Activities(Vec<String>),
    LastActivated(i64),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelEvent {
    RowsAboutToBeInserted {
        parent: ModelIndex,
        first: i32,
        last: i32,
    },
    RowsInserted {
        parent: ModelIndex,
        first: i32,
        last: i32,
    },
    RowsAboutToBeRemoved {
        parent: ModelIndex,
        first: i32,
        last: i32,
    },
    RowsRemoved {
        parent: ModelIndex,
        first: i32,
        last: i32,
    },
    DataChanged {
        top_left: ModelIndex,
        bottom_right: ModelIndex,
        roles: Vec<i32>,
    },
}

type DataChangedHandler = Box<dyn FnMut(ModelIndex, ModelIndex, &[i32]) + Send>;

pub struct TaskModel {
    workspace: Arc<Workspace>,
    // i64 - Last activated timestamp
    windows: Vec<(Arc<Window>, i64)>,
    events: Vec<ModelEvent>,
    data_changed_handlers: Vec<DataChangedHandler>,
    self_weak: Weak<Mutex<TaskModel>>,
}

impl fmt::Debug for TaskModel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TaskModel")
            .field("workspace", &self.workspace)
            .field("windows", &self.windows)
            .field("events", &self.events)
            .finish()
    }
}

impl TaskModel {
    pub fn new(workspace: Arc<Workspace>) -> Self {
        let windows = workspace.windows();
        let current_time = current_msecs_since_epoch();

        let mut model_windows = Vec::with_capacity(windows.len());
        for window in windows {
            model_windows.push((window, current_time));
        }

        Self {
            workspace,
            windows: model_windows,
            events: Vec::new(),
            data_changed_handlers: Vec::new(),
            self_weak: Weak::new(),
        }
    }

    pub fn new_shared(workspace: Arc<Workspace>) -> Arc<Mutex<Self>> {
        let model = Arc::new(Mutex::new(Self::new(Arc::clone(&workspace))));
        let weak = Arc::downgrade(&model);

        {
            let mut guard = model.lock().unwrap();
            guard.self_weak = weak.clone();
            let existing: Vec<Arc<Window>> =
                guard.windows.iter().map(|(w, _)| Arc::clone(w)).collect();
            for window in existing {
                guard.setup_window_connections(&window);
            }
        }

        let weak_added = weak.clone();
        workspace.on_window_added(move |window| {
            if let Some(model) = weak_added.upgrade() {
                model.lock().unwrap().handle_window_added(window);
            }
        });

        let weak_removed = weak.clone();
        workspace.on_window_removed(move |window| {
            if let Some(model) = weak_removed.upgrade() {
                model.lock().unwrap().handle_window_removed(&window);
            }
        });

        let weak_activated = weak;
        workspace.on_window_activated(move || {
            if let Some(model) = weak_activated.upgrade() {
                model.lock().unwrap().handle_active_window_changed();
            }
        });

        model
    }

    pub fn role_names(&self) -> HashMap<i32, String> {
        let mut roles = HashMap::new();
        roles.insert(DISPLAY_ROLE, String::from("display"));
        roles.insert(WINDOW_ROLE, String::from("window"));
        roles.insert(OUTPUT_ROLE, String::from("output"));
        roles.insert(DESKTOP_ROLE, String::from("desktop"));
        roles.insert(ACTIVITY_ROLE, String::from("activity"));
        roles
    }

    pub fn data(&self, index: ModelIndex, role: i32) -> ModelValue {
        if !index.is_valid() || index.row() < 0 || (index.row() as usize) >= self.windows.len() {
            return ModelValue::None;
        }

        let (window, last_activated) = &self.windows[index.row() as usize];
        match role {
            DISPLAY_ROLE | WINDOW_ROLE => ModelValue::Window(Arc::clone(window)),
            OUTPUT_ROLE => ModelValue::Output(window.output()),
            DESKTOP_ROLE => ModelValue::Desktops(window.desktops()),
            ACTIVITY_ROLE => ModelValue::Activities(window.activities()),
            LAST_ACTIVATED_ROLE => ModelValue::LastActivated(*last_activated),
            _ => ModelValue::None,
        }
    }

    pub fn row_count(&self, parent: ModelIndex) -> i32 {
        if parent.is_valid() {
            0
        } else {
            self.windows.len() as i32
        }
    }

    pub fn take_events(&mut self) -> Vec<ModelEvent> {
        std::mem::take(&mut self.events)
    }

    pub fn on_data_changed<F>(&mut self, handler: F)
    where
        F: FnMut(ModelIndex, ModelIndex, &[i32]) + Send + 'static,
    {
        self.data_changed_handlers.push(Box::new(handler));
    }

    pub fn mark_role_changed(&mut self, window: &Window, role: i32) {
        let window_index = self
            .windows
            .iter()
            .position(|(w, _)| w.id() == window.id())
            .map(|i| i as i32)
            .unwrap_or(-1);

        let row = ModelIndex::new(window_index, 0);
        self.emit_data_changed(row, row, vec![role]);
    }

    pub fn handle_window_added(&mut self, window: Arc<Window>) {
        let insert_row = self.windows.len() as i32;
        self.events.push(ModelEvent::RowsAboutToBeInserted {
            parent: ModelIndex::invalid(),
            first: insert_row,
            last: insert_row,
        });
        let current_time = current_msecs_since_epoch();
        self.windows.push((Arc::clone(&window), current_time));
        self.events.push(ModelEvent::RowsInserted {
            parent: ModelIndex::invalid(),
            first: insert_row,
            last: insert_row,
        });

        self.setup_window_connections(&window);
    }

    pub fn handle_window_removed(&mut self, window: &Window) {
        let index = self.windows.iter().position(|(w, _)| w.id() == window.id());
        assert!(index.is_some(), "Window not found in TaskModel");
        let index = index.unwrap();
        let row = index as i32;

        self.events.push(ModelEvent::RowsAboutToBeRemoved {
            parent: ModelIndex::invalid(),
            first: row,
            last: row,
        });
        self.windows.remove(index);
        self.events.push(ModelEvent::RowsRemoved {
            parent: ModelIndex::invalid(),
            first: row,
            last: row,
        });
    }

    pub fn handle_active_window_changed(&mut self) {
        let Some(window) = self.workspace.active_window() else {
            return;
        };

        let current_time = current_msecs_since_epoch();
        let mut changed_rows = Vec::new();
        for (i, (entry_window, last_activated)) in self.windows.iter_mut().enumerate() {
            if entry_window.id() == window.id() {
                *last_activated = current_time;
                changed_rows.push(i as i32);
            }
        }

        for row in changed_rows {
            let idx = ModelIndex::new(row, 0);
            self.emit_data_changed(idx, idx, vec![LAST_ACTIVATED_ROLE]);
        }
    }

    fn setup_window_connections(&self, window: &Arc<Window>) {
        if self.self_weak.strong_count() == 0 {
            return;
        }

        let weak_desktops = self.self_weak.clone();
        let win_desktops = Arc::clone(window);
        window.on_desktops_changed(move || {
            if let Some(model) = weak_desktops.upgrade() {
                model
                    .lock()
                    .unwrap()
                    .mark_role_changed(&win_desktops, DESKTOP_ROLE);
            }
        });

        let weak_output = self.self_weak.clone();
        let win_output = Arc::clone(window);
        window.on_output_changed(move || {
            if let Some(model) = weak_output.upgrade() {
                model
                    .lock()
                    .unwrap()
                    .mark_role_changed(&win_output, OUTPUT_ROLE);
            }
        });

        let weak_activities = self.self_weak.clone();
        let win_activities = Arc::clone(window);
        window.on_activities_changed(move || {
            if let Some(model) = weak_activities.upgrade() {
                model
                    .lock()
                    .unwrap()
                    .mark_role_changed(&win_activities, ACTIVITY_ROLE);
            }
        });
    }

    fn emit_data_changed(
        &mut self,
        top_left: ModelIndex,
        bottom_right: ModelIndex,
        roles: Vec<i32>,
    ) {
        for handler in &mut self.data_changed_handlers {
            handler(top_left, bottom_right, &roles);
        }
        self.events.push(ModelEvent::DataChanged {
            top_left,
            bottom_right,
            roles,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn role_names_match_original() {
        let ws = Arc::new(Workspace::new());
        let model = TaskModel::new(ws);
        let roles = model.role_names();
        assert_eq!(
            roles.get(&DISPLAY_ROLE).map(String::as_str),
            Some("display")
        );
        assert_eq!(roles.get(&WINDOW_ROLE).map(String::as_str), Some("window"));
        assert_eq!(roles.get(&OUTPUT_ROLE).map(String::as_str), Some("output"));
        assert_eq!(
            roles.get(&DESKTOP_ROLE).map(String::as_str),
            Some("desktop")
        );
        assert_eq!(
            roles.get(&ACTIVITY_ROLE).map(String::as_str),
            Some("activity")
        );
        assert!(!roles.contains_key(&LAST_ACTIVATED_ROLE));
    }

    #[test]
    fn tracks_windows_and_role_updates() {
        let ws = Arc::new(Workspace::new());
        let w1 = Arc::new(Window::new());
        ws.add_window(Arc::clone(&w1));

        let model = TaskModel::new_shared(Arc::clone(&ws));
        assert_eq!(model.lock().unwrap().row_count(ModelIndex::invalid()), 1);
        assert_eq!(model.lock().unwrap().row_count(ModelIndex::new(0, 0)), 0);

        let out = Arc::new(Output::new("out-1", "DSI-1"));
        w1.set_output(Some(Arc::clone(&out)));
        let events = model.lock().unwrap().take_events();
        assert!(events.contains(&ModelEvent::DataChanged {
            top_left: ModelIndex::new(0, 0),
            bottom_right: ModelIndex::new(0, 0),
            roles: vec![OUTPUT_ROLE],
        }));

        let w2 = Arc::new(Window::new());
        ws.add_window(Arc::clone(&w2));
        assert_eq!(model.lock().unwrap().row_count(ModelIndex::invalid()), 2);
        assert_eq!(
            model
                .lock()
                .unwrap()
                .data(ModelIndex::new(1, 0), WINDOW_ROLE),
            ModelValue::Window(Arc::clone(&w2))
        );

        ws.set_active_window(Some(Arc::clone(&w2)));
        let active_events = model.lock().unwrap().take_events();
        assert!(active_events.contains(&ModelEvent::DataChanged {
            top_left: ModelIndex::new(1, 0),
            bottom_right: ModelIndex::new(1, 0),
            roles: vec![LAST_ACTIVATED_ROLE],
        }));

        ws.remove_window(&w1);
        assert_eq!(model.lock().unwrap().row_count(ModelIndex::invalid()), 1);
    }
}
