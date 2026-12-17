// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2022 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Port of `components/mobileshellstate/windowlistener.cpp`.
//!
//! The source connects to KWayland's registry and Plasma window-management
//! interface. This crate has no KWayland Rust transport, so that connection is
//! represented by [`WindowListenerBackend`]; the listener preserves the source
//! event handling once the backend forwards those events.

use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use crate::components_mobileshellstate_startupfeedbackmodel::PlasmaWindow;

type WindowHandler = Box<dyn FnMut(PlasmaWindow) + Send + 'static>;
type WindowRemovedHandler = Box<dyn FnMut(String) + Send + 'static>;
type ActiveWindowHandler = Box<dyn FnMut(Option<PlasmaWindow>) + Send + 'static>;

#[derive(Default)]
struct ListenerState {
    window_created_handlers: Vec<WindowHandler>,
    plasma_window_created_handlers: Vec<WindowHandler>,
    window_removed_handlers: Vec<WindowRemovedHandler>,
    active_window_changed_handlers: Vec<ActiveWindowHandler>,
}

/// Events a Wayland backend forwards from PlasmaWindowManagement.
///
/// The backend installs these callbacks while setting up the source-equivalent
/// registry connection. `window_created` corresponds to the management
/// interface's `windowCreated` signal; `active_window_changed` corresponds to
/// its `activeWindowChanged` signal and supplies the management interface's
/// current active window.
pub struct WindowListenerCallbacks {
    pub window_created: Box<dyn FnMut(PlasmaWindow) + Send + 'static>,
    pub active_window_changed: Box<dyn FnMut(Option<PlasmaWindow>) + Send + 'static>,
}

/// Adapter for the KWayland application connection, registry setup and initial
/// roundtrip performed by the original constructor.
pub trait WindowListenerBackend {
    /// Install the event callbacks after setting up the registry and binding
    /// PlasmaWindowManagement.
    fn setup(&mut self, callbacks: WindowListenerCallbacks);

    /// Perform the initial connection roundtrip after registry setup.
    fn roundtrip(&mut self);
}

/// Rust-side counterpart to the source `WindowListener` QObject.
pub struct WindowListener {
    state: Arc<Mutex<ListenerState>>,
}

impl WindowListener {
    /// Construct a listener whose events can be delivered with its public slot
    /// methods. Use [`WindowListener::new_with_backend`] to have a Wayland
    /// adapter install the registry callbacks.
    ///
    /// NOTE(port): the original constructor obtains KWayland's application
    /// connection directly. No KWayland Rust transport is present in this
    /// crate, so this constructor cannot establish that connection itself.
    pub fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(ListenerState::default())),
        }
    }

    /// Construct a listener, install backend callbacks, and perform the initial
    /// connection roundtrip, matching the original setup order.
    pub fn new_with_backend<B: WindowListenerBackend>(mut backend: B) -> Self {
        let listener = Self::new();
        let callback_state = Arc::clone(&listener.state);
        let active_state = Arc::clone(&listener.state);
        backend.setup(WindowListenerCallbacks {
            window_created: Box::new(move |window| {
                Self::handle_window_created(&callback_state, window);
            }),
            active_window_changed: Box::new(move |window| {
                Self::emit_active_window_changed(&active_state, window);
            }),
        });
        backend.roundtrip();
        listener
    }

    /// Return the process-wide listener instance, corresponding to the source
    /// function-local static pointer.
    pub fn instance() -> &'static Mutex<WindowListener> {
        static INSTANCE: OnceLock<Mutex<WindowListener>> = OnceLock::new();
        INSTANCE.get_or_init(|| Mutex::new(WindowListener::new()))
    }

    /// Source slot `onWindowCreated`.
    pub fn on_window_created(&mut self, window: PlasmaWindow) {
        Self::handle_window_created(&self.state, window);
    }

    /// Register a callback for ordinary, non-empty application windows.
    pub fn on_window_created_event<F>(&mut self, handler: F)
    where
        F: FnMut(PlasmaWindow) + Send + 'static,
    {
        self.lock().window_created_handlers.push(Box::new(handler));
    }

    /// Register a callback for `org.kde.plasmashell` windows.
    pub fn on_plasma_window_created<F>(&mut self, handler: F)
    where
        F: FnMut(PlasmaWindow) + Send + 'static,
    {
        self.lock()
            .plasma_window_created_handlers
            .push(Box::new(handler));
    }

    /// Register a callback for ordinary windows being unmapped.
    pub fn on_window_removed<F>(&mut self, handler: F)
    where
        F: FnMut(String) + Send + 'static,
    {
        self.lock().window_removed_handlers.push(Box::new(handler));
    }

    /// Register a callback for the management interface's active-window event.
    pub fn on_active_window_changed<F>(&mut self, handler: F)
    where
        F: FnMut(Option<PlasmaWindow>) + Send + 'static,
    {
        self.lock()
            .active_window_changed_handlers
            .push(Box::new(handler));
    }

    /// Forward the current active window after a backend reports
    /// `activeWindowChanged`.
    pub fn active_window_changed(&mut self, active_window: Option<PlasmaWindow>) {
        Self::emit_active_window_changed(&self.state, active_window);
    }

    fn handle_window_created(state: &Arc<Mutex<ListenerState>>, window: PlasmaWindow) {
        let storage_id = window.app_id();

        // Ignore empty windows.
        if storage_id.is_empty() {
            return;
        }

        // Special handling for plasmashell windows: emit the dedicated event
        // and do not track them as ordinary application windows.
        if storage_id == "org.kde.plasmashell" {
            Self::emit_plasma_window_created(state, window);
            return;
        }

        // Listen for window close. Clone the shared state into the window's
        // unmapped callback, which may run after this listener call returns.
        let removed_state = Arc::clone(state);
        window.on_unmapped(move || {
            Self::emit_window_removed(&removed_state, storage_id.clone());
        });

        Self::emit_window_created(state, window);
    }

    fn emit_window_created(state: &Arc<Mutex<ListenerState>>, window: PlasmaWindow) {
        let mut handlers = {
            let mut listener = Self::lock_state(state);
            std::mem::take(&mut listener.window_created_handlers)
        };
        for handler in &mut handlers {
            handler(window.clone());
        }
        Self::lock_state(state)
            .window_created_handlers
            .append(&mut handlers);
    }

    fn emit_plasma_window_created(state: &Arc<Mutex<ListenerState>>, window: PlasmaWindow) {
        let mut handlers = {
            let mut listener = Self::lock_state(state);
            std::mem::take(&mut listener.plasma_window_created_handlers)
        };
        for handler in &mut handlers {
            handler(window.clone());
        }
        Self::lock_state(state)
            .plasma_window_created_handlers
            .append(&mut handlers);
    }

    fn emit_window_removed(state: &Arc<Mutex<ListenerState>>, storage_id: String) {
        let mut handlers = {
            let mut listener = Self::lock_state(state);
            std::mem::take(&mut listener.window_removed_handlers)
        };
        for handler in &mut handlers {
            handler(storage_id.clone());
        }
        Self::lock_state(state)
            .window_removed_handlers
            .append(&mut handlers);
    }

    fn emit_active_window_changed(
        state: &Arc<Mutex<ListenerState>>,
        active_window: Option<PlasmaWindow>,
    ) {
        let mut handlers = {
            let mut listener = Self::lock_state(state);
            std::mem::take(&mut listener.active_window_changed_handlers)
        };
        for handler in &mut handlers {
            handler(active_window.clone());
        }
        Self::lock_state(state)
            .active_window_changed_handlers
            .append(&mut handlers);
    }

    fn lock(&self) -> MutexGuard<'_, ListenerState> {
        Self::lock_state(&self.state)
    }

    fn lock_state(state: &Mutex<ListenerState>) -> MutexGuard<'_, ListenerState> {
        state.lock().unwrap_or_else(|error| error.into_inner())
    }
}

impl Default for WindowListener {
    fn default() -> Self {
        Self::new()
    }
}
