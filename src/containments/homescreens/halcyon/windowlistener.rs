// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2022 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Port of `containments/homescreens/halcyon/windowlistener.cpp` and
//! `containments/homescreens/halcyon/windowlistener.h`.
//!
//! The original constructor obtains KWayland's application connection, creates a
//! `KWayland::Client::Registry`, binds `PlasmaWindowManagement` when it is
//! announced (`m_windowManagement`) and performs the initial roundtrip. This
//! crate has no KWayland Rust transport; that registry/`m_windowManagement`
//! wiring already lives in [`crate::components_mobileshellstate_windowlistener`],
//! so this module subscribes to that listener's `windowCreated` /
//! plasma-window events and reproduces the `windowChanged(QString)` bookkeeping
//! exactly as the source does.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use crate::components_mobileshellstate_startupfeedbackmodel::PlasmaWindow;
use crate::components_mobileshellstate_windowlistener::WindowListener as PlasmaWindowListener;

/// `<storageId, window>` map (`QHash<QString, QList<PlasmaWindow *>> m_windows`)
/// plus the `windowChanged(QString)` connections.
#[derive(Default)]
struct State {
    windows: HashMap<String, Vec<PlasmaWindow>>,
    handlers: Vec<Box<dyn FnMut(String) + Send + 'static>>,
}

impl State {
    /// `QList<KWayland::Client::PlasmaWindow *> windowsFromStorageId(QString &storageId) const`
    fn windows_from_storage_id(&self, storage_id: &str) -> Vec<PlasmaWindow> {
        // `if (!m_windows.contains(storageId)) return {};`
        match self.windows.get(storage_id) {
            Some(windows) => windows.clone(),
            None => Vec::new(),
        }
    }
}

/// Rust equivalent of the halcyon homescreen `WindowListener` QObject.
pub struct WindowListener {
    state: Arc<Mutex<State>>,
}

impl WindowListener {
    /// Constructor: initialize wayland window checking.
    ///
    /// The `ConnectionThread` / `Registry` / `PlasmaWindowManagement` setup and
    /// `connection->roundtrip()` are performed by the shared mobileshellstate
    /// listener; here we only hook its `windowCreated` signal (and its window
    /// removal notification, which carries the `PlasmaWindow::unmapped` event).
    pub fn new() -> Self {
        let state = Arc::new(Mutex::new(State::default()));
        let created_state = Arc::clone(&state);
        let removed_state = Arc::clone(&state);

        if let Ok(mut listener) = PlasmaWindowListener::instance().lock() {
            // `connect(m_windowManagement, &PlasmaWindowManagement::windowCreated,
            //          this, &WindowListener::windowCreated)`
            listener.on_window_created_event(move |window| {
                Self::handle_window_created(&created_state, window);
            });
            listener.on_window_removed(move |storage_id| {
                Self::handle_window_removed(&removed_state, storage_id);
            });
        }

        Self { state }
    }

    /// `static WindowListener *instance()`
    pub fn instance() -> &'static Mutex<WindowListener> {
        static INSTANCE: OnceLock<Mutex<WindowListener>> = OnceLock::new();
        INSTANCE.get_or_init(|| Mutex::new(WindowListener::new()))
    }

    /// `QList<KWayland::Client::PlasmaWindow *> windowsFromStorageId(QString &) const`
    pub fn windows_from_storage_id(&self, storage_id: &str) -> Vec<PlasmaWindow> {
        match self.state.lock() {
            Ok(state) => state.windows_from_storage_id(storage_id),
            Err(_) => Vec::new(),
        }
    }

    /// Public slot `windowCreated(KWayland::Client::PlasmaWindow *window)`.
    pub fn window_created(&mut self, window: PlasmaWindow) {
        Self::handle_window_created(&self.state, window);
    }

    /// Connect a listener to the `windowChanged(QString storageId)` signal.
    pub fn on_window_changed<F>(&mut self, handler: F)
    where
        F: FnMut(String) + Send + 'static,
    {
        if let Ok(mut state) = self.state.lock() {
            state.handlers.push(Box::new(handler));
        }
    }

    /// Shared implementation of the `windowCreated` slot.
    fn handle_window_created(state: &Arc<Mutex<State>>, window: PlasmaWindow) {
        let storage_id = format!("{}.desktop", window.app_id());

        // Ignore empty windows.
        if storage_id == ".desktop" || storage_id == "org.kde.plasmashell.desktop" {
            return;
        }

        if let Ok(mut listener_state) = state.lock() {
            listener_state
                .windows
                .entry(storage_id.clone())
                .or_default()
                .push(window.clone());
        }

        // Listen for window close:
        // `connect(window, &PlasmaWindow::unmapped, this, [this, storageId]() { … })`
        let removed_state = Arc::clone(state);
        let removed_id = storage_id.clone();
        window.on_unmapped(move || {
            if let Ok(mut listener_state) = removed_state.lock() {
                listener_state.windows.remove(&removed_id);
            }
            Self::emit_window_changed(&removed_state, removed_id.clone());
        });

        // `Q_EMIT windowChanged(storageId);`
        Self::emit_window_changed(state, storage_id);
    }

    /// Shared implementation of the `unmapped` connection registered by the slot.
    fn handle_window_removed(state: &Arc<Mutex<State>>, storage_id: String) {
        if let Ok(mut listener_state) = state.lock() {
            listener_state.windows.remove(&storage_id);
        }
        Self::emit_window_changed(state, storage_id);
    }

    /// `Q_EMIT windowChanged(storageId);`
    ///
    /// The handlers are taken out of the shared state while they run so a
    /// connected slot can call back into [`WindowListener::windows_from_storage_id`]
    /// (re-entrant signal emission in the original) without deadlocking.
    fn emit_window_changed(state: &Arc<Mutex<State>>, storage_id: String) {
        let mut handlers = match state.lock() {
            Ok(mut listener_state) => std::mem::take(&mut listener_state.handlers),
            Err(_) => return,
        };

        for handler in &mut handlers {
            handler(storage_id.clone());
        }

        if let Ok(mut listener_state) = state.lock() {
            listener_state.handlers.append(&mut handlers);
        }
    }
}
