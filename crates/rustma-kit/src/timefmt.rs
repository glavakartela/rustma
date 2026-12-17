// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Safe, timezone-aware local time conversion and formatting using `libc::tzset()`
//! and `libc::localtime_r()`.
//!
//! Always refreshes process timezone rules via `tzset()` before calling `localtime_r()`
//! so live timezone updates (e.g. `timedatectl set-timezone`) take effect immediately
//! without restarting long-running shell or app processes.

use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

/// Serializes `tzset()` + `localtime_r()` calls so concurrent threads do not race
/// against glibc's global timezone state.
static TZ_MUTEX: Mutex<()> = Mutex::new(());

extern "C" {
    fn tzset();
}

/// Broken-down local calendar time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalTime {
    pub year: i32,
    /// 1..=12
    pub month: u32,
    /// 1..=31
    pub day: u32,
    /// 0..=23
    pub hour: u32,
    /// 0..=59
    pub minute: u32,
    /// 0..=60 (may be 60 on a leap second)
    pub second: u32,
    /// 0 = Sunday ..= 6 = Saturday
    pub weekday: u32,
}

const WEEKDAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

const MONTHS_SHORT: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Returns the current UNIX timestamp in seconds.
pub fn now_unix_secs() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(e) => -(e.duration().as_secs() as i64),
    }
}

/// Converts UNIX epoch seconds to broken-down local time.
///
/// Calls `libc::tzset()` before `libc::localtime_r()` and returns `None` if
/// `localtime_r()` returns a null pointer (e.g. out-of-range timestamp).
pub fn local_tm(secs: i64) -> Option<LocalTime> {
    let t = libc::time_t::try_from(secs).ok()?;
    let _guard = TZ_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let res = unsafe {
        tzset();
        libc::localtime_r(&t, &mut tm)
    };
    if res.is_null() {
        return None;
    }

    let year = tm.tm_year.checked_add(1900)?;
    let month = u32::try_from(tm.tm_mon + 1).ok()?;
    let day = u32::try_from(tm.tm_mday).ok()?;
    let hour = u32::try_from(tm.tm_hour).ok()?;
    let minute = u32::try_from(tm.tm_min).ok()?;
    let second = u32::try_from(tm.tm_sec).ok()?;
    let weekday = u32::try_from(tm.tm_wday).ok()?;

    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || weekday > 6 {
        return None;
    }

    Some(LocalTime {
        year,
        month,
        day,
        hour,
        minute,
        second,
        weekday,
    })
}

/// Returns the current local time.
pub fn now_local() -> Option<LocalTime> {
    local_tm(now_unix_secs())
}

/// Formats UNIX epoch seconds as `HH:MM` (24-hour) or `H:MM AM/PM` (12-hour).
pub fn format_hm(secs: i64, use_24h: bool) -> String {
    let Some(lt) = local_tm(secs) else {
        return "--:--".to_string();
    };
    if use_24h {
        format!("{:02}:{:02}", lt.hour, lt.minute)
    } else {
        let suffix = if lt.hour >= 12 { "PM" } else { "AM" };
        let hour12 = match lt.hour % 12 {
            0 => 12,
            h => h,
        };
        format!("{hour12}:{:02} {suffix}", lt.minute)
    }
}

/// Formats UNIX epoch seconds as `HH:MM:SS` (24-hour).
pub fn format_hms(secs: i64) -> String {
    let Some(lt) = local_tm(secs) else {
        return "--:--:--".to_string();
    };
    format!("{:02}:{:02}:{:02}", lt.hour, lt.minute, lt.second)
}

/// Formats the current local time as `HH:MM` (24-hour) or `H:MM AM/PM` (12-hour).
pub fn format_now_hm(use_24h: bool) -> String {
    format_hm(now_unix_secs(), use_24h)
}

/// Formats UNIX epoch seconds as a long date, e.g. `Thursday, 17 Dec`.
pub fn format_date_long(secs: i64) -> String {
    let Some(lt) = local_tm(secs) else {
        return String::new();
    };
    let wd = WEEKDAYS.get(lt.weekday as usize).copied().unwrap_or("");
    let mon = MONTHS_SHORT
        .get((lt.month - 1) as usize)
        .copied()
        .unwrap_or("");
    format!("{wd}, {} {mon}", lt.day)
}

/// Formats UNIX epoch seconds as `YYYY-MM-DD HH:MM`, e.g. `2026-12-17 14:30`.
pub fn format_ymd_hm(secs: i64) -> String {
    let Some(lt) = local_tm(secs) else {
        return "---- -- -- --:--".to_string();
    };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        lt.year, lt.month, lt.day, lt.hour, lt.minute
    )
}

/// Formats UNIX epoch seconds as compact `YYYYMMDD-HHMMSS`, e.g. `20261217-143000`.
pub fn format_ymd_hms_compact(secs: i64) -> String {
    let Some(lt) = local_tm(secs) else {
        return "00000000-000000".to_string();
    };
    format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}",
        lt.year, lt.month, lt.day, lt.hour, lt.minute, lt.second
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// Serializes tests that mutate process-wide `TZ`.
    static ENV_TEST_LOCK: Mutex<()> = Mutex::new(());

    struct TzGuard {
        prev: Option<String>,
    }

    impl TzGuard {
        fn set(tz: &str) -> Self {
            let prev = std::env::var("TZ").ok();
            std::env::set_var("TZ", tz);
            Self { prev }
        }
    }

    impl Drop for TzGuard {
        fn drop(&mut self) {
            match &self.prev {
                Some(v) => std::env::set_var("TZ", v),
                None => std::env::remove_var("TZ"),
            }
            let _guard = TZ_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
            unsafe {
                tzset();
            }
        }
    }

    // 2026-12-17 14:30:05 UTC (Thursday)
    // Days from 1970-01-01 to 2026-12-17:
    // 56 years (1970..2026) = 56 * 365 + 14 leap years (1972..=2024) = 20454 days
    // 2026 is not a leap year; days before Dec 17:
    // Jan(31)+Feb(28)+Mar(31)+Apr(30)+May(31)+Jun(30)+Jul(31)+Aug(31)+Sep(30)+Oct(31)+Nov(30)+16 = 350
    // Total days = 20804 => 20804 * 86400 = 1_797_465_600
    // + 14*3600 (50400) + 30*60 (1800) + 5 = 1_797_517_805
    const SAMPLE_UTC_SECS: i64 = 1_797_517_805;

    #[test]
    fn local_tm_and_formatters_in_utc() {
        let _lock = ENV_TEST_LOCK.lock().unwrap();
        let _tz = TzGuard::set("UTC");

        let lt = local_tm(SAMPLE_UTC_SECS).expect("valid timestamp");
        assert_eq!(
            lt,
            LocalTime {
                year: 2026,
                month: 12,
                day: 17,
                hour: 14,
                minute: 30,
                second: 5,
                weekday: 4, // Thursday
            }
        );

        assert_eq!(format_hm(SAMPLE_UTC_SECS, true), "14:30");
        assert_eq!(format_hm(SAMPLE_UTC_SECS, false), "2:30 PM");
        assert_eq!(format_hms(SAMPLE_UTC_SECS), "14:30:05");
        assert_eq!(format_date_long(SAMPLE_UTC_SECS), "Thursday, 17 Dec");
        assert_eq!(format_ymd_hm(SAMPLE_UTC_SECS), "2026-12-17 14:30");
        assert_eq!(format_ymd_hms_compact(SAMPLE_UTC_SECS), "20261217-143005");

        // Midnight and noon 12-hour edge cases
        let midnight = 1_797_465_600; // 2026-12-17 00:00:00 UTC
        let noon = midnight + 12 * 3600;
        assert_eq!(format_hm(midnight, false), "12:00 AM");
        assert_eq!(format_hm(noon, false), "12:00 PM");
    }

    #[test]
    fn timezone_change_updates_immediately_in_same_process() {
        let _lock = ENV_TEST_LOCK.lock().unwrap();
        let _tz = TzGuard::set("UTC");

        assert_eq!(format_hm(SAMPLE_UTC_SECS, true), "14:30");
        assert_eq!(format_ymd_hm(SAMPLE_UTC_SECS), "2026-12-17 14:30");

        // Switch timezone in the same process: Europe/Kyiv is UTC+2 in December.
        std::env::set_var("TZ", "Europe/Kyiv");
        let kyiv = local_tm(SAMPLE_UTC_SECS).expect("valid Kyiv timestamp");
        assert_eq!(kyiv.year, 2026);
        assert_eq!(kyiv.month, 12);
        assert_eq!(kyiv.day, 17);
        assert_eq!(kyiv.hour, 16);
        assert_eq!(kyiv.minute, 30);
        assert_eq!(format_hm(SAMPLE_UTC_SECS, true), "16:30");
        assert_eq!(format_ymd_hm(SAMPLE_UTC_SECS), "2026-12-17 16:30");

        // Switch back to UTC and verify immediate update again.
        std::env::set_var("TZ", "UTC");
        assert_eq!(format_hm(SAMPLE_UTC_SECS, true), "14:30");
    }

    #[test]
    fn extreme_timestamp_returns_safe_fallback_not_1900() {
        let _lock = ENV_TEST_LOCK.lock().unwrap();
        let _tz = TzGuard::set("UTC");

        assert_eq!(local_tm(i64::MAX), None);
        assert_eq!(format_hm(i64::MAX, true), "--:--");
        assert_eq!(format_hms(i64::MAX), "--:--:--");
        assert_eq!(format_ymd_hm(i64::MAX), "---- -- -- --:--");
        assert_eq!(format_ymd_hms_compact(i64::MAX), "00000000-000000");
        assert_eq!(format_date_long(i64::MAX), "");
    }

    #[test]
    fn now_local_returns_sane_year() {
        let lt = now_local().expect("current time should succeed");
        assert!(lt.year >= 2024);
        assert!(!format_now_hm(true).contains("--"));
    }
}
