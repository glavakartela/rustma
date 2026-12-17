/*
// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
 *   SPDX-FileCopyrightText: 2025 Florian RICHER <florian.richer@protonmail.com>
 *
 *   SPDX-License-Identifier: GPL-2.0-or-later
 */

//! D-Bus service for managing the Waydroid container.
//!
//! The original QObject/QCoro implementation is represented here using a zbus
//! interface and owned Rust state. Waydroid child processes are invoked with
//! `std::process::Command`; no Qt or QML runtime is used.

use std::collections::BTreeMap;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use zbus::blocking::Connection;
use zbus::zvariant::OwnedObjectPath;

use crate::components_waydroidintegrationplugin_kauth_waydroidhelper::{
    HelperArgs, HelperValue, ProgressValue, WaydroidHelper, WAYDROID_COMMAND,
};
use crate::components_waydroidintegrationplugin_waydroidapplicationdbusobject::{
    session_bus, Ptr, WaydroidApplicationDBusObject,
};

const OBJECT_PATH: &str = "/Waydroid";
const INTERFACE: &str = "org.kde.plasmashell.Waydroid";
const MULTI_WINDOWS_PROP_KEY: &str = "persist.waydroid.multi_windows";
const SUSPEND_PROP_KEY: &str = "persist.waydroid.suspend";
const UEVENT_PROP_KEY: &str = "persist.waydroid.uevent";

/// Installation status values exported over D-Bus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Status {
    NotSupported = 0,
    NotInitialized = 1,
    Initializing = 2,
    Initialized = 3,
    Resetting = 4,
}

/// Waydroid session state values exported over D-Bus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum SessionStatus {
    SessionStopped = 0,
    SessionStarting = 1,
    SessionRunning = 2,
    SessionStopping = 3,
}

/// Android system variants supported by Waydroid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum SystemType {
    Vanilla = 0,
    Foss = 1,
    Gapps = 2,
    UnknownSystemType = 3,
}

/// Android ROM variants supported by Waydroid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum RomType {
    Lineage = 0,
    Bliss = 1,
}

struct State {
    status: Status,
    session_status: SessionStatus,
    system_type: SystemType,
    ip_address: String,
    android_id: String,
    multi_windows: bool,
    suspend: bool,
    uevent: bool,
    applications: Vec<Ptr>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            status: Status::NotInitialized,
            session_status: SessionStatus::SessionStopped,
            system_type: SystemType::UnknownSystemType,
            ip_address: String::new(),
            android_id: String::new(),
            multi_windows: false,
            suspend: false,
            uevent: false,
            applications: Vec::new(),
        }
    }
}

type SharedState = Arc<Mutex<State>>;

/// This interface provides session management and property configuration for
/// Waydroid. Register it with [`WaydroidDBusObject::register_object`] before
/// making D-Bus calls.
pub struct WaydroidDBusObject {
    dbus_initialized: bool,
    connection: Option<Connection>,
    state: SharedState,
}

impl WaydroidDBusObject {
    pub fn new() -> Self {
        Self {
            dbus_initialized: false,
            connection: None,
            state: Arc::new(Mutex::new(State::default())),
        }
    }

    /// Register `org.kde.plasmashell.Waydroid` at `/Waydroid` on the session
    /// bus, then inspect the available Waydroid installation.
    pub fn register_object(&mut self) {
        if self.dbus_initialized {
            return;
        }

        let connection = match session_bus() {
            Ok(connection) => connection,
            Err(error) => {
                eprintln!("Failed to connect to the session bus: {error}");
                return;
            }
        };

        let interface = WaydroidDBusInterface {
            connection: connection.clone(),
            state: Arc::clone(&self.state),
        };
        match connection.object_server().at(OBJECT_PATH, interface) {
            Ok(_) => {
                self.connection = Some(connection.clone());
                self.dbus_initialized = true;
                refresh_supports_info(&connection, &self.state);
            }
            Err(error) => {
                eprintln!("Failed to register Waydroid D-Bus object: {error}");
            }
        };
    }

    /// Current installation state, also exposed through D-Bus.
    pub fn status(&self) -> Status {
        lock_state(&self.state).status
    }

    /// Current session state, also exposed through D-Bus.
    pub fn session_status(&self) -> SessionStatus {
        lock_state(&self.state).session_status
    }

    /// Android system variant read from `/var/lib/waydroid/waydroid.cfg`.
    pub fn system_type(&self) -> SystemType {
        lock_state(&self.state).system_type
    }

    pub fn ip_address(&self) -> String {
        lock_state(&self.state).ip_address.clone()
    }

    pub fn android_id(&self) -> String {
        lock_state(&self.state).android_id.clone()
    }

    pub fn multi_windows(&self) -> bool {
        lock_state(&self.state).multi_windows
    }

    pub fn suspend(&self) -> bool {
        lock_state(&self.state).suspend
    }

    pub fn uevent(&self) -> bool {
        lock_state(&self.state).uevent
    }

    /// Application D-Bus object paths currently advertised by the service.
    pub fn applications(&self) -> Vec<String> {
        lock_state(&self.state)
            .applications
            .iter()
            .map(|application| {
                application
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .object_path()
                    .to_owned()
            })
            .collect()
    }
}

impl Default for WaydroidDBusObject {
    fn default() -> Self {
        Self::new()
    }
}

struct WaydroidDBusInterface {
    connection: Connection,
    state: SharedState,
}

#[zbus::interface(name = "org.kde.plasmashell.Waydroid")]
impl WaydroidDBusInterface {
    #[zbus(name = "status")]
    fn status(&self) -> i32 {
        lock_state(&self.state).status as i32
    }

    #[zbus(name = "sessionStatus")]
    fn session_status(&self) -> i32 {
        lock_state(&self.state).session_status as i32
    }

    #[zbus(name = "systemType")]
    fn system_type(&self) -> i32 {
        lock_state(&self.state).system_type as i32
    }

    #[zbus(name = "ipAddress")]
    fn ip_address(&self) -> String {
        lock_state(&self.state).ip_address.clone()
    }

    #[zbus(name = "androidId")]
    fn android_id(&self) -> String {
        lock_state(&self.state).android_id.clone()
    }

    #[zbus(name = "multiWindows")]
    fn multi_windows(&self) -> bool {
        lock_state(&self.state).multi_windows
    }

    #[zbus(name = "setMultiWindows")]
    fn set_multi_windows(&mut self, value: bool) {
        let old = lock_state(&self.state).multi_windows;
        if old == value {
            return;
        }
        if write_prop_value(MULTI_WINDOWS_PROP_KEY, value) {
            lock_state(&self.state).multi_windows = value;
            emit_signal(&self.connection, "multiWindowsChanged", &());
        }
    }

    #[zbus(name = "suspend")]
    fn suspend(&self) -> bool {
        lock_state(&self.state).suspend
    }

    #[zbus(name = "setSuspend")]
    fn set_suspend(&mut self, value: bool) {
        let old = lock_state(&self.state).suspend;
        if old == value {
            return;
        }
        if write_prop_value(SUSPEND_PROP_KEY, value) {
            lock_state(&self.state).suspend = value;
            emit_signal(&self.connection, "suspendChanged", &());
        }
    }

    #[zbus(name = "uevent")]
    fn uevent(&self) -> bool {
        lock_state(&self.state).uevent
    }

    #[zbus(name = "setUevent")]
    fn set_uevent(&mut self, value: bool) {
        let old = lock_state(&self.state).uevent;
        if old == value {
            return;
        }
        if write_prop_value(UEVENT_PROP_KEY, value) {
            lock_state(&self.state).uevent = value;
            emit_signal(&self.connection, "ueventChanged", &());
        }
    }

    #[zbus(name = "applications")]
    fn applications(&self) -> Vec<OwnedObjectPath> {
        lock_state(&self.state)
            .applications
            .iter()
            .filter_map(|application| {
                let path = application
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .object_path()
                    .to_owned();
                OwnedObjectPath::try_from(path).ok()
            })
            .collect()
    }

    #[zbus(name = "initialize")]
    fn initialize(&mut self, system_type: i32, rom_type: i32, forced: bool) {
        if lock_state(&self.state).status == Status::Initializing {
            return;
        }

        set_status(&self.connection, &self.state, Status::Initializing);
        let system_type_arg = match system_type {
            0 => "VANILLA",
            1 => "FOSS",
            2 => "GAPPS",
            _ => "VANILLA",
        };
        let rom_type_arg = match rom_type {
            0 => "lineage",
            1 => "bliss",
            _ => "",
        };
        let mut args = HelperArgs::new();
        args.insert(
            "systemType".to_owned(),
            HelperValue::String(system_type_arg.to_owned()),
        );
        args.insert(
            "romType".to_owned(),
            HelperValue::String(rom_type_arg.to_owned()),
        );
        args.insert("forced".to_owned(), HelperValue::Bool(forced));

        let connection = self.connection.clone();
        let reply = WaydroidHelper::new().initialize(&args, |data| {
            let log = progress_string(&data, "log");
            let downloaded = progress_float(&data, "downloaded");
            let total = progress_float(&data, "total");
            let speed = progress_float(&data, "speed");
            eprintln!("log: {log}");
            emit_signal(
                &connection,
                "downloadStatusChanged",
                &(downloaded, total, speed),
            );
        });

        if reply.success {
            set_status(&self.connection, &self.state, Status::Initialized);
            refresh_installation_info(&self.connection, &self.state);
            refresh_session_info(&self.connection, &self.state);
        } else {
            let message = reply.error_description.unwrap_or_default();
            emit_signal(
                &self.connection,
                "errorOccurred",
                &("Failed to initialize Waydroid.".to_owned(), message),
            );
            set_status(&self.connection, &self.state, Status::NotInitialized);
        }
    }

    #[zbus(name = "startSession")]
    fn start_session(&mut self) {
        if lock_state(&self.state).session_status != SessionStatus::SessionStopped {
            return;
        }

        set_session_status(
            &self.connection,
            &self.state,
            SessionStatus::SessionStarting,
        );
        let child = match Command::new(WAYDROID_COMMAND)
            .args(["session", "start"])
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
        {
            Ok(child) => child,
            Err(error) => {
                session_start_failed(&self.connection, &self.state, &error.to_string());
                return;
            }
        };

        let exit_connection = self.connection.clone();
        let exit_state = Arc::clone(&self.state);
        thread::spawn(move || match child.wait_with_output() {
            Ok(output) if output.status.success() => {}
            Ok(output) => {
                let error_string = String::from_utf8_lossy(&output.stderr).into_owned();
                session_start_failed(&exit_connection, &exit_state, &error_string);
            }
            Err(error) => {
                session_start_failed(&exit_connection, &exit_state, &error.to_string());
            }
        });

        let connection = self.connection.clone();
        let state = Arc::clone(&self.state);
        thread::spawn(move || {
            for tried in 0..=10 {
                if lock_state(&state).session_status != SessionStatus::SessionStarting {
                    return;
                }
                let output = run_waydroid(&["status"])
                    .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
                    .unwrap_or_default();
                if extract_capture(&output, "Session:", CaptureKind::Word).contains("RUNNING") {
                    set_session_status(&connection, &state, SessionStatus::SessionRunning);
                    refresh_props_info(&connection, &state);
                    refresh_applications(&connection, &state);
                    return;
                }
                if tried == 10 {
                    set_session_status(&connection, &state, SessionStatus::SessionStopped);
                    eprintln!("Failed to start the session after {tried} tries");
                } else {
                    thread::sleep(Duration::from_millis(500));
                }
            }
        });
    }

    #[zbus(name = "stopSession")]
    fn stop_session(&mut self) {
        if lock_state(&self.state).session_status != SessionStatus::SessionRunning {
            return;
        }

        set_session_status(
            &self.connection,
            &self.state,
            SessionStatus::SessionStopping,
        );
        match run_waydroid(&["session", "stop"]) {
            Ok(output) if output.status.success() => {
                set_session_status(&self.connection, &self.state, SessionStatus::SessionStopped);
                clear_applications(&self.connection, &self.state);
            }
            Ok(output) => {
                set_session_status(&self.connection, &self.state, SessionStatus::SessionRunning);
                eprintln!(
                    "Failed to stop the Waydroid session: {}",
                    String::from_utf8_lossy(&output.stderr)
                );
            }
            Err(error) => {
                set_session_status(&self.connection, &self.state, SessionStatus::SessionRunning);
                eprintln!("Failed to stop the Waydroid session: {error}");
            }
        }
    }

    #[zbus(name = "resetWaydroid")]
    fn reset_waydroid(&mut self) {
        let mut state = lock_state(&self.state);
        if state.status != Status::Initialized
            || matches!(
                state.session_status,
                SessionStatus::SessionStarting | SessionStatus::SessionStopping
            )
        {
            return;
        }
        state.status = Status::Resetting;
        drop(state);
        emit_signal(&self.connection, "statusChanged", &());

        if lock_state(&self.state).session_status == SessionStatus::SessionRunning {
            self.stop_session();
        }

        let mut args = HelperArgs::new();
        args.insert(
            "homeDir".to_owned(),
            HelperValue::String(std::env::var("HOME").unwrap_or_default()),
        );
        let reply = WaydroidHelper::new().reset(&args);
        remove_waydroid_applications();

        if reply.success {
            set_status(&self.connection, &self.state, Status::NotInitialized);
        } else {
            emit_signal(
                &self.connection,
                "errorOccurred",
                &("Failed to reset Waydroid.".to_owned(), String::new()),
            );
            set_status(&self.connection, &self.state, Status::Initialized);
        }
    }

    #[zbus(name = "installApk")]
    fn install_apk(&mut self, apk_file: String) {
        match run_waydroid(&["app", "install", apk_file.as_str()]) {
            Ok(output) if output.status.success() => {
                emit_signal(
                    &self.connection,
                    "actionFinished",
                    &"Application has been installed",
                );
            }
            Ok(output) => {
                emit_signal(&self.connection, "actionFailed", &"Installation Failed");
                eprintln!(
                    "Error occurred during installation of {apk_file}: {}",
                    String::from_utf8_lossy(&output.stderr)
                );
            }
            Err(error) => {
                emit_signal(&self.connection, "actionFailed", &"Installation Failed");
                eprintln!("Error occurred during installation of {apk_file}: {error}");
            }
        }
    }

    #[zbus(name = "deleteApplication")]
    fn delete_application(&mut self, app_id: String) {
        match run_waydroid(&["app", "remove", app_id.as_str()]) {
            Ok(output) if output.stderr.is_empty() => {
                emit_signal(
                    &self.connection,
                    "actionFinished",
                    &"Application has been deleted",
                );
            }
            Ok(output) => {
                emit_signal(
                    &self.connection,
                    "actionFailed",
                    &"Application uninstall failed",
                );
                eprintln!(
                    "Error occurred during uninstallation of {app_id}: {}",
                    String::from_utf8_lossy(&output.stderr)
                );
            }
            Err(error) => {
                emit_signal(
                    &self.connection,
                    "actionFailed",
                    &"Application uninstall failed",
                );
                eprintln!("Error occurred during uninstallation of {app_id}: {error}");
            }
        }
    }

    #[zbus(name = "refreshSessionInfo")]
    fn refresh_session_info(&mut self) {
        refresh_session_info(&self.connection, &self.state);
    }

    #[zbus(name = "refreshAndroidId")]
    fn refresh_android_id(&mut self) {
        if lock_state(&self.state).status != Status::Initialized {
            return;
        }
        let reply = WaydroidHelper::new().getandroidid(&HelperArgs::new());
        if reply.success {
            let android_id = reply.data.get("android_id").cloned().unwrap_or_default();
            lock_state(&self.state).android_id = android_id.clone();
            if android_id.is_empty() {
                emit_signal(&self.connection, "actionFailed", &"Android ID not found");
            }
        } else {
            lock_state(&self.state).android_id.clear();
            eprintln!("KAuth returned an error code while fetching Android ID");
        }
        emit_signal(&self.connection, "androidIdChanged", &());
    }

    #[zbus(name = "refreshApplications")]
    fn refresh_applications(&mut self) {
        refresh_applications(&self.connection, &self.state);
    }
}

fn lock_state(state: &SharedState) -> std::sync::MutexGuard<'_, State> {
    state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn emit_signal<B>(connection: &Connection, member: &str, body: &B)
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
{
    if let Err(error) = connection.emit_signal(None::<&str>, OBJECT_PATH, INTERFACE, member, body) {
        eprintln!("Failed to emit {INTERFACE}.{member}: {error}");
    }
}

fn set_status(connection: &Connection, state: &SharedState, status: Status) {
    lock_state(state).status = status;
    emit_signal(connection, "statusChanged", &());
}

fn set_session_status(connection: &Connection, state: &SharedState, session_status: SessionStatus) {
    lock_state(state).session_status = session_status;
    emit_signal(connection, "sessionStatusChanged", &());
}

fn session_start_failed(connection: &Connection, state: &SharedState, error: &str) {
    set_session_status(connection, state, SessionStatus::SessionStopped);
    emit_signal(
        connection,
        "errorOccurred",
        &(
            "Failed to start the Waydroid session.".to_owned(),
            error.to_owned(),
        ),
    );
    eprintln!("Failed to start the Waydroid session: {error}");
}

fn run_waydroid(arguments: &[&str]) -> std::io::Result<Output> {
    Command::new(WAYDROID_COMMAND).args(arguments).output()
}

fn refresh_supports_info(connection: &Connection, state: &SharedState) {
    match run_waydroid(&["-h"]) {
        Ok(output) if output.status.success() => {
            let status = run_waydroid(&["status"])
                .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
                .unwrap_or_default();
            if status.to_ascii_lowercase().contains("is not initialized") {
                set_status(connection, state, Status::NotInitialized);
            } else {
                set_status(connection, state, Status::Initialized);
                refresh_installation_info(connection, state);
                refresh_session_info(connection, state);
            }
        }
        _ => set_status(connection, state, Status::NotSupported),
    }
}

fn refresh_installation_info(connection: &Connection, state: &SharedState) {
    if lock_state(state).status != Status::Initialized {
        return;
    }

    let Ok(contents) = fs::read_to_string("/var/lib/waydroid/waydroid.cfg") else {
        return;
    };
    let system_match = extract_capture(&contents, "system_ota", CaptureKind::NonWhitespace);
    let system_type = if system_match.to_ascii_lowercase().contains("vanilla") {
        SystemType::Vanilla
    } else if system_match.to_ascii_lowercase().contains("gapps") {
        SystemType::Gapps
    } else if system_match.to_ascii_lowercase().contains("foss") {
        SystemType::Foss
    } else {
        SystemType::UnknownSystemType
    };
    lock_state(state).system_type = system_type;
    emit_signal(connection, "systemTypeChanged", &());
}

fn refresh_session_info(connection: &Connection, state: &SharedState) {
    if lock_state(state).status != Status::Initialized {
        return;
    }
    let output = run_waydroid(&["status"])
        .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
        .unwrap_or_default();

    let session = extract_capture(&output, "Session:", CaptureKind::Word);
    let new_session_status = if session.contains("RUNNING") {
        SessionStatus::SessionRunning
    } else {
        SessionStatus::SessionStopped
    };

    let session_changed = {
        let mut state = lock_state(state);
        if state.session_status != new_session_status {
            state.session_status = new_session_status;
            true
        } else {
            false
        }
    };
    if session_changed {
        emit_signal(connection, "sessionStatusChanged", &());
        if new_session_status == SessionStatus::SessionRunning {
            refresh_props_info(connection, state);
            refresh_applications(connection, state);
        } else {
            clear_applications(connection, state);
        }
    }

    let ip_address = extract_capture(&output, "IP address:", CaptureKind::Ipv4);
    let ip_changed = {
        let mut state = lock_state(state);
        if state.ip_address != ip_address {
            state.ip_address = ip_address;
            true
        } else {
            false
        }
    };
    if ip_changed {
        emit_signal(connection, "ipAddressChanged", &());
    }
}

fn refresh_props_info(connection: &Connection, state: &SharedState) {
    if lock_state(state).session_status != SessionStatus::SessionRunning {
        return;
    }
    for (key, default, property, signal) in [
        (MULTI_WINDOWS_PROP_KEY, false, 0, "multiWindowsChanged"),
        (SUSPEND_PROP_KEY, true, 1, "suspendChanged"),
        (UEVENT_PROP_KEY, false, 2, "ueventChanged"),
    ] {
        let value = fetch_prop_value(key, default);
        {
            let mut state = lock_state(state);
            match property {
                0 => state.multi_windows = value,
                1 => state.suspend = value,
                _ => state.uevent = value,
            }
        }
        emit_signal(connection, signal, &());
    }
}

fn fetch_prop_value(key: &str, default: bool) -> bool {
    match run_waydroid(&["prop", "get", key]) {
        Ok(output) => {
            let value = String::from_utf8_lossy(&output.stdout)
                .lines()
                .next()
                .unwrap_or_default()
                .trim()
                .to_owned();
            if value.is_empty() {
                default
            } else {
                value == "true"
            }
        }
        Err(_) => default,
    }
}

fn write_prop_value(key: &str, value: bool) -> bool {
    run_waydroid(&["prop", "set", key, if value { "true" } else { "false" }])
        .is_ok_and(|output| output.status.success())
}

fn refresh_applications(connection: &Connection, state: &SharedState) {
    if lock_state(state).session_status != SessionStatus::SessionRunning {
        clear_applications(connection, state);
        return;
    }

    let output = match run_waydroid(&["app", "list"]) {
        Ok(output) if output.status.success() => {
            String::from_utf8_lossy(&output.stdout).into_owned()
        }
        Ok(output) => {
            eprintln!(
                "Failed to fetch applications list: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        }
        Err(error) => {
            eprintln!("Failed to fetch applications list: {error}");
            return;
        }
    };
    if output.is_empty() {
        return;
    }

    let new_applications = match WaydroidApplicationDBusObject::parse_applications_from_waydroid_log(
        &mut Cursor::new(output),
    ) {
        Ok(applications) => applications,
        Err(error) => {
            eprintln!("Failed to parse Waydroid applications list: {error}");
            return;
        }
    };

    let mut existing: BTreeMap<String, usize> = {
        let state = lock_state(state);
        state
            .applications
            .iter()
            .enumerate()
            .map(|(index, application)| {
                let package = application
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .package_name();
                (package, index)
            })
            .collect()
    };
    let mut to_insert = Vec::new();
    for application in new_applications {
        let (name, package_name) = {
            let application = application
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (application.name(), application.package_name())
        };
        if name.is_empty() || package_name.is_empty() {
            continue;
        }
        if existing.remove(&package_name).is_none() {
            to_insert.push(application);
        }
    }

    let mut removals: Vec<usize> = existing.into_values().collect();
    removals.sort_unstable();
    removals.reverse();
    for index in removals {
        let application = {
            let mut state = lock_state(state);
            if index < state.applications.len() {
                state.applications.remove(index)
            } else {
                continue;
            }
        };
        let path = application
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .object_path()
            .to_owned();
        emit_application_signal(connection, "applicationRemoved", &path);
        application
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .unregister_object();
    }

    for application in to_insert {
        let path = {
            let mut application = application
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            application.register_object();
            application.object_path().to_owned()
        };
        lock_state(state)
            .applications
            .push(Arc::clone(&application));
        emit_application_signal(connection, "applicationAdded", &path);
    }
}

fn clear_applications(connection: &Connection, state: &SharedState) {
    let applications = std::mem::take(&mut lock_state(state).applications);
    for application in applications {
        let path = {
            let application = application
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            application.object_path().to_owned()
        };
        emit_application_signal(connection, "applicationRemoved", &path);
        application
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .unregister_object();
    }
}

fn emit_application_signal(connection: &Connection, member: &str, path: &str) {
    let Ok(path) = OwnedObjectPath::try_from(path.to_owned()) else {
        return;
    };
    if let Err(error) =
        connection.emit_signal(None::<&str>, OBJECT_PATH, INTERFACE, member, &(path,))
    {
        eprintln!("Failed to emit {INTERFACE}.{member}: {error}");
    }
}

fn remove_waydroid_applications() -> bool {
    let directory = desktop_file_directory();
    let Ok(entries) = fs::read_dir(&directory) else {
        return false;
    };
    let files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_file())
        .collect();
    if files.is_empty() {
        return false;
    }

    let mut all_file_removed = true;
    for path in files {
        let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if !file_name.contains(".desktop") {
            continue;
        }

        let Ok(contents) = fs::read_to_string(&path) else {
            continue;
        };
        let categories = desktop_entry_categories(&contents);
        if !categories.contains("X-WayDroid-App") {
            continue;
        }
        if let Err(error) = fs::remove_file(&path) {
            all_file_removed = false;
            eprintln!(
                "Failed to remove {}: {error}",
                desktop_entry_name(&contents)
            );
        }
    }
    all_file_removed
}

fn desktop_file_directory() -> PathBuf {
    let is_flatpak = Path::new("/.flatpak-info").exists();
    let path = if !is_flatpak {
        if let Some(xdg_data_home) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
            PathBuf::from(xdg_data_home).join("applications")
        } else {
            let home = std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_default();
            home.join(".local/share/applications")
        }
    } else {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default();
        home.join(".local/share/applications")
    };
    let _ = fs::create_dir_all(&path);
    path
}

fn desktop_entry_categories(contents: &str) -> String {
    let mut in_desktop_entry = false;
    for line in contents.lines() {
        let line = line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            in_desktop_entry = line == "[Desktop Entry]";
        } else if in_desktop_entry {
            if let Some(value) = line.strip_prefix("Categories=") {
                return value.to_owned();
            }
        }
    }
    String::new()
}

fn desktop_entry_name(contents: &str) -> String {
    let mut in_desktop_entry = false;
    for line in contents.lines() {
        let line = line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            in_desktop_entry = line == "[Desktop Entry]";
        } else if in_desktop_entry {
            if let Some(value) = line.strip_prefix("Name=") {
                return value.to_owned();
            }
        }
    }
    String::new()
}

#[derive(Clone, Copy)]
enum CaptureKind {
    Word,
    Ipv4,
    NonWhitespace,
}

fn extract_capture(text: &str, label: &str, kind: CaptureKind) -> String {
    for line in text.lines() {
        let Some((_, value)) = line.split_once(label) else {
            continue;
        };
        let value = value.trim_start();
        let end = match kind {
            CaptureKind::Word => value
                .char_indices()
                .find_map(|(index, character)| {
                    (!character.is_ascii_alphanumeric() && character != '_').then_some(index)
                })
                .unwrap_or(value.len()),
            CaptureKind::Ipv4 => {
                let candidate_end = value
                    .char_indices()
                    .find_map(|(index, character)| {
                        (!character.is_ascii_digit() && character != '.').then_some(index)
                    })
                    .unwrap_or(value.len());
                let candidate = &value[..candidate_end];
                if valid_ipv4(candidate) {
                    candidate_end
                } else {
                    0
                }
            }
            CaptureKind::NonWhitespace => value
                .char_indices()
                .find_map(|(index, character)| character.is_whitespace().then_some(index))
                .unwrap_or(value.len()),
        };
        return value[..end].to_owned();
    }
    String::new()
}

fn valid_ipv4(value: &str) -> bool {
    let octets: Vec<_> = value.split('.').collect();
    octets.len() == 4
        && octets.iter().all(|octet| {
            !octet.is_empty() && octet.chars().all(|character| character.is_ascii_digit())
        })
}

fn progress_string(data: &BTreeMap<String, ProgressValue>, key: &str) -> String {
    match data.get(key) {
        Some(ProgressValue::String(value)) => value.clone(),
        _ => String::new(),
    }
}

fn progress_float(data: &BTreeMap<String, ProgressValue>, key: &str) -> f64 {
    match data.get(key) {
        Some(ProgressValue::Float(value)) => f64::from(*value),
        _ => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_session_and_ipv4_fields() {
        let output = "Session: RUNNING\nIP address: 192.168.240.112\n";
        assert_eq!(
            extract_capture(output, "Session:", CaptureKind::Word),
            "RUNNING"
        );
        assert_eq!(
            extract_capture(output, "IP address:", CaptureKind::Ipv4),
            "192.168.240.112"
        );
    }

    #[test]
    fn parses_desktop_entry_category_only_in_its_group() {
        let contents = "[Desktop Entry]\nName=Waydroid App\nCategories=Utility;X-WayDroid-App;\n";
        assert!(desktop_entry_categories(contents).contains("X-WayDroid-App"));
        assert_eq!(desktop_entry_name(contents), "Waydroid App");
    }
}
