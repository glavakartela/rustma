// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2021 Aleix Pol Gonzalez <aleixpol@kde.org>
// SPDX-License-Identifier: LGPL-2.0-or-later

use std::any::Any;
use std::fmt;

/// Type-erased child object stored in [`QuickSetting::children`].
// NOTE(port): Replaces Qt's `QObject *` entries in `QQmlListProperty<QObject>`.
pub type ChildObject = Box<dyn Any>;

/// Represents a quick setting item and its reactive properties.
pub struct QuickSetting {
    enabled: bool,
    available: bool,
    text: String,
    status: String,
    icon_name: String,
    settings_command: String,
    children: Vec<ChildObject>,
    enabled_changed_handlers: Vec<Box<dyn FnMut(bool)>>,
    available_changed_handlers: Vec<Box<dyn FnMut(bool)>>,
    text_changed_handlers: Vec<Box<dyn FnMut(String)>>,
    status_changed_handlers: Vec<Box<dyn FnMut(String)>>,
    icon_name_changed_handlers: Vec<Box<dyn FnMut(String)>>,
    settings_command_changed_handlers: Vec<Box<dyn FnMut(String)>>,
}

impl Default for QuickSetting {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for QuickSetting {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("QuickSetting")
            .field("enabled", &self.enabled)
            .field("available", &self.available)
            .field("text", &self.text)
            .field("status", &self.status)
            .field("icon_name", &self.icon_name)
            .field("settings_command", &self.settings_command)
            .field("children_len", &self.children.len())
            .finish()
    }
}

impl QuickSetting {
    /// Creates a new `QuickSetting` with `enabled` and `available` defaulting to `true`.
    pub fn new() -> Self {
        Self {
            enabled: true,
            available: true,
            text: String::new(),
            status: String::new(),
            icon_name: String::new(),
            settings_command: String::new(),
            children: Vec::new(),
            enabled_changed_handlers: Vec::new(),
            available_changed_handlers: Vec::new(),
            text_changed_handlers: Vec::new(),
            status_changed_handlers: Vec::new(),
            icon_name_changed_handlers: Vec::new(),
            settings_command_changed_handlers: Vec::new(),
        }
    }

    /// Returns the (upper) text / title of a quicksetting item.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Returns the lower / status text of a quicksetting item.
    pub fn status(&self) -> &str {
        &self.status
    }

    /// Returns the icon name of the quicksetting item.
    pub fn icon_name(&self) -> &str {
        &self.icon_name
    }

    /// Returns a command that opens the settings app when tapped.
    pub fn settings_command(&self) -> &str {
        &self.settings_command
    }

    /// Returns enabled property.
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Returns available property.
    pub fn is_available(&self) -> bool {
        self.available
    }

    /// Sets whether this quicksetting is enabled and notifies listeners on change.
    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled == enabled {
            return;
        }

        self.enabled = enabled;
        for handler in &mut self.enabled_changed_handlers {
            handler(enabled);
        }
    }

    /// Sets whether this quicksetting is available in the drawer and notifies listeners on change.
    pub fn set_available(&mut self, available: bool) {
        if self.available == available {
            return;
        }

        self.available = available;
        for handler in &mut self.available_changed_handlers {
            handler(available);
        }
    }

    /// Sets the command that opens the settings app when tapped and notifies listeners on change.
    pub fn set_settings_command(&mut self, settings_command: impl Into<String>) {
        let settings_command = settings_command.into();
        if self.settings_command == settings_command {
            return;
        }

        self.settings_command = settings_command;
        for handler in &mut self.settings_command_changed_handlers {
            handler(self.settings_command.clone());
        }
    }

    /// Sets the icon name of the quicksetting item and notifies listeners on change.
    pub fn set_icon_name(&mut self, icon_name: impl Into<String>) {
        let icon_name = icon_name.into();
        if self.icon_name == icon_name {
            return;
        }

        self.icon_name = icon_name;
        for handler in &mut self.icon_name_changed_handlers {
            handler(self.icon_name.clone());
        }
    }

    /// Sets the main text / title of the quicksetting item and notifies listeners on change.
    pub fn set_text(&mut self, text: impl Into<String>) {
        let text = text.into();
        if self.text == text {
            return;
        }

        self.text = text;
        for handler in &mut self.text_changed_handlers {
            handler(self.text.clone());
        }
    }

    /// Sets the status (lower) text of the quicksetting item and notifies listeners on change.
    pub fn set_status(&mut self, status: impl Into<String>) {
        let status = status.into();
        if self.status == status {
            return;
        }

        self.status = status;
        for handler in &mut self.status_changed_handlers {
            handler(self.status.clone());
        }
    }

    /// Returns a slice of attached child objects.
    // NOTE(port): Replaces `QQmlListProperty<QObject> QuickSetting::children()`.
    pub fn children(&self) -> &[ChildObject] {
        &self.children
    }

    /// Returns a mutable reference to the attached child objects list.
    // NOTE(port): Provides mutable access corresponding to `QQmlListProperty<QObject>` backing `m_children`.
    pub fn children_mut(&mut self) -> &mut Vec<ChildObject> {
        &mut self.children
    }

    /// Registers a callback invoked when `enabled` changes.
    pub fn on_enabled_changed<F>(&mut self, handler: F)
    where
        F: FnMut(bool) + 'static,
    {
        self.enabled_changed_handlers.push(Box::new(handler));
    }

    /// Registers a callback invoked when `available` changes.
    pub fn on_available_changed<F>(&mut self, handler: F)
    where
        F: FnMut(bool) + 'static,
    {
        self.available_changed_handlers.push(Box::new(handler));
    }

    /// Registers a callback invoked when `text` changes.
    pub fn on_text_changed<F>(&mut self, handler: F)
    where
        F: FnMut(String) + 'static,
    {
        self.text_changed_handlers.push(Box::new(handler));
    }

    /// Registers a callback invoked when `status` changes.
    pub fn on_status_changed<F>(&mut self, handler: F)
    where
        F: FnMut(String) + 'static,
    {
        self.status_changed_handlers.push(Box::new(handler));
    }

    /// Registers a callback invoked when `icon_name` changes.
    pub fn on_icon_name_changed<F>(&mut self, handler: F)
    where
        F: FnMut(String) + 'static,
    {
        self.icon_name_changed_handlers.push(Box::new(handler));
    }

    /// Registers a callback invoked when `settings_command` changes.
    pub fn on_settings_command_changed<F>(&mut self, handler: F)
    where
        F: FnMut(String) + 'static,
    {
        self.settings_command_changed_handlers
            .push(Box::new(handler));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn defaults_and_change_signals() {
        let mut qs = QuickSetting::new();
        assert!(qs.is_enabled());
        assert!(qs.is_available());
        assert_eq!(qs.text(), "");
        assert_eq!(qs.status(), "");
        assert_eq!(qs.icon_name(), "");
        assert_eq!(qs.settings_command(), "");

        let events = Rc::new(RefCell::new(Vec::<String>::new()));

        {
            let e = Rc::clone(&events);
            qs.on_enabled_changed(move |v| e.borrow_mut().push(format!("enabled:{v}")));
        }
        {
            let e = Rc::clone(&events);
            qs.on_available_changed(move |v| e.borrow_mut().push(format!("available:{v}")));
        }
        {
            let e = Rc::clone(&events);
            qs.on_text_changed(move |v| e.borrow_mut().push(format!("text:{v}")));
        }
        {
            let e = Rc::clone(&events);
            qs.on_status_changed(move |v| e.borrow_mut().push(format!("status:{v}")));
        }
        {
            let e = Rc::clone(&events);
            qs.on_icon_name_changed(move |v| e.borrow_mut().push(format!("icon:{v}")));
        }
        {
            let e = Rc::clone(&events);
            qs.on_settings_command_changed(move |v| e.borrow_mut().push(format!("cmd:{v}")));
        }

        // Setting the same default value should not emit signals.
        qs.set_enabled(true);
        qs.set_available(true);
        qs.set_text("");
        assert!(events.borrow().is_empty());

        qs.set_enabled(false);
        qs.set_available(false);
        qs.set_text("Wi-Fi");
        qs.set_status("Connected");
        qs.set_icon_name("network-wireless");
        qs.set_settings_command("kcm_networkmanagement");

        assert_eq!(
            *events.borrow(),
            vec![
                "enabled:false",
                "available:false",
                "text:Wi-Fi",
                "status:Connected",
                "icon:network-wireless",
                "cmd:kcm_networkmanagement",
            ]
        );
    }
}
