// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2024 Devin Lin &lt;devin@kde.org&gt;
// SPDX-License-Identifier: GPL-2.0-or-later

//! Rust representation of the notification test cases.
//!
//! KDE Frameworks transport is exposed through `NotificationTestApplication`;
//! this keeps the test cases and fake-job behavior independent of Qt.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const COMPONENT_NAME: &str = "plasma_mobile_notificationtest";
pub const NOTIFICATION_EVENT: &str = "notificationTest";
pub const JOB_DESKTOP_FILE_NAME: &str = "org.kde.plasmashell";
pub const JOB_TIMER_INTERVAL: Duration = Duration::from_millis(1000);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Urgency {
    Low,
    Normal,
    High,
    Critical,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotificationAction {
    pub label: String,
}

impl NotificationAction {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplyAction {
    pub label: String,
    pub placeholder_text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notification {
    pub event: String,
    pub component_name: String,
    pub icon_name: Option<String>,
    pub title: Option<String>,
    pub text: String,
    pub urls: Vec<String>,
    pub urgency: Urgency,
    pub actions: Vec<NotificationAction>,
    pub reply_action: Option<ReplyAction>,
    /// The original connects notification-closed to application quit.
    pub quit_application_when_closed: bool,
}

impl Notification {
    fn new() -> Self {
        Self {
            event: NOTIFICATION_EVENT.to_owned(),
            component_name: COMPONENT_NAME.to_owned(),
            icon_name: None,
            title: None,
            text: String::new(),
            urls: Vec::new(),
            urgency: Urgency::Normal,
            actions: Vec::new(),
            reply_action: None,
            quit_application_when_closed: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobDescription {
    pub title: String,
    pub source: String,
    pub source_data: String,
    pub destination: String,
    pub destination_data: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobRegistration {
    pub immediate_progress_reporting: bool,
    pub desktop_file_name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobStart {
    pub description: JobDescription,
    pub finished_notification_hidden: bool,
    pub timer_interval: Duration,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JobTick {
    pub processed: u64,
    pub speed: Option<u32>,
    pub finished: bool,
}

/// Boundary for the KDE notification/job facilities used by the original test.
///
/// `send_event` receives a reply callback only for the reply test. The host is
/// responsible for delivering the notification and calling that callback when
/// the user submits a reply. Job registration and start are separate operations
/// to retain the original ordering.
pub trait NotificationTestApplication {
    fn send_event(&mut self, notification: Notification, on_reply: Option<fn(String)>);
    fn register_job(&mut self, registration: JobRegistration);
    fn start_job(&mut self, job: FakeJob, start: JobStart);
}

pub trait NotificationTest {
    fn name(&self) -> &'static str;
    fn send_notification(&self, app: &mut dyn NotificationTestApplication);
}

#[derive(Clone, Copy, Debug, Default)]
pub struct BasicNotificationTest;

impl NotificationTest for BasicNotificationTest {
    fn name(&self) -> &'static str {
        "basic"
    }

    fn send_notification(&self, app: &mut dyn NotificationTestApplication) {
        let mut notification = Notification::new();
        notification.icon_name = Some("notification-active".to_owned());
        notification.text = "This is a test notification!".to_owned();
        notification
            .actions
            .push(NotificationAction::new("Action!"));
        app.send_event(notification, None);
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct UrlNotificationTest;

impl NotificationTest for UrlNotificationTest {
    fn name(&self) -> &'static str {
        "url"
    }

    fn send_notification(&self, app: &mut dyn NotificationTestApplication) {
        let mut notification = Notification::new();
        notification.title = Some("Web link".to_owned());
        notification.text = "I like links!".to_owned();
        notification
            .urls
            .push("file:/usr/share/wallpapers/Next/contents/images/1920x1080.png".to_owned());
        app.send_event(notification, None);
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ReplyNotificationTest;

impl NotificationTest for ReplyNotificationTest {
    fn name(&self) -> &'static str {
        "reply"
    }

    fn send_notification(&self, app: &mut dyn NotificationTestApplication) {
        let mut notification = Notification::new();
        notification.icon_name = Some("avatar-default-symbolic".to_owned());
        notification.title = Some("John".to_owned());
        notification.text = "This is great news! Let's meet up tomorrow!".to_owned();
        notification.reply_action = Some(ReplyAction {
            label: "Reply".to_owned(),
            placeholder_text: "Reply to John...".to_owned(),
        });
        app.send_event(notification, Some(log_reply));
    }
}

fn log_reply(text: String) {
    eprintln!("you replied with {text}");
}

#[derive(Clone, Copy, Debug, Default)]
pub struct LowUrgencyNotificationTest;

impl NotificationTest for LowUrgencyNotificationTest {
    fn name(&self) -> &'static str {
        "lowUrgency"
    }

    fn send_notification(&self, app: &mut dyn NotificationTestApplication) {
        let mut notification = Notification::new();
        notification.icon_name = Some("notification-inactive".to_owned());
        notification.title = Some("Low Urgency Notification".to_owned());
        notification.text = "This is not very important...".to_owned();
        notification.urgency = Urgency::Low;
        app.send_event(notification, None);
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct HighUrgencyNotificationTest;

impl NotificationTest for HighUrgencyNotificationTest {
    fn name(&self) -> &'static str {
        "highUrgency"
    }

    fn send_notification(&self, app: &mut dyn NotificationTestApplication) {
        let mut notification = Notification::new();
        notification.icon_name = Some("notification-active".to_owned());
        notification.title = Some("Urgent Notification".to_owned());
        notification.text = "This is very urgent! AAAAAA".to_owned();
        notification.urgency = Urgency::High;
        app.send_event(notification, None);
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CriticalUrgencyNotificationTest;

impl NotificationTest for CriticalUrgencyNotificationTest {
    fn name(&self) -> &'static str {
        "criticalUrgency"
    }

    fn send_notification(&self, app: &mut dyn NotificationTestApplication) {
        let mut notification = Notification::new();
        notification.icon_name = Some("notification-active".to_owned());
        notification.title = Some("Critically Urgent Notification".to_owned());
        notification.text = "This is very urgent! AAAAAA".to_owned();
        notification.urgency = Urgency::Critical;
        notification
            .actions
            .push(NotificationAction::new("Action!"));
        app.send_event(notification, None);
    }
}

/// Stateful equivalent of the original `FakeJob`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FakeJob {
    total: u64,
    processed: u64,
    started: bool,
    finished: bool,
}

impl Default for FakeJob {
    fn default() -> Self {
        Self::new()
    }
}

impl FakeJob {
    pub fn new() -> Self {
        Self {
            total: 100,
            processed: 0,
            started: false,
            finished: false,
        }
    }

    pub fn total(&self) -> u64 {
        self.total
    }

    pub fn processed(&self) -> u64 {
        self.processed
    }

    pub fn is_started(&self) -> bool {
        self.started
    }

    pub fn is_finished(&self) -> bool {
        self.finished
    }

    pub fn start(&mut self) -> JobStart {
        self.processed = 0;
        self.started = true;
        self.finished = false;

        JobStart {
            description: JobDescription {
                title: "Processing".to_owned(),
                source: "Source".to_owned(),
                source_data: "data:[...]".to_owned(),
                destination: "Destination".to_owned(),
                destination_data: "data:[...]".to_owned(),
            },
            finished_notification_hidden: true,
            timer_interval: JOB_TIMER_INTERVAL,
        }
    }

    /// Apply one timeout from the original one-second timer.
    pub fn timer_finished(&mut self) -> JobTick {
        if self.finished {
            return JobTick {
                processed: self.processed,
                speed: None,
                finished: true,
            };
        }

        if self.processed + 10 < self.total {
            self.processed += 10;
            JobTick {
                processed: self.processed,
                speed: Some(random_speed()),
                finished: false,
            }
        } else {
            self.processed = self.total;
            self.finished = true;
            JobTick {
                processed: self.processed,
                speed: None,
                finished: true,
            }
        }
    }
}

// The C library rand() sequence is not available in safe std Rust. Preserve the
// source's [0, 100) speed range; the host can substitute its own random source.
fn random_speed() -> u32 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.subsec_nanos());
    nanos % 100
}

#[derive(Clone, Copy, Debug, Default)]
pub struct JobNotificationTest;

impl NotificationTest for JobNotificationTest {
    fn name(&self) -> &'static str {
        "job"
    }

    fn send_notification(&self, app: &mut dyn NotificationTestApplication) {
        let mut job = FakeJob::new();
        app.register_job(JobRegistration {
            immediate_progress_reporting: true,
            desktop_file_name: JOB_DESKTOP_FILE_NAME.to_owned(),
        });
        let start = job.start();
        app.start_job(job, start);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_notification_payloads_match_the_test_cases() {
        struct Capture {
            notification: Option<Notification>,
        }

        impl NotificationTestApplication for Capture {
            fn send_event(&mut self, notification: Notification, _on_reply: Option<fn(String)>) {
                self.notification = Some(notification);
            }

            fn register_job(&mut self, _registration: JobRegistration) {}

            fn start_job(&mut self, _job: FakeJob, _start: JobStart) {}
        }

        let mut capture = Capture { notification: None };
        let test = CriticalUrgencyNotificationTest;
        assert_eq!(test.name(), "criticalUrgency");
        test.send_notification(&mut capture);

        let notification = capture.notification.expect("notification is sent");
        assert_eq!(notification.event, "notificationTest");
        assert_eq!(
            notification.component_name,
            "plasma_mobile_notificationtest"
        );
        assert_eq!(notification.urgency, Urgency::Critical);
        assert_eq!(notification.actions[0].label, "Action!");
        assert!(notification.quit_application_when_closed);
    }

    #[test]
    fn fake_job_progresses_in_ten_percent_steps_and_finishes_at_one_hundred() {
        let mut job = FakeJob::new();
        let start = job.start();
        assert_eq!(start.timer_interval, Duration::from_millis(1000));
        assert_eq!(start.description.title, "Processing");
        assert!(start.finished_notification_hidden);

        for expected in (10..100).step_by(10) {
            let tick = job.timer_finished();
            assert_eq!(tick.processed, expected);
            assert!(tick.speed.is_some_and(|speed| speed < 100));
            assert!(!tick.finished);
        }

        let final_tick = job.timer_finished();
        assert_eq!(final_tick.processed, 100);
        assert_eq!(final_tick.speed, None);
        assert!(final_tick.finished);
        assert!(job.timer_finished().finished);
    }
}
