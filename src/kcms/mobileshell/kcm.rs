// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Rust port of the Plasma Mobile KCM module declaration.
//!
//! The original module disables the standard configuration-module buttons and
//! exposes a signal for changes to the navigation-panel setting. Its shared
//! config pointer is private and unused in this translation unit.

/// The mobile-shell configuration module.
///
/// The Slint integration owns the presentation; this type represents only the
/// module-side signal contract from `kcms/mobileshell/kcm.cpp`.
#[derive(Default)]
pub struct KcmMobileShell {
    navigation_panel_enabled_changed_handlers: Vec<Box<dyn FnMut()>>,
}

impl KcmMobileShell {
    /// Construct the module. The source KCM calls `setButtons({})`, so this
    /// module intentionally has no standard Apply/Reset buttons.
    pub fn new() -> Self {
        Self::default()
    }

    /// Subscribe to changes of the navigation-panel enabled state.
    pub fn on_navigation_panel_enabled_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.navigation_panel_enabled_changed_handlers
            .push(Box::new(handler));
    }

    /// Notify subscribers that the navigation-panel enabled state changed.
    pub fn emit_navigation_panel_enabled_changed(&mut self) {
        for handler in &mut self.navigation_panel_enabled_changed_handlers {
            handler();
        }
    }
}
