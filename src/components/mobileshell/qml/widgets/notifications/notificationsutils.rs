// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2021 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Rust port of `components/mobileshell/qml/widgets/notifications/NotificationsUtils.js`.
//!
//! The source gets localized text and locale-formatted dates from Qt/KDE at runtime.
//! This crate has no localization or locale-formatting service; callers provide the
//! two formatted date strings, and English source strings are used here.

/// Notification category, distinguishing jobs from ordinary notifications.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotificationType {
    Job,
    Other(i32),
}

/// State of a notification job.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobState {
    Running,
    Suspended,
    Stopped,
    Other(i32),
}

/// The fields used by `determineNotificationHeadingText`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NotificationItem {
    pub notification_type: Option<NotificationType>,
    pub job_state: Option<JobState>,
    pub job_error: bool,
    pub summary: Option<String>,
    pub application_name: String,
}

/// A notification timestamp and the two locale-formatted strings Qt supplies.
///
/// `timestamp_millis` is milliseconds since the Unix epoch. `None` represents an
/// invalid date, matching the source's `isNaN(time.getTime())` check.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NotificationTime {
    pub timestamp_millis: Option<i64>,
    /// `Qt.formatTime(time, locale short format without seconds)` equivalent.
    pub short_time_without_seconds: String,
    /// `KCoreAddons.Format.formatRelativeDate(time, Locale.ShortFormat)` equivalent.
    pub relative_short_date: String,
}

/// Job progress values read by `generateNotificationHeaderRemainingText`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct JobDetails {
    pub total_bytes: f64,
    pub processed_bytes: f64,
    pub speed: f64,
}

fn format_one(template: &str, value: impl std::fmt::Display) -> String {
    template.replace("%1", &value.to_string())
}

/// Determines the heading shown for a notification or job.
pub fn determine_notification_heading_text(notification_item: &NotificationItem) -> String {
    let summary = notification_item.summary.as_deref().unwrap_or("");
    if notification_item.notification_type == Some(NotificationType::Job) {
        match notification_item.job_state {
            Some(JobState::Suspended) if !summary.is_empty() => {
                return format_one("%1 (Paused)", summary);
            }
            Some(JobState::Stopped) if notification_item.job_error => {
                return if summary.is_empty() {
                    "Job Failed".to_string()
                } else {
                    format_one("%1 (Failed)", summary)
                };
            }
            Some(JobState::Stopped) => {
                return if summary.is_empty() {
                    "Job Finished".to_string()
                } else {
                    format_one("%1 (Finished)", summary)
                };
            }
            _ => {}
        }
    }

    // Some apps use their app name as summary; avoid showing the same text twice.
    if !summary.is_empty()
        && summary.trim().to_lowercase() != notification_item.application_name.trim().to_lowercase()
    {
        summary.to_string()
    } else {
        String::new()
    }
}

/// Generates the elapsed-time label for a notification.
pub fn generate_notification_header_ago_text(
    time: Option<&NotificationTime>,
    job_state: Option<JobState>,
) -> String {
    if job_state == Some(JobState::Running) {
        return String::new();
    }
    let Some(timestamp_millis) = time.and_then(|time| time.timestamp_millis) else {
        return String::new();
    };
    let now_millis = match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        Ok(duration) => duration.as_millis().min(i64::MAX as u128) as i64,
        Err(_) => 0,
    };
    let delta_minutes = ((now_millis - timestamp_millis) as f64 / 1000.0 / 60.0).floor();
    if delta_minutes < 1.0 {
        return "now".to_string();
    }
    if delta_minutes < 60.0 {
        return format_one("%1m ago", delta_minutes as i64);
    }
    if delta_minutes < 60.0 * 22.0 {
        return time.map_or_else(String::new, |time| time.short_time_without_seconds.clone());
    }
    time.map_or_else(String::new, |time| time.relative_short_date.clone())
}

/// Generates the estimated remaining-time label for a running job.
pub fn generate_notification_header_remaining_text(
    notification_type: NotificationType,
    job_state: JobState,
    job_details: Option<&JobDetails>,
) -> String {
    if notification_type != NotificationType::Job || job_state != JobState::Running {
        return String::new();
    }
    let Some(details) = job_details else {
        return String::new();
    };
    // JavaScript treats zero and NaN as false here.
    if details.speed == 0.0 || details.speed.is_nan() {
        return String::new();
    }
    let remaining = details.total_bytes - details.processed_bytes;
    if remaining <= 0.0 {
        return String::new();
    }
    let eta = remaining / details.speed;
    if eta < 0.5 {
        return String::new();
    }
    if eta < 60.0 {
        return format_one("%1 s remaining", eta.round());
    }
    if eta < 60.0 * 60.0 {
        return format_one("%1m remaining", (eta / 60.0).round());
    }
    if eta < 60.0 * 60.0 * 5.0 {
        return format_one("%1h remaining", (eta / 60.0 / 60.0).round());
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(
        notification_type: NotificationType,
        job_state: JobState,
        job_error: bool,
        summary: Option<&str>,
        application_name: &str,
    ) -> NotificationItem {
        NotificationItem {
            notification_type: Some(notification_type),
            job_state: Some(job_state),
            job_error,
            summary: summary.map(str::to_string),
            application_name: application_name.to_string(),
        }
    }

    #[test]
    fn heading_for_suspended_job() {
        let value = item(NotificationType::Job, JobState::Suspended, false, Some("Copying"), "dolphin");
        assert_eq!(determine_notification_heading_text(&value), "Copying (Paused)");
    }

    #[test]
    fn heading_for_failed_job() {
        let with_summary = item(NotificationType::Job, JobState::Stopped, true, Some("Copying"), "dolphin");
        assert_eq!(determine_notification_heading_text(&with_summary), "Copying (Failed)");
        let without_summary = item(NotificationType::Job, JobState::Stopped, true, None, "dolphin");
        assert_eq!(determine_notification_heading_text(&without_summary), "Job Failed");
    }

    #[test]
    fn heading_for_finished_job() {
        let with_summary = item(NotificationType::Job, JobState::Stopped, false, Some("Copying"), "dolphin");
        assert_eq!(determine_notification_heading_text(&with_summary), "Copying (Finished)");
        let without_summary = item(NotificationType::Job, JobState::Stopped, false, None, "dolphin");
        assert_eq!(determine_notification_heading_text(&without_summary), "Job Finished");
    }

    #[test]
    fn heading_skips_summary_equal_to_application_name() {
        let value = item(NotificationType::Other(1), JobState::Other(0), false, Some(" Dolphin "), "dolphin");
        assert_eq!(determine_notification_heading_text(&value), "");
        let value = item(NotificationType::Other(1), JobState::Other(0), false, Some("Message"), "dolphin");
        assert_eq!(determine_notification_heading_text(&value), "Message");
    }

    #[test]
    fn ago_text_requires_valid_time_and_not_running_job() {
        assert_eq!(generate_notification_header_ago_text(None, None), "");
        let time = NotificationTime {
            timestamp_millis: Some(0),
            short_time_without_seconds: "12:34".to_string(),
            relative_short_date: "Yesterday".to_string(),
        };
        assert_eq!(generate_notification_header_ago_text(Some(&time), Some(JobState::Running)), "");
        assert_eq!(generate_notification_header_ago_text(Some(&time), None), "Yesterday");
    }

    #[test]
    fn remaining_text_requires_running_job_with_speed() {
        let details = JobDetails { total_bytes: 100.0, processed_bytes: 0.0, speed: 10.0 };
        assert_eq!(
            generate_notification_header_remaining_text(NotificationType::Job, JobState::Running, Some(&details)),
            "10 s remaining"
        );
        assert_eq!(
            generate_notification_header_remaining_text(NotificationType::Job, JobState::Suspended, Some(&details)),
            ""
        );
        let no_speed = JobDetails { total_bytes: 100.0, processed_bytes: 0.0, speed: 0.0 };
        assert_eq!(
            generate_notification_header_remaining_text(NotificationType::Job, JobState::Running, Some(&no_speed)),
            ""
        );
        let minutes = JobDetails { total_bytes: 6000.0, processed_bytes: 0.0, speed: 10.0 };
        assert_eq!(
            generate_notification_header_remaining_text(NotificationType::Job, JobState::Running, Some(&minutes)),
            "10m remaining"
        );
        // 7200 s = 2 h, inside the source's 5 hour limit.
        let hours = JobDetails { total_bytes: 72000.0, processed_bytes: 0.0, speed: 10.0 };
        assert_eq!(
            generate_notification_header_remaining_text(NotificationType::Job, JobState::Running, Some(&hours)),
            "2h remaining"
        );
        // 36000 s = 10 h, beyond the source's 5 hour limit, so nothing is shown.
        let over_limit = JobDetails { total_bytes: 360000.0, processed_bytes: 0.0, speed: 10.0 };
        assert_eq!(
            generate_notification_header_remaining_text(NotificationType::Job, JobState::Running, Some(&over_limit)),
            ""
        );
        let too_long = JobDetails { total_bytes: 3600000.0, processed_bytes: 0.0, speed: 10.0 };
        assert_eq!(
            generate_notification_header_remaining_text(NotificationType::Job, JobState::Running, Some(&too_long)),
            ""
        );
    }
}