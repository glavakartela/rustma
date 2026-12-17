// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2023 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::fmt::Display;

/// The D-Bus operations used by `LockscreenDBusClient`.
///
/// The session-bus transport is kept behind this trait so that the state machine
/// can be integrated with the crate's D-Bus transport without introducing a
/// second Qt/QML runtime.
pub trait LockscreenDBusBackend {
    /// Asynchronously request `GetActive` from `org.freedesktop.ScreenSaver`.
    fn request_active(&mut self);

    /// Subscribe to `org.freedesktop.ScreenSaver.ActiveChanged`.
    fn subscribe_active_changed(&mut self);

    /// Asynchronously invoke `org.freedesktop.ScreenSaver.Lock`.
    fn request_lock(&mut self);
}

/// Rust representation of the source `LockscreenDBusClient`.
pub struct LockscreenDBusClient<B: LockscreenDBusBackend> {
    backend: B,
    m_lockscreen_active: bool,
    m_first_property_set: bool,
    lockscreen_active_changed_handlers: Vec<Box<dyn FnMut()>>,
    lockscreen_unlocked_handlers: Vec<Box<dyn FnMut()>>,
    lockscreen_locked_handlers: Vec<Box<dyn FnMut()>>,
}

impl<B: LockscreenDBusBackend> LockscreenDBusClient<B> {
    /// Create the client, request the initial active state, and subscribe to
    /// subsequent `ActiveChanged` signals.
    pub fn new(mut backend: B) -> Self {
        backend.request_active();
        backend.subscribe_active_changed();

        Self {
            backend,
            m_lockscreen_active: false,
            m_first_property_set: false,
            lockscreen_active_changed_handlers: Vec::new(),
            lockscreen_unlocked_handlers: Vec::new(),
            lockscreen_locked_handlers: Vec::new(),
        }
    }

    pub fn lockscreen_active(&self) -> bool {
        self.m_lockscreen_active
    }

    /// Request a lock using the ScreenSaver D-Bus interface.
    pub fn lock_screen(&mut self) {
        self.backend.request_lock();
    }

    pub fn on_lockscreen_active_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.lockscreen_active_changed_handlers
            .push(Box::new(handler));
    }

    pub fn on_lockscreen_unlocked<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.lockscreen_unlocked_handlers.push(Box::new(handler));
    }

    pub fn on_lockscreen_locked<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.lockscreen_locked_handlers.push(Box::new(handler));
    }

    /// Handle the initial `GetActive` reply or a later `ActiveChanged` signal.
    pub fn slot_lockscreen_active_changed(&mut self, active: bool) {
        if active != self.m_lockscreen_active {
            self.m_lockscreen_active = active;

            for handler in &mut self.lockscreen_active_changed_handlers {
                handler();
            }

            // The first state update is the constructor's property fetch and
            // must not be reported as a lock/unlock transition.
            if self.m_first_property_set {
                let handlers = if self.m_lockscreen_active {
                    &mut self.lockscreen_locked_handlers
                } else {
                    &mut self.lockscreen_unlocked_handlers
                };

                for handler in handlers {
                    handler();
                }
            }
            self.m_first_property_set = true;
        }
    }

    /// Report an error from the initial ScreenSaver state request.
    pub fn dbus_error(&self, error: impl Display) {
        eprintln!("Error fetching lockscreen state using DBus: {error}");
    }

    /// Return the backend so a D-Bus event loop can continue driving it.
    pub fn backend(&self) -> &B {
        &self.backend
    }

    /// Return mutable access to the backend.
    pub fn backend_mut(&mut self) -> &mut B {
        &mut self.backend
    }
}
