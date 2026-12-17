// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2025 Florian RICHER <florian.richer@protonmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! D-Bus client for an individual Waydroid application.

use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;
use std::time::Duration;

use zbus::blocking::{Connection, Proxy};

const SERVICE: &str = "org.kde.plasmashell";
const INTERFACE: &str = "org.kde.plasmashell.WaydroidApplication";
const WATCHER_RETRY_DELAY: Duration = Duration::from_millis(500);

enum ClientEvent {
    ServiceOwnerChanged(Option<String>),
    NameFetched(Result<String, String>),
    PackageNameFetched(Result<String, String>),
}

/// D-Bus client for an individual Waydroid application object.
///
/// D-Bus watcher and method-call threads enqueue results; callbacks are
/// dispatched by `process_pending_events`, analogous to Qt's event loop.
pub struct WaydroidApplicationDBusClient {
    connection: Option<Connection>,
    object_path: String,
    name: String,
    package_name: String,
    connected: bool,
    sender: Sender<ClientEvent>,
    events: Receiver<ClientEvent>,
    name_changed_handlers: Vec<Box<dyn FnMut()>>,
    package_name_changed_handlers: Vec<Box<dyn FnMut()>>,
}

impl WaydroidApplicationDBusClient {
    pub fn new(object_path: impl Into<String>) -> Self {
        let object_path = object_path.into();
        let (sender, events) = mpsc::channel();
        let mut client = Self {
            connection: None,
            object_path,
            name: String::new(),
            package_name: String::new(),
            connected: false,
            sender,
            events,
            name_changed_handlers: Vec::new(),
            package_name_changed_handlers: Vec::new(),
        };

        match Connection::session() {
            Ok(connection) => {
                client.connection = Some(connection.clone());
                if service_registered(&connection) {
                    client.connected = true;
                    if client.interface_is_valid(&connection) {
                        client.connect_signals();
                    }
                }
                spawn_service_watcher(
                    connection,
                    client.object_path.clone(),
                    client.sender.clone(),
                );
            }
            Err(error) => eprintln!("Failed to connect to the session bus: {error}"),
        }

        client
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    pub fn object_path(&self) -> &str {
        &self.object_path
    }

    pub fn on_name_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.name_changed_handlers.push(Box::new(handler));
    }

    pub fn on_package_name_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.package_name_changed_handlers.push(Box::new(handler));
    }

    /// Processes D-Bus service-owner notifications and completed method calls.
    pub fn process_pending_events(&mut self) {
        loop {
            match self.events.try_recv() {
                Ok(ClientEvent::ServiceOwnerChanged(owner)) => {
                    if owner.is_none() {
                        // Service stopped.
                        self.connected = false;
                    } else if !self.connected {
                        // Service started.
                        self.connected = true;
                        if let Some(connection) = self.connection.clone() {
                            if self.interface_is_valid(&connection) {
                                self.connect_signals();
                            }
                        }
                    }
                }
                Ok(ClientEvent::NameFetched(Ok(name))) => {
                    if self.name != name {
                        self.name = name;
                        for handler in &mut self.name_changed_handlers {
                            handler();
                        }
                    }
                }
                Ok(ClientEvent::NameFetched(Err(error))) => {
                    eprintln!("WaydroidApplicationDBusClient: Failed to fetch name: {error}");
                }
                Ok(ClientEvent::PackageNameFetched(Ok(package_name))) => {
                    if self.package_name != package_name {
                        self.package_name = package_name;
                        for handler in &mut self.package_name_changed_handlers {
                            handler();
                        }
                    }
                }
                Ok(ClientEvent::PackageNameFetched(Err(error))) => {
                    eprintln!(
                        "WaydroidApplicationDBusClient: Failed to fetch packageName: {error}"
                    );
                }
                Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
            }
        }
    }

    fn interface_is_valid(&self, connection: &Connection) -> bool {
        Proxy::new(connection, SERVICE, self.object_path.as_str(), INTERFACE).is_ok()
    }

    /// Initialize the two properties, corresponding to the original
    /// `connectSignals()` method.
    fn connect_signals(&self) {
        self.update_name();
        self.update_package_name();
    }

    fn update_name(&self) {
        if !self.connected {
            return;
        }
        spawn_property_call(
            self.connection.clone(),
            self.object_path.clone(),
            "name",
            self.sender.clone(),
            true,
        );
    }

    fn update_package_name(&self) {
        if !self.connected {
            return;
        }
        spawn_property_call(
            self.connection.clone(),
            self.object_path.clone(),
            "packageName",
            self.sender.clone(),
            false,
        );
    }
}

impl Default for WaydroidApplicationDBusClient {
    fn default() -> Self {
        Self::new("/")
    }
}

fn service_registered(connection: &Connection) -> bool {
    let reply = connection.call_method(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        Some("org.freedesktop.DBus"),
        "NameHasOwner",
        &(SERVICE,),
    );

    match reply {
        Ok(message) => message.body().deserialize::<bool>().unwrap_or(false),
        Err(_) => false,
    }
}

fn spawn_service_watcher(connection: Connection, object_path: String, sender: Sender<ClientEvent>) {
    thread::spawn(move || loop {
        let proxy =
            match Proxy::new_owned(connection.clone(), SERVICE, object_path.clone(), INTERFACE) {
                Ok(proxy) => proxy,
                Err(_) => {
                    thread::sleep(WATCHER_RETRY_DELAY);
                    continue;
                }
            };

        let mut owners = match proxy.receive_owner_changed() {
            Ok(owners) => owners,
            Err(_) => {
                thread::sleep(WATCHER_RETRY_DELAY);
                continue;
            }
        };

        while let Some(owner) = owners.next() {
            if sender
                .send(ClientEvent::ServiceOwnerChanged(
                    owner.map(|name| name.to_string()),
                ))
                .is_err()
            {
                return;
            }
        }

        thread::sleep(WATCHER_RETRY_DELAY);
    });
}

fn spawn_property_call(
    connection: Option<Connection>,
    object_path: String,
    method: &'static str,
    sender: Sender<ClientEvent>,
    is_name: bool,
) {
    let Some(connection) = connection else {
        return;
    };

    thread::spawn(move || {
        let result = Proxy::new_owned(connection, SERVICE, object_path, INTERFACE)
            .and_then(|proxy| proxy.call::<_, _, String>(method, &()))
            .map_err(|error| error.to_string());

        let event = if is_name {
            ClientEvent::NameFetched(result)
        } else {
            ClientEvent::PackageNameFetched(result)
        };
        let _ = sender.send(event);
    });
}
