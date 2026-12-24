// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

mod audio;

use audio::{
    detect_record_backend, format_duration_short, format_timer_tenths, scan_recordings,
    ActivePlayer, ActiveRecorder, AudioFormat, RecordingEntry,
};
use rustma_extra_common::icons::load_icon;
use rustma_extra_common::snapshot;
use rustma_extra_common::util::apply_virtual_key;
use slint::{ComponentHandle, ModelRc, SharedString, Timer, TimerMode, VecModel};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

slint::include_modules!();

const SAMPLE_RATES: [u32; 3] = [16000, 44100, 48000];

struct AppState {
    format: AudioFormat,
    sample_rate_idx: usize,
    backend: &'static str,

    recorder: Option<ActiveRecorder>,
    rec_paused: bool,
    rec_accum_secs: f32,
    rec_segment_start: Option<Instant>,
    meter_phase: f32,

    recordings: Vec<RecordingEntry>,
    player: Option<ActivePlayer>,
    playing_idx: Option<usize>,
    play_paused: bool,
    play_accum_secs: f32,
    play_segment_start: Option<Instant>,
}

impl AppState {
    fn sample_rate(&self) -> u32 {
        SAMPLE_RATES[self.sample_rate_idx.min(SAMPLE_RATES.len() - 1)]
    }

    fn format_label(&self) -> String {
        let khz = self.sample_rate() as f32 / 1000.0;
        let khz_str = if (khz - khz.round()).abs() < 0.05 {
            format!("{:.0} kHz", khz)
        } else {
            format!("{:.1} kHz", khz)
        };
        format!("{} · {} · {}", self.format.label(), khz_str, self.backend)
    }

    fn current_record_secs(&self) -> f32 {
        let seg = if !self.rec_paused {
            self.rec_segment_start
                .map(|s| s.elapsed().as_secs_f32())
                .unwrap_or(0.0)
        } else {
            0.0
        };
        self.rec_accum_secs + seg
    }

    fn current_play_secs(&self) -> f32 {
        let seg = if !self.play_paused {
            self.play_segment_start
                .map(|s| s.elapsed().as_secs_f32())
                .unwrap_or(0.0)
        } else {
            0.0
        };
        self.play_accum_secs + seg
    }
}

fn sync_recordings(ui: &Main, state: &mut AppState) {
    state.recordings = scan_recordings();
    let items: Vec<RecordingItem> = state
        .recordings
        .iter()
        .map(|r| RecordingItem {
            name: SharedString::from(&r.name),
            path: SharedString::from(r.path.to_string_lossy().as_ref()),
            duration_text: SharedString::from(&r.duration_text),
            size_text: SharedString::from(&r.size_text),
            modified_text: SharedString::from(&r.modified_text),
            duration_secs: r.duration_secs,
        })
        .collect();
    ui.set_recordings(ModelRc::new(VecModel::from(items)));
}

fn idle_bars() -> ModelRc<f32> {
    ModelRc::new(VecModel::from(vec![
        0.12, 0.16, 0.14, 0.18, 0.22, 0.18, 0.14, 0.16, 0.12, 0.15, 0.19, 0.13,
    ]))
}

fn stop_player_state(ui: &Main, state: &mut AppState) {
    if let Some(p) = state.player.take() {
        p.stop();
    }
    state.playing_idx = None;
    state.play_paused = false;
    state.play_accum_secs = 0.0;
    state.play_segment_start = None;
    ui.set_playing_index(-1);
    ui.set_playing_paused(false);
    ui.set_playing_progress(0.0);
    ui.set_playing_elapsed_text(SharedString::from("00:00"));
}

pub fn run_with_args(_args: &[String]) -> i32 {
    snapshot::install_headless_if_requested();

    let ui = Main::new().expect("failed to initialize KRecorder UI");

    ui.set_icon_mic(load_icon("audio-input-microphone", 22));
    ui.set_icon_mic_large(load_icon("audio-input-microphone", 44));
    ui.set_icon_list(load_icon("view-media-playlist", 22));
    ui.set_icon_settings(load_icon("settings-configure", 22));
    ui.set_icon_play(load_icon("media-playback-start", 20));
    ui.set_icon_pause(load_icon("media-playback-pause", 20));
    ui.set_icon_stop(load_icon("media-playback-stop", 20));
    ui.set_icon_delete(load_icon("edit-delete", 18));
    ui.set_icon_rename(load_icon("edit-rename", 18));
    ui.set_icon_close(load_icon("window-close", 18));
    ui.set_icon_warning(load_icon("dialog-warning", 18));
    ui.set_icon_refresh(load_icon("view-refresh", 20));

    let state = Rc::new(RefCell::new(AppState {
        format: AudioFormat::Wav,
        sample_rate_idx: 1,
        backend: detect_record_backend(),
        recorder: None,
        rec_paused: false,
        rec_accum_secs: 0.0,
        rec_segment_start: None,
        meter_phase: 0.0,
        recordings: Vec::new(),
        player: None,
        playing_idx: None,
        play_paused: false,
        play_accum_secs: 0.0,
        play_segment_start: None,
    }));

    {
        let mut s = state.borrow_mut();
        ui.set_format_source_label(SharedString::from(s.format_label()));
        sync_recordings(&ui, &mut s);
    }

    // 100ms timer for live recording timer, level meter animation, and playback progress
    let tick_timer = Timer::default();
    {
        let st = state.clone();
        let weak = ui.as_weak();
        tick_timer.start(TimerMode::Repeated, Duration::from_millis(100), move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();

            if s.recorder.is_some() {
                let secs = s.current_record_secs();
                u.set_timer_text(SharedString::from(format_timer_tenths(secs)));

                if !s.rec_paused {
                    s.meter_phase += 0.42;
                    let phase = s.meter_phase;
                    let bars: Vec<f32> = (0..12)
                        .map(|i| {
                            let fi = i as f32;
                            let envelope = 1.0 - ((fi - 5.5).abs() / 6.5) * 0.45;
                            let wave = ((phase + fi * 0.75).sin() * 0.5 + 0.5) * 0.65
                                + ((phase * 1.9 - fi * 1.1).cos() * 0.5 + 0.5) * 0.35;
                            (0.14 + wave * 0.82 * envelope).clamp(0.10, 0.96)
                        })
                        .collect();
                    u.set_level_bars(ModelRc::new(VecModel::from(bars)));
                }
            }

            if let Some(idx) = s.playing_idx {
                let finished = s.player.as_mut().map(|p| p.is_finished()).unwrap_or(true);
                if finished {
                    stop_player_state(&u, &mut s);
                } else {
                    let elapsed = s.current_play_secs();
                    let dur = s
                        .recordings
                        .get(idx)
                        .map(|r| r.duration_secs.max(0.5))
                        .unwrap_or(1.0);
                    u.set_playing_progress((elapsed / dur).clamp(0.0, 1.0));
                    u.set_playing_elapsed_text(SharedString::from(format_duration_short(elapsed)));
                }
            }
        });
    }

    // Toggle Record / Stop
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_toggle_record(move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            if let Some(rec) = s.recorder.take() {
                rec.stop(false);
                s.rec_paused = false;
                s.rec_accum_secs = 0.0;
                s.rec_segment_start = None;
                u.set_is_recording(false);
                u.set_is_paused(false);
                u.set_timer_text(SharedString::from("00:00.0"));
                u.set_level_bars(idle_bars());
                sync_recordings(&u, &mut s);
            } else {
                stop_player_state(&u, &mut s);
                match ActiveRecorder::start(s.format, s.sample_rate()) {
                    Ok(rec) => {
                        s.recorder = Some(rec);
                        s.rec_paused = false;
                        s.rec_accum_secs = 0.0;
                        s.rec_segment_start = Some(Instant::now());
                        u.set_status_error(SharedString::default());
                        u.set_is_recording(true);
                        u.set_is_paused(false);
                    }
                    Err(err) => {
                        u.set_status_error(SharedString::from(err));
                    }
                }
            }
        });
    }

    // Pause / Resume Recording
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_toggle_pause_record(move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            if s.recorder.is_none() {
                return;
            }
            if s.rec_paused {
                if let Some(ref rec) = s.recorder {
                    rec.resume();
                }
                s.rec_paused = false;
                s.rec_segment_start = Some(Instant::now());
                u.set_is_paused(false);
            } else {
                if let Some(ref rec) = s.recorder {
                    rec.pause();
                }
                if let Some(start) = s.rec_segment_start.take() {
                    s.rec_accum_secs += start.elapsed().as_secs_f32();
                }
                s.rec_paused = true;
                u.set_is_paused(true);
            }
        });
    }

    // Discard current recording
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_discard_recording(move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            if let Some(rec) = s.recorder.take() {
                rec.stop(true);
            }
            s.rec_paused = false;
            s.rec_accum_secs = 0.0;
            s.rec_segment_start = None;
            u.set_is_recording(false);
            u.set_is_paused(false);
            u.set_timer_text(SharedString::from("00:00.0"));
            u.set_level_bars(idle_bars());
        });
    }

    // Refresh recordings list
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_refresh_recordings(move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            sync_recordings(&u, &mut s);
        });
    }

    // Play / Pause recording item
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_play_toggle(move |idx| {
            let Some(u) = weak.upgrade() else { return };
            let idx = idx as usize;
            let mut s = st.borrow_mut();

            if s.playing_idx == Some(idx) {
                if s.play_paused {
                    if let Some(ref p) = s.player {
                        p.resume();
                    }
                    s.play_paused = false;
                    s.play_segment_start = Some(Instant::now());
                    u.set_playing_paused(false);
                } else {
                    if let Some(ref p) = s.player {
                        p.pause();
                    }
                    if let Some(start) = s.play_segment_start.take() {
                        s.play_accum_secs += start.elapsed().as_secs_f32();
                    }
                    s.play_paused = true;
                    u.set_playing_paused(true);
                }
                return;
            }

            stop_player_state(&u, &mut s);
            let Some(path) = s.recordings.get(idx).map(|r| r.path.clone()) else {
                return;
            };
            match ActivePlayer::start(&path) {
                Ok(player) => {
                    s.player = Some(player);
                    s.playing_idx = Some(idx);
                    s.play_paused = false;
                    s.play_accum_secs = 0.0;
                    s.play_segment_start = Some(Instant::now());
                    u.set_status_error(SharedString::default());
                    u.set_playing_index(idx as i32);
                    u.set_playing_paused(false);
                    u.set_playing_progress(0.0);
                    u.set_playing_elapsed_text(SharedString::from("00:00"));
                }
                Err(err) => {
                    u.set_status_error(SharedString::from(err));
                }
            }
        });
    }

    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_stop_playback(move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            stop_player_state(&u, &mut s);
        });
    }

    // Rename recording on disk
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_confirm_rename(move |idx, new_name| {
            let Some(u) = weak.upgrade() else { return };
            let trimmed = new_name.trim().replace('/', "_");
            if trimmed.is_empty() {
                return;
            }
            let mut s = st.borrow_mut();
            let Some(old_path) = s.recordings.get(idx as usize).map(|r| r.path.clone()) else {
                return;
            };
            let ext = old_path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("wav");
            let new_path = old_path.with_file_name(format!("{trimmed}.{ext}"));
            if new_path != old_path {
                if let Err(err) = std::fs::rename(&old_path, &new_path) {
                    u.set_status_error(SharedString::from(format!("Rename failed: {err}")));
                } else {
                    if s.playing_idx == Some(idx as usize) {
                        stop_player_state(&u, &mut s);
                    }
                    sync_recordings(&u, &mut s);
                }
            }
        });
    }

    // Delete recording on disk
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_confirm_delete(move |idx| {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            let Some(path) = s.recordings.get(idx as usize).map(|r| r.path.clone()) else {
                return;
            };
            if s.playing_idx == Some(idx as usize) {
                stop_player_state(&u, &mut s);
            }
            if let Err(err) = std::fs::remove_file(&path) {
                u.set_status_error(SharedString::from(format!("Delete failed: {err}")));
            } else {
                sync_recordings(&u, &mut s);
            }
        });
    }

    // Settings changes
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_format_changed(move |idx| {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            s.format = match idx {
                1 => AudioFormat::Ogg,
                2 => AudioFormat::Flac,
                _ => AudioFormat::Wav,
            };
            u.set_format_source_label(SharedString::from(s.format_label()));
        });
    }

    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_sample_rate_changed(move |idx| {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            s.sample_rate_idx = (idx as usize).min(SAMPLE_RATES.len() - 1);
            u.set_format_source_label(SharedString::from(s.format_label()));
        });
    }

    {
        let weak = ui.as_weak();
        ui.on_dismiss_error(move || {
            if let Some(u) = weak.upgrade() {
                u.set_status_error(SharedString::default());
            }
        });
    }

    // VirtualKeyboard input for rename dialog
    {
        let weak = ui.as_weak();
        ui.on_kb_key_pressed(move |key| {
            let Some(u) = weak.upgrade() else { return };
            if u.get_rename_dialog_open() {
                let mut text = u.get_rename_text().to_string();
                let enter = apply_virtual_key(&mut text, key.as_str(), false);
                u.set_rename_text(SharedString::from(&text));
                if enter {
                    let target = u.get_action_target_index();
                    u.set_rename_dialog_open(false);
                    u.set_keyboard_open(false);
                    u.invoke_confirm_rename(target, SharedString::from(text));
                }
            }
        });
    }

    // Debug state for headless visual verification
    if let Ok(tab) = std::env::var("RUSTMA_KRECORDER_DEBUG_TAB") {
        match tab.as_str() {
            "recordings" => ui.set_active_tab(1),
            "settings" => ui.set_settings_open(true),
            _ => {}
        }
    }

    snapshot::arm(&ui, "krecorder");
    ui.run().expect("KRecorder event loop failed");

    // Cleanly stop active child processes on exit
    let mut s = state.borrow_mut();
    if let Some(rec) = s.recorder.take() {
        rec.stop(false);
    }
    if let Some(p) = s.player.take() {
        p.stop();
    }
    0
}
