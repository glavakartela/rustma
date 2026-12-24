// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

mod kdeconnect;

use kdeconnect::{
    accept_pairing, format_battery_status, format_connection_state, format_device_type,
    mount_sftp, refresh_devices, request_pairing, ring_device, send_clipboard, send_mpris_action,
    send_ping, share_url, start_kdeconnect_daemon, unpair_device, DeviceInfo, DeviceSource,
    DiscoverySnapshot,
};
use rustma_extra_common::icons::load_icon;
use rustma_extra_common::snapshot;
use rustma_extra_common::theme;
use rustma_extra_common::util::apply_virtual_key;
use slint::{ComponentHandle, Image, ModelRc, SharedString, Timer, TimerMode, VecModel};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

slint::include_modules!();

struct AppState {
    daemon_running: bool,
    devices: Vec<DeviceInfo>,
    selected_id: String,
    refresh_in_flight: Arc<AtomicBool>,
}

fn load_first_icon(names: &[&str], size: u32) -> Image {
    for name in names {
        let img = load_icon(name, size);
        if img.size().width > 0 {
            return img;
        }
    }
    Image::default()
}

fn icon_for_device_type(ui: &Main, dev_type: &str) -> Image {
    match dev_type.trim().to_ascii_lowercase().as_str() {
        "phone" | "smartphone" => ui.get_ic_phone(),
        "tablet" => ui.get_ic_tablet(),
        "laptop" => ui.get_ic_laptop(),
        _ => ui.get_ic_desktop(),
    }
}

fn sync_selected_device(ui: &Main, state: &mut AppState) {
    if state.devices.is_empty() {
        state.selected_id.clear();
        ui.set_has_selection(false);
        ui.set_sel_id(SharedString::default());
        ui.set_sel_name(SharedString::default());
        ui.set_sel_type(SharedString::default());
        ui.set_sel_status(SharedString::default());
        ui.set_sel_reachable(false);
        ui.set_sel_paired(false);
        ui.set_sel_pair_requested(false);
        ui.set_sel_pair_requested_by_peer(false);
        ui.set_sel_is_lan_only(false);
        ui.set_sel_battery(-1);
        ui.set_sel_battery_charging(false);
        ui.set_sel_battery_text(SharedString::from("No battery data"));
        ui.set_sel_mpris_player(SharedString::default());
        ui.set_sel_mpris_now_playing(SharedString::default());
        ui.set_sel_mpris_playing(false);
        ui.set_sel_sftp_text(SharedString::default());
        ui.set_mobile_show_detail(false);
        return;
    }

    let idx = state
        .devices
        .iter()
        .position(|d| d.id == state.selected_id)
        .unwrap_or(0);
    let dev = state.devices[idx].clone();
    state.selected_id = dev.id.clone();

    ui.set_has_selection(true);
    ui.set_sel_id(SharedString::from(&dev.id));
    ui.set_sel_name(SharedString::from(&dev.name));
    ui.set_sel_type(SharedString::from(format_device_type(&dev.device_type)));
    ui.set_sel_icon(icon_for_device_type(ui, &dev.device_type));
    ui.set_sel_status(SharedString::from(format_connection_state(&dev)));
    ui.set_sel_reachable(dev.is_reachable);
    ui.set_sel_paired(dev.is_paired);
    ui.set_sel_pair_requested(dev.is_pair_requested);
    ui.set_sel_pair_requested_by_peer(dev.is_pair_requested_by_peer);
    ui.set_sel_is_lan_only(dev.source == DeviceSource::LanUdp);
    ui.set_sel_battery(dev.battery_charge);
    ui.set_sel_battery_charging(dev.battery_charging);
    ui.set_sel_battery_text(SharedString::from(format_battery_status(
        dev.battery_charge,
        dev.battery_charging,
    )));
    ui.set_sel_mpris_player(SharedString::from(if dev.mpris_player.is_empty() {
        "Remote Media Player"
    } else {
        dev.mpris_player.as_str()
    }));
    ui.set_sel_mpris_now_playing(SharedString::from(if dev.mpris_now_playing.is_empty() {
        "No active media playback reported"
    } else {
        dev.mpris_now_playing.as_str()
    }));
    ui.set_sel_mpris_playing(dev.mpris_playing);
    ui.set_sel_sftp_text(SharedString::from(if dev.sftp_mounted && !dev.sftp_mount_point.is_empty() {
        format!("Mounted: {}", dev.sftp_mount_point)
    } else if dev.sftp_mounted {
        "Mounted".to_string()
    } else {
        String::new()
    }));
}

fn sync_device_model(ui: &Main, state: &AppState) {
    let rows: Vec<DeviceRow> = state
        .devices
        .iter()
        .map(|d| DeviceRow {
            id: SharedString::from(&d.id),
            name: SharedString::from(&d.name),
            device_type: SharedString::from(format_device_type(&d.device_type)),
            status_text: SharedString::from(format_connection_state(d)),
            battery_text: SharedString::from(if (0..=100).contains(&d.battery_charge) {
                format_battery_status(d.battery_charge, d.battery_charging)
            } else {
                String::new()
            }),
            has_battery: (0..=100).contains(&d.battery_charge),
            battery_charge: d.battery_charge,
            is_reachable: d.is_reachable,
            is_paired: d.is_paired,
            is_pair_requested: d.is_pair_requested || d.is_pair_requested_by_peer,
            is_lan_only: d.source == DeviceSource::LanUdp,
            selected: d.id == state.selected_id,
            icon: icon_for_device_type(ui, &d.device_type),
        })
        .collect();
    ui.set_devices(ModelRc::new(VecModel::from(rows)));
}

fn apply_snapshot(ui: &Main, state: &mut AppState, snap: DiscoverySnapshot) {
    state.daemon_running = snap.daemon_running;
    state.devices = snap.devices;
    ui.set_daemon_running(snap.daemon_running);
    ui.set_local_host_name(SharedString::from(&snap.local_name));
    ui.set_header_subtitle(SharedString::from(&snap.status_detail));
    sync_selected_device(ui, state);
    sync_device_model(ui, state);
}

fn spawn_async_refresh(
    weak: slint::Weak<Main>,
    state: Arc<Mutex<AppState>>,
    trigger_probe: bool,
    udp_timeout: Duration,
) {
    let in_flight = state.lock().unwrap().refresh_in_flight.clone();
    if in_flight
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }
    if let Some(ui) = weak.upgrade() {
        ui.set_refreshing(true);
    }

    std::thread::spawn(move || {
        let snap = refresh_devices(trigger_probe, udp_timeout);
        let _ = slint::invoke_from_event_loop(move || {
            in_flight.store(false, Ordering::SeqCst);
            if let Some(ui) = weak.upgrade() {
                ui.set_refreshing(false);
                if let Ok(mut st) = state.lock() {
                    apply_snapshot(&ui, &mut st, snap);
                }
            }
        });
    });
}

fn show_banner(ui: &Main, msg_type: i32, text: impl Into<String>) {
    ui.set_banner_type(msg_type);
    ui.set_banner_message(SharedString::from(text.into()));
}

pub fn run_with_args(args: &[String]) -> i32 {
    match run_inner(args) {
        Ok(()) => 0,
        Err(err) => {
            eprintln!("kdeconnect-rs error: {err}");
            1
        }
    }
}

fn run_inner(_args: &[String]) -> Result<(), slint::PlatformError> {
    snapshot::install_headless_if_requested();

    let ui = Main::new()?;
    let _pal = rustma_extra_common::apply_theme_to_slint!(&ui, Theme);

    // Live theme reload timer
    let _theme_timer = {
        let weak = ui.as_weak();
        let last = Cell::new(theme::theme_stamp());
        let timer = Timer::default();
        timer.start(TimerMode::Repeated, Duration::from_secs(2), move || {
            let now = theme::theme_stamp();
            if now != last.get() {
                last.set(now);
                if let Some(win) = weak.upgrade() {
                    let _ = rustma_extra_common::apply_theme_to_slint!(&win, Theme);
                }
            }
        });
        timer
    };

    // Load Breeze icons
    ui.set_ic_app(load_first_icon(&["kdeconnect", "smartphone", "network-wireless"], 24));
    ui.set_ic_refresh(load_first_icon(&["view-refresh", "view-refresh-symbolic"], 20));
    ui.set_ic_back(load_first_icon(&["go-previous", "go-previous-symbolic"], 20));
    ui.set_ic_phone(load_first_icon(&["smartphone", "phone", "kdeconnect"], 24));
    ui.set_ic_tablet(load_first_icon(&["tablet", "smartphone", "computer"], 24));
    ui.set_ic_laptop(load_first_icon(&["computer-laptop", "computer"], 24));
    ui.set_ic_desktop(load_first_icon(&["computer", "network-workgroup"], 24));
    ui.set_ic_battery(load_first_icon(&["battery", "battery-good", "battery-full"], 18));
    ui.set_ic_ping(load_first_icon(&["notifications", "dialog-information", "network-wireless"], 18));
    ui.set_ic_ring(load_first_icon(&["audio-volume-high", "notifications", "phone"], 18));
    ui.set_ic_clipboard(load_first_icon(&["edit-paste", "edit-paste-symbolic"], 18));
    ui.set_ic_share(load_first_icon(&["document-share", "document-share-symbolic"], 18));
    ui.set_ic_sftp(load_first_icon(&["folder-remote", "folder-network", "folder"], 18));
    ui.set_ic_prev(load_first_icon(&["media-skip-backward", "media-skip-backward-symbolic"], 18));
    ui.set_ic_play(load_first_icon(&["media-playback-start", "media-playback-start-symbolic"], 18));
    ui.set_ic_pause(load_first_icon(&["media-playback-pause", "media-playback-pause-symbolic"], 18));
    ui.set_ic_next(load_first_icon(&["media-skip-forward", "media-skip-forward-symbolic"], 18));
    ui.set_ic_stop(load_first_icon(&["media-playback-stop", "media-playback-stop-symbolic"], 18));
    ui.set_ic_warning(load_first_icon(&["dialog-warning", "dialog-information"], 18));
    ui.set_ic_pair(load_first_icon(&["network-connect", "link", "object-locked"], 18));
    ui.set_ic_unpair(load_first_icon(&["network-disconnect", "edit-delete-remove", "window-close"], 18));

    let state = Arc::new(Mutex::new(AppState {
        daemon_running: false,
        devices: Vec::new(),
        selected_id: String::new(),
        refresh_in_flight: Arc::new(AtomicBool::new(false)),
    }));

    // Initial synchronous D-Bus poll (no blocking UDP wait on startup for instant first frame)
    let initial = refresh_devices(false, Duration::from_millis(0));
    let need_udp_scan = !initial.daemon_running;
    apply_snapshot(&ui, &mut state.lock().unwrap(), initial);

    if need_udp_scan {
        spawn_async_refresh(
            ui.as_weak(),
            state.clone(),
            false,
            Duration::from_millis(350),
        );
    }

    // Periodic 6s refresh timer
    let _poll_timer = {
        let weak = ui.as_weak();
        let st = state.clone();
        let timer = Timer::default();
        timer.start(TimerMode::Repeated, Duration::from_secs(6), move || {
            spawn_async_refresh(weak.clone(), st.clone(), false, Duration::from_millis(250));
        });
        timer
    };

    // Manual Refresh
    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_refresh_devices(move || {
            spawn_async_refresh(weak.clone(), st.clone(), true, Duration::from_millis(450));
        });
    }

    // Start kdeconnectd
    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_start_daemon(move || {
            let Some(u) = weak.upgrade() else { return };
            match start_kdeconnect_daemon() {
                Ok(msg) => {
                    show_banner(&u, 0, msg);
                    let w = weak.clone();
                    let s = st.clone();
                    Timer::single_shot(Duration::from_millis(1200), move || {
                        spawn_async_refresh(w, s, true, Duration::from_millis(300));
                    });
                }
                Err(err) => show_banner(&u, 2, err),
            }
        });
    }

    // Select device
    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_select_device(move |id| {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.lock().unwrap();
            s.selected_id = id.to_string();
            sync_selected_device(&u, &mut s);
            sync_device_model(&u, &s);
            u.set_mobile_show_detail(true);
        });
    }

    // Pair / Accept Pairing
    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_pair_device(move || {
            let Some(u) = weak.upgrade() else { return };
            let (id, by_peer, lan_only) = {
                let s = st.lock().unwrap();
                let found = s.devices.iter().find(|d| d.id == s.selected_id);
                match found {
                    Some(d) => (
                        d.id.clone(),
                        d.is_pair_requested_by_peer,
                        d.source == DeviceSource::LanUdp,
                    ),
                    None => return,
                }
            };
            if lan_only {
                show_banner(&u, 1, "Start kdeconnectd to pair with LAN-discovered devices.");
                return;
            }
            let res = if by_peer {
                accept_pairing(&id)
            } else {
                request_pairing(&id)
            };
            match res {
                Ok(msg) => {
                    show_banner(&u, 0, msg);
                    spawn_async_refresh(weak.clone(), st.clone(), false, Duration::from_millis(200));
                }
                Err(err) => show_banner(&u, 2, err),
            }
        });
    }

    // Unpair
    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_unpair_device(move || {
            let Some(u) = weak.upgrade() else { return };
            let id = st.lock().unwrap().selected_id.clone();
            if id.is_empty() {
                return;
            }
            match unpair_device(&id) {
                Ok(msg) => {
                    show_banner(&u, 0, msg);
                    spawn_async_refresh(weak.clone(), st.clone(), false, Duration::from_millis(200));
                }
                Err(err) => show_banner(&u, 2, err),
            }
        });
    }

    // Ping
    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_ping_device(move || {
            let Some(u) = weak.upgrade() else { return };
            let id = st.lock().unwrap().selected_id.clone();
            if id.is_empty() {
                return;
            }
            match send_ping(&id) {
                Ok(msg) => show_banner(&u, 0, msg),
                Err(err) => show_banner(&u, 2, err),
            }
        });
    }

    // Ring Phone
    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_ring_device(move || {
            let Some(u) = weak.upgrade() else { return };
            let id = st.lock().unwrap().selected_id.clone();
            if id.is_empty() {
                return;
            }
            match ring_device(&id) {
                Ok(msg) => show_banner(&u, 0, msg),
                Err(err) => show_banner(&u, 2, err),
            }
        });
    }

    // Send Clipboard
    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_send_clipboard(move || {
            let Some(u) = weak.upgrade() else { return };
            let id = st.lock().unwrap().selected_id.clone();
            if id.is_empty() {
                return;
            }
            match send_clipboard(&id) {
                Ok(msg) => show_banner(&u, 0, msg),
                Err(err) => show_banner(&u, 2, err),
            }
        });
    }

    // Share URL / File path
    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_share_target(move |target| {
            let Some(u) = weak.upgrade() else { return };
            let id = st.lock().unwrap().selected_id.clone();
            if id.is_empty() {
                return;
            }
            match share_url(&id, target.as_str()) {
                Ok(msg) => {
                    u.set_share_input(SharedString::default());
                    u.set_keyboard_open(false);
                    show_banner(&u, 0, msg);
                }
                Err(err) => show_banner(&u, 2, err),
            }
        });
    }

    // MPRIS Media Remote
    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_media_action(move |action| {
            let Some(u) = weak.upgrade() else { return };
            let id = st.lock().unwrap().selected_id.clone();
            if id.is_empty() {
                return;
            }
            match send_mpris_action(&id, action.as_str()) {
                Ok(msg) => {
                    show_banner(&u, 0, msg);
                    spawn_async_refresh(weak.clone(), st.clone(), false, Duration::from_millis(150));
                }
                Err(err) => show_banner(&u, 2, err),
            }
        });
    }

    // Mount SFTP
    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_mount_sftp(move || {
            let Some(u) = weak.upgrade() else { return };
            let id = st.lock().unwrap().selected_id.clone();
            if id.is_empty() {
                return;
            }
            match mount_sftp(&id) {
                Ok(msg) => {
                    show_banner(&u, 0, msg);
                    spawn_async_refresh(weak.clone(), st.clone(), false, Duration::from_millis(150));
                }
                Err(err) => show_banner(&u, 2, err),
            }
        });
    }

    // Dismiss banner
    {
        let weak = ui.as_weak();
        ui.on_dismiss_banner(move || {
            if let Some(u) = weak.upgrade() {
                u.set_banner_message(SharedString::default());
            }
        });
    }

    // Virtual keyboard input for Share field
    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_kb_key_pressed(move |key| {
            let Some(u) = weak.upgrade() else { return };
            let mut val = u.get_share_input().to_string();
            let enter = apply_virtual_key(&mut val, key.as_str(), false);
            u.set_share_input(SharedString::from(&val));
            if enter {
                u.set_keyboard_open(false);
                let id = st.lock().unwrap().selected_id.clone();
                if !id.is_empty() && !val.trim().is_empty() {
                    match share_url(&id, &val) {
                        Ok(msg) => {
                            u.set_share_input(SharedString::default());
                            show_banner(&u, 0, msg);
                        }
                        Err(err) => show_banner(&u, 2, err),
                    }
                }
            }
        });
    }

    snapshot::arm(&ui, "kdeconnect");
    ui.run()
}
