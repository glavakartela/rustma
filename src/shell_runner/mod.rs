// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2022-2023 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: LGPL-2.0-or-later

pub mod folio;
pub mod halcyon;

use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::cell::RefCell;
use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::{folio_ui, halcyon_ui, icontheme, keyboard_ui, navbar_ui, overlay_ui, recents, shellbackend, svgicon};

/// Registers a Linux inotify watcher over `plasmamobilerc` / `kdeglobals` in the config
/// directory and `*.json` files in the custom themes directory (0% idle CPU, zero polling timers).
/// Unrelated writes in `~/.config` (Firefox, KWin, PipeWire, ...) are ignored in-kernel/inotify.
pub(crate) fn watch_config_and_themes(on_change: impl Fn() + Send + 'static) {
    let cfg_dir = plasma_mobile::appconfig::config_dir();
    let themes_dir = plasma_mobile::theme::custom_themes_dir();
    let _ = fs::create_dir_all(&cfg_dir);
    let _ = fs::create_dir_all(&themes_dir);
    rustma_kit::inotify::watch_files(
        vec![
            (cfg_dir, vec!["plasmamobilerc".into(), "kdeglobals".into()]),
            (themes_dir, vec!["*.json".into()]),
        ],
        on_change,
    );
}

pub(crate) fn apply_shell_theme(window: &overlay_ui::Main, pal: &plasma_mobile::theme::ThemePalette) {
    let state = window.global::<overlay_ui::ShellState>();
    state.set_dark(!pal.is_light);
    state.set_window_bg(pal.window_bg);
    state.set_card_bg(pal.card_bg);
    state.set_field_bg(pal.field_bg);
    state.set_header_bg(pal.header_bg);
    state.set_border_color(pal.border);
    state.set_divider_color(pal.divider);
    state.set_text_color(pal.text);
    state.set_secondary_text(pal.secondary_text);
    state.set_accent(pal.accent);
    state.set_accent_pressed(pal.accent_pressed);
    state.set_on_accent(pal.on_accent);
    state.set_positive_color(pal.positive);
    state.set_warning_color(pal.warning);
    state.set_negative_color(pal.negative);
}

pub(crate) fn apply_shell_editor_config(
    window: &overlay_ui::Main,
    cfg: &plasma_mobile::appconfig::EditorConfig,
) {
    let state = window.global::<overlay_ui::ShellState>();
    state.set_qs_tile_radius(cfg.qs_tile_radius as f32);
}

pub(crate) fn apply_navbar_editor_config(
    window: &navbar_ui::Main,
    cfg: &plasma_mobile::appconfig::EditorConfig,
    shown: bool,
) {
    window.set_pill_width(cfg.pill_width as f32);
    window.set_pill_height(cfg.pill_height as f32);
    if shown {
        let wanted_h = cfg.navbar_height as f32;
        let current = window.window().size().to_logical(window.window().scale_factor());
        if current.width > 1.0 && (current.height - wanted_h).abs() > 0.5 {
            window.window().set_size(slint::LogicalSize::new(current.width, wanted_h));
        }
    }
}

macro_rules! apply_kb_theme_fn {
    ($fn_name:ident, $ui:ident) => {
        pub(crate) fn $fn_name(window: &$ui::Main, pal: &plasma_mobile::theme::ThemePalette) {
            let kt = window.global::<$ui::KeyboardTheme>();
            kt.set_is_light(pal.is_light);
            kt.set_bg(pal.kb_bg);
            kt.set_key_bg(pal.kb_key_bg);
            kt.set_key_pressed(pal.kb_key_pressed);
            kt.set_action_bg(pal.kb_action_bg);
            kt.set_action_pressed(pal.kb_action_pressed);
            kt.set_popup_bg(pal.kb_popup_bg);
            kt.set_border(pal.border);
            kt.set_text(pal.text);
            kt.set_hint(pal.secondary_text);
            kt.set_accent(pal.accent);
            kt.set_accent_pressed(pal.accent_pressed);
            kt.set_on_accent(pal.on_accent);
        }
    };
}

apply_kb_theme_fn!(apply_keyboard_panel_theme, keyboard_ui);
apply_kb_theme_fn!(apply_folio_kb_theme, folio_ui);
apply_kb_theme_fn!(apply_halcyon_kb_theme, halcyon_ui);


/// Wires the shared `ShellState` global (status bar, quick settings drawer,
/// notifications) of a generated UI module to the Rust backend. A macro is
/// used because every generated module has its own, distinct set of types.
macro_rules! shell_glue {
    ($name:ident, $ui:ident) => {
        pub(crate) fn $name(
            window: &$ui::Main,
            backdrop: Option<slint::Image>,
            home_size: Rc<dyn Fn() -> (f32, f32)>,
            kb_panel: Rc<KeyboardPanel>,
        ) -> Box<dyn std::any::Any> {
            use $ui::{AudioDeviceItem, NotifItem, QsTile, ShellState};

            let backend = Rc::new(shellbackend::Backend::start());
            let icons = Rc::new(RefCell::new(shellbackend::IconCache::default()));
            let tiles: Rc<VecModel<QsTile>> = Rc::new(VecModel::default());
            let notifs: Rc<VecModel<NotifItem>> = Rc::new(VecModel::default());
            let out_devs: Rc<VecModel<AudioDeviceItem>> = Rc::new(VecModel::default());
            let in_devs: Rc<VecModel<AudioDeviceItem>> = Rc::new(VecModel::default());
            let entries: Rc<RefCell<HashMap<i32, String>>> = Rc::new(RefCell::new(HashMap::new()));
            let tile_signature: Rc<RefCell<Vec<(String, String, bool, String)>>> =
                Rc::new(RefCell::new(Vec::new()));
            let out_dev_sig: Rc<RefCell<Vec<shellbackend::AudioDevice>>> =
                Rc::new(RefCell::new(Vec::new()));
            let in_dev_sig: Rc<RefCell<Vec<shellbackend::AudioDevice>>> =
                Rc::new(RefCell::new(Vec::new()));
            let media_bus: Rc<RefCell<String>> = Rc::new(RefCell::new(String::new()));
            let last_media_art: Rc<RefCell<String>> = Rc::new(RefCell::new(String::new()));
            let crash_poll_ticks: Rc<std::cell::Cell<u8>> = Rc::new(std::cell::Cell::new(0));
            let popup_timer = Rc::new(slint::Timer::default());

            let state = window.global::<ShellState>();
            let initial_pal = plasma_mobile::theme::active_theme().to_palette();
            apply_shell_theme(window, &initial_pal);
            apply_shell_editor_config(window, &plasma_mobile::appconfig::editor_config());
            let last_pal = Rc::new(RefCell::new(initial_pal));
            state.set_status_bar_height(plasma_mobile::appconfig::statusbar_height());
            state.set_user_name(shellbackend::current_user_name().into());
            state.set_tiles(ModelRc::from(tiles.clone()));
            state.set_notifications(ModelRc::from(notifs.clone()));
            state.set_output_devices(ModelRc::from(out_devs.clone()));
            state.set_input_devices(ModelRc::from(in_devs.clone()));
            if let Some(image) = backdrop {
                state.set_backdrop(image);
            }
            load_shell_icons(&mut icons.borrow_mut(), &state);
            if let Ok(mode) = env::var("PLASMA_MOBILE_DEBUG_NOTIF") {
                let icon = icons.borrow_mut().load_px(&["preferences-desktop-notification", "notifications"], true, 16);
                let sample = NotifItem {
                    id: 1,
                    app: "Messages".into(),
                    summary: "New message from Alex".into(),
                    body: "Hey, are we still on for coffee at 5pm?".into(),
                    time: "now".into(),
                    icon,
                };
                if mode == "list" || mode == "both" {
                    notifs.push(sample.clone());
                }
                if mode == "popup" || mode == "both" {
                    state.set_popup(sample);
                    state.set_popup_visible(true);
                }
            }
            // The real scale factor is only known once the window exists; re-render the
            // static icons at the matching size when it (first) becomes known or changes.
            {
                let weak = window.as_weak();
                let icons = icons.clone();
                let tile_signature = tile_signature.clone();
                let last_scale = Rc::new(std::cell::Cell::new(0.0f32));
                let timer = Rc::new(slint::Timer::default());
                let keep = timer.clone();
                timer.start(slint::TimerMode::Repeated, Duration::from_secs(1), move || {
                    let _keep = &keep;
                    let Some(ui) = weak.upgrade() else { return };
                    let scale = ui.window().scale_factor();
                    if (scale - last_scale.get()).abs() > 0.01 {
                        last_scale.set(scale);
                        plasma_mobile::appconfig::set_display_scale(scale);
                        tile_signature.borrow_mut().clear();
                        load_shell_icons(&mut icons.borrow_mut(), &ui.global::<ShellState>());
                    }
                });
            }
            let (_, initial_height) = home_size();
            state.set_screen_height(initial_height);
            overlay_resize(window, 0, home_size.as_ref());
            {
                let weak = window.as_weak();
                let home_size = home_size.clone();
                state.on_overlay_mode_changed(move |mode| {
                    if let Some(ui) = weak.upgrade() {
                        overlay_resize(&ui, mode, home_size.as_ref());
                    }
                });
            }

            // --- callbacks from the UI ---------------------------------------
            {
                let backend = backend.clone();
                kb_panel.on_visibility_changed(move |_| {
                    backend.refresh(0);
                });
            }
            {
                let backend = backend.clone();
                let weak = window.as_weak();
                let kb_panel = kb_panel.clone();
                state.on_tile_clicked(move |id| {
                    let Some(ui) = weak.upgrade() else { return };
                    let state = ui.global::<ShellState>();
                    match id.as_str() {
                        "power" => state.set_power_menu_visible(true),
                        "audio" => state.set_volume_osd_visible(true),
                        "keyboard" => {
                            let now_shown = kb_panel.toggle();
                            if now_shown {
                                ui.invoke_close_drawer();
                            }
                            backend.refresh(0);
                        }
                        "dnd" => {
                            let enabled = !backend.dnd();
                            backend.set_dnd(enabled);
                            state.set_dnd(enabled);
                            if enabled {
                                state.set_popup_visible(false);
                            }
                        }
                        other => backend.activate(other),
                    }
                });
            }
            {
                let backend = backend.clone();
                state.on_tile_held(move |id| backend.open_settings_for(id.as_str()));
            }
            {
                let backend = backend.clone();
                state.on_brightness_moved(move |value| backend.set_brightness(value));
            }
            {
                let backend = backend.clone();
                state.on_volume_moved(move |value| backend.set_volume(value));
            }
            {
                let backend = backend.clone();
                state.on_volume_mute_toggled(move || backend.toggle_mute());
            }
            {
                let backend = backend.clone();
                state.on_mic_volume_moved(move |value| backend.set_mic_volume(value));
            }
            {
                let backend = backend.clone();
                state.on_mic_mute_toggled(move || backend.toggle_mic_mute());
            }
            {
                let backend = backend.clone();
                state.on_select_audio_device(move |id| {
                    if id >= 0 {
                        backend.set_default_audio_device(id as u32);
                    }
                });
            }
            {
                let backend = backend.clone();
                state.on_open_audio_settings(move || backend.open_settings_for("audio"));
            }
            {
                let backend = backend.clone();
                let media_bus = media_bus.clone();
                state.on_media_play_pause(move || {
                    let bus = media_bus.borrow().clone();
                    backend.media_command(&bus, "PlayPause");
                });
            }
            {
                let backend = backend.clone();
                let media_bus = media_bus.clone();
                state.on_media_prev(move || {
                    let bus = media_bus.borrow().clone();
                    backend.media_command(&bus, "Previous");
                });
            }
            {
                let backend = backend.clone();
                let media_bus = media_bus.clone();
                state.on_media_next(move || {
                    let bus = media_bus.borrow().clone();
                    backend.media_command(&bus, "Next");
                });
            }
            {
                let backend = backend.clone();
                let weak = window.as_weak();
                state.on_power_action(move |action| {
                    if let Some(ui) = weak.upgrade() {
                        ui.global::<ShellState>().set_power_menu_visible(false);
                    }
                    match action.as_str() {
                        "poweroff" => backend.power("poweroff"),
                        "reboot" => backend.power("reboot"),
                        "suspend" => backend.power("suspend"),
                        _ => {}
                    }
                });
            }
            {
                let notifs = notifs.clone();
                state.on_notification_dismissed(move |id| {
                    if let Some(index) = (0..notifs.row_count()).find(|i| notifs.row_data(*i).map(|n| n.id == id).unwrap_or(false)) {
                        notifs.remove(index);
                    }
                });
            }
            {
                let notifs = notifs.clone();
                let entries = entries.clone();
                state.on_notification_activated(move |id| {
                    if let Some(entry) = entries.borrow().get(&id) {
                        if !entry.is_empty() {
                            launch_desktop_entry(&format!("{entry}.desktop"));
                        }
                    }
                    if let Some(index) = (0..notifs.row_count()).find(|i| notifs.row_data(*i).map(|n| n.id == id).unwrap_or(false)) {
                        notifs.remove(index);
                    }
                });
            }
            {
                let notifs = notifs.clone();
                state.on_clear_all(move || notifs.set_vec(Vec::new()));
            }
            {
                let weak = window.as_weak();
                state.on_popup_dismissed(move || {
                    if let Some(ui) = weak.upgrade() {
                        ui.global::<ShellState>().set_popup_visible(false);
                    }
                });
            }

            // --- periodic UI-thread update (never blocks) -------------------
            let timer = slint::Timer::default();
            {
                let weak = window.as_weak();
                let backend = backend.clone();
                let icons = icons.clone();
                let tiles = tiles.clone();
                let notifs = notifs.clone();
                let out_devs = out_devs.clone();
                let in_devs = in_devs.clone();
                let entries = entries.clone();
                let popup_timer = popup_timer.clone();
                let tile_signature = tile_signature.clone();
                let out_dev_sig = out_dev_sig.clone();
                let in_dev_sig = in_dev_sig.clone();
                let media_bus = media_bus.clone();
                let last_media_art = last_media_art.clone();
                let crash_poll_ticks = crash_poll_ticks.clone();
                let last_pal = last_pal.clone();
                let home_size = home_size.clone();
                timer.start(slint::TimerMode::Repeated, Duration::from_millis(150), move || {
                    let Some(ui) = weak.upgrade() else { return };
                    let state = ui.global::<ShellState>();

                    // keep the overlay as wide/tall as the screen once it is known
                    let (_, screen_h) = home_size();
                    if (state.get_screen_height() - screen_h).abs() > 0.5 {
                        state.set_screen_height(screen_h);
                    }
                    overlay_resize(&ui, state.get_overlay_mode(), home_size.as_ref());

                    let (time, date) = shellbackend::clock();
                    state.set_clock(time.clone().into());
                    state.set_date(date.into());

                    let mut latest = None;
                    while let Ok(snapshot) = backend.snapshots.try_recv() {
                        latest = Some(snapshot);
                    }
                    if let Some(snap) = latest {
                        let pal = plasma_mobile::theme::active_theme().to_palette();
                        if *last_pal.borrow() != pal {
                            *last_pal.borrow_mut() = pal;
                            apply_shell_theme(&ui, &pal);
                        }
                        let dark = !pal.is_light;
                        state.set_dark(dark);
                        state.set_dnd(backend.dnd());
                        state.set_autohide(snap.autohide);
                        let mut ic = icons.borrow_mut();

                        let signature: Vec<(String, String, bool, String)> = snap
                            .tiles
                            .iter()
                            .map(|t| (t.id.to_owned(), t.status.clone(), t.on, format!("{dark}{}", t.icons.first().copied().unwrap_or(""))))
                            .collect();
                        if *tile_signature.borrow() != signature {
                            *tile_signature.borrow_mut() = signature;
                            tiles.set_vec(
                                snap.tiles
                                    .iter()
                                    .map(|t| QsTile {
                                        id: t.id.into(),
                                        title: t.title.into(),
                                        status: t.status.clone().into(),
                                        icon: ic.load_px(&t.icons, dark || t.on, 16),
                                        pinned_icon: ic.load_px(&t.icons, dark || t.on, 22),
                                        on: t.on,
                                        closes: t.closes,
                                    })
                                    .collect::<Vec<_>>(),
                            );
                        }

                        if let Some(value) = snap.brightness {
                            state.set_brightness_available(true);
                            if !state.get_brightness_dragging() {
                                state.set_brightness(value);
                            }
                        } else {
                            state.set_brightness_available(false);
                        }

                        let sb_px = (plasma_mobile::appconfig::statusbar_height() * 0.57)
                            .round()
                            .max(16.0) as u32;
                        state.set_show_signal(snap.has_modem);
                        if snap.has_modem {
                            state.set_ind_signal(ic.load_px(&[shellbackend::mobile_icon_name(snap.modem_signal), "network-mobile"], dark, sb_px));
                        }
                        state.set_show_bluetooth(snap.bt_on);
                        if snap.bt_on {
                            state.set_ind_bluetooth(ic.load_px(&["bluetooth-active", "network-bluetooth-activated", "network-bluetooth"], dark, sb_px));
                        }
                        state.set_show_wifi(snap.wifi_on);
                        if snap.wifi_on {
                            let name = shellbackend::wifi_icon_name(snap.wifi_connected, snap.wifi_signal);
                            state.set_ind_wifi(ic.load_px(&[name, "network-wireless"], dark, sb_px));
                        }
                        match snap.volume {
                            Some((level, muted)) => {
                                state.set_show_volume(true);
                                state.set_volume_muted(muted);
                                if !state.get_volume_dragging() {
                                    state.set_volume((level as f32 / 100.0).clamp(0.0, 1.0));
                                }
                                let name = if muted || level == 0 {
                                    "audio-volume-muted"
                                } else if level < 34 {
                                    "audio-volume-low"
                                } else if level < 67 {
                                    "audio-volume-medium"
                                } else {
                                    "audio-volume-high"
                                };
                                state.set_ind_volume(ic.load_px(&[name, "audio-volume-high"], dark, sb_px));
                                state.set_icon_volume_osd(ic.load_px(&[name, "audio-volume-high"], dark, 22));
                            }
                            None => {
                                state.set_show_volume(false);
                                let fallback = if state.get_volume_muted() { "audio-volume-muted" } else { "audio-volume-high" };
                                state.set_ind_volume(ic.load_px(&[fallback, "audio-volume-high"], dark, sb_px));
                                state.set_icon_volume_osd(ic.load_px(&[fallback, "audio-volume-high"], dark, 22));
                            }
                        }
                        match snap.mic_volume {
                            Some((level, muted)) => {
                                state.set_mic_muted(muted);
                                if !state.get_mic_dragging() {
                                    state.set_mic_volume((level as f32 / 100.0).clamp(0.0, 1.0));
                                }
                                let name = if muted || level == 0 {
                                    "microphone-sensitivity-muted"
                                } else if level < 34 {
                                    "microphone-sensitivity-low"
                                } else if level < 67 {
                                    "microphone-sensitivity-medium"
                                } else {
                                    "microphone-sensitivity-high"
                                };
                                state.set_icon_mic_osd(ic.load_px(&[name, "audio-input-microphone"], dark, 22));
                            }
                            None => {
                                let fallback = if state.get_mic_muted() { "microphone-sensitivity-muted" } else { "microphone-sensitivity-high" };
                                state.set_icon_mic_osd(ic.load_px(&[fallback, "audio-input-microphone"], dark, 22));
                            }
                        }
                        if !snap.output_devices.is_empty() && *out_dev_sig.borrow() != snap.output_devices {
                            *out_dev_sig.borrow_mut() = snap.output_devices.clone();
                            if let Some(def) = snap.output_devices.iter().find(|d| d.default).or_else(|| snap.output_devices.first()) {
                                state.set_active_output_name(def.name.clone().into());
                            }
                            out_devs.set_vec(
                                snap.output_devices
                                    .iter()
                                    .map(|d| AudioDeviceItem {
                                        id: d.id as i32,
                                        name: d.name.clone().into(),
                                        is_default: d.default,
                                    })
                                    .collect::<Vec<_>>(),
                            );
                        }
                        if !snap.input_devices.is_empty() && *in_dev_sig.borrow() != snap.input_devices {
                            *in_dev_sig.borrow_mut() = snap.input_devices.clone();
                            if let Some(def) = snap.input_devices.iter().find(|d| d.default).or_else(|| snap.input_devices.first()) {
                                state.set_active_input_name(def.name.clone().into());
                            }
                            in_devs.set_vec(
                                snap.input_devices
                                    .iter()
                                    .map(|d| AudioDeviceItem {
                                        id: d.id as i32,
                                        name: d.name.clone().into(),
                                        is_default: d.default,
                                    })
                                    .collect::<Vec<_>>(),
                            );
                        }
                        match snap.battery {
                            Some((percent, charging)) => {
                                state.set_battery_text(format!("{percent}%").into());
                                state.set_ind_battery(ic.load_px(&[shellbackend::battery_icon_name(Some((percent, charging))), "battery"], dark, sb_px));
                            }
                            None => state.set_battery_text("".into()),
                        }

                        // Sync MPRIS2 media player state into Quick Settings
                        *media_bus.borrow_mut() = snap.media.bus_name.clone();
                        state.set_media_active(snap.media.active);
                        state.set_media_playing(snap.media.playing);
                        state.set_media_title(snap.media.title.clone().into());
                        state.set_media_artist(snap.media.artist.clone().into());
                        state.set_media_player(snap.media.player_name.clone().into());
                        if !snap.media.active || snap.media.art_url.is_empty() {
                            if !last_media_art.borrow().is_empty() {
                                last_media_art.borrow_mut().clear();
                                state.set_media_art(slint::Image::default());
                            }
                        } else if *last_media_art.borrow() != snap.media.art_url {
                            *last_media_art.borrow_mut() = snap.media.art_url.clone();
                            state.set_media_art(load_media_art(&snap.media.art_url));
                        }
                    }

                    // Drain COW-forked crash reports from rustma-zygote periodically (~600ms)
                    let tick = crash_poll_ticks.get().wrapping_add(1);
                    crash_poll_ticks.set(tick);
                    if tick % 4 == 0 {
                        for (app, reason) in plasma_mobile::zygote::drain_crash_reports() {
                            let summary = format!("{app} stopped unexpectedly");
                            shellbackend::report_app_error(&app, &summary, &reason);
                        }
                    }

                    while let Ok(event) = backend.events.try_recv() {
                        match event {
                            shellbackend::NotifEvent::Show { id, app, icon, desktop_entry, summary, body, transient } => {
                                let dark = state.get_dark();
                                let image = icons.borrow_mut().load_px(&[icon.as_str(), desktop_entry.as_str(), "preferences-desktop-notification"], dark, 16);
                                let item = NotifItem {
                                    id: id as i32,
                                    app: if app.is_empty() { desktop_entry.clone().into() } else { app.into() },
                                    summary: summary.into(),
                                    body: body.into(),
                                    time: time.clone().into(),
                                    icon: image,
                                };
                                if !transient {
                                    let existing = (0..notifs.row_count()).find(|i| notifs.row_data(*i).map(|n| n.id == id as i32).unwrap_or(false));
                                    match existing {
                                        Some(index) => notifs.set_row_data(index, item.clone()),
                                        None => notifs.insert(0, item.clone()),
                                    }
                                }
                                entries.borrow_mut().insert(id as i32, desktop_entry);
                                if !backend.dnd() {
                                    state.set_popup(item);
                                    state.set_popup_visible(true);
                                    let weak = weak.clone();
                                    popup_timer.start(slint::TimerMode::SingleShot, Duration::from_secs(6), move || {
                                        if let Some(ui) = weak.upgrade() {
                                            ui.global::<ShellState>().set_popup_visible(false);
                                        }
                                    });
                                }
                            }
                            shellbackend::NotifEvent::Close(id) => {
                                if let Some(index) = (0..notifs.row_count()).find(|i| notifs.row_data(*i).map(|n| n.id == id as i32).unwrap_or(false)) {
                                    notifs.remove(index);
                                }
                            }
                        }
                    }
                });
            }

            Box::new((timer, backend, popup_timer, icons, tiles, notifs, out_devs, in_devs, entries, tile_signature, out_dev_sig, in_dev_sig, media_bus, last_media_art, crash_poll_ticks))
        }
    };
}

shell_glue!(attach_overlay_shell, overlay_ui);

/// Sizes the overlay window: a thin strip normally, a little taller for the heads-up
/// notification and the whole screen while the drawer or power menu is shown, so that
/// it never covers an application it has no business covering.
fn overlay_resize(window: &overlay_ui::Main, mode: i32, home_size: &dyn Fn() -> (f32, f32)) {
    let (width, height) = home_size();
    let width = if width > 1.0 { width } else { 360.0 };
    let wanted = match mode {
        2 => height.max(200.0),
        1 => 156.0 + (plasma_mobile::appconfig::statusbar_height() - 28.0).max(0.0),
        _ => plasma_mobile::appconfig::statusbar_height() + 6.0,
    };
    let current = window.window().size().to_logical(window.window().scale_factor());
    if (current.width - width).abs() > 0.5 || (current.height - wanted).abs() > 0.5 {
        window.window().set_size(slint::LogicalSize::new(width, wanted));
        // The compositor resizes asynchronously and the new buffer is otherwise only
        // painted on the next input event: ask for a few repaints.
        window.window().request_redraw();
        for delay in [40u64, 120, 300] {
            let weak = window.as_weak();
            slint::Timer::single_shot(Duration::from_millis(delay), move || {
                if let Some(ui) = weak.upgrade() {
                    ui.window().request_redraw();
                }
            });
        }
    }
}

/// Returns true when the user enabled Memory saver (`[General] LowMemory=true`)
/// or `PLASMA_MOBILE_LOW_MEMORY=1`. Skips blur buffers, cuts icon decode size,
/// and minimizes resident Slint resources to stay within 50-60 MB RSS.
pub(crate) fn low_memory_mode() -> bool {
    if cfg!(feature = "lite") {
        return true;
    }
    if matches!(
        env::var("PLASMA_MOBILE_LOW_MEMORY").ok().as_deref(),
        Some("1") | Some("true") | Some("yes")
    ) {
        return true;
    }
    plasma_mobile::appconfig::read_value("General", "LowMemory")
        .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
        .unwrap_or(false)
}

/// Managed on-screen keyboard window ("Plasma Mobile Keyboard") pinned flush to the
/// bottom edge by the KWin policy script, used for external apps via NavBar and Quick Settings.
/// The Slint window is created lazily on first `show()` to save ~6-8 MB RAM when unused.
pub(crate) struct KeyboardPanel {
    pub(crate) window: RefCell<Option<keyboard_ui::Main>>,
    shown: Arc<AtomicBool>,
    window_visible: Rc<std::cell::Cell<bool>>,
    anim_gen: Rc<std::cell::Cell<u64>>,
    last_default_lang: Arc<AtomicI32>,
    haptics_enabled: Arc<AtomicBool>,
    sound_enabled: Arc<AtomicBool>,
    home_size: Rc<dyn Fn() -> (f32, f32)>,
    listeners: RefCell<Vec<Box<dyn Fn(bool)>>>,
    self_weak: RefCell<std::rc::Weak<KeyboardPanel>>,
}

impl KeyboardPanel {
    fn sync_settings_on(
        window: &keyboard_ui::Main,
        last_default_lang: &AtomicI32,
        haptics_enabled: &AtomicBool,
        sound_enabled: &AtomicBool,
    ) -> plasma_mobile::appconfig::KeyboardConfig {
        let cfg = plasma_mobile::appconfig::keyboard_config();
        apply_keyboard_panel_theme(window, &plasma_mobile::theme::active_theme().to_palette());
        window.set_enabled_languages(ModelRc::new(VecModel::from(cfg.enabled_languages.clone())));
        window.set_show_number_hints(cfg.show_number_hints);
        window.set_magnifier_enabled(cfg.key_magnifier);
        window.set_auto_capitalize(cfg.auto_capitalize);
        window.set_kb_height_preset(cfg.height_preset);
        haptics_enabled.store(cfg.haptics_enabled, Ordering::Relaxed);
        sound_enabled.store(cfg.sound_enabled, Ordering::Relaxed);
        let prev = last_default_lang.swap(cfg.default_language, Ordering::AcqRel);
        let default_changed = prev != cfg.default_language;
        if default_changed || !cfg.enabled_languages.contains(&window.get_language()) {
            window.set_language(cfg.default_language);
        }
        cfg
    }

    pub(crate) fn new(home_size: Rc<dyn Fn() -> (f32, f32)>) -> Rc<KeyboardPanel> {
        let panel = Rc::new(KeyboardPanel {
            window: RefCell::new(None),
            shown: Arc::new(AtomicBool::new(false)),
            window_visible: Rc::new(std::cell::Cell::new(false)),
            anim_gen: Rc::new(std::cell::Cell::new(0)),
            last_default_lang: Arc::new(AtomicI32::new(i32::MIN)),
            haptics_enabled: Arc::new(AtomicBool::new(true)),
            sound_enabled: Arc::new(AtomicBool::new(false)),
            home_size,
            listeners: RefCell::new(Vec::new()),
            self_weak: RefCell::new(std::rc::Weak::new()),
        });
        *panel.self_weak.borrow_mut() = Rc::downgrade(&panel);
        panel
    }

    fn ensure_window(&self) -> std::cell::Ref<'_, keyboard_ui::Main> {
        if self.window.borrow().is_none() {
            let window = keyboard_ui::Main::new().expect("virtual keyboard panel window");
            window.set_show_gesture_pill(true);
            window.set_panel_open(false);
            Self::sync_settings_on(
                &window,
                &self.last_default_lang,
                &self.haptics_enabled,
                &self.sound_enabled,
            );
            let injector = Rc::new(RefCell::new(plasma_mobile::uinput_kb::KeyInjector::new(
                env::var_os("RUSTMA_HEADLESS").is_none(),
            )));
            {
                let haptics_enabled = self.haptics_enabled.clone();
                let sound_enabled = self.sound_enabled.clone();
                window.on_key_pressed(move |key| {
                    plasma_mobile::appconfig::trigger_key_feedback(
                        haptics_enabled.load(Ordering::Relaxed),
                        sound_enabled.load(Ordering::Relaxed),
                    );
                    injector.borrow_mut().send_key(key.as_str());
                });
            }
            window.on_open_settings(|| {
                std::thread::spawn(|| shellbackend::open_settings("kcm_plasmakeyboard"));
            });
            {
                let weak_panel = self.self_weak.borrow().clone();
                window.on_hide_requested(move || {
                    if let Some(panel) = weak_panel.upgrade() {
                        panel.hide();
                    }
                });
            }
            // Event-driven config & theme watch via Linux inotify.
            {
                let weak = window.as_weak();
                let shown_flag = self.shown.clone();
                let last_default_lang = self.last_default_lang.clone();
                let haptics_enabled = self.haptics_enabled.clone();
                let sound_enabled = self.sound_enabled.clone();
                let last_stamp = Arc::new(Mutex::new((
                    plasma_mobile::theme::theme_content_stamp(),
                    plasma_mobile::appconfig::keyboard_config(),
                )));
                watch_config_and_themes(move || {
                    let now = (
                        plasma_mobile::theme::theme_content_stamp(),
                        plasma_mobile::appconfig::keyboard_config(),
                    );
                    let changed = last_stamp
                        .lock()
                        .map(|mut prev| {
                            if *prev != now {
                                *prev = now;
                                true
                            } else {
                                false
                            }
                        })
                        .unwrap_or(true);
                    if !changed {
                        return;
                    }
                    let weak = weak.clone();
                    let shown_flag = shown_flag.clone();
                    let last_default_lang = last_default_lang.clone();
                    let haptics_enabled = haptics_enabled.clone();
                    let sound_enabled = sound_enabled.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(ui) = weak.upgrade() {
                            let cfg = Self::sync_settings_on(
                                &ui,
                                &last_default_lang,
                                &haptics_enabled,
                                &sound_enabled,
                            );
                            if shown_flag.load(Ordering::Acquire) {
                                let wanted_h = cfg.window_height_px();
                                let current = ui.window().size().to_logical(ui.window().scale_factor());
                                let width = if current.width > 1.0 { current.width } else { 360.0 };
                                if (current.height - wanted_h).abs() > 0.5 {
                                    ui.window().set_size(slint::LogicalSize::new(width, wanted_h));
                                }
                            }
                        }
                    });
                });
            }
            *self.window.borrow_mut() = Some(window);
        }
        std::cell::Ref::map(self.window.borrow(), |opt| opt.as_ref().unwrap())
    }

    pub(crate) fn apply_theme(&self, pal: &plasma_mobile::theme::ThemePalette) {
        if let Some(window) = self.window.borrow().as_ref() {
            apply_keyboard_panel_theme(window, pal);
        }
    }

    pub(crate) fn on_visibility_changed(&self, f: impl Fn(bool) + 'static) {
        self.listeners.borrow_mut().push(Box::new(f));
    }

    fn notify(&self, visible: bool) {
        shellbackend::set_keyboard_panel_visible(visible);
        for cb in self.listeners.borrow().iter() {
            cb(visible);
        }
    }

    pub(crate) fn show(&self) {
        let gen = self.anim_gen.get().wrapping_add(1);
        self.anim_gen.set(gen);
        self.shown.store(true, Ordering::Release);

        let window = self.ensure_window();
        let cfg = Self::sync_settings_on(
            &window,
            &self.last_default_lang,
            &self.haptics_enabled,
            &self.sound_enabled,
        );
        let (width, _) = (self.home_size)();
        let width = if width > 1.0 { width } else { 360.0 };
        let wanted_h = cfg.window_height_px();
        let current = window.window().size().to_logical(window.window().scale_factor());
        if (current.width - width).abs() > 0.5 || (current.height - wanted_h).abs() > 0.5 {
            window.window().set_size(slint::LogicalSize::new(width, wanted_h));
        }

        if !self.window_visible.get() {
            window.set_panel_open(false);
            let _ = window.show();
            self.window_visible.set(true);
            window.window().request_redraw();
            for delay in [25u64, 55] {
                let weak = window.as_weak();
                let anim_gen = self.anim_gen.clone();
                slint::Timer::single_shot(Duration::from_millis(delay), move || {
                    if anim_gen.get() == gen {
                        if let Some(ui) = weak.upgrade() {
                            ui.window().request_redraw();
                        }
                    }
                });
            }
            let weak = window.as_weak();
            let shown = self.shown.clone();
            let anim_gen = self.anim_gen.clone();
            slint::Timer::single_shot(Duration::from_millis(75), move || {
                if anim_gen.get() == gen && shown.load(Ordering::Acquire) {
                    if let Some(ui) = weak.upgrade() {
                        ui.set_panel_open(true);
                        ui.window().request_redraw();
                    }
                }
            });
            for delay in [110u64, 200, 330] {
                let weak = window.as_weak();
                slint::Timer::single_shot(Duration::from_millis(delay), move || {
                    if let Some(ui) = weak.upgrade() {
                        ui.window().request_redraw();
                    }
                });
            }
        } else {
            window.set_panel_open(true);
            window.window().request_redraw();
            for delay in [40u64, 120, 260] {
                let weak = window.as_weak();
                slint::Timer::single_shot(Duration::from_millis(delay), move || {
                    if let Some(ui) = weak.upgrade() {
                        ui.window().request_redraw();
                    }
                });
            }
        }
        drop(window);
        self.notify(true);
    }

    pub(crate) fn hide(&self) {
        let gen = self.anim_gen.get().wrapping_add(1);
        self.anim_gen.set(gen);
        self.shown.store(false, Ordering::Release);
        if let Some(window) = self.window.borrow().as_ref() {
            window.set_lang_picker_visible(false);
            window.set_panel_open(false);
            window.window().request_redraw();
            if self.window_visible.get() {
                for delay in [40u64, 120, 210] {
                    let weak = window.as_weak();
                    slint::Timer::single_shot(Duration::from_millis(delay), move || {
                        if let Some(ui) = weak.upgrade() {
                            ui.window().request_redraw();
                        }
                    });
                }
                let weak = window.as_weak();
                let shown = self.shown.clone();
                let window_visible = self.window_visible.clone();
                let anim_gen = self.anim_gen.clone();
                slint::Timer::single_shot(Duration::from_millis(250), move || {
                    if anim_gen.get() == gen && !shown.load(Ordering::Acquire) {
                        if let Some(ui) = weak.upgrade() {
                            let _ = ui.hide();
                        }
                        window_visible.set(false);
                    }
                });
            }
        }
        recents::set_virtual_keyboard_active(false);
        self.notify(false);
    }

    pub(crate) fn toggle(&self) -> bool {
        if self.shown.load(Ordering::Acquire) {
            self.hide();
            false
        } else {
            self.show();
            true
        }
    }
}

/// Bottom gesture bar: only shown while an application is in front (so the homescreen
/// keeps its own bottom gestures) and never in docked mode, where apps are normal windows.
pub(crate) struct NavBar {
    pub(crate) window: navbar_ui::Main,
    pub(crate) shown: Arc<AtomicBool>,
    pub(crate) height_px: Arc<AtomicI32>,
}

impl NavBar {
    pub(crate) fn new(home_size: Rc<dyn Fn() -> (f32, f32)>, kb_panel: Rc<KeyboardPanel>) -> Rc<NavBar> {
        let window = navbar_ui::Main::new().expect("navigation bar window");
        let editor = plasma_mobile::appconfig::editor_config();
        apply_navbar_editor_config(&window, &editor, false);
        window.on_go_home(recents::go_home);
        window.on_toggle_keyboard(move || {
            kb_panel.toggle();
        });
        let _ = home_size;
        Rc::new(NavBar {
            window,
            shown: Arc::new(AtomicBool::new(false)),
            height_px: Arc::new(AtomicI32::new(editor.navbar_height)),
        })
    }

    pub(crate) fn update(&self, home_size: &dyn Fn() -> (f32, f32), app_visible: bool) {
        let want = recents::manage_windows()
            && app_visible
            && !shellbackend::flag("convergenceModeEnabled", false);
        let (width, _) = home_size();
        if want && !self.shown.load(Ordering::Acquire) {
            let _ = self.window.show();
            self.shown.store(true, Ordering::Release);
        } else if !want && self.shown.load(Ordering::Acquire) {
            let _ = self.window.hide();
            self.shown.store(false, Ordering::Release);
        }
        if want {
            let wanted_h = self.height_px.load(Ordering::Relaxed) as f32;
            let current = self.window.window().size().to_logical(self.window.window().scale_factor());
            if (current.width - width).abs() > 0.5 || (current.height - wanted_h).abs() > 0.5 {
                self.window.window().set_size(slint::LogicalSize::new(width, wanted_h));
            }
        }
    }
}

pub(crate) fn make_home_size<T: ComponentHandle + 'static>(weak: slint::Weak<T>) -> Rc<dyn Fn() -> (f32, f32)> {
    Rc::new(move || {
        weak.upgrade()
            .map(|w| {
                let size = w.window().size().to_logical(w.window().scale_factor());
                if size.width > 1.0 && size.height > 1.0 {
                    (size.width, size.height)
                } else {
                    (
                        env::var("PLASMA_MOBILE_WIDTH").ok().and_then(|v| v.parse().ok()).unwrap_or(360.0),
                        env::var("PLASMA_MOBILE_HEIGHT").ok().and_then(|v| v.parse().ok()).unwrap_or(720.0),
                    )
                }
            })
            .unwrap_or((360.0, 720.0))
    })
}

/// Development aid: PLASMA_MOBILE_DEBUG_DRAWER=full|pinned opens the drawer at start-up,
/// PLASMA_MOBILE_DEBUG_POWER=1 opens the power menu, PLASMA_MOBILE_DEBUG_VOLUME=1 opens Volume OSD.
pub(crate) fn debug_open_drawer(weak: slint::Weak<overlay_ui::Main>) {
    if env::var("PLASMA_MOBILE_DEBUG_POWER").is_ok() {
        let weak = weak.clone();
        slint::Timer::single_shot(Duration::from_millis(900), move || {
            if let Some(ui) = weak.upgrade() {
                ui.global::<overlay_ui::ShellState>().set_power_menu_visible(true);
            }
        });
    }
    if env::var("PLASMA_MOBILE_DEBUG_VOLUME").is_ok() {
        let weak = weak.clone();
        slint::Timer::single_shot(Duration::from_millis(900), move || {
            if let Some(ui) = weak.upgrade() {
                let state = ui.global::<overlay_ui::ShellState>();
                if state.get_output_devices().row_count() == 0 {
                    state.set_output_devices(ModelRc::new(VecModel::from(vec![
                        overlay_ui::AudioDeviceItem {
                            id: 47,
                            name: "Built-in Audio Analog Stereo".into(),
                            is_default: true,
                        },
                        overlay_ui::AudioDeviceItem {
                            id: 58,
                            name: "HDMI / DisplayPort".into(),
                            is_default: false,
                        },
                    ])));
                    state.set_active_output_name("Built-in Audio Analog Stereo".into());
                }
                if state.get_input_devices().row_count() == 0 {
                    state.set_input_devices(ModelRc::new(VecModel::from(vec![
                        overlay_ui::AudioDeviceItem {
                            id: 48,
                            name: "Built-in Audio Microphone".into(),
                            is_default: true,
                        },
                        overlay_ui::AudioDeviceItem {
                            id: 59,
                            name: "USB Headset Microphone".into(),
                            is_default: false,
                        },
                    ])));
                    state.set_active_input_name("Built-in Audio Microphone".into());
                }
                state.set_volume_osd_visible(true);
            }
        });
    }
    let full = match env::var("PLASMA_MOBILE_DEBUG_DRAWER").as_deref() {
        Ok("full") => true,
        Ok("pinned") => false,
        _ => return,
    };
    slint::Timer::single_shot(Duration::from_millis(900), move || {
        if let Some(ui) = weak.upgrade() {
            ui.invoke_open_drawer(full);
        }
    });
}

/// Longest edge of the decoded wallpaper while the screen size is still unknown.
#[cfg(feature = "lite")]
const WALLPAPER_MAX_EDGE: u32 = 720;
#[cfg(not(feature = "lite"))]
const WALLPAPER_MAX_EDGE: u32 = 2560;

/// `[Assets] wallpaper_size` in plasmamobilerc: `auto` (crop to the screen),
/// `original`, or a fixed `WIDTHxHEIGHT`.
fn wallpaper_setting() -> String {
    plasma_mobile::appconfig::read_value("Assets", "wallpaper_size")
        .map(|value| value.trim().to_ascii_lowercase())
        .unwrap_or_else(|| "auto".to_string())
}

/// Centre-crops the wallpaper to the target aspect ratio and shrinks it to the
/// target size (never upscales), so only the visible pixels stay in RAM.
fn load_wallpaper_sized(path: &Path, screen: Option<(u32, u32)>) -> Option<slint::Image> {
    let setting = wallpaper_setting();
    if setting == "original" {
        return slint::Image::load_from_path(path).ok();
    }
    let fixed = setting
        .split_once('x')
        .and_then(|(w, h)| Some((w.parse::<u32>().ok()?, h.parse::<u32>().ok()?)))
        .filter(|(w, h)| *w > 0 && *h > 0);
    let target = fixed.or(screen);
    let fits = image::image_dimensions(path).is_ok_and(|(w, h)| w.max(h) <= WALLPAPER_MAX_EDGE);
    if target.is_none() && fits {
        return slint::Image::load_from_path(path).ok();
    }
    let cache = target.and_then(|size| wallpaper_cache_file(path, size));
    if let Some(cached) = cache.as_deref().filter(|file| file.is_file()) {
        if let Ok(image) = slint::Image::load_from_path(cached) {
            return Some(image);
        }
    }
    let Ok(source) = image::open(path) else {
        // Formats the `image` crate cannot read (SVG) stay on Slint's loader.
        return slint::Image::load_from_path(path).ok();
    };
    let (tw, th) = target.unwrap_or((WALLPAPER_MAX_EDGE, WALLPAPER_MAX_EDGE));
    let (sw, sh) = (source.width(), source.height());
    let cropped = if target.is_some() {
        let (w, h) = if sw as u64 * th as u64 > sh as u64 * tw as u64 {
            (((sh as u64 * tw as u64 / th as u64) as u32).max(1), sh)
        } else {
            (sw, ((sw as u64 * th as u64 / tw as u64) as u32).max(1))
        };
        source.crop_imm((sw - w) / 2, (sh - h) / 2, w, h)
    } else {
        source
    };
    let rgba = if cropped.width() > tw || cropped.height() > th {
        cropped.thumbnail(tw, th).into_rgba8()
    } else {
        cropped.into_rgba8()
    };
    if let Some(file) = cache {
        // Write then rename, so an interrupted save never leaves a broken entry.
        let partial = file.with_extension("tmp");
        if rgba.save_with_format(&partial, image::ImageFormat::Png).is_ok() {
            let _ = fs::rename(&partial, &file);
        }
    }
    Some(slint::Image::from_rgba8(
        slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
            rgba.as_raw(),
            rgba.width(),
            rgba.height(),
        ),
    ))
}

/// Cache entry for a wallpaper cropped to `size`, keyed by source path,
/// modification time and length, so a changed picture is processed again.
fn wallpaper_cache_file(source: &Path, size: (u32, u32)) -> Option<PathBuf> {
    use std::hash::{Hash, Hasher};
    let meta = fs::metadata(source).ok()?;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (source, meta.modified().ok()?, meta.len()).hash(&mut hasher);
    let dir = env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))?
        .join("plasma-mobile")
        .join("wallpapers");
    fs::create_dir_all(&dir).ok()?;
    Some(dir.join(format!("{:016x}-{}x{}.png", hasher.finish(), size.0, size.1)))
}

/// Re-crops the wallpaper when the window size changes (first mapping, rotation).
pub(crate) fn watch_wallpaper_size<T: ComponentHandle + 'static>(
    window: &T,
    apply: impl Fn(&T, slint::Image) + 'static,
) -> slint::Timer {
    let weak = window.as_weak();
    let last = std::cell::Cell::new((0u32, 0u32));
    let timer = slint::Timer::default();
    let mut ticks = 0u32;
    timer.start(slint::TimerMode::Repeated, Duration::from_secs(1), move || {
        // Icons, fonts and layout have settled by now: give the free pages back.
        ticks = ticks.saturating_add(1);
        if ticks == 8 {
            release_free_heap();
        }
        let Some(ui) = weak.upgrade() else { return };
        let size = ui.window().size();
        #[cfg(feature = "lite")]
        let size = {
            let longest = size.width.max(size.height);
            if longest > WALLPAPER_MAX_EDGE {
                let scale = WALLPAPER_MAX_EDGE as f64 / longest as f64;
                (
                    ((size.width as f64 * scale).round() as u32).max(1),
                    ((size.height as f64 * scale).round() as u32).max(1),
                )
            } else {
                (size.width, size.height)
            }
        };
        #[cfg(not(feature = "lite"))]
        let size = (size.width, size.height);
        if size.0 < 2 || size.1 < 2 || size == last.get() || wallpaper_setting() != "auto" {
            return;
        }
        last.set(size);
        if let Some(path) = wallpaper_path() {
            if let Some(image) = load_wallpaper_sized(&path, Some(size)) {
                apply(&ui, image);
                release_free_heap();
            }
        }
    });
    timer
}

/// Returns memory freed after image decoding to the kernel; glibc otherwise
/// tends to keep those pages resident for the lifetime of the shell.
pub(crate) fn release_free_heap() {
    #[cfg(target_env = "gnu")]
    // SAFETY: malloc_trim only releases unused allocator pages.
    unsafe {
        libc::malloc_trim(0);
    }
}

pub(crate) fn load_wallpaper_pair() -> (slint::Image, slint::Image) {
    let low_mem = low_memory_mode();
    if let Some(wallpaper) = wallpaper_path() {
        if let Some(sharp) = load_wallpaper_sized(&wallpaper, None) {
            let blurred = if low_mem {
                slint::Image::default()
            } else {
                blurred_wallpaper(&wallpaper)
                    .and_then(|p| slint::Image::load_from_path(&p).ok())
                    .unwrap_or_else(|| sharp.clone())
            };
            release_free_heap();
            return (sharp, blurred);
        }
    }
    let is_light = plasma_mobile::theme::active_theme().is_light;
    let sharp = plasma_mobile::standalone::procedural_wallpaper_image(is_light);
    let blurred = if low_mem {
        slint::Image::default()
    } else {
        plasma_mobile::standalone::procedural_blurred_wallpaper_image(is_light)
    };
    release_free_heap();
    (sharp, blurred)
}

pub(crate) fn backdrop_image() -> Option<slint::Image> {
    if low_memory_mode() {
        return None;
    }
    if let Some(wallpaper) = wallpaper_path() {
        if let Some(blurred) = blurred_wallpaper(&wallpaper) {
            if let Ok(img) = slint::Image::load_from_path(&blurred) {
                return Some(img);
            }
        }
    }
    let is_light = plasma_mobile::theme::active_theme().is_light;
    Some(plasma_mobile::standalone::procedural_blurred_wallpaper_image(is_light))
}

/// Static icons of the shade, power menu, volume OSD and notification list,
/// each rasterised at its exact logical display size (1:1 pixel match).
pub(crate) fn load_shell_icons(ic: &mut shellbackend::IconCache, state: &overlay_ui::ShellState<'_>) {
    state.set_icon_brightness_low(ic.load_px(&["low-brightness", "display-brightness-low", "brightness-low"], true, 22));
    state.set_icon_brightness_high(ic.load_px(&["high-brightness", "display-brightness-high", "brightness-high"], true, 22));
    state.set_icon_close(ic.load_px(&["window-close", "dialog-close", "edit-delete"], true, 16));
    state.set_icon_clear(ic.load_px(&["edit-clear-history", "edit-clear-all", "edit-clear"], true, 16));
    state.set_icon_dnd(ic.load_px(&["notifications-disabled", "notifications"], true, 16));
    state.set_icon_sleep(ic.load_px(&["system-suspend", "system-sleep"], true, 32));
    state.set_icon_reboot(ic.load_px(&["system-reboot", "system-restart"], true, 32));
    state.set_icon_poweroff(ic.load_px(&["system-shutdown"], true, 32));
    state.set_icon_cancel(ic.load_px(&["dialog-cancel", "window-close"], true, 32));
    state.set_icon_user(ic.load_px(&["user-identity", "avatar-default"], true, 44));
    state.set_icon_settings(ic.load_px(&["configure", "settings-configure", "preferences-system"], true, 16));
    state.set_icon_mic_osd(ic.load_px(&["microphone-sensitivity-high", "audio-input-microphone"], true, 22));
    state.set_icon_media_prev(ic.load_px(&["media-skip-backward", "media-seek-backward"], true, 18));
    state.set_icon_media_play(ic.load_px(&["media-playback-start"], true, 18));
    state.set_icon_media_pause(ic.load_px(&["media-playback-pause"], true, 18));
    state.set_icon_media_next(ic.load_px(&["media-skip-forward", "media-seek-forward"], true, 18));
    state.set_icon_media_fallback(ic.load_px(&["audio-x-generic", "audio-volume-high"], true, 24));
}

fn decode_file_url(url: &str) -> Option<PathBuf> {
    let raw = if let Some(rest) = url.strip_prefix("file://localhost") {
        rest
    } else if let Some(rest) = url.strip_prefix("file://") {
        rest
    } else if url.starts_with('/') {
        url
    } else {
        return None;
    };
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
            if let Some(val) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(val);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    let decoded = String::from_utf8(out).ok()?;
    let path = PathBuf::from(decoded);
    path.is_file().then_some(path)
}

fn load_media_art(art_url: &str) -> slint::Image {
    let Some(path) = decode_file_url(art_url) else {
        return slint::Image::default();
    };
    let Ok(img) = image::open(&path) else {
        return slint::Image::default();
    };
    let rgba = img
        .resize_to_fill(48, 48, image::imageops::FilterType::Triangle)
        .into_rgba8();
    slint::Image::from_rgba8(
        slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
            rgba.as_raw(),
            rgba.width(),
            rgba.height(),
        ),
    )
}

/// Area-averaging downscale so the longest edge is at most `cap` (no-op if already smaller).
pub(crate) fn shrink_rgba(width: u32, height: u32, rgba: Vec<u8>, cap: u32) -> (u32, u32, Vec<u8>) {
    let longest = width.max(height);
    if cap == 0 || longest <= cap || width == 0 || height == 0 {
        return (width, height, rgba);
    }
    let ratio = cap as f64 / longest as f64;
    let (nw, nh) = (((width as f64 * ratio).round() as u32).max(1), ((height as f64 * ratio).round() as u32).max(1));
    let mut out = vec![0u8; (nw * nh * 4) as usize];
    for y in 0..nh {
        let (y0, y1) = ((y as u64 * height as u64 / nh as u64) as u32, (((y + 1) as u64 * height as u64 + nh as u64 - 1) / nh as u64).min(height as u64) as u32);
        for x in 0..nw {
            let (x0, x1) = ((x as u64 * width as u64 / nw as u64) as u32, (((x + 1) as u64 * width as u64 + nw as u64 - 1) / nw as u64).min(width as u64) as u32);
            let mut acc = [0u32; 4];
            let mut n = 0u32;
            for sy in y0..y1.max(y0 + 1).min(height) {
                for sx in x0..x1.max(x0 + 1).min(width) {
                    let i = ((sy * width + sx) * 4) as usize;
                    for c in 0..4 {
                        acc[c] += rgba[i + c] as u32;
                    }
                    n += 1;
                }
            }
            let o = ((y * nw + x) * 4) as usize;
            for c in 0..4 {
                out[o + c] = (acc[c] / n.max(1)) as u8;
            }
        }
    }
    (nw, nh, out)
}


/// Metadata extracted from a `.desktop` file's `[Desktop Entry]` group.
#[derive(Clone, Debug, Default)]
pub(crate) struct DesktopMeta {
    pub(crate) name: String,
    pub(crate) categories: Vec<&'static str>,
    pub(crate) generic_name: String,
    pub(crate) comment: String,
    pub(crate) keywords: String,
    pub(crate) exec_bin: String,
    pub(crate) startup_wm_class: String,
}

/// Parses `[Desktop Entry]` metadata and maps FreeDesktop `Categories=` to the
/// KDE `plasma-applications.menu` groups shown in Folio's Categories tab.
/// An application may belong to multiple categories (e.g. Graphics + Office).
pub(crate) fn desktop_meta_for(storage_id: &str) -> DesktopMeta {
    let mut meta = DesktopMeta::default();
    let Some(path) = find_desktop_file(storage_id) else {
        meta.categories.push("Lost & Found");
        return meta;
    };
    let Ok(text) = fs::read_to_string(path) else {
        meta.categories.push("Lost & Found");
        return meta;
    };

    let mut in_desktop_entry = false;
    let mut raw_categories: Vec<&str> = Vec::new();
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_desktop_entry = &line[1..line.len() - 1] == "Desktop Entry";
            continue;
        }
        if !in_desktop_entry {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        match key {
            "Name" if meta.name.is_empty() => meta.name = value.to_owned(),
            "Categories" if raw_categories.is_empty() => {
                raw_categories = value
                    .split(';')
                    .map(str::trim)
                    .filter(|entry| !entry.is_empty())
                    .collect();
            }
            "GenericName" if meta.generic_name.is_empty() => meta.generic_name = value.to_owned(),
            "Comment" if meta.comment.is_empty() => meta.comment = value.to_owned(),
            "Keywords" if meta.keywords.is_empty() => meta.keywords = value.to_owned(),
            "StartupWMClass" if meta.startup_wm_class.is_empty() => {
                meta.startup_wm_class = value.to_owned();
            }
            "Exec" if meta.exec_bin.is_empty() => {
                if let Some((prog, _)) = plasma_mobile::standalone::parse_desktop_exec(value) {
                    meta.exec_bin = Path::new(&prog)
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or(&prog)
                        .to_owned();
                }
            }
            _ => {}
        }
    }

    let has = |name: &str| raw_categories.iter().any(|entry| *entry == name);
    let has_prefix = |prefix: &str| raw_categories.iter().any(|entry| entry.starts_with(prefix));

    if has("Development") {
        meta.categories.push("Development");
    }
    let is_science = has("Science")
        || has("Math")
        || has("Astronomy")
        || has("Biology")
        || has("Chemistry")
        || has("Geology")
        || has("MedicalSoftware")
        || has("Physics");
    if is_science && !has("Education") {
        meta.categories.push("Science & Math");
    }
    if has("Education") {
        meta.categories.push("Education");
    }
    if has("Game") {
        meta.categories.push("Games");
    }
    if has("Graphics") {
        meta.categories.push("Graphics");
    }
    if has("Network") {
        meta.categories.push("Internet");
    }
    if has("AudioVideo") || has("Audio") || has("Video") {
        meta.categories.push("Multimedia");
    }
    if has("Office") {
        meta.categories.push("Office");
    }
    if has("Settings") || has("System") || has("TerminalEmulator") {
        meta.categories.push("System");
    }
    if has("Utility")
        || has("TextEditor")
        || has("Accessibility")
        || has_prefix("X-KDE-Utilities-")
    {
        meta.categories.push("Utilities");
    }
    if has("Documentation") {
        meta.categories.push("Help");
    }
    if meta.categories.is_empty() {
        meta.categories.push("Lost & Found");
    }
    meta
}


fn resolved_exec_cache(
) -> &'static std::sync::Mutex<HashMap<String, plasma_mobile::standalone::DesktopLaunchSpec>> {
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<HashMap<String, plasma_mobile::standalone::DesktopLaunchSpec>>> =
        OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn resolve_and_cache_spec(storage_id: &str) -> Option<plasma_mobile::standalone::DesktopLaunchSpec> {
    let key = storage_id.to_ascii_lowercase();
    if let Ok(guard) = resolved_exec_cache().lock() {
        if let Some(spec) = guard.get(&key) {
            if Path::new(&spec.program).is_file() {
                return Some(spec.clone());
            }
        }
    }
    let desktop_file = find_desktop_file(storage_id)?;
    let spec = plasma_mobile::standalone::resolve_desktop_spec(&desktop_file)?;
    if let Ok(mut guard) = resolved_exec_cache().lock() {
        guard.insert(key, spec.clone());
    }
    Some(spec)
}

/// Called on icon pointer-down: resolves the desktop entry into RAM cache and
/// prewarms external app binaries into kernel page cache (`posix_fadvise`)
/// before the finger even lifts. Apps hosted inside `rustma-zygote` are already
/// warm in Copy-On-Write RAM when Zygote is active.
pub(crate) fn prewarm_desktop_entry(storage_id: &str) {
    if storage_id.is_empty() || !plasma_mobile::zygote::prewarm_on_press_enabled() {
        return;
    }
    let storage_id = storage_id.to_owned();
    std::thread::spawn(move || {
        if let Some(spec) = resolve_and_cache_spec(&storage_id) {
            if plasma_mobile::zygote::zygote_enabled()
                && plasma_mobile::zygote::is_zygote_app(&spec.program)
            {
                return;
            }
            let p = Path::new(&spec.program);
            if p.is_file() {
                plasma_mobile::zygote::prewarm_path(p);
            }
        }
    });
}

fn fatal_signal_name(sig: i32) -> Option<&'static str> {
    match sig {
        libc::SIGSEGV => Some("SIGSEGV"),
        libc::SIGABRT => Some("SIGABRT"),
        libc::SIGILL => Some("SIGILL"),
        libc::SIGBUS => Some("SIGBUS"),
        libc::SIGFPE => Some("SIGFPE"),
        libc::SIGSYS => Some("SIGSYS"),
        _ => None,
    }
}

fn read_stderr_snippet(path: &Path, max_bytes: usize) -> String {
    use std::io::{Read, Seek, SeekFrom};

    let Ok(mut file) = fs::File::open(path) else {
        return String::new();
    };
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    if len == 0 {
        return String::new();
    }
    if len > max_bytes as u64 {
        let _ = file.seek(SeekFrom::Start(len - max_bytes as u64));
    }
    let mut buf = Vec::with_capacity(max_bytes.min(len as usize));
    let _ = file.take(max_bytes as u64).read_to_end(&mut buf);
    String::from_utf8_lossy(&buf)
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" | ")
}

fn next_stderr_temp_path() -> PathBuf {
    use std::sync::atomic::AtomicU64;
    static SEQ: AtomicU64 = AtomicU64::new(1);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    PathBuf::from(format!("/tmp/rustma-app-err-{pid}-{seq}-{nanos}.log"))
}

pub(crate) fn launch_desktop_entry(storage_id: &str) {
    use std::os::unix::process::ExitStatusExt;
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};

    static RECENT_LAUNCHES: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();

    let storage_id = storage_id.to_owned();
    std::thread::spawn(move || {
        let meta = desktop_meta_for(&storage_id);
        let app_title = if !meta.name.is_empty() {
            meta.name.clone()
        } else {
            storage_id
                .strip_suffix(".desktop")
                .unwrap_or(&storage_id)
                .to_owned()
        };
        if let Some(win_id) = crate::recents::find_window_for_app(
            &storage_id,
            &meta.exec_bin,
            &meta.startup_wm_class,
        ) {
            crate::recents::activate(&win_id);
            return;
        }
        // Guard against rapid double-taps spawning duplicate processes before KWin maps the window.
        let key = storage_id.to_ascii_lowercase();
        let now = Instant::now();
        let map = RECENT_LAUNCHES.get_or_init(|| Mutex::new(HashMap::new()));
        if let Ok(mut guard) = map.lock() {
            if let Some(&prev) = guard.get(&key) {
                if now.duration_since(prev) < Duration::from_millis(1500) {
                    return;
                }
            }
            guard.insert(key, now);
        }

        // Fast path 1: True COW Zygote + USAP fork-without-exec for the 22
        // Rustma Slint apps (transmits fresh Wayland/D-Bus/locale session env).
        if let Some(spec) = resolve_and_cache_spec(&storage_id) {
            if !spec.terminal && spec.working_dir.is_none() {
                if plasma_mobile::zygote::spawn_cow(&spec.program, &spec.args).is_some() {
                    return;
                }
                // Fast path 2: direct spawn in active session environment without
                // `gio launch` subprocess overhead (used for external apps or when Zygote is off).
                let err_path = next_stderr_temp_path();
                let stderr_stdio = fs::OpenOptions::new()
                    .create(true)
                    .write(true)
                    .truncate(true)
                    .open(&err_path)
                    .map(std::process::Stdio::from)
                    .unwrap_or_else(|_| std::process::Stdio::null());
                let launched_at = Instant::now();
                match std::process::Command::new(&spec.program)
                    .args(&spec.args)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(stderr_stdio)
                    .spawn()
                {
                    Ok(mut child) => {
                        let status_res = child.wait();
                        let stderr_snippet = read_stderr_snippet(&err_path, 240);
                        let _ = fs::remove_file(&err_path);
                        if let Ok(status) = status_res {
                            if let Some(sig) = status.signal() {
                                if let Some(sig_name) = fatal_signal_name(sig) {
                                    let summary = format!("{app_title} crashed ({sig_name})");
                                    let detail = if stderr_snippet.is_empty() {
                                        format!("Process terminated by signal {sig_name} ({sig}).")
                                    } else {
                                        stderr_snippet
                                    };
                                    shellbackend::report_app_error(&app_title, &summary, &detail);
                                }
                            } else if let Some(code) = status.code() {
                                if code != 0 && launched_at.elapsed() < Duration::from_secs(4) {
                                    let summary = format!("{app_title} exited unexpectedly (code {code})");
                                    let detail = if stderr_snippet.is_empty() {
                                        format!("Exited with status {code} shortly after launch.")
                                    } else {
                                        stderr_snippet
                                    };
                                    shellbackend::report_app_error(&app_title, &summary, &detail);
                                }
                            }
                        }
                        return;
                    }
                    Err(err) => {
                        let _ = fs::remove_file(&err_path);
                        eprintln!("Could not spawn {} for {storage_id}: {err}", spec.program);
                        shellbackend::report_app_error(
                            &app_title,
                            &format!("Failed to launch {app_title}"),
                            &format!("Could not start {}: {err}", spec.program),
                        );
                        return;
                    }
                }
            }
        }

        if let Some(desktop_file) = find_desktop_file(&storage_id) {
            if let Err(error) = plasma_mobile::standalone::launch_desktop_file(&desktop_file) {
                eprintln!("Could not launch {storage_id}: {error}");
                shellbackend::report_app_error(
                    &app_title,
                    &format!("Failed to launch {app_title}"),
                    &error,
                );
            }
        } else {
            eprintln!("Could not find desktop entry: {storage_id}");
            shellbackend::report_app_error(
                &app_title,
                &format!("Application not found: {app_title}"),
                &format!("Desktop entry '{storage_id}' could not be found."),
            );
        }
    });
}


fn xdg_data_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) = env::var_os("XDG_DATA_HOME").filter(|value| !value.is_empty()) {
        dirs.push(PathBuf::from(home));
    } else if let Some(home) = env::var_os("HOME") {
        dirs.push(PathBuf::from(home).join(".local/share"));
    }
    for dir in env::var("XDG_DATA_DIRS")
        .unwrap_or_else(|_| "/usr/local/share:/usr/share".to_owned())
        .split(':')
        .filter(|dir| !dir.is_empty())
    {
        dirs.push(PathBuf::from(dir));
    }
    dirs
}

pub(crate) fn find_desktop_file(storage_id: &str) -> Option<PathBuf> {
    xdg_data_dirs()
        .into_iter()
        .map(|dir| dir.join("applications").join(storage_id))
        .find(|path| path.is_file())
}

/// Application icon rasterised at exact `px` (supersampled SVG / area-downscaled PNG).
pub(crate) fn load_icon_px(icon: &str, px: u32) -> slint::Image {
    // Always pick high-detail icon source (>= 48px design) and downscale cleanly to `px`.
    let lookup_px = px.max(48);
    resolve_icon(icon, lookup_px)
        .or_else(|| resolve_icon("application-x-executable", lookup_px))
        .or_else(|| resolve_icon("system-run", lookup_px))
        .and_then(|path| {
            svgicon::png_for(&path, px)
                .and_then(|png| slint::Image::load_from_path(&png).ok())
                .or_else(|| slint::Image::load_from_path(&path).ok())
        })
        .unwrap_or_default()
}

/// Application icon rasterised at `apps_quality_assets` (plasmamobilerc, [Assets]).
pub(crate) fn load_icon(icon: &str) -> slint::Image {
    let px = plasma_mobile::appconfig::AssetArea::Apps.px();
    load_icon_px(icon, px)
}

fn resolve_icon(icon: &str, px: u32) -> Option<PathBuf> {
    let themes = icontheme::theme_chain(false);
    icontheme::find(icon, icontheme::APP_CONTEXTS, px, &themes)
}

pub(crate) fn wallpaper_path() -> Option<PathBuf> {
    if let Some(custom) = env::var_os("PLASMA_MOBILE_WALLPAPER") {
        let path = PathBuf::from(custom);
        if path.is_file() {
            return Some(path);
        }
        // Explicit PLASMA_MOBILE_WALLPAPER pointing to a nonexistent file
        // triggers the in-memory procedural Breeze gradient fallback.
        return None;
    }

    let candidates = [
        "/usr/share/rustma/wallpapers/default.png",
        "/usr/share/rustma/wallpapers/default.jpg",
        "/usr/share/wallpapers/Next/contents/images_dark/1440x2960.png",
        "/usr/share/wallpapers/Next/contents/images/1440x2960.png",
        "/usr/share/wallpapers/Next/contents/images_dark/5120x2880.png",
        "/usr/share/wallpapers/Next/contents/images/5120x2880.png",
    ];
    candidates
        .iter()
        .map(PathBuf::from)
        .find(|path| path.is_file())
}

fn blurred_wallpaper(source: &Path) -> Option<PathBuf> {
    let cache_dir = env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))
        .unwrap_or_else(|| PathBuf::from("/tmp/opencode"))
        .join("plasma-mobile");
    fs::create_dir_all(&cache_dir).ok()?;

    let stem = source
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("wallpaper");
    let output = cache_dir.join(format!("{stem}-blur-v5.png"));
    if output.is_file() {
        return Some(output);
    }

    // A blurred picture has no fine detail, so a 360px-wide copy looks identical when
    // scaled up while taking ~0.35 MB RGBA instead of a second full wallpaper.
    let small = image::open(source).ok()?.thumbnail(360, 640);
    let small = small.blur(small.width() as f32 * 24.0 / 1080.0);
    small.save(&output).ok()?;
    Some(output)
}
