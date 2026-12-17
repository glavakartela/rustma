// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2022-2023 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: LGPL-2.0-or-later

use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::env;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::CStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::time::Duration;

mod halcyon_ui {
    include!(concat!(env!("OUT_DIR"), "/halcyon.rs"));
}

mod folio_ui {
    include!(concat!(env!("OUT_DIR"), "/folio.rs"));
}

mod navbar_ui {
    include!(concat!(env!("OUT_DIR"), "/navbar.rs"));
}

mod overlay_ui {
    include!(concat!(env!("OUT_DIR"), "/overlay.rs"));
}

mod keyboard_ui {
    include!(concat!(env!("OUT_DIR"), "/keyboard.rs"));
}

mod recents;
mod shellbackend;
mod icontheme;
mod svgicon;

use plasma_mobile::folio_layout::{
    load_layout, save_layout, FolioLayout, PlacedEntry,
};

fn apply_shell_theme(window: &overlay_ui::Main, pal: &plasma_mobile::theme::ThemePalette) {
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

macro_rules! apply_kb_theme_fn {
    ($fn_name:ident, $ui:ident) => {
        fn $fn_name(window: &$ui::Main, pal: &plasma_mobile::theme::ThemePalette) {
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

fn apply_folio_theme(window: &folio_ui::Main) {
    let active = plasma_mobile::theme::active_theme();
    let pal = active.to_palette();
    let th = window.global::<folio_ui::Theme>();
    th.set_dark(!pal.is_light);
    th.set_window_bg(pal.window_bg);
    th.set_card_bg(pal.card_bg);
    th.set_field_bg(pal.field_bg);
    th.set_header_bg(pal.header_bg);
    th.set_border(pal.border);
    th.set_divider(pal.divider);
    th.set_text(pal.text);
    th.set_secondary_text(pal.secondary_text);
    th.set_accent(pal.accent);
    th.set_accent_pressed(pal.accent_pressed);
    th.set_on_accent(pal.on_accent);
    th.set_positive(pal.positive);
    th.set_warning(pal.warning);
    th.set_negative(pal.negative);
    apply_folio_kb_theme(window, &pal);

    let options: Vec<folio_ui::ThemeOption> = plasma_mobile::theme::all_themes()
        .into_iter()
        .map(|t| {
            let p = t.to_palette();
            folio_ui::ThemeOption {
                id: t.id.into(),
                name: t.name.into(),
                is_light: t.is_light,
                window_bg: p.window_bg,
                card_bg: p.card_bg,
                accent: p.accent,
                text: p.text,
            }
        })
        .collect();
    window.set_themes(ModelRc::new(VecModel::from(options)));
    window.set_active_theme_id(active.id.into());
}

fn apply_halcyon_theme(window: &halcyon_ui::Main) {
    let active = plasma_mobile::theme::active_theme();
    let pal = active.to_palette();
    let th = window.global::<halcyon_ui::Theme>();
    th.set_dark(!pal.is_light);
    th.set_window_bg(pal.window_bg);
    th.set_card_bg(pal.card_bg);
    th.set_field_bg(pal.field_bg);
    th.set_header_bg(pal.header_bg);
    th.set_border(pal.border);
    th.set_divider(pal.divider);
    th.set_text(pal.text);
    th.set_secondary_text(pal.secondary_text);
    th.set_accent(pal.accent);
    th.set_accent_pressed(pal.accent_pressed);
    th.set_on_accent(pal.on_accent);
    th.set_positive(pal.positive);
    th.set_warning(pal.warning);
    th.set_negative(pal.negative);
    apply_halcyon_kb_theme(window, &pal);
}

/// Wires the shared `ShellState` global (status bar, quick settings drawer,
/// notifications) of a generated UI module to the Rust backend. A macro is
/// used because every generated module has its own, distinct set of types.
macro_rules! shell_glue {
    ($name:ident, $ui:ident) => {
        fn $name(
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
            let popup_timer = Rc::new(slint::Timer::default());

            let state = window.global::<ShellState>();
            apply_shell_theme(window, &plasma_mobile::theme::active_theme().to_palette());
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
                        apply_shell_theme(&ui, &pal);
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

            Box::new((timer, backend, popup_timer, icons, tiles, notifs, out_devs, in_devs, entries, tile_signature, out_dev_sig, in_dev_sig))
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

/// Managed on-screen keyboard window ("Plasma Mobile Keyboard") pinned flush to the
/// bottom edge by the KWin policy script, used for external apps via NavBar and Quick Settings.
struct KeyboardPanel {
    window: keyboard_ui::Main,
    shown: Rc<std::cell::Cell<bool>>,
    window_visible: Rc<std::cell::Cell<bool>>,
    anim_gen: Rc<std::cell::Cell<u64>>,
    last_default_lang: Rc<std::cell::Cell<Option<i32>>>,
    haptics_enabled: Rc<std::cell::Cell<bool>>,
    sound_enabled: Rc<std::cell::Cell<bool>>,
    home_size: Rc<dyn Fn() -> (f32, f32)>,
    listeners: RefCell<Vec<Box<dyn Fn(bool)>>>,
    _settings_timer: slint::Timer,
}

impl KeyboardPanel {
    fn sync_settings_on(
        window: &keyboard_ui::Main,
        last_default_lang: &std::cell::Cell<Option<i32>>,
        haptics_enabled: &std::cell::Cell<bool>,
        sound_enabled: &std::cell::Cell<bool>,
    ) -> plasma_mobile::appconfig::KeyboardConfig {
        let cfg = plasma_mobile::appconfig::keyboard_config();
        apply_keyboard_panel_theme(window, &plasma_mobile::theme::active_theme().to_palette());
        window.set_enabled_languages(ModelRc::new(VecModel::from(cfg.enabled_languages.clone())));
        window.set_show_number_hints(cfg.show_number_hints);
        window.set_magnifier_enabled(cfg.key_magnifier);
        window.set_auto_capitalize(cfg.auto_capitalize);
        window.set_kb_height_preset(cfg.height_preset);
        haptics_enabled.set(cfg.haptics_enabled);
        sound_enabled.set(cfg.sound_enabled);
        let default_changed = last_default_lang.get() != Some(cfg.default_language);
        last_default_lang.set(Some(cfg.default_language));
        if default_changed || !cfg.enabled_languages.contains(&window.get_language()) {
            window.set_language(cfg.default_language);
        }
        cfg
    }

    fn new(home_size: Rc<dyn Fn() -> (f32, f32)>) -> Rc<KeyboardPanel> {
        let window = keyboard_ui::Main::new().expect("virtual keyboard panel window");
        window.set_show_gesture_pill(true);
        window.set_panel_open(false);
        let last_default_lang = Rc::new(std::cell::Cell::new(None));
        let haptics_enabled = Rc::new(std::cell::Cell::new(true));
        let sound_enabled = Rc::new(std::cell::Cell::new(false));
        Self::sync_settings_on(&window, &last_default_lang, &haptics_enabled, &sound_enabled);
        let injector = Rc::new(RefCell::new(plasma_mobile::uinput_kb::KeyInjector::new(
            env::var_os("RUSTMA_HEADLESS").is_none(),
        )));
        {
            let haptics_enabled = haptics_enabled.clone();
            let sound_enabled = sound_enabled.clone();
            window.on_key_pressed(move |key| {
                plasma_mobile::appconfig::trigger_key_feedback(
                    haptics_enabled.get(),
                    sound_enabled.get(),
                );
                injector.borrow_mut().send_key(key.as_str());
            });
        }
        window.on_open_settings(|| {
            shellbackend::open_settings("kcm_plasmakeyboard");
        });
        let shown = Rc::new(std::cell::Cell::new(false));
        let settings_timer = slint::Timer::default();
        {
            let weak = window.as_weak();
            let shown_flag = shown.clone();
            let last_default_lang = last_default_lang.clone();
            let haptics_enabled = haptics_enabled.clone();
            let sound_enabled = sound_enabled.clone();
            let home_size = home_size.clone();
            settings_timer.start(slint::TimerMode::Repeated, Duration::from_secs(2), move || {
                if !shown_flag.get() {
                    return;
                }
                if let Some(ui) = weak.upgrade() {
                    let cfg = Self::sync_settings_on(
                        &ui,
                        &last_default_lang,
                        &haptics_enabled,
                        &sound_enabled,
                    );
                    let (width, _) = home_size();
                    let width = if width > 1.0 { width } else { 360.0 };
                    let wanted_h = cfg.window_height_px();
                    let current = ui.window().size().to_logical(ui.window().scale_factor());
                    if (current.width - width).abs() > 0.5 || (current.height - wanted_h).abs() > 0.5 {
                        ui.window().set_size(slint::LogicalSize::new(width, wanted_h));
                    }
                }
            });
        }
        let panel = Rc::new(KeyboardPanel {
            window,
            shown,
            window_visible: Rc::new(std::cell::Cell::new(false)),
            anim_gen: Rc::new(std::cell::Cell::new(0)),
            last_default_lang,
            haptics_enabled,
            sound_enabled,
            home_size,
            listeners: RefCell::new(Vec::new()),
            _settings_timer: settings_timer,
        });
        {
            let weak_panel = Rc::downgrade(&panel);
            panel.window.on_hide_requested(move || {
                if let Some(panel) = weak_panel.upgrade() {
                    panel.hide();
                }
            });
        }
        panel
    }

    fn on_visibility_changed(&self, f: impl Fn(bool) + 'static) {
        self.listeners.borrow_mut().push(Box::new(f));
    }

    fn notify(&self, visible: bool) {
        shellbackend::set_keyboard_panel_visible(visible);
        for cb in self.listeners.borrow().iter() {
            cb(visible);
        }
    }

    fn show(&self) {
        let gen = self.anim_gen.get().wrapping_add(1);
        self.anim_gen.set(gen);
        self.shown.set(true);

        let cfg = Self::sync_settings_on(
            &self.window,
            &self.last_default_lang,
            &self.haptics_enabled,
            &self.sound_enabled,
        );
        let (width, _) = (self.home_size)();
        let width = if width > 1.0 { width } else { 360.0 };
        let wanted_h = cfg.window_height_px();
        let current = self.window.window().size().to_logical(self.window.window().scale_factor());
        if (current.width - width).abs() > 0.5 || (current.height - wanted_h).abs() > 0.5 {
            self.window.window().set_size(slint::LogicalSize::new(width, wanted_h));
        }

        if !self.window_visible.get() {
            // Start off the bottom edge, let KWin map & pin the window at the bottom
            // for 75ms before beginning the 240ms slide-up so opening is the exact
            // smooth mirror of closing.
            self.window.set_panel_open(false);
            let _ = self.window.show();
            self.window_visible.set(true);
            self.window.window().request_redraw();
            for delay in [25u64, 55] {
                let weak = self.window.as_weak();
                let anim_gen = self.anim_gen.clone();
                slint::Timer::single_shot(Duration::from_millis(delay), move || {
                    if anim_gen.get() == gen {
                        if let Some(ui) = weak.upgrade() {
                            ui.window().request_redraw();
                        }
                    }
                });
            }
            let weak = self.window.as_weak();
            let shown = self.shown.clone();
            let anim_gen = self.anim_gen.clone();
            slint::Timer::single_shot(Duration::from_millis(75), move || {
                if anim_gen.get() == gen && shown.get() {
                    if let Some(ui) = weak.upgrade() {
                        ui.set_panel_open(true);
                        ui.window().request_redraw();
                    }
                }
            });
            for delay in [110u64, 200, 330] {
                let weak = self.window.as_weak();
                slint::Timer::single_shot(Duration::from_millis(delay), move || {
                    if let Some(ui) = weak.upgrade() {
                        ui.window().request_redraw();
                    }
                });
            }
        } else {
            // Already visible (e.g. reversing mid-hide): smoothly glide back up.
            self.window.set_panel_open(true);
            self.window.window().request_redraw();
            for delay in [40u64, 120, 260] {
                let weak = self.window.as_weak();
                slint::Timer::single_shot(Duration::from_millis(delay), move || {
                    if let Some(ui) = weak.upgrade() {
                        ui.window().request_redraw();
                    }
                });
            }
        }
        self.notify(true);
    }

    fn hide(&self) {
        let gen = self.anim_gen.get().wrapping_add(1);
        self.anim_gen.set(gen);
        self.shown.set(false);
        self.window.set_lang_picker_visible(false);
        self.window.set_panel_open(false);
        self.window.window().request_redraw();
        if self.window_visible.get() {
            for delay in [40u64, 120, 210] {
                let weak = self.window.as_weak();
                slint::Timer::single_shot(Duration::from_millis(delay), move || {
                    if let Some(ui) = weak.upgrade() {
                        ui.window().request_redraw();
                    }
                });
            }
            let weak = self.window.as_weak();
            let shown = self.shown.clone();
            let window_visible = self.window_visible.clone();
            let anim_gen = self.anim_gen.clone();
            slint::Timer::single_shot(Duration::from_millis(250), move || {
                if anim_gen.get() == gen && !shown.get() {
                    if let Some(ui) = weak.upgrade() {
                        let _ = ui.hide();
                    }
                    window_visible.set(false);
                }
            });
        }
        recents::set_virtual_keyboard_active(false);
        self.notify(false);
    }

    fn toggle(&self) -> bool {
        if self.shown.get() {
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
struct NavBar {
    window: navbar_ui::Main,
    shown: std::cell::Cell<bool>,
}

impl NavBar {
    fn new(home_size: Rc<dyn Fn() -> (f32, f32)>, kb_panel: Rc<KeyboardPanel>) -> Rc<NavBar> {
        let window = navbar_ui::Main::new().expect("navigation bar window");
        window.on_go_home(recents::go_home);
        window.on_toggle_keyboard(move || {
            kb_panel.toggle();
        });
        let _ = home_size;
        Rc::new(NavBar { window, shown: std::cell::Cell::new(false) })
    }

    fn update(&self, home_size: &dyn Fn() -> (f32, f32), app_visible: bool) {
        let want = recents::manage_windows()
            && app_visible
            && !shellbackend::flag("convergenceModeEnabled", false);
        let (width, _) = home_size();
        if want && !self.shown.get() {
            let _ = self.window.show();
            self.shown.set(true);
        } else if !want && self.shown.get() {
            let _ = self.window.hide();
            self.shown.set(false);
        }
        if want {
            let current = self.window.window().size().to_logical(self.window.window().scale_factor());
            if (current.width - width).abs() > 0.5 || (current.height - 24.0).abs() > 0.5 {
                self.window.window().set_size(slint::LogicalSize::new(width, 24.0));
            }
        }
    }
}

fn make_home_size<T: ComponentHandle + 'static>(weak: slint::Weak<T>) -> Rc<dyn Fn() -> (f32, f32)> {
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
fn debug_open_drawer(weak: slint::Weak<overlay_ui::Main>) {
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

fn load_wallpaper_pair() -> (slint::Image, slint::Image) {
    if let Some(wallpaper) = wallpaper_path() {
        if let Ok(sharp) = slint::Image::load_from_path(&wallpaper) {
            let blurred = blurred_wallpaper(&wallpaper)
                .and_then(|p| slint::Image::load_from_path(&p).ok())
                .unwrap_or_else(|| sharp.clone());
            return (sharp, blurred);
        }
    }
    let is_light = plasma_mobile::theme::active_theme().is_light;
    (
        plasma_mobile::standalone::procedural_wallpaper_image(is_light),
        plasma_mobile::standalone::procedural_blurred_wallpaper_image(is_light),
    )
}

fn backdrop_image() -> Option<slint::Image> {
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

#[derive(Clone)]
struct ForegroundApp {
    window_id: String,
    storage_id: String,
    #[allow(dead_code)]
    app_name: String,
    icon: slint::Image,
    thumbnail: Option<slint::Image>,
}

fn thumb_image_for(window_id: &str) -> Option<slint::Image> {
    if window_id.is_empty() {
        return None;
    }
    recents::thumbnail(window_id).map(|(width, height, rgba)| {
        let cap = plasma_mobile::appconfig::AssetArea::Recents.px();
        let (width, height, rgba) = shrink_rgba(width, height, rgba, cap);
        slint::Image::from_rgba8(
            slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&rgba, width, height),
        )
    })
}

fn folio_icon_rect(state: &FolioState, window: &folio_ui::Main, storage_id: &str) -> (f32, f32, f32, f32) {
    let size = window.window().size().to_logical(window.window().scale_factor());
    let w = if size.width > 1.0 {
        size.width
    } else {
        env::var("PLASMA_MOBILE_WIDTH").ok().and_then(|v| v.parse().ok()).unwrap_or(360.0)
    };
    let h = if size.height > 1.0 {
        size.height
    } else {
        env::var("PLASMA_MOBILE_HEIGHT").ok().and_then(|v| v.parse().ok()).unwrap_or(720.0)
    };
    let top_margin = window.get_top_margin();
    let bottom_margin = window.get_bottom_margin();
    let left_margin = window.get_left_margin();
    let right_margin = window.get_right_margin();
    let cols = window.get_columns().max(1) as f32;
    let rows = window.get_rows().max(1) as f32;
    let delegate_icon_size = window.get_icon_size_px().max(24) as f32;
    let grid_unit = 18.0_f32;
    let small_spacing = 4.0_f32;
    let large_spacing = 8.0_f32;
    let label_height = 15.0_f32;

    let fav_h = (grid_unit * 5.0).max(delegate_icon_size + small_spacing + label_height + grid_unit);
    let fav_distance = (grid_unit * 2.0 - bottom_margin).max(0.0);
    let fav_y = h - bottom_margin - fav_distance - fav_h;
    let pages_w = (w - left_margin - right_margin).max(1.0);
    let pages_h = (fav_y - large_spacing - top_margin).max(1.0);
    let content_w = (pages_w * 0.95).round();
    let content_h = (pages_h * 0.95).round();
    let cell_w = (content_w / cols).round().max(1.0);
    let cell_h = (content_h / rows).round().max(1.0);
    let grid_x = left_margin + (pages_w - content_w) / 2.0;
    let grid_y = top_margin + (pages_h - content_h) / 2.0;
    let icon_sz = delegate_icon_size
        .min((cell_w - 14.0).min(cell_h - label_height - small_spacing - 12.0).max(24.0))
        .max(36.0);

    let current_page = window.get_current_page();

    // 1. Direct placed icon on current Folio page
    if !storage_id.is_empty() {
        if let Some(entry) = state.layout.placed.iter().find(|e| {
            !e.is_folder
                && e.page == current_page
                && e.storage_id.eq_ignore_ascii_case(storage_id)
        }) {
            let x = grid_x + entry.column as f32 * cell_w + (cell_w - icon_sz) / 2.0;
            let y = grid_y + entry.row as f32 * cell_h + (cell_h - icon_sz - label_height).max(0.0) / 2.0;
            return (x, y, icon_sz, icon_sz);
        }

        // 2. Folder containing the app on current Folio page
        if let Some(entry) = state.layout.placed.iter().find(|e| {
            e.is_folder
                && e.page == current_page
                && e.apps.iter().any(|a| a.eq_ignore_ascii_case(storage_id))
        }) {
            let span_c = entry.eff_span_cols() as f32;
            let span_r = entry.eff_span_rows() as f32;
            let x = grid_x + entry.column as f32 * cell_w + (span_c * cell_w - icon_sz) / 2.0;
            let y = grid_y + entry.row as f32 * cell_h + (span_r * cell_h - icon_sz) / 2.0;
            return (x, y, icon_sz, icon_sz);
        }

        // 3. Favorites dock icon
        if let Some(idx) = state
            .layout
            .favourites
            .iter()
            .position(|id| id.eq_ignore_ascii_case(storage_id))
        {
            let fav_center = left_margin + pages_w / 2.0;
            let fav_count = state.layout.favourites.len().max(1) as f32;
            let x = fav_center + cell_w * (idx as f32 - fav_count / 2.0) + (cell_w - icon_sz) / 2.0;
            let y = fav_y + (fav_h - icon_sz) / 2.0;
            return (x, y, icon_sz, icon_sz);
        }
    }

    // 4. Fallback: centered bottom-dock position (for App Drawer / external launches)
    let x = (w - icon_sz) / 2.0;
    let y = fav_y + (fav_h - icon_sz) / 2.0;
    (x, y, icon_sz, icon_sz)
}

fn trigger_folio_close_morph(window: &folio_ui::Main, state: &FolioState, fg: &ForegroundApp) {
    let thumb = thumb_image_for(&fg.window_id).or_else(|| fg.thumbnail.clone());
    let (tx, ty, tw, th) = folio_icon_rect(state, window, &fg.storage_id);
    window.invoke_trigger_app_close_anim(
        fg.icon.clone(),
        thumb.clone().unwrap_or_default(),
        thumb.is_some(),
        tx,
        ty,
        tw,
        th,
    );
}

fn halcyon_icon_rect(state: &HalcyonState, window: &halcyon_ui::Main, storage_id: &str) -> (f32, f32, f32, f32) {
    let size = window.window().size().to_logical(window.window().scale_factor());
    let w = if size.width > 1.0 {
        size.width
    } else {
        env::var("PLASMA_MOBILE_WIDTH").ok().and_then(|v| v.parse().ok()).unwrap_or(360.0)
    };
    let h = if size.height > 1.0 {
        size.height
    } else {
        env::var("PLASMA_MOBILE_HEIGHT").ok().and_then(|v| v.parse().ok()).unwrap_or(720.0)
    };
    let icon_sz = 56.0_f32;
    if !storage_id.is_empty() && window.get_halcyon_page() == 0 {
        if let Some(idx) = state.pinned.iter().position(|entry| match entry {
            HalcyonPinnedEntry::App(id) => id.eq_ignore_ascii_case(storage_id),
            HalcyonPinnedEntry::Folder { apps, .. } => {
                apps.iter().any(|id| id.eq_ignore_ascii_case(storage_id))
            }
        }) {
            let cols = 2usize;
            let col = (idx % cols) as f32;
            let row = (idx / cols) as f32;
            let tile_w = (w - 40.0) / 2.0;
            let x = 20.0 + col * tile_w + 16.0;
            let y = 180.0 + row * 68.0;
            if y + icon_sz < h - 24.0 {
                return (x, y, icon_sz, icon_sz);
            }
        }
    }
    ((w - icon_sz) / 2.0, (h - icon_sz - 28.0).max(24.0), icon_sz, icon_sz)
}

fn trigger_halcyon_close_morph(window: &halcyon_ui::Main, state: &HalcyonState, fg: &ForegroundApp) {
    let thumb = thumb_image_for(&fg.window_id).or_else(|| fg.thumbnail.clone());
    let (tx, ty, tw, th) = halcyon_icon_rect(state, window, &fg.storage_id);
    window.invoke_trigger_app_close_anim(
        fg.icon.clone(),
        thumb.clone().unwrap_or_default(),
        thumb.is_some(),
        tx,
        ty,
        tw,
        th,
    );
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    plasma_mobile::snapshot::install_headless_if_requested();
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        println!("Usage: plasma_mobile [folio|halcyon] [--fullscreen] [--skip-initial-start]\n\nRuns the Slint homescreen client. Without an argument the homescreen is taken from DefaultHomescreen=Folio|Halcyon in the [General] group of ~/.config/plasmamobilerc (Folio if unset). The first launch opens the initial-start wizard before the desktop. --fullscreen requests a full-screen Wayland surface.");
        return Ok(());
    }

    // Homescreen choice: an explicit command line argument wins, otherwise
    // `DefaultHomescreen=Folio|Halcyon` from the [General] group of plasmamobilerc.
    let shell = args
        .iter()
        .find(|arg| !arg.starts_with('-'))
        .map(|arg| arg.to_ascii_lowercase())
        .unwrap_or_else(configured_homescreen);
    let shell = shell.as_str();
    let fullscreen = args.iter().any(|arg| arg == "--fullscreen");
    let skip_initial_start = args.iter().any(|arg| arg == "--skip-initial-start");

    plasma_mobile::appconfig::ensure_asset_quality_defaults();

    if !skip_initial_start {
        run_initial_start(fullscreen)?;
    }

    match shell {
        "halcyon" => run_halcyon(fullscreen)?,
        "folio" => run_folio(fullscreen)?,
        other => {
            eprintln!("unknown homescreen '{other}'; choose 'halcyon' or 'folio'");
            std::process::exit(2);
        }
    }

    Ok(())
}

/// Reads `DefaultHomescreen` (Folio or Halcyon) from `[General]` in plasmamobilerc.
/// A missing or unknown value falls back to Folio, and a missing key is written
/// out so the setting is visible and editable in the file.
fn configured_homescreen() -> String {
    const GROUP: &str = "General";
    const KEY: &str = "DefaultHomescreen";
    match plasma_mobile::appconfig::read_value(GROUP, KEY)
        .map(|value| value.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("halcyon") => "halcyon".to_string(),
        Some("folio") => "folio".to_string(),
        Some(other) => {
            eprintln!("unknown DefaultHomescreen '{other}' in plasmamobilerc; using Folio");
            "folio".to_string()
        }
        None => {
            plasma_mobile::appconfig::write_value(GROUP, KEY, "Folio");
            "folio".to_string()
        }
    }
}

/// Static icons of the shade, power menu, volume OSD and notification list,
/// each rasterised at its exact logical display size (1:1 pixel match).
fn load_shell_icons(ic: &mut shellbackend::IconCache, state: &overlay_ui::ShellState<'_>) {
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
}

/// Area-averaging downscale so the longest edge is at most `cap` (no-op if already smaller).
fn shrink_rgba(width: u32, height: u32, rgba: Vec<u8>, cap: u32) -> (u32, u32, Vec<u8>) {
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

fn run_initial_start(fullscreen: bool) -> Result<(), Box<dyn std::error::Error>> {
    // Run the wizard in its own process so it owns a fresh Slint event loop.
    // Reusing the event loop after the wizard quits is not reliable on winit.
    let executable = env::current_exe()?;
    let sibling = executable
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("plasma-mobile-initial-start");
    let mut command = if sibling.is_file() {
        Command::new(sibling)
    } else {
        Command::new("plasma-mobile-initial-start")
    };
    if fullscreen {
        command.arg("--fullscreen");
    }

    match command.status() {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => {
            eprintln!("initial-start wizard exited with {status}; continuing to the home screen");
            Ok(())
        }
        Err(error) => {
            eprintln!("Could not start the Initial Start wizard: {error}");
            Ok(())
        }
    }
}

/// One installed application as Halcyon shows it (icon loaded once).
struct HalcyonApp {
    name: String,
    icon: String,
    image: slint::Image,
    storage_id: String,
    comment: String,
}

/// One row on Halcyon's favourites page: either an application or a folder.
#[derive(Clone, Debug)]
enum HalcyonPinnedEntry {
    App(String),
    Folder { name: String, apps: Vec<String> },
}

/// Halcyon's user state: pinned applications and folders (persisted as JSON in
/// `pinned=` under `[Halcyon]` in plasmamobilerc, matching Plasma Mobile's
/// `PinnedModel`, with fallback migration from legacy `PinnedApps=`) plus
/// active folder and KRunner search query.
struct HalcyonState {
    apps: Vec<HalcyonApp>,
    pinned: Vec<HalcyonPinnedEntry>,
    active_folder: Option<usize>,
    query: String,
    persist: bool,
}

impl HalcyonState {
    const GROUP: &'static str = "Halcyon";
    const PINNED_JSON_KEY: &'static str = "pinned";
    const LEGACY_PINNED_KEY: &'static str = "PinnedApps";

    fn load(apps: Vec<HalcyonApp>) -> Self {
        let has_app = |id: &str| apps.iter().any(|app| app.storage_id == id);
        let pinned = if let Some(json_text) =
            plasma_mobile::appconfig::read_value(Self::GROUP, Self::PINNED_JSON_KEY)
        {
            Self::parse_json(&json_text, &has_app)
        } else if let Some(legacy) =
            plasma_mobile::appconfig::read_value(Self::GROUP, Self::LEGACY_PINNED_KEY)
        {
            legacy
                .split(';')
                .map(str::trim)
                .filter(|id| !id.is_empty() && has_app(id))
                .map(|id| HalcyonPinnedEntry::App(id.to_owned()))
                .collect()
        } else {
            // First start: seed favourites with the first installed applications.
            apps.iter()
                .take(8)
                .map(|app| HalcyonPinnedEntry::App(app.storage_id.clone()))
                .collect()
        };
        let state = Self {
            apps,
            pinned,
            active_folder: None,
            query: String::new(),
            persist: true,
        };
        state.save();
        state
    }

    fn parse_json<F: Fn(&str) -> bool>(text: &str, has_app: &F) -> Vec<HalcyonPinnedEntry> {
        let Ok(entries) = serde_json::from_str::<Vec<serde_json::Value>>(text) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for entry in entries {
            match entry.get("type").and_then(serde_json::Value::as_str) {
                Some("application") => {
                    if let Some(id) = entry.get("storageId").and_then(serde_json::Value::as_str) {
                        if has_app(id) {
                            out.push(HalcyonPinnedEntry::App(id.to_owned()));
                        }
                    }
                }
                Some("folder") => {
                    let name = entry
                        .get("name")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("Folder")
                        .to_owned();
                    let folder_apps: Vec<String> = entry
                        .get("apps")
                        .and_then(serde_json::Value::as_array)
                        .map(|arr| {
                            arr.iter()
                                .filter_map(serde_json::Value::as_str)
                                .filter(|id| has_app(id))
                                .map(str::to_owned)
                                .collect()
                        })
                        .unwrap_or_default();
                    if !folder_apps.is_empty() {
                        out.push(HalcyonPinnedEntry::Folder {
                            name,
                            apps: folder_apps,
                        });
                    }
                }
                _ => {}
            }
        }
        out
    }

    fn save(&self) {
        if !self.persist {
            return;
        }
        let values: Vec<serde_json::Value> = self
            .pinned
            .iter()
            .map(|entry| match entry {
                HalcyonPinnedEntry::App(id) => serde_json::json!({
                    "type": "application",
                    "storageId": id,
                }),
                HalcyonPinnedEntry::Folder { name, apps } => serde_json::json!({
                    "type": "folder",
                    "name": name,
                    "apps": apps,
                }),
            })
            .collect();
        if let Ok(json) = serde_json::to_string(&values) {
            plasma_mobile::appconfig::write_value(Self::GROUP, Self::PINNED_JSON_KEY, &json);
        }
    }

    fn is_pinned(&self, storage_id: &str) -> bool {
        self.pinned.iter().any(|entry| match entry {
            HalcyonPinnedEntry::App(id) => id == storage_id,
            HalcyonPinnedEntry::Folder { apps, .. } => apps.iter().any(|id| id == storage_id),
        })
    }

    fn toggle_pinned(&mut self, storage_id: &str) {
        if let Some(index) = self.pinned.iter().position(|entry| {
            matches!(entry, HalcyonPinnedEntry::App(id) if id == storage_id)
        }) {
            self.pinned.remove(index);
        } else if self.apps.iter().any(|app| app.storage_id == storage_id) {
            self.pinned
                .insert(0, HalcyonPinnedEntry::App(storage_id.to_owned()));
        }
        self.save();
    }

    fn remove_favorite(&mut self, index: usize) {
        if index < self.pinned.len() {
            self.pinned.remove(index);
            if self.active_folder == Some(index) {
                self.active_folder = None;
            }
            self.save();
        }
    }

    fn open_folder(&mut self, index: usize) {
        if matches!(self.pinned.get(index), Some(HalcyonPinnedEntry::Folder { .. })) {
            self.active_folder = Some(index);
        }
    }

    fn rename_active_folder(&mut self, name: String) {
        if let Some(idx) = self.active_folder {
            if let Some(HalcyonPinnedEntry::Folder { name: folder_name, .. }) =
                self.pinned.get_mut(idx)
            {
                *folder_name = name;
                self.save();
            }
        }
    }

    fn remove_from_active_folder(&mut self, app_index: usize) -> bool {
        let Some(idx) = self.active_folder else {
            return false;
        };
        let became_empty = if let Some(HalcyonPinnedEntry::Folder { apps, .. }) =
            self.pinned.get_mut(idx)
        {
            if app_index < apps.len() {
                apps.remove(app_index);
            }
            apps.is_empty()
        } else {
            false
        };
        if became_empty {
            self.pinned.remove(idx);
            self.active_folder = None;
        }
        self.save();
        became_empty
    }

    fn move_out_of_active_folder(&mut self, app_index: usize) -> bool {
        let Some(idx) = self.active_folder else {
            return false;
        };
        let moved_id = if let Some(HalcyonPinnedEntry::Folder { apps, .. }) =
            self.pinned.get_mut(idx)
        {
            if app_index < apps.len() {
                Some(apps.remove(app_index))
            } else {
                None
            }
        } else {
            None
        };
        let mut closed = false;
        if let Some(storage_id) = moved_id {
            let empty = matches!(
                self.pinned.get(idx),
                Some(HalcyonPinnedEntry::Folder { apps, .. }) if apps.is_empty()
            );
            if empty {
                self.pinned.remove(idx);
                self.active_folder = None;
                closed = true;
            } else if let Some(af) = self.active_folder.as_mut() {
                // Inserting at 0 shifts the folder index by +1.
                *af += 1;
            }
            self.pinned.insert(0, HalcyonPinnedEntry::App(storage_id));
            self.save();
        }
        closed
    }

    fn move_within_active_folder(&mut self, from: usize, to: usize) {
        let Some(idx) = self.active_folder else {
            return;
        };
        if let Some(HalcyonPinnedEntry::Folder { apps, .. }) = self.pinned.get_mut(idx) {
            if from < apps.len() && to < apps.len() && from != to {
                let app = apps.remove(from);
                apps.insert(to, app);
                self.save();
            }
        }
    }

    fn ensure_preview_folder(&mut self) -> usize {
        if let Some(idx) = self
            .pinned
            .iter()
            .position(|entry| matches!(entry, HalcyonPinnedEntry::Folder { .. }))
        {
            return idx;
        }
        let folder_apps: Vec<String> = self
            .apps
            .iter()
            .take(4)
            .map(|app| app.storage_id.clone())
            .collect();
        self.pinned.insert(
            0,
            HalcyonPinnedEntry::Folder {
                name: "Utilities".to_owned(),
                apps: folder_apps,
            },
        );
        0
    }

    fn find_app(&self, storage_id: &str) -> Option<&HalcyonApp> {
        self.apps.iter().find(|app| app.storage_id == storage_id)
    }

    fn push(&self, window: &halcyon_ui::Main) {
        let applications: Vec<halcyon_ui::HalcyonApplication> = self
            .apps
            .iter()
            .map(|app| halcyon_ui::HalcyonApplication {
                name: app.name.clone().into(),
                icon: app.icon.clone().into(),
                icon_source: app.image.clone(),
                storage_id: app.storage_id.clone().into(),
                pinned: self.is_pinned(&app.storage_id),
            })
            .collect();

        let favorites: Vec<halcyon_ui::FavoriteItem> = self
            .pinned
            .iter()
            .enumerate()
            .filter_map(|(idx, entry)| match entry {
                HalcyonPinnedEntry::App(id) => self.find_app(id).map(|app| halcyon_ui::FavoriteItem {
                    is_folder: false,
                    folder: halcyon_ui::FolderData::default(),
                    application: halcyon_ui::ApplicationData {
                        name: app.name.clone().into(),
                        icon: app.image.clone(),
                        storage_id: app.storage_id.clone().into(),
                    },
                    visible: true,
                }),
                HalcyonPinnedEntry::Folder { name, apps } => {
                    let previews: Vec<slint::Image> = apps
                        .iter()
                        .take(4)
                        .filter_map(|id| self.find_app(id))
                        .map(|app| app.image.clone())
                        .collect();
                    Some(halcyon_ui::FavoriteItem {
                        is_folder: true,
                        folder: halcyon_ui::FolderData {
                            id: format!("folder-{idx}").into(),
                            name: name.clone().into(),
                            previews: ModelRc::new(VecModel::from(previews)),
                        },
                        application: halcyon_ui::ApplicationData::default(),
                        visible: true,
                    })
                }
            })
            .collect();

        // Active folder model for FolderGrid
        if let Some(HalcyonPinnedEntry::Folder { name, apps }) =
            self.active_folder.and_then(|idx| self.pinned.get(idx))
        {
            let entries: Vec<halcyon_ui::FolderAppEntry> = apps
                .iter()
                .filter_map(|id| self.find_app(id))
                .map(|app| halcyon_ui::FolderAppEntry {
                    name: app.name.clone().into(),
                    icon: app.image.clone(),
                    storage_id: app.storage_id.clone().into(),
                })
                .collect();
            window.set_active_folder_name(name.clone().into());
            window.set_active_folder_apps(ModelRc::new(VecModel::from(entries)));
        } else {
            window.set_active_folder_apps(ModelRc::new(VecModel::from(Vec::new())));
        }

        // KRunner search results (shown when query is non-empty)
        let query = self.query.trim().to_lowercase();
        let results: Vec<halcyon_ui::SearchResultItem> = if query.is_empty() {
            Vec::new()
        } else {
            self.apps
                .iter()
                .filter(|app| {
                    app.name.to_lowercase().contains(&query)
                        || app.comment.to_lowercase().contains(&query)
                        || app.storage_id.to_lowercase().contains(&query)
                })
                .take(20)
                .map(|app| halcyon_ui::SearchResultItem {
                    name: app.name.clone().into(),
                    subtext: app.comment.clone().into(),
                    icon: app.image.clone(),
                    storage_id: app.storage_id.clone().into(),
                })
                .collect()
        };

        window.set_applications(ModelRc::new(VecModel::from(applications)));
        window.set_favorites(ModelRc::new(VecModel::from(favorites)));
        window.set_search_results(ModelRc::new(VecModel::from(results)));
    }
}

fn desktop_comment(storage_id: &str) -> String {
    let Some(path) = find_desktop_file(storage_id) else {
        return String::new();
    };
    let Ok(text) = fs::read_to_string(path) else {
        return String::new();
    };
    let mut in_entry = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
        } else if in_entry {
            if let Some(comment) = line.strip_prefix("Comment=") {
                return comment.trim().to_owned();
            }
        }
    }
    String::new()
}

fn run_halcyon(fullscreen: bool) -> Result<(), Box<dyn std::error::Error>> {
    let mut model = plasma_mobile::containments_homescreens_halcyon_applicationlistmodel::ApplicationListModel::new();
    model.load_applications();

    let halcyon_px = (64.0 * plasma_mobile::appconfig::display_scale()).ceil().max(48.0) as u32;
    let apps: Vec<HalcyonApp> = model
        .applications()
        .iter()
        .map(|app| HalcyonApp {
            name: app.name().to_owned(),
            icon: app.icon().to_owned(),
            image: load_icon_px(app.icon(), halcyon_px),
            storage_id: app.storage_id().to_owned(),
            comment: desktop_comment(app.storage_id()),
        })
        .collect();
    let state = Rc::new(RefCell::new(HalcyonState::load(apps)));

    let window = halcyon_ui::Main::new()?;
    apply_halcyon_theme(&window);
    state.borrow().push(&window);
    window.window().set_fullscreen(fullscreen);

    // Homescreen settings ([Halcyon] in plasmamobilerc; defaults follow Plasma).
    window.set_wallpaper_blur_effect(
        plasma_mobile::appconfig::read_value("Halcyon", "wallpaperBlurEffect")
            .and_then(|value| value.trim().parse::<i32>().ok())
            .unwrap_or(2),
    );
    window.set_double_tap_to_lock(plasma_mobile::appconfig::read_bool("Halcyon", "doubleTapToLock", true));
    window.on_wallpaper_blur_effect_changed(|value| {
        plasma_mobile::appconfig::write_value("Halcyon", "wallpaperBlurEffect", &value.to_string());
    });
    window.on_double_tap_to_lock_changed(|checked| {
        plasma_mobile::appconfig::write_bool("Halcyon", "doubleTapToLock", checked);
    });

    {
        let state = state.clone();
        let weak = window.as_weak();
        window.on_toggle_pinned(move |storage_id| {
            state.borrow_mut().toggle_pinned(storage_id.as_str());
            if let Some(window) = weak.upgrade() {
                state.borrow().push(&window);
            }
        });
    }
    {
        let state = state.clone();
        let weak = window.as_weak();
        window.on_remove_favorite(move |index| {
            if index >= 0 {
                state.borrow_mut().remove_favorite(index as usize);
            }
            if let Some(window) = weak.upgrade() {
                state.borrow().push(&window);
            }
        });
    }
    {
        let state = state.clone();
        let weak = window.as_weak();
        window.on_request_open_folder(move |index| {
            if index >= 0 {
                state.borrow_mut().open_folder(index as usize);
            }
            if let Some(window) = weak.upgrade() {
                state.borrow().push(&window);
            }
        });
    }
    {
        let state = state.clone();
        let weak = window.as_weak();
        window.on_folder_name_changed(move |name| {
            state.borrow_mut().rename_active_folder(name.to_string());
            if let Some(window) = weak.upgrade() {
                state.borrow().push(&window);
            }
        });
    }
    {
        let state = state.clone();
        let weak = window.as_weak();
        window.on_folder_remove_app(move |app_index| {
            let closed = if app_index >= 0 {
                state.borrow_mut().remove_from_active_folder(app_index as usize)
            } else {
                false
            };
            if let Some(window) = weak.upgrade() {
                if closed {
                    window.set_folder_shown(false);
                }
                state.borrow().push(&window);
            }
        });
    }
    {
        let state = state.clone();
        let weak = window.as_weak();
        window.on_folder_move_app_out(move |app_index| {
            let closed = if app_index >= 0 {
                state.borrow_mut().move_out_of_active_folder(app_index as usize)
            } else {
                false
            };
            if let Some(window) = weak.upgrade() {
                if closed {
                    window.set_folder_shown(false);
                }
                state.borrow().push(&window);
            }
        });
    }
    {
        let state = state.clone();
        let weak = window.as_weak();
        window.on_folder_move_entry(move |from, to| {
            if from >= 0 && to >= 0 {
                state.borrow_mut().move_within_active_folder(from as usize, to as usize);
            }
            if let Some(window) = weak.upgrade() {
                state.borrow().push(&window);
            }
        });
    }
    {
        let state = state.clone();
        let weak = window.as_weak();
        window.on_search_changed(move |text| {
            state.borrow_mut().query = text.to_string();
            if let Some(window) = weak.upgrade() {
                state.borrow().push(&window);
            }
        });
    }
    window.on_show_app_info(|storage_id| {
        if let Some(desktop_file) = find_desktop_file(storage_id.as_str()) {
            let _ = Command::new("kioclient").arg("exec").arg(desktop_file).spawn();
        }
    });
    window.on_trigger_device_lock(|| {
        if let Err(error) = Command::new("loginctl").arg("lock-session").spawn() {
            eprintln!("Could not lock the session: {error}");
        }
    });
    window.on_trigger_wallpaper_selector(|| {
        // Prefer Plasma's wallpaper KCM; fall back to the general settings app.
        if Command::new("kcmshell6").arg("kcm_wallpaper").spawn().is_err() {
            if let Err(error) = Command::new("systemsettings").arg("kcm_wallpaper").spawn() {
                eprintln!("Could not open the wallpaper settings: {error}");
            }
        }
    });

    {
        let (sharp, blurred) = load_wallpaper_pair();
        window.set_wallpaper_image(sharp.clone());
        window.set_wallpaper_graphics(sharp);
        window.set_wallpaper_blur_image(blurred);
    }

    // Embedded virtual keyboard wiring for Halcyon (target 1 = search, 2 = folder rename).
    {
        let weak = window.as_weak();
        let state = state.clone();
        window.on_kb_key_pressed(move |target, key| {
            let Some(w) = weak.upgrade() else { return };
            if key.as_str() == "enter" {
                w.set_kb_visible(false);
                w.set_kb_target(0);
                return;
            }
            let apply = |mut s: String, key: &str| -> String {
                match key {
                    "lang" => s,
                    "backspace" => {
                        s.pop();
                        s
                    }
                    "space" => {
                        s.push(' ');
                        s
                    }
                    other => {
                        s.push_str(other);
                        s
                    }
                }
            };
            if target == 1 {
                let next = apply(w.get_search_query().to_string(), key.as_str());
                w.set_search_query(next.clone().into());
                state.borrow_mut().query = next;
                state.borrow().push(&w);
            } else if target == 2 {
                let next = apply(w.get_active_folder_name().to_string(), key.as_str());
                w.set_active_folder_name(next.clone().into());
                state.borrow_mut().rename_active_folder(next);
                state.borrow().push(&w);
            }
        });
    }

    let home_size = make_home_size(window.as_weak());
    let kb_panel = KeyboardPanel::new(home_size.clone());
    let overlay = overlay_ui::Main::new()?;
    let _shell = attach_overlay_shell(&overlay, backdrop_image(), home_size.clone(), kb_panel.clone());
    overlay.show()?;
    debug_open_drawer(overlay.as_weak());
    // Live theme watch (~1.5s) for Halcyon + Overlay + KeyboardPanel
    let _halcyon_theme_timer = {
        let weak = window.as_weak();
        let overlay_weak = overlay.as_weak();
        let kb_weak = kb_panel.window.as_weak();
        let last_stamp = RefCell::new(plasma_mobile::theme::theme_stamp());
        let timer = slint::Timer::default();
        timer.start(slint::TimerMode::Repeated, Duration::from_millis(1500), move || {
            let now = plasma_mobile::theme::theme_stamp();
            if *last_stamp.borrow() != now {
                *last_stamp.borrow_mut() = now;
                let pal = plasma_mobile::theme::active_theme().to_palette();
                if let Some(w) = weak.upgrade() {
                    apply_halcyon_theme(&w);
                }
                if let Some(ov) = overlay_weak.upgrade() {
                    apply_shell_theme(&ov, &pal);
                }
                if let Some(kb) = kb_weak.upgrade() {
                    apply_keyboard_panel_theme(&kb, &pal);
                }
            }
        });
        timer
    };
    let halcyon_last_fg: Rc<RefCell<Option<ForegroundApp>>> = Rc::new(RefCell::new(None));
    let _halcyon_recents_timer = if recents::manage_windows() {
        let recents_backend = recents::start();
        let nav = NavBar::new(home_size.clone(), kb_panel.clone());
        {
            let weak = window.as_weak();
            let state = state.clone();
            let last_fg = halcyon_last_fg.clone();
            nav.window.on_go_home(move || {
                let fg = last_fg.borrow_mut().take();
                recents::go_home();
                if let (Some(w), Some(fg)) = (weak.upgrade(), fg) {
                    trigger_halcyon_close_morph(&w, &state.borrow(), &fg);
                }
            });
        }
        let nav_size = home_size.clone();
        let weak = window.as_weak();
        let state = state.clone();
        let last_fg = halcyon_last_fg.clone();
        let timer = slint::Timer::default();
        let mut last_list: Vec<recents::WindowInfo> = Vec::new();
        timer.start(slint::TimerMode::Repeated, Duration::from_millis(250), move || {
            let mut changed = false;
            while let Ok(list) = recents_backend.updates.try_recv() {
                last_list = list;
                changed = true;
            }
            let any_visible = last_list.iter().any(|w| !w.minimized);
            nav.update(nav_size.as_ref(), any_visible);

            let active_win = last_list
                .iter()
                .find(|w| w.active && !w.minimized)
                .or_else(|| last_list.iter().find(|w| !w.minimized));
            if let Some(w) = active_win {
                let st = state.borrow();
                let candidates = [w.app.clone(), w.resource_class.to_lowercase()];
                let found = candidates.iter().find_map(|name| {
                    if name.is_empty() {
                        return None;
                    }
                    let id = format!("{}.desktop", name.trim_end_matches(".desktop"));
                    st.apps.iter().find(|a| a.storage_id.eq_ignore_ascii_case(&id))
                });
                let storage_id = found
                    .map(|a| a.storage_id.clone())
                    .unwrap_or_else(|| format!("{}.desktop", w.app.trim_end_matches(".desktop")));
                let app_name = found
                    .map(|a| a.name.clone())
                    .unwrap_or_else(|| w.title.clone());
                let icon = found
                    .map(|a| a.image.clone())
                    .unwrap_or_else(|| {
                        let name = if w.app.is_empty() { &w.resource_class } else { &w.app };
                        load_icon(name)
                    });
                let prev_thumb = last_fg
                    .borrow()
                    .as_ref()
                    .filter(|fg| fg.window_id == w.id)
                    .and_then(|fg| fg.thumbnail.clone());
                let thumb = thumb_image_for(&w.id).or(prev_thumb);
                *last_fg.borrow_mut() = Some(ForegroundApp {
                    window_id: w.id.clone(),
                    storage_id,
                    app_name,
                    icon,
                    thumbnail: thumb,
                });
            } else if changed {
                let should_trigger = last_fg
                    .borrow()
                    .as_ref()
                    .map(|fg| !fg.window_id.is_empty())
                    .unwrap_or(false);
                if should_trigger {
                    if let (Some(win), Some(fg)) = (weak.upgrade(), last_fg.borrow_mut().take()) {
                        trigger_halcyon_close_morph(&win, &state.borrow(), &fg);
                    }
                }
            }
        });
        Some(timer)
    } else {
        None
    };
    window.window().on_close_requested(|| {
        let _ = slint::quit_event_loop();
        slint::CloseRequestResponse::HideWindow
    });

    update_clock(&window);
    let clock_window = window.as_weak();
    let clock_timer = slint::Timer::default();
    clock_timer.start(
        slint::TimerMode::Repeated,
        Duration::from_secs(1),
        move || {
            if let Some(window) = clock_window.upgrade() {
                update_clock(&window);
            }
        },
    );

    {
        let state = state.clone();
        let last_fg = halcyon_last_fg.clone();
        window.on_launch_app(move |storage_id| {
            if let Some(app) = state.borrow().find_app(storage_id.as_str()) {
                *last_fg.borrow_mut() = Some(ForegroundApp {
                    window_id: String::new(),
                    storage_id: app.storage_id.clone(),
                    app_name: app.name.clone(),
                    icon: app.image.clone(),
                    thumbnail: None,
                });
            }
            launch_desktop_entry(storage_id.as_str());
        });
    }

    // Optional debug preview hook for headless visual verification:
    // PLASMA_MOBILE_DEBUG_HALCYON=apps|folder|folder-icon|search|search-results|settings|config
    if let Ok(mode) = env::var("PLASMA_MOBILE_DEBUG_HALCYON") {
        let mode = mode.trim().to_ascii_lowercase();
        let weak = window.as_weak();
        let state = state.clone();
        slint::Timer::single_shot(Duration::from_millis(120), move || {
            let Some(window) = weak.upgrade() else { return };
            match mode.as_str() {
                "apps" => {
                    window.set_halcyon_page(1);
                }
                "folder" => {
                    let mut st = state.borrow_mut();
                    st.persist = false;
                    let idx = st.ensure_preview_folder();
                    st.open_folder(idx);
                    st.push(&window);
                    window.set_folder_shown(true);
                }
                "folder-icon" => {
                    let mut st = state.borrow_mut();
                    st.persist = false;
                    st.ensure_preview_folder();
                    st.push(&window);
                }
                "search" => {
                    window.set_search_is_open(true);
                }
                "search-kb" => {
                    window.set_search_is_open(true);
                    window.set_kb_target(1);
                    window.set_kb_visible(true);
                }
                "search-results" => {
                    let mut st = state.borrow_mut();
                    st.query = "a".to_owned();
                    st.push(&window);
                    window.set_search_query("a".into());
                    window.set_search_is_open(true);
                }
                "settings" => {
                    window.set_settings_open(true);
                }
                "config" => {
                    window.set_config_open(true);
                }
                _ => {}
            }
        });
    }

    plasma_mobile::snapshot::arm(&window, "halcyon");
    plasma_mobile::snapshot::arm(&overlay, "halcyon-overlay");
    window.run()?;
    Ok(())
}

// Folio layout persistence and multi-cell folder reflow live in `plasma_mobile::folio_layout`.

/// Metadata extracted from a `.desktop` file's `[Desktop Entry]` group.
#[derive(Clone, Debug, Default)]
struct DesktopMeta {
    categories: Vec<&'static str>,
    generic_name: String,
    comment: String,
    keywords: String,
}

/// Parses `[Desktop Entry]` metadata and maps FreeDesktop `Categories=` to the
/// KDE `plasma-applications.menu` groups shown in Folio's Categories tab.
/// An application may belong to multiple categories (e.g. Graphics + Office).
fn desktop_meta_for(storage_id: &str) -> DesktopMeta {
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

/// Evaluates simple arithmetic expressions (`+`, `-`, `*`, `/`, parentheses)
/// for KRunner's inline calculator result.
fn eval_simple_math(input: &str) -> Option<f64> {
    let trimmed = input.trim().trim_start_matches('=').trim();
    if trimmed.is_empty() {
        return None;
    }
    let has_op = trimmed.chars().skip(1).any(|c| matches!(c, '+' | '-' | '*' | '/'));
    if !has_op || !trimmed.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | '+' | '-' | '*' | '/' | '(' | ')' | ' ')) {
        return None;
    }
    struct Parser<'a> {
        bytes: &'a [u8],
        pos: usize,
    }
    impl<'a> Parser<'a> {
        fn skip_ws(&mut self) {
            while self.pos < self.bytes.len() && self.bytes[self.pos] == b' ' {
                self.pos += 1;
            }
        }
        fn parse_expr(&mut self) -> Option<f64> {
            let mut val = self.parse_term()?;
            loop {
                self.skip_ws();
                match self.bytes.get(self.pos).copied() {
                    Some(b'+') => {
                        self.pos += 1;
                        val += self.parse_term()?;
                    }
                    Some(b'-') => {
                        self.pos += 1;
                        val -= self.parse_term()?;
                    }
                    _ => return Some(val),
                }
            }
        }
        fn parse_term(&mut self) -> Option<f64> {
            let mut val = self.parse_factor()?;
            loop {
                self.skip_ws();
                match self.bytes.get(self.pos).copied() {
                    Some(b'*') => {
                        self.pos += 1;
                        val *= self.parse_factor()?;
                    }
                    Some(b'/') => {
                        self.pos += 1;
                        let rhs = self.parse_factor()?;
                        if rhs == 0.0 {
                            return None;
                        }
                        val /= rhs;
                    }
                    _ => return Some(val),
                }
            }
        }
        fn parse_factor(&mut self) -> Option<f64> {
            self.skip_ws();
            match self.bytes.get(self.pos).copied() {
                Some(b'-') => {
                    self.pos += 1;
                    Some(-self.parse_factor()?)
                }
                Some(b'+') => {
                    self.pos += 1;
                    self.parse_factor()
                }
                Some(b'(') => {
                    self.pos += 1;
                    let val = self.parse_expr()?;
                    self.skip_ws();
                    if self.bytes.get(self.pos) != Some(&b')') {
                        return None;
                    }
                    self.pos += 1;
                    Some(val)
                }
                _ => {
                    let start = self.pos;
                    while self.pos < self.bytes.len()
                        && (self.bytes[self.pos].is_ascii_digit() || self.bytes[self.pos] == b'.')
                    {
                        self.pos += 1;
                    }
                    if self.pos == start {
                        return None;
                    }
                    std::str::from_utf8(&self.bytes[start..self.pos]).ok()?.parse::<f64>().ok()
                }
            }
        }
    }
    let mut parser = Parser { bytes: trimmed.as_bytes(), pos: 0 };
    let val = parser.parse_expr()?;
    parser.skip_ws();
    if parser.pos == parser.bytes.len() && val.is_finite() {
        Some(val)
    } else {
        None
    }
}

struct FolioState {
    layout: FolioLayout,
    apps: Vec<folio_ui::FolioApp>,
}

impl FolioState {
    fn app(&self, storage_id: &str) -> Option<&folio_ui::FolioApp> {
        self.apps
            .iter()
            .find(|app| app.storage_id.as_str() == storage_id)
    }

    /// Drops entries for applications that are no longer installed so that
    /// model indices stay aligned between Rust and the Slint UI.
    fn prune(&mut self) {
        let known: Vec<String> = self
            .apps
            .iter()
            .map(|app| app.storage_id.to_string())
            .collect();
        self.layout
            .favourites
            .retain(|id| known.iter().any(|known_id| known_id == id));
        for entry in self.layout.placed.iter_mut() {
            if entry.is_folder {
                entry.apps.retain(|id| known.iter().any(|known_id| known_id == id));
            }
        }
        self.layout.placed.retain(|entry| {
            if entry.is_folder {
                !entry.apps.is_empty()
            } else {
                known.iter().any(|known_id| *known_id == entry.storage_id)
            }
        });
    }

    fn page_count(&self) -> i32 {
        self.layout
            .placed
            .iter()
            .map(|entry| entry.page + 1)
            .max()
            .unwrap_or(1)
            .max(1)
    }

    fn push_to(&self, window: &folio_ui::Main) {
        let placed: Vec<folio_ui::PlacedItem> = self
            .layout
            .placed
            .iter()
            .filter_map(|entry| {
                if entry.is_folder {
                    let apps: Vec<folio_ui::FolioApp> = entry
                        .apps
                        .iter()
                        .filter_map(|id| self.app(id).cloned())
                        .collect();
                    Some(folio_ui::PlacedItem {
                        is_folder: true,
                        folder_name: entry.name.clone().into(),
                        folder_apps: ModelRc::new(VecModel::from(apps)),
                        page: entry.page,
                        row: entry.row,
                        column: entry.column,
                        span_cols: entry.eff_span_cols(),
                        span_rows: entry.eff_span_rows(),
                        ..Default::default()
                    })
                } else {
                    self.app(&entry.storage_id).map(|app| folio_ui::PlacedItem {
                        app: app.clone(),
                        page: entry.page,
                        row: entry.row,
                        column: entry.column,
                        span_cols: 1,
                        span_rows: 1,
                        ..Default::default()
                    })
                }
            })
            .collect();
        let favourites: Vec<folio_ui::FolioApp> = self
            .layout
            .favourites
            .iter()
            .filter_map(|id| self.app(id).cloned())
            .collect();

        window.set_placed(ModelRc::new(VecModel::from(placed)));
        window.set_favorite_apps(ModelRc::new(VecModel::from(favourites)));
        window.set_page_count(self.page_count());
    }

    fn commit(&self, window: &folio_ui::Main) {
        save_layout(&self.layout);
        self.push_to(window);
    }

    fn remove_source(&mut self, src_kind: i32, src_index: i32) {
        if src_index < 0 {
            return;
        }
        let index = src_index as usize;
        match src_kind {
            1 if index < self.layout.placed.len() => {
                self.layout.placed.remove(index);
            }
            2 if index < self.layout.favourites.len() => {
                self.layout.favourites.remove(index);
            }
            4 => {
                // Pulling an app out of a folder (index = folder * 100 + app).
                let (folder, inner) = (index / 100, index % 100);
                if let Some(entry) = self.layout.placed.get_mut(folder) {
                    if entry.is_folder && inner < entry.apps.len() {
                        entry.apps.remove(inner);
                        if entry.apps.len() == 1 {
                            entry.storage_id = entry.apps.remove(0);
                            entry.is_folder = false;
                            entry.span_cols = 1;
                            entry.span_rows = 1;
                            entry.name.clear();
                        } else if entry.apps.is_empty() {
                            self.layout.placed.remove(folder);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

fn launch_desktop_entry(storage_id: &str) {
    if let Some(desktop_file) = find_desktop_file(storage_id) {
        if let Err(error) = plasma_mobile::standalone::launch_desktop_file(&desktop_file) {
            eprintln!("Could not launch {storage_id}: {error}");
        }
    } else {
        eprintln!("Could not find desktop entry: {storage_id}");
    }
}

fn run_folio(fullscreen: bool) -> Result<(), Box<dyn std::error::Error>> {
    let mut model = plasma_mobile::containments_homescreens_halcyon_applicationlistmodel::ApplicationListModel::new();
    model.load_applications();

    let mini_px = (20.0 * plasma_mobile::appconfig::display_scale()).ceil().max(16.0) as u32;
    let mut apps_with_meta: Vec<(folio_ui::FolioApp, DesktopMeta)> = model
        .applications()
        .iter()
        .map(|app| {
            let meta = desktop_meta_for(app.storage_id());
            let primary_cat = meta.categories.first().copied().unwrap_or("Lost & Found");
            let ui_app = folio_ui::FolioApp {
                name: app.name().to_owned().into(),
                icon: load_icon(app.icon()),
                mini_icon: load_icon_px(app.icon(), mini_px),
                storage_id: app.storage_id().to_owned().into(),
                running: false,
                category: primary_cat.into(),
                generic_name: meta.generic_name.clone().into(),
                comment: meta.comment.clone().into(),
            };
            (ui_app, meta)
        })
        .collect();
    // Ensure deterministic case-insensitive alphabetical order (matching ApplicationListSearchModel).
    apps_with_meta.sort_by(|(a, _), (b, _)| {
        a.name
            .as_str()
            .to_lowercase()
            .cmp(&b.name.as_str().to_lowercase())
            .then_with(|| a.name.as_str().cmp(b.name.as_str()))
    });
    let applications: Vec<folio_ui::FolioApp> =
        apps_with_meta.iter().map(|(app, _)| app.clone()).collect();

    // Folio's pages and favourites are user-arranged; they are restored from
    // the saved layout and edited by dragging icons out of the drawer.
    let mut state = FolioState {
        layout: load_layout(),
        apps: applications.clone(),
    };
    state.prune();
    let state = Rc::new(RefCell::new(state));

    let window = folio_ui::Main::new()?;
    apply_folio_theme(&window);
    // Keep the home screen content below the (configurable) status bar.
    window.set_top_margin(plasma_mobile::appconfig::statusbar_height());

    // Populate "About this System" summary in Folio's Settings dialog.
    {
        let info = plasma_mobile::sysinfo::SystemInfo::collect();
        if let Some(logo_path) = info.os_logo_path.as_deref() {
            let img = svgicon::png_for(logo_path, 72)
                .and_then(|png| slint::Image::load_from_path(&png).ok())
                .or_else(|| slint::Image::load_from_path(logo_path).ok());
            if let Some(img) = img {
                window.set_sys_distro_logo(img);
                window.set_sys_has_distro_logo(true);
            }
        }
        window.set_sys_os_name(info.os_name.clone().into());
        let os_ver = if !info.os_version.is_empty() && !info.os_name.contains(&info.os_version) {
            info.os_version.clone()
        } else {
            String::new()
        };
        window.set_sys_os_version(os_ver.into());
        window.set_sys_window_system(info.window_system.clone().into());
        window.set_sys_kernel(format!("{} ({})", info.kernel_release, info.kernel_arch).into());
        window.set_sys_hostname(info.hostname.clone().into());
        window.set_sys_uptime(info.uptime.clone().into());
        window.set_sys_cpu_model(info.cpu_model.clone().into());
        window.set_sys_cpu_cores(info.cpu_cores_summary.clone().into());
        window.set_sys_memory(info.memory_total.clone().into());
        window.set_sys_memory_detail(info.memory_detail.clone().into());
        window.set_sys_gpu(info.gpu_summary().into());
        window.set_sys_storage(info.storage.clone().into());
        window.set_sys_storage_pct(info.storage_percent);
        window.set_sys_cameras(info.cameras_summary().into());
    }
    window.on_open_about_system(|| shellbackend::open_settings("native:system"));

    // Embedded virtual keyboard is ALWAYS enabled in Folio so tapping any search
    // field or folder title slides up the Breeze Dark keyboard with both mouse and touch.
    window.set_use_embedded_kb(true);
    window.on_text_input_requested(|target| {
        if target == 0 {
            recents::set_virtual_keyboard_active(false);
        }
    });
    {
        let weak = window.as_weak();
        window.on_kb_key_pressed(move |target, key| {
            let Some(w) = weak.upgrade() else { return };
            let apply = |mut s: String, key: &str| -> String {
                match key {
                    "lang" => s,
                    "backspace" => {
                        s.pop();
                        s
                    }
                    "space" => {
                        s.push(' ');
                        s
                    }
                    "enter" => s,
                    other => {
                        s.push_str(other);
                        s
                    }
                }
            };
            if target == 1 {
                if key.as_str() == "enter" {
                    w.set_kb_visible(false);
                    w.set_kb_target(0);
                    return;
                }
                let next = apply(w.get_krunner_query().to_string(), key.as_str());
                w.set_krunner_query(next.clone().into());
                w.invoke_krunner_query_changed(next.into());
            } else if target == 2 {
                if key.as_str() == "enter" {
                    w.set_kb_visible(false);
                    w.set_kb_target(0);
                    return;
                }
                let next = apply(w.get_drawer_search_text().to_string(), key.as_str());
                w.set_drawer_search_text(next.clone().into());
                w.invoke_search_changed(next.into());
            } else if target == 3 {
                if key.as_str() == "enter" {
                    w.set_kb_visible(false);
                    w.set_kb_target(0);
                    return;
                }
                let next = apply(w.get_active_folder_name().to_string(), key.as_str());
                w.set_active_folder_name(next.clone().into());
                let folder_idx = w.get_active_folder_index();
                if folder_idx >= 0 {
                    w.invoke_rename_folder(folder_idx, next.into());
                }
            }
        });
    }

    // Load persisted Folio settings from [Folio] in plasmamobilerc (4x6 default).
    let read_i32 = |key: &str, default: i32| {
        plasma_mobile::appconfig::read_value("Folio", key)
            .and_then(|v| v.trim().parse::<i32>().ok())
            .unwrap_or(default)
    };
    let grid_cfg = plasma_mobile::appconfig::folio_grid_config();
    window.set_columns(grid_cfg.columns);
    window.set_rows(grid_cfg.rows);
    window.set_icon_size_px(read_i32("delegateIconSize", 48).clamp(24, 128));
    window.set_show_pages_labels(plasma_mobile::appconfig::read_bool("Folio", "showPagesAppLabels", true));
    window.set_show_favourites_labels(plasma_mobile::appconfig::read_bool("Folio", "showFavoritesAppLabels", false));
    window.set_show_favourites_background(plasma_mobile::appconfig::read_bool("Folio", "showFavoritesBarBackground", true));
    window.set_lock_layout(plasma_mobile::appconfig::read_bool("Folio", "lockLayout", false));
    window.set_page_transition_effect(read_i32("pageTransitionEffect", 0));
    window.set_wallpaper_blur_effect(read_i32("wallpaperBlurEffect", 0).clamp(0, 2));
    window.set_double_tap_to_lock(plasma_mobile::appconfig::read_bool("Folio", "doubleTapToLock", false));

    {
        let weak = window.as_weak();
        let state = state.clone();
        window.on_setting_changed(move || {
            let Some(w) = weak.upgrade() else { return };
            let cols = w.get_columns().clamp(
                plasma_mobile::appconfig::FOLIO_MIN_COLUMNS,
                plasma_mobile::appconfig::FOLIO_MAX_COLUMNS,
            );
            let rows = w.get_rows().clamp(
                plasma_mobile::appconfig::FOLIO_MIN_ROWS,
                plasma_mobile::appconfig::FOLIO_MAX_ROWS,
            );
            plasma_mobile::appconfig::write_folio_grid_config(cols, rows);
            plasma_mobile::appconfig::write_value("Folio", "delegateIconSize", &w.get_icon_size_px().to_string());
            plasma_mobile::appconfig::write_bool("Folio", "showPagesAppLabels", w.get_show_pages_labels());
            plasma_mobile::appconfig::write_bool("Folio", "showFavoritesAppLabels", w.get_show_favourites_labels());
            plasma_mobile::appconfig::write_bool("Folio", "showFavoritesBarBackground", w.get_show_favourites_background());
            plasma_mobile::appconfig::write_bool("Folio", "lockLayout", w.get_lock_layout());
            plasma_mobile::appconfig::write_value("Folio", "pageTransitionEffect", &w.get_page_transition_effect().to_string());
            plasma_mobile::appconfig::write_value("Folio", "wallpaperBlurEffect", &w.get_wallpaper_blur_effect().to_string());
            plasma_mobile::appconfig::write_bool("Folio", "doubleTapToLock", w.get_double_tap_to_lock());
            let mut st = state.borrow_mut();
            st.layout.reflow_for_grid(cols, rows);
            st.commit(&w);
        });
    }
    window.on_trigger_device_lock(|| {
        if let Err(error) = Command::new("loginctl").arg("lock-session").spawn() {
            eprintln!("Could not lock the session: {error}");
        }
    });
    window.on_open_wallpaper_selector(|| {
        if Command::new("kcmshell6").arg("kcm_wallpaper").spawn().is_err() {
            if let Err(error) = Command::new("systemsettings").arg("kcm_wallpaper").spawn() {
                eprintln!("Could not open wallpaper settings: {error}");
            }
        }
    });

    let categories_vec = build_categories(&apps_with_meta);
    window.set_drawer_apps(ModelRc::new(VecModel::from(applications.clone())));
    window.set_categories(ModelRc::new(VecModel::from(categories_vec.clone())));
    window.window().set_fullscreen(fullscreen);
    state.borrow().push_to(&window);
    let folio_home_size = make_home_size(window.as_weak());
    let kb_panel = KeyboardPanel::new(folio_home_size.clone());
    let overlay = overlay_ui::Main::new()?;
    let _shell = attach_overlay_shell(&overlay, backdrop_image(), folio_home_size.clone(), kb_panel.clone());
    overlay.show()?;
    debug_open_drawer(overlay.as_weak());

    // Theme selection inside Folio's SettingsDialog immediately updates Folio, Overlay & KeyboardPanel.
    {
        let weak = window.as_weak();
        let overlay_weak = overlay.as_weak();
        let kb_weak = kb_panel.window.as_weak();
        window.on_theme_selected(move |id| {
            plasma_mobile::theme::set_active_theme(id.as_str());
            let pal = plasma_mobile::theme::active_theme().to_palette();
            if let Some(w) = weak.upgrade() {
                apply_folio_theme(&w);
                if wallpaper_path().is_none() {
                    let (sharp, blurred) = load_wallpaper_pair();
                    w.set_wallpaper_image(sharp);
                    w.set_wallpaper_blur_image(blurred);
                }
            }
            if let Some(ov) = overlay_weak.upgrade() {
                apply_shell_theme(&ov, &pal);
            }
            if let Some(kb) = kb_weak.upgrade() {
                apply_keyboard_panel_theme(&kb, &pal);
            }
        });
    }

    // Live polling (~1.5s) of plasmamobilerc & custom themes dir so theme/grid changes
    // made in plasma-settings-rs propagate LIVE to the running Folio shell, Overlay & Keyboard.
    let _folio_live_sync_timer = {
        let weak = window.as_weak();
        let overlay_weak = overlay.as_weak();
        let kb_weak = kb_panel.window.as_weak();
        let state = state.clone();
        let last_theme_stamp = RefCell::new(plasma_mobile::theme::theme_stamp());
        let last_grid = RefCell::new(grid_cfg);
        let timer = slint::Timer::default();
        timer.start(slint::TimerMode::Repeated, Duration::from_millis(1500), move || {
            let now_stamp = plasma_mobile::theme::theme_stamp();
            if *last_theme_stamp.borrow() != now_stamp {
                *last_theme_stamp.borrow_mut() = now_stamp;
                let pal = plasma_mobile::theme::active_theme().to_palette();
                if let Some(w) = weak.upgrade() {
                    apply_folio_theme(&w);
                }
                if let Some(ov) = overlay_weak.upgrade() {
                    apply_shell_theme(&ov, &pal);
                }
                if let Some(kb) = kb_weak.upgrade() {
                    apply_keyboard_panel_theme(&kb, &pal);
                }
            }
            let now_grid = plasma_mobile::appconfig::folio_grid_config();
            if *last_grid.borrow() != now_grid {
                *last_grid.borrow_mut() = now_grid;
                if let Some(w) = weak.upgrade() {
                    w.set_columns(now_grid.columns);
                    w.set_rows(now_grid.rows);
                    let mut st = state.borrow_mut();
                    st.layout.reflow_for_grid(now_grid.columns, now_grid.rows);
                    st.push_to(&w);
                }
            }
        });
        timer
    };
    window.window().on_close_requested(|| {
        let _ = slint::quit_event_loop();
        slint::CloseRequestResponse::HideWindow
    });

    {
        let (sharp, blurred) = load_wallpaper_pair();
        window.set_wallpaper_image(sharp);
        window.set_wallpaper_blur_image(blurred);
    }

    // Recent apps: open windows reported by KWin + active foreground app tracking
    // for true iOS / HyperOS reverse app close & minimize morph animations.
    let recents_backend = recents::start();
    let recents_apps = applications.clone();
    let recents_weak = window.as_weak();
    let mut recents_order: Vec<String> = Vec::new();
    let recents_timer = slint::Timer::default();
    let recents_model = Rc::new(VecModel::<folio_ui::RecentWindow>::default());
    window.set_recent_windows(ModelRc::from(recents_model.clone()));
    let recents_model = recents_model.clone();
    let last_foreground_app: Rc<RefCell<Option<ForegroundApp>>> = Rc::new(RefCell::new(None));
    let nav_size = folio_home_size.clone();
    let nav = NavBar::new(nav_size.clone(), kb_panel.clone());
    {
        let weak = window.as_weak();
        let state = state.clone();
        let last_fg = last_foreground_app.clone();
        nav.window.on_go_home(move || {
            let fg = last_fg.borrow_mut().take();
            recents::go_home();
            if let Some(w) = weak.upgrade() {
                if let Some(fg) = fg {
                    trigger_folio_close_morph(&w, &state.borrow(), &fg);
                } else {
                    w.invoke_trigger_home_settle();
                }
            }
        });
    }
    {
        let weak = window.as_weak();
        let state = state.clone();
        let last_fg = last_foreground_app.clone();
        window.on_home_gesture_triggered(move || {
            let fg = last_fg.borrow_mut().take();
            if let Some(w) = weak.upgrade() {
                if let Some(fg) = fg {
                    trigger_folio_close_morph(&w, &state.borrow(), &fg);
                } else {
                    w.invoke_trigger_home_settle();
                }
            }
        });
    }
    {
        let weak = window.as_weak();
        let last_fg = last_foreground_app.clone();
        nav.window.on_open_recents(move || {
            // Opening recents shouldn't also fire the close-to-icon morph
            let _ = last_fg.borrow_mut().take();
            recents::go_home();
            let weak = weak.clone();
            slint::Timer::single_shot(Duration::from_millis(280), move || {
                if let Some(window) = weak.upgrade() {
                    window.invoke_open_recents();
                }
            });
        });
    }
    let mut last_list: Vec<recents::WindowInfo> = Vec::new();
    let mut last_version = 0u64;
    let recents_state = state.clone();
    let recents_fg = last_foreground_app.clone();
    recents_timer.start(slint::TimerMode::Repeated, Duration::from_millis(250), move || {
        let mut changed = false;
        while let Ok(list) = recents_backend.updates.try_recv() {
            last_list = list;
            changed = true;
        }
        let version = recents::THUMB_VERSION.load(std::sync::atomic::Ordering::Relaxed);
        if version != last_version {
            last_version = version;
            changed = true;
        }
        let any_visible = last_list.iter().any(|w| !w.minimized);
        nav.update(nav_size.as_ref(), any_visible);

        // Keep `last_foreground_app` up to date; if the previously foreground
        // Wayland window disappeared (closed on its own) or all windows were
        // minimized via KWin bottom-edge swipe, trigger the reverse close morph!
        let active_win = last_list
            .iter()
            .find(|w| w.active && !w.minimized)
            .or_else(|| last_list.iter().find(|w| !w.minimized));
        if let Some(w) = active_win {
            let candidates = [w.app.clone(), w.resource_class.to_lowercase()];
            let found = candidates.iter().find_map(|name| {
                if name.is_empty() {
                    return None;
                }
                let id = format!("{}.desktop", name.trim_end_matches(".desktop"));
                recents_apps
                    .iter()
                    .find(|app| app.storage_id.as_str().eq_ignore_ascii_case(&id))
            });
            let storage_id = found
                .map(|app| app.storage_id.to_string())
                .unwrap_or_else(|| format!("{}.desktop", w.app.trim_end_matches(".desktop")));
            let app_name = found
                .map(|app| app.name.to_string())
                .unwrap_or_else(|| w.title.clone());
            let icon = match found {
                Some(app) => app.icon.clone(),
                None => {
                    let name = if w.app.is_empty() { &w.resource_class } else { &w.app };
                    load_icon(name)
                }
            };
            let prev_thumb = recents_fg
                .borrow()
                .as_ref()
                .filter(|fg| fg.window_id == w.id)
                .and_then(|fg| fg.thumbnail.clone());
            let thumb = thumb_image_for(&w.id).or(prev_thumb);
            *recents_fg.borrow_mut() = Some(ForegroundApp {
                window_id: w.id.clone(),
                storage_id,
                app_name,
                icon,
                thumbnail: thumb,
            });
        } else if changed {
            let prev_had_window = recents_fg
                .borrow()
                .as_ref()
                .map(|fg| !fg.window_id.is_empty())
                .unwrap_or(false);
            if prev_had_window {
                if let (Some(win), Some(fg)) = (recents_weak.upgrade(), recents_fg.borrow_mut().take()) {
                    trigger_folio_close_morph(&win, &recents_state.borrow(), &fg);
                }
            }
        }

        let (true, Some(_window)) = (changed, recents_weak.upgrade()) else {
            return;
        };
        let list = last_list.clone();

        // Most recently used first: the active window leads, newcomers follow.
        recents_order.retain(|id| list.iter().any(|w| &w.id == id));
        for w in &list {
            if !recents_order.contains(&w.id) {
                recents_order.insert(0, w.id.clone());
            }
        }
        if let Some(active) = list.iter().find(|w| w.active) {
            recents_order.retain(|id| id != &active.id);
            recents_order.insert(0, active.id.clone());
        }

        let items: Vec<folio_ui::RecentWindow> = recents_order
            .iter()
            .filter_map(|id| list.iter().find(|w| &w.id == id))
            .map(|w| {
                let candidates = [w.app.clone(), w.resource_class.to_lowercase()];
                let found = candidates.iter().find_map(|name| {
                    if name.is_empty() {
                        return None;
                    }
                    let id = format!("{}.desktop", name.trim_end_matches(".desktop"));
                    recents_apps
                        .iter()
                        .find(|app| app.storage_id.as_str().eq_ignore_ascii_case(&id))
                });
                let icon = match found {
                    Some(app) => app.icon.clone(),
                    None => {
                        let name = if w.app.is_empty() { &w.resource_class } else { &w.app };
                        load_icon(name)
                    }
                };
                let thumb = recents::thumbnail(&w.id).map(|(width, height, rgba)| {
                    let cap = plasma_mobile::appconfig::AssetArea::Recents.px();
                    let (width, height, rgba) = shrink_rgba(width, height, rgba, cap);
                    slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&rgba, width, height))
                });
                folio_ui::RecentWindow {
                    has_thumbnail: thumb.is_some(),
                    thumbnail: thumb.unwrap_or_default(),
                    id: w.id.clone().into(),
                    title: w.title.clone().into(),
                    name: found
                        .map(|app| app.name.clone())
                        .unwrap_or_else(|| w.resource_class.clone().into()),
                    icon,
                }
            })
            .collect();
        // Update in place: replacing the whole model every few seconds destroyed the
        // cards (and any gesture or close animation running on them).
        let mut i = 0;
        for item in items {
            let mut handled = false;
            while i < recents_model.row_count() {
                let existing = recents_model.row_data(i).map(|row| row.id);
                if existing.as_ref() == Some(&item.id) {
                    recents_model.set_row_data(i, item.clone());
                    handled = true;
                    break;
                }
                // The row at `i` is gone unless the new window shows up further down.
                let later = (i + 1..recents_model.row_count())
                    .any(|j| recents_model.row_data(j).map(|row| row.id) == Some(item.id.clone()));
                if later {
                    recents_model.remove(i);
                } else {
                    break;
                }
            }
            if !handled {
                recents_model.insert(i, item);
            }
            i += 1;
        }
        while recents_model.row_count() > i {
            recents_model.remove(recents_model.row_count() - 1);
        }
    });
    let calc_icon;
    {
        let mut ic = shellbackend::IconCache::default();
        window.set_recents_icon_close(ic.load_px(&["window-close", "dialog-close"], true, 16));
        window.set_recents_icon_clear(ic.load_px(&["edit-clear-history", "edit-clear-all", "edit-clear"], true, 22));
        window.set_recents_icon_none(ic.load_px(&["edit-none", "dialog-cancel", "window-close"], true, 64));
        window.set_icon_search(ic.load_px(&["search", "edit-find"], true, 16));
        window.set_icon_clear(ic.load_px(&["edit-clear-locationbar-rtl", "edit-clear", "window-close"], true, 16));
        window.set_icon_arrow_up(ic.load_px(&["arrow-up", "go-up"], true, 16));
        window.set_icon_remove(ic.load_px(&["edit-delete-remove", "edit-delete", "emblem-favorite"], true, 16));
        window.set_icon_info(ic.load_px(&["documentinfo", "dialog-information", "help-about"], true, 16));
        window.set_icon_wallpaper(ic.load_px(&["edit-image", "preferences-desktop-wallpaper"], true, 22));
        window.set_icon_settings(ic.load_px(&["settings-configure", "configure"], true, 22));
        window.set_icon_widgets(ic.load_px(&["widget-alternatives", "list-add"], true, 22));
        window.set_icon_close(ic.load_px(&["window-close", "dialog-close"], true, 16));
        window.set_icon_back(ic.load_px(&["go-previous", "arrow-left"], true, 16));
        calc_icon = load_icon("accessories-calculator");
    }
    window.on_recent_activate(|id| recents::activate(id.as_str()));
    window.on_recent_close(|id| recents::close(id.as_str()));
    window.on_recent_close_all(recents::close_all);

    let searchable = Rc::new(apps_with_meta);
    {
        let searchable = searchable.clone();
        let weak = window.as_weak();
        window.on_search_changed(move |query| {
            if let Some(window) = weak.upgrade() {
                let needle = query.trim().to_lowercase();
                let filtered: Vec<folio_ui::FolioApp> = if needle.is_empty() {
                    searchable.iter().map(|(app, _)| app.clone()).collect()
                } else {
                    searchable
                        .iter()
                        .filter(|(app, meta)| {
                            app.name.as_str().to_lowercase().contains(needle.as_str())
                                || meta.generic_name.to_lowercase().contains(needle.as_str())
                                || meta.keywords.to_lowercase().contains(needle.as_str())
                        })
                        .map(|(app, _)| app.clone())
                        .collect()
                };
                window.set_drawer_apps(ModelRc::new(VecModel::from(filtered)));
            }
        });
    }

    {
        let searchable = searchable.clone();
        let weak = window.as_weak();
        window.on_krunner_query_changed(move |query| {
            let Some(window) = weak.upgrade() else { return };
            let needle = query.trim().to_lowercase();
            if needle.is_empty() {
                window.set_search_results(ModelRc::new(VecModel::from(Vec::new())));
                return;
            }
            let mut results: Vec<folio_ui::SearchResult> = Vec::new();
            if let Some(val) = eval_simple_math(query.as_str()) {
                let formatted = if (val - val.round()).abs() < 1e-9 && val.abs() < 1e15 {
                    format!("{}", val.round() as i64)
                } else {
                    format!("{val:.6}").trim_end_matches('0').trim_end_matches('.').to_owned()
                };
                results.push(folio_ui::SearchResult {
                    title: formatted.into(),
                    subtitle: format!("{} = ", query.trim()).into(),
                    icon: calc_icon.clone(),
                    storage_id: "".into(),
                    section: "Calculator".into(),
                });
            }
            let mut prefix_matches = Vec::new();
            let mut other_matches = Vec::new();
            for (app, meta) in searchable.iter() {
                let name_lc = app.name.as_str().to_lowercase();
                let gen_lc = meta.generic_name.to_lowercase();
                let comment_lc = meta.comment.to_lowercase();
                let kw_lc = meta.keywords.to_lowercase();
                if name_lc.starts_with(needle.as_str()) {
                    prefix_matches.push((app, meta));
                } else if name_lc.contains(needle.as_str())
                    || gen_lc.contains(needle.as_str())
                    || comment_lc.contains(needle.as_str())
                    || kw_lc.contains(needle.as_str())
                {
                    other_matches.push((app, meta));
                }
            }
            for (app, meta) in prefix_matches.into_iter().chain(other_matches).take(12) {
                let subtitle = if !meta.comment.is_empty() {
                    meta.comment.as_str()
                } else if !meta.generic_name.is_empty() {
                    meta.generic_name.as_str()
                } else {
                    app.category.as_str()
                };
                results.push(folio_ui::SearchResult {
                    title: app.name.clone(),
                    subtitle: subtitle.into(),
                    icon: app.icon.clone(),
                    storage_id: app.storage_id.clone(),
                    section: "Applications".into(),
                });
            }
            window.set_search_results(ModelRc::new(VecModel::from(results)));
        });
    }

    // Optional in-memory debug layout for screenshot verification of 4x6 grid + 2x2 / 2x1 / 1x1 folders.
    // ONLY active when PLASMA_MOBILE_DEBUG_LARGE_FOLDERS=1 is explicitly set; NEVER saved to disk!
    if env::var("PLASMA_MOBILE_DEBUG_LARGE_FOLDERS").ok().as_deref() == Some("1") {
        let mut st = state.borrow_mut();
        let ids: Vec<String> = st
            .apps
            .iter()
            .take(24)
            .map(|a| a.storage_id.to_string())
            .collect();
        if ids.len() >= 10 {
            st.layout.favourites = ids.iter().take(4).cloned().collect();
            st.layout.placed.clear();
            // 2x2 Large Folder at (row 0..2, col 0..2) with 6 apps (shows 3 large + 2x2 overflow cluster)
            st.layout.placed.push(PlacedEntry {
                is_folder: true,
                name: "Essentials".into(),
                apps: ids[0..6.min(ids.len())].to_vec(),
                page: 0,
                row: 0,
                column: 0,
                span_cols: 2,
                span_rows: 2,
                ..Default::default()
            });
            // 2x1 Wide HyperOS Pill Folder at (row 0, col 2..4) with 5 apps (3 direct + mini overflow)
            let wide_end = 11.min(ids.len());
            st.layout.placed.push(PlacedEntry {
                is_folder: true,
                name: "Media".into(),
                apps: ids[6.min(ids.len())..wide_end].to_vec(),
                page: 0,
                row: 0,
                column: 2,
                span_cols: 2,
                span_rows: 1,
                ..Default::default()
            });
            // Normal 1x1 apps in row 1 col 2 & 3
            if ids.len() > 11 {
                st.layout.placed.push(PlacedEntry {
                    storage_id: ids[11].clone(),
                    page: 0,
                    row: 1,
                    column: 2,
                    ..Default::default()
                });
            }
            if ids.len() > 12 {
                st.layout.placed.push(PlacedEntry {
                    storage_id: ids[12].clone(),
                    page: 0,
                    row: 1,
                    column: 3,
                    ..Default::default()
                });
            }
            // Classic 1x1 Folder at (row 2, col 0)
            st.layout.placed.push(PlacedEntry {
                is_folder: true,
                name: "Tools".into(),
                apps: ids[0..4.min(ids.len())].to_vec(),
                page: 0,
                row: 2,
                column: 0,
                span_cols: 1,
                span_rows: 1,
                ..Default::default()
            });
            // Fill rows 2..5 with crisp normal app icons to showcase the full 4x6 grid
            let mut cursor = 13usize;
            for &(r, c) in &[
                (2, 1), (2, 2), (2, 3),
                (3, 0), (3, 1), (3, 2), (3, 3),
                (4, 0), (4, 1), (4, 2), (4, 3),
                (5, 0), (5, 1), (5, 2), (5, 3),
            ] {
                let id = ids[cursor % ids.len()].clone();
                cursor += 1;
                st.layout.placed.push(PlacedEntry {
                    storage_id: id,
                    page: 0,
                    row: r,
                    column: c,
                    ..Default::default()
                });
            }
            st.push_to(&window);
        }
    }

    // Development / headless visual test hook:
    // PLASMA_MOBILE_DEBUG_FOLIO=drawer|categories|expanded|folder|search|search-query|homescreen|settings|settings-dialog|launch-anim
    if let Ok(debug_mode) = env::var("PLASMA_MOBILE_DEBUG_FOLIO") {
        let mode = debug_mode.trim().to_ascii_lowercase();
        let weak = window.as_weak();
        let state_dbg = state.clone();
        let cats_dbg = categories_vec.clone();
        slint::Timer::single_shot(Duration::from_millis(250), move || {
            let Some(w) = weak.upgrade() else { return };
            match mode.as_str() {
                "drawer" => w.invoke_debug_open_drawer(0),
                "categories" => w.invoke_debug_open_drawer(1),
                "expanded" => {
                    let idx = cats_dbg
                        .iter()
                        .position(|c| c.apps.row_count() > 4)
                        .unwrap_or(0) as i32;
                    w.invoke_debug_open_expanded_category(idx);
                }
                "folder" => {
                    let mut st = state_dbg.borrow_mut();
                    let folder_idx = match st.layout.placed.iter().position(|e| e.is_folder) {
                        Some(idx) => idx,
                        None => {
                            let sample: Vec<String> = st
                                .apps
                                .iter()
                                .take(5)
                                .map(|a| a.storage_id.to_string())
                                .collect();
                            st.layout.placed.push(PlacedEntry {
                                is_folder: true,
                                name: "Folder".to_owned(),
                                apps: sample,
                                page: 0,
                                row: 0,
                                column: 0,
                                ..Default::default()
                            });
                            st.push_to(&w);
                            st.layout.placed.len() - 1
                        }
                    };
                    drop(st);
                    w.invoke_debug_open_folder(folder_idx as i32);
                }
                "launch-anim" => {
                    let mut st = state_dbg.borrow_mut();
                    if st.layout.placed.is_empty() {
                        let ids: Vec<String> = st
                            .apps
                            .iter()
                            .take(12)
                            .map(|a| a.storage_id.to_string())
                            .collect();
                        st.layout.favourites = ids.iter().take(4).cloned().collect();
                        for (i, id) in ids.iter().take(8).enumerate() {
                            st.layout.placed.push(PlacedEntry {
                                storage_id: id.clone(),
                                page: 0,
                                row: (i / 4) as i32,
                                column: (i % 4) as i32,
                                ..Default::default()
                            });
                        }
                        st.push_to(&w);
                    }
                    drop(st);
                    w.invoke_debug_preview_launch_anim();
                }
                "homescreen" => {
                    let mut st = state_dbg.borrow_mut();
                    if st.layout.placed.is_empty() && st.layout.favourites.is_empty() {
                        let ids: Vec<String> = st
                            .apps
                            .iter()
                            .take(12)
                            .map(|a| a.storage_id.to_string())
                            .collect();
                        for (i, id) in ids.iter().take(4).enumerate() {
                            st.layout.favourites.push(id.clone());
                            st.layout.placed.push(PlacedEntry {
                                storage_id: id.clone(),
                                page: 0,
                                row: 0,
                                column: i as i32,
                                ..Default::default()
                            });
                        }
                        if ids.len() >= 7 {
                            st.layout.placed.push(PlacedEntry {
                                is_folder: true,
                                name: "Folder".to_owned(),
                                apps: ids[4..7].to_vec(),
                                page: 0,
                                row: 1,
                                column: 0,
                                ..Default::default()
                            });
                        }
                        if ids.len() >= 9 {
                            st.layout.placed.push(PlacedEntry {
                                storage_id: ids[7].clone(),
                                page: 0,
                                row: 1,
                                column: 1,
                                ..Default::default()
                            });
                            st.layout.placed.push(PlacedEntry {
                                storage_id: ids[8].clone(),
                                page: 1,
                                row: 0,
                                column: 0,
                                ..Default::default()
                            });
                        }
                        st.push_to(&w);
                    }
                }
                "search" => w.invoke_debug_open_search("".into()),
                "search-kb" => w.invoke_debug_open_search_kb("".into()),
                "search-query" => w.invoke_debug_open_search("fi".into()),
                "search-calc" => w.invoke_debug_open_search("24 * 7".into()),
                "settings" => w.invoke_debug_open_settings(),
                "settings-dialog" => w.invoke_debug_open_settings_dialog(),
                _ => {}
            }
        });
    }

    // Debug env trigger: PLASMA_MOBILE_DEBUG_ABOUT=1 opens SettingsDialog directly on About System tab.
    if env::var("PLASMA_MOBILE_DEBUG_ABOUT").ok().as_deref() == Some("1") {
        let weak = window.as_weak();
        slint::Timer::single_shot(Duration::from_millis(250), move || {
            if let Some(w) = weak.upgrade() {
                w.invoke_debug_open_about_dialog();
            }
        });
    }

    // Debug env trigger: PLASMA_MOBILE_DEBUG_CLOSE_ANIM=1 freezes mid-flight reverse app close morph.
    if env::var("PLASMA_MOBILE_DEBUG_CLOSE_ANIM").ok().as_deref() == Some("1") {
        let weak = window.as_weak();
        let state_dbg = state.clone();
        slint::Timer::single_shot(Duration::from_millis(260), move || {
            let Some(w) = weak.upgrade() else { return };
            let mut st = state_dbg.borrow_mut();
            if st.layout.placed.is_empty() {
                let ids: Vec<String> = st
                    .apps
                    .iter()
                    .take(12)
                    .map(|a| a.storage_id.to_string())
                    .collect();
                st.layout.favourites = ids.iter().take(4).cloned().collect();
                for (i, id) in ids.iter().take(8).enumerate() {
                    st.layout.placed.push(PlacedEntry {
                        storage_id: id.clone(),
                        page: 0,
                        row: (i / 4) as i32,
                        column: (i % 4) as i32,
                        ..Default::default()
                    });
                }
                st.push_to(&w);
            }
            let sample = st
                .layout
                .placed
                .iter()
                .find(|e| !e.is_folder)
                .and_then(|e| st.app(&e.storage_id))
                .or_else(|| st.apps.first())
                .cloned();
            if let Some(app) = sample {
                let (tx, ty, tw, th) = folio_icon_rect(&st, &w, app.storage_id.as_str());
                drop(st);
                w.invoke_debug_preview_close_anim(
                    app.icon,
                    slint::Image::default(),
                    false,
                    tx,
                    ty,
                    tw,
                    th,
                );
            }
        });
    }

    {
        let weak = window.as_weak();
        let state = state.clone();
        let last_fg = last_foreground_app.clone();
        window.on_launch_app(move |storage_id| {
            if let Some(app) = state.borrow().app(storage_id.as_str()) {
                *last_fg.borrow_mut() = Some(ForegroundApp {
                    window_id: String::new(),
                    storage_id: app.storage_id.to_string(),
                    app_name: app.name.to_string(),
                    icon: app.icon.clone(),
                    thumbnail: None,
                });
            }
            launch_desktop_entry(storage_id.as_str());
            // Once the app is up the drawer should not still be open behind it.
            let weak = weak.clone();
            slint::Timer::single_shot(Duration::from_millis(900), move || {
                if let Some(window) = weak.upgrade() {
                    window.invoke_close_transients();
                }
            });
        });
    }

    {
        let state = state.clone();
        window.on_cell_occupied(move |page, row, column| {
            state
                .borrow()
                .layout
                .cell_occupied(page, row, column)
                .map(|index| index as i32)
                .unwrap_or(-1)
        });
    }

    {
        let state = state.clone();
        let weak = window.as_weak();
        window.on_place_app(move |storage_id, page, row, column, src_kind, src_index| {
            let Some(window) = weak.upgrade() else {
                return;
            };
            let cols = window.get_columns().max(2);
            let rows = window.get_rows().max(2);
            let mut state = state.borrow_mut();
            let moved = if src_kind == 1 && src_index >= 0 && (src_index as usize) < state.layout.placed.len() {
                // Moving an existing app or folder keeps its contents and span.
                Some(state.layout.placed.remove(src_index as usize))
            } else {
                state.remove_source(src_kind, src_index);
                None
            };
            let mut entry = moved.unwrap_or_else(|| PlacedEntry {
                storage_id: storage_id.to_string(),
                ..Default::default()
            });
            let sc = entry.eff_span_cols().min(cols);
            let sr = entry.eff_span_rows().min(rows);
            entry.page = page.max(0);
            entry.row = row.clamp(0, (rows - sr).max(0));
            entry.column = column.clamp(0, (cols - sc).max(0));
            state.layout.placed.push(entry);
            let new_idx = state.layout.placed.len() - 1;
            if state.layout.placed[new_idx].is_folder && (sc > 1 || sr > 1) {
                state.layout.resize_folder(new_idx, sc, sr, cols, rows);
            } else {
                state.layout.reflow_for_grid(cols, rows);
            }
            state.commit(&window);
        });
    }

    {
        let state = state.clone();
        let weak = window.as_weak();
        window.on_fav_app(move |storage_id, index, src_kind, src_index| {
            let Some(window) = weak.upgrade() else {
                return;
            };
            let mut state = state.borrow_mut();
            state.remove_source(src_kind, src_index);
            let at = (index.max(0) as usize).min(state.layout.favourites.len());
            state.layout.favourites.insert(at, storage_id.to_string());
            state.commit(&window);
        });
    }

    {
        let state = state.clone();
        let weak = window.as_weak();
        window.on_merge_app(move |storage_id, page, row, column, src_kind, src_index| {
            let Some(window) = weak.upgrade() else {
                return;
            };
            let mut state = state.borrow_mut();
            let id = storage_id.to_string();
            state.remove_source(src_kind, src_index);
            if let Some(target) = state
                .layout
                .placed
                .iter_mut()
                .find(|e| e.covers(page, row, column))
            {
                if target.is_folder {
                    if !target.apps.contains(&id) {
                        target.apps.push(id);
                    }
                } else if target.storage_id != id {
                    let existing = std::mem::take(&mut target.storage_id);
                    target.is_folder = true;
                    target.span_cols = 1;
                    target.span_rows = 1;
                    target.name = "Folder".to_owned();
                    target.apps = vec![existing, id];
                }
            } else {
                state.layout.placed.push(PlacedEntry {
                    storage_id: id,
                    page,
                    row,
                    column,
                    ..Default::default()
                });
            }
            state.commit(&window);
        });
    }

    {
        let state = state.clone();
        window.on_rename_folder(move |index, name| {
            let mut state = state.borrow_mut();
            if let Some(entry) = state.layout.placed.get_mut(index.max(0) as usize) {
                if entry.is_folder {
                    entry.name = name.to_string();
                }
            }
            save_layout(&state.layout);
        });
    }

    {
        let state = state.clone();
        let weak = window.as_weak();
        window.on_resize_folder(move |index, span_cols, span_rows| {
            let Some(window) = weak.upgrade() else {
                return;
            };
            let cols = window.get_columns().max(2);
            let rows = window.get_rows().max(2);
            let mut state = state.borrow_mut();
            if index >= 0
                && state
                    .layout
                    .resize_folder(index as usize, span_cols, span_rows, cols, rows)
            {
                state.commit(&window);
            }
        });
    }

    {
        let state = state.clone();
        let weak = window.as_weak();
        window.on_folder_closed(move || {
            if let Some(window) = weak.upgrade() {
                state.borrow().push_to(&window);
            }
        });
    }

    {
        let state = state.clone();
        let weak = window.as_weak();
        window.on_remove_delegate(move |kind, index| {
            let Some(window) = weak.upgrade() else {
                return;
            };
            let mut state = state.borrow_mut();
            state.remove_source(kind, index);
            state.commit(&window);
        });
    }

    plasma_mobile::snapshot::arm(&window, "folio");
    plasma_mobile::snapshot::arm(&overlay, "folio-overlay");
    window.run()?;
    Ok(())
}

fn build_categories(
    applications: &[(folio_ui::FolioApp, DesktopMeta)],
) -> Vec<folio_ui::FolioCategory> {
    // Matches KDE's /etc/xdg/menus/plasma-applications.menu order.
    let order = [
        "Development",
        "Science & Math",
        "Education",
        "Games",
        "Graphics",
        "Internet",
        "Multimedia",
        "Office",
        "System",
        "Utilities",
        "Help",
        "Lost & Found",
    ];
    order
        .iter()
        .filter_map(|name| {
            let apps: Vec<folio_ui::FolioApp> = applications
                .iter()
                .filter(|(_, meta)| meta.categories.iter().any(|c| c == name))
                .map(|(app, _)| app.clone())
                .collect();
            if apps.is_empty() {
                None
            } else {
                Some(folio_ui::FolioCategory {
                    name: (*name).into(),
                    apps: ModelRc::new(VecModel::from(apps)),
                })
            }
        })
        .collect()
}

fn update_clock(window: &halcyon_ui::Main) {
    let (time, date) = current_clock();
    window.set_clock_time(time.into());
    window.set_clock_date(date.into());
}

fn current_clock() -> (String, String) {
    unsafe {
        let mut now: libc::time_t = 0;
        libc::time(&mut now);
        let mut local: libc::tm = std::mem::zeroed();
        libc::localtime_r(&now, &mut local);

        let mut time_buf = [0_i8; 32];
        let mut date_buf = [0_i8; 128];
        libc::strftime(
            time_buf.as_mut_ptr(),
            time_buf.len(),
            b"%H:%M\0".as_ptr().cast(),
            &local,
        );
        libc::strftime(
            date_buf.as_mut_ptr(),
            date_buf.len(),
            b"%A, %e %B %Y\0".as_ptr().cast(),
            &local,
        );

        let date = CStr::from_ptr(date_buf.as_ptr())
            .to_string_lossy()
            .replace("  ", " ");
        (
            CStr::from_ptr(time_buf.as_ptr())
                .to_string_lossy()
                .into_owned(),
            date,
        )
    }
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

fn find_desktop_file(storage_id: &str) -> Option<PathBuf> {
    xdg_data_dirs()
        .into_iter()
        .map(|dir| dir.join("applications").join(storage_id))
        .find(|path| path.is_file())
}

/// Application icon rasterised at exact `px` (supersampled SVG / area-downscaled PNG).
fn load_icon_px(icon: &str, px: u32) -> slint::Image {
    // Always pick high-detail icon source (>= 48px design) and downscale cleanly to `px`.
    let lookup_px = px.max(48);
    resolve_icon(icon, lookup_px)
        .or_else(|| resolve_icon("applications-system", lookup_px))
        .and_then(|path| {
            svgicon::png_for(&path, px)
                .and_then(|png| slint::Image::load_from_path(&png).ok())
                .or_else(|| slint::Image::load_from_path(&path).ok())
        })
        .unwrap_or_default()
}

/// Application icon rasterised at `apps_quality_assets` (plasmamobilerc, [Assets]).
fn load_icon(icon: &str) -> slint::Image {
    let px = plasma_mobile::appconfig::AssetArea::Apps.px();
    load_icon_px(icon, px)
}

fn resolve_icon(icon: &str, px: u32) -> Option<PathBuf> {
    let themes = icontheme::theme_chain(false);
    icontheme::find(icon, icontheme::APP_CONTEXTS, px, &themes)
}

fn wallpaper_path() -> Option<PathBuf> {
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
    let output = cache_dir.join(format!("{stem}-blur-v2.png"));
    if output.is_file() {
        return Some(output);
    }

    let generated = Command::new("magick")
        .arg(source)
        .args(["-resize", "1080x", "-blur", "0x24"])
        .arg(&output)
        .status()
        .map(|status| status.success())
        .unwrap_or(false);

    if generated && output.is_file() {
        Some(output)
    } else {
        Some(source.to_path_buf())
    }
}
