// DEPS: zbus = "5"
// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2026 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Rust port of `components/rotationplugin/sensorproxy.cpp`.
//!
//! Communicates with `net.hadess.SensorProxy` over the system D-Bus and queues
//! property and service-owner changes for dispatch by `process_pending_events`.

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;
use std::time::Duration;

use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::Value;

use crate::components_rotationplugin_rotationutil::{SensorOrientation, SensorProxyBackend};

const SERVICE: &str = "net.hadess.SensorProxy";
const PATH: &str = "/net/hadess/SensorProxy";
const INTERFACE: &str = "net.hadess.SensorProxy";
const PROPERTIES_INTERFACE: &str = "org.freedesktop.DBus.Properties";
const WATCHER_RETRY_DELAY: Duration = Duration::from_millis(500);

/// Orientation reported by `iio-sensor-proxy`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Orientation {
    Undefined,
    TopUp,
    TopDown,
    LeftUp,
    RightUp,
}

enum SensorEvent {
    ServiceRegistered,
    ServiceUnregistered,
    PropertiesChanged(zbus::Message),
    PropertiesRetrieved(Result<zbus::Message, String>),
}

/// D-Bus client for the system `net.hadess.SensorProxy` service.
pub struct SensorProxy {
    available: bool,
    claimed: bool,
    orientation: Orientation,
    sender: Sender<SensorEvent>,
    events: Receiver<SensorEvent>,
    available_changed_handlers: Vec<Box<dyn FnMut()>>,
    orientation_changed_handlers: Vec<Box<dyn FnMut()>>,
}

impl SensorProxy {
    /// Creates the proxy, subscribes to service/property changes, and requests
    /// the current properties, matching the source constructor.
    pub fn new() -> Self {
        let (sender, events) = mpsc::channel();
        let mut proxy = Self {
            available: false,
            claimed: false,
            orientation: Orientation::Undefined,
            sender: sender.clone(),
            events,
            available_changed_handlers: Vec::new(),
            orientation_changed_handlers: Vec::new(),
        };

        spawn_service_watcher(sender.clone());
        spawn_properties_watcher(sender.clone());
        proxy.refresh_properties();
        proxy
    }

    pub fn available(&self) -> bool {
        self.available
    }

    pub fn orientation(&self) -> Orientation {
        self.orientation
    }

    pub fn claimed(&self) -> bool {
        self.claimed
    }

    /// Claims the accelerometer, then refreshes service properties when the
    /// asynchronous D-Bus request completes.
    pub fn claim_accelerometer(&mut self) {
        if self.claimed {
            return;
        }

        self.claimed = true;
        let sender = self.sender.clone();
        thread::spawn(move || {
            let result = call_sensor_method("ClaimAccelerometer");
            if let Err(error) = result {
                eprintln!("SensorProxy ClaimAccelerometer failed: {error}");
            }
            request_properties(&sender);
        });
    }

    /// Releases the accelerometer and resets the orientation to `Undefined`.
    pub fn release_accelerometer(&mut self) {
        if !self.claimed {
            return;
        }

        self.claimed = false;
        let _ = self.set_orientation(Orientation::Undefined);
        thread::spawn(|| {
            if let Err(error) = call_sensor_method("ReleaseAccelerometer") {
                eprintln!("SensorProxy ReleaseAccelerometer failed: {error}");
            }
        });
    }

    pub fn on_available_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.available_changed_handlers.push(Box::new(handler));
    }

    pub fn on_orientation_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.orientation_changed_handlers.push(Box::new(handler));
    }

    /// Dispatches queued D-Bus notifications to the registered callbacks.
    pub fn process_pending_events(&mut self) {
        loop {
            match self.events.try_recv() {
                Ok(SensorEvent::ServiceRegistered) => {
                    let should_reclaim = self.claimed;
                    self.claimed = false;
                    if should_reclaim {
                        self.claim_accelerometer();
                    } else {
                        self.refresh_properties();
                    }
                }
                Ok(SensorEvent::ServiceUnregistered) => {
                    self.set_available(false);
                    self.set_orientation(Orientation::Undefined);
                }
                Ok(SensorEvent::PropertiesChanged(message)) => {
                    self.properties_changed(message);
                }
                Ok(SensorEvent::PropertiesRetrieved(result)) => match result {
                    Ok(message) => self.properties_retrieved(message),
                    Err(_) => {
                        self.set_available(false);
                        self.set_orientation(Orientation::Undefined);
                    }
                },
                Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
            }
        }
    }

    fn refresh_properties(&self) {
        request_properties(&self.sender);
    }

    fn properties_retrieved(&mut self, message: zbus::Message) {
        let body = message.body();
        let properties = match body.deserialize::<HashMap<String, Value<'_>>>() {
            Ok(properties) => properties,
            Err(_) => {
                self.set_available(false);
                self.set_orientation(Orientation::Undefined);
                return;
            }
        };

        let available = properties
            .get("HasAccelerometer")
            .and_then(|value| value.downcast_ref::<bool>().ok())
            .unwrap_or(false);
        self.set_available(available);
        if self.claimed {
            let orientation = properties
                .get("AccelerometerOrientation")
                .and_then(|value| value.downcast_ref::<&str>().ok().map(str::to_owned))
                .unwrap_or_default();
            self.set_orientation(map_orientation(&orientation));
        }
    }

    fn properties_changed(&mut self, message: zbus::Message) {
        let body = message.body();
        let Ok((interface, mut changed, invalidated)) =
            body.deserialize::<(String, HashMap<String, Value<'_>>, Vec<String>)>()
        else {
            return;
        };
        if interface != INTERFACE {
            return;
        }

        if let Some(value) = changed.remove("HasAccelerometer") {
            let available = value.downcast::<bool>().unwrap_or(false);
            self.set_available(available);
        }
        if self.claimed {
            if let Some(value) = changed.remove("AccelerometerOrientation") {
                let orientation = value.downcast::<String>().unwrap_or_default();
                self.set_orientation(map_orientation(&orientation));
            }
        }
        if invalidated.iter().any(|property| {
            property == "HasAccelerometer" || property == "AccelerometerOrientation"
        }) {
            self.refresh_properties();
        }
    }

    fn set_available(&mut self, available: bool) {
        if self.available == available {
            return;
        }
        self.available = available;
        for handler in &mut self.available_changed_handlers {
            handler();
        }
    }

    fn set_orientation(&mut self, orientation: Orientation) {
        if self.orientation == orientation {
            return;
        }
        self.orientation = orientation;
        for handler in &mut self.orientation_changed_handlers {
            handler();
        }
    }
}

impl Default for SensorProxy {
    fn default() -> Self {
        Self::new()
    }
}

impl SensorProxyBackend for SensorProxy {
    fn available(&self) -> bool {
        self.available
    }

    fn orientation(&self) -> SensorOrientation {
        match self.orientation {
            Orientation::Undefined => SensorOrientation::Undefined,
            Orientation::TopUp => SensorOrientation::TopUp,
            Orientation::TopDown => SensorOrientation::TopDown,
            Orientation::LeftUp => SensorOrientation::LeftUp,
            Orientation::RightUp => SensorOrientation::RightUp,
        }
    }

    fn claimed(&self) -> bool {
        self.claimed
    }

    fn claim_accelerometer(&mut self) {
        SensorProxy::claim_accelerometer(self);
    }

    fn release_accelerometer(&mut self) {
        SensorProxy::release_accelerometer(self);
    }
}

impl Drop for SensorProxy {
    fn drop(&mut self) {
        self.release_accelerometer();
    }
}

fn map_orientation(orientation: &str) -> Orientation {
    match orientation {
        "normal" => Orientation::TopUp,
        "bottom-up" => Orientation::TopDown,
        "left-up" => Orientation::LeftUp,
        "right-up" => Orientation::RightUp,
        _ => Orientation::Undefined,
    }
}

fn call_sensor_method(method: &str) -> zbus::Result<()> {
    let connection = Connection::system()?;
    let proxy = Proxy::new(&connection, SERVICE, PATH, INTERFACE)?;
    proxy.call(method, &())
}

fn request_properties(sender: &Sender<SensorEvent>) {
    let sender = sender.clone();
    thread::spawn(move || {
        let result = (|| {
            let connection = Connection::system()?;
            let proxy = Proxy::new(&connection, SERVICE, PATH, PROPERTIES_INTERFACE)?;
            proxy.call_method("GetAll", &(INTERFACE,))
        })()
        .map_err(|error: zbus::Error| error.to_string());
        let _ = sender.send(SensorEvent::PropertiesRetrieved(result));
    });
}

fn spawn_service_watcher(sender: Sender<SensorEvent>) {
    thread::spawn(move || loop {
        let connection = match Connection::system() {
            Ok(connection) => connection,
            Err(_) => {
                thread::sleep(WATCHER_RETRY_DELAY);
                continue;
            }
        };
        let proxy = match Proxy::new(&connection, SERVICE, PATH, INTERFACE) {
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
            let event = if owner.is_some() {
                SensorEvent::ServiceRegistered
            } else {
                SensorEvent::ServiceUnregistered
            };
            if sender.send(event).is_err() {
                return;
            }
        }
        thread::sleep(WATCHER_RETRY_DELAY);
    });
}

fn spawn_properties_watcher(sender: Sender<SensorEvent>) {
    thread::spawn(move || loop {
        let connection = match Connection::system() {
            Ok(connection) => connection,
            Err(_) => {
                thread::sleep(WATCHER_RETRY_DELAY);
                continue;
            }
        };
        let proxy = match Proxy::new(&connection, SERVICE, PATH, PROPERTIES_INTERFACE) {
            Ok(proxy) => proxy,
            Err(_) => {
                thread::sleep(WATCHER_RETRY_DELAY);
                continue;
            }
        };
        let mut signals = match proxy.receive_signal("PropertiesChanged") {
            Ok(signals) => signals,
            Err(_) => {
                thread::sleep(WATCHER_RETRY_DELAY);
                continue;
            }
        };
        while let Some(message) = signals.next() {
            if sender
                .send(SensorEvent::PropertiesChanged(message))
                .is_err()
            {
                return;
            }
        }
        thread::sleep(WATCHER_RETRY_DELAY);
    });
}
