/*
// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
 *   SPDX-FileCopyrightText: 2015 Marco Martin <mart@kde.org>
 *
 *   SPDX-License-Identifier: GPL-2.0-or-later
 */

use std::any::Any;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::thread;

/// Plugin metadata file referenced by `K_PLUGIN_CLASS_WITH_JSON(TaskPanel, "metadata.json")`.
pub const PLUGIN_METADATA_FILE: &str = "metadata.json";

/// D-Bus service name for KGlobalAccel.
pub const KGLOBALACCEL_SERVICE: &str = "org.kde.kglobalaccel";

/// D-Bus object path for the KWin global shortcut component.
pub const KWIN_COMPONENT_PATH: &str = "/component/kwin";

/// D-Bus interface for invoking global shortcuts.
pub const KGLOBALACCEL_COMPONENT_INTERFACE: &str = "org.kde.kglobalaccel.Component";

/// D-Bus method name used to trigger a shortcut.
pub const INVOKE_SHORTCUT_METHOD: &str = "invokeShortcut";

/// Shortcut identifier for the Mobile Task Switcher.
pub const MOBILE_TASK_SWITCHER_SHORTCUT: &str = "Mobile Task Switcher";

/// Shared parent object handle corresponding to `QObject *parent`.
pub type ParentObject = Arc<dyn Any + Send + Sync>;

/// Lightweight representation of `KPluginMetaData` for `TaskPanel`.
// NOTE(port): Plasma's `KPluginMetaData` is modeled directly without Qt/KF6 dependencies.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct KPluginMetaData {
    pub plugin_id: String,
    pub name: String,
    pub metadata_file: String,
}

impl KPluginMetaData {
    /// Creates plugin metadata with the given plugin ID and display name.
    pub fn new(plugin_id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            plugin_id: plugin_id.into(),
            name: name.into(),
            metadata_file: PLUGIN_METADATA_FILE.to_string(),
        }
    }
}

/// Variant value corresponding to entries in `QVariantList`.
#[derive(Debug, Clone, PartialEq)]
pub enum Variant {
    Null,
    Bool(bool),
    Int(i64),
    Double(f64),
    String(String),
}

/// List of variant arguments corresponding to `QVariantList`.
pub type VariantList = Vec<Variant>;

/// D-Bus method call payload mirroring `QDBusMessage::createMethodCall`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DBusMethodCall {
    pub service: String,
    pub path: String,
    pub interface: String,
    pub method: String,
    pub arguments: Vec<String>,
}

impl DBusMethodCall {
    /// Creates a new D-Bus method call description.
    pub fn create_method_call(
        service: impl Into<String>,
        path: impl Into<String>,
        interface: impl Into<String>,
        method: impl Into<String>,
    ) -> Self {
        Self {
            service: service.into(),
            path: path.into(),
            interface: interface.into(),
            method: method.into(),
            arguments: Vec::new(),
        }
    }

    /// Sets the string arguments for the D-Bus call.
    pub fn set_arguments(&mut self, arguments: Vec<String>) {
        self.arguments = arguments;
    }
}

// register type for Keyboards.KWinVirtualKeyboard.forceActivate();
// NOTE(port): `Q_DECLARE_METATYPE(QDBusPendingReply<>)` is a Qt meta-type registration with no runtime equivalent needed in Rust.

/// Task panel containment (`Plasma::Containment` subclass in C++).
#[derive(Debug, Clone, Default)]
pub struct TaskPanel {
    parent: Option<ParentObject>,
    data: KPluginMetaData,
    args: VariantList,
}

impl TaskPanel {
    /// Constructs a new `TaskPanel` containment with optional parent, plugin metadata, and args.
    pub fn new(parent: Option<ParentObject>, data: KPluginMetaData, args: VariantList) -> Self {
        Self { parent, data, args }
    }

    /// Returns the optional parent object reference.
    pub fn parent(&self) -> Option<&ParentObject> {
        self.parent.as_ref()
    }

    /// Returns the plugin metadata passed to the containment.
    pub fn plugin_metadata(&self) -> &KPluginMetaData {
        &self.data
    }

    /// Returns the containment initialization arguments.
    pub fn args(&self) -> &[Variant] {
        &self.args
    }

    /// Builds the D-Bus message used by `trigger_task_switcher`.
    pub fn build_trigger_task_switcher_message() -> DBusMethodCall {
        let mut message = DBusMethodCall::create_method_call(
            KGLOBALACCEL_SERVICE,
            KWIN_COMPONENT_PATH,
            KGLOBALACCEL_COMPONENT_INTERFACE,
            INVOKE_SHORTCUT_METHOD,
        );
        message.set_arguments(vec![MOBILE_TASK_SWITCHER_SHORTCUT.to_string()]);
        message
    }

    /// Triggers the KWin Mobile Task Switcher shortcut over the session D-Bus.
    pub fn trigger_task_switcher(&self) {
        let message = Self::build_trigger_task_switcher_message();

        // this does not block, so it won't necessarily be called before the method returns
        // NOTE(port): Replaces `QDBusConnection::sessionBus().send(message)` with a non-blocking
        // background dispatch via `dbus-send` (falling back to `gdbus`) to avoid Qt dependencies.
        send_session_bus_nonblocking(message);
    }
}

/// Dispatches a D-Bus method call on the session bus without blocking the caller.
fn send_session_bus_nonblocking(message: DBusMethodCall) {
    thread::spawn(move || {
        let member = format!("{}.{}", message.interface, message.method);
        let mut dbus_send = Command::new("dbus-send");
        dbus_send
            .arg("--session")
            .arg("--type=method_call")
            .arg(format!("--dest={}", message.service))
            .arg(&message.path)
            .arg(&member);
        for arg in &message.arguments {
            dbus_send.arg(format!("string:{arg}"));
        }
        dbus_send
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());

        if let Ok(mut child) = dbus_send.spawn() {
            let _ = child.wait();
            return;
        }

        let mut gdbus = Command::new("gdbus");
        gdbus
            .arg("call")
            .arg("--session")
            .arg("--dest")
            .arg(&message.service)
            .arg("--object-path")
            .arg(&message.path)
            .arg("--method")
            .arg(&member);
        for arg in &message.arguments {
            gdbus.arg(arg);
        }
        gdbus
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());

        if let Ok(mut child) = gdbus.spawn() {
            let _ = child.wait();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constructs_task_panel_with_metadata_and_args() {
        let meta = KPluginMetaData::new("org.kde.plasma.mobile.taskpanel", "Task Panel");
        let args = vec![Variant::String("test".to_string())];
        let panel = TaskPanel::new(None, meta.clone(), args.clone());

        assert!(panel.parent().is_none());
        assert_eq!(panel.plugin_metadata(), &meta);
        assert_eq!(panel.plugin_metadata().metadata_file, PLUGIN_METADATA_FILE);
        assert_eq!(panel.args(), args.as_slice());
    }

    #[test]
    fn builds_expected_kglobalaccel_dbus_message() {
        let msg = TaskPanel::build_trigger_task_switcher_message();
        assert_eq!(msg.service, "org.kde.kglobalaccel");
        assert_eq!(msg.path, "/component/kwin");
        assert_eq!(msg.interface, "org.kde.kglobalaccel.Component");
        assert_eq!(msg.method, "invokeShortcut");
        assert_eq!(msg.arguments, vec!["Mobile Task Switcher".to_string()]);
    }
}
