// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

mod player;

use player::{
    default_media_dirs, expand_tilde, format_duration, scan_media_library, MediaTrack,
    MpvController, SPEED_PRESETS,
};
use rustma_extra_common::icons::load_icon;
use rustma_extra_common::snapshot;
use slint::{ComponentHandle, ModelRc, SharedString, Timer, TimerMode, VecModel};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

slint::include_modules!();

struct AppState {
    all_tracks: Vec<MediaTrack>,
    filtered_indices: Vec<usize>,
    cli_files: Vec<PathBuf>,
    current_track_idx: Option<usize>,
    filter_kind: i32, // 0 = All, 1 = Video, 2 = Audio
    search_query: String,
    mpv: MpvController,
    paused: bool,
    time_pos: f64,
    duration: f64,
    volume: f64,
    muted: bool,
    speed_idx: usize,
    loop_enabled: bool,
    eof_handled: bool,
}

fn show_banner(ui: &Main, msg_type: i32, msg: impl Into<String>) {
    ui.set_banner_type(msg_type);
    ui.set_banner_text(SharedString::from(msg.into()));
    ui.set_banner_shown(true);
}

fn sync_playlist_model(ui: &Main, state: &mut AppState) {
    let q = state.search_query.trim().to_lowercase();
    state.filtered_indices.clear();

    for (idx, track) in state.all_tracks.iter().enumerate() {
        let kind_ok = match state.filter_kind {
            1 => track.is_video,
            2 => !track.is_video,
            _ => true,
        };
        if !kind_ok {
            continue;
        }
        if !q.is_empty()
            && !track.title.to_lowercase().contains(&q)
            && !track.folder.to_lowercase().contains(&q)
            && !track.ext_upper.to_lowercase().contains(&q)
        {
            continue;
        }
        state.filtered_indices.push(idx);
    }

    let rows: Vec<TrackRow> = state
        .filtered_indices
        .iter()
        .map(|&orig_idx| {
            let t = &state.all_tracks[orig_idx];
            TrackRow {
                title: SharedString::from(&t.title),
                subtitle: SharedString::from(format!("{}  |  {}", t.folder, t.size_text)),
                format_badge: SharedString::from(&t.ext_upper),
                is_video: t.is_video,
                playing: state.current_track_idx == Some(orig_idx),
            }
        })
        .collect();

    ui.set_tracks(ModelRc::new(VecModel::from(rows)));
    ui.set_library_count_text(SharedString::from(format!(
        "{} media file(s)",
        state.all_tracks.len()
    )));
}

fn sync_now_playing_ui(ui: &Main, state: &AppState) {
    if let Some(track) = state.current_track_idx.and_then(|i| state.all_tracks.get(i)) {
        ui.set_has_track(true);
        ui.set_now_title(SharedString::from(&track.title));
        ui.set_now_meta(SharedString::from(format!(
            "{}  |  {}  |  {}",
            if track.is_video { "Video" } else { "Audio" },
            track.ext_upper,
            track.size_text
        )));
        ui.set_now_is_video(track.is_video);
    } else {
        ui.set_has_track(false);
        ui.set_now_title(SharedString::from("No track selected"));
        ui.set_now_meta(SharedString::from(
            "Select a video or audio track from ~/Videos or ~/Music",
        ));
        ui.set_now_is_video(true);
    }

    ui.set_is_paused(state.paused);
    ui.set_elapsed_text(SharedString::from(format_duration(state.time_pos)));
    ui.set_duration_text(SharedString::from(format_duration(state.duration)));
    let progress = if state.duration > 0.0 {
        (state.time_pos / state.duration).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    ui.set_seek_progress(progress);
    ui.set_volume_pct((state.volume.clamp(0.0, 100.0) / 100.0) as f32);
    ui.set_volume_text(SharedString::from(if state.muted {
        "Muted".to_string()
    } else {
        format!("{}%", state.volume.round() as i32)
    }));
    ui.set_is_muted(state.muted);
    ui.set_speed_index(state.speed_idx as i32);
    ui.set_loop_enabled(state.loop_enabled);
}

fn play_track_by_orig_index(ui: &Main, state: &mut AppState, orig_idx: usize) {
    let Some(track) = state.all_tracks.get(orig_idx).cloned() else {
        return;
    };
    state.current_track_idx = Some(orig_idx);
    state.time_pos = 0.0;
    state.duration = 0.0;
    state.eof_handled = false;

    if !state.mpv.is_mpv_available() {
        state.paused = true;
        show_banner(
            ui,
            1,
            "mpv is not installed. Install the mpv package to play video and audio files.",
        );
        sync_playlist_model(ui, state);
        sync_now_playing_ui(ui, state);
        return;
    }

    match state.mpv.load_file(&track.path, track.is_video) {
        Ok(()) => {
            state.paused = false;
            let _ = state.mpv.set_volume(state.volume);
            let _ = state.mpv.set_mute(state.muted);
            let _ = state.mpv.set_speed(SPEED_PRESETS[state.speed_idx]);
            let _ = state.mpv.set_loop_file(state.loop_enabled);
        }
        Err(err) => {
            state.paused = true;
            show_banner(ui, 2, err);
        }
    }

    sync_playlist_model(ui, state);
    sync_now_playing_ui(ui, state);
}

fn play_relative_track(ui: &Main, state: &mut AppState, delta: isize) {
    if state.filtered_indices.is_empty() {
        return;
    }
    let pos_in_filtered = state
        .current_track_idx
        .and_then(|cur| state.filtered_indices.iter().position(|&idx| idx == cur));
    let len = state.filtered_indices.len() as isize;
    let next_pos = match pos_in_filtered {
        Some(pos) => (pos as isize + delta).rem_euclid(len) as usize,
        None => 0,
    };
    let target_orig = state.filtered_indices[next_pos];
    play_track_by_orig_index(ui, state, target_orig);
}

pub fn run_with_args(args: &[String]) -> i32 {
    snapshot::install_headless_if_requested();

    let cli_files: Vec<PathBuf> = args
        .iter()
        .skip(1)
        .filter(|arg| !arg.starts_with('-'))
        .map(PathBuf::from)
        .collect();

    let ui = Main::new().expect("failed to initialize Haruna UI");
    rustma_extra_common::apply_theme_to_slint!(&ui, Theme);

    ui.set_icon_video(load_icon("video-x-generic", 20));
    ui.set_icon_audio(load_icon("audio-x-generic", 20));
    ui.set_icon_play(load_icon("media-playback-start", 20));
    ui.set_icon_pause(load_icon("media-playback-pause", 20));
    ui.set_icon_prev(load_icon("media-skip-backward", 18));
    ui.set_icon_next(load_icon("media-skip-forward", 18));
    ui.set_icon_loop(load_icon("media-playlist-repeat", 18));
    ui.set_icon_vol_high(load_icon("audio-volume-high", 18));
    ui.set_icon_vol_muted(load_icon("audio-volume-muted", 18));
    ui.set_icon_open(load_icon("document-open", 18));
    ui.set_icon_refresh(load_icon("view-refresh", 18));
    ui.set_icon_search(load_icon("edit-find", 16));
    ui.set_icon_close(load_icon("window-close", 16));
    ui.set_icon_warning(load_icon("dialog-warning", 18));

    let mpv = MpvController::new();
    let mpv_ok = mpv.is_mpv_available();
    let tracks = scan_media_library(&default_media_dirs(), &cli_files);

    ui.set_mpv_available(mpv_ok);
    ui.set_backend_status(SharedString::from(if mpv_ok {
        "mpv JSON IPC ready"
    } else {
        "mpv not installed"
    }));
    if !mpv_ok {
        show_banner(
            &ui,
            1,
            "mpv was not found in PATH. Install mpv to play video and audio tracks.",
        );
    }

    let state = Rc::new(RefCell::new(AppState {
        all_tracks: tracks,
        filtered_indices: Vec::new(),
        cli_files: cli_files.clone(),
        current_track_idx: None,
        filter_kind: 0,
        search_query: String::new(),
        mpv,
        paused: true,
        time_pos: 0.0,
        duration: 0.0,
        volume: 85.0,
        muted: false,
        speed_idx: 1, // 1.0x
        loop_enabled: false,
        eof_handled: false,
    }));

    {
        let mut s = state.borrow_mut();
        sync_playlist_model(&ui, &mut s);
        sync_now_playing_ui(&ui, &s);
        if !cli_files.is_empty() && !s.all_tracks.is_empty() {
            play_track_by_orig_index(&ui, &mut s, 0);
        }
    }

    // Live 250ms mpv IPC polling timer
    let poll_timer = Timer::default();
    {
        let st = state.clone();
        let weak = ui.as_weak();
        poll_timer.start(TimerMode::Repeated, Duration::from_millis(250), move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            let Some(status) = s.mpv.poll_status() else {
                return;
            };
            s.time_pos = status.time_pos;
            s.duration = status.duration;
            s.paused = status.paused;
            s.volume = status.volume;
            s.muted = status.muted;
            if let Some((idx, _)) = SPEED_PRESETS
                .iter()
                .enumerate()
                .find(|(_, &p)| (p - status.speed).abs() < 0.05)
            {
                s.speed_idx = idx;
            }

            if status.eof_reached && !s.loop_enabled && !s.eof_handled {
                s.eof_handled = true;
                if s.filtered_indices.len() > 1 {
                    play_relative_track(&u, &mut s, 1);
                    return;
                }
            } else if !status.eof_reached {
                s.eof_handled = false;
            }

            sync_now_playing_ui(&u, &s);
        });
    }

    // Select track from playlist
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_select_track(move |row_idx| {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            if let Some(&orig_idx) = s.filtered_indices.get(row_idx.max(0) as usize) {
                play_track_by_orig_index(&u, &mut s, orig_idx);
            }
        });
    }

    // Play / Pause toggle
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_toggle_play_pause(move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            if s.current_track_idx.is_none() {
                if let Some(&first_idx) = s.filtered_indices.first() {
                    play_track_by_orig_index(&u, &mut s, first_idx);
                }
                return;
            }
            let next_paused = !s.paused;
            match s.mpv.set_pause(next_paused) {
                Ok(()) => {
                    s.paused = next_paused;
                    sync_now_playing_ui(&u, &s);
                }
                Err(err) => show_banner(&u, 2, err),
            }
        });
    }

    // Previous / Next track
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_prev_track(move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            play_relative_track(&u, &mut s, -1);
        });
    }

    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_next_track(move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            play_relative_track(&u, &mut s, 1);
        });
    }

    // Seek bar ratio (0.0 ..= 1.0)
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_seek_to_ratio(move |ratio| {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            if s.duration <= 0.0 {
                return;
            }
            let target = (ratio.clamp(0.0, 1.0) as f64) * s.duration;
            if let Err(err) = s.mpv.seek_absolute(target) {
                show_banner(&u, 2, err);
            } else {
                s.time_pos = target;
                sync_now_playing_ui(&u, &s);
            }
        });
    }

    // Relative seek (-10s / +10s)
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_seek_delta(move |delta| {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            if s.current_track_idx.is_none() {
                return;
            }
            if let Err(err) = s.mpv.seek_relative(delta as f64) {
                show_banner(&u, 2, err);
            }
        });
    }

    // Volume bar ratio (0.0 ..= 1.0)
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_set_volume_ratio(move |ratio| {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            let vol = (ratio.clamp(0.0, 1.0) as f64) * 100.0;
            s.volume = vol;
            s.muted = false;
            if s.mpv.is_running() {
                let _ = s.mpv.set_mute(false);
                let _ = s.mpv.set_volume(vol);
            }
            sync_now_playing_ui(&u, &s);
        });
    }

    // Mute toggle
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_toggle_mute(move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            let muted = !s.muted;
            s.muted = muted;
            if s.mpv.is_running() {
                let _ = s.mpv.set_mute(muted);
            }
            sync_now_playing_ui(&u, &s);
        });
    }

    // Playback speed preset
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_select_speed(move |idx| {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            let i = (idx.max(0) as usize).min(SPEED_PRESETS.len() - 1);
            s.speed_idx = i;
            let spd = SPEED_PRESETS[i];
            if s.mpv.is_running() {
                let _ = s.mpv.set_speed(spd);
            }
            sync_now_playing_ui(&u, &s);
        });
    }

    // Loop toggle
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_toggle_loop(move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            let loop_enabled = !s.loop_enabled;
            s.loop_enabled = loop_enabled;
            if s.mpv.is_running() {
                let _ = s.mpv.set_loop_file(loop_enabled);
            }
            sync_now_playing_ui(&u, &s);
        });
    }

    // Filter kind (0=All, 1=Video, 2=Audio)
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_set_filter_kind(move |kind| {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            s.filter_kind = kind;
            sync_playlist_model(&u, &mut s);
        });
    }

    // Search filter
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_search_changed(move |q| {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            s.search_query = q.to_string();
            sync_playlist_model(&u, &mut s);
        });
    }

    // Rescan ~/Videos and ~/Music
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_rescan_library(move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            let active_path = s
                .current_track_idx
                .and_then(|i| s.all_tracks.get(i))
                .map(|t| t.path.clone());
            s.all_tracks = scan_media_library(&default_media_dirs(), &s.cli_files);
            s.current_track_idx = active_path.and_then(|p| {
                s.all_tracks.iter().position(|t| t.path == p)
            });
            sync_playlist_model(&u, &mut s);
            sync_now_playing_ui(&u, &s);
        });
    }

    // Open explicit file path dialog
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_open_media_path(move |raw_path| {
            let Some(u) = weak.upgrade() else { return };
            u.set_open_dialog_visible(false);
            let trimmed = raw_path.trim();
            if trimmed.is_empty() {
                return;
            }
            let path = expand_tilde(trimmed);
            if !path.is_file() {
                show_banner(&u, 2, format!("Media file not found: {}", path.display()));
                return;
            }
            let Some(track) = MediaTrack::from_path(path.clone()) else {
                show_banner(
                    &u,
                    1,
                    "Unsupported media format. Supported: mp4, mkv, webm, avi, mov, mp3, flac, ogg, opus, wav, m4a.",
                );
                return;
            };
            let mut s = st.borrow_mut();
            let idx = if let Some(existing) = s.all_tracks.iter().position(|t| t.path == path) {
                existing
            } else {
                s.cli_files.push(path);
                s.all_tracks.insert(0, track);
                0
            };
            play_track_by_orig_index(&u, &mut s, idx);
        });
    }

    {
        let weak = ui.as_weak();
        ui.on_dismiss_banner(move || {
            if let Some(u) = weak.upgrade() {
                u.set_banner_shown(false);
            }
        });
    }

    snapshot::arm(&ui, "haruna");
    let run_res = ui.run();
    // Ensure child mpv process and IPC socket are cleaned up immediately upon window exit
    state.borrow_mut().mpv.shutdown();
    run_res.expect("Haruna event loop failed");
    0
}
