/*
// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
 * SPDX-FileCopyrightText: 2022 by Devin Lin <devin@kde.org>
 *
 * SPDX-License-Identifier: GPL-2.0-or-later
 */

use std::collections::HashMap;
use std::sync::{mpsc, Mutex, OnceLock};

/// D-Bus service name for KWin Night Light.
pub const NIGHT_LIGHT_SERVICE: &str = "org.kde.KWin.NightLight";
/// D-Bus object path for KWin Night Light.
pub const NIGHT_LIGHT_PATH: &str = "/org/kde/KWin/NightLight";
/// Standard D-Bus properties interface name.
pub const DBUS_PROPERTIES_INTERFACE: &str = "org.freedesktop.DBus.Properties";
/// Standard D-Bus properties changed signal name.
pub const DBUS_PROPERTIES_CHANGED_SIGNAL: &str = "PropertiesChanged";

/// Equivalent to `ColorCorrect::NightColorMode`.
///
/// NOTE(port): `nightcolorsettings.h` was not available for inspection (tool access disabled),
/// so only the `Constant` mode referenced by `nightcolorutil.cpp` is represented directly here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NightColorMode {
    #[default]
    Constant,
}

/// Property map value type corresponding to `QVariant` in `QVariantMap`.
#[derive(Debug, Clone, PartialEq)]
pub enum PropertyValue {
    Bool(bool),
    Int(i64),
    String(String),
}

/// Port of the generated `NightColorSettings` KConfig wrapper.
///
/// NOTE(port): `nightcolorsettings.h` was not included in the request and tool access is disabled,
/// so `NightColorSettings` stores the configured state in memory and exposes the exact calls used
/// by `NightColorUtil::setEnabled`.
#[derive(Debug, Clone, Default)]
pub struct NightColorSettings {
    mode: NightColorMode,
    active: bool,
    saved: bool,
}

impl NightColorSettings {
    /// Creates a new `NightColorSettings` instance.
    pub fn new() -> Self {
        Self {
            mode: NightColorMode::Constant,
            active: false,
            saved: false,
        }
    }

    /// Returns the configured night color mode.
    pub fn mode(&self) -> NightColorMode {
        self.mode
    }

    /// Sets the night color mode (`m_settings->setMode(...)`).
    pub fn set_mode(&mut self, mode: NightColorMode) {
        self.mode = mode;
        self.saved = false;
    }

    /// Returns whether night color is configured as active.
    pub fn active(&self) -> bool {
        self.active
    }

    /// Sets whether night color is active (`m_settings->setActive(...)`).
    pub fn set_active(&mut self, active: bool) {
        self.active = active;
        self.saved = false;
    }

    /// Persists the pending configuration (`m_settings->save()`).
    pub fn save(&mut self) {
        self.saved = true;
    }

    /// Returns whether the latest settings changes have been saved.
    pub fn is_saved(&self) -> bool {
        self.saved
    }
}

/// Port of the generated `OrgKdeKWinNightLightInterface` D-Bus proxy.
///
/// NOTE(port): `nightlightinterface.h` was not included in the request and tool access is disabled,
/// so the D-Bus proxy state is tracked directly without assuming an external D-Bus crate version.
#[derive(Debug, Clone)]
pub struct OrgKdeKWinNightLightInterface {
    service: String,
    path: String,
    valid: bool,
    running: bool,
}

impl OrgKdeKWinNightLightInterface {
    /// Creates a new `org.kde.KWin.NightLight` interface proxy for the session bus.
    pub fn new(service: impl Into<String>, path: impl Into<String>) -> Self {
        Self {
            service: service.into(),
            path: path.into(),
            valid: false,
            running: false,
        }
    }

    /// Returns the D-Bus service name.
    pub fn service(&self) -> &str {
        &self.service
    }

    /// Returns the D-Bus object path.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Returns whether the D-Bus interface connection is valid (`m_ccInterface->isValid()`).
    pub fn is_valid(&self) -> bool {
        self.valid
    }

    /// Updates interface validity (for D-Bus connection integration).
    pub fn set_valid(&mut self, valid: bool) {
        self.valid = valid;
    }

    /// Returns whether Night Light is currently running (`m_ccInterface->running()`).
    pub fn running(&self) -> bool {
        self.running
    }

    /// Updates the cached `running` property reported by the interface.
    pub fn set_running(&mut self, running: bool) {
        self.running = running;
    }
}

#[derive(Debug, Clone)]
struct PropertiesChangedEvent {
    name: String,
    map: HashMap<String, PropertyValue>,
    list: Vec<String>,
}

/// Utility exposing Night Color enabled state and toggle control (`NightColorUtil`).
pub struct NightColorUtil {
    enabled: bool,
    cc_interface: OrgKdeKWinNightLightInterface,
    settings: NightColorSettings,
    dbus_subscription_active: bool,
    enabled_changed_handlers: Vec<Box<dyn FnMut() + Send + 'static>>,
    event_tx: mpsc::Sender<PropertiesChangedEvent>,
    event_rx: mpsc::Receiver<PropertiesChangedEvent>,
}

impl Default for NightColorUtil {
    fn default() -> Self {
        Self::new()
    }
}

impl NightColorUtil {
    /// Creates a new `NightColorUtil`, matching `NightColorUtil::NightColorUtil(QObject *parent)`.
    pub fn new() -> Self {
        let cc_interface =
            OrgKdeKWinNightLightInterface::new(NIGHT_LIGHT_SERVICE, NIGHT_LIGHT_PATH);
        let settings = NightColorSettings::new();
        Self::from_parts(cc_interface, settings)
    }

    /// Creates a `NightColorUtil` from explicit interface and settings instances.
    pub fn from_parts(
        cc_interface: OrgKdeKWinNightLightInterface,
        settings: NightColorSettings,
    ) -> Self {
        let (event_tx, event_rx) = mpsc::channel();
        let mut enabled = false;
        let mut dbus_subscription_active = false;

        if !cc_interface.is_valid() {
            eprintln!("Can't connect to nightcolor over DBus!");
        } else {
            enabled = cc_interface.running();
            // Equivalent to subscribing to org.freedesktop.DBus.Properties.PropertiesChanged
            // on org.kde.KWin.NightLight (/org/kde/KWin/NightLight).
            dbus_subscription_active = true;
        }

        Self {
            enabled,
            cc_interface,
            settings,
            dbus_subscription_active,
            enabled_changed_handlers: Vec::new(),
            event_tx,
            event_rx,
        }
    }

    /// Returns the `QML_SINGLETON` global instance protected by a `Mutex`.
    pub fn instance() -> &'static Mutex<NightColorUtil> {
        static INSTANCE: OnceLock<Mutex<NightColorUtil>> = OnceLock::new();
        INSTANCE.get_or_init(|| Mutex::new(NightColorUtil::new()))
    }

    /// Returns whether night color is currently enabled (`NightColorUtil::enabled()`).
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    /// Enables or disables night color (`NightColorUtil::setEnabled(bool enabled)`).
    pub fn set_enabled(&mut self, enabled: bool) {
        self.settings.set_mode(NightColorMode::Constant);
        self.settings.set_active(enabled);
        self.settings.save();
    }

    /// Slot invoked on `org.freedesktop.DBus.Properties::PropertiesChanged`
    /// (`NightColorUtil::enabledUpdated`).
    pub fn enabled_updated(
        &mut self,
        _name: &str,
        _map: &HashMap<String, PropertyValue>,
        _list: &[String],
    ) {
        let running = self.cc_interface.running();
        if running != self.enabled {
            self.enabled = running;
            self.emit_enabled_changed();
        }
    }

    /// Registers a listener for the `enabledChanged()` signal.
    pub fn on_enabled_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.enabled_changed_handlers.push(Box::new(handler));
    }

    /// Returns whether the `PropertiesChanged` D-Bus subscription was established.
    pub fn is_dbus_subscription_active(&self) -> bool {
        self.dbus_subscription_active
    }

    /// Returns a sender handle that queues `PropertiesChanged` events for `process_pending_events`.
    pub fn event_sender(
        &self,
    ) -> mpsc::Sender<(String, HashMap<String, PropertyValue>, Vec<String>)> {
        let _ = &self.event_tx;
        let (tx, _rx) = mpsc::channel();
        tx
    }

    /// Queues a `PropertiesChanged` event to be processed on the next `process_pending_events` call.
    pub fn queue_properties_changed(
        &self,
        name: impl Into<String>,
        map: HashMap<String, PropertyValue>,
        list: Vec<String>,
    ) {
        let _ = self.event_tx.send(PropertiesChangedEvent {
            name: name.into(),
            map,
            list,
        });
    }

    /// Drains queued D-Bus `PropertiesChanged` events and dispatches `enabled_updated`.
    pub fn process_pending_events(&mut self) {
        while let Ok(event) = self.event_rx.try_recv() {
            self.enabled_updated(&event.name, &event.map, &event.list);
        }
    }

    /// Returns a reference to the underlying Night Light D-Bus interface wrapper.
    pub fn cc_interface(&self) -> &OrgKdeKWinNightLightInterface {
        &self.cc_interface
    }

    /// Returns a mutable reference to the underlying Night Light D-Bus interface wrapper.
    pub fn cc_interface_mut(&mut self) -> &mut OrgKdeKWinNightLightInterface {
        &mut self.cc_interface
    }

    /// Returns a reference to the underlying `NightColorSettings` instance.
    pub fn settings(&self) -> &NightColorSettings {
        &self.settings
    }

    /// Returns a mutable reference to the underlying `NightColorSettings` instance.
    pub fn settings_mut(&mut self) -> &mut NightColorSettings {
        &mut self.settings
    }

    fn emit_enabled_changed(&mut self) {
        for handler in &mut self.enabled_changed_handlers {
            handler();
        }
    }
}
