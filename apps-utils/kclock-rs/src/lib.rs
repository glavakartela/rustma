// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

mod alarms;
mod stopwatch;
mod timers;
mod world_clocks;

use chrono::{Local, Utc};
use rustma_utils_common::{icons, snapshot};
use slint::{ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::path::Path;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::time::Duration;

fn trigger_desktop_alert(title: &str, body: &str) {
    let _ = Command::new("notify-send")
        .args(["-a", "Clock", "-i", "clock", "-u", "critical", title, body])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();

    const SOUND_PATH: &str = "/usr/share/sounds/freedesktop/stereo/alarm-clock-elapsed.oga";
    if Path::new(SOUND_PATH).exists() {
        let _ = Command::new("paplay")
            .arg(SOUND_PATH)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}

slint::include_modules!();

#[derive(Clone, Debug)]
enum RingSource {
    Alarm(u64),
    Timer(u64),
}

struct AppState {
    world_cities: Vec<world_clocks::WorldCity>,
    timers: Vec<timers::TimerEntry>,
    next_timer_id: u64,
    stopwatch: stopwatch::StopwatchState,
    alarms: Vec<alarms::AlarmEntry>,
    next_alarm_id: u64,
    ringing: Option<(RingSource, String, String)>,
}

fn format_offset_label(mins: i32) -> String {
    let sign = if mins >= 0 { "+" } else { "-" };
    let abs_m = mins.abs();
    if abs_m % 60 == 0 {
        format!("UTC{sign}{}", abs_m / 60)
    } else {
        format!("UTC{sign}{}:{:02}", abs_m / 60, abs_m % 60)
    }
}

fn sync_time_ui(ui: &MainWindow, state: &AppState) {
    let local = Local::now();
    let utc = Utc::now();
    ui.set_current_time(local.format("%H:%M:%S").to_string().into());
    ui.set_current_date(local.format("%A, %B %e, %Y").to_string().replace("  ", " ").into());
    ui.set_timezone_label(world_clocks::local_tz_label().into());

    let items: Vec<WorldClockItem> = state
        .world_cities
        .iter()
        .map(|c| {
            let (time_text, subtitle) = world_clocks::format_city_time(c, utc, local);
            WorldClockItem {
                id: c.id.clone().into(),
                city: c.city.clone().into(),
                region: c.region.clone().into(),
                time_text: time_text.into(),
                subtitle: subtitle.into(),
            }
        })
        .collect();
    ui.set_world_clocks(ModelRc::new(VecModel::from(items)));
}

fn sync_city_options(ui: &MainWindow, state: &AppState, query: &str) {
    let q = query.trim().to_ascii_lowercase();
    let opts: Vec<CityOption> = world_clocks::catalog()
        .into_iter()
        .filter(|c| {
            q.is_empty()
                || c.city.to_ascii_lowercase().contains(&q)
                || c.region.to_ascii_lowercase().contains(&q)
        })
        .map(|c| {
            let added = state.world_cities.iter().any(|w| w.id == c.id);
            CityOption {
                id: c.id.into(),
                city: c.city.into(),
                region: c.region.into(),
                offset_label: format_offset_label(c.utc_offset_mins).into(),
                already_added: added,
            }
        })
        .collect();
    ui.set_city_options(ModelRc::new(VecModel::from(opts)));
}

fn sync_timers_ui(ui: &MainWindow, state: &AppState) {
    let items: Vec<TimerItem> = state
        .timers
        .iter()
        .map(|t| TimerItem {
            id: t.id as i32,
            label: t.label.clone().into(),
            remaining_text: t.formatted_remaining().into(),
            total_text: t.formatted_total().into(),
            progress: t.progress(),
            running: t.running,
            ringing: t.ringing,
        })
        .collect();
    ui.set_timers(ModelRc::new(VecModel::from(items)));
}

fn sync_stopwatch_ui(ui: &MainWindow, state: &AppState) {
    let ms = state.stopwatch.elapsed_ms();
    let (main_part, cs_part) = stopwatch::format_stopwatch_parts(ms);
    ui.set_stopwatch_main(main_part.into());
    ui.set_stopwatch_cs(cs_part.into());
    ui.set_stopwatch_running(state.stopwatch.running);
    ui.set_stopwatch_paused(!state.stopwatch.running && ms > 0);

    let (best, worst) = state.stopwatch.best_worst_split();
    let laps: Vec<LapItem> = state
        .stopwatch
        .laps
        .iter()
        .map(|l| LapItem {
            number: l.number as i32,
            split_text: stopwatch::format_stopwatch(l.split_ms).into(),
            total_text: stopwatch::format_stopwatch(l.total_ms).into(),
            is_best: best == Some(l.split_ms),
            is_worst: worst == Some(l.split_ms) && best != worst,
        })
        .collect();
    ui.set_stopwatch_laps(ModelRc::new(VecModel::from(laps)));
}

fn sync_alarms_ui(ui: &MainWindow, state: &AppState) {
    let items: Vec<AlarmItem> = state
        .alarms
        .iter()
        .map(|a| AlarmItem {
            id: a.id as i32,
            time_text: a.formatted_time().into(),
            label: a.label.clone().into(),
            subtitle: a.subtitle().into(),
            hour: a.hour as i32,
            minute: a.minute as i32,
            days_mask: a.days_mask as i32,
            enabled: a.enabled,
        })
        .collect();
    ui.set_alarms(ModelRc::new(VecModel::from(items)));
}

fn sync_ringing_ui(ui: &MainWindow, state: &AppState) {
    if let Some((src, title, sub)) = &state.ringing {
        ui.set_ringing_active(true);
        ui.set_ringing_title(title.clone().into());
        ui.set_ringing_subtitle(sub.clone().into());
        ui.set_ringing_is_alarm(matches!(src, RingSource::Alarm(_)));
    } else {
        ui.set_ringing_active(false);
    }
}

pub fn run_with_args(_args: &[String]) -> i32 {
    snapshot::install_headless_if_requested();

    let ui = MainWindow::new().expect("failed to create MainWindow");

    // Load crisp 3x HiDPI Breeze Dark icons (razor-sharp at 1x, 2x, and 3x phone DPI)
    ui.set_icon_clock(icons::breeze_icon("clock", 66));
    ui.set_icon_timers(icons::breeze_icon("player-time", 66));
    ui.set_icon_timers_lg(icons::breeze_icon("player-time", 144));
    ui.set_icon_stopwatch(icons::breeze_icon("chronometer", 66));
    ui.set_icon_alarms(icons::breeze_icon("notifications", 66));
    ui.set_icon_alarms_lg(icons::breeze_icon("notifications", 144));
    ui.set_icon_add(icons::breeze_icon("list-add", 60));
    ui.set_icon_edit(icons::breeze_icon("edit-entry", 60));
    ui.set_icon_delete(icons::breeze_icon("edit-delete", 60));
    ui.set_icon_play(icons::breeze_icon("chronometer-start", 48));
    ui.set_icon_pause(icons::breeze_icon("chronometer-pause", 48));
    ui.set_icon_reset(icons::breeze_icon("chronometer-reset", 48));
    ui.set_icon_lap(icons::breeze_icon("chronometer-lap", 48));
    ui.set_icon_globe(icons::breeze_icon("globe", 220));
    ui.set_icon_close(icons::breeze_icon("window-close", 60));
    ui.set_icon_flag(icons::breeze_icon("flag", 48));

    let loaded_timers = timers::load_timers();
    let next_timer_id = loaded_timers.iter().map(|t| t.id).max().unwrap_or(0) + 1;
    let loaded_alarms = alarms::load_alarms();
    let next_alarm_id = loaded_alarms.iter().map(|a| a.id).max().unwrap_or(0) + 1;

    let mut initial_state = AppState {
        world_cities: world_clocks::load_saved(),
        timers: loaded_timers,
        next_timer_id,
        stopwatch: stopwatch::StopwatchState::default(),
        alarms: loaded_alarms,
        next_alarm_id,
        ringing: None,
    };

    // Optional env hook for headless visual verification of each tab
    if let Ok(tab) = std::env::var("RUSTMA_KCLOCK_TAB") {
        let idx = match tab.to_ascii_lowercase().as_str() {
            "time" | "0" => 0,
            "timers" | "1" => 1,
            "stopwatch" | "2" => 2,
            "alarms" | "3" => 3,
            _ => 0,
        };
        ui.set_active_tab(idx);
    }
    if std::env::var_os("RUSTMA_KCLOCK_DEMO_LAPS").is_some() {
        initial_state.stopwatch.accumulated_ms = 42_370;
        initial_state.stopwatch.laps = vec![
            stopwatch::LapRecord { number: 3, split_ms: 12_850, total_ms: 42_370 },
            stopwatch::LapRecord { number: 2, split_ms: 15_920, total_ms: 29_520 },
            stopwatch::LapRecord { number: 1, split_ms: 13_600, total_ms: 13_600 },
        ];
    }
    if std::env::var_os("RUSTMA_KCLOCK_DEBUG_SAMPLE").is_some() {
        let all = world_clocks::catalog();
        initial_state.world_cities = ["london", "tokyo"]
            .iter()
            .filter_map(|id| all.iter().find(|c| c.id == *id).cloned())
            .collect();
        initial_state.timers = vec![
            timers::TimerEntry::new(1, "Tea".to_string(), 5 * 60, false),
            timers::TimerEntry::new(2, "Pomodoro".to_string(), 25 * 60, false),
        ];
        initial_state.alarms = vec![
            alarms::AlarmEntry {
                id: 1,
                hour: 7,
                minute: 30,
                label: "Wake up".to_string(),
                days_mask: 0b001_1111,
                enabled: true,
                last_fired_minute: None,
                snooze_until_epoch: None,
            },
            alarms::AlarmEntry {
                id: 2,
                hour: 9,
                minute: 0,
                label: "Weekend".to_string(),
                days_mask: 0b110_0000,
                enabled: false,
                last_fired_minute: None,
                snooze_until_epoch: None,
            },
        ];
    }

    let state = Rc::new(RefCell::new(initial_state));

    {
        let s = state.borrow();
        sync_time_ui(&ui, &s);
        sync_city_options(&ui, &s, "");
        sync_timers_ui(&ui, &s);
        sync_stopwatch_ui(&ui, &s);
        sync_alarms_ui(&ui, &s);
        sync_ringing_ui(&ui, &s);
    }

    // World Clock callbacks
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_city_search_changed(move |q: SharedString| {
            if let Some(ui) = weak.upgrade() {
                sync_city_options(&ui, &st.borrow(), &q);
            }
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_add_world_city(move |id: SharedString| {
            let mut s = st.borrow_mut();
            if !s.world_cities.iter().any(|c| c.id == id.as_str()) {
                if let Some(city) = world_clocks::catalog().into_iter().find(|c| c.id == id.as_str()) {
                    s.world_cities.push(city);
                    world_clocks::save(&s.world_cities);
                }
            }
            if let Some(ui) = weak.upgrade() {
                sync_time_ui(&ui, &s);
                sync_city_options(&ui, &s, &ui.get_city_search());
            }
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_remove_world_city(move |id: SharedString| {
            let mut s = st.borrow_mut();
            s.world_cities.retain(|c| c.id != id.as_str());
            world_clocks::save(&s.world_cities);
            if let Some(ui) = weak.upgrade() {
                sync_time_ui(&ui, &s);
                sync_city_options(&ui, &s, &ui.get_city_search());
            }
        });
    }

    // Timer callbacks
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_add_preset_timer(move |secs, label| {
            let mut s = st.borrow_mut();
            let id = s.next_timer_id;
            s.next_timer_id += 1;
            s.timers.insert(0, timers::TimerEntry::new(id, label.to_string(), secs.max(1) as u64, true));
            timers::save_timers(&s.timers);
            if let Some(ui) = weak.upgrade() {
                sync_timers_ui(&ui, &s);
            }
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_create_custom_timer(move |h, m, sec, label| {
            let total = (h.max(0) as u64) * 3600 + (m.max(0) as u64) * 60 + (sec.max(0) as u64);
            let total = total.max(1);
            let name = if label.trim().is_empty() {
                format!("{} Timer", timers::format_hms(total))
            } else {
                label.trim().to_string()
            };
            let mut s = st.borrow_mut();
            let id = s.next_timer_id;
            s.next_timer_id += 1;
            s.timers.insert(0, timers::TimerEntry::new(id, name, total, true));
            timers::save_timers(&s.timers);
            if let Some(ui) = weak.upgrade() {
                sync_timers_ui(&ui, &s);
            }
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_toggle_timer(move |id| {
            let mut s = st.borrow_mut();
            if let Some(t) = s.timers.iter_mut().find(|t| t.id == id as u64) {
                t.toggle();
            }
            if matches!(s.ringing, Some((RingSource::Timer(tid), _, _)) if tid == id as u64) {
                s.ringing = None;
            }
            if let Some(ui) = weak.upgrade() {
                sync_timers_ui(&ui, &s);
                sync_ringing_ui(&ui, &s);
            }
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_add_timer_minute(move |id| {
            let mut s = st.borrow_mut();
            if let Some(t) = s.timers.iter_mut().find(|t| t.id == id as u64) {
                t.add_minute();
            }
            if matches!(s.ringing, Some((RingSource::Timer(tid), _, _)) if tid == id as u64) {
                s.ringing = None;
            }
            timers::save_timers(&s.timers);
            if let Some(ui) = weak.upgrade() {
                sync_timers_ui(&ui, &s);
                sync_ringing_ui(&ui, &s);
            }
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_reset_timer(move |id| {
            let mut s = st.borrow_mut();
            if let Some(t) = s.timers.iter_mut().find(|t| t.id == id as u64) {
                t.reset();
            }
            if matches!(s.ringing, Some((RingSource::Timer(tid), _, _)) if tid == id as u64) {
                s.ringing = None;
            }
            if let Some(ui) = weak.upgrade() {
                sync_timers_ui(&ui, &s);
                sync_ringing_ui(&ui, &s);
            }
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_delete_timer(move |id| {
            let mut s = st.borrow_mut();
            s.timers.retain(|t| t.id != id as u64);
            if matches!(s.ringing, Some((RingSource::Timer(tid), _, _)) if tid == id as u64) {
                s.ringing = None;
            }
            timers::save_timers(&s.timers);
            if let Some(ui) = weak.upgrade() {
                sync_timers_ui(&ui, &s);
                sync_ringing_ui(&ui, &s);
            }
        });
    }

    // Stopwatch callbacks
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_stopwatch_toggle(move || {
            let mut s = st.borrow_mut();
            s.stopwatch.toggle();
            if let Some(ui) = weak.upgrade() {
                sync_stopwatch_ui(&ui, &s);
            }
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_stopwatch_lap(move || {
            let mut s = st.borrow_mut();
            s.stopwatch.record_lap();
            if let Some(ui) = weak.upgrade() {
                sync_stopwatch_ui(&ui, &s);
            }
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_stopwatch_reset(move || {
            let mut s = st.borrow_mut();
            s.stopwatch.reset();
            if let Some(ui) = weak.upgrade() {
                sync_stopwatch_ui(&ui, &s);
            }
        });
    }

    // Alarms callbacks
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_toggle_alarm(move |id| {
            let mut s = st.borrow_mut();
            if let Some(a) = s.alarms.iter_mut().find(|a| a.id == id as u64) {
                a.enabled = !a.enabled;
                a.snooze_until_epoch = None;
            }
            alarms::save_alarms(&s.alarms);
            if let Some(ui) = weak.upgrade() {
                sync_alarms_ui(&ui, &s);
            }
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_open_new_alarm(move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_editing_alarm_id(-1);
                ui.set_edit_alarm_hour(7);
                ui.set_edit_alarm_minute(30);
                ui.set_edit_alarm_label("".into());
                ui.set_edit_alarm_days(0b001_1111);
                ui.set_alarm_sheet_open(true);
            }
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_open_edit_alarm(move |id| {
            let s = st.borrow();
            if let Some(al) = s.alarms.iter().find(|a| a.id == id as u64) {
                if let Some(ui) = weak.upgrade() {
                    ui.set_editing_alarm_id(al.id as i32);
                    ui.set_edit_alarm_hour(al.hour as i32);
                    ui.set_edit_alarm_minute(al.minute as i32);
                    ui.set_edit_alarm_label(al.label.clone().into());
                    ui.set_edit_alarm_days(al.days_mask as i32);
                    ui.set_alarm_sheet_open(true);
                }
            }
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_toggle_edit_day(move |day_idx| {
            if let Some(ui) = weak.upgrade() {
                let mask = ui.get_edit_alarm_days();
                ui.set_edit_alarm_days(mask ^ (1 << day_idx));
            }
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_save_alarm(move |id, hour, minute, label, days_mask| {
            let mut s = st.borrow_mut();
            if id < 0 {
                let new_id = s.next_alarm_id;
                s.next_alarm_id += 1;
                s.alarms.push(alarms::AlarmEntry {
                    id: new_id,
                    hour: (hour.clamp(0, 23)) as u8,
                    minute: (minute.clamp(0, 59)) as u8,
                    label: label.trim().to_string(),
                    days_mask: (days_mask & 0x7f) as u8,
                    enabled: true,
                    last_fired_minute: None,
                    snooze_until_epoch: None,
                });
            } else if let Some(al) = s.alarms.iter_mut().find(|a| a.id == id as u64) {
                al.hour = (hour.clamp(0, 23)) as u8;
                al.minute = (minute.clamp(0, 59)) as u8;
                al.label = label.trim().to_string();
                al.days_mask = (days_mask & 0x7f) as u8;
                al.enabled = true;
                al.snooze_until_epoch = None;
            }
            s.alarms.sort_by_key(|a| (a.hour, a.minute));
            alarms::save_alarms(&s.alarms);
            if let Some(ui) = weak.upgrade() {
                sync_alarms_ui(&ui, &s);
            }
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_delete_alarm(move |id| {
            let mut s = st.borrow_mut();
            s.alarms.retain(|a| a.id != id as u64);
            alarms::save_alarms(&s.alarms);
            if let Some(ui) = weak.upgrade() {
                sync_alarms_ui(&ui, &s);
            }
        });
    }

    // Ringing banner callbacks
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_dismiss_ringing(move || {
            let mut s = st.borrow_mut();
            if let Some((RingSource::Timer(tid), _, _)) = s.ringing.take() {
                if let Some(t) = s.timers.iter_mut().find(|t| t.id == tid) {
                    t.reset();
                }
            }
            if let Some(ui) = weak.upgrade() {
                sync_timers_ui(&ui, &s);
                sync_ringing_ui(&ui, &s);
            }
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_snooze_ringing(move || {
            let mut s = st.borrow_mut();
            match s.ringing.take() {
                Some((RingSource::Alarm(aid), _, _)) => {
                    if let Some(a) = s.alarms.iter_mut().find(|a| a.id == aid) {
                        a.enabled = true;
                        a.snooze_until_epoch = Some(Local::now().timestamp() + 5 * 60);
                    }
                }
                Some((RingSource::Timer(tid), _, _)) => {
                    if let Some(t) = s.timers.iter_mut().find(|t| t.id == tid) {
                        t.add_minute();
                    }
                }
                None => {}
            }
            if let Some(ui) = weak.upgrade() {
                sync_timers_ui(&ui, &s);
                sync_alarms_ui(&ui, &s);
                sync_ringing_ui(&ui, &s);
            }
        });
    }

    // Fast 50ms tick for smooth stopwatch & active timers
    let fast_timer = slint::Timer::default();
    {
        let st = state.clone();
        let weak = ui.as_weak();
        fast_timer.start(slint::TimerMode::Repeated, Duration::from_millis(50), move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();

            if s.stopwatch.running {
                let (main_part, cs_part) = stopwatch::format_stopwatch_parts(s.stopwatch.elapsed_ms());
                ui.set_stopwatch_main(main_part.into());
                ui.set_stopwatch_cs(cs_part.into());
            }

            let mut timers_changed = false;
            let mut newly_rung: Option<(u64, String)> = None;
            for t in &mut s.timers {
                if t.running {
                    let hit_zero = t.tick();
                    timers_changed = true;
                    if hit_zero {
                        newly_rung = Some((t.id, t.label.clone()));
                    }
                }
            }
            if let Some((tid, label)) = newly_rung {
                let title = format!("Timer finished: {label}");
                let body = "Tap +1m to extend or Dismiss to stop";
                trigger_desktop_alert(&title, body);
                s.ringing = Some((
                    RingSource::Timer(tid),
                    title,
                    body.to_string(),
                ));
                sync_ringing_ui(&ui, &s);
            }
            if timers_changed {
                sync_timers_ui(&ui, &s);
            }
        });
    }

    // 1s wall-clock & alarm checker timer
    let clock_timer = slint::Timer::default();
    {
        let st = state.clone();
        let weak = ui.as_weak();
        clock_timer.start(slint::TimerMode::Repeated, Duration::from_secs(1), move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            sync_time_ui(&ui, &s);

            let mut fired: Option<(u64, String, String)> = None;
            for al in &mut s.alarms {
                if al.should_fire_now() {
                    let title = if al.label.is_empty() {
                        format!("Alarm {}", al.formatted_time())
                    } else {
                        format!("{} ({})", al.label, al.formatted_time())
                    };
                    fired = Some((al.id, title, "Ringing now".to_string()));
                }
            }
            if let Some((aid, title, sub)) = fired {
                trigger_desktop_alert(&title, &sub);
                s.ringing = Some((RingSource::Alarm(aid), title, sub));
                alarms::save_alarms(&s.alarms);
                sync_alarms_ui(&ui, &s);
                sync_ringing_ui(&ui, &s);
            }
        });
    }

    let snap_tag = std::env::var("RUSTMA_SNAPSHOT_TAG").unwrap_or_else(|_| "kclock".to_string());
    snapshot::arm(&ui, &snap_tag);

    ui.run().expect("kclock-rs event loop failed");
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_stopwatch_parts_formatting() {
        assert_eq!(stopwatch::format_stopwatch_parts(0), ("00:00.".into(), "00".into()));
        assert_eq!(stopwatch::format_stopwatch_parts(42_370), ("00:42.".into(), "37".into()));
        assert_eq!(stopwatch::format_stopwatch_parts(3_661_050), ("01:01:01.".into(), "05".into()));
    }

    #[test]
    fn test_timer_reset_and_add_minute() {
        let mut t = timers::TimerEntry::new(1, "Test".into(), 60, false);
        assert_eq!(t.formatted_remaining(), "01:00");
        t.add_minute();
        assert_eq!(t.total_secs, 120);
        assert_eq!(t.formatted_remaining(), "02:00");
        t.reset();
        assert!(!t.running);
        assert!(!t.ringing);
    }

    #[test]
    fn test_alarm_repeat_summary() {
        let make = |mask| alarms::AlarmEntry {
            id: 1,
            hour: 7,
            minute: 0,
            label: String::new(),
            days_mask: mask,
            enabled: true,
            last_fired_minute: None,
            snooze_until_epoch: None,
        };
        assert_eq!(make(0).repeat_summary(), "Only once");
        assert_eq!(make(0b001_1111).repeat_summary(), "Weekdays");
        assert_eq!(make(0b110_0000).repeat_summary(), "Weekends");
        assert_eq!(make(0b111_1111).repeat_summary(), "Every day");
    }
}
