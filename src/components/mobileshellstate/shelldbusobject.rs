// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2023 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::sync::{Arc, Mutex, Weak};
use std::thread;
use std::time::Duration;

/// D-Bus interface and object path used by the original ShellDBusObject.
pub const DBUS_INTERFACE: &str = "org.kde.plasmashell";
pub const DBUS_OBJECT_PATH: &str = "/Mobile";
const STARTUP_FEEDBACK_TIMEOUT: Duration = Duration::from_millis(8000);

/// Startup launch information retained for the shell's startup feedback UI.
#[derive(Clone, Debug, PartialEq)]
pub struct StartupFeedback {
    pub icon_name: String,
    pub title: String,
    pub storage_id: String,
    pub icon_start_x: f64,
    pub icon_start_y: f64,
    pub icon_size: f64,
    pub screen: i32,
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
            icon_name,
            title,
            storage_id,
            icon_start_x,
            icon_start_y,
            icon_size,
            screen,
        }
    }
}

/// Owned startup feedback entries created by ShellDBusObject.
///
/// NOTE(port): The upstream model also observes KWayland window events and
/// exposes Qt's list-model roles. That module is not ported in this crate;
/// this type preserves the launch-entry ownership and eight-second expiry
/// used by ShellDBusObject without introducing Qt/QML.
#[derive(Clone, Default)]
pub struct StartupFeedbackModel {
    entries: Arc<Mutex<Vec<(u64, StartupFeedback)>>>,
    next_id: Arc<Mutex<u64>>,
}

impl StartupFeedbackModel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_app(&self, feedback: StartupFeedback) {
        let id = {
            let mut next_id = self.next_id.lock().unwrap_or_else(|e| e.into_inner());
            let id = *next_id;
            *next_id = next_id.wrapping_add(1);
            id
        };
        self.entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((id, feedback));

        let entries: Weak<Mutex<Vec<(u64, StartupFeedback)>>> = Arc::downgrade(&self.entries);
        thread::spawn(move || {
            thread::sleep(STARTUP_FEEDBACK_TIMEOUT);
            if let Some(entries) = entries.upgrade() {
                entries
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .retain(|(entry_id, _)| *entry_id != id);
            }
        });
    }

    pub fn entries(&self) -> Vec<StartupFeedback> {
        self.entries
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|(_, feedback)| feedback.clone())
            .collect()
    }
}

type BoolHandler = Box<dyn FnMut(bool) + Send + 'static>;
type StringHandler = Box<dyn FnMut(String) + Send + 'static>;
type VoidHandler = Box<dyn FnMut() + Send + 'static>;
type ScreenColorHandler = Box<dyn FnMut(i32, String) + Send + 'static>;

/// Rust-side state and callbacks for the original ShellDBusObject.
pub struct ShellDBusObject {
    initialized: bool,
    do_not_disturb: bool,
    is_action_drawer_open: bool,
    is_volume_osd_open: bool,
    is_notification_popup_drawer_open: bool,
    is_task_switcher_visible: bool,
    panel_state: String,
    startup_feedback_model: StartupFeedbackModel,

    do_not_disturb_changed: Vec<VoidHandler>,
    is_action_drawer_open_changed: Vec<VoidHandler>,
    is_volume_osd_open_changed: Vec<VoidHandler>,
    is_notification_popup_drawer_open_changed: Vec<VoidHandler>,
    panel_state_changed: Vec<VoidHandler>,
    is_task_switcher_visible_changed: Vec<VoidHandler>,
    open_action_drawer_requested: Vec<VoidHandler>,
    close_action_drawer_requested: Vec<VoidHandler>,
    app_launch_maximize_panel_animation_triggered: Vec<ScreenColorHandler>,
    open_home_screen_requested: Vec<VoidHandler>,
    reset_home_screen_position_requested: Vec<VoidHandler>,
    show_volume_osd_requested: Vec<VoidHandler>,
    open_lock_screen_keypad_requested: Vec<VoidHandler>,
}

impl ShellDBusObject {
    pub fn new() -> Self {
        Self {
            initialized: false,
            do_not_disturb: false,
            is_action_drawer_open: false,
            is_volume_osd_open: false,
            is_notification_popup_drawer_open: false,
            is_task_switcher_visible: false,
            panel_state: String::new(),
            startup_feedback_model: StartupFeedbackModel::new(),
            do_not_disturb_changed: Vec::new(),
            is_action_drawer_open_changed: Vec::new(),
            is_volume_osd_open_changed: Vec::new(),
            is_notification_popup_drawer_open_changed: Vec::new(),
            panel_state_changed: Vec::new(),
            is_task_switcher_visible_changed: Vec::new(),
            open_action_drawer_requested: Vec::new(),
            close_action_drawer_requested: Vec::new(),
            app_launch_maximize_panel_animation_triggered: Vec::new(),
            open_home_screen_requested: Vec::new(),
            reset_home_screen_position_requested: Vec::new(),
            show_volume_osd_requested: Vec::new(),
            open_lock_screen_keypad_requested: Vec::new(),
        }
    }

    /// Called by the UI to request one-time D-Bus registration.
    ///
    /// NOTE(port): The upstream adaptor is generated by Qt's
    /// `qt_add_dbus_adaptor`; no corresponding Rust D-Bus object interface is
    /// present in this crate. This retains the original one-time initialization
    /// state, but cannot publish `/Mobile` on the session bus by itself.
    pub fn register_object(&mut self) {
        if !self.initialized {
            self.initialized = true;
        }
    }

    pub fn is_initialized(&self) -> bool {
        self.initialized
    }

    pub fn startup_feedback_model(&self) -> &StartupFeedbackModel {
        &self.startup_feedback_model
    }

    pub fn on_do_not_disturb_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.do_not_disturb_changed.push(Box::new(handler));
    }

    pub fn on_is_action_drawer_open_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.is_action_drawer_open_changed.push(Box::new(handler));
    }

    pub fn on_is_volume_osd_open_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.is_volume_osd_open_changed.push(Box::new(handler));
    }

    pub fn on_is_notification_popup_drawer_open_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.is_notification_popup_drawer_open_changed
            .push(Box::new(handler));
    }

    pub fn on_panel_state_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.panel_state_changed.push(Box::new(handler));
    }

    pub fn on_is_task_switcher_visible_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.is_task_switcher_visible_changed
            .push(Box::new(handler));
    }

    pub fn on_open_action_drawer_requested<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.open_action_drawer_requested.push(Box::new(handler));
    }

    pub fn on_close_action_drawer_requested<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.close_action_drawer_requested.push(Box::new(handler));
    }

    pub fn on_app_launch_maximize_panel_animation_triggered<F>(&mut self, handler: F)
    where
        F: FnMut(i32, String) + Send + 'static,
    {
        self.app_launch_maximize_panel_animation_triggered
            .push(Box::new(handler));
    }

    pub fn on_open_home_screen_requested<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.open_home_screen_requested.push(Box::new(handler));
    }

    pub fn on_reset_home_screen_position_requested<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.reset_home_screen_position_requested
            .push(Box::new(handler));
    }

    pub fn on_show_volume_osd_requested<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.show_volume_osd_requested.push(Box::new(handler));
    }

    pub fn on_open_lock_screen_keypad_requested<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.open_lock_screen_keypad_requested
            .push(Box::new(handler));
    }

    pub fn do_not_disturb(&self) -> bool {
        self.do_not_disturb
    }

    pub fn set_do_not_disturb(&mut self, value: bool) {
        if value != self.do_not_disturb {
            self.do_not_disturb = value;
            Self::emit_void(&mut self.do_not_disturb_changed);
        }
    }

    pub fn is_action_drawer_open(&self) -> bool {
        self.is_action_drawer_open
    }

    pub fn set_is_action_drawer_open(&mut self, value: bool) {
        if value != self.is_action_drawer_open {
            self.is_action_drawer_open = value;
            Self::emit_void(&mut self.is_action_drawer_open_changed);
        }
    }

    pub fn is_volume_osd_open(&self) -> bool {
        self.is_volume_osd_open
    }

    pub fn set_is_volume_osd_open(&mut self, value: bool) {
        if value != self.is_volume_osd_open {
            self.is_volume_osd_open = value;
            Self::emit_void(&mut self.is_volume_osd_open_changed);
        }
    }

    pub fn is_notification_popup_drawer_open(&self) -> bool {
        self.is_notification_popup_drawer_open
    }

    pub fn set_is_notification_popup_drawer_open(&mut self, value: bool) {
        if value != self.is_notification_popup_drawer_open {
            self.is_notification_popup_drawer_open = value;
            Self::emit_void(&mut self.is_notification_popup_drawer_open_changed);
        }
    }

    pub fn panel_state(&self) -> &str {
        &self.panel_state
    }

    pub fn set_panel_state(&mut self, state: String) {
        if state != self.panel_state {
            self.panel_state = state;
            Self::emit_void(&mut self.panel_state_changed);
        }
    }

    pub fn is_task_switcher_visible(&self) -> bool {
        self.is_task_switcher_visible
    }

    pub fn set_is_task_switcher_visible(&mut self, value: bool) {
        if value != self.is_task_switcher_visible {
            self.is_task_switcher_visible = value;
            Self::emit_void(&mut self.is_task_switcher_visible_changed);
        }
    }

    pub fn open_action_drawer(&mut self) {
        Self::emit_void(&mut self.open_action_drawer_requested);
    }

    pub fn close_action_drawer(&mut self) {
        Self::emit_void(&mut self.close_action_drawer_requested);
    }

    pub fn open_app_launch_animation_with_position(
        &mut self,
        screen: i32,
        splash_icon: String,
        title: String,
        storage_id: String,
        x: f64,
        y: f64,
        source_icon_size: f64,
    ) {
        self.startup_feedback_model.add_app(StartupFeedback::new(
            splash_icon,
            title,
            storage_id,
            x,
            y,
            source_icon_size,
            screen,
        ));
    }

    pub fn trigger_app_launch_maximize_panel_animation(&mut self, screen: i32, color: String) {
        for handler in &mut self.app_launch_maximize_panel_animation_triggered {
            handler(screen, color.clone());
        }
    }

    pub fn open_home_screen(&mut self) {
        Self::emit_void(&mut self.open_home_screen_requested);
    }

    pub fn reset_home_screen_position(&mut self) {
        Self::emit_void(&mut self.reset_home_screen_position_requested);
    }

    pub fn show_volume_osd(&mut self) {
        Self::emit_void(&mut self.show_volume_osd_requested);
    }

    pub fn open_lock_screen_keypad(&mut self) {
        Self::emit_void(&mut self.open_lock_screen_keypad_requested);
    }

    fn emit_void(handlers: &mut [VoidHandler]) {
        for handler in handlers {
            handler();
        }
    }
}

impl Default for ShellDBusObject {
    fn default() -> Self {
        Self::new()
    }
}
