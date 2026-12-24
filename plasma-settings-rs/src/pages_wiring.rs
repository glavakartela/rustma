// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Wires every native KCM page's UI properties and callbacks to `crate::backends`.

use crate::backends::{audio, bluetooth, display, input_notif, network, power, system_extra};
use crate::{native, svgicon, sysinfo, theme, themes};
use crate::{
    ApnRow, AudioSinkRow, AutostartRow, BtDevRow, IconThemeRow, KbLayoutRow, KdeSchemeItem,
    LanguageRow, Main, NativeSettings, Settings, Theme, ThemeCardItem, WarmAppRow, WifiNetRow,
    WiredDevRow,
};
use slint::{Color, ComponentHandle, Image, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

/// Maps any KCM module ID to its native detail page kind (or `None` if unknown).
pub fn module_id_to_detail(id: &str) -> Option<i32> {
    Some(match id {
        "native:shell" => 1,
        "native:themes" | "kcm_colors" | "kcm_desktoptheme" | "kcm_lookandfeel" => 4,
        "native:system" | "kcm_about-distro" | "kcm_mobile_info" | "kcm_disks" => 5,
        "kcm_mobile_wifi" | "kcm_networkmanagement" => 10,
        "kcm_mobile_hotspot" => 11,
        "kcm_mobile_wired" => 12,
        "kcm_cellular_network" => 13,
        "kcm_bluetooth" => 14,
        "kcm_pulseaudio" => 15,
        "kcm_kscreen" => 16,
        "kcm_nightlight" | "kcm_nighttime" => 17,
        "kcm_mobile_power" | "kcm_powerdevilprofilesconfig" | "kcm_energyinfo" => 18,
        "kcm_plasmakeyboard" | "kcm_virtualkeyboard" | "kcm_touchscreen" | "kcm_tablet" => 19,
        "kcm_notifications" => 20,
        "kcm_screenlocker" => 21,
        "kcm_regionandlang" | "kcm_clock" | "kcm_plasmasearch" => 22,
        "kcm_icons" => 23,
        "kcm_fonts" => 24,
        "kcm_animations" => 25,
        "kcm_componentchooser" => 26,
        "kcm_users" => 27,
        "kcm_autostart" => 28,
        "kcm_feedback" | "kcm_kaccounts" => 29,
        "kcm_mobile_homescreen" | "native:homescreen" => 30,
        "native:zygote" | "kcm_zygote" => 31,
        _ => return None,
    })
}

pub type ThemeSwitchedCallback = Rc<dyn Fn(&Main, bool)>;

/// Shared cache for pages that need list lookups (timezones, default apps, display output name).
#[derive(Default)]
struct PageCache {
    display_output: String,
    all_timezones: Vec<String>,
    all_languages: Vec<system_extra::LanguageItem>,
    browsers: Vec<String>,
    terminals: Vec<String>,
    file_managers: Vec<String>,
    on_theme_switched: Option<ThemeSwitchedCallback>,
}

fn notify_theme_switched(window: &Main, is_light: bool) {
    let cb = CACHE.with(|c| c.borrow().on_theme_switched.clone());
    if let Some(cb) = cb {
        cb(window, is_light);
    }
}

fn apply_wifi_state(window: &Main, st: network::WifiState, status_override: Option<String>) {
    let ns = window.global::<NativeSettings>();
    ns.set_wifi_enabled(st.enabled);
    ns.set_wifi_scanning(false);
    ns.set_wifi_status(status_override.unwrap_or(st.status).into());
    let rows: Vec<WifiNetRow> = st
        .networks
        .into_iter()
        .map(|n| WifiNetRow {
            ssid: n.ssid.into(),
            signal: n.signal,
            secured: n.secured,
            security: n.security_label.into(),
            connected: n.connected,
            saved: n.saved,
        })
        .collect();
    ns.set_wifi_networks(ModelRc::from(Rc::new(VecModel::from(rows))));
}

fn apply_wired_state(window: &Main, devs: Vec<network::WiredDevice>, status: String) {
    let ns = window.global::<NativeSettings>();
    ns.set_wired_status(status.into());
    let rows: Vec<WiredDevRow> = devs
        .into_iter()
        .map(|d| WiredDevRow {
            device: d.device.into(),
            state: d.state.into(),
            connection: d.connection.into(),
            ip: d.ip_address.into(),
            connected: d.connected,
        })
        .collect();
    ns.set_wired_devices(ModelRc::from(Rc::new(VecModel::from(rows))));
}

fn apply_cellular_state(window: &Main, st: network::CellularState, status_override: Option<String>) {
    let ns = window.global::<NativeSettings>();
    ns.set_cell_modem(st.modem_status.into());
    ns.set_cell_carrier(st.carrier.into());
    ns.set_cell_sim(st.sim_status.into());
    ns.set_cell_data_enabled(st.mobile_data_enabled);
    ns.set_cell_status(status_override.unwrap_or(st.status).into());
    let rows: Vec<ApnRow> = st
        .apns
        .into_iter()
        .map(|a| ApnRow {
            name: a.name.into(),
            apn: a.apn.into(),
            active: a.active,
        })
        .collect();
    ns.set_cell_apns(ModelRc::from(Rc::new(VecModel::from(rows))));
}

fn apply_bt_state(window: &Main, st: bluetooth::BluetoothState, status_override: Option<String>) {
    let ns = window.global::<NativeSettings>();
    ns.set_bt_powered(st.powered);
    ns.set_bt_discoverable(st.discoverable);
    ns.set_bt_scanning(false);
    ns.set_bt_status(status_override.unwrap_or(st.status).into());
    let rows: Vec<BtDevRow> = st
        .devices
        .into_iter()
        .map(|d| BtDevRow {
            mac: d.mac.into(),
            name: d.name.into(),
            paired: d.paired,
            connected: d.connected,
        })
        .collect();
    ns.set_bt_devices(ModelRc::from(Rc::new(VecModel::from(rows))));
}

fn apply_audio_state(window: &Main, st: audio::AudioState, status_override: Option<String>) {
    let ns = window.global::<NativeSettings>();
    ns.set_audio_out_vol(st.out_volume);
    ns.set_audio_out_mute(st.out_muted);
    ns.set_audio_in_vol(st.in_volume);
    ns.set_audio_in_mute(st.in_muted);
    ns.set_audio_status(status_override.unwrap_or(st.status).into());
    let sink_rows: Vec<AudioSinkRow> = st
        .sinks
        .into_iter()
        .map(|s| AudioSinkRow {
            id: s.id.into(),
            name: s.name.into(),
            is_default: s.is_default,
        })
        .collect();
    ns.set_audio_sinks(ModelRc::from(Rc::new(VecModel::from(sink_rows))));
    let source_rows: Vec<AudioSinkRow> = st
        .sources
        .into_iter()
        .map(|s| AudioSinkRow {
            id: s.id.into(),
            name: s.name.into(),
            is_default: s.is_default,
        })
        .collect();
    ns.set_audio_sources(ModelRc::from(Rc::new(VecModel::from(source_rows))));
}

fn apply_keyboard_state(
    window: &Main,
    st: input_notif::KeyboardInputState,
    status_override: Option<String>,
) {
    let ns = window.global::<NativeSettings>();
    ns.set_kb_enabled(st.enabled);
    ns.set_kb_lang_idx(st.language_index);
    ns.set_vkb_language(st.language_index);
    ns.set_kb_default_layout(st.default_layout.into());
    ns.set_kb_height_idx(st.height_index);
    ns.set_kb_number_hints(st.show_number_hints);
    ns.set_kb_magnifier(st.key_magnifier);
    ns.set_kb_autocap(st.auto_capitalize);
    ns.set_kb_haptics(st.haptics);
    ns.set_kb_sound(st.sound_enabled);
    ns.set_kb_nav_idx(st.nav_mode_index);
    if let Some(msg) = status_override {
        ns.set_kb_status(msg.into());
    }

    let all_rows: Vec<KbLayoutRow> = st
        .layouts
        .iter()
        .map(|l| KbLayoutRow {
            code: l.code.clone().into(),
            name: l.name.clone().into(),
            native_name: l.variant.clone().into(),
            enabled: l.enabled,
            is_default: l.is_default,
            can_disable: l.can_disable,
        })
        .collect();
    let enabled_rows: Vec<KbLayoutRow> = all_rows
        .iter()
        .filter(|r| r.enabled)
        .cloned()
        .collect();
    let enabled_lang_indices: Vec<i32> = st
        .layouts
        .iter()
        .enumerate()
        .filter(|(_, l)| l.enabled)
        .map(|(i, _)| i as i32)
        .collect();
    ns.set_kb_layouts(ModelRc::from(Rc::new(VecModel::from(all_rows))));
    ns.set_kb_enabled_layouts(ModelRc::from(Rc::new(VecModel::from(enabled_rows))));
    ns.set_vkb_enabled_languages(ModelRc::from(Rc::new(VecModel::from(enabled_lang_indices))));
}

fn apply_lang_filter(
    window: &Main,
    all: &[system_extra::LanguageItem],
    current_locale: &str,
    query: &str,
) {
    let q = query.trim().to_lowercase();
    let cur_norm = current_locale.trim().to_ascii_lowercase();
    let filtered: Vec<LanguageRow> = all
        .iter()
        .filter(|l| {
            q.is_empty()
                || l.native_name.to_lowercase().contains(&q)
                || l.english_name.to_lowercase().contains(&q)
                || l.code.to_lowercase().contains(&q)
        })
        .take(60)
        .map(|l| {
            let active = l.code.to_ascii_lowercase() == cur_norm;
            let sub = if l.english_name == l.code {
                l.code.clone()
            } else {
                format!("{} · {}", l.english_name, l.code)
            };
            LanguageRow {
                code: l.code.clone().into(),
                label: l.native_name.clone().into(),
                sublabel: sub.into(),
                active,
            }
        })
        .collect();
    window
        .global::<NativeSettings>()
        .set_lang_list(ModelRc::from(Rc::new(VecModel::from(filtered))));
}

fn apply_tz_filter(window: &Main, all: &[String], query: &str) {
    let q = query.trim().to_lowercase();
    let filtered: Vec<SharedString> = all
        .iter()
        .filter(|tz| q.is_empty() || tz.to_lowercase().contains(&q))
        .take(40)
        .map(|s| SharedString::from(s.as_str()))
        .collect();
    window
        .global::<NativeSettings>()
        .set_tz_list(ModelRc::from(Rc::new(VecModel::from(filtered))));
}

fn apply_icons_list(window: &Main, status: &str) {
    let (items, _) = system_extra::list_icon_themes();
    let rows: Vec<IconThemeRow> = items
        .into_iter()
        .map(|it| IconThemeRow {
            id: it.id.into(),
            name: it.name.into(),
            comment: it.comment.into(),
            current: it.current,
        })
        .collect();
    let ns = window.global::<NativeSettings>();
    ns.set_icon_themes(ModelRc::from(Rc::new(VecModel::from(rows))));
    if !status.is_empty() {
        ns.set_icon_status(status.into());
    }
}

fn apply_autostart_list(window: &Main, status: &str) {
    let items = system_extra::list_autostart_apps();
    let rows: Vec<AutostartRow> = items
        .into_iter()
        .map(|a| AutostartRow {
            filename: a.filename.into(),
            name: a.name.into(),
            comment: a.comment.into(),
            enabled: a.enabled,
            is_user: a.is_user_entry,
        })
        .collect();
    let ns = window.global::<NativeSettings>();
    ns.set_autostart_apps(ModelRc::from(Rc::new(VecModel::from(rows))));
    if !status.is_empty() {
        ns.set_autostart_status(status.into());
    }
}

fn edit_string_by_vkb(cur: &str, key: &str) -> String {
    let mut s = cur.to_string();
    match key {
        "backspace" => {
            s.pop();
        }
        "space" => {
            s.push(' ');
        }
        "enter" | "lang" => {}
        other => {
            s.push_str(other);
        }
    }
    s
}

fn rgb_to_color((r, g, b): (u8, u8, u8)) -> Color {
    Color::from_rgb_u8(r, g, b)
}

pub fn reload_themes_page(window: &Main, status: &str) {
    let active_id = themes::active_theme_id();
    let theme_rows: Vec<ThemeCardItem> = themes::list_themes()
        .into_iter()
        .map(|t| {
            let sw = t.swatches();
            ThemeCardItem {
                current: t.id == active_id,
                id: t.id.into(),
                name: t.name.into(),
                author: t.author.into(),
                is_light: t.is_light,
                builtin: t.builtin,
                sw_bg: rgb_to_color(sw[0]),
                sw_card: rgb_to_color(sw[1]),
                sw_accent: rgb_to_color(sw[2]),
                sw_text: rgb_to_color(sw[3]),
            }
        })
        .collect();

    let kde_rows: Vec<KdeSchemeItem> = themes::list_discovered_kde_schemes()
        .into_iter()
        .map(|k| KdeSchemeItem {
            id: k.id.into(),
            name: k.name.into(),
            path: k.path.to_string_lossy().into_owned().into(),
            is_light: k.is_light,
            sw_bg: rgb_to_color(k.swatches[0]),
            sw_card: rgb_to_color(k.swatches[1]),
            sw_accent: rgb_to_color(k.swatches[2]),
            sw_text: rgb_to_color(k.swatches[3]),
        })
        .collect();

    let ns = window.global::<NativeSettings>();
    ns.set_themes(ModelRc::from(Rc::new(VecModel::from(theme_rows))));
    ns.set_kde_schemes(ModelRc::from(Rc::new(VecModel::from(kde_rows))));
    ns.set_theme_auto_apply(themes::auto_apply_imported());
    ns.set_theme_status(status.into());
}

pub fn load_about_system_page(window: &Main) {
    let info = sysinfo::SystemInfo::collect();
    let is_light = window.global::<Theme>().get_is_light();
    let ns = window.global::<NativeSettings>();

    if let Some(logo_path) = info.logo_path_for(is_light) {
        let img = svgicon::png_for(logo_path, 128)
            .and_then(|png| Image::load_from_path(&png).ok())
            .or_else(|| Image::load_from_path(logo_path).ok());
        if let Some(img) = img {
            ns.set_sys_distro_logo(img);
            ns.set_sys_has_distro_logo(true);
        }
    } else {
        ns.set_sys_has_distro_logo(false);
    }

    let bits = if std::mem::size_of::<usize>() == 8 { "64-bit" } else { "32-bit" };
    ns.set_sys_os_name(info.os_name.clone().into());
    ns.set_sys_os_version(info.os_version.clone().into());
    ns.set_sys_os_url(info.os_url.clone().into());
    ns.set_sys_desktop(info.desktop_env.clone().into());
    ns.set_sys_window_system(info.window_system.clone().into());
    ns.set_sys_kernel(format!("{} ({bits})", info.kernel_release).into());
    ns.set_sys_arch(info.kernel_arch.clone().into());
    ns.set_sys_cpu_model(info.cpu_model.clone().into());
    ns.set_sys_cpu_cores(info.cpu_cores_summary.clone().into());
    ns.set_sys_memory(info.memory_summary.clone().into());
    ns.set_sys_memory_detail(info.memory_detail.clone().into());
    ns.set_sys_memory_ratio(info.memory_used_ratio);
    ns.set_sys_gpu(info.gpu_summary().into());
    ns.set_sys_storage_label(
        if info.root_storage.label.is_empty() {
            "Internal Storage".into()
        } else {
            info.root_storage.label.clone().into()
        },
    );
    ns.set_sys_storage(info.root_storage.summary.clone().into());
    ns.set_sys_storage_detail(info.root_storage.detail.clone().into());
    ns.set_sys_storage_ratio(info.root_storage.used_ratio);

    if let Some(home) = &info.home_storage {
        ns.set_sys_has_home_storage(true);
        ns.set_sys_home_storage_label(
            if home.label.is_empty() {
                "Home Storage".into()
            } else {
                home.label.clone().into()
            },
        );
        ns.set_sys_home_storage(home.summary.clone().into());
        ns.set_sys_home_storage_detail(home.detail.clone().into());
        ns.set_sys_home_storage_ratio(home.used_ratio);
    } else {
        ns.set_sys_has_home_storage(false);
    }

    ns.set_sys_cameras(info.cameras_summary().into());
    ns.set_sys_display(info.display_summary.clone().into());
    ns.set_sys_hostname(info.hostname.clone().into());
    ns.set_sys_uptime(info.uptime.clone().into());
}

fn apply_folio_grid(window: &Main, st: system_extra::FolioGridState) {
    let ns = window.global::<NativeSettings>();
    ns.set_folio_cols(st.columns);
    ns.set_folio_rows(st.rows);
    ns.set_folio_preset_idx(st.preset_index);
    ns.set_folio_status(st.status.into());
    ns.set_folio_homescreen_idx(native::HOMESCREEN.current() as i32);
}

/// Loads/refreshes live data whenever detail page `kind` is opened.
pub fn load_detail_page(window: &Main, kind: i32) {
    let ns = window.global::<NativeSettings>();
    ns.set_vkb_open(false);

    match kind {
        4 => {
            reload_themes_page(window, "");
        }
        5 => {
            ns.set_sys_copy_status("".into());
            load_about_system_page(window);
        }
        10 => {
            // Wi-Fi
            ns.set_wifi_connect_ssid("".into());
            ns.set_wifi_connect_password("".into());
            let st = network::wifi_state();
            apply_wifi_state(window, st, None);
        }
        11 => {
            // Hotspot
            let st = network::hotspot_state();
            ns.set_hotspot_active(st.active);
            ns.set_hotspot_ssid(st.ssid.into());
            ns.set_hotspot_password(st.password.into());
            ns.set_hotspot_status(st.status.into());
        }
        12 => {
            // Wired
            let (devs, status) = network::wired_devices();
            apply_wired_state(window, devs, status);
        }
        13 => {
            // Cellular
            let st = network::cellular_state();
            apply_cellular_state(window, st, None);
        }
        14 => {
            // Bluetooth
            let st = bluetooth::bluetooth_state();
            apply_bt_state(window, st, None);
        }
        15 => {
            // Audio
            let st = audio::audio_state();
            apply_audio_state(window, st, None);
        }
        16 => {
            // Display & Screen
            let st = display::display_state();
            CACHE.with(|c| {
                c.borrow_mut().display_output = st.output_name.clone();
            });
            ns.set_disp_brightness(st.brightness);
            ns.set_disp_output(st.output_name.into());
            ns.set_disp_resolution(st.resolution.into());
            ns.set_disp_scale_idx(st.scale_index);
            ns.set_disp_orient_idx(st.orientation_index);
            ns.set_disp_auto_rotate(st.auto_rotate);
            ns.set_disp_status(st.status.into());
        }
        17 => {
            // Night Color
            let st = display::night_color_state();
            ns.set_night_enabled(st.enabled);
            ns.set_night_temp(st.temperature);
            ns.set_night_mode_idx(st.mode_index);
            ns.set_night_status(st.status.into());
        }
        18 => {
            // Battery & Power
            let st = power::power_state();
            ns.set_pwr_has_battery(st.has_battery);
            ns.set_pwr_percent(st.percentage);
            ns.set_pwr_status(st.status_text.into());
            ns.set_pwr_draw(st.power_draw.into());
            ns.set_pwr_health(st.health_text.into());
            ns.set_pwr_cycles(st.cycles_text.into());
            ns.set_pwr_tech(st.technology.into());
            ns.set_pwr_model(st.model_text.into());
            ns.set_pwr_profile_idx(st.profile_index);
            ns.set_pwr_dim_idx(st.dim_index);
            ns.set_pwr_suspend_idx(st.suspend_index);
            ns.set_pwr_note(st.note.into());
        }
        19 => {
            // Keyboard & Input
            let st = input_notif::keyboard_input_state();
            apply_keyboard_state(window, st, Some(String::new()));
        }
        20 => {
            // Notifications
            let st = input_notif::notifications_state();
            ns.set_notif_dnd(st.dnd);
            ns.set_notif_popups(st.popups);
            ns.set_notif_lockscreen(st.lock_screen);
            ns.set_notif_sounds(st.sounds);
        }
        21 => {
            // Screen Locking
            let st = input_notif::screen_locker_state();
            ns.set_lock_autolock(st.autolock);
            ns.set_lock_timeout_idx(st.timeout_index);
            ns.set_lock_on_resume(st.lock_on_resume);
        }
        22 => {
            // Time, Date & Region
            let st = system_extra::region_time_state();
            ns.set_time_now(st.time_text.into());
            ns.set_date_now(st.date_text.into());
            ns.set_time_24h(st.use_24h);
            ns.set_time_ntp(st.ntp_enabled);
            ns.set_time_zone(st.timezone.into());
            ns.set_time_locale(st.locale.clone().into());
            ns.set_time_status(st.status.into());
            ns.set_lang_filter("".into());
            ns.set_tz_filter("".into());
            apply_lang_filter(window, &st.languages, &st.locale, "");
            apply_tz_filter(window, &st.timezones, "");
            CACHE.with(|c| {
                let mut cache = c.borrow_mut();
                cache.all_timezones = st.timezones;
                cache.all_languages = st.languages;
            });
        }
        23 => {
            // Icons
            ns.set_icon_status("".into());
            apply_icons_list(window, "");
        }
        24 => {
            // Fonts
            let st = system_extra::font_state();
            ns.set_font_family_idx(st.family_index);
            ns.set_font_size_idx(st.size_index);
            ns.set_font_spec(st.current_spec.into());
        }
        25 => {
            // Animations
            let idx = system_extra::animation_speed_index();
            ns.set_anim_speed_idx(idx);
            let label = system_extra::ANIM_LABELS.get(idx as usize).copied().unwrap_or("Normal");
            ns.set_anim_status(format!("Current animation speed: {label}").into());
        }
        26 => {
            // Default Apps
            let st = system_extra::default_apps_state();
            ns.set_app_browsers(ModelRc::from(Rc::new(VecModel::from(
                st.browsers.iter().map(|s| SharedString::from(s.as_str())).collect::<Vec<_>>(),
            ))));
            ns.set_app_browser_idx(st.browser_index);
            ns.set_app_terminals(ModelRc::from(Rc::new(VecModel::from(
                st.terminals.iter().map(|s| SharedString::from(s.as_str())).collect::<Vec<_>>(),
            ))));
            ns.set_app_terminal_idx(st.terminal_index);
            ns.set_app_fms(ModelRc::from(Rc::new(VecModel::from(
                st.file_managers.iter().map(|s| SharedString::from(s.as_str())).collect::<Vec<_>>(),
            ))));
            ns.set_app_fm_idx(st.file_manager_index);
            ns.set_app_status(st.status.into());
            CACHE.with(|c| {
                let mut c = c.borrow_mut();
                c.browsers = st.browsers;
                c.terminals = st.terminals;
                c.file_managers = st.file_managers;
            });
        }
        27 => {
            // Users
            let u = system_extra::current_user_info();
            ns.set_user_initials(u.initials.into());
            ns.set_user_fullname(u.full_name.into());
            ns.set_user_name(u.username.into());
            ns.set_user_uid_gid(u.uid_gid.into());
            ns.set_user_home(u.home_dir.into());
            ns.set_user_shell(u.shell.into());
            ns.set_user_groups(u.groups.into());
            ns.set_user_type(u.account_type.into());
        }
        28 => {
            // Autostart
            ns.set_autostart_status("".into());
            apply_autostart_list(window, "");
        }
        29 => {
            // Feedback & Accounts
            let idx = system_extra::feedback_level_index();
            ns.set_feedback_idx(idx);
            ns.set_feedback_status("".into());
        }
        30 => {
            // Folio Homescreen Grid
            let st = system_extra::folio_grid_state();
            apply_folio_grid(window, st);
        }
        31 => {
            // App Preloader (Zygote)
            load_zygote_page(window, None);
        }
        _ => {}
    }
}

fn load_zygote_page(window: &Main, status_msg: Option<String>) {
    let ns = window.global::<NativeSettings>();
    let enabled = native::preloader_option("ZygoteEnabled", true);
    let usap = native::preloader_option("ZygoteUsap", true);
    let on_press = native::preloader_option("PrewarmOnPress", true);
    let at_boot = native::preloader_option("WarmAtBoot", true);
    let live = native::query_zygote_status();
    let metrics = native::preloader_status_text();
    ns.set_zygote_running(live.running);
    ns.set_zygote_metrics(metrics.clone().into());
    if let Some(msg) = status_msg {
        ns.set_zygote_status(msg.into());
    } else {
        ns.set_zygote_status("".into());
    }
    ns.set_zygote_enabled(enabled);
    ns.set_zygote_usap(usap);
    ns.set_zygote_prewarm_press(on_press);
    ns.set_zygote_warm_boot(at_boot);
    let rows: Vec<WarmAppRow> = native::preloader_warm_apps()
        .into_iter()
        .map(|(id, label, on)| WarmAppRow {
            id: id.into(),
            label: label.into(),
            enabled: on,
        })
        .collect();
    ns.set_zygote_warm_apps(ModelRc::from(Rc::new(VecModel::from(rows))));
    let settings = window.global::<Settings>();
    settings.set_zygote(if enabled { 1 } else { 0 });
    settings.set_zygote_status(metrics.into());
}

thread_local! {
    static CACHE: RefCell<PageCache> = RefCell::new(PageCache::default());
}

/// Registers all `NativeSettings` callbacks and returns a background clock timer.
pub fn wire_all(window: &Main, on_theme_switched: ThemeSwitchedCallback) -> slint::Timer {
    CACHE.with(|c| {
        c.borrow_mut().on_theme_switched = Some(on_theme_switched);
    });
    let ns = window.global::<NativeSettings>();

    // Sync initial virtual keyboard state
    let kb_init = input_notif::keyboard_input_state();
    apply_keyboard_state(window, kb_init, None);

    // ---- Virtual Keyboard routing
    {
        let weak = window.as_weak();
        ns.on_vkb_focus(move |target| {
            let Some(w) = weak.upgrade() else { return };
            let ns = w.global::<NativeSettings>();
            if ns.get_kb_enabled() {
                ns.set_vkb_target(target);
                ns.set_vkb_open(true);
            }
        });
    }
    {
        let weak = window.as_weak();
        ns.on_vkb_key(move |key| {
            let Some(w) = weak.upgrade() else { return };
            let ns = w.global::<NativeSettings>();
            let target = ns.get_vkb_target().to_string();
            let k = key.as_str();
            if k == "lang" {
                return;
            }
            match target.as_str() {
                "search" => {
                    if k == "enter" {
                        ns.set_vkb_open(false);
                        return;
                    }
                    let next = edit_string_by_vkb(w.get_search_text().as_str(), k);
                    w.set_search_text(next.clone().into());
                    w.invoke_search_changed(next.into());
                }
                "wifi-pw" => {
                    if k == "enter" {
                        ns.set_vkb_open(false);
                        let ssid = ns.get_wifi_connect_ssid();
                        let pw = ns.get_wifi_connect_password();
                        ns.invoke_wifi_connect(ssid, pw);
                        return;
                    }
                    let next = edit_string_by_vkb(ns.get_wifi_connect_password().as_str(), k);
                    ns.set_wifi_connect_password(next.into());
                }
                "hotspot-ssid" => {
                    if k == "enter" {
                        ns.set_vkb_open(false);
                        return;
                    }
                    let next = edit_string_by_vkb(ns.get_hotspot_ssid().as_str(), k);
                    ns.set_hotspot_ssid(next.into());
                }
                "hotspot-pw" => {
                    if k == "enter" {
                        ns.set_vkb_open(false);
                        ns.invoke_hotspot_save();
                        return;
                    }
                    let next = edit_string_by_vkb(ns.get_hotspot_password().as_str(), k);
                    ns.set_hotspot_password(next.into());
                }
                "apn-name" => {
                    if k == "enter" {
                        ns.set_vkb_open(false);
                        return;
                    }
                    let next = edit_string_by_vkb(ns.get_cell_new_name().as_str(), k);
                    ns.set_cell_new_name(next.into());
                }
                "apn-apn" => {
                    if k == "enter" {
                        ns.set_vkb_open(false);
                        return;
                    }
                    let next = edit_string_by_vkb(ns.get_cell_new_apn().as_str(), k);
                    ns.set_cell_new_apn(next.into());
                }
                "tz-search" => {
                    if k == "enter" {
                        ns.set_vkb_open(false);
                        return;
                    }
                    let next = edit_string_by_vkb(ns.get_tz_filter().as_str(), k);
                    ns.set_tz_filter(next.clone().into());
                    ns.invoke_time_filter_tz(next.into());
                }
                "theme-import-path" => {
                    if k == "enter" {
                        ns.set_vkb_open(false);
                        let p = ns.get_theme_import_path();
                        ns.invoke_theme_import_from_path(p);
                        return;
                    }
                    let next = edit_string_by_vkb(ns.get_theme_import_path().as_str(), k);
                    ns.set_theme_import_path(next.into());
                }
                _ => {}
            }
        });
    }

    // ---- Wi-Fi
    {
        let weak = window.as_weak();
        ns.on_wifi_toggle(move |on| {
            let weak = weak.clone();
            if let Some(w) = weak.upgrade() {
                w.global::<NativeSettings>().set_wifi_status(
                    if on { "Enabling Wi-Fi…" } else { "Disabling Wi-Fi…" }.into(),
                );
            }
            std::thread::spawn(move || {
                let msg = network::wifi_set_enabled(on);
                let st = network::wifi_state();
                let _ = weak.upgrade_in_event_loop(move |w| apply_wifi_state(&w, st, Some(msg)));
            });
        });
    }
    {
        let weak = window.as_weak();
        ns.on_wifi_rescan(move || {
            let weak = weak.clone();
            if let Some(w) = weak.upgrade() {
                let ns = w.global::<NativeSettings>();
                ns.set_wifi_scanning(true);
                ns.set_wifi_status("Scanning nearby Wi-Fi networks…".into());
            }
            std::thread::spawn(move || {
                let msg = network::wifi_rescan();
                let st = network::wifi_state();
                let _ = weak.upgrade_in_event_loop(move |w| apply_wifi_state(&w, st, Some(msg)));
            });
        });
    }
    {
        let weak = window.as_weak();
        ns.on_wifi_connect(move |ssid, pw| {
            let ssid = ssid.to_string();
            let pw = pw.to_string();
            let weak = weak.clone();
            if let Some(w) = weak.upgrade() {
                let ns = w.global::<NativeSettings>();
                ns.set_wifi_connect_ssid("".into());
                ns.set_wifi_connect_password("".into());
                ns.set_wifi_status(format!("Connecting to {ssid}…").into());
            }
            std::thread::spawn(move || {
                let msg = network::wifi_connect(&ssid, &pw);
                let st = network::wifi_state();
                let _ = weak.upgrade_in_event_loop(move |w| apply_wifi_state(&w, st, Some(msg)));
            });
        });
    }
    {
        let weak = window.as_weak();
        ns.on_wifi_disconnect(move |ssid| {
            let ssid = ssid.to_string();
            let weak = weak.clone();
            std::thread::spawn(move || {
                let msg = network::wifi_disconnect(&ssid);
                let st = network::wifi_state();
                let _ = weak.upgrade_in_event_loop(move |w| apply_wifi_state(&w, st, Some(msg)));
            });
        });
    }
    {
        let weak = window.as_weak();
        ns.on_wifi_forget(move |ssid| {
            let ssid = ssid.to_string();
            let weak = weak.clone();
            std::thread::spawn(move || {
                let msg = network::wifi_forget(&ssid);
                let st = network::wifi_state();
                let _ = weak.upgrade_in_event_loop(move |w| apply_wifi_state(&w, st, Some(msg)));
            });
        });
    }

    // ---- Hotspot
    {
        let weak = window.as_weak();
        ns.on_hotspot_toggle(move |on| {
            let Some(w) = weak.upgrade() else { return };
            let ns = w.global::<NativeSettings>();
            let ssid = ns.get_hotspot_ssid().to_string();
            let pw = ns.get_hotspot_password().to_string();
            ns.set_hotspot_status(if on { "Starting hotspot…" } else { "Stopping hotspot…" }.into());
            let weak = weak.clone();
            std::thread::spawn(move || {
                let (msg, effective_pw) = network::hotspot_set_active(on, &ssid, &pw);
                let st = network::hotspot_state();
                let _ = weak.upgrade_in_event_loop(move |w| {
                    let ns = w.global::<NativeSettings>();
                    ns.set_hotspot_active(st.active);
                    ns.set_hotspot_password(effective_pw.into());
                    ns.set_hotspot_status(msg.into());
                });
            });
        });
    }
    {
        let weak = window.as_weak();
        ns.on_hotspot_save(move || {
            let Some(w) = weak.upgrade() else { return };
            let ns = w.global::<NativeSettings>();
            network::hotspot_save_config(ns.get_hotspot_ssid().as_str(), ns.get_hotspot_password().as_str());
            ns.set_hotspot_status("Hotspot configuration saved".into());
        });
    }

    // ---- Wired
    {
        let weak = window.as_weak();
        ns.on_wired_refresh(move || {
            let weak = weak.clone();
            std::thread::spawn(move || {
                let (devs, st) = network::wired_devices();
                let _ = weak.upgrade_in_event_loop(move |w| apply_wired_state(&w, devs, st));
            });
        });
    }
    {
        let weak = window.as_weak();
        ns.on_wired_toggle(move |dev, connect| {
            let dev = dev.to_string();
            let weak = weak.clone();
            std::thread::spawn(move || {
                let msg = network::wired_toggle(&dev, connect);
                let (devs, _) = network::wired_devices();
                let _ = weak.upgrade_in_event_loop(move |w| apply_wired_state(&w, devs, msg));
            });
        });
    }

    // ---- Cellular
    {
        let weak = window.as_weak();
        ns.on_cell_toggle_data(move |on| {
            let weak = weak.clone();
            std::thread::spawn(move || {
                let msg = network::cellular_set_data(on);
                let st = network::cellular_state();
                let _ = weak.upgrade_in_event_loop(move |w| apply_cellular_state(&w, st, Some(msg)));
            });
        });
    }
    {
        let weak = window.as_weak();
        ns.on_cell_add_apn(move |name, apn| {
            let name = name.to_string();
            let apn = apn.to_string();
            let weak = weak.clone();
            std::thread::spawn(move || {
                let msg = network::cellular_add_apn(&name, &apn);
                let st = network::cellular_state();
                let _ = weak.upgrade_in_event_loop(move |w| {
                    let ns = w.global::<NativeSettings>();
                    ns.set_cell_new_name("".into());
                    ns.set_cell_new_apn("".into());
                    apply_cellular_state(&w, st, Some(msg));
                });
            });
        });
    }
    {
        let weak = window.as_weak();
        ns.on_cell_delete_apn(move |name| {
            let name = name.to_string();
            let weak = weak.clone();
            std::thread::spawn(move || {
                let msg = network::cellular_delete_apn(&name);
                let st = network::cellular_state();
                let _ = weak.upgrade_in_event_loop(move |w| apply_cellular_state(&w, st, Some(msg)));
            });
        });
    }
    {
        let weak = window.as_weak();
        ns.on_cell_refresh(move || {
            let weak = weak.clone();
            std::thread::spawn(move || {
                let st = network::cellular_state();
                let _ = weak.upgrade_in_event_loop(move |w| apply_cellular_state(&w, st, None));
            });
        });
    }

    // ---- Bluetooth
    {
        let weak = window.as_weak();
        ns.on_bt_toggle_power(move |on| {
            let weak = weak.clone();
            std::thread::spawn(move || {
                let msg = bluetooth::bluetooth_set_power(on);
                let st = bluetooth::bluetooth_state();
                let _ = weak.upgrade_in_event_loop(move |w| apply_bt_state(&w, st, Some(msg)));
            });
        });
    }
    {
        let weak = window.as_weak();
        ns.on_bt_toggle_discoverable(move |on| {
            let weak = weak.clone();
            std::thread::spawn(move || {
                let msg = bluetooth::bluetooth_set_discoverable(on);
                let st = bluetooth::bluetooth_state();
                let _ = weak.upgrade_in_event_loop(move |w| apply_bt_state(&w, st, Some(msg)));
            });
        });
    }
    {
        let weak = window.as_weak();
        ns.on_bt_scan(move || {
            let weak = weak.clone();
            if let Some(w) = weak.upgrade() {
                let ns = w.global::<NativeSettings>();
                ns.set_bt_scanning(true);
                ns.set_bt_status("Scanning nearby Bluetooth devices…".into());
            }
            std::thread::spawn(move || {
                let msg = bluetooth::bluetooth_scan_short();
                let st = bluetooth::bluetooth_state();
                let _ = weak.upgrade_in_event_loop(move |w| apply_bt_state(&w, st, Some(msg)));
            });
        });
    }
    {
        let weak = window.as_weak();
        ns.on_bt_connect(move |mac| {
            let mac = mac.to_string();
            let weak = weak.clone();
            std::thread::spawn(move || {
                let msg = bluetooth::bluetooth_connect(&mac);
                let st = bluetooth::bluetooth_state();
                let _ = weak.upgrade_in_event_loop(move |w| apply_bt_state(&w, st, Some(msg)));
            });
        });
    }
    {
        let weak = window.as_weak();
        ns.on_bt_disconnect(move |mac| {
            let mac = mac.to_string();
            let weak = weak.clone();
            std::thread::spawn(move || {
                let msg = bluetooth::bluetooth_disconnect(&mac);
                let st = bluetooth::bluetooth_state();
                let _ = weak.upgrade_in_event_loop(move |w| apply_bt_state(&w, st, Some(msg)));
            });
        });
    }
    {
        let weak = window.as_weak();
        ns.on_bt_pair(move |mac| {
            let mac = mac.to_string();
            let weak = weak.clone();
            std::thread::spawn(move || {
                let msg = bluetooth::bluetooth_pair(&mac);
                let st = bluetooth::bluetooth_state();
                let _ = weak.upgrade_in_event_loop(move |w| apply_bt_state(&w, st, Some(msg)));
            });
        });
    }

    // ---- Sound / Audio
    ns.on_audio_set_out_vol(move |v| {
        std::thread::spawn(move || audio::set_output_volume(v));
    });
    ns.on_audio_set_out_mute(move |m| {
        std::thread::spawn(move || audio::set_output_mute(m));
    });
    ns.on_audio_set_in_vol(move |v| {
        std::thread::spawn(move || audio::set_input_volume(v));
    });
    ns.on_audio_set_in_mute(move |m| {
        std::thread::spawn(move || audio::set_input_mute(m));
    });
    {
        let weak = window.as_weak();
        ns.on_audio_set_default_sink(move |id| {
            let id = id.to_string();
            // Optimistically update the active checkmark immediately on the UI thread.
            if let Some(w) = weak.upgrade() {
                let ns = w.global::<NativeSettings>();
                let updated: Vec<AudioSinkRow> = ns
                    .get_audio_sinks()
                    .iter()
                    .map(|mut row| {
                        row.is_default = row.id.as_str() == id;
                        row
                    })
                    .collect();
                ns.set_audio_sinks(ModelRc::from(Rc::new(VecModel::from(updated))));
            }
            let weak = weak.clone();
            std::thread::spawn(move || {
                let msg = audio::set_default_sink(&id);
                std::thread::sleep(std::time::Duration::from_millis(40));
                let st = audio::audio_state();
                let _ = weak.upgrade_in_event_loop(move |w| apply_audio_state(&w, st, Some(msg)));
            });
        });
    }
    {
        let weak = window.as_weak();
        ns.on_audio_set_default_source(move |id| {
            let id = id.to_string();
            // Optimistically update the active checkmark immediately on the UI thread.
            if let Some(w) = weak.upgrade() {
                let ns = w.global::<NativeSettings>();
                let updated: Vec<AudioSinkRow> = ns
                    .get_audio_sources()
                    .iter()
                    .map(|mut row| {
                        row.is_default = row.id.as_str() == id;
                        row
                    })
                    .collect();
                ns.set_audio_sources(ModelRc::from(Rc::new(VecModel::from(updated))));
            }
            let weak = weak.clone();
            std::thread::spawn(move || {
                let msg = audio::set_default_source(&id);
                std::thread::sleep(std::time::Duration::from_millis(40));
                let st = audio::audio_state();
                let _ = weak.upgrade_in_event_loop(move |w| apply_audio_state(&w, st, Some(msg)));
            });
        });
    }
    {
        let weak = window.as_weak();
        ns.on_audio_refresh(move || {
            let weak = weak.clone();
            std::thread::spawn(move || {
                let st = audio::audio_state();
                let _ = weak.upgrade_in_event_loop(move |w| apply_audio_state(&w, st, None));
            });
        });
    }

    // ---- Display & Screen (off-UI-thread with latest-value coalescing for smooth sliding)
    {
        let weak = window.as_weak();
        let queue = std::sync::Arc::new(std::sync::Mutex::new((None::<i32>, false)));
        ns.on_disp_set_brightness(move |v| {
            let should_spawn = {
                let mut guard = queue.lock().unwrap_or_else(|e| e.into_inner());
                guard.0 = Some(v);
                if guard.1 {
                    false
                } else {
                    guard.1 = true;
                    true
                }
            };
            if should_spawn {
                let queue_bg = queue.clone();
                let weak_bg = weak.clone();
                std::thread::spawn(move || loop {
                    let next_val = {
                        let mut guard = queue_bg.lock().unwrap_or_else(|e| e.into_inner());
                        match guard.0.take() {
                            Some(val) => val,
                            None => {
                                guard.1 = false;
                                break;
                            }
                        }
                    };
                    let msg = display::set_brightness(next_val);
                    let _ = weak_bg.upgrade_in_event_loop(move |w| {
                        w.global::<NativeSettings>().set_disp_status(msg.into());
                    });
                });
            }
        });
    }
    {
        let weak = window.as_weak();
        ns.on_disp_set_scale(move |idx| {
            let out = CACHE.with(|c| c.borrow().display_output.clone());
            if let Some(w) = weak.upgrade() {
                w.global::<NativeSettings>()
                    .set_disp_status("Applying display scale…".into());
            }
            let weak_bg = weak.clone();
            std::thread::spawn(move || {
                let msg = display::set_display_scale(&out, idx);
                let _ = weak_bg.upgrade_in_event_loop(move |w| {
                    w.global::<NativeSettings>().set_disp_status(msg.into());
                });
            });
        });
    }
    {
        let weak = window.as_weak();
        ns.on_disp_set_orient(move |idx| {
            let out = CACHE.with(|c| c.borrow().display_output.clone());
            if let Some(w) = weak.upgrade() {
                w.global::<NativeSettings>()
                    .set_disp_status("Applying screen orientation…".into());
            }
            let weak_bg = weak.clone();
            std::thread::spawn(move || {
                let msg = display::set_display_orientation(&out, idx);
                let _ = weak_bg.upgrade_in_event_loop(move |w| {
                    w.global::<NativeSettings>().set_disp_status(msg.into());
                });
            });
        });
    }
    ns.on_disp_set_auto_rotate(display::set_auto_rotate);

    // ---- Night Color
    {
        let weak = window.as_weak();
        ns.on_night_apply(move || {
            let Some(w) = weak.upgrade() else { return };
            let ns = w.global::<NativeSettings>();
            let msg = display::save_night_color(
                ns.get_night_enabled(),
                ns.get_night_temp(),
                ns.get_night_mode_idx(),
            );
            ns.set_night_status(msg.into());
        });
    }

    // ---- Battery & Power
    {
        let weak = window.as_weak();
        ns.on_pwr_set_profile(move |idx| {
            let msg = power::set_power_profile(idx);
            if let Some(w) = weak.upgrade() {
                w.global::<NativeSettings>().set_pwr_note(msg.into());
            }
        });
    }
    ns.on_pwr_set_dim(power::set_dim_timeout);
    ns.on_pwr_set_suspend(power::set_suspend_timeout);
    {
        let weak = window.as_weak();
        ns.on_pwr_refresh(move || {
            if let Some(w) = weak.upgrade() {
                load_detail_page(&w, 18);
            }
        });
    }

    // ---- Virtual Keyboard & Input
    ns.on_kb_set_enabled(input_notif::set_keyboard_enabled);
    {
        let weak = window.as_weak();
        ns.on_kb_set_lang(move |idx| {
            input_notif::set_keyboard_language(idx);
            if let Some(w) = weak.upgrade() {
                let st = input_notif::keyboard_input_state();
                apply_keyboard_state(&w, st, None);
            }
        });
    }
    {
        let weak = window.as_weak();
        ns.on_kb_toggle_layout(move |code, enable| {
            let (st, msg) = input_notif::toggle_keyboard_layout(code.as_str(), enable);
            if let Some(w) = weak.upgrade() {
                apply_keyboard_state(&w, st, Some(msg));
            }
        });
    }
    {
        let weak = window.as_weak();
        ns.on_kb_set_default_layout(move |code| {
            let (st, msg) = input_notif::set_default_keyboard_layout(code.as_str());
            if let Some(w) = weak.upgrade() {
                apply_keyboard_state(&w, st, Some(msg));
            }
        });
    }
    ns.on_kb_set_height(input_notif::set_keyboard_height);
    ns.on_kb_set_number_hints(input_notif::set_keyboard_number_hints);
    ns.on_kb_set_magnifier(input_notif::set_keyboard_magnifier);
    ns.on_kb_set_haptics(input_notif::set_keyboard_haptics);
    ns.on_kb_set_autocap(input_notif::set_keyboard_auto_cap);
    ns.on_kb_set_sound(input_notif::set_keyboard_sound);
    ns.on_kb_set_nav(input_notif::set_nav_mode);

    // ---- Notifications
    ns.on_notif_set_dnd(input_notif::set_notifications_dnd);
    ns.on_notif_set_popups(input_notif::set_notifications_popups);
    ns.on_notif_set_lockscreen(input_notif::set_notifications_lock_screen);
    ns.on_notif_set_sounds(input_notif::set_notifications_sounds);

    // ---- Screen Locking
    ns.on_lock_set_autolock(input_notif::set_screen_locker_autolock);
    ns.on_lock_set_timeout(input_notif::set_screen_locker_timeout);
    ns.on_lock_set_on_resume(input_notif::set_screen_locker_on_resume);

    // ---- Time, Date & Region
    {
        let weak = window.as_weak();
        ns.on_time_set_24h(move |use_24h| {
            system_extra::set_24h_format(use_24h);
            if let Some(w) = weak.upgrade() {
                let st = system_extra::region_time_state();
                let ns = w.global::<NativeSettings>();
                ns.set_time_now(st.time_text.into());
                ns.set_date_now(st.date_text.into());
            }
        });
    }
    {
        let weak = window.as_weak();
        ns.on_time_set_ntp(move |on| {
            let msg = system_extra::set_ntp(on);
            if let Some(w) = weak.upgrade() {
                w.global::<NativeSettings>().set_time_status(msg.into());
            }
        });
    }
    {
        let weak = window.as_weak();
        ns.on_time_filter_lang(move |q| {
            if let Some(w) = weak.upgrade() {
                let cur = w.global::<NativeSettings>().get_time_locale().to_string();
                CACHE.with(|c| {
                    apply_lang_filter(&w, &c.borrow().all_languages, &cur, q.as_str());
                });
            }
        });
    }
    {
        let weak = window.as_weak();
        ns.on_time_set_lang(move |code| {
            let code_s = code.to_string();
            let msg = system_extra::set_system_language(&code_s);
            if let Some(w) = weak.upgrade() {
                let ns = w.global::<NativeSettings>();
                ns.set_time_locale(code_s.clone().into());
                ns.set_time_status(msg.into());
                let q = ns.get_lang_filter().to_string();
                CACHE.with(|c| {
                    apply_lang_filter(&w, &c.borrow().all_languages, &code_s, &q);
                });
            }
        });
    }
    {
        let weak = window.as_weak();
        ns.on_time_filter_tz(move |q| {
            if let Some(w) = weak.upgrade() {
                CACHE.with(|c| {
                    apply_tz_filter(&w, &c.borrow().all_timezones, q.as_str());
                });
            }
        });
    }
    {
        let weak = window.as_weak();
        ns.on_time_set_tz(move |tz| {
            let tz_s = tz.to_string();
            let msg = system_extra::set_timezone(&tz_s);
            if let Some(w) = weak.upgrade() {
                let ns = w.global::<NativeSettings>();
                ns.set_time_zone(tz_s.into());
                ns.set_time_status(msg.into());
            }
        });
    }

    // ---- Icons
    {
        let weak = window.as_weak();
        ns.on_icon_apply(move |id| {
            let msg = system_extra::set_icon_theme(id.as_str());
            if let Some(w) = weak.upgrade() {
                apply_icons_list(&w, &msg);
            }
        });
    }

    // ---- Fonts
    {
        let weak = window.as_weak();
        ns.on_font_apply(move |fi, si| {
            let spec = system_extra::set_font(fi, si);
            if let Some(w) = weak.upgrade() {
                w.global::<NativeSettings>().set_font_spec(spec.into());
                crate::theme::apply(&w);
            }
        });
    }

    // ---- Animations
    {
        let weak = window.as_weak();
        ns.on_anim_set_speed(move |idx| {
            let msg = system_extra::set_animation_speed(idx);
            if let Some(w) = weak.upgrade() {
                w.global::<NativeSettings>().set_anim_status(msg.into());
            }
        });
    }

    // ---- Default Applications
    {
        let weak = window.as_weak();
        ns.on_app_set_browser(move |idx| {
            let target = CACHE.with(|c| c.borrow().browsers.get(idx as usize).cloned());
            if let Some(b) = target {
                let msg = system_extra::set_default_browser(&b);
                if let Some(w) = weak.upgrade() {
                    w.global::<NativeSettings>().set_app_status(msg.into());
                }
            }
        });
    }
    {
        let weak = window.as_weak();
        ns.on_app_set_terminal(move |idx| {
            let target = CACHE.with(|c| c.borrow().terminals.get(idx as usize).cloned());
            if let Some(t) = target {
                let msg = system_extra::set_default_terminal(&t);
                if let Some(w) = weak.upgrade() {
                    w.global::<NativeSettings>().set_app_status(msg.into());
                }
            }
        });
    }
    {
        let weak = window.as_weak();
        ns.on_app_set_fm(move |idx| {
            let target = CACHE.with(|c| c.borrow().file_managers.get(idx as usize).cloned());
            if let Some(f) = target {
                let msg = system_extra::set_default_file_manager(&f);
                if let Some(w) = weak.upgrade() {
                    w.global::<NativeSettings>().set_app_status(msg.into());
                }
            }
        });
    }

    // ---- Autostart
    {
        let weak = window.as_weak();
        ns.on_autostart_toggle(move |fname, enabled| {
            let msg = system_extra::set_autostart_enabled(fname.as_str(), enabled);
            if let Some(w) = weak.upgrade() {
                apply_autostart_list(&w, &msg);
            }
        });
    }

    // ---- Feedback & Accounts
    {
        let weak = window.as_weak();
        ns.on_feedback_set(move |idx| {
            let msg = system_extra::set_feedback_level(idx);
            if let Some(w) = weak.upgrade() {
                w.global::<NativeSettings>().set_feedback_status(msg.into());
            }
        });
    }

    // ---- Multi-Theme Engine & Importer
    {
        let weak = window.as_weak();
        ns.on_theme_apply(move |id| {
            let Some(w) = weak.upgrade() else { return };
            match themes::set_active_theme(id.as_str()) {
                Ok(def) => {
                    theme::apply_def(&w, &def);
                    notify_theme_switched(&w, def.is_light);
                    load_about_system_page(&w);
                    reload_themes_page(&w, &format!("Applied theme: {}", def.name));
                }
                Err(err) => {
                    reload_themes_page(&w, &format!("Could not apply theme: {err}"));
                }
            }
        });
    }
    {
        let weak = window.as_weak();
        ns.on_theme_import_from_path(move |raw_path| {
            let Some(w) = weak.upgrade() else { return };
            let trimmed = raw_path.trim();
            if trimmed.is_empty() {
                w.global::<NativeSettings>()
                    .set_theme_status("Enter a path to a .json or KDE .colors theme file.".into());
                return;
            }
            match themes::import_theme_file(Path::new(trimmed)) {
                Ok(def) => {
                    w.global::<NativeSettings>().set_theme_import_path("".into());
                    let msg = if themes::auto_apply_imported() {
                        if let Ok(applied) = themes::set_active_theme(&def.id) {
                            theme::apply_def(&w, &applied);
                            notify_theme_switched(&w, applied.is_light);
                            load_about_system_page(&w);
                        }
                        format!("Imported & applied \"{}\" ({})", def.name, def.id)
                    } else {
                        format!("Imported theme \"{}\" ({})", def.name, def.id)
                    };
                    reload_themes_page(&w, &msg);
                }
                Err(err) => {
                    reload_themes_page(&w, &format!("Import failed: {err}"));
                }
            }
        });
    }
    {
        let weak = window.as_weak();
        ns.on_theme_browse_file(move || {
            let weak = weak.clone();
            std::thread::spawn(move || {
                if let Some(path) = themes::pick(false) {
                    let _ = weak.upgrade_in_event_loop(move |w| {
                        match themes::import_theme_file(&path) {
                            Ok(def) => {
                                let msg = if themes::auto_apply_imported() {
                                    if let Ok(applied) = themes::set_active_theme(&def.id) {
                                        theme::apply_def(&w, &applied);
                                        notify_theme_switched(&w, applied.is_light);
                                        load_about_system_page(&w);
                                    }
                                    format!("Imported & applied \"{}\"", def.name)
                                } else {
                                    format!("Imported theme \"{}\"", def.name)
                                };
                                reload_themes_page(&w, &msg);
                            }
                            Err(err) => reload_themes_page(&w, &format!("Import failed: {err}")),
                        }
                    });
                }
            });
        });
    }
    {
        let weak = window.as_weak();
        ns.on_theme_export_current(move || {
            let Some(w) = weak.upgrade() else { return };
            match themes::export_current_theme() {
                Ok(path) => {
                    w.global::<NativeSettings>()
                        .set_theme_status(format!("Exported to {}", path.display()).into());
                }
                Err(err) => {
                    w.global::<NativeSettings>()
                        .set_theme_status(format!("Export failed: {err}").into());
                }
            }
        });
    }
    {
        let weak = window.as_weak();
        ns.on_theme_delete(move |id| {
            let Some(w) = weak.upgrade() else { return };
            match themes::delete_custom_theme(id.as_str()) {
                Ok(msg) => {
                    let active = theme::apply(&w);
                    notify_theme_switched(&w, active.is_light);
                    load_about_system_page(&w);
                    reload_themes_page(&w, &msg);
                }
                Err(err) => {
                    reload_themes_page(&w, &err);
                }
            }
        });
    }
    {
        let weak = window.as_weak();
        ns.on_theme_import_kde(move |path| {
            let Some(w) = weak.upgrade() else { return };
            match themes::import_theme_file(Path::new(path.as_str())) {
                Ok(def) => {
                    let msg = if themes::auto_apply_imported() {
                        if let Ok(applied) = themes::set_active_theme(&def.id) {
                            theme::apply_def(&w, &applied);
                            notify_theme_switched(&w, applied.is_light);
                            load_about_system_page(&w);
                        }
                        format!("Imported & applied KDE scheme \"{}\"", def.name)
                    } else {
                        format!("Imported KDE scheme \"{}\"", def.name)
                    };
                    reload_themes_page(&w, &msg);
                }
                Err(err) => reload_themes_page(&w, &format!("Import failed: {err}")),
            }
        });
    }
    ns.on_theme_set_auto_apply(themes::set_auto_apply_imported);

    // ---- About this System
    {
        let weak = window.as_weak();
        ns.on_copy_system_info(move || {
            let text = sysinfo::SystemInfo::collect().format_for_clipboard();
            let copied = sysinfo::copy_to_clipboard(&text);
            if let Some(w) = weak.upgrade() {
                w.global::<NativeSettings>().set_sys_copy_status(
                    if copied {
                        "System info copied to clipboard"
                    } else {
                        "Clipboard tool unavailable (wl-copy / xclip)"
                    }
                    .into(),
                );
            }
        });
    }

    // ---- Folio Homescreen Grid
    {
        let weak = window.as_weak();
        ns.on_folio_set_preset(move |idx| {
            let st = system_extra::set_folio_grid_preset(idx);
            if let Some(w) = weak.upgrade() {
                apply_folio_grid(&w, st);
            }
        });
    }
    {
        let weak = window.as_weak();
        ns.on_folio_set_cols(move |cols| {
            if let Some(w) = weak.upgrade() {
                let rows = w.global::<NativeSettings>().get_folio_rows();
                let st = system_extra::set_folio_grid(cols, rows);
                apply_folio_grid(&w, st);
            }
        });
    }
    {
        let weak = window.as_weak();
        ns.on_folio_set_rows(move |rows| {
            if let Some(w) = weak.upgrade() {
                let cols = w.global::<NativeSettings>().get_folio_cols();
                let st = system_extra::set_folio_grid(cols, rows);
                apply_folio_grid(&w, st);
            }
        });
    }
    {
        let weak = window.as_weak();
        ns.on_folio_reset(move || {
            let st = system_extra::set_folio_grid(
                system_extra::FOLIO_DEFAULT_COLS,
                system_extra::FOLIO_DEFAULT_ROWS,
            );
            if let Some(w) = weak.upgrade() {
                apply_folio_grid(&w, st);
            }
        });
    }
    {
        let weak = window.as_weak();
        ns.on_folio_set_homescreen(move |idx| {
            if idx >= 0 {
                native::HOMESCREEN.store(idx as usize);
                if let Some(w) = weak.upgrade() {
                    w.global::<Settings>().set_homescreen(idx);
                    w.global::<NativeSettings>().set_folio_status(
                        format!(
                            "Default homescreen set to {}",
                            if idx == 0 { "Folio" } else { "Halcyon" }
                        )
                        .into(),
                    );
                }
            }
        });
    }

    // ---- True COW Zygote + USAP & external app prewarmer
    {
        let weak = window.as_weak();
        ns.on_zygote_set_option(move |opt, on| {
            let msg = match opt.as_str() {
                "enabled" => native::set_zygote_enabled(on),
                "usap" => native::set_zygote_usap(on),
                "prewarm-press" => {
                    native::set_preloader_option("PrewarmOnPress", on);
                    "Saved icon-press prewarm setting".into()
                }
                "warm-boot" => {
                    native::set_preloader_option("WarmAtBoot", on);
                    "Saved login prewarm setting".into()
                }
                _ => return,
            };
            if let Some(w) = weak.upgrade() {
                load_zygote_page(&w, Some(msg));
            }
        });
    }
    {
        let weak = window.as_weak();
        ns.on_zygote_toggle_app(move |app_id, on| {
            let _ = native::preloader_set_warm_app(app_id.as_str(), on);
            if let Some(w) = weak.upgrade() {
                load_zygote_page(&w, Some(format!("Updated prewarm list for {app_id}")));
            }
        });
    }
    {
        let weak = window.as_weak();
        ns.on_zygote_rewarm(move || {
            let msg = native::preloader_rewarm_now();
            if let Some(w) = weak.upgrade() {
                load_zygote_page(&w, Some(msg));
            }
        });
    }
    {
        let weak = window.as_weak();
        ns.on_zygote_restart(move || {
            let msg = native::restart_zygote();
            if let Some(w) = weak.upgrade() {
                load_zygote_page(&w, Some(msg));
            }
        });
    }

    // Live 1-second clock refresh when Time/Date page is active
    let clock_timer = slint::Timer::default();
    let weak = window.as_weak();
    clock_timer.start(slint::TimerMode::Repeated, std::time::Duration::from_secs(1), move || {
        if let Some(w) = weak.upgrade() {
            if w.get_detail() == 22 {
                let (time_text, date_text) = system_extra::current_time_and_date();
                let ns = w.global::<NativeSettings>();
                ns.set_time_now(time_text.into());
                ns.set_date_now(date_text.into());
            }
        }
    });
    clock_timer
}
