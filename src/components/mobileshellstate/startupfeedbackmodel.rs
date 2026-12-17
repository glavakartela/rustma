// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2024 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::collections::HashMap;
use std::fmt;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

const STARTUP_FEEDBACK_TIMEOUT_MS: u64 = 8000;

/// `Qt::UserRole`, the first role id available to application models.
pub const DELEGATE_ROLE: i32 = 0x0100;
/// `StartupFeedbackModel::ScreenRole` (`Qt::UserRole + 1`).
pub const SCREEN_ROLE: i32 = 0x0101;

type VoidHandler = Box<dyn FnMut() + Send + 'static>;

/// Minimal stand-in for `QModelIndex`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
            valid: true,
        }
    }

    pub fn is_valid(&self) -> bool {
        self.valid
    }

    pub fn row(&self) -> i32 {
        self.row
    }

    pub fn column(&self) -> i32 {
        self.column
    }
}

impl Default for ModelIndex {
    fn default() -> Self {
        Self::invalid()
    }
}

/// Minimal stand-in for `QVariant` as returned by `StartupFeedbackModel::data`.
#[derive(Clone, Debug, PartialEq)]
pub enum ModelValue {
    Invalid,
    Delegate(StartupFeedback),
    Screen(i32),
}

/// Notifications emitted by the model in place of Qt's model signals.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelEvent {
    RowsAboutToBeInserted { first: i32, last: i32 },
    RowsInserted { first: i32, last: i32 },
    RowsAboutToBeRemoved { first: i32, last: i32 },
    RowsRemoved { first: i32, last: i32 },
    ActiveWindowIsStartupFeedbackChanged,
}

/// Emulates `QTimer` owned by a `StartupFeedback`.
///
/// BLOCKED(port): the crate has no Qt event loop; timer expiry is delivered by
/// a worker thread and drained through `StartupFeedbackModel::process_pending_events`.
struct TimeoutTimer {
    receiver: Option<Receiver<()>>,
}

impl TimeoutTimer {
    fn new() -> Self {
        Self { receiver: None }
    }

    fn start(&mut self, duration: Duration) {
        let (sender, receiver) = mpsc::channel();
        self.receiver = Some(receiver);
        thread::spawn(move || {
            thread::sleep(duration);
            let _ = sender.send(());
        });
    }

    fn take_timeout(&mut self) -> bool {
        let fired = match self.receiver.as_ref() {
            Some(receiver) => match receiver.try_recv() {
                Ok(()) => true,
                Err(TryRecvError::Empty) => return false,
                Err(TryRecvError::Disconnected) => true,
            },
            None => return false,
        };
        self.receiver = None;
        fired
    }
}

struct StartupFeedbackInner {
    icon_name: String,
    title: String,
    storage_id: String,
    icon_start_x: f64,
    icon_start_y: f64,
    icon_size: f64,
    screen: i32,
    window_uuid: String,
    timeout_timer: TimeoutTimer,
    timeout_handlers: Vec<VoidHandler>,
}

/// Port of the `StartupFeedback` QObject.
///
/// The handle is shared (like a `QObject *`): clones refer to the same
/// instance, so `windowUuid` updates and the timeout timer are visible to the
/// model that owns the entry.
#[derive(Clone)]
pub struct StartupFeedback {
    inner: Arc<Mutex<StartupFeedbackInner>>,
}

impl StartupFeedback {
    pub fn new(
        icon_name: String,
        title: String,
        storage_id: String,
        icon_start_x: f64,
        icon_start_y: f64,
        icon_size: f64,
        screen: i32,
    ) -> Self {
        Self {
            inner: Arc::new(Mutex::new(StartupFeedbackInner {
                icon_name,
                title,
                storage_id,
                icon_start_x,
                icon_start_y,
                icon_size,
                screen,
                window_uuid: String::new(),
                timeout_timer: TimeoutTimer::new(),
                timeout_handlers: Vec::new(),
            })),
        }
    }

    pub fn icon_name(&self) -> String {
        self.lock().icon_name.clone()
    }

    pub fn title(&self) -> String {
        self.lock().title.clone()
    }

    pub fn storage_id(&self) -> String {
        self.lock().storage_id.clone()
    }

    pub fn icon_start_x(&self) -> f64 {
        self.lock().icon_start_x
    }

    pub fn icon_start_y(&self) -> f64 {
        self.lock().icon_start_y
    }

    pub fn icon_size(&self) -> f64 {
        self.lock().icon_size
    }

    pub fn screen(&self) -> i32 {
        self.lock().screen
    }

    /// Set by `StartupFeedbackModel`.
    pub fn window_uuid(&self) -> String {
        self.lock().window_uuid.clone()
    }

    /// Set by `StartupFeedbackModel`.
    pub fn set_window_uuid(&self, uuid: String) {
        self.lock().window_uuid = uuid;
    }

    pub fn start_timeout_timer(&self) {
        // Timeout of 5 seconds before closing
        let mut inner = self.lock();
        inner
            .timeout_timer
            .start(Duration::from_millis(STARTUP_FEEDBACK_TIMEOUT_MS));
    }

    pub fn on_timeout<F>(&self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.lock().timeout_handlers.push(Box::new(handler));
    }

    /// Emits the `timeout` signal.
    pub fn emit_timeout(&self) {
        let mut handlers = {
            let mut inner = self.lock();
            std::mem::take(&mut inner.timeout_handlers)
        };
        for handler in &mut handlers {
            handler();
        }
        self.lock().timeout_handlers.append(&mut handlers);
    }

    /// Returns `true` once the timeout timer has fired.
    pub fn take_timeout(&self) -> bool {
        let mut inner = self.lock();
        inner.timeout_timer.take_timeout()
    }

    /// Identity comparison, matching `m_list.indexOf(startupFeedback)`.
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner)
    }

    fn lock(&self) -> MutexGuard<'_, StartupFeedbackInner> {
        self.inner.lock().unwrap_or_else(|error| error.into_inner())
    }
}

impl Default for StartupFeedback {
    fn default() -> Self {
        Self::new(
            String::new(),
            String::new(),
            String::new(),
            0.0,
            0.0,
            0.0,
            0,
        )
    }
}

impl fmt::Debug for StartupFeedback {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let inner = self.lock();
        f.debug_struct("StartupFeedback")
            .field("icon_name", &inner.icon_name)
            .field("title", &inner.title)
            .field("storage_id", &inner.storage_id)
            .field("icon_start_x", &inner.icon_start_x)
            .field("icon_start_y", &inner.icon_start_y)
            .field("icon_size", &inner.icon_size)
            .field("screen", &inner.screen)
            .field("window_uuid", &inner.window_uuid)
            .finish()
    }
}

impl PartialEq for StartupFeedback {
    fn eq(&self, other: &Self) -> bool {
        self.ptr_eq(other)
    }
}

struct PlasmaWindowInner {
    app_id: String,
    title: String,
    uuid: String,
    active: bool,
    active_changed: Vec<VoidHandler>,
    unmapped: Vec<VoidHandler>,
}

/// Port of the subset of `KWayland::Client::PlasmaWindow` used by
/// `StartupFeedbackModel`.
///
/// BLOCKED(port): no KWayland Rust transport is present in this crate, so the
/// Plasma window handle is driven through its state and event methods instead
/// of being populated directly by the upstream KWayland registry client.
#[derive(Clone)]
pub struct PlasmaWindow {
    inner: Arc<Mutex<PlasmaWindowInner>>,
}

impl PlasmaWindow {
    pub fn new(
        app_id: impl Into<String>,
        title: impl Into<String>,
        uuid: impl Into<String>,
    ) -> Self {
        Self {
            inner: Arc::new(Mutex::new(PlasmaWindowInner {
                app_id: app_id.into(),
                title: title.into(),
                uuid: uuid.into(),
                active: false,
                active_changed: Vec::new(),
                unmapped: Vec::new(),
            })),
        }
    }

    pub fn app_id(&self) -> String {
        self.lock().app_id.clone()
    }

    pub fn title(&self) -> String {
        self.lock().title.clone()
    }

    pub fn uuid(&self) -> String {
        self.lock().uuid.clone()
    }

    pub fn is_active(&self) -> bool {
        self.lock().active
    }

    pub fn set_active(&self, active: bool) {
        let mut handlers = {
            let mut inner = self.lock();
            if inner.active == active {
                return;
            }
            inner.active = active;
            std::mem::take(&mut inner.active_changed)
        };
        for handler in &mut handlers {
            handler();
        }
        self.lock().active_changed.append(&mut handlers);
    }

    pub fn on_active_changed<F>(&self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.lock().active_changed.push(Box::new(handler));
    }

    pub fn on_unmapped<F>(&self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.lock().unmapped.push(Box::new(handler));
    }

    pub fn unmap(&self) {
        let mut handlers = {
            let mut inner = self.lock();
            std::mem::take(&mut inner.unmapped)
        };
        for handler in &mut handlers {
            handler();
        }
        self.lock().unmapped.append(&mut handlers);
    }

    fn lock(&self) -> MutexGuard<'_, PlasmaWindowInner> {
        self.inner.lock().unwrap_or_else(|error| error.into_inner())
    }
}

impl Default for PlasmaWindow {
    fn default() -> Self {
        Self::new(String::new(), String::new(), String::new())
    }
}

impl fmt::Debug for PlasmaWindow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let inner = self.lock();
        f.debug_struct("PlasmaWindow")
            .field("app_id", &inner.app_id)
            .field("title", &inner.title)
            .field("uuid", &inner.uuid)
            .field("active", &inner.active)
            .finish()
    }
}

/// Port of `StartupFeedbackModel` (`QAbstractListModel`).
pub struct StartupFeedbackModel {
    active_window_is_startup_feedback: bool,
    list: Vec<StartupFeedback>,
    active_window: Option<PlasmaWindow>,
    /// Entries waiting for their window to become active before removal
    /// (`connect(window, &PlasmaWindow::activeChanged, ...)`).
    pending_removals: Vec<(PlasmaWindow, StartupFeedback)>,
    events: Vec<ModelEvent>,
    active_window_is_startup_feedback_changed: Vec<VoidHandler>,
}

impl StartupFeedbackModel {
    pub fn new() -> Self {
        Self {
            active_window_is_startup_feedback: false,
            list: Vec::new(),
            active_window: None,
            pending_removals: Vec::new(),
            events: Vec::new(),
            active_window_is_startup_feedback_changed: Vec::new(),
        }
    }

    pub fn add_app(&mut self, startup_feedback: StartupFeedback) {
        let index = self.list.len() as i32;
        self.events.push(ModelEvent::RowsAboutToBeInserted {
            first: index,
            last: index,
        });

        self.list.push(startup_feedback.clone());
        self.update_active_window_is_startup_feedback();

        startup_feedback.start_timeout_timer();

        // The `timeout` connection is dispatched by `process_pending_events`,
        // which removes the row exactly like the original lambda.

        // Prepare state for active window being startupfeedback early, otherwise we have a race condition between
        // the Plasma window opening and the visual (causes panels to flash background color)
        self.active_window_is_startup_feedback = true;
        self.emit_active_window_is_startup_feedback_changed();

        self.events.push(ModelEvent::RowsInserted {
            first: index,
            last: index,
        });
    }

    pub fn row_count(&self, _parent: ModelIndex) -> i32 {
        self.list.len() as i32
    }

    pub fn data(&self, index: ModelIndex, role: i32) -> ModelValue {
        if !index.is_valid() {
            return ModelValue::Invalid;
        }

        let Some(delegate) = self.list.get(index.row() as usize) else {
            return ModelValue::Invalid;
        };

        match role {
            DELEGATE_ROLE => ModelValue::Delegate(delegate.clone()),
            SCREEN_ROLE => ModelValue::Screen(delegate.screen()),
            _ => ModelValue::Invalid,
        }
    }

    pub fn role_names(&self) -> HashMap<i32, String> {
        HashMap::from([
            (DELEGATE_ROLE, String::from("delegate")),
            (SCREEN_ROLE, String::from("screen")),
        ])
    }

    pub fn active_window_is_startup_feedback(&self) -> bool {
        self.active_window_is_startup_feedback
    }

    pub fn on_active_window_is_startup_feedback_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.active_window_is_startup_feedback_changed
            .push(Box::new(handler));
    }

    /// Drains the queued model signals (`beginInsertRows`/`endInsertRows`, ...).
    pub fn take_events(&mut self) -> Vec<ModelEvent> {
        std::mem::take(&mut self.events)
    }

    /// Entries currently held by the model, in row order.
    pub fn entries(&self) -> Vec<StartupFeedback> {
        self.list.clone()
    }

    /// `WindowListener::windowCreated` slot.
    pub fn on_window_opened(&mut self, window: Option<&PlasmaWindow>) {
        let Some(window) = window else {
            return;
        };

        let app_id = window.app_id();

        let mut index_to_remove = 0usize;

        // storageId may get suffixed with ".desktop", check for that
        const SUFFIX: &str = ".desktop";

        // Remove StartupFeedback when the respective window is created
        // NOTE: often, the window "appId" does not match the actual app storageId in third-party apps, so we can't rely on this.
        for (i, startup_feedback) in self.list.iter().enumerate() {
            let storage_id = startup_feedback.storage_id();
            if storage_id == app_id || storage_id == format!("{app_id}{SUFFIX}") {
                index_to_remove = i;
                break;
            }
        }

        // If no windows were matched, the oldest StartupFeedback (since indexToRemove = 0)
        // NOTE: This is our fallback if the window "appId" doesn't match anything.

        if self.list.len() > index_to_remove {
            let feedback_to_remove = self.list[index_to_remove].clone();

            // Only delete StartupFeedback once the window becomes active
            // -> There is a potential gap of time between when a window is created and when it is actually visible/active
            if window.is_active() {
                self.remove_feedback(&feedback_to_remove);
            } else {
                // NOTE(port): the original connects to `PlasmaWindow::activeChanged`;
                // the pending removal is completed by `process_pending_events`.
                self.pending_removals
                    .push((window.clone(), feedback_to_remove));
            }
        }
    }

    /// `WindowListener::plasmaWindowCreated` slot.
    pub fn on_plasma_window_opened(&mut self, window: Option<&PlasmaWindow>) {
        let Some(window) = window else {
            return;
        };

        // Fill in the respective StartupFeedback with the window uuid
        // Heuristic: window title should match
        let title = window.title();
        let uuid = window.uuid();
        for startup_feedback in &self.list {
            if startup_feedback.title() == title && startup_feedback.window_uuid().is_empty() {
                startup_feedback.set_window_uuid(uuid.clone());
            }
        }

        // Update variable that depends on window uuid
        self.update_active_window_is_startup_feedback();
    }

    /// `WindowListener::activeWindowChanged` slot.
    pub fn on_active_window_changed(&mut self, active_window: Option<PlasmaWindow>) {
        self.active_window = active_window;
        self.update_active_window_is_startup_feedback();
    }

    /// Dispatches the queued `QTimer::timeout` and `activeChanged` work.
    ///
    /// NOTE(port): the Qt event loop delivers these signals; the Rust port
    /// queues them and dispatches them whenever the model is polled.
    pub fn process_pending_events(&mut self) {
        let mut timed_out = Vec::new();
        for startup_feedback in &self.list {
            if startup_feedback.take_timeout() {
                timed_out.push(startup_feedback.clone());
            }
        }
        for startup_feedback in timed_out {
            startup_feedback.emit_timeout();
            self.remove_feedback(&startup_feedback);
        }

        let pending = std::mem::take(&mut self.pending_removals);
        let mut still_pending = Vec::new();
        let mut ready = Vec::new();
        for (window, startup_feedback) in pending {
            if window.is_active() {
                ready.push(startup_feedback);
            } else {
                still_pending.push((window, startup_feedback));
            }
        }
        self.pending_removals = still_pending;
        for startup_feedback in ready {
            self.remove_feedback(&startup_feedback);
        }
    }

    fn update_active_window_is_startup_feedback(&mut self) {
        let mut is_startup_feedback = false;

        if let Some(active_window) = &self.active_window {
            // Check if there exists a StartupFeedback window with the same id as the active window
            let uuid = active_window.uuid();
            for startup_feedback in &self.list {
                if startup_feedback.window_uuid() == uuid {
                    is_startup_feedback = true;
                    break;
                }
            }
        }

        if is_startup_feedback != self.active_window_is_startup_feedback {
            self.active_window_is_startup_feedback = is_startup_feedback;
            self.emit_active_window_is_startup_feedback_changed();
        }
    }

    fn remove_feedback(&mut self, startup_feedback: &StartupFeedback) {
        let Some(index) = self
            .list
            .iter()
            .position(|entry| entry.ptr_eq(startup_feedback))
        else {
            return;
        };

        self.events.push(ModelEvent::RowsAboutToBeRemoved {
            first: index as i32,
            last: index as i32,
        });

        self.list.remove(index);
        self.update_active_window_is_startup_feedback();

        self.events.push(ModelEvent::RowsRemoved {
            first: index as i32,
            last: index as i32,
        });
    }

    fn emit_active_window_is_startup_feedback_changed(&mut self) {
        self.events
            .push(ModelEvent::ActiveWindowIsStartupFeedbackChanged);
        for handler in &mut self.active_window_is_startup_feedback_changed {
            handler();
        }
    }
}

impl Default for StartupFeedbackModel {
    fn default() -> Self {
        Self::new()
    }
}

/// Port of `StartupFeedbackFilterModel` (`QSortFilterProxyModel`).
///
/// The original only sets the filter role (`ScreenRole`) and never sets a
/// filter expression, so every source row passes through unchanged.
pub struct StartupFeedbackFilterModel {
    startup_feedback_model: Option<Arc<Mutex<StartupFeedbackModel>>>,
    filter_role: i32,
    startup_feedback_model_changed: Vec<VoidHandler>,
}

impl StartupFeedbackFilterModel {
    pub fn new() -> Self {
        Self {
            startup_feedback_model: None,
            filter_role: SCREEN_ROLE,
            startup_feedback_model_changed: Vec::new(),
        }
    }

    pub fn startup_feedback_model(&self) -> Option<&Arc<Mutex<StartupFeedbackModel>>> {
        self.startup_feedback_model.as_ref()
    }

    pub fn set_startup_feedback_model(
        &mut self,
        startup_feedback_model: Option<Arc<Mutex<StartupFeedbackModel>>>,
    ) {
        let unchanged = match (&self.startup_feedback_model, &startup_feedback_model) {
            (None, None) => true,
            (Some(current), Some(new)) => Arc::ptr_eq(current, new),
            _ => false,
        };
        if unchanged {
            return;
        }

        self.startup_feedback_model = startup_feedback_model;
        for handler in &mut self.startup_feedback_model_changed {
            handler();
        }
    }

    pub fn on_startup_feedback_model_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.startup_feedback_model_changed.push(Box::new(handler));
    }

    pub fn filter_role(&self) -> i32 {
        self.filter_role
    }

    pub fn row_count(&self) -> i32 {
        match &self.startup_feedback_model {
            Some(model) => model
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .row_count(ModelIndex::invalid()),
            None => 0,
        }
    }

    pub fn data(&self, index: ModelIndex, role: i32) -> ModelValue {
        match &self.startup_feedback_model {
            Some(model) => model
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .data(index, role),
            None => ModelValue::Invalid,
        }
    }

    pub fn map_to_source(&self, index: ModelIndex) -> ModelIndex {
        index
    }

    pub fn map_from_source(&self, index: ModelIndex) -> ModelIndex {
        index
    }
}

impl Default for StartupFeedbackFilterModel {
    fn default() -> Self {
        Self::new()
    }
}
