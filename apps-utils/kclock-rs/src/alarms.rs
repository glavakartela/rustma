// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

use chrono::{Datelike, Local, Timelike};
use rustma_utils_common::storage;
use serde::{Deserialize, Serialize};

/// Bitmask for days of week: bit 0 = Mon, 1 = Tue, ..., 6 = Sun.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AlarmEntry {
    pub id: u64,
    pub hour: u8,
    pub minute: u8,
    pub label: String,
    pub days_mask: u8,
    pub enabled: bool,
    #[serde(skip)]
    pub last_fired_minute: Option<(i32, u32, u32, u32)>, // (year, ordinal, hour, min)
    #[serde(skip)]
    pub snooze_until_epoch: Option<i64>,
}

impl AlarmEntry {
    pub fn formatted_time(&self) -> String {
        format!("{:02}:{:02}", self.hour % 24, self.minute % 60)
    }

    pub fn repeat_summary(&self) -> String {
        if self.days_mask == 0 {
            return "Only once".to_string();
        }
        if self.days_mask == 0b111_1111 {
            return "Every day".to_string();
        }
        if self.days_mask == 0b001_1111 {
            return "Weekdays".to_string();
        }
        if self.days_mask == 0b110_0000 {
            return "Weekends".to_string();
        }
        const NAMES: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
        let parts: Vec<&str> = NAMES
            .iter()
            .enumerate()
            .filter(|(i, _)| (self.days_mask & (1 << i)) != 0)
            .map(|(_, &name)| name)
            .collect();
        parts.join(", ")
    }

    pub fn subtitle(&self) -> String {
        let rep = self.repeat_summary();
        if self.label.trim().is_empty() {
            rep
        } else {
            format!("{} · {}", self.label.trim(), rep)
        }
    }

    pub fn should_fire_now(&mut self) -> bool {
        if !self.enabled {
            return false;
        }
        let now = Local::now();
        let now_ts = now.timestamp();
        if let Some(snooze_ts) = self.snooze_until_epoch {
            if now_ts >= snooze_ts {
                self.snooze_until_epoch = None;
                return true;
            }
            return false;
        }

        let key = (now.year(), now.ordinal(), now.hour(), now.minute());
        if self.last_fired_minute == Some(key) {
            return false;
        }

        if now.hour() as u8 == self.hour && now.minute() as u8 == self.minute && now.second() < 5 {
            let wd_bit = 1u8 << now.weekday().num_days_from_monday();
            let day_ok = self.days_mask == 0 || (self.days_mask & wd_bit) != 0;
            if day_ok {
                self.last_fired_minute = Some(key);
                if self.days_mask == 0 {
                    self.enabled = false;
                }
                return true;
            }
        }
        false
    }
}

pub fn load_alarms() -> Vec<AlarmEntry> {
    storage::load_json::<Vec<AlarmEntry>>("alarms.json").unwrap_or_default()
}

pub fn save_alarms(alarms: &[AlarmEntry]) {
    storage::save_json("alarms.json", &alarms);
}
