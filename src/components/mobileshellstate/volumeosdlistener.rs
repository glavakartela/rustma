// DEPS: zbus = "5"
// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2025 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Port of `components/mobileshellstate/volumeosdlistener.cpp`.
//!
//! Listens for Plasma's `osdProgress` signal and forwards audio-volume OSD
//! updates through callbacks.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use zbus::blocking::{Connection, Proxy};

const SERVICE: &str = "org.kde.plasmashell";
const OBJECT_PATH: &str = "/org/kde/osdService";
const INTERFACE: &str = "org.kde.osdService";
const SIGNAL: &str = "osdProgress";
const WATCHER_RETRY_DELAY: Duration = Duration::from_millis(500);

enum ListenerEvent {
    ServiceRegistered,
    OsdProgress {
        icon: String,
        volume: i32,
        max_volume: i32,
    },
}

/// Rust-side listener for Plasma's volume OSD notifications.
pub struct VolumeOSDListener {
    connection: Option<Connection>,
    sender: Sender<ListenerEvent>,
    events: Option<Receiver<ListenerEvent>>,
    show_osd_handlers: Vec<Box<dyn FnMut(String, i32, i32)>>,
    signal_generation: Arc<AtomicUsize>,
}

impl VolumeOSDListener {
    /// Creates the listener and starts watching the session bus.
    pub fn new() -> Self {
        let (sender, receiver) = mpsc::channel();
        let mut listener = Self {
            connection: None,
            sender,
            events: Some(receiver),
            show_osd_handlers: Vec::new(),
            signal_generation: Arc::new(AtomicUsize::new(0)),
        };

        match Connection::session() {
            Ok(connection) => {
                listener.connection = Some(connection.clone());
                spawn_service_watcher(connection, listener.sender.clone());
                listener.connect_dbus();
            }
            Err(err) => eprintln!("Failed to connect to the session bus: {err}"),
        }

        listener
    }

    /// Registers a callback corresponding to the original `showOSD` signal.
    pub fn on_show_osd<F>(&mut self, handler: F)
    where
        F: FnMut(String, i32, i32) + 'static,
    {
        self.show_osd_handlers.push(Box::new(handler));
    }

    /// Dispatches queued D-Bus events to registered callbacks.
    ///
    /// The original Qt slot runs on the Qt event loop. This port queues events
    /// from the blocking D-Bus signal stream for dispatch by the caller.
    pub fn process_pending_events(&mut self) {
        let Some(receiver) = self.events.take() else {
            return;
        };

        loop {
            match receiver.try_recv() {
                Ok(ListenerEvent::ServiceRegistered) => self.connect_dbus(),
                Ok(ListenerEvent::OsdProgress {
                    icon,
                    volume,
                    max_volume,
                }) => {
                    if is_volume_icon(&icon) {
                        for handler in &mut self.show_osd_handlers {
                            handler(icon.clone(), volume, max_volume);
                        }
                    }
                }
                Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
            }
        }

        self.events = Some(receiver);
    }

    /// Port of `VolumeOSDListener::connectDBus()`.
    fn connect_dbus(&mut self) {
        if let Some(connection) = self.connection.clone() {
            let generation = self.signal_generation.fetch_add(1, Ordering::SeqCst) + 1;
            spawn_osd_signal_watcher(
                connection,
                self.sender.clone(),
                generation,
                Arc::clone(&self.signal_generation),
            );
        }
    }
}

impl Default for VolumeOSDListener {
    fn default() -> Self {
        Self::new()
    }
}

fn is_volume_icon(icon: &str) -> bool {
    matches!(
        icon,
        "audio-volume-muted" | "audio-volume-low" | "audio-volume-medium" | "audio-volume-high"
    )
}

/// Watches service-owner changes and forwards registrations to `connect_dbus`.
fn spawn_service_watcher(connection: Connection, sender: Sender<ListenerEvent>) {
    thread::spawn(move || loop {
        let proxy = match Proxy::new(&connection, SERVICE, OBJECT_PATH, INTERFACE) {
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
            if owner.is_some() && sender.send(ListenerEvent::ServiceRegistered).is_err() {
                return;
            }
        }

        thread::sleep(WATCHER_RETRY_DELAY);
    });
}

/// Watches the `osdProgress` signal, retrying after connection or stream errors.
fn spawn_osd_signal_watcher(
    connection: Connection,
    sender: Sender<ListenerEvent>,
    generation: usize,
    current_generation: Arc<AtomicUsize>,
) {
    thread::spawn(move || loop {
        if current_generation.load(Ordering::SeqCst) != generation {
            return;
        }

        let proxy = match Proxy::new(&connection, SERVICE, OBJECT_PATH, INTERFACE) {
            Ok(proxy) => proxy,
            Err(_) => {
                thread::sleep(WATCHER_RETRY_DELAY);
                continue;
            }
        };

        let mut signals = match proxy.receive_signal(SIGNAL) {
            Ok(signals) => signals,
            Err(_) => {
                thread::sleep(WATCHER_RETRY_DELAY);
                continue;
            }
        };

        while let Some(message) = signals.next() {
            if current_generation.load(Ordering::SeqCst) != generation {
                return;
            }

            match message.body().deserialize::<(String, i32, i32, String)>() {
                Ok((icon, volume, max_volume, _text)) => {
                    if sender
                        .send(ListenerEvent::OsdProgress {
                            icon,
                            volume,
                            max_volume,
                        })
                        .is_err()
                    {
                        return;
                    }
                }
                Err(err) => eprintln!("Failed to parse volume OSD progress signal: {err}"),
            }
        }

        thread::sleep(WATCHER_RETRY_DELAY);
    });
}
