// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2021 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::time::{SystemTime, UNIX_EPOCH};

/// Notification kind matching `NotificationManager.Notifications` type values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum NotificationType {
    #[default]
    Notification,
    JobType,
}

/// Job execution state matching `NotificationManager.Notifications` job state values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum JobState {
    #[default]
    JobStateNil,
    JobStateRunning,
    JobStateSuspended,
    JobStateStopped,
}

/// Notification fields consumed by `determine_notification_heading_text`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NotificationItem {
    pub notification_type: NotificationType,
    pub job_state: JobState,
    pub job_error: i32,
    pub summary: String,
    pub application_name: String,
}

/// Timestamp wrapper modeling JS `Date` (where `None` represents an invalid/`NaN` date).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct NotificationTime {
    epoch_ms: Option<i64>,
}

impl NotificationTime {
    /// Creates a valid `NotificationTime` from milliseconds since the Unix epoch.
    pub const fn from_epoch_ms(epoch_ms: i64) -> Self {
        Self {
            epoch_ms: Some(epoch_ms),
        }
    }

    /// Creates an invalid `NotificationTime` equivalent to `new Date(NaN)`.
    pub const fn invalid() -> Self {
        Self { epoch_ms: None }
    }

    /// Creates a `NotificationTime` from a `std::time::SystemTime`.
    pub fn from_system_time(time: SystemTime) -> Self {
        let epoch_ms = match time.duration_since(UNIX_EPOCH) {
            Ok(d) => i64::try_from(d.as_millis()).ok(),
            Err(e) => i64::try_from(e.duration().as_millis())
                .ok()
                .and_then(|ms| ms.checked_neg()),
        };
        Self { epoch_ms }
    }

    /// Returns the timestamp in milliseconds since the Unix epoch, or `None` if invalid.
    pub const fn get_time(&self) -> Option<i64> {
        self.epoch_ms
    }
}

/// Progress metrics for a running job notification.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct JobDetails {
    pub speed: f64,
    pub total_bytes: u64,
    pub processed_bytes: u64,
}

/// Determines the heading text for a notification item, handling job states and deduplicating
/// summaries that match the application name.
pub fn determine_notification_heading_text(notification_item: &NotificationItem) -> String {
    if notification_item.notification_type == NotificationType::JobType {
        if notification_item.job_state == JobState::JobStateSuspended {
            if !notification_item.summary.is_empty() {
                // NOTE(port): i18nc("Job name, e.g. Copying is paused", "%1 (Paused)", summary)
                return format!("{} (Paused)", notification_item.summary);
            }
        } else if notification_item.job_state == JobState::JobStateStopped {
            if notification_item.job_error != 0 {
                if !notification_item.summary.is_empty() {
                    // NOTE(port): i18nc("Job name, e.g. Copying has failed", "%1 (Failed)", summary)
                    return format!("{} (Failed)", notification_item.summary);
                } else {
                    // NOTE(port): i18n("Job Failed")
                    return String::from("Job Failed");
                }
            } else if !notification_item.summary.is_empty() {
                // NOTE(port): i18ndc("plasma_applet_org.kde.plasma.notifications",
                // "Job name, e.g. Copying has finished", "%1 (Finished)", summary)
                return format!("{} (Finished)", notification_item.summary);
            }
            // NOTE(port): i18nd("plasma_applet_org.kde.plasma.notifications", "Job Finished")
            return String::from("Job Finished");
        }
    }

    // some apps use their app name as summary, avoid showing the same text twice
    // try very hard to match the two
    if !notification_item.summary.is_empty()
        && notification_item.summary.to_lowercase().trim()
            != notification_item.application_name.to_lowercase().trim()
    {
        return notification_item.summary.clone();
    }

    String::new()
}

/// Generates the relative timestamp string ("now", "%1m ago", short time, or relative date)
/// shown in notification headers.
pub fn generate_notification_header_ago_text(
    time: Option<&NotificationTime>,
    job_state: Option<JobState>,
) -> String {
    let now_ms = current_epoch_ms();
    generate_notification_header_ago_text_at(time, job_state, now_ms)
}

fn generate_notification_header_ago_text_at(
    time: Option<&NotificationTime>,
    job_state: Option<JobState>,
    now_ms: i64,
) -> String {
    let Some(time_ms) = time.and_then(NotificationTime::get_time) else {
        return String::new();
    };
    if job_state == Some(JobState::JobStateRunning) {
        return String::new();
    }

    let delta_minutes = (((now_ms - time_ms) as f64) / 1000.0 / 60.0).floor() as i64;
    if delta_minutes < 1 {
        // NOTE(port): i18n("now")
        return String::from("now");
    }

    // Received less than an hour ago, show relative minutes
    if delta_minutes < 60 {
        // NOTE(port): i18nc("Notification was added minutes ago, keep short", "%1m ago", deltaMinutes)
        return format!("{}m ago", delta_minutes);
    }

    // Received less than a day ago, show time, 22 hours so the time isn't as ambiguous between today and yesterday
    if delta_minutes < 60 * 22 {
        // NOTE(port): Qt.formatTime(time, Qt.locale().timeFormat(ShortFormat).replace(/.ss?/i, ""))
        // approximated in UTC HH:MM without an external timezone/locale crate.
        return format_short_time_utc(time_ms);
    }

    // Otherwise show relative date (Yesterday, "Last Sunday", or just date if too far in the past)
    // NOTE(port): KCoreAddons.Format.formatRelativeDate(time, ShortFormat) approximated in UTC.
    format_relative_date_utc(time_ms, now_ms)
}

/// Generates the estimated remaining time string for a running job notification.
pub fn generate_notification_header_remaining_text(
    notification_type: NotificationType,
    job_state: JobState,
    job_details: Option<&JobDetails>,
) -> String {
    if notification_type != NotificationType::JobType || job_state != JobState::JobStateRunning {
        return String::new();
    }

    let Some(details) = job_details else {
        return String::new();
    };
    if !details.speed.is_finite() || details.speed <= 0.0 {
        return String::new();
    }

    if details.total_bytes <= details.processed_bytes {
        return String::new();
    }
    let remaining = (details.total_bytes - details.processed_bytes) as f64;

    let eta = remaining / details.speed;
    if eta < 0.5 {
        // Avoid showing "0 seconds remaining"
        return String::new();
    }

    if eta < 60.0 {
        // 1 minute
        // NOTE(port): i18nc("seconds remaining, keep short", "%1 s remaining", Math.round(eta))
        return format!("{} s remaining", eta.round() as i64);
    }
    if eta < 60.0 * 60.0 {
        // 1 hour
        // NOTE(port): i18nc("minutes remaining, keep short", "%1m remaining", Math.round(eta / 60))
        return format!("{}m remaining", (eta / 60.0).round() as i64);
    }
    if eta < 60.0 * 60.0 * 5.0 {
        // 5 hours max, if it takes even longer there's no real point in showing that
        // NOTE(port): i18nc("hours remaining, keep short", "%1h remaining", Math.round(eta / 60 / 60))
        return format!("{}h remaining", (eta / 60.0 / 60.0).round() as i64);
    }

    String::new()
}

fn current_epoch_ms() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_millis() as i64,
        Err(e) => -(e.duration().as_millis() as i64),
    }
}

fn format_short_time_utc(epoch_ms: i64) -> String {
    let total_secs = epoch_ms.div_euclid(1000);
    let secs_of_day = total_secs.rem_euclid(86_400);
    let hours = secs_of_day / 3_600;
    let minutes = (secs_of_day % 3_600) / 60;
    format!("{hours:02}:{minutes:02}")
}

fn format_relative_date_utc(time_ms: i64, now_ms: i64) -> String {
    let time_days = time_ms.div_euclid(86_400_000);
    let now_days = now_ms.div_euclid(86_400_000);
    let days_ago = now_days - time_days;

    match days_ago {
        0 => String::from("Today"),
        1 => String::from("Yesterday"),
        -1 => String::from("Tomorrow"),
        2..=6 => format!("Last {}", weekday_name_from_epoch_days(time_days)),
        _ => {
            let (year, month, day) = civil_from_days(time_days);
            format!("{year:04}-{month:02}-{day:02}")
        }
    }
}

fn weekday_name_from_epoch_days(days: i64) -> &'static str {
    // 1970-01-01 was a Thursday (index 4 when Sunday = 0).
    match (days + 4).rem_euclid(7) {
        0 => "Sunday",
        1 => "Monday",
        2 => "Tuesday",
        3 => "Wednesday",
        4 => "Thursday",
        5 => "Friday",
        _ => "Saturday",
    }
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    (year, m as u32, d as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heading_text_handles_jobs_and_app_name_dedup() {
        let paused = NotificationItem {
            notification_type: NotificationType::JobType,
            job_state: JobState::JobStateSuspended,
            job_error: 0,
            summary: String::from("Copying"),
            application_name: String::from("Dolphin"),
        };
        assert_eq!(
            determine_notification_heading_text(&paused),
            "Copying (Paused)"
        );

        let failed_no_summary = NotificationItem {
            notification_type: NotificationType::JobType,
            job_state: JobState::JobStateStopped,
            job_error: 1,
            summary: String::new(),
            application_name: String::from("Dolphin"),
        };
        assert_eq!(
            determine_notification_heading_text(&failed_no_summary),
            "Job Failed"
        );

        let finished = NotificationItem {
            notification_type: NotificationType::JobType,
            job_state: JobState::JobStateStopped,
            job_error: 0,
            summary: String::from("Downloading"),
            application_name: String::from("Browser"),
        };
        assert_eq!(
            determine_notification_heading_text(&finished),
            "Downloading (Finished)"
        );

        let duplicate_summary = NotificationItem {
            notification_type: NotificationType::Notification,
            job_state: JobState::JobStateNil,
            job_error: 0,
            summary: String::from("  Signal "),
            application_name: String::from("signal"),
        };
        assert_eq!(determine_notification_heading_text(&duplicate_summary), "");
    }

    #[test]
    fn ago_text_formats_ranges() {
        let now_ms = 1_700_000_000_000_i64;
        assert_eq!(
            generate_notification_header_ago_text_at(
                Some(&NotificationTime::invalid()),
                None,
                now_ms
            ),
            ""
        );
        assert_eq!(
            generate_notification_header_ago_text_at(
                Some(&NotificationTime::from_epoch_ms(now_ms - 10_000)),
                Some(JobState::JobStateRunning),
                now_ms
            ),
            ""
        );
        assert_eq!(
            generate_notification_header_ago_text_at(
                Some(&NotificationTime::from_epoch_ms(now_ms - 30_000)),
                None,
                now_ms
            ),
            "now"
        );
        assert_eq!(
            generate_notification_header_ago_text_at(
                Some(&NotificationTime::from_epoch_ms(now_ms - 5 * 60_000)),
                None,
                now_ms
            ),
            "5m ago"
        );
    }

    #[test]
    fn remaining_text_formats_eta() {
        let details = JobDetails {
            speed: 100.0,
            total_bytes: 1_000,
            processed_bytes: 500,
        };
        assert_eq!(
            generate_notification_header_remaining_text(
                NotificationType::JobType,
                JobState::JobStateRunning,
                Some(&details),
            ),
            "5 s remaining"
        );
        assert_eq!(
            generate_notification_header_remaining_text(
                NotificationType::Notification,
                JobState::JobStateRunning,
                Some(&details),
            ),
            ""
        );
    }
}
