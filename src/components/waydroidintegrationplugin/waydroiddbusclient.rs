// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2025 Florian RICHER <florian.richer@protonmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! D-Bus client for the Waydroid service exported by Plasma Shell.

use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

use zbus::blocking::{Connection, Proxy};

use crate::components_waydroidintegrationplugin_waydroidapplicationlistmodel::WaydroidApplicationListModel;

const SERVICE: &str = "org.kde.plasmashell";
const OBJECT_PATH: &str = "/Waydroid";
const INTERFACE: &str = "org.kde.plasmashell.Waydroid";
const WATCHER_RETRY_DELAY: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Status {
    NotSupported = 0,
    NotInitialized = 1,
    Initializing = 2,
    Initialized = 3,
    Resetting = 4,
}

impl Status {
    fn from_raw(value: i32) -> Self {
        match value {
            0 => Self::NotSupported,
            1 => Self::NotInitialized,
            2 => Self::Initializing,
            3 => Self::Initialized,
            4 => Self::Resetting,
            _ => Self::NotInitialized,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum SessionStatus {
    SessionStopped = 0,
    SessionStarting = 1,
    SessionRunning = 2,
    SessionStopping = 3,
}

impl SessionStatus {
    fn from_raw(value: i32) -> Self {
        match value {
            0 => Self::SessionStopped,
            1 => Self::SessionStarting,
            2 => Self::SessionRunning,
            3 => Self::SessionStopping,
            _ => Self::SessionStopped,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum SystemType {
    Vanilla = 0,
    Foss = 1,
    Gapps = 2,
    UnknownSystemType = 3,
}

impl SystemType {
    fn from_raw(value: i32) -> Self {
        match value {
            0 => Self::Vanilla,
            1 => Self::Foss,
            2 => Self::Gapps,
            _ => Self::UnknownSystemType,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum RomType {
    Lineage = 0,
    Bliss = 1,
}

impl RomType {
    fn to_raw(self) -> i32 {
        self as i32
    }
}

#[derive(Debug)]
enum ClientEvent {
    ServiceOwnerChanged(Option<String>),
    Status(Result<i32, String>),
    SessionStatus(Result<i32, String>),
    SystemType(Result<i32, String>),
    IpAddress(Result<String, String>),
    AndroidId(Result<String, String>),
    MultiWindows(Result<bool, String>),
    Suspend(Result<bool, String>),
    Uevent(Result<bool, String>),
    DownloadStatus(f64, f64, f64),
    InitializeApplications(Vec<String>),
    ApplicationAdded(String),
    ApplicationRemoved(String),
    ActionFinished(String),
    ActionFailed(String),
    ErrorOccurred(String, String),
}

type Callback<T> = Box<dyn FnMut(T) + Send + 'static>;

/// Client for Plasma Shell's Waydroid D-Bus object.
///
/// D-Bus calls and signal monitoring run on worker threads. Call
/// `process_pending_events` on the owning thread to update properties, the
/// application model, and dispatch callbacks.
pub struct WaydroidDBusClient {
    connection: Option<Connection>,
    connected: bool,
    applications_synced: bool,
    signal_watcher_started: bool,
    status: Status,
    session_status: SessionStatus,
    system_type: SystemType,
    ip_address: String,
    android_id: String,
    multi_windows: bool,
    suspend: bool,
    uevent: bool,
    application_list_model: WaydroidApplicationListModel,
    sender: Sender<ClientEvent>,
    events: Receiver<ClientEvent>,
    status_changed_handlers: Vec<Box<dyn FnMut()>>,
    download_status_changed_handlers: Vec<Callback<(f64, f64, f64)>>,
    session_status_changed_handlers: Vec<Box<dyn FnMut()>>,
    system_type_changed_handlers: Vec<Box<dyn FnMut()>>,
    ip_address_changed_handlers: Vec<Box<dyn FnMut()>>,
    android_id_changed_handlers: Vec<Box<dyn FnMut()>>,
    multi_windows_changed_handlers: Vec<Box<dyn FnMut()>>,
    suspend_changed_handlers: Vec<Box<dyn FnMut()>>,
    uevent_changed_handlers: Vec<Box<dyn FnMut()>>,
    action_finished_handlers: Vec<Callback<String>>,
    action_failed_handlers: Vec<Callback<String>>,
    error_occurred_handlers: Vec<Callback<(String, String)>>,
    clipboard_text_requested_handlers: Vec<Callback<String>>,
}

impl WaydroidDBusClient {
    pub fn new() -> Self {
        let (sender, events) = mpsc::channel();
        let mut client = Self {
            connection: None,
            connected: false,
            applications_synced: false,
            signal_watcher_started: false,
            status: Status::NotInitialized,
            session_status: SessionStatus::SessionStopped,
            system_type: SystemType::UnknownSystemType,
            ip_address: String::new(),
            android_id: String::new(),
            multi_windows: false,
            suspend: false,
            uevent: false,
            application_list_model: WaydroidApplicationListModel::new(),
            sender,
            events,
            status_changed_handlers: Vec::new(),
            download_status_changed_handlers: Vec::new(),
            session_status_changed_handlers: Vec::new(),
            system_type_changed_handlers: Vec::new(),
            ip_address_changed_handlers: Vec::new(),
            android_id_changed_handlers: Vec::new(),
            multi_windows_changed_handlers: Vec::new(),
            suspend_changed_handlers: Vec::new(),
            uevent_changed_handlers: Vec::new(),
            action_finished_handlers: Vec::new(),
            action_failed_handlers: Vec::new(),
            error_occurred_handlers: Vec::new(),
            clipboard_text_requested_handlers: Vec::new(),
        };

        match Connection::session() {
            Ok(connection) => {
                client.connection = Some(connection.clone());
                if service_registered(&connection) {
                    client.connected = true;
                    if interface_is_valid(&connection) {
                        client.connect_signals();
                    }
                }
                spawn_service_watcher(connection, client.sender.clone());
            }
            Err(error) => eprintln!("Failed to connect to the session bus: {error}"),
        }

        client
    }

    pub fn status(&self) -> Status {
        self.status
    }

    pub fn session_status(&self) -> SessionStatus {
        self.session_status
    }

    pub fn system_type(&self) -> SystemType {
        self.system_type
    }

    pub fn ip_address(&self) -> &str {
        &self.ip_address
    }

    pub fn android_id(&self) -> &str {
        &self.android_id
    }

    pub fn application_list_model(&self) -> &WaydroidApplicationListModel {
        &self.application_list_model
    }

    pub fn multi_windows(&self) -> bool {
        self.multi_windows
    }

    pub fn set_multi_windows(&mut self, value: bool) {
        self.call_method("setMultiWindows", (value,));
    }

    pub fn suspend(&self) -> bool {
        self.suspend
    }

    pub fn set_suspend(&mut self, value: bool) {
        self.call_method("setSuspend", (value,));
    }

    pub fn uevent(&self) -> bool {
        self.uevent
    }

    pub fn set_uevent(&mut self, value: bool) {
        self.call_method("setUevent", (value,));
    }

    pub fn initialize(&mut self, system_type: SystemType, rom_type: RomType, forced: bool) {
        self.call_method(
            "initialize",
            (system_type as i32, rom_type.to_raw(), forced),
        );
    }

    pub fn start_session(&mut self) {
        self.call_method("startSession", ());
    }

    pub fn stop_session(&mut self) {
        self.call_method("stopSession", ());
    }

    pub fn reset_waydroid(&mut self) {
        self.call_method("resetWaydroid", ());
    }

    pub fn install_apk(&mut self, apk_file: impl Into<String>) {
        self.call_method("installApk", (apk_file.into(),));
    }

    pub fn delete_application(&mut self, app_id: impl Into<String>) {
        self.call_method("deleteApplication", (app_id.into(),));
    }

    pub fn refresh_session_info(&mut self) {
        self.call_method("refreshSessionInfo", ());
    }

    pub fn refresh_android_id(&mut self) {
        self.call_method("refreshAndroidId", ());
    }

    pub fn refresh_applications(&mut self) {
        self.call_method("refreshApplications", ());
    }

    /// Requests that the UI integration copy text to its clipboard.
    ///
    /// The Slint application provides the platform clipboard integration via
    /// this callback; this client deliberately does not introduce a Qt or
    /// toolkit-specific clipboard runtime.
    pub fn copy_to_clipboard(&mut self, text: impl Into<String>) {
        let text = text.into();
        for handler in &mut self.clipboard_text_requested_handlers {
            handler(text.clone());
        }
    }

    pub fn on_clipboard_text_requested<F>(&mut self, handler: F)
    where
        F: FnMut(String) + Send + 'static,
    {
        self.clipboard_text_requested_handlers
            .push(Box::new(handler));
    }

    pub fn on_status_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.status_changed_handlers.push(Box::new(handler));
    }

    pub fn on_download_status_changed<F>(&mut self, mut handler: F)
    where
        F: FnMut(f64, f64, f64) + Send + 'static,
    {
        self.download_status_changed_handlers
            .push(Box::new(move |(downloaded, total, speed)| {
                handler(downloaded, total, speed)
            }));
    }

    pub fn on_session_status_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.session_status_changed_handlers.push(Box::new(handler));
    }

    pub fn on_system_type_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.system_type_changed_handlers.push(Box::new(handler));
    }

    pub fn on_ip_address_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.ip_address_changed_handlers.push(Box::new(handler));
    }

    pub fn on_android_id_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.android_id_changed_handlers.push(Box::new(handler));
    }

    pub fn on_multi_windows_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.multi_windows_changed_handlers.push(Box::new(handler));
    }

    pub fn on_suspend_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.suspend_changed_handlers.push(Box::new(handler));
    }

    pub fn on_uevent_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.uevent_changed_handlers.push(Box::new(handler));
    }

    pub fn on_action_finished<F>(&mut self, handler: F)
    where
        F: FnMut(String) + Send + 'static,
    {
        self.action_finished_handlers.push(Box::new(handler));
    }

    pub fn on_action_failed<F>(&mut self, handler: F)
    where
        F: FnMut(String) + Send + 'static,
    {
        self.action_failed_handlers.push(Box::new(handler));
    }

    pub fn on_error_occurred<F>(&mut self, mut handler: F)
    where
        F: FnMut(String, String) + Send + 'static,
    {
        self.error_occurred_handlers
            .push(Box::new(move |(title, message)| handler(title, message)));
    }

    /// Dispatches queued D-Bus results and callbacks on the caller's thread.
    pub fn process_pending_events(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            match event {
                ClientEvent::ServiceOwnerChanged(owner) => {
                    if owner.is_none() {
                        self.connected = false;
                        self.applications_synced = false;
                    } else if !self.connected {
                        self.connected = true;
                        self.applications_synced = false;
                        if self.connection.as_ref().is_some_and(interface_is_valid) {
                            self.connect_signals();
                        }
                    }
                }
                ClientEvent::Status(Ok(value)) => {
                    let value = Status::from_raw(value);
                    if self.status != value {
                        self.status = value;
                        call_noarg_handlers(&mut self.status_changed_handlers);
                    }
                }
                ClientEvent::Status(Err(error)) => log_fetch_error("status", &error),
                ClientEvent::SessionStatus(Ok(value)) => {
                    let value = SessionStatus::from_raw(value);
                    if self.session_status != value {
                        self.session_status = value;
                        call_noarg_handlers(&mut self.session_status_changed_handlers);
                    }
                }
                ClientEvent::SessionStatus(Err(error)) => log_fetch_error("sessionStatus", &error),
                ClientEvent::SystemType(Ok(value)) => {
                    let value = SystemType::from_raw(value);
                    if self.system_type != value {
                        self.system_type = value;
                        call_noarg_handlers(&mut self.system_type_changed_handlers);
                    }
                }
                ClientEvent::SystemType(Err(error)) => log_fetch_error("systemType", &error),
                ClientEvent::IpAddress(Ok(value)) => {
                    if self.ip_address != value {
                        self.ip_address = value;
                        call_noarg_handlers(&mut self.ip_address_changed_handlers);
                    }
                }
                ClientEvent::IpAddress(Err(error)) => log_fetch_error("ipAddress", &error),
                ClientEvent::AndroidId(Ok(value)) => {
                    if self.android_id != value {
                        self.android_id = value;
                        call_noarg_handlers(&mut self.android_id_changed_handlers);
                    }
                }
                ClientEvent::AndroidId(Err(error)) => log_fetch_error("androidId", &error),
                ClientEvent::MultiWindows(Ok(value)) => {
                    if self.multi_windows != value {
                        self.multi_windows = value;
                        call_noarg_handlers(&mut self.multi_windows_changed_handlers);
                    }
                }
                ClientEvent::MultiWindows(Err(error)) => log_fetch_error("multiWindows", &error),
                ClientEvent::Suspend(Ok(value)) => {
                    if self.suspend != value {
                        self.suspend = value;
                        call_noarg_handlers(&mut self.suspend_changed_handlers);
                    }
                }
                ClientEvent::Suspend(Err(error)) => log_fetch_error("suspend", &error),
                ClientEvent::Uevent(Ok(value)) => {
                    if self.uevent != value {
                        self.uevent = value;
                        call_noarg_handlers(&mut self.uevent_changed_handlers);
                    }
                }
                ClientEvent::Uevent(Err(error)) => log_fetch_error("uevent", &error),
                ClientEvent::DownloadStatus(downloaded, total, speed) => {
                    for handler in &mut self.download_status_changed_handlers {
                        handler((downloaded, total, speed));
                    }
                }
                ClientEvent::InitializeApplications(paths) => {
                    self.application_list_model.initialize_applications(paths);
                    self.applications_synced = true;
                }
                ClientEvent::ApplicationAdded(path) => {
                    if self.applications_synced {
                        self.application_list_model.add_application(path);
                    }
                }
                ClientEvent::ApplicationRemoved(path) => {
                    if self.applications_synced {
                        self.application_list_model.remove_application(&path);
                    }
                }
                ClientEvent::ActionFinished(message) => {
                    for handler in &mut self.action_finished_handlers {
                        handler(message.clone());
                    }
                }
                ClientEvent::ActionFailed(message) => {
                    for handler in &mut self.action_failed_handlers {
                        handler(message.clone());
                    }
                }
                ClientEvent::ErrorOccurred(title, message) => {
                    for handler in &mut self.error_occurred_handlers {
                        handler((title.clone(), message.clone()));
                    }
                }
            }
        }
        self.application_list_model.process_pending_events();
    }

    fn connect_signals(&mut self) {
        let Some(connection) = self.connection.clone() else {
            return;
        };

        if !self.signal_watcher_started {
            self.signal_watcher_started = true;
            spawn_signal_watcher(connection, self.sender.clone());
        }

        self.initialize_application_list_model();
        self.update_status();
        self.update_session_status();
        self.update_system_type();
        self.update_ip_address();
        self.update_android_id();
        self.update_multi_windows();
        self.update_suspend();
        self.update_uevent();
    }

    fn initialize_application_list_model(&self) {
        let Some(connection) = self.connection.clone() else {
            return;
        };
        let sender = self.sender.clone();
        thread::spawn(move || {
            let result = proxy(&connection).and_then(|proxy| {
                proxy
                    .call::<_, _, Vec<zbus::zvariant::OwnedObjectPath>>("applications", &())
                    .map_err(|error| error.to_string())
            });
            match result {
                Ok(paths) => {
                    let paths = paths.into_iter().map(|path| path.to_string()).collect();
                    let _ = sender.send(ClientEvent::InitializeApplications(paths));
                }
                Err(error) => {
                    eprintln!("WaydroidDBusClient: Failed to fetch applications: {error}")
                }
            }
        });
    }

    fn update_status(&self) {
        self.fetch("status", ClientEvent::Status);
    }

    fn update_session_status(&self) {
        self.fetch("sessionStatus", ClientEvent::SessionStatus);
    }

    fn update_system_type(&self) {
        self.fetch("systemType", ClientEvent::SystemType);
    }

    fn update_ip_address(&self) {
        self.fetch("ipAddress", ClientEvent::IpAddress);
    }

    fn update_android_id(&self) {
        self.fetch("androidId", ClientEvent::AndroidId);
    }

    fn update_multi_windows(&self) {
        self.fetch("multiWindows", ClientEvent::MultiWindows);
    }

    fn update_suspend(&self) {
        self.fetch("suspend", ClientEvent::Suspend);
    }

    fn update_uevent(&self) {
        self.fetch("uevent", ClientEvent::Uevent);
    }

    fn fetch<T, F>(&self, method: &'static str, make_event: F)
    where
        T: zbus::zvariant::Type + for<'de> serde::Deserialize<'de> + Send + 'static,
        F: FnOnce(Result<T, String>) -> ClientEvent + Send + 'static,
    {
        if !self.connected {
            return;
        }
        let Some(connection) = self.connection.clone() else {
            return;
        };
        let sender = self.sender.clone();
        thread::spawn(move || {
            let value = proxy(&connection).and_then(|proxy| {
                proxy
                    .call::<_, _, T>(method, &())
                    .map_err(|error| error.to_string())
            });
            let _ = sender.send(make_event(value));
        });
    }

    fn call_method<A>(&self, method: &'static str, args: A)
    where
        A: serde::Serialize + zbus::zvariant::Type + Send + 'static,
    {
        let Some(connection) = self.connection.clone() else {
            return;
        };
        thread::spawn(move || {
            if let Err(error) = proxy(&connection).and_then(|proxy| {
                proxy
                    .call::<_, _, ()>(method, &args)
                    .map_err(|error| error.to_string())
            }) {
                eprintln!("WaydroidDBusClient: Failed to call {method}: {error}");
            }
        });
    }
}

impl Default for WaydroidDBusClient {
    fn default() -> Self {
        Self::new()
    }
}

fn call_noarg_handlers(handlers: &mut [Box<dyn FnMut()>]) {
    for handler in handlers {
        handler();
    }
}

fn log_fetch_error(property: &str, error: &str) {
    eprintln!("WaydroidDBusClient: Failed to fetch {property}: {error}");
}

fn proxy(connection: &Connection) -> Result<Proxy<'_>, String> {
    Proxy::new(connection, SERVICE, OBJECT_PATH, INTERFACE).map_err(|error| error.to_string())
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

fn interface_is_valid(connection: &Connection) -> bool {
    proxy(connection).is_ok()
}

fn spawn_service_watcher(connection: Connection, sender: Sender<ClientEvent>) {
    thread::spawn(move || loop {
        let proxy = match Proxy::new_owned(
            connection.clone(),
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
            let Ok((name, _old_owner, new_owner)) =
                message.body().deserialize::<(String, String, String)>()
            else {
                continue;
            };
            if name == SERVICE
                && sender
                    .send(ClientEvent::ServiceOwnerChanged(
                        (!new_owner.is_empty()).then_some(new_owner),
                    ))
                    .is_err()
            {
                return;
            }
        }
        thread::sleep(WATCHER_RETRY_DELAY);
    });
}

fn spawn_signal_watcher(connection: Connection, sender: Sender<ClientEvent>) {
    thread::spawn(move || loop {
        let proxy = match Proxy::new_owned(connection.clone(), SERVICE, OBJECT_PATH, INTERFACE) {
            Ok(proxy) => proxy,
            Err(_) => {
                thread::sleep(WATCHER_RETRY_DELAY);
                continue;
            }
        };

        let mut signals = match proxy.receive_all_signals() {
            Ok(signals) => signals,
            Err(_) => {
                thread::sleep(WATCHER_RETRY_DELAY);
                continue;
            }
        };

        while let Some(message) = signals.next() {
            let member = message.header().member().map(|member| member.to_string());
            let event = match member.as_deref() {
                Some("statusChanged") => {
                    Some(ClientEvent::Status(fetch_i32(&connection, "status")))
                }
                Some("sessionStatusChanged") => Some(ClientEvent::SessionStatus(fetch_i32(
                    &connection,
                    "sessionStatus",
                ))),
                Some("systemTypeChanged") => Some(ClientEvent::SystemType(fetch_i32(
                    &connection,
                    "systemType",
                ))),
                Some("ipAddressChanged") => Some(ClientEvent::IpAddress(fetch_string(
                    &connection,
                    "ipAddress",
                ))),
                Some("androidIdChanged") => Some(ClientEvent::AndroidId(fetch_string(
                    &connection,
                    "androidId",
                ))),
                Some("multiWindowsChanged") => Some(ClientEvent::MultiWindows(fetch_bool(
                    &connection,
                    "multiWindows",
                ))),
                Some("suspendChanged") => {
                    Some(ClientEvent::Suspend(fetch_bool(&connection, "suspend")))
                }
                Some("ueventChanged") => {
                    Some(ClientEvent::Uevent(fetch_bool(&connection, "uevent")))
                }
                Some("downloadStatusChanged") => {
                    message.body().deserialize::<(f64, f64, f64)>().ok().map(
                        |(downloaded, total, speed)| {
                            ClientEvent::DownloadStatus(downloaded, total, speed)
                        },
                    )
                }
                Some("applicationAdded") => message
                    .body()
                    .deserialize::<(zbus::zvariant::OwnedObjectPath,)>()
                    .ok()
                    .map(|(path,)| ClientEvent::ApplicationAdded(path.to_string())),
                Some("applicationRemoved") => message
                    .body()
                    .deserialize::<(zbus::zvariant::OwnedObjectPath,)>()
                    .ok()
                    .map(|(path,)| ClientEvent::ApplicationRemoved(path.to_string())),
                Some("actionFinished") => message
                    .body()
                    .deserialize::<(String,)>()
                    .ok()
                    .map(|(message,)| ClientEvent::ActionFinished(message)),
                Some("actionFailed") => message
                    .body()
                    .deserialize::<(String,)>()
                    .ok()
                    .map(|(message,)| ClientEvent::ActionFailed(message)),
                Some("errorOccurred") => message
                    .body()
                    .deserialize::<(String, String)>()
                    .ok()
                    .map(|(title, message)| ClientEvent::ErrorOccurred(title, message)),
                _ => None,
            };

            if let Some(event) = event {
                if sender.send(event).is_err() {
                    return;
                }
            }
        }
        thread::sleep(WATCHER_RETRY_DELAY);
    });
}

fn fetch_i32(connection: &Connection, method: &'static str) -> Result<i32, String> {
    proxy(connection).and_then(|proxy| {
        proxy
            .call::<_, _, i32>(method, &())
            .map_err(|error| error.to_string())
    })
}

fn fetch_string(connection: &Connection, method: &'static str) -> Result<String, String> {
    proxy(connection).and_then(|proxy| {
        proxy
            .call::<_, _, String>(method, &())
            .map_err(|error| error.to_string())
    })
}

fn fetch_bool(connection: &Connection, method: &'static str) -> Result<bool, String> {
    proxy(connection).and_then(|proxy| {
        proxy
            .call::<_, _, bool>(method, &())
            .map_err(|error| error.to_string())
    })
}
