// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

mod capture;

use capture::{
    capture_screenshot, copy_image_to_clipboard, delay_from_preset_index, delete_screenshot,
    expand_tilde, list_recent_screenshots, now_unix_secs, open_screenshots_folder,
    parse_delay_secs, save_screenshot_as, screenshots_dir, unique_screenshot_path, CaptureMode,
    ScreenshotEntry, DELAY_PRESETS,
};
use rustma_extra_common::icons::load_icon;
use rustma_extra_common::snapshot;
use slint::{ComponentHandle, Image, ModelRc, SharedString, Timer, TimerMode, VecModel};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

slint::include_modules!();

const MAX_RECENT_STRIP: usize = 24;

struct AppState {
    dir: PathBuf,
    recent: Vec<ScreenshotEntry>,
    active_path: Option<PathBuf>,
    capture_mode: CaptureMode,
    delay_secs: u32,
    countdown_remaining: u32,
    busy: bool,
}

fn show_banner(ui: &Main, msg_type: i32, text: impl Into<String>) {
    ui.set_banner_type(msg_type);
    ui.set_banner_text(SharedString::from(text.into()));
    ui.set_banner_shown(true);
}

fn load_preview(ui: &Main, state: &mut AppState, path: Option<PathBuf>) {
    state.active_path = path.clone();
    match path {
        Some(ref p) => match Image::load_from_path(p) {
            Ok(img) => {
                let sz = img.size();
                ui.set_preview_image(img);
                ui.set_has_preview(true);
                let name = p
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| p.display().to_string());
                let size_text = std::fs::metadata(p)
                    .map(|m| rustma_extra_common::util::format_bytes(m.len()))
                    .unwrap_or_else(|_| "0 B".to_string());
                ui.set_preview_name(SharedString::from(&name));
                ui.set_preview_meta(SharedString::from(format!(
                    "{} x {} px  |  {}",
                    sz.width, sz.height, size_text
                )));
                ui.set_preview_path(SharedString::from(p.display().to_string()));
            }
            Err(err) => {
                ui.set_preview_image(Image::default());
                ui.set_has_preview(false);
                ui.set_preview_name(SharedString::default());
                ui.set_preview_meta(SharedString::default());
                ui.set_preview_path(SharedString::default());
                show_banner(ui, 2, format!("Could not load image preview: {err}"));
            }
        },
        None => {
            ui.set_preview_image(Image::default());
            ui.set_has_preview(false);
            ui.set_preview_name(SharedString::default());
            ui.set_preview_meta(SharedString::default());
            ui.set_preview_path(SharedString::default());
        }
    }
}

fn refresh_recent_strip(ui: &Main, state: &mut AppState) {
    state.recent = list_recent_screenshots(&state.dir, MAX_RECENT_STRIP);
    let active = state.active_path.clone();

    let rows: Vec<RecentShotItem> = state
        .recent
        .iter()
        .map(|entry| {
            let thumb = Image::load_from_path(&entry.path).unwrap_or_default();
            let selected = active.as_ref() == Some(&entry.path);
            RecentShotItem {
                name: SharedString::from(&entry.filename),
                path: SharedString::from(entry.path.display().to_string()),
                modified: SharedString::from(&entry.modified_text),
                size_text: SharedString::from(&entry.size_text),
                thumb,
                selected,
            }
        })
        .collect();

    ui.set_recent_shots(ModelRc::new(VecModel::from(rows)));
}

fn start_capture_worker(ui: &Main, state: &Arc<Mutex<AppState>>) {
    let (mode, target_path) = {
        let mut s = state.lock().unwrap();
        s.busy = true;
        s.countdown_remaining = 0;
        let target = unique_screenshot_path(&s.dir, now_unix_secs());
        (s.capture_mode, target)
    };
    ui.set_capturing(true);
    ui.set_capture_status(SharedString::from(format!("Capturing {}...", mode.label())));

    let weak = ui.as_weak();
    let st_for_cb = state.clone();
    thread::spawn(move || {
        // Brief pause to allow compositor frames to settle before capture
        thread::sleep(Duration::from_millis(120));
        let res = capture_screenshot(mode, &target_path);

        let _ = slint::invoke_from_event_loop(move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st_for_cb.lock().unwrap();
            s.busy = false;
            u.set_capturing(false);
            u.set_capture_status(SharedString::default());

            match res {
                Ok(cap) => {
                    load_preview(&u, &mut s, Some(cap.path.clone()));
                    refresh_recent_strip(&u, &mut s);
                    show_banner(
                        &u,
                        0,
                        format!("Saved {} ({})", cap.path.display(), cap.backend),
                    );
                }
                Err(err) => {
                    show_banner(&u, 2, err);
                }
            }
        });
    });
}

pub fn run_with_args(args: &[String]) -> i32 {
    snapshot::install_headless_if_requested();

    let ui = Main::new().expect("failed to initialize Spectacle UI");
    rustma_extra_common::apply_theme_to_slint!(&ui, Theme);

    ui.set_icon_camera(load_icon("camera-photo", 20));
    ui.set_icon_copy(load_icon("edit-copy", 18));
    ui.set_icon_save_as(load_icon("document-save-as", 18));
    ui.set_icon_delete(load_icon("edit-delete", 18));
    ui.set_icon_folder(load_icon("folder", 18));
    ui.set_icon_refresh(load_icon("view-refresh", 18));
    ui.set_icon_close(load_icon("window-close", 16));
    ui.set_icon_warning(load_icon("dialog-warning", 18));

    let mut initial_mode = CaptureMode::FullScreen;
    let mut initial_delay = 0u32;
    let mut args_iter = args.iter().skip(1);
    while let Some(arg) = args_iter.next() {
        match arg.as_str() {
            "--mode" | "-m" => {
                if let Some(val) = args_iter.next() {
                    if let Some(parsed) = CaptureMode::parse_str(val) {
                        initial_mode = parsed;
                    }
                }
            }
            "--delay" | "-d" => {
                if let Some(val) = args_iter.next() {
                    if let Some(secs) = parse_delay_secs(val) {
                        initial_delay = secs;
                    }
                }
            }
            _ => {}
        }
    }

    let dir = screenshots_dir();
    let state = Arc::new(Mutex::new(AppState {
        dir: dir.clone(),
        recent: Vec::new(),
        active_path: None,
        capture_mode: initial_mode,
        delay_secs: initial_delay,
        countdown_remaining: 0,
        busy: false,
    }));

    ui.set_mode_index(match initial_mode {
        CaptureMode::FullScreen => 0,
        CaptureMode::ActiveWindow => 1,
    });
    if let Some(idx) = DELAY_PRESETS.iter().position(|&d| d == initial_delay) {
        ui.set_delay_index(idx as i32);
    }

    ui.set_screenshots_folder_text(SharedString::from(dir.display().to_string()));

    {
        let mut s = state.lock().unwrap();
        s.recent = list_recent_screenshots(&s.dir, MAX_RECENT_STRIP);
        let newest = s.recent.first().map(|e| e.path.clone());
        load_preview(&ui, &mut s, newest);
        refresh_recent_strip(&ui, &mut s);
    }

    let countdown_timer = Rc::new(Timer::default());

    // Capture mode changed
    {
        let st = state.clone();
        ui.on_select_mode(move |idx| {
            st.lock().unwrap().capture_mode = CaptureMode::from_index(idx);
        });
    }

    // Delay preset changed
    {
        let st = state.clone();
        ui.on_select_delay_preset(move |idx| {
            st.lock().unwrap().delay_secs = delay_from_preset_index(idx);
        });
    }

    // Take Screenshot (with optional countdown)
    {
        let st = state.clone();
        let weak = ui.as_weak();
        let timer = countdown_timer.clone();
        ui.on_take_screenshot(move || {
            let Some(u) = weak.upgrade() else { return };
            let (busy, delay) = {
                let s = st.lock().unwrap();
                (s.busy, s.delay_secs)
            };
            if busy {
                return;
            }
            timer.stop();

            if delay == 0 {
                start_capture_worker(&u, &st);
                return;
            }

            {
                let mut s = st.lock().unwrap();
                s.busy = true;
                s.countdown_remaining = delay;
            }
            u.set_capturing(true);
            u.set_capture_status(SharedString::from(format!("Capturing in {delay}s...")));

            let st_tick = st.clone();
            let weak_tick = u.as_weak();
            let timer_tick = timer.clone();
            timer.start(TimerMode::Repeated, Duration::from_secs(1), move || {
                let Some(u2) = weak_tick.upgrade() else {
                    timer_tick.stop();
                    return;
                };
                let next_rem = {
                    let mut s = st_tick.lock().unwrap();
                    if s.countdown_remaining > 1 {
                        s.countdown_remaining -= 1;
                        s.countdown_remaining
                    } else {
                        s.countdown_remaining = 0;
                        0
                    }
                };
                if next_rem == 0 {
                    timer_tick.stop();
                    start_capture_worker(&u2, &st_tick);
                } else {
                    u2.set_capture_status(SharedString::from(format!(
                        "Capturing in {next_rem}s..."
                    )));
                }
            });
        });
    }

    // Copy active screenshot to Wayland clipboard
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_copy_to_clipboard(move || {
            let Some(u) = weak.upgrade() else { return };
            let Some(path) = st.lock().unwrap().active_path.clone() else {
                show_banner(&u, 1, "No screenshot selected to copy.");
                return;
            };
            match copy_image_to_clipboard(&path) {
                Ok(()) => show_banner(&u, 0, "Screenshot copied to clipboard (PNG)."),
                Err(err) => show_banner(&u, 2, err),
            }
        });
    }

    // Request Save As dialog
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_request_save_as(move || {
            let Some(u) = weak.upgrade() else { return };
            let Some(path) = st.lock().unwrap().active_path.clone() else {
                show_banner(&u, 1, "No screenshot selected to save.");
                return;
            };
            u.set_save_as_input(SharedString::from(path.display().to_string()));
            u.set_save_as_open(true);
        });
    }

    // Confirm Save As
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_confirm_save_as(move |raw_dest| {
            let Some(u) = weak.upgrade() else { return };
            u.set_save_as_open(false);
            let Some(src) = st.lock().unwrap().active_path.clone() else {
                return;
            };
            let trimmed = raw_dest.trim();
            if trimmed.is_empty() {
                return;
            }
            let dest = expand_tilde(trimmed);
            match save_screenshot_as(&src, &dest) {
                Ok(saved) => {
                    let mut s = st.lock().unwrap();
                    refresh_recent_strip(&u, &mut s);
                    show_banner(&u, 0, format!("Saved copy to {}", saved.display()));
                }
                Err(err) => show_banner(&u, 2, err),
            }
        });
    }

    // Confirm Delete active screenshot
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_confirm_delete(move || {
            let Some(u) = weak.upgrade() else { return };
            u.set_delete_confirm_open(false);
            let Some(path) = st.lock().unwrap().active_path.clone() else {
                return;
            };
            match delete_screenshot(&path) {
                Ok(()) => {
                    let mut s = st.lock().unwrap();
                    s.recent = list_recent_screenshots(&s.dir, MAX_RECENT_STRIP);
                    let next = s.recent.first().map(|e| e.path.clone());
                    load_preview(&u, &mut s, next);
                    refresh_recent_strip(&u, &mut s);
                    show_banner(
                        &u,
                        0,
                        format!(
                            "Deleted {}",
                            path.file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                        ),
                    );
                }
                Err(err) => show_banner(&u, 2, err),
            }
        });
    }

    // Open Screenshots Folder
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_open_folder(move || {
            let Some(u) = weak.upgrade() else { return };
            let dir = st.lock().unwrap().dir.clone();
            if let Err(err) = open_screenshots_folder(&dir) {
                show_banner(&u, 2, err);
            }
        });
    }

    // Refresh recent list
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_refresh_recent(move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.lock().unwrap();
            refresh_recent_strip(&u, &mut s);
        });
    }

    // Select a recent screenshot from the bottom strip
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_select_recent(move |path_str| {
            let Some(u) = weak.upgrade() else { return };
            let p = Path::new(path_str.as_str()).to_path_buf();
            let mut s = st.lock().unwrap();
            load_preview(&u, &mut s, Some(p));
            refresh_recent_strip(&u, &mut s);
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

    snapshot::arm(&ui, "spectacle");
    ui.run().expect("Spectacle event loop failed");
    0
}
