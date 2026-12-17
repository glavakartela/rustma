// DEPS: zbus = "5"
// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2023 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Port of `components/mobileshellstate/shelldbusclient.cpp`.
//!
//! QML singleton (`org.kde.plasma.private.mobileshell.state.ShellDBusClient`)
//! that mirrors the shell state published by `ShellDBusObject` on the session
//! bus (`org.kde.plasmashell`, `/Mobile`) and forwards the shell's requests.
//!
//! NOTE(port): the original uses the QtDBus generated
//! `OrgKdePlasmashellInterface` (`qt_add_dbus_interface` in
//! `components/mobileshellstate/CMakeLists.txt`) plus `QDBusPendingCallWatcher`
//! for the asynchronous property fetches. The Rust port talks to the same
//! service/path/interface through `zbus` and performs the fetches
//! synchronously, matching the pattern already used by
//! `components/hapticsplugin/vibrationmanager.rs`.

use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use zbus::blocking::{Connection, Proxy};

/// `org.kde.plasmashell` service name.
const SERVICE: &str = "org.kde.plasmashell";
/// `/Mobile` object path.
const OBJECT_PATH: &str = "/Mobile";
/// `org.kde.plasmashell` interface (generated `OrgKdePlasmashellInterface`).
const INTERFACE: &str = "org.kde.plasmashell";

/// `org.freedesktop.DBus` service name.
const DBUS_SERVICE: &str = "org.freedesktop.DBus";
/// `/org/freedesktop/DBus` object path.
const DBUS_PATH: &str = "/org/freedesktop/DBus";
/// `org.freedesktop.DBus` interface.
const DBUS_INTERFACE: &str = "org.freedesktop.DBus";

/// Delay used while the session bus / shell service is not (yet) reachable.
const WATCHER_RETRY_DELAY: Duration = Duration::from_millis(500);

type VoidHandler = Box<dyn FnMut() + Send + 'static>;
type ScreenColorHandler = Box<dyn FnMut(i32, String) + Send + 'static>;

/// Notifications coming from the shell D-Bus watchers.
///
/// NOTE(port): the original connects the `OrgKdePlasmashellInterface` signals
/// and `QDBusConnectionInterface::serviceOwnerChanged` directly to slots. The
/// Rust port runs the blocking D-Bus signal iterators on their own threads and
/// forwards the events to the client through this channel; they are dispatched
/// by [`ShellDBusClient::process_pending_events`].
enum ShellEvent {
    /// `serviceOwnerChanged` with a non-empty new owner.
    ServiceRegistered,
    /// `serviceOwnerChanged` with an empty new owner.
    ServiceUnregistered,
    PanelStateChanged,
    IsActionDrawerOpenChanged,
    IsVolumeOsdOpenChanged,
    IsNotificationPopupDrawerOpenChanged,
    DoNotDisturbChanged,
    IsTaskSwitcherVisibleChanged,
    OpenActionDrawerRequested,
    CloseActionDrawerRequested,
    AppLaunchMaximizePanelAnimationTriggered(i32, String),
    OpenHomeScreenRequested,
    ResetHomeScreenPositionRequested,
    ShowVolumeOsdRequested,
    OpenLockScreenKeypadRequested,
}

/// Port of `ShellDBusClient`.
pub struct ShellDBusClient {
    connection: Option<Connection>,
    interface: Option<Proxy<'static>>,

    panel_state: String,

    do_not_disturb: bool,
    is_action_drawer_open: bool,
    is_volume_osd_open: bool,
    is_notification_popup_drawer_open: bool,
    is_task_switcher_visible: bool,

    connected: bool,

    events: Option<Receiver<ShellEvent>>,
    sender: Sender<ShellEvent>,

    panel_state_changed: Vec<VoidHandler>,
    is_action_drawer_open_changed: Vec<VoidHandler>,
    is_volume_osd_open_changed: Vec<VoidHandler>,
    is_notification_popup_drawer_open_changed: Vec<VoidHandler>,
    do_not_disturb_changed: Vec<VoidHandler>,
    is_task_switcher_visible_changed: Vec<VoidHandler>,
    open_action_drawer_requested: Vec<VoidHandler>,
    close_action_drawer_requested: Vec<VoidHandler>,
    app_launch_maximize_panel_animation_triggered: Vec<ScreenColorHandler>,
    open_home_screen_requested: Vec<VoidHandler>,
    reset_home_screen_position_requested: Vec<VoidHandler>,
    show_volume_osd_requested: Vec<VoidHandler>,
    open_lock_screen_keypad_requested: Vec<VoidHandler>,
}

impl ShellDBusClient {
    /// Port of `ShellDBusClient::ShellDBusClient(QObject *parent)`.
    pub fn new() -> Self {
        let (sender, receiver) = mpsc::channel();

        let mut client = Self {
            connection: None,
            interface: None,
            panel_state: "default".to_string(),
            do_not_disturb: false,
            is_action_drawer_open: false,
            is_volume_osd_open: false,
            is_notification_popup_drawer_open: false,
            is_task_switcher_visible: false,
            connected: false,
            events: Some(receiver),
            sender,
            panel_state_changed: Vec::new(),
            is_action_drawer_open_changed: Vec::new(),
            is_volume_osd_open_changed: Vec::new(),
            is_notification_popup_drawer_open_changed: Vec::new(),
            do_not_disturb_changed: Vec::new(),
            is_task_switcher_visible_changed: Vec::new(),
            open_action_drawer_requested: Vec::new(),
            close_action_drawer_requested: Vec::new(),
            app_launch_maximize_panel_animation_triggered: Vec::new(),
            open_home_screen_requested: Vec::new(),
            reset_home_screen_position_requested: Vec::new(),
            show_volume_osd_requested: Vec::new(),
            open_lock_screen_keypad_requested: Vec::new(),
        };

        let Some(connection) = client.session_bus() else {
            return client;
        };

        match Proxy::new_owned(connection.clone(), SERVICE, OBJECT_PATH, INTERFACE) {
            Ok(interface) => client.interface = Some(interface),
            Err(err) => eprintln!("ShellDBusClient: Failed to create plasmashell interface: {err}"),
        }

        // Check if the service is already running
        if is_service_registered(&connection) {
            client.connected = true;
            if client.interface.is_some() {
                client.connect_signals();
            }
        }

        // NOTE(port): the original also keeps a `QDBusServiceWatcher` member but
        // reacts to `QDBusConnectionInterface::serviceOwnerChanged`; the Rust
        // port watches the owner of the shell service directly.
        spawn_service_watcher(connection.clone(), client.sender.clone());

        // NOTE(port): Qt re-connects the interface signals every time the
        // service appears. D-Bus match rules persist for the lifetime of the
        // connection, so a single subscription delivers the same signals.
        spawn_signal_watcher(connection, client.sender.clone());

        client
    }

    /// Process-wide instance, mirroring the `QML_SINGLETON` registration of the
    /// original (`org.kde.plasma.private.mobileshell.state.ShellDBusClient`).
    pub fn instance() -> &'static Mutex<ShellDBusClient> {
        static INSTANCE: OnceLock<Mutex<ShellDBusClient>> = OnceLock::new();
        INSTANCE.get_or_init(|| Mutex::new(ShellDBusClient::new()))
    }

    /// Port of `ShellDBusClient::connectSignals()`.
    ///
    /// NOTE(port): the original connects the interface signals here and then
    /// fetches the initial state; the signal subscription is established once
    /// in [`ShellDBusClient::new`], so this performs the initial state fetch.
    fn connect_signals(&mut self) {
        // Initial state fetch
        self.update_panel_state();
        self.update_is_action_drawer_open();
        self.update_is_volume_osd_open();
        self.update_is_notification_popup_drawer_open();
        self.update_do_not_disturb();
        self.update_is_task_switcher_visible();
    }

    /// Port of the `panelState` `Q_PROPERTY` getter.
    pub fn panel_state(&self) -> &str {
        &self.panel_state
    }

    /// Port of `ShellDBusClient::setPanelState(QString state)`.
    pub fn set_panel_state(&mut self, state: String) {
        let Some(interface) = self.interface.clone() else {
            return;
        };
        if let Err(err) = interface.call::<_, _, ()>("setPanelState", &(state,)) {
            eprintln!("ShellDBusClient: Failed to call setPanelState: {err}");
        }
    }

    /// Port of the `doNotDisturb` `Q_PROPERTY` getter.
    pub fn do_not_disturb(&self) -> bool {
        self.do_not_disturb
    }

    /// Port of `ShellDBusClient::setDoNotDisturb(bool value)`.
    pub fn set_do_not_disturb(&mut self, value: bool) {
        let Some(interface) = self.interface.clone() else {
            return;
        };
        if let Err(err) = interface.call::<_, _, ()>("setDoNotDisturb", &(value,)) {
            eprintln!("ShellDBusClient: Failed to call setDoNotDisturb: {err}");
        }
    }

    /// Port of the `isActionDrawerOpen` `Q_PROPERTY` getter.
    pub fn is_action_drawer_open(&self) -> bool {
        self.is_action_drawer_open
    }

    /// Port of `ShellDBusClient::setIsActionDrawerOpen(bool value)`.
    pub fn set_is_action_drawer_open(&mut self, value: bool) {
        let Some(interface) = self.interface.clone() else {
            return;
        };
        if let Err(err) = interface.call::<_, _, ()>("setIsActionDrawerOpen", &(value,)) {
            eprintln!("ShellDBusClient: Failed to call setIsActionDrawerOpen: {err}");
        }
    }

    /// Port of the `isVolumeOSDOpen` `Q_PROPERTY` getter.
    pub fn is_volume_osd_open(&self) -> bool {
        self.is_volume_osd_open
    }

    /// Port of `ShellDBusClient::setIsVolumeOSDOpen(bool value)`.
    pub fn set_is_volume_osd_open(&mut self, value: bool) {
        let Some(interface) = self.interface.clone() else {
            return;
        };
        if let Err(err) = interface.call::<_, _, ()>("setIsVolumeOSDOpen", &(value,)) {
            eprintln!("ShellDBusClient: Failed to call setIsVolumeOSDOpen: {err}");
        }
    }

    /// Port of the `isNotificationPopupDrawerOpen` `Q_PROPERTY` getter.
    pub fn is_notification_popup_drawer_open(&self) -> bool {
        self.is_notification_popup_drawer_open
    }

    /// Port of `ShellDBusClient::setIsNotificationPopupDrawerOpen(bool value)`.
    pub fn set_is_notification_popup_drawer_open(&mut self, value: bool) {
        let Some(interface) = self.interface.clone() else {
            return;
        };
        if let Err(err) = interface.call::<_, _, ()>("setIsNotificationPopupDrawerOpen", &(value,))
        {
            eprintln!("ShellDBusClient: Failed to call setIsNotificationPopupDrawerOpen: {err}");
        }
    }

    /// Port of `ShellDBusClient::openActionDrawer()`.
    pub fn open_action_drawer(&mut self) {
        let Some(interface) = self.interface.clone() else {
            return;
        };
        if let Err(err) = interface.call::<_, _, ()>("openActionDrawer", &()) {
            eprintln!("ShellDBusClient: Failed to call openActionDrawer: {err}");
        }
    }

    /// Port of `ShellDBusClient::closeActionDrawer()`.
    pub fn close_action_drawer(&mut self) {
        let Some(interface) = self.interface.clone() else {
            return;
        };
        if let Err(err) = interface.call::<_, _, ()>("closeActionDrawer", &()) {
            eprintln!("ShellDBusClient: Failed to call closeActionDrawer: {err}");
        }
    }

    /// Port of the `isTaskSwitcherVisible` `Q_PROPERTY` getter.
    pub fn is_task_switcher_visible(&self) -> bool {
        self.is_task_switcher_visible
    }

    /// Port of `ShellDBusClient::openAppLaunchAnimationWithPosition(...)`.
    pub fn open_app_launch_animation_with_position(
        &mut self,
        screen: i32,
        splash_icon: String,
        title: String,
        storage_id: String,
        x: f64,
        y: f64,
        source_icon_size: f64,
    ) {
        let Some(interface) = self.interface.clone() else {
            return;
        };
        if let Err(err) = interface.call::<_, _, ()>(
            "openAppLaunchAnimationWithPosition",
            &(
                screen,
                splash_icon,
                title,
                storage_id,
                x,
                y,
                source_icon_size,
            ),
        ) {
            eprintln!("ShellDBusClient: Failed to call openAppLaunchAnimationWithPosition: {err}");
        }
    }

    /// Port of `ShellDBusClient::triggerAppLaunchMaximizePanelAnimation(int, QString)`.
    pub fn trigger_app_launch_maximize_panel_animation(&mut self, screen: i32, color: String) {
        let Some(interface) = self.interface.clone() else {
            return;
        };
        if let Err(err) =
            interface.call::<_, _, ()>("triggerAppLaunchMaximizePanelAnimation", &(screen, color))
        {
            eprintln!(
                "ShellDBusClient: Failed to call triggerAppLaunchMaximizePanelAnimation: {err}"
            );
        }
    }

    /// Port of `ShellDBusClient::openHomeScreen()`.
    pub fn open_home_screen(&mut self) {
        let Some(interface) = self.interface.clone() else {
            return;
        };
        if let Err(err) = interface.call::<_, _, ()>("openHomeScreen", &()) {
            eprintln!("ShellDBusClient: Failed to call openHomeScreen: {err}");
        }
    }

    /// Port of `ShellDBusClient::resetHomeScreenPosition()`.
    pub fn reset_home_screen_position(&mut self) {
        let Some(interface) = self.interface.clone() else {
            return;
        };
        if let Err(err) = interface.call::<_, _, ()>("resetHomeScreenPosition", &()) {
            eprintln!("ShellDBusClient: Failed to call resetHomeScreenPosition: {err}");
        }
    }

    /// Port of `ShellDBusClient::showVolumeOSD()`.
    pub fn show_volume_osd(&mut self) {
        let Some(interface) = self.interface.clone() else {
            return;
        };
        if let Err(err) = interface.call::<_, _, ()>("showVolumeOSD", &()) {
            eprintln!("ShellDBusClient: Failed to call showVolumeOSD: {err}");
        }
    }

    /// Port of `ShellDBusClient::openLockScreenKeypad()`.
    pub fn open_lock_screen_keypad(&mut self) {
        let Some(interface) = self.interface.clone() else {
            return;
        };
        if let Err(err) = interface.call::<_, _, ()>("openLockScreenKeypad", &()) {
            eprintln!("ShellDBusClient: Failed to call openLockScreenKeypad: {err}");
        }
    }

    /// Registers a handler corresponding to the original `panelStateChanged` signal.
    pub fn on_panel_state_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.panel_state_changed.push(Box::new(handler));
    }

    /// Registers a handler corresponding to the original `isActionDrawerOpenChanged` signal.
    pub fn on_is_action_drawer_open_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.is_action_drawer_open_changed.push(Box::new(handler));
    }

    /// Registers a handler corresponding to the original `isVolumeOSDOpenChanged` signal.
    pub fn on_is_volume_osd_open_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.is_volume_osd_open_changed.push(Box::new(handler));
    }

    /// Registers a handler corresponding to the original `isNotificationPopupDrawerOpenChanged` signal.
    pub fn on_is_notification_popup_drawer_open_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.is_notification_popup_drawer_open_changed
            .push(Box::new(handler));
    }

    /// Registers a handler corresponding to the original `doNotDisturbChanged` signal.
    pub fn on_do_not_disturb_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.do_not_disturb_changed.push(Box::new(handler));
    }

    /// Registers a handler corresponding to the original `isTaskSwitcherVisibleChanged` signal.
    pub fn on_is_task_switcher_visible_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.is_task_switcher_visible_changed
            .push(Box::new(handler));
    }

    /// Registers a handler corresponding to the original `openActionDrawerRequested` signal.
    pub fn on_open_action_drawer_requested<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.open_action_drawer_requested.push(Box::new(handler));
    }

    /// Registers a handler corresponding to the original `closeActionDrawerRequested` signal.
    pub fn on_close_action_drawer_requested<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.close_action_drawer_requested.push(Box::new(handler));
    }

    /// Registers a handler corresponding to the original
    /// `appLaunchMaximizePanelAnimationTriggered(int screen, QString color)` signal.
    pub fn on_app_launch_maximize_panel_animation_triggered<F>(&mut self, handler: F)
    where
        F: FnMut(i32, String) + Send + 'static,
    {
        self.app_launch_maximize_panel_animation_triggered
            .push(Box::new(handler));
    }

    /// Registers a handler corresponding to the original `openHomeScreenRequested` signal.
    pub fn on_open_home_screen_requested<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.open_home_screen_requested.push(Box::new(handler));
    }

    /// Registers a handler corresponding to the original `resetHomeScreenPositionRequested` signal.
    pub fn on_reset_home_screen_position_requested<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.reset_home_screen_position_requested
            .push(Box::new(handler));
    }

    /// Registers a handler corresponding to the original `showVolumeOSDRequested` signal.
    pub fn on_show_volume_osd_requested<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.show_volume_osd_requested.push(Box::new(handler));
    }

    /// Registers a handler corresponding to the original `openLockScreenKeypadRequested` signal.
    pub fn on_open_lock_screen_keypad_requested<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.open_lock_screen_keypad_requested
            .push(Box::new(handler));
    }

    /// Dispatches the notifications received from the shell D-Bus watchers.
    ///
    /// NOTE(port): the original slots are invoked by the Qt event loop; the Rust
    /// port queues them and dispatches them whenever the client is used.
    pub fn process_pending_events(&mut self) {
        let Some(receiver) = self.events.take() else {
            return;
        };

        loop {
            match receiver.try_recv() {
                Ok(ShellEvent::ServiceRegistered) => {
                    if !self.connected {
                        self.connected = true;
                        if self.interface.is_some() {
                            self.connect_signals();
                        }
                    }
                }
                Ok(ShellEvent::ServiceUnregistered) => {
                    if self.connected {
                        self.connected = false;
                    }
                }
                Ok(ShellEvent::PanelStateChanged) => self.update_panel_state(),
                Ok(ShellEvent::IsActionDrawerOpenChanged) => self.update_is_action_drawer_open(),
                Ok(ShellEvent::IsVolumeOsdOpenChanged) => self.update_is_volume_osd_open(),
                Ok(ShellEvent::IsNotificationPopupDrawerOpenChanged) => {
                    self.update_is_notification_popup_drawer_open()
                }
                Ok(ShellEvent::DoNotDisturbChanged) => self.update_do_not_disturb(),
                Ok(ShellEvent::IsTaskSwitcherVisibleChanged) => {
                    self.update_is_task_switcher_visible()
                }
                Ok(ShellEvent::OpenActionDrawerRequested) => {
                    Self::emit_void(&mut self.open_action_drawer_requested)
                }
                Ok(ShellEvent::CloseActionDrawerRequested) => {
                    Self::emit_void(&mut self.close_action_drawer_requested)
                }
                Ok(ShellEvent::AppLaunchMaximizePanelAnimationTriggered(screen, color)) => {
                    for handler in &mut self.app_launch_maximize_panel_animation_triggered {
                        handler(screen, color.clone());
                    }
                }
                Ok(ShellEvent::OpenHomeScreenRequested) => {
                    Self::emit_void(&mut self.open_home_screen_requested)
                }
                Ok(ShellEvent::ResetHomeScreenPositionRequested) => {
                    Self::emit_void(&mut self.reset_home_screen_position_requested)
                }
                Ok(ShellEvent::ShowVolumeOsdRequested) => {
                    Self::emit_void(&mut self.show_volume_osd_requested)
                }
                Ok(ShellEvent::OpenLockScreenKeypadRequested) => {
                    Self::emit_void(&mut self.open_lock_screen_keypad_requested)
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => break,
            }
        }

        self.events = Some(receiver);
    }

    /// Port of `ShellDBusClient::updatePanelState()`.
    fn update_panel_state(&mut self) {
        let Some(interface) = self.interface.clone() else {
            eprintln!("ShellDBusClient: Failed to fetch updatePanelState: no D-Bus interface");
            return;
        };

        match call_string(&interface, "panelState") {
            Ok(panel_state) => {
                if panel_state != self.panel_state {
                    self.panel_state = panel_state;
                    Self::emit_void(&mut self.panel_state_changed);
                }
            }
            Err(err) => eprintln!("ShellDBusClient: Failed to fetch updatePanelState: {err}"),
        }
    }

    /// Port of `ShellDBusClient::updateDoNotDisturb()`.
    fn update_do_not_disturb(&mut self) {
        let Some(interface) = self.interface.clone() else {
            eprintln!("ShellDBusClient: Failed to fetch updateDoNotDisturb: no D-Bus interface");
            return;
        };

        match call_bool(&interface, "doNotDisturb") {
            Ok(do_not_disturb) => {
                if do_not_disturb != self.do_not_disturb {
                    self.do_not_disturb = do_not_disturb;
                    Self::emit_void(&mut self.do_not_disturb_changed);
                }
            }
            Err(err) => eprintln!("ShellDBusClient: Failed to fetch updateDoNotDisturb: {err}"),
        }
    }

    /// Port of `ShellDBusClient::updateIsActionDrawerOpen()`.
    fn update_is_action_drawer_open(&mut self) {
        let Some(interface) = self.interface.clone() else {
            eprintln!(
                "ShellDBusClient: Failed to fetch updateIsActionDrawerOpen: no D-Bus interface"
            );
            return;
        };

        match call_bool(&interface, "isActionDrawerOpen") {
            Ok(is_action_drawer_open) => {
                if is_action_drawer_open != self.is_action_drawer_open {
                    self.is_action_drawer_open = is_action_drawer_open;
                    Self::emit_void(&mut self.is_action_drawer_open_changed);
                }
            }
            Err(err) => {
                eprintln!("ShellDBusClient: Failed to fetch updateIsActionDrawerOpen: {err}")
            }
        }
    }

    /// Port of `ShellDBusClient::updateIsVolumeOSDOpen()`.
    fn update_is_volume_osd_open(&mut self) {
        let Some(interface) = self.interface.clone() else {
            eprintln!("ShellDBusClient: Failed to fetch updateIsVolumeOSDOpen: no D-Bus interface");
            return;
        };

        match call_bool(&interface, "isVolumeOSDOpen") {
            Ok(is_volume_osd_open) => {
                if is_volume_osd_open != self.is_volume_osd_open {
                    self.is_volume_osd_open = is_volume_osd_open;
                    Self::emit_void(&mut self.is_volume_osd_open_changed);
                }
            }
            Err(err) => eprintln!("ShellDBusClient: Failed to fetch updateIsVolumeOSDOpen: {err}"),
        }
    }

    /// Port of `ShellDBusClient::updateIsNotificationPopupDrawerOpen()`.
    fn update_is_notification_popup_drawer_open(&mut self) {
        let Some(interface) = self.interface.clone() else {
            eprintln!(
                "ShellDBusClient: Failed to fetch updateIsNotificationPopupDrawerOpen: no D-Bus interface"
            );
            return;
        };

        match call_bool(&interface, "isNotificationPopupDrawerOpen") {
            Ok(is_notification_popup_drawer_open) => {
                if is_notification_popup_drawer_open != self.is_notification_popup_drawer_open {
                    self.is_notification_popup_drawer_open = is_notification_popup_drawer_open;
                    Self::emit_void(&mut self.is_notification_popup_drawer_open_changed);
                }
            }
            Err(err) => eprintln!(
                "ShellDBusClient: Failed to fetch updateIsNotificationPopupDrawerOpen: {err}"
            ),
        }
    }

    /// Port of `ShellDBusClient::updateIsTaskSwitcherVisible()`.
    fn update_is_task_switcher_visible(&mut self) {
        let Some(interface) = self.interface.clone() else {
            eprintln!(
                "ShellDBusClient: Failed to fetch updateIsTaskSwitcherVisible: no D-Bus interface"
            );
            return;
        };

        match call_bool(&interface, "isTaskSwitcherVisible") {
            Ok(is_task_switcher_visible) => {
                if is_task_switcher_visible != self.is_task_switcher_visible {
                    self.is_task_switcher_visible = is_task_switcher_visible;
                    Self::emit_void(&mut self.is_task_switcher_visible_changed);
                }
            }
            Err(err) => {
                eprintln!("ShellDBusClient: Failed to fetch updateIsTaskSwitcherVisible: {err}")
            }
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

    fn emit_void(handlers: &mut [VoidHandler]) {
        for handler in handlers {
            handler();
        }
    }
}

impl Default for ShellDBusClient {
    fn default() -> Self {
        Self::new()
    }
}

/// Calls a `bool`-returning method on the shell interface.
fn call_bool(interface: &Proxy<'static>, method: &str) -> zbus::Result<bool> {
    interface.call::<_, _, bool>(method, &())
}

/// Calls a `QString`-returning method on the shell interface.
fn call_string(interface: &Proxy<'static>, method: &str) -> zbus::Result<String> {
    interface.call::<_, _, String>(method, &())
}

/// `QDBusConnection::sessionBus().interface()->isServiceRegistered("org.kde.plasmashell")`.
fn is_service_registered(connection: &Connection) -> bool {
    let bus = match Proxy::new_owned(connection.clone(), DBUS_SERVICE, DBUS_PATH, DBUS_INTERFACE) {
        Ok(bus) => bus,
        Err(err) => {
            eprintln!("ShellDBusClient: Failed to create the D-Bus daemon interface: {err}");
            return false;
        }
    };

    match bus.call::<_, _, bool>("NameHasOwner", &(SERVICE,)) {
        Ok(registered) => registered,
        Err(err) => {
            eprintln!("ShellDBusClient: Failed to check whether {SERVICE} is registered: {err}");
            false
        }
    }
}

/// Port of the `QDBusConnectionInterface::serviceOwnerChanged` watcher for
/// `org.kde.plasmashell`.
fn spawn_service_watcher(connection: Connection, sender: Sender<ShellEvent>) {
    thread::spawn(move || loop {
        let interface = match Proxy::new_owned(connection.clone(), SERVICE, OBJECT_PATH, INTERFACE)
        {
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
            let event = if owner.is_some() {
                ShellEvent::ServiceRegistered
            } else {
                ShellEvent::ServiceUnregistered
            };
            if sender.send(event).is_err() {
                return;
            }
        }

        thread::sleep(WATCHER_RETRY_DELAY);
    });
}

/// Port of the `OrgKdePlasmashellInterface` signal connections made by
/// `ShellDBusClient::connectSignals()`.
fn spawn_signal_watcher(connection: Connection, sender: Sender<ShellEvent>) {
    thread::spawn(move || loop {
        let interface = match Proxy::new_owned(connection.clone(), SERVICE, OBJECT_PATH, INTERFACE)
        {
            Ok(interface) => interface,
            Err(_) => {
                thread::sleep(WATCHER_RETRY_DELAY);
                continue;
            }
        };

        let mut signals = match interface.receive_all_signals() {
            Ok(signals) => signals,
            Err(_) => {
                thread::sleep(WATCHER_RETRY_DELAY);
                continue;
            }
        };

        while let Some(message) = signals.next() {
            let Some(event) = shell_event_from_message(&message) else {
                continue;
            };
            if sender.send(event).is_err() {
                return;
            }
        }

        thread::sleep(WATCHER_RETRY_DELAY);
    });
}

/// Maps an `org.kde.plasmashell` signal message to the corresponding event.
fn shell_event_from_message(message: &zbus::Message) -> Option<ShellEvent> {
    let header = message.header();
    let member = header.member()?.as_str();

    match member {
        "panelStateChanged" => Some(ShellEvent::PanelStateChanged),
        "isActionDrawerOpenChanged" => Some(ShellEvent::IsActionDrawerOpenChanged),
        "isVolumeOSDOpenChanged" => Some(ShellEvent::IsVolumeOsdOpenChanged),
        "isNotificationPopupDrawerOpenChanged" => {
            Some(ShellEvent::IsNotificationPopupDrawerOpenChanged)
        }
        "doNotDisturbChanged" => Some(ShellEvent::DoNotDisturbChanged),
        "isTaskSwitcherVisibleChanged" => Some(ShellEvent::IsTaskSwitcherVisibleChanged),
        "openActionDrawerRequested" => Some(ShellEvent::OpenActionDrawerRequested),
        "closeActionDrawerRequested" => Some(ShellEvent::CloseActionDrawerRequested),
        "appLaunchMaximizePanelAnimationTriggered" => {
            match message.body().deserialize::<(i32, String)>() {
                Ok((screen, color)) => Some(ShellEvent::AppLaunchMaximizePanelAnimationTriggered(
                    screen, color,
                )),
                Err(err) => {
                    eprintln!(
                        "ShellDBusClient: Failed to parse appLaunchMaximizePanelAnimationTriggered: {err}"
                    );
                    None
                }
            }
        }
        "openHomeScreenRequested" => Some(ShellEvent::OpenHomeScreenRequested),
        "resetHomeScreenPositionRequested" => Some(ShellEvent::ResetHomeScreenPositionRequested),
        "showVolumeOSDRequested" => Some(ShellEvent::ShowVolumeOsdRequested),
        "openLockScreenKeypadRequested" => Some(ShellEvent::OpenLockScreenKeypadRequested),
        _ => None,
    }
}
