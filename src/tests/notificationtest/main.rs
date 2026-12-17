// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2024 Devin Lin &lt;devin@kde.org&gt;
// SPDX-License-Identifier: GPL-2.0-or-later

//! Command-line entry point for the notification test cases.
//!
//! Notifications are sent through the freedesktop Notifications D-Bus API;
//! no Qt or QML runtime is used.

#[path = "tests.rs"]
mod tests;

use std::collections::HashMap;
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::Duration;

use tests::{
    BasicNotificationTest, CriticalUrgencyNotificationTest, FakeJob, HighUrgencyNotificationTest,
    JobNotificationTest, JobRegistration, JobStart, LowUrgencyNotificationTest, Notification,
    NotificationTest, NotificationTestApplication, ReplyNotificationTest, Urgency,
    UrlNotificationTest, COMPONENT_NAME, JOB_DESKTOP_FILE_NAME, NOTIFICATION_EVENT,
};

use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::Value;

const NOTIFICATIONS_SERVICE: &str = "org.freedesktop.Notifications";
const NOTIFICATIONS_PATH: &str = "/org/freedesktop/Notifications";
const NOTIFICATIONS_INTERFACE: &str = "org.freedesktop.Notifications";
const APPLICATION_VERSION: &str = "6.8.80";

enum NotificationSignal {
    Closed(u32),
    ActionInvoked(u32, String),
}

struct DbusNotificationApplication {
    connection: Option<Connection>,
}

impl DbusNotificationApplication {
    fn new() -> Self {
        let connection = match Connection::session() {
            Ok(connection) => Some(connection),
            Err(error) => {
                eprintln!("Failed to connect to the session bus: {error}");
                None
            }
        };
        Self { connection }
    }

    fn notify(&self, notification: &Notification, replaces_id: u32) -> Option<u32> {
        let connection = self.connection.as_ref()?;
        let mut hints: HashMap<&str, Value<'_>> = HashMap::new();
        hints.insert("x-kde-eventId", Value::from(notification.event.as_str()));
        hints.insert("urgency", Value::from(urgency_value(notification.urgency)));
        if !notification.urls.is_empty() {
            hints.insert("x-kde-urls", Value::from(notification.urls.clone()));
        }

        let actions: Vec<String> = notification
            .actions
            .iter()
            .enumerate()
            .flat_map(|(index, action)| [format!("action-{index}"), action.label.clone()])
            .chain(
                notification
                    .reply_action
                    .iter()
                    .flat_map(|action| ["reply".to_owned(), action.label.clone()]),
            )
            .collect();

        let title = notification.title.as_deref().unwrap_or("");
        let icon = notification.icon_name.as_deref().unwrap_or("");
        let timeout = if notification.quit_application_when_closed {
            -1i32
        } else {
            1000i32
        };

        let result = connection.call_method(
            Some(NOTIFICATIONS_SERVICE),
            NOTIFICATIONS_PATH,
            Some(NOTIFICATIONS_INTERFACE),
            "Notify",
            &(
                notification.component_name.as_str(),
                replaces_id,
                icon,
                title,
                notification.text.as_str(),
                actions,
                hints,
                timeout,
            ),
        );

        match result {
            Ok(reply) => match reply.body().deserialize::<u32>() {
                Ok(id) => Some(id),
                Err(error) => {
                    eprintln!("Failed to read notification id: {error}");
                    None
                }
            },
            Err(error) => {
                eprintln!("Failed to send notification: {error}");
                None
            }
        }
    }

    fn wait_for_notification(&self, notification_id: u32, on_reply: Option<fn(String)>) {
        let Some(connection) = self.connection.as_ref() else {
            return;
        };

        let (sender, receiver) = mpsc::channel();
        spawn_signal_watcher(connection.clone(), "NotificationClosed", sender.clone());
        spawn_signal_watcher(connection.clone(), "ActionInvoked", sender);
        while let Ok(signal) = receiver.recv() {
            match signal {
                NotificationSignal::Closed(id) if id == notification_id => return,
                NotificationSignal::ActionInvoked(id, action) if id == notification_id => {
                    if action == "reply" {
                        if let Some(callback) = on_reply {
                            callback(String::new());
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

impl NotificationTestApplication for DbusNotificationApplication {
    fn send_event(&mut self, notification: Notification, on_reply: Option<fn(String)>) {
        // Subscribe before sending so a fast close signal is not missed.
        let Some(connection) = self.connection.as_ref() else {
            return;
        };
        let (sender, receiver) = mpsc::channel();
        spawn_signal_watcher(connection.clone(), "NotificationClosed", sender.clone());
        spawn_signal_watcher(connection.clone(), "ActionInvoked", sender);

        let Some(notification_id) = self.notify(&notification, 0) else {
            return;
        };

        while let Ok(signal) = receiver.recv() {
            match signal {
                NotificationSignal::Closed(id) if id == notification_id => break,
                NotificationSignal::ActionInvoked(id, action) if id == notification_id => {
                    if action == "reply" {
                        if let Some(callback) = on_reply {
                            callback(String::new());
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn register_job(&mut self, registration: JobRegistration) {
        // The source uses KUiServerV2JobTracker/KJob; the portable host retains
        // the registration metadata for the subsequent fake-job start.
        eprintln!(
            "Registered job (immediate progress: {}, desktop file: {})",
            registration.immediate_progress_reporting, registration.desktop_file_name
        );
    }

    fn start_job(&mut self, mut job: FakeJob, _start: JobStart) {
        // NOTE(port): KUiServerV2JobTracker has no freedesktop Notifications
        // equivalent. Emit successive notifications to preserve the fake job's
        // one-second, ten-percent progress and completion behavior.
        let mut notification_id = 0;
        loop {
            thread::sleep(Duration::from_millis(1000));
            let tick = job.timer_finished();
            let mut notification = Notification {
                event: NOTIFICATION_EVENT.to_owned(),
                component_name: COMPONENT_NAME.to_owned(),
                icon_name: Some("system-run".to_owned()),
                title: Some("Processing".to_owned()),
                text: format!("{} → {} ({}%)", "Source", "Destination", tick.processed),
                urls: Vec::new(),
                urgency: Urgency::Normal,
                actions: Vec::new(),
                reply_action: None,
                quit_application_when_closed: false,
            };
            if tick.finished {
                notification.text = "Processing finished".to_owned();
            }
            let Some(id) = self.notify(&notification, notification_id) else {
                return;
            };
            notification_id = id;
            if tick.finished {
                return;
            }
        }
    }
}

fn urgency_value(urgency: Urgency) -> u8 {
    match urgency {
        Urgency::Low => 0,
        Urgency::Normal => 1,
        Urgency::High => 2,
        Urgency::Critical => 2,
    }
}

fn spawn_signal_watcher(
    connection: Connection,
    signal_name: &'static str,
    sender: Sender<NotificationSignal>,
) {
    thread::spawn(move || {
        let Ok(proxy) = Proxy::new(
            &connection,
            NOTIFICATIONS_SERVICE,
            NOTIFICATIONS_PATH,
            NOTIFICATIONS_INTERFACE,
        ) else {
            return;
        };
        let Ok(mut signals) = proxy.receive_signal(signal_name) else {
            return;
        };

        while let Some(message) = signals.next() {
            let signal = match signal_name {
                "NotificationClosed" => message
                    .body()
                    .deserialize::<(u32, u32)>()
                    .ok()
                    .map(|(id, _reason)| NotificationSignal::Closed(id)),
                "ActionInvoked" => message
                    .body()
                    .deserialize::<(u32, String)>()
                    .ok()
                    .map(|(id, action)| NotificationSignal::ActionInvoked(id, action)),
                _ => None,
            };
            if let Some(signal) = signal {
                if sender.send(signal).is_err() {
                    return;
                }
            }
        }
    });
}

fn notification_tests() -> Vec<Box<dyn NotificationTest>> {
    vec![
        Box::new(BasicNotificationTest),
        Box::new(UrlNotificationTest),
        Box::new(ReplyNotificationTest),
        Box::new(LowUrgencyNotificationTest),
        Box::new(HighUrgencyNotificationTest),
        Box::new(CriticalUrgencyNotificationTest),
        Box::new(JobNotificationTest),
    ]
}

/// Rust entry point corresponding to `tests/notificationtest/main.cpp`.
pub fn main() {
    let mut args = std::env::args().skip(1);
    let mut list = false;
    let mut positional = Vec::new();
    for arg in args.by_ref() {
        match arg.as_str() {
            "--list" => list = true,
            "--help" | "-h" => {
                print_help();
                return;
            }
            "--version" | "-v" => {
                println!("plasma-mobile-notificationtest {APPLICATION_VERSION}");
                return;
            }
            value if value.starts_with('-') => {
                eprintln!("Unknown option: {value}");
                std::process::exit(1);
            }
            _ => positional.push(arg),
        }
    }

    let tests = notification_tests();
    if list {
        for notification in &tests {
            println!("{:?}", notification.name());
        }
        return;
    }

    let Some(name) = positional.first() else {
        print_help();
        return;
    };

    for notification in &tests {
        if notification.name() == name {
            println!("Sending notification {:?}", notification.name());
            let mut application = DbusNotificationApplication::new();
            notification.send_notification(&mut application);
            return;
        }
    }

    println!("Test not found.");
}

fn print_help() {
    println!(
        "Usage: plasma-mobile-notificationtest [options] test\n\
         The test notification to send.\n\n\
         Options:\n\
           --list       Lists the possible test notifications that can be set.\n\
           -v, --version  Displays version information.\n\
           -h, --help     Displays this help."
    );
}
