// DEPS: zbus = "5"
// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2025 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Port of `components/mobileshellstate/panelsettingsdbusclient.cpp`.
//!
//! QML element (`PanelSettingsDBusClient`) that reads the panel metrics that
//! plasmashell publishes on the session bus for one screen
//! (`/Mobile/Panels/<screen name without dashes>`).

use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;
use std::time::Duration;

use zbus::blocking::{Connection, Proxy};

/// `QStringLiteral("org.kde.plasmashell")`
const PLASMASHELL_SERVICE: &str = "org.kde.plasmashell";
/// `Q_CLASSINFO("D-Bus Interface", "org.kde.plasmashellMobilePanels")`
const PANELS_INTERFACE: &str = "org.kde.plasmashellMobilePanels";
/// `QStringLiteral("/Mobile/Panels/")`
const PANELS_PATH_PREFIX: &str = "/Mobile/Panels/";

/// Delay used while the session bus / service is not reachable.
const WATCHER_RETRY_DELAY: Duration = Duration::from_millis(500);

type VoidHandler = Box<dyn FnMut() + 'static>;

/// Notifications coming from the session bus watchers.
///
/// NOTE(port): the original connects `QDBusConnectionInterface::serviceOwnerChanged`
/// and the generated `OrgKdePlasmashellMobilePanelsInterface` signals directly to
/// slots. The Rust port runs the blocking D-Bus signal iterators on their own
/// threads and forwards the events to the client through this channel.
enum PanelEvent {
    /// `serviceOwnerChanged` with a non-empty new owner.
    ServiceRegistered,
    /// `serviceOwnerChanged` with an empty new owner.
    ServiceUnregistered,
    /// `OrgKdePlasmashellMobilePanelsInterface::statusBarHeightChanged`
    StatusBarHeightChanged,
    /// `OrgKdePlasmashellMobilePanelsInterface::statusBarLeftPaddingChanged`
    StatusBarLeftPaddingChanged,
    /// `OrgKdePlasmashellMobilePanelsInterface::statusBarRightPaddingChanged`
    StatusBarRightPaddingChanged,
    /// `OrgKdePlasmashellMobilePanelsInterface::statusBarCenterSpacingChanged`
    StatusBarCenterSpacingChanged,
    /// `OrgKdePlasmashellMobilePanelsInterface::navigationPanelHeightChanged`
    NavigationPanelHeightChanged,
    /// `OrgKdePlasmashellMobilePanelsInterface::navigationPanelLeftPaddingChanged`
    NavigationPanelLeftPaddingChanged,
    /// `OrgKdePlasmashellMobilePanelsInterface::navigationPanelRightPaddingChanged`
    NavigationPanelRightPaddingChanged,
}

/// Port of `PanelSettingsDBusClient`.
pub struct PanelSettingsDBusClient {
    connection: Option<Connection>,
    interface: Option<Proxy<'static>>,
    events: Option<Receiver<PanelEvent>>,

    screen_name: String,

    status_bar_height: f64,
    status_bar_left_padding: f64,
    status_bar_right_padding: f64,
    status_bar_center_spacing: f64,
    navigation_panel_height: f64,
    navigation_panel_left_padding: f64,
    navigation_panel_right_padding: f64,

    connected: bool,

    screen_name_changed: Vec<VoidHandler>,
    status_bar_height_changed: Vec<VoidHandler>,
    status_bar_left_padding_changed: Vec<VoidHandler>,
    status_bar_right_padding_changed: Vec<VoidHandler>,
    status_bar_center_spacing_changed: Vec<VoidHandler>,
    navigation_panel_height_changed: Vec<VoidHandler>,
    navigation_panel_left_padding_changed: Vec<VoidHandler>,
    navigation_panel_right_padding_changed: Vec<VoidHandler>,
}

impl PanelSettingsDBusClient {
    /// Port of `PanelSettingsDBusClient::PanelSettingsDBusClient(QObject *parent)`.
    pub fn new() -> Self {
        Self {
            connection: None,
            interface: None,
            events: None,
            screen_name: String::new(),
            status_bar_height: -1.0,
            status_bar_left_padding: 0.0,
            status_bar_right_padding: 0.0,
            status_bar_center_spacing: 0.0,
            navigation_panel_height: -1.0,
            navigation_panel_left_padding: 0.0,
            navigation_panel_right_padding: 0.0,
            connected: false,
            screen_name_changed: Vec::new(),
            status_bar_height_changed: Vec::new(),
            status_bar_left_padding_changed: Vec::new(),
            status_bar_right_padding_changed: Vec::new(),
            status_bar_center_spacing_changed: Vec::new(),
            navigation_panel_height_changed: Vec::new(),
            navigation_panel_left_padding_changed: Vec::new(),
            navigation_panel_right_padding_changed: Vec::new(),
        }
    }

    /// Port of `PanelSettingsDBusClient::connectToDBus()`.
    pub fn connect_to_dbus(&mut self) {
        if self.interface.is_some() {
            return;
        }

        let Some(connection) = self.session_bus() else {
            return;
        };

        // NOTE(port): `m_screenName.replace("-", "")` in the original mutates the
        // stored screen name in place (QString::replace returns a reference to the
        // modified string), so the dash-stripped name is kept here as well.
        self.screen_name = self.screen_name.replace('-', "");
        let path = format!("{PANELS_PATH_PREFIX}{}", self.screen_name);

        let interface = match Proxy::new_owned(
            connection.clone(),
            PLASMASHELL_SERVICE,
            path,
            PANELS_INTERFACE,
        ) {
            Ok(interface) => interface,
            Err(err) => {
                eprintln!("Failed to create plasmashell panels interface: {err}");
                return;
            }
        };
        self.interface = Some(interface);

        // Check if the service is already running
        if service_registered(&connection) {
            self.connected = true;
            if self.interface_valid() {
                self.connect_signals();
            }
        }

        let (sender, receiver) = mpsc::channel();
        self.events = Some(receiver);
        spawn_owner_watcher(connection, sender.clone());
        if let Some(interface) = self.interface.clone() {
            spawn_signal_watcher(interface, sender);
        }
    }

    /// Port of the `screenName` `Q_PROPERTY` getter.
    pub fn screen_name(&self) -> String {
        self.screen_name.clone()
    }

    /// Port of `PanelSettingsDBusClient::setScreenName(const QString &screenName)`.
    pub fn set_screen_name(&mut self, screen_name: impl Into<String>) {
        let screen_name = screen_name.into();
        if screen_name == self.screen_name {
            return;
        }
        self.screen_name = screen_name;
        self.emit_screen_name_changed();

        self.connect_to_dbus();
    }

    /// Port of the `statusBarHeight` `Q_PROPERTY` getter.
    pub fn status_bar_height(&self) -> f64 {
        self.status_bar_height
    }

    /// Port of the `statusBarLeftPadding` `Q_PROPERTY` getter.
    pub fn status_bar_left_padding(&self) -> f64 {
        self.status_bar_left_padding
    }

    /// Port of the `statusBarRightPadding` `Q_PROPERTY` getter.
    pub fn status_bar_right_padding(&self) -> f64 {
        self.status_bar_right_padding
    }

    /// Port of the `statusBarCenterSpacing` `Q_PROPERTY` getter.
    pub fn status_bar_center_spacing(&self) -> f64 {
        self.status_bar_center_spacing
    }

    /// Port of the `navigationPanelHeight` `Q_PROPERTY` getter.
    pub fn navigation_panel_height(&self) -> f64 {
        self.navigation_panel_height
    }

    /// Port of the `navigationPanelLeftPadding` `Q_PROPERTY` getter.
    pub fn navigation_panel_left_padding(&self) -> f64 {
        self.navigation_panel_left_padding
    }

    /// Port of the `navigationPanelRightPadding` `Q_PROPERTY` getter.
    pub fn navigation_panel_right_padding(&self) -> f64 {
        self.navigation_panel_right_padding
    }

    /// Registers a handler corresponding to the original `screenNameChanged` signal.
    pub fn on_screen_name_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.screen_name_changed.push(Box::new(handler));
    }

    /// Registers a handler corresponding to the original `statusBarHeightChanged` signal.
    pub fn on_status_bar_height_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.status_bar_height_changed.push(Box::new(handler));
    }

    /// Registers a handler corresponding to the original `statusBarLeftPaddingChanged` signal.
    pub fn on_status_bar_left_padding_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.status_bar_left_padding_changed.push(Box::new(handler));
    }

    /// Registers a handler corresponding to the original `statusBarRightPaddingChanged` signal.
    pub fn on_status_bar_right_padding_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.status_bar_right_padding_changed
            .push(Box::new(handler));
    }

    /// Registers a handler corresponding to the original `statusBarCenterSpacingChanged` signal.
    pub fn on_status_bar_center_spacing_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.status_bar_center_spacing_changed
            .push(Box::new(handler));
    }

    /// Registers a handler corresponding to the original `navigationPanelHeightChanged` signal.
    pub fn on_navigation_panel_height_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.navigation_panel_height_changed.push(Box::new(handler));
    }

    /// Registers a handler corresponding to the original `navigationPanelLeftPaddingChanged` signal.
    pub fn on_navigation_panel_left_padding_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.navigation_panel_left_padding_changed
            .push(Box::new(handler));
    }

    /// Registers a handler corresponding to the original `navigationPanelRightPaddingChanged` signal.
    pub fn on_navigation_panel_right_padding_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.navigation_panel_right_padding_changed
            .push(Box::new(handler));
    }

    /// Dispatches the notifications received from the session bus watchers.
    ///
    /// NOTE(port): the original slots are invoked by the Qt event loop; the Rust port
    /// queues them and dispatches them whenever the client is used.
    pub fn process_pending_events(&mut self) {
        let Some(receiver) = self.events.take() else {
            return;
        };

        loop {
            match receiver.try_recv() {
                Ok(PanelEvent::ServiceRegistered) => {
                    if !self.connected {
                        self.connected = true;
                        if self.interface_valid() {
                            self.connect_signals();
                        }
                    }
                }
                Ok(PanelEvent::ServiceUnregistered) => {
                    if self.connected {
                        self.connected = false;
                    }
                }
                Ok(PanelEvent::StatusBarHeightChanged) => self.update_status_bar_height(),
                Ok(PanelEvent::StatusBarLeftPaddingChanged) => {
                    self.update_status_bar_left_padding()
                }
                Ok(PanelEvent::StatusBarRightPaddingChanged) => {
                    self.update_status_bar_right_padding()
                }
                Ok(PanelEvent::StatusBarCenterSpacingChanged) => {
                    self.update_status_bar_center_spacing()
                }
                Ok(PanelEvent::NavigationPanelHeightChanged) => {
                    self.update_navigation_panel_height()
                }
                Ok(PanelEvent::NavigationPanelLeftPaddingChanged) => {
                    self.update_navigation_panel_left_padding()
                }
                Ok(PanelEvent::NavigationPanelRightPaddingChanged) => {
                    self.update_navigation_panel_right_padding()
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => break,
            }
        }

        self.events = Some(receiver);
    }

    /// Port of `PanelSettingsDBusClient::connectSignals()`.
    ///
    /// NOTE(port): the signal connections themselves are handled by the watcher
    /// thread started in `connect_to_dbus()`; this performs the initial state fetch.
    fn connect_signals(&mut self) {
        // Initial state fetch
        self.update_status_bar_height();
        self.update_status_bar_left_padding();
        self.update_status_bar_right_padding();
        self.update_status_bar_center_spacing();
        self.update_navigation_panel_height();
        self.update_navigation_panel_left_padding();
        self.update_navigation_panel_right_padding();
    }

    /// Port of `PanelSettingsDBusClient::updateStatusBarHeight()`.
    fn update_status_bar_height(&mut self) {
        let status_bar_height = self.call_panel_method("statusBarHeight");
        if status_bar_height != self.status_bar_height {
            self.status_bar_height = status_bar_height;
            self.emit_status_bar_height_changed();
        }
    }

    /// Port of `PanelSettingsDBusClient::updateStatusBarLeftPadding()`.
    fn update_status_bar_left_padding(&mut self) {
        let status_bar_left_padding = self.call_panel_method("statusBarLeftPadding");
        if status_bar_left_padding != self.status_bar_left_padding {
            self.status_bar_left_padding = status_bar_left_padding;
            self.emit_status_bar_left_padding_changed();
        }
    }

    /// Port of `PanelSettingsDBusClient::updateStatusBarRightPadding()`.
    fn update_status_bar_right_padding(&mut self) {
        let status_bar_right_padding = self.call_panel_method("statusBarRightPadding");
        if status_bar_right_padding != self.status_bar_right_padding {
            self.status_bar_right_padding = status_bar_right_padding;
            self.emit_status_bar_right_padding_changed();
        }
    }

    /// Port of `PanelSettingsDBusClient::updateStatusBarCenterSpacing()`.
    fn update_status_bar_center_spacing(&mut self) {
        let status_bar_center_spacing = self.call_panel_method("statusBarCenterSpacing");
        if status_bar_center_spacing != self.status_bar_center_spacing {
            self.status_bar_center_spacing = status_bar_center_spacing;
            self.emit_status_bar_center_spacing_changed();
        }
    }

    /// Port of `PanelSettingsDBusClient::updateNavigationPanelHeight()`.
    fn update_navigation_panel_height(&mut self) {
        let navigation_panel_height = self.call_panel_method("navigationPanelHeight");
        if navigation_panel_height != self.navigation_panel_height {
            self.navigation_panel_height = navigation_panel_height;
            self.emit_navigation_panel_height_changed();
        }
    }

    /// Port of `PanelSettingsDBusClient::updateNavigationPanelLeftPadding()`.
    fn update_navigation_panel_left_padding(&mut self) {
        let navigation_panel_left_padding = self.call_panel_method("navigationPanelLeftPadding");
        if navigation_panel_left_padding != self.navigation_panel_left_padding {
            self.navigation_panel_left_padding = navigation_panel_left_padding;
            self.emit_navigation_panel_left_padding_changed();
        }
    }

    /// Port of `PanelSettingsDBusClient::updateNavigationPanelRightPadding()`.
    fn update_navigation_panel_right_padding(&mut self) {
        let navigation_panel_right_padding = self.call_panel_method("navigationPanelRightPadding");
        if navigation_panel_right_padding != self.navigation_panel_right_padding {
            self.navigation_panel_right_padding = navigation_panel_right_padding;
            self.emit_navigation_panel_right_padding_changed();
        }
    }

    /// Calls one of the `qreal` getters of `org.kde.plasmashellMobilePanels`.
    ///
    /// NOTE(port): the original issues an asynchronous `QDBusPendingCall` and reads
    /// the reply in the `finished` handler; the Rust port performs the same call
    /// synchronously. `QDBusPendingReply::argumentAt()` yields a default-constructed
    /// `qreal` (0.0) when the call fails, which is preserved here.
    fn call_panel_method(&self, method: &str) -> f64 {
        let Some(interface) = self.interface.as_ref() else {
            return 0.0;
        };

        let reply: zbus::Result<f64> = interface.call(method, &());
        reply.unwrap_or(0.0)
    }

    /// `m_interface->isValid()`: the generated Qt interface is only valid when the
    /// remote object could be introspected.
    fn interface_valid(&self) -> bool {
        match self.interface.as_ref() {
            Some(interface) => interface.introspect().is_ok(),
            None => false,
        }
    }

    fn emit_screen_name_changed(&mut self) {
        for handler in &mut self.screen_name_changed {
            handler();
        }
    }

    fn emit_status_bar_height_changed(&mut self) {
        for handler in &mut self.status_bar_height_changed {
            handler();
        }
    }

    fn emit_status_bar_left_padding_changed(&mut self) {
        for handler in &mut self.status_bar_left_padding_changed {
            handler();
        }
    }

    fn emit_status_bar_right_padding_changed(&mut self) {
        for handler in &mut self.status_bar_right_padding_changed {
            handler();
        }
    }

    fn emit_status_bar_center_spacing_changed(&mut self) {
        for handler in &mut self.status_bar_center_spacing_changed {
            handler();
        }
    }

    fn emit_navigation_panel_height_changed(&mut self) {
        for handler in &mut self.navigation_panel_height_changed {
            handler();
        }
    }

    fn emit_navigation_panel_left_padding_changed(&mut self) {
        for handler in &mut self.navigation_panel_left_padding_changed {
            handler();
        }
    }

    fn emit_navigation_panel_right_padding_changed(&mut self) {
        for handler in &mut self.navigation_panel_right_padding_changed {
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

impl Default for PanelSettingsDBusClient {
    fn default() -> Self {
        Self::new()
    }
}

/// `QDBusConnection::sessionBus().interface()->isServiceRegistered("org.kde.plasmashell")`.
fn service_registered(connection: &Connection) -> bool {
    let reply = connection.call_method(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        Some("org.freedesktop.DBus"),
        "NameHasOwner",
        &(PLASMASHELL_SERVICE,),
    );

    match reply {
        Ok(message) => message.body().deserialize::<bool>().unwrap_or(false),
        Err(_) => false,
    }
}

/// Port of the `serviceOwnerChanged` connection in `connectToDBus()`.
fn spawn_owner_watcher(connection: Connection, sender: Sender<PanelEvent>) {
    thread::spawn(move || loop {
        let proxy = match Proxy::new_owned(
            connection.clone(),
            PLASMASHELL_SERVICE,
            "/",
            PANELS_INTERFACE,
        ) {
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
                PanelEvent::ServiceRegistered
            } else {
                PanelEvent::ServiceUnregistered
            };
            if sender.send(event).is_err() {
                return;
            }
        }

        // The signal stream ended; watch again.
        thread::sleep(WATCHER_RETRY_DELAY);
    });
}

/// Port of the `OrgKdePlasmashellMobilePanelsInterface` signal connections.
fn spawn_signal_watcher(interface: Proxy<'static>, sender: Sender<PanelEvent>) {
    thread::spawn(move || loop {
        let mut signals = match interface.receive_all_signals() {
            Ok(signals) => signals,
            Err(_) => {
                thread::sleep(WATCHER_RETRY_DELAY);
                continue;
            }
        };

        while let Some(message) = signals.next() {
            let event = match message.header().member().map(|member| member.as_str()) {
                Some("statusBarHeightChanged") => PanelEvent::StatusBarHeightChanged,
                Some("statusBarLeftPaddingChanged") => PanelEvent::StatusBarLeftPaddingChanged,
                Some("statusBarRightPaddingChanged") => PanelEvent::StatusBarRightPaddingChanged,
                Some("statusBarCenterSpacingChanged") => PanelEvent::StatusBarCenterSpacingChanged,
                Some("navigationPanelHeightChanged") => PanelEvent::NavigationPanelHeightChanged,
                Some("navigationPanelLeftPaddingChanged") => {
                    PanelEvent::NavigationPanelLeftPaddingChanged
                }
                Some("navigationPanelRightPaddingChanged") => {
                    PanelEvent::NavigationPanelRightPaddingChanged
                }
                _ => continue,
            };

            if sender.send(event).is_err() {
                return;
            }
        }

        // The signal stream ended (the service went away); watch again.
        thread::sleep(WATCHER_RETRY_DELAY);
    });
}
