// DEPS: zbus = "5"
// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2023-2025 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Port of `components/hapticsplugin/vibrationmanager.cpp`.
//!
//! QML singleton (`HapticsPlugin.VibrationManager`) that triggers haptic feedback
//! through feedbackd (`org.sigxcpu.Feedback`) and tracks the current feedbackd
//! profile ("full", "quiet" or "silent", empty if not known yet).

use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::Value;

/// `FEEDBACKD_SERVICE`
pub const FEEDBACKD_SERVICE: &str = "org.sigxcpu.Feedback";
/// `FEEDBACKD_PATH`
pub const FEEDBACKD_PATH: &str = "/org/sigxcpu/Feedback";
/// `FEEDBACKD_INTERFACE`
pub const FEEDBACKD_INTERFACE: &str = "org.sigxcpu.Feedback";

/// `org.freedesktop.DBus.Properties`
/// (generated `OrgFreedesktopDBusPropertiesInterface`).
const DBUS_PROPERTIES_INTERFACE: &str = "org.freedesktop.DBus.Properties";
/// `org.sigxcpu.Feedback.Haptic`
/// (generated `OrgSigxcpuFeedbackHapticInterface`).
const FEEDBACKD_HAPTIC_INTERFACE: &str = "org.sigxcpu.Feedback.Haptic";

/// Application id sent to feedbackd.
const APP_ID: &str = "org.kde.plasmashell";

/// `plasmamobilerc`
const CONFIG_FILE: &str = "plasmamobilerc";
/// `Haptics` config group.
const HAPTICS_CONFIG_GROUP: &str = "Haptics";
/// `amplitude` config key.
const AMPLITUDE_CONFIG_KEY: &str = "amplitude";

/// Delay used while feedbackd is not (yet) reachable on the bus.
const WATCHER_RETRY_DELAY: Duration = Duration::from_millis(500);

/// Port of `VibrationEvent` (`components/hapticsplugin/vibrationevent.h`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VibrationEvent {
    pub amplitude: f64,
    pub duration: u32,
}

impl VibrationEvent {
    /// Wire representation of the `(du)` structure used by
    /// `org.sigxcpu.Feedback.Haptic.Vibrate` (`a(du)` for the pattern).
    pub fn to_dbus(self) -> (f64, u32) {
        (self.amplitude, self.duration)
    }
}

/// Port of `VibrationEventList` (`QList<VibrationEvent>`).
pub type VibrationEventList = Vec<VibrationEvent>;

/// Notifications coming from the feedbackd D-Bus watchers.
///
/// NOTE(port): the original connects `QDBusServiceWatcher::serviceRegistered` and
/// `OrgFreedesktopDBusPropertiesInterface::PropertiesChanged` directly to slots. The
/// Rust port runs the blocking D-Bus signal iterators on their own threads and
/// forwards the events to the manager through this channel.
enum FeedbackEvent {
    /// `QDBusServiceWatcher::serviceRegistered` for `FEEDBACKD_SERVICE`.
    ServiceRegistered,
    /// `org.freedesktop.DBus.Properties.PropertiesChanged`.
    PropertiesChanged(zbus::Message),
}

/// Port of `VibrationManager`.
pub struct VibrationManager {
    connection: Option<Connection>,
    properties_interface: Option<Proxy<'static>>,
    interface: Option<Proxy<'static>>,

    connected_to_feedbackd: bool,
    profile_fetched: bool,
    profile: String,

    amplitude: f64,

    events: Option<Receiver<FeedbackEvent>>,
    profile_changed_handlers: Vec<Box<dyn FnMut() + Send>>,
}

impl VibrationManager {
    /// Port of `VibrationManager::VibrationManager(QObject *parent)`.
    pub fn new() -> Self {
        let mut manager = Self {
            connection: None,
            properties_interface: None,
            interface: None,
            connected_to_feedbackd: false,
            profile_fetched: false,
            profile: String::new(),
            amplitude: 1.0,
            events: None,
            profile_changed_handlers: Vec::new(),
        };

        manager.load_device_tuning();
        manager
    }

    /// Process-wide instance, mirroring the `QML_SINGLETON` registration of the
    /// original (`HapticsPlugin.VibrationManager`).
    pub fn instance() -> &'static Mutex<VibrationManager> {
        static INSTANCE: OnceLock<Mutex<VibrationManager>> = OnceLock::new();
        INSTANCE.get_or_init(|| Mutex::new(VibrationManager::new()))
    }

    /// Port of the `profile` `Q_PROPERTY` getter.
    pub fn profile(&mut self) -> String {
        self.connect_to_feedbackd();
        self.process_pending_events();
        self.profile.clone()
    }

    /// Registers a handler corresponding to the original `profileChanged` signal.
    pub fn on_profile_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.profile_changed_handlers.push(Box::new(handler));
    }

    /// Port of `VibrationManager::vibrate(int durationMs)` (`Q_INVOKABLE QCoro::QmlTask`).
    ///
    /// NOTE(port): the original returns a `QCoro::QmlTask` that completes
    /// asynchronously; the Rust port performs the same steps synchronously and
    /// returns once the `Vibrate` call has been answered.
    pub fn vibrate(&mut self, duration_ms: i32) {
        self.vibrate_task(duration_ms);
    }

    /// Port of `VibrationManager::vibrateTask(int durationMs)`.
    pub fn vibrate_task(&mut self, duration_ms: i32) {
        // Only create interface when needed.
        if self.interface.is_none() {
            if let Some(connection) = self.session_bus() {
                match Proxy::new_owned(
                    connection,
                    FEEDBACKD_SERVICE,
                    FEEDBACKD_PATH,
                    FEEDBACKD_HAPTIC_INTERFACE,
                ) {
                    Ok(interface) => self.interface = Some(interface),
                    Err(err) => eprintln!("Failed to create feedbackd haptic interface: {err}"),
                }
            }
        }

        // On first use, wait for the profile so that we don't vibrate when the device is silenced
        if !self.connected_to_feedbackd {
            self.connect_to_feedbackd();
        }
        if !self.profile_fetched {
            self.fetch_profile();
        }

        self.process_pending_events();

        // Respect the feedbackd profile (ex. set by the alert slider)
        if self.profile == "silent" {
            return;
        }

        let Some(interface) = self.interface.clone() else {
            eprintln!("feedbackd vibration failed");
            return;
        };

        let event = VibrationEvent {
            amplitude: self.amplitude,
            duration: std::cmp::max(1, duration_ms) as u32,
        };
        let pattern: VibrationEventList = vec![event];
        let dbus_pattern: Vec<(f64, u32)> = pattern.iter().map(|event| event.to_dbus()).collect();

        let reply: zbus::Result<bool> = interface.call("Vibrate", &(APP_ID, dbus_pattern));

        match reply {
            Ok(true) => {}
            Ok(false) => eprintln!("feedbackd vibration failed"),
            Err(_) => eprintln!("feedbackd vibration failed"),
        }
    }

    /// Dispatches the notifications received from the feedbackd watchers.
    ///
    /// NOTE(port): the original slots are invoked by the Qt event loop; the Rust port
    /// queues them and dispatches them whenever the manager is used.
    pub fn process_pending_events(&mut self) {
        let Some(receiver) = self.events.take() else {
            return;
        };

        loop {
            match receiver.try_recv() {
                Ok(FeedbackEvent::ServiceRegistered) => self.fetch_profile(),
                Ok(FeedbackEvent::PropertiesChanged(message)) => {
                    match message
                        .body()
                        .deserialize::<(String, HashMap<String, Value<'_>>, Vec<String>)>()
                    {
                        Ok((interface, mut changed, invalidated)) => {
                            self.on_feedback_properties_changed(
                                &interface,
                                &mut changed,
                                &invalidated,
                            );
                        }
                        Err(err) => {
                            eprintln!("Failed to parse feedbackd properties change: {err}")
                        }
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => break,
            }
        }

        self.events = Some(receiver);
    }

    /// Port of `VibrationManager::loadDeviceTuning()`.
    fn load_device_tuning(&mut self) {
        // Written by envmanager from the device preset into ~/.config/plasma-mobile/plasmamobilerc
        let amplitude = read_config_entry(CONFIG_FILE, HAPTICS_CONFIG_GROUP, AMPLITUDE_CONFIG_KEY)
            .and_then(|value| value.trim().parse::<f64>().ok())
            .unwrap_or(1.0);

        self.amplitude = amplitude.clamp(0.0, 1.0);
    }

    /// Port of `VibrationManager::connectToFeedbackd()`.
    fn connect_to_feedbackd(&mut self) {
        if self.connected_to_feedbackd {
            return;
        }
        self.connected_to_feedbackd = true;

        let Some(connection) = self.session_bus() else {
            return;
        };

        match Proxy::new_owned(
            connection.clone(),
            FEEDBACKD_SERVICE,
            FEEDBACKD_PATH,
            DBUS_PROPERTIES_INTERFACE,
        ) {
            Ok(interface) => self.properties_interface = Some(interface),
            Err(err) => eprintln!("Failed to create feedbackd properties interface: {err}"),
        }

        let (sender, receiver) = mpsc::channel();
        self.events = Some(receiver);
        spawn_properties_watcher(connection.clone(), sender.clone());
        spawn_service_watcher(connection, sender);

        self.fetch_profile();
    }

    /// Port of `VibrationManager::fetchProfile()`.
    fn fetch_profile(&mut self) {
        let Some(interface) = self.properties_interface.clone() else {
            self.profile_fetched = true;
            return;
        };

        let reply = interface.call_method("Get", &(FEEDBACKD_INTERFACE, "Profile"));

        self.profile_fetched = true;
        match reply {
            Ok(message) => match message.body().deserialize::<Value<'_>>() {
                Ok(value) => {
                    let profile = value.downcast::<String>().unwrap_or_default();
                    self.set_profile(profile);
                }
                Err(err) => eprintln!("Failed to fetch feedbackd profile: {err}"),
            },
            Err(err) => eprintln!("Failed to fetch feedbackd profile: {err}"),
        }
    }

    /// Port of `VibrationManager::onFeedbackPropertiesChanged(...)`.
    fn on_feedback_properties_changed(
        &mut self,
        interface: &str,
        changed: &mut HashMap<String, Value<'_>>,
        invalidated: &[String],
    ) {
        let _ = invalidated; // Q_UNUSED(invalidated)
        if interface != FEEDBACKD_INTERFACE {
            return;
        }

        if let Some(value) = changed.remove("Profile") {
            let profile = value.downcast::<String>().unwrap_or_default();
            self.set_profile(profile);
        }
    }

    /// Port of `VibrationManager::setProfile(const QString &profile)`.
    fn set_profile(&mut self, profile: String) {
        if self.profile == profile {
            return;
        }
        self.profile = profile;

        for handler in &mut self.profile_changed_handlers {
            handler();
        }
    }

    /// `QDBusConnection::sessionBus()`: the shared session bus connection.
    fn session_bus(&mut self) -> Option<Connection> {
        if self.connection.is_none() {
            match Connection::session() {
                Ok(connection) => self.connection = Some(connection),
                Err(err) => {
                    eprintln!("Failed to connect to the session bus: {err}");
                    return None;
                }
            }
        }

        self.connection.clone()
    }
}

impl Default for VibrationManager {
    fn default() -> Self {
        Self::new()
    }
}

/// Watches `org.freedesktop.DBus.Properties.PropertiesChanged` on the feedbackd object.
fn spawn_properties_watcher(connection: Connection, sender: Sender<FeedbackEvent>) {
    thread::spawn(move || loop {
        let interface = match Proxy::new_owned(
            connection.clone(),
            FEEDBACKD_SERVICE,
            FEEDBACKD_PATH,
            DBUS_PROPERTIES_INTERFACE,
        ) {
            Ok(interface) => interface,
            Err(_) => {
                thread::sleep(WATCHER_RETRY_DELAY);
                continue;
            }
        };

        let mut signals = match interface.receive_signal("PropertiesChanged") {
            Ok(signals) => signals,
            Err(_) => {
                thread::sleep(WATCHER_RETRY_DELAY);
                continue;
            }
        };

        while let Some(message) = signals.next() {
            if sender
                .send(FeedbackEvent::PropertiesChanged(message))
                .is_err()
            {
                return;
            }
        }

        // The signal stream ended (the service went away); watch again.
        thread::sleep(WATCHER_RETRY_DELAY);
    });
}

/// Port of `QDBusServiceWatcher(FEEDBACKD_SERVICE, bus, WatchForRegistration)`.
fn spawn_service_watcher(connection: Connection, sender: Sender<FeedbackEvent>) {
    thread::spawn(move || loop {
        let interface = match Proxy::new_owned(
            connection.clone(),
            FEEDBACKD_SERVICE,
            FEEDBACKD_PATH,
            DBUS_PROPERTIES_INTERFACE,
        ) {
            Ok(interface) => interface,
            Err(_) => {
                thread::sleep(WATCHER_RETRY_DELAY);
                continue;
            }
        };

        let mut owners = match interface.receive_owner_changed() {
            Ok(owners) => owners,
            Err(_) => {
                thread::sleep(WATCHER_RETRY_DELAY);
                continue;
            }
        };

        while let Some(owner) = owners.next() {
            if owner.is_some() && sender.send(FeedbackEvent::ServiceRegistered).is_err() {
                return;
            }
        }

        thread::sleep(WATCHER_RETRY_DELAY);
    });
}

/// Reads `key` from `group` in the first `plasmamobilerc` found in the config search path.
///
/// NOTE(port): `KSharedConfig::openConfig("plasmamobilerc")` merges every file found in
/// the XDG config search path; the Rust port reads the same files in the same order and
/// returns the first value found, which is the value KConfig would report.
fn read_config_entry(file_name: &str, group: &str, key: &str) -> Option<String> {
    for path in config_file_paths(file_name) {
        let Ok(contents) = fs::read_to_string(&path) else {
            continue;
        };

        if let Some(value) = parse_config_entry(&contents, group, key) {
            return Some(value);
        }
    }

    None
}

/// Parses a KConfig file and returns the `group`/`key` entry if present.
fn parse_config_entry(contents: &str, group: &str, key: &str) -> Option<String> {
    let mut current_group = String::new();

    for line in contents.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        if let Some(rest) = line.strip_prefix('[') {
            if let Some(end) = rest.find(']') {
                current_group = rest[..end].to_string();
            }
            continue;
        }

        if current_group != group {
            continue;
        }

        if let Some((entry_key, entry_value)) = line.split_once('=') {
            if entry_key.trim() == key {
                return Some(entry_value.trim().to_string());
            }
        }
    }

    None
}

/// Config files searched by `KSharedConfig::openConfig("plasmamobilerc")`.
fn config_file_paths(file_name: &str) -> Vec<PathBuf> {
    let mut directories: Vec<PathBuf> = Vec::new();

    match env::var_os("XDG_CONFIG_HOME").map(PathBuf::from) {
        Some(path) if path.is_absolute() => directories.push(path),
        _ => {
            if let Some(home) = env::var_os("HOME") {
                directories.push(PathBuf::from(home).join(".config"));
            }
        }
    }

    match env::var_os("XDG_CONFIG_DIRS") {
        Some(paths) => {
            for path in env::split_paths(&paths) {
                if path.is_absolute() {
                    directories.push(path);
                }
            }
        }
        None => directories.push(PathBuf::from("/etc/xdg")),
    }

    // In bin/startplasmamobile, `~/.config/plasma-mobile` is added to XDG_CONFIG_DIRS
    if let Some(home) = env::var_os("HOME") {
        directories.push(PathBuf::from(home).join(".config").join("plasma-mobile"));
    }

    directories
        .into_iter()
        .map(|directory| directory.join(file_name))
        .collect()
}
