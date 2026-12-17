// DEPS: zbus = "5"
// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2024 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Rust port of `components/screenbrightnessplugin/screenbrightnessutil.cpp`.
//!
//! Provides the current and maximum screen brightness through the Solid
//! PowerManagement brightness-control interface on the session D-Bus.

use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;
use std::time::Duration;

use zbus::blocking::{Connection, Proxy};

const DBUS_SERVICE: &str = "org.kde.Solid.PowerManagement";
const DBUS_PATH: &str = "/org/kde/Solid/PowerManagement/Actions/BrightnessControl";
const DBUS_INTERFACE: &str = "org.kde.Solid.PowerManagement.Actions.BrightnessControl";
const WATCHED_SERVICE: &str = "org.kde.Solid.PowerManagement.Actions.BrightnessControl";
const WATCHER_RETRY_DELAY: Duration = Duration::from_millis(500);

type VoidHandler = Box<dyn FnMut()>;

enum BrightnessEvent {
    BrightnessChanged,
    BrightnessMaxChanged,
    BrightnessReply(Result<i32, String>),
    BrightnessMaxReply(Result<i32, String>),
    ServiceRegistered,
    ServiceUnregistered,
}

/// Utility class providing useful functions related to screen brightness.
pub struct ScreenBrightnessUtil {
    connection: Option<Connection>,
    events_sender: Sender<BrightnessEvent>,
    events: Receiver<BrightnessEvent>,
    brightness: i32,
    max_brightness: i32,
    brightness_available: bool,
    brightness_changed_handlers: Vec<VoidHandler>,
    max_brightness_changed_handlers: Vec<VoidHandler>,
    brightness_available_changed_handlers: Vec<VoidHandler>,
}

impl ScreenBrightnessUtil {
    /// Creates the brightness interface, fetches its initial values, and watches
    /// for interface signals and changes in the service owner.
    pub fn new() -> Self {
        let (events_sender, events) = mpsc::channel();
        let mut utility = Self {
            connection: None,
            events_sender,
            events,
            brightness: 0,
            max_brightness: 0,
            brightness_available: false,
            brightness_changed_handlers: Vec::new(),
            max_brightness_changed_handlers: Vec::new(),
            brightness_available_changed_handlers: Vec::new(),
        };

        if let Some(connection) = utility.session_bus() {
            utility.brightness_available = interface_is_valid(&connection);
            spawn_signal_watcher(connection.clone(), utility.events_sender.clone());
            spawn_service_watcher(connection.clone(), utility.events_sender.clone());
            utility.fetch_brightness();
            utility.fetch_max_brightness();
        }
        utility
    }

    pub fn brightness(&self) -> i32 {
        self.brightness
    }

    /// Sends `setBrightness` to the Solid brightness-control interface.
    pub fn set_brightness(&mut self, brightness: i32) {
        let Some(connection) = self.session_bus() else {
            return;
        };

        // The generated Qt DBus proxy sends this call asynchronously and ignores
        // its reply; keep the call off the caller's event-loop thread as well.
        thread::spawn(move || {
            let _ = Proxy::new(&connection, DBUS_SERVICE, DBUS_PATH, DBUS_INTERFACE)
                .and_then(|proxy| proxy.call::<_, _, ()>("setBrightness", &(brightness,)));
        });
    }

    pub fn max_brightness(&self) -> i32 {
        self.max_brightness
    }

    pub fn brightness_available(&self) -> bool {
        self.brightness_available
    }

    pub fn on_brightness_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.brightness_changed_handlers.push(Box::new(handler));
    }

    pub fn on_max_brightness_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.max_brightness_changed_handlers.push(Box::new(handler));
    }

    pub fn on_brightness_available_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.brightness_available_changed_handlers
            .push(Box::new(handler));
    }

    /// Dispatches completed D-Bus calls, interface signals, and service-owner
    /// notifications to the registered callbacks.
    pub fn process_pending_events(&mut self) {
        loop {
            match self.events.try_recv() {
                Ok(BrightnessEvent::BrightnessChanged) => self.fetch_brightness(),
                Ok(BrightnessEvent::BrightnessMaxChanged) => self.fetch_max_brightness(),
                Ok(BrightnessEvent::BrightnessReply(Ok(value))) => {
                    self.update_brightness(value);
                }
                Ok(BrightnessEvent::BrightnessReply(Err(error))) => {
                    eprintln!("Getting brightness failed: {error}");
                }
                Ok(BrightnessEvent::BrightnessMaxReply(Ok(value))) => {
                    self.update_max_brightness(value);
                }
                Ok(BrightnessEvent::BrightnessMaxReply(Err(error))) => {
                    eprintln!("Getting max brightness failed: {error}");
                }
                Ok(BrightnessEvent::ServiceRegistered) => {
                    if let Some(connection) = self.session_bus() {
                        self.set_brightness_available(interface_is_valid(&connection));
                    }
                    self.fetch_brightness();
                    self.fetch_max_brightness();
                    self.emit_brightness_available_changed();
                }
                Ok(BrightnessEvent::ServiceUnregistered) => {
                    self.set_brightness_available(false);
                    self.emit_brightness_available_changed();
                }
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            }
        }
    }

    fn fetch_brightness(&self) {
        if let Some(connection) = self.connection.clone() {
            spawn_brightness_call(connection, self.events_sender.clone(), false);
        }
    }

    fn fetch_max_brightness(&self) {
        if let Some(connection) = self.connection.clone() {
            spawn_brightness_call(connection, self.events_sender.clone(), true);
        }
    }

    fn update_brightness(&mut self, value: i32) {
        if self.brightness != value {
            self.brightness = value;
            for handler in &mut self.brightness_changed_handlers {
                handler();
            }
        }
    }

    fn update_max_brightness(&mut self, value: i32) {
        if self.max_brightness != value {
            self.max_brightness = value;
            for handler in &mut self.max_brightness_changed_handlers {
                handler();
            }
        }
    }

    fn set_brightness_available(&mut self, available: bool) {
        self.brightness_available = available;
    }

    fn emit_brightness_available_changed(&mut self) {
        for handler in &mut self.brightness_available_changed_handlers {
            handler();
        }
    }

    fn session_bus(&mut self) -> Option<Connection> {
        if self.connection.is_none() {
            match Connection::session() {
                Ok(connection) => self.connection = Some(connection),
                Err(error) => {
                    eprintln!("Failed to connect to the session bus: {error}");
                    return None;
                }
            }
        }
        self.connection.clone()
    }
}

impl Default for ScreenBrightnessUtil {
    fn default() -> Self {
        Self::new()
    }
}

fn interface_is_valid(connection: &Connection) -> bool {
    Proxy::new(connection, DBUS_SERVICE, DBUS_PATH, DBUS_INTERFACE)
        .map(|proxy| proxy.introspect().is_ok())
        .unwrap_or(false)
}

fn spawn_brightness_call(connection: Connection, sender: Sender<BrightnessEvent>, maximum: bool) {
    thread::spawn(move || {
        let method = if maximum {
            "brightnessMax"
        } else {
            "brightness"
        };
        let result = Proxy::new(&connection, DBUS_SERVICE, DBUS_PATH, DBUS_INTERFACE)
            .and_then(|proxy| proxy.call::<_, _, i32>(method, &()))
            .map_err(|error| error.to_string());

        let event = if maximum {
            BrightnessEvent::BrightnessMaxReply(result)
        } else {
            BrightnessEvent::BrightnessReply(result)
        };
        let _ = sender.send(event);
    });
}

fn spawn_signal_watcher(connection: Connection, sender: Sender<BrightnessEvent>) {
    spawn_brightness_signal_watcher(
        connection.clone(),
        sender.clone(),
        "brightnessChanged",
        false,
    );
    spawn_brightness_signal_watcher(connection, sender, "brightnessMaxChanged", true);
}

fn spawn_brightness_signal_watcher(
    connection: Connection,
    sender: Sender<BrightnessEvent>,
    signal_name: &'static str,
    maximum: bool,
) {
    thread::spawn(move || loop {
        let proxy = match Proxy::new(&connection, DBUS_SERVICE, DBUS_PATH, DBUS_INTERFACE) {
            Ok(proxy) => proxy,
            Err(_) => {
                thread::sleep(WATCHER_RETRY_DELAY);
                continue;
            }
        };
        let mut signals = match proxy.receive_signal(signal_name) {
            Ok(signals) => signals,
            Err(_) => {
                thread::sleep(WATCHER_RETRY_DELAY);
                continue;
            }
        };

        while let Some(message) = signals.next() {
            if let Ok(value) = message.body().deserialize::<i32>() {
                let event = if maximum {
                    BrightnessEvent::BrightnessMaxChanged
                } else {
                    BrightnessEvent::BrightnessChanged
                };
                let _ = value;
                if sender.send(event).is_err() {
                    return;
                }
            }
        }
        thread::sleep(WATCHER_RETRY_DELAY);
    });
}

fn spawn_service_watcher(connection: Connection, sender: Sender<BrightnessEvent>) {
    thread::spawn(move || loop {
        let proxy = match Proxy::new(
            &connection,
            "org.freedesktop.DBus",
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
        ) {
            Ok(proxy) => proxy,
            Err(_) => {
                thread::sleep(WATCHER_RETRY_DELAY);
                continue;
            }
        };

        let mut owners = match proxy.receive_signal("NameOwnerChanged") {
            Ok(owners) => owners,
            Err(_) => {
                thread::sleep(WATCHER_RETRY_DELAY);
                continue;
            }
        };

        while let Some(message) = owners.next() {
            if let Ok((service, old_owner, new_owner)) =
                message.body().deserialize::<(String, String, String)>()
            {
                if service == WATCHED_SERVICE {
                    let event = if old_owner.is_empty() && !new_owner.is_empty() {
                        Some(BrightnessEvent::ServiceRegistered)
                    } else if !old_owner.is_empty() && new_owner.is_empty() {
                        Some(BrightnessEvent::ServiceUnregistered)
                    } else {
                        None
                    };
                    if let Some(event) = event {
                        if sender.send(event).is_err() {
                            return;
                        }
                    }
                }
            }
        }

        thread::sleep(WATCHER_RETRY_DELAY);
    });
}
