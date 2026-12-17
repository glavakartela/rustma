// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2014 Antonis Tsiapaliokas &lt;antonis.tsiapaliokas@kde.org&gt;
// SPDX-FileCopyrightText: 2022 Devin Lin &lt;devin@kde.org&gt;
// SPDX-License-Identifier: GPL-2.0-or-later

//! Window state and operations used by the mobile shell.
//!
//! Wayland/KWin protocol objects are represented through `WindowUtilBackend`
//! so the state machine remains independent of a particular window-system
//! binding.

use std::collections::HashMap;

/// Information about a window exposed by the window-management backend.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManagedWindow {
    pub id: u64,
    pub app_id: String,
    pub closeable: bool,
    pub minimized: bool,
}

impl ManagedWindow {
    pub fn new(id: u64, app_id: impl Into<String>, closeable: bool, minimized: bool) -> Self {
        Self {
            id,
            app_id: app_id.into(),
            closeable,
            minimized,
        }
    }

    pub fn storage_id(&self) -> String {
        format!("{}.desktop", self.app_id)
    }
}

/// Window-system operations required by `WindowUtil`.
///
/// Implementations should forward these calls to the Wayland/KWin protocol.
pub trait WindowUtilBackend {
    fn active_window(&self) -> Option<ManagedWindow>;
    fn windows(&self) -> Vec<ManagedWindow>;
    fn request_activate(&mut self, window_id: u64);
    fn request_close(&mut self, window_id: u64);
    fn set_showing_desktop(&mut self, showing: bool);
    fn request_toggle_minimized(&mut self, window_id: u64);
    fn unset_minimized_geometry(&mut self, window_id: u64, surface_id: u64);
}

/// Utility class behavior for KWin/KWayland windows.
pub struct WindowUtil<B: WindowUtilBackend> {
    backend: B,
    showing_desktop: bool,
    active_window: Option<ManagedWindow>,
    active_window_is_shell: bool,
    windows: HashMap<String, Vec<u64>>,
    window_created_handlers: Vec<Box<dyn FnMut(ManagedWindow)>>,
    showing_desktop_changed_handlers: Vec<Box<dyn FnMut(bool)>>,
    has_closeable_active_window_changed_handlers: Vec<Box<dyn FnMut()>>,
    active_window_changed_handlers: Vec<Box<dyn FnMut()>>,
    active_window_is_shell_changed_handlers: Vec<Box<dyn FnMut()>>,
    window_changed_handlers: Vec<Box<dyn FnMut(String)>>,
}

impl<B: WindowUtilBackend> WindowUtil<B> {
    pub fn new(backend: B) -> Self {
        let active_window = backend.active_window();
        let active_window_is_shell = active_window
            .as_ref()
            .is_some_and(|window| window.app_id == "org.kde.plasmashell");
        Self {
            backend,
            showing_desktop: false,
            active_window,
            active_window_is_shell,
            windows: HashMap::new(),
            window_created_handlers: Vec::new(),
            showing_desktop_changed_handlers: Vec::new(),
            has_closeable_active_window_changed_handlers: Vec::new(),
            active_window_changed_handlers: Vec::new(),
            active_window_is_shell_changed_handlers: Vec::new(),
            window_changed_handlers: Vec::new(),
        }
    }

    pub fn is_showing_desktop(&self) -> bool {
        self.showing_desktop
    }

    pub fn active_window_is_shell(&self) -> bool {
        self.active_window_is_shell
    }

    pub fn has_closeable_active_window(&self) -> bool {
        self.active_window
            .as_ref()
            .is_some_and(|window| window.closeable)
    }

    pub fn windows_from_storage_id(&self, storage_id: &str) -> Vec<u64> {
        self.windows.get(storage_id).cloned().unwrap_or_default()
    }

    pub fn activate_window_by_storage_id(&mut self, storage_id: &str) -> bool {
        let Some(window_id) = self.windows_from_storage_id(storage_id).into_iter().next() else {
            return false;
        };
        self.backend.request_activate(window_id);
        true
    }

    pub fn close_active_window(&mut self) {
        if let Some(window) = &self.active_window {
            self.backend.request_close(window.id);
        }
    }

    pub fn request_showing_desktop(&mut self, showing_desktop: bool) {
        self.backend.set_showing_desktop(showing_desktop);
    }

    pub fn minimize_all(&mut self) {
        for window in self.backend.windows() {
            if !window.minimized {
                self.backend.request_toggle_minimized(window.id);
            }
        }
    }

    pub fn unset_all_minimized_geometries(&mut self, surface_id: Option<u64>) {
        let Some(surface_id) = surface_id else {
            return;
        };
        for window in self.backend.windows() {
            self.backend.unset_minimized_geometry(window.id, surface_id);
        }
    }

    pub fn on_window_created<F>(&mut self, handler: F)
    where
        F: FnMut(ManagedWindow) + 'static,
    {
        self.window_created_handlers.push(Box::new(handler));
    }

    pub fn on_showing_desktop_changed<F>(&mut self, handler: F)
    where
        F: FnMut(bool) + 'static,
    {
        self.showing_desktop_changed_handlers
            .push(Box::new(handler));
    }

    pub fn on_has_closeable_active_window_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.has_closeable_active_window_changed_handlers
            .push(Box::new(handler));
    }

    pub fn on_active_window_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.active_window_changed_handlers.push(Box::new(handler));
    }

    pub fn on_active_window_is_shell_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.active_window_is_shell_changed_handlers
            .push(Box::new(handler));
    }

    pub fn on_window_changed<F>(&mut self, handler: F)
    where
        F: FnMut(String) + 'static,
    {
        self.window_changed_handlers.push(Box::new(handler));
    }

    /// Handles KWin's showing-desktop notification.
    pub fn update_showing_desktop(&mut self, showing: bool) {
        if showing != self.showing_desktop {
            self.showing_desktop = showing;
            for handler in &mut self.showing_desktop_changed_handlers {
                handler(showing);
            }
        }
    }

    /// Records a newly announced window and emits its corresponding events.
    pub fn window_created_slot(&mut self, window: ManagedWindow) {
        let storage_id = window.storage_id();
        if storage_id == ".desktop" || storage_id == "org.kde.plasmashell.desktop" {
            return;
        }
        self.windows
            .entry(storage_id.clone())
            .or_default()
            .push(window.id);
        for handler in &mut self.window_created_handlers {
            handler(window.clone());
        }
        for handler in &mut self.window_changed_handlers {
            handler(storage_id.clone());
        }
    }

    /// Removes all tracked instances for a storage id, as the source does on
    /// the window's unmapped notification.
    pub fn window_unmapped(&mut self, storage_id: &str) {
        self.windows.remove(storage_id);
        for handler in &mut self.window_changed_handlers {
            handler(storage_id.to_owned());
        }
    }

    /// Defers active-window synchronization until the caller's next event-loop
    /// turn, matching the zero-interval single-shot timer in the source.
    pub fn update_active_window(&mut self) {
        let next = self.backend.active_window();
        if self.active_window == next {
            return;
        }
        self.active_window = next;
        for handler in &mut self.active_window_changed_handlers {
            handler();
        }
        for handler in &mut self.has_closeable_active_window_changed_handlers {
            handler();
        }
        self.update_active_window_is_shell();
    }

    pub fn update_active_window_is_shell(&mut self) {
        let Some(window) = self.backend.active_window() else {
            return;
        };
        let is_shell = window.app_id == "org.kde.plasmashell";
        if is_shell != self.active_window_is_shell {
            self.active_window_is_shell = is_shell;
            for handler in &mut self.active_window_is_shell_changed_handlers {
                handler();
            }
        }
    }

    pub fn forget_active_window(&mut self) {
        self.active_window = None;
        for handler in &mut self.has_closeable_active_window_changed_handlers {
            handler();
        }
    }

    pub fn backend(&self) -> &B {
        &self.backend
    }

    pub fn backend_mut(&mut self) -> &mut B {
        &mut self.backend
    }
}
