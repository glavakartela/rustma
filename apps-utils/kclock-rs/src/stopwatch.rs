// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::time::Instant;

#[derive(Clone, Debug)]
pub struct LapRecord {
    pub number: usize,
    pub split_ms: u64,
    pub total_ms: u64,
}

#[derive(Default, Debug)]
pub struct StopwatchState {
    pub running: bool,
    pub accumulated_ms: u64,
    pub started_at: Option<Instant>,
    pub laps: Vec<LapRecord>,
}

impl StopwatchState {
    pub fn elapsed_ms(&self) -> u64 {
        let extra = self
            .started_at
            .map(|t| t.elapsed().as_millis() as u64)
            .unwrap_or(0);
        self.accumulated_ms + extra
    }

    pub fn toggle(&mut self) {
        if self.running {
            self.accumulated_ms = self.elapsed_ms();
            self.started_at = None;
            self.running = false;
        } else {
            self.started_at = Some(Instant::now());
            self.running = true;
        }
    }

    pub fn reset(&mut self) {
        self.running = false;
        self.accumulated_ms = 0;
        self.started_at = None;
        self.laps.clear();
    }

    pub fn record_lap(&mut self) {
        let total = self.elapsed_ms();
        if total == 0 && !self.running {
            return;
        }
        let prev_total = self.laps.first().map(|l| l.total_ms).unwrap_or(0);
        let split = total.saturating_sub(prev_total);
        let number = self.laps.len() + 1;
        // Newest lap at the top (index 0), matching KClock StopwatchModel.
        self.laps.insert(
            0,
            LapRecord {
                number,
                split_ms: split,
                total_ms: total,
            },
        );
    }

    pub fn best_worst_split(&self) -> (Option<u64>, Option<u64>) {
        if self.laps.len() < 2 {
            return (None, None);
        }
        let min = self.laps.iter().map(|l| l.split_ms).min();
        let max = self.laps.iter().map(|l| l.split_ms).max();
        (min, max)
    }
}

pub fn format_stopwatch(ms: u64) -> String {
    let (main, cs) = format_stopwatch_parts(ms);
    format!("{main}{cs}")
}

/// Splits stopwatch display into `(main_with_dot, centiseconds)` matching KClock ClockDisplay.qml.
pub fn format_stopwatch_parts(ms: u64) -> (String, String) {
    let cs = (ms / 10) % 100;
    let total_secs = ms / 1000;
    let secs = total_secs % 60;
    let mins = (total_secs / 60) % 60;
    let hours = total_secs / 3600;
    let main = if hours > 0 {
        format!("{hours:02}:{mins:02}:{secs:02}.")
    } else {
        format!("{mins:02}:{secs:02}.")
    };
    (main, format!("{cs:02}"))
}
