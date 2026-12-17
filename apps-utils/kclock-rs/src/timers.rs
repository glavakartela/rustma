// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

use rustma_utils_common::storage;
use serde::{Deserialize, Serialize};
use std::time::Instant;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedTimer {
    pub id: u64,
    pub label: String,
    pub total_secs: u64,
}

#[derive(Clone, Debug)]
pub struct TimerEntry {
    pub id: u64,
    pub label: String,
    pub total_secs: u64,
    pub remaining_ms: u64,
    pub running: bool,
    pub ringing: bool,
    pub last_tick: Option<Instant>,
}

impl TimerEntry {
    pub fn new(id: u64, label: String, total_secs: u64, start_immediately: bool) -> Self {
        let total = total_secs.max(1);
        Self {
            id,
            label,
            total_secs: total,
            remaining_ms: total * 1000,
            running: start_immediately,
            ringing: false,
            last_tick: if start_immediately {
                Some(Instant::now())
            } else {
                None
            },
        }
    }

    pub fn toggle(&mut self) {
        if self.ringing {
            self.reset();
            return;
        }
        if self.running {
            self.tick();
            self.running = false;
            self.last_tick = None;
        } else {
            if self.remaining_ms == 0 {
                self.remaining_ms = self.total_secs * 1000;
            }
            self.running = true;
            self.last_tick = Some(Instant::now());
        }
    }

    pub fn add_minute(&mut self) {
        self.total_secs += 60;
        self.remaining_ms += 60_000;
        if self.ringing {
            self.ringing = false;
            self.running = true;
            self.last_tick = Some(Instant::now());
        }
    }

    pub fn reset(&mut self) {
        self.remaining_ms = self.total_secs * 1000;
        self.running = false;
        self.ringing = false;
        self.last_tick = None;
    }

    /// Advances the timer; returns `true` if it just hit zero this tick.
    pub fn tick(&mut self) -> bool {
        if !self.running {
            return false;
        }
        let now = Instant::now();
        let elapsed = self
            .last_tick
            .map(|t| now.saturating_duration_since(t).as_millis() as u64)
            .unwrap_or(0);
        self.last_tick = Some(now);
        if elapsed >= self.remaining_ms {
            self.remaining_ms = 0;
            self.running = false;
            self.last_tick = None;
            self.ringing = true;
            true
        } else {
            self.remaining_ms -= elapsed;
            false
        }
    }

    pub fn formatted_remaining(&self) -> String {
        let secs = self.remaining_ms.div_ceil(1000);
        format_hms(secs)
    }

    pub fn formatted_total(&self) -> String {
        format_hms(self.total_secs)
    }

    pub fn progress(&self) -> f32 {
        let total_ms = (self.total_secs * 1000).max(1) as f32;
        (self.remaining_ms as f32 / total_ms).clamp(0.0, 1.0)
    }
}

pub fn format_hms(total_secs: u64) -> String {
    let h = total_secs / 3600;
    let m = (total_secs % 3600) / 60;
    let s = total_secs % 60;
    if h > 0 {
        format!("{h:02}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

pub fn load_timers() -> Vec<TimerEntry> {
    storage::load_json::<Vec<SavedTimer>>("timers.json")
        .unwrap_or_default()
        .into_iter()
        .map(|s| TimerEntry::new(s.id, s.label, s.total_secs, false))
        .collect()
}

pub fn save_timers(timers: &[TimerEntry]) {
    let saved: Vec<SavedTimer> = timers
        .iter()
        .map(|t| SavedTimer {
            id: t.id,
            label: t.label.clone(),
            total_secs: t.total_secs,
        })
        .collect();
    storage::save_json("timers.json", &saved);
}
