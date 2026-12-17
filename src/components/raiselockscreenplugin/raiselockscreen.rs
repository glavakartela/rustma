// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2025 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: LGPL-2.0-or-later

//! Rust-side port of `components/raiselockscreenplugin/raiselockscreen.cpp`.
//!
//! The source depends on Qt's private Wayland window interface and KDE's
//! `KWaylandExtras`/`KWindowSystem` APIs. This crate has no such transport, so
//! [`RaiseLockscreenBackend`] is the adapter boundary; the state transitions
//! and event ordering remain in this module.

/// Opaque identity for the host window corresponding to the source `QQuickWindow`.
pub type WindowId = u64;

/// Host operations required by the KDE lockscreen-overlay and activation APIs.
///
/// A Wayland/Slint host implements this trait and forwards protocol activation,
/// platform-surface creation, surface-role creation, and activation-token events
/// to the corresponding methods on [`RaiseLockscreen`].
pub trait RaiseLockscreenBackend {
    fn protocol_is_active(&self) -> bool;
    fn has_wayland_window(&self, window: WindowId) -> bool;
    fn has_surface(&self, window: WindowId) -> bool;

    /// Add the source protocol's lockscreen-overlay permission to this surface.
    fn allow_surface_over_lockscreen(&mut self, window: WindowId);

    /// Arrange for surface-role creation notifications to be forwarded back to
    /// [`RaiseLockscreen::surface_role_created`].
    fn watch_surface_role_created(&mut self, window: WindowId);

    fn last_input_serial(&mut self, window: WindowId) -> i32;
    fn request_xdg_activation_token(&mut self, window: WindowId, serial: i32, app_id: &str);
    fn set_current_xdg_activation_token(&mut self, token: &str);
    fn activate_window(&mut self, window: WindowId);
}

type VoidHandler = Box<dyn FnMut() + 'static>;
type WindowChangedHandler = Box<dyn FnMut(Option<WindowId>) + 'static>;
type ActivationHandler = Box<dyn FnMut(String) + 'static>;

/// Port of the source `RaiseLockscreen` QObject.
pub struct RaiseLockscreen {
    backend: Box<dyn RaiseLockscreenBackend>,
    initialized: bool,
    window: Option<WindowId>,
    serial: i32,
    event_filter_installed: bool,
    window_changed_handlers: Vec<WindowChangedHandler>,
    initialized_changed_handlers: Vec<VoidHandler>,
    activation_token_arrived_handlers: Vec<ActivationHandler>,
}

impl RaiseLockscreen {
    pub fn new<B: RaiseLockscreenBackend + 'static>(backend: B) -> Self {
        Self {
            backend: Box::new(backend),
            initialized: false,
            window: None,
            serial: 0,
            event_filter_installed: false,
            window_changed_handlers: Vec::new(),
            initialized_changed_handlers: Vec::new(),
            activation_token_arrived_handlers: Vec::new(),
        }
    }

    pub fn window(&self) -> Option<WindowId> {
        self.window
    }

    pub fn set_window(&mut self, window: Option<WindowId>) {
        self.window = window;
        self.emit_window_changed();
    }

    pub fn initialized(&self) -> bool {
        self.initialized
    }

    pub fn on_window_changed<F>(&mut self, handler: F)
    where
        F: FnMut(Option<WindowId>) + 'static,
    {
        self.window_changed_handlers.push(Box::new(handler));
    }

    pub fn on_initialized_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.initialized_changed_handlers.push(Box::new(handler));
    }

    /// Registers a backend event source for activation-token arrivals. The
    /// forwarded event is handled by [`Self::xdg_activation_token_arrived`].
    pub fn on_activation_token_arrived<F>(&mut self, handler: F)
    where
        F: FnMut(String) + 'static,
    {
        self.activation_token_arrived_handlers
            .push(Box::new(handler));
    }

    /// Source `initializeOverlay`: ignore a missing or already-current window,
    /// set the window, configure the overlay, then monitor protocol restarts.
    pub fn initialize_overlay(&mut self, window: Option<WindowId>) {
        let Some(window) = window else {
            return;
        };
        if Some(window) == self.window {
            return;
        }

        self.set_window(Some(window));
        self.set_overlay();
    }

    /// Retry setup after the compositor/protocol reports an activation-state
    /// change, as the source's `activeChanged` connection does.
    pub fn protocol_active_changed(&mut self) {
        self.set_overlay();
    }

    fn set_overlay(&mut self) {
        if !self.backend.protocol_is_active() {
            self.set_initialized(false);
            eprintln!("Unable to set overlay: wayland protocol is not active");
            return;
        }

        let Some(window) = self.window else {
            return;
        };
        if !self.backend.has_wayland_window(window) {
            // Equivalent to installing the QObject event filter until the
            // platform surface exists.
            self.event_filter_installed = true;
            self.set_initialized(false);
            eprintln!("Unable to set overlay: unable to get wayland window");
            return;
        }

        // A hidden/shown window can receive a new surface role while keeping its
        // surface, so every setup watches for the subsequent role-created event.
        self.backend.watch_surface_role_created(window);
        if self.backend.has_surface(window) {
            self.backend.allow_surface_over_lockscreen(window);
            self.set_initialized(true);
            eprintln!("Initialized overlay successfully");
        }
    }

    /// Port of the event-filter branch for a window's `SurfaceCreated` event.
    /// Returns false, matching the source event filter's return value.
    pub fn platform_surface_created(&mut self, watched_window: WindowId) -> bool {
        if self.event_filter_installed && Some(watched_window) == self.window {
            self.event_filter_installed = false;
            self.set_overlay();
        }
        false
    }

    /// Called when the current Wayland window creates a new surface role.
    pub fn surface_role_created(&mut self, window: WindowId) {
        if Some(window) != self.window {
            return;
        }
        self.backend.allow_surface_over_lockscreen(window);
        self.set_initialized(true);
        eprintln!("Initialized overlay successfully");
    }

    /// Port of `raiseOverlay`.
    pub fn raise_overlay(&mut self) {
        let Some(window) = self.window else {
            eprintln!("Unable to raise overlay: no window set");
            return;
        };

        if !self.initialized {
            eprintln!("Unable to raise overlay: window is not initialized for lockscreen overlaying, trying anyway...");
        }

        self.serial = self.backend.last_input_serial(window);
        self.backend.request_xdg_activation_token(
            window,
            self.serial,
            "org.kde.plasmashell.desktop",
        );
    }

    /// Port of the source's `xdgActivationTokenArrived` slot. Only the matching
    /// serial and a still-present window may activate.
    pub fn xdg_activation_token_arrived(&mut self, serial: i32, token: impl Into<String>) {
        if self.window.is_none() || serial != self.serial {
            return;
        }

        let token = token.into();
        let window = self.window.expect("window checked above");
        self.backend.set_current_xdg_activation_token(&token);
        self.backend.activate_window(window);
        self.emit_activation_token_arrived(token);
    }

    /// Access to the injected host adapter for platform integrations.
    pub fn backend(&self) -> &dyn RaiseLockscreenBackend {
        &*self.backend
    }

    /// Mutable access to the injected host adapter for platform integrations.
    pub fn backend_mut(&mut self) -> &mut dyn RaiseLockscreenBackend {
        &mut *self.backend
    }

    fn set_initialized(&mut self, initialized: bool) {
        self.initialized = initialized;
        let mut handlers = std::mem::take(&mut self.initialized_changed_handlers);
        for handler in &mut handlers {
            handler();
        }
        self.initialized_changed_handlers.append(&mut handlers);
    }

    fn emit_window_changed(&mut self) {
        let mut handlers = std::mem::take(&mut self.window_changed_handlers);
        for handler in &mut handlers {
            handler(self.window);
        }
        self.window_changed_handlers.append(&mut handlers);
    }

    fn emit_activation_token_arrived(&mut self, token: String) {
        let mut handlers = std::mem::take(&mut self.activation_token_arrived_handlers);
        for handler in &mut handlers {
            handler(token.clone());
        }
        self.activation_token_arrived_handlers.append(&mut handlers);
    }
}
