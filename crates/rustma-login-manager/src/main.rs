// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Standalone Rust + Slint Display Manager and Wayland login greeter for Rustma
//! (replaces `tinydm`, `sddm`, `greetd`, and KDE `plasma-login-manager`).

mod auth;
mod config;
mod daemon;
mod pam_session;
mod power;
mod sessions;
mod users;
mod vt;

use auth::AuthOutcome;
use chrono::Local;
use power::PowerAction;
use rustma_kit::icons;
use sessions::DesktopSession;
use slint::{ComponentHandle, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, VecModel};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;
use users::LoginUser;

slint::include_modules!();

enum RunMode {
    Greeter {
        test_mode: bool,
        keypad_open: bool,
    },
    Daemon {
        config_path: Option<PathBuf>,
    },
    SetAutologin {
        user: Option<String>,
        session: Option<String>,
    },
    Status {
        config_path: Option<PathBuf>,
    },
}

fn parse_cli_args() -> RunMode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut daemon_mode = false;
    let mut status_mode = false;
    let mut test_mode = false;
    let mut keypad_open = false;
    let mut config_path: Option<PathBuf> = None;

    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--daemon" => daemon_mode = true,
            "--greeter" => {}
            "--status" => status_mode = true,
            "--test-mode" => test_mode = true,
            "--keypad" => keypad_open = true,
            "--config" => {
                if let Some(p) = args.get(i + 1) {
                    config_path = Some(PathBuf::from(p));
                    i += 1;
                }
            }
            "--set-autologin" => {
                let user = args.get(i + 1).cloned();
                let session = args.get(i + 2).cloned();
                return RunMode::SetAutologin { user, session };
            }
            "--clear-autologin" => {
                return RunMode::SetAutologin {
                    user: None,
                    session: None,
                };
            }
            "-h" | "--help" => {
                println!(
                    "rustma-login-manager - Standalone Rust + Slint Display Manager and login greeter\n\
                     \n\
                     USAGE:\n\
                       rustma-login-manager --daemon [--config PATH]\n\
                       rustma-login-manager [--greeter] [--keypad] [--test-mode]\n\
                       rustma-login-manager --set-autologin <user> [session-id]\n\
                       rustma-login-manager --clear-autologin\n\
                       rustma-login-manager --status [--config PATH]\n\
                     \n\
                     OPTIONS:\n\
                       --daemon           Run as standalone root Display Manager (replaces tinydm/sddm/greetd)\n\
                       --config PATH      Load configuration from PATH (default /etc/rustma-login.conf)\n\
                       --greeter          Run Wayland Slint greeter UI (default)\n\
                       --test-mode        Preview mode: accepts 1234 (rejects 'wrong') and mocks power actions\n\
                       --keypad           Start with the touch PIN keypad expanded\n\
                       --set-autologin    Configure tinydm-style autologin drop-in under /etc/rustma-login.conf.d/\n\
                       --clear-autologin  Disable autologin and return to interactive greeter\n\
                       --status           Print effective configuration and discovered sessions\n\
                       -h, --help         Show this help message"
                );
                std::process::exit(0);
            }
            unknown => {
                eprintln!("rustma-login-manager: ignoring unknown option '{unknown}'");
            }
        }
        i += 1;
    }

    if daemon_mode {
        RunMode::Daemon { config_path }
    } else if status_mode {
        RunMode::Status { config_path }
    } else {
        RunMode::Greeter {
            test_mode,
            keypad_open,
        }
    }
}

fn load_icon_or_fallback(names: &[&str], px: u32) -> Image {
    for &name in names {
        let img = icons::load_icon(name, px);
        if img.size().width > 0 {
            return img;
        }
    }
    // Some Breeze preference icons (such as preferences-desktop-display) live under
    // the `preferences/` category rather than `actions/` or `devices/`.
    for &name in names {
        for theme in ["breeze-dark", "breeze"] {
            for size in ["24", "22", "32", "16"] {
                let candidate = Path::new("/usr/share/icons")
                    .join(theme)
                    .join("preferences")
                    .join(size)
                    .join(format!("{name}.svg"));
                if let Ok(raw) = std::fs::read(&candidate) {
                    if let Some(img) = icons::render_svg_bytes_tinted(&raw, px, Some("#ffffff")) {
                        return img;
                    }
                }
            }
        }
    }
    Image::default()
}

fn find_wallpaper_path() -> Option<PathBuf> {
    if let Ok(env_path) = std::env::var("RUSTMA_LOGIN_WALLPAPER") {
        let p = PathBuf::from(env_path.trim());
        if p.is_file() {
            return Some(p);
        }
    }

    let prefer_portrait = std::env::var("PLASMA_MOBILE_WIDTH")
        .ok()
        .and_then(|v| v.parse::<f32>().ok())
        .zip(
            std::env::var("PLASMA_MOBILE_HEIGHT")
                .ok()
                .and_then(|v| v.parse::<f32>().ok()),
        )
        .map(|(w, h)| h > w)
        .unwrap_or(false);

    let candidates: &[&str] = if prefer_portrait {
        &[
            "/usr/share/wallpapers/Next/contents/images_dark/1440x2960.png",
            "/usr/share/wallpapers/Next/contents/images/1440x2960.png",
            "/usr/share/wallpapers/Next/contents/images_dark/5120x2880.png",
            "/usr/share/wallpapers/Next/contents/images/5120x2880.png",
        ]
    } else {
        &[
            "/usr/share/wallpapers/Next/contents/images_dark/5120x2880.png",
            "/usr/share/wallpapers/Next/contents/images/5120x2880.png",
            "/usr/share/wallpapers/Next/contents/images_dark/1440x2960.png",
            "/usr/share/wallpapers/Next/contents/images/1440x2960.png",
        ]
    };

    for path in candidates {
        let p = PathBuf::from(path);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn load_wallpaper_image() -> Option<Image> {
    let path = find_wallpaper_path()?;
    let dyn_img = image::open(&path).ok()?;
    let (w, h) = (dyn_img.width(), dyn_img.height());
    if w == 0 || h == 0 {
        return None;
    }

    // Downscale ultra-high-res wallpapers so software/GPU rendering stays fast and lean.
    let max_dim = 1600u32;
    let rgba = if w > max_dim || h > max_dim {
        dyn_img
            .resize(max_dim, max_dim, image::imageops::FilterType::Triangle)
            .to_rgba8()
    } else {
        dyn_img.to_rgba8()
    };

    let (rw, rh) = rgba.dimensions();
    let buf = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(rgba.as_raw(), rw, rh);
    Some(Image::from_rgba8(buf))
}

fn format_session_pill(session: &DesktopSession) -> String {
    format!("{} · {}", session.name, session.kind.as_label())
}

fn apply_selected_user(ui: &LoginWindow, user: &LoginUser) {
    ui.set_username(user.username.clone().into());
    ui.set_user_display_name(user.display_name.clone().into());
    if let Some(avatar_path) = user.avatar_path.as_deref() {
        if let Some(img) = users::load_avatar_image(avatar_path, 128) {
            ui.set_user_avatar(img);
            ui.set_has_user_avatar(true);
            return;
        }
    }
    ui.set_user_avatar(Image::default());
    ui.set_has_user_avatar(false);
}

fn apply_selected_session(ui: &LoginWindow, sessions: &[DesktopSession], index: usize) {
    if let Some(session) = sessions.get(index) {
        ui.set_selected_session_index(index as i32);
        ui.set_selected_session_label(format_session_pill(session).into());
    }
}

fn refresh_clock(ui: &LoginWindow) {
    let now = Local::now();
    ui.set_time_text(now.format("%H:%M").to_string().into());
    ui.set_date_text(now.format("%A, %-d %B").to_string().into());
}

fn refresh_battery(ui: &LoginWindow) {
    let status = power::read_battery_status();
    if let Some(pct) = status.percent {
        ui.set_has_battery(true);
        ui.set_battery_text(format!("{pct}%").into());
        ui.set_icon_battery(load_icon_or_fallback(&[status.breeze_icon_name(), "battery"], 18));
    } else {
        ui.set_has_battery(false);
        ui.set_battery_text(SharedString::new());
    }
}

fn install_icons(ui: &LoginWindow) {
    ui.set_icon_shutdown(load_icon_or_fallback(&["system-shutdown"], 20));
    ui.set_icon_reboot(load_icon_or_fallback(&["system-reboot"], 20));
    ui.set_icon_suspend(load_icon_or_fallback(&["system-suspend"], 20));
    ui.set_icon_keyboard(load_icon_or_fallback(&["input-keyboard"], 20));
    ui.set_icon_eye_visible(load_icon_or_fallback(&["view-visible"], 20));
    ui.set_icon_eye_hidden(load_icon_or_fallback(&["view-hidden"], 20));
    ui.set_icon_next(load_icon_or_fallback(&["go-next"], 20));
    ui.set_icon_prev(load_icon_or_fallback(&["go-previous"], 20));
    ui.set_icon_user(load_icon_or_fallback(&["user-identity"], 48));
    ui.set_icon_session(load_icon_or_fallback(
        &["preferences-desktop-display", "desktop", "computer"],
        18,
    ));
    ui.set_icon_battery(load_icon_or_fallback(&["battery-100", "battery"], 18));
    ui.set_icon_network(load_icon_or_fallback(&["network-wireless"], 18));
    ui.set_icon_error(load_icon_or_fallback(&["dialog-error"], 18));
    ui.set_icon_backspace(load_icon_or_fallback(
        &["edit-clear-locationbar-rtl", "edit-clear", "go-previous"],
        20,
    ));
    ui.set_icon_enter(load_icon_or_fallback(&["key-enter", "go-next"], 20));
    ui.set_icon_close(load_icon_or_fallback(&["window-close"], 18));
    ui.set_icon_check(load_icon_or_fallback(&["checkmark"], 18));
}

fn main() {
    let (test_mode, keypad_open) = match parse_cli_args() {
        RunMode::Daemon { config_path } => {
            std::process::exit(daemon::run_daemon(config_path.as_deref()));
        }
        RunMode::SetAutologin { user, session } => {
            let dropin = Path::new(config::DEFAULT_CONFIG_DROPIN_DIR).join("10-autologin.conf");
            match config::write_autologin_dropin(
                &dropin,
                user.as_deref(),
                session.as_deref(),
                false,
            ) {
                Ok(()) => {
                    if let Some(u) = user {
                        println!(
                            "Autologin enabled for '{u}' (session: {}) in {}",
                            session.as_deref().unwrap_or("plasma-mobile-rust"),
                            dropin.display()
                        );
                    } else {
                        println!("Autologin disabled in {}", dropin.display());
                    }
                    std::process::exit(0);
                }
                Err(e) => {
                    eprintln!("Failed to write {}: {e} (run with sudo)", dropin.display());
                    std::process::exit(1);
                }
            }
        }
        RunMode::Status { config_path } => {
            let cfg = config::LoginConfig::load(config_path.as_deref());
            let state = config::LoginState::load(&cfg.state_file);
            let found = sessions::discover_sessions();
            println!("VT: /dev/tty{}", cfg.vt);
            println!("Greeter user: {}", cfg.greeter_user);
            println!("Compositor: {}", cfg.compositor);
            println!("Default session: {}", cfg.default_session);
            println!(
                "Autologin: {}",
                cfg.autologin_user
                    .as_deref()
                    .map(|u| format!(
                        "{u} ({}, relogin={})",
                        cfg.autologin_session, cfg.autologin_relogin
                    ))
                    .unwrap_or_else(|| "disabled".to_owned())
            );
            println!(
                "Last login state: user={}, session={}",
                state.last_user.as_deref().unwrap_or("-"),
                state.last_session.as_deref().unwrap_or("-")
            );
            println!("Discovered sessions ({}):", found.len());
            for s in found {
                println!("  - {} ({}, {})", s.name, s.id, s.kind.as_label());
            }
            std::process::exit(0);
        }
        RunMode::Greeter {
            test_mode,
            keypad_open,
        } => (test_mode, keypad_open),
    };

    // Install headless software renderer before creating any Slint window if requested.
    rustma_kit::snapshot::install_headless_if_requested();

    let ui = LoginWindow::new().expect("failed to initialize LoginWindow");
    ui.set_test_mode(test_mode);
    ui.set_keypad_visible(keypad_open);
    ui.set_hostname(power::read_hostname().into());

    install_icons(&ui);
    refresh_clock(&ui);
    refresh_battery(&ui);

    if let Some(wallpaper) = load_wallpaper_image() {
        ui.set_wallpaper(wallpaper);
        ui.set_has_wallpaper(true);
    }

    let state_path = std::env::var("RUSTMA_LOGIN_STATE")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(config::DEFAULT_STATE_PATH));
    let saved_state = config::LoginState::load(&state_path);

    // Discover users and pre-select last logged-in user if saved.
    let discovered_users = Rc::new(users::discover_users());
    let initial_user_idx = saved_state
        .last_user
        .as_deref()
        .and_then(|last| discovered_users.iter().position(|u| u.username == last))
        .unwrap_or(0);
    let current_user_idx = Rc::new(RefCell::new(initial_user_idx));
    ui.set_user_count(discovered_users.len() as i32);
    if let Some(user) = discovered_users.get(initial_user_idx) {
        apply_selected_user(&ui, user);
    }

    // Discover desktop sessions and pre-select last chosen session if saved.
    let discovered_sessions = Rc::new(sessions::discover_sessions());
    let initial_session_idx = saved_state
        .last_session
        .as_deref()
        .and_then(|last| discovered_sessions.iter().position(|s| s.id == last))
        .unwrap_or(0);
    let current_session_idx = Rc::new(RefCell::new(initial_session_idx));
    let session_items: Vec<SessionItem> = discovered_sessions
        .iter()
        .map(|s| SessionItem {
            id: s.id.clone().into(),
            name: s.name.clone().into(),
            kind_label: s.kind.as_label().into(),
            comment: s.comment.clone().into(),
        })
        .collect();
    ui.set_sessions(ModelRc::new(VecModel::from(session_items)));
    apply_selected_session(&ui, &discovered_sessions, initial_session_idx);

    // User cycling callbacks.
    {
        let weak = ui.as_weak();
        let users_list = discovered_users.clone();
        let idx_cell = current_user_idx.clone();
        ui.on_prev_user(move || {
            let Some(ui) = weak.upgrade() else { return };
            if users_list.len() <= 1 {
                return;
            }
            let mut idx = idx_cell.borrow_mut();
            *idx = if *idx == 0 {
                users_list.len() - 1
            } else {
                *idx - 1
            };
            apply_selected_user(&ui, &users_list[*idx]);
            ui.set_password(SharedString::new());
            ui.set_error_text(SharedString::new());
            ui.set_status_text(SharedString::new());
        });
    }
    {
        let weak = ui.as_weak();
        let users_list = discovered_users.clone();
        let idx_cell = current_user_idx.clone();
        ui.on_next_user(move || {
            let Some(ui) = weak.upgrade() else { return };
            if users_list.len() <= 1 {
                return;
            }
            let mut idx = idx_cell.borrow_mut();
            *idx = (*idx + 1) % users_list.len();
            apply_selected_user(&ui, &users_list[*idx]);
            ui.set_password(SharedString::new());
            ui.set_error_text(SharedString::new());
            ui.set_status_text(SharedString::new());
        });
    }

    // Session selection callback.
    {
        let weak = ui.as_weak();
        let sessions_list = discovered_sessions.clone();
        let idx_cell = current_session_idx.clone();
        ui.on_select_session(move |raw_idx| {
            let Some(ui) = weak.upgrade() else { return };
            let Ok(idx) = usize::try_from(raw_idx) else {
                return;
            };
            if idx < sessions_list.len() {
                *idx_cell.borrow_mut() = idx;
                apply_selected_session(&ui, &sessions_list, idx);
            }
        });
    }

    // Touch PIN keypad callbacks.
    {
        let weak = ui.as_weak();
        ui.on_keypad_digit(move |digit| {
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_authenticating() {
                return;
            }
            let mut pw = ui.get_password().to_string();
            pw.push_str(digit.as_str());
            ui.set_password(pw.into());
            ui.set_error_text(SharedString::new());
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_keypad_backspace(move || {
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_authenticating() {
                return;
            }
            let mut pw = ui.get_password().to_string();
            pw.pop();
            ui.set_password(pw.into());
            ui.set_error_text(SharedString::new());
        });
    }

    // Async authentication callback (runs PAM / greetd off the UI thread).
    {
        let weak = ui.as_weak();
        let sessions_list = discovered_sessions.clone();
        let session_idx_cell = current_session_idx.clone();
        let test_mode_flag = test_mode;

        ui.on_submit_login(move || {
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_authenticating() {
                return;
            }
            let username = ui.get_username().to_string();
            let password = ui.get_password().to_string();
            if password.is_empty() {
                ui.set_error_text("Please enter your password".into());
                ui.set_status_text(SharedString::new());
                return;
            }

            let session = sessions_list
                .get(*session_idx_cell.borrow())
                .cloned()
                .unwrap_or_else(|| sessions_list[0].clone());

            ui.set_authenticating(true);
            ui.set_error_text(SharedString::new());
            ui.set_status_text("Signing in...".into());

            let reply_weak = ui.as_weak();
            std::thread::spawn(move || {
                let result = auth::authenticate(&username, &password, &session, test_mode_flag);
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = reply_weak.upgrade() else {
                        return;
                    };
                    match result {
                        Ok(AuthOutcome::SessionStarted) => {
                            let _ = slint::quit_event_loop();
                        }
                        Ok(AuthOutcome::TestSuccess {
                            username,
                            session_name,
                        }) => {
                            ui.set_authenticating(false);
                            ui.set_password(SharedString::new());
                            ui.set_error_text(SharedString::new());
                            ui.set_status_text(
                                format!("Signed in as {username} ({session_name}, test mode)")
                                    .into(),
                            );
                        }
                        Ok(AuthOutcome::VerifiedOnly { message }) => {
                            ui.set_authenticating(false);
                            ui.set_password(SharedString::new());
                            ui.set_error_text(SharedString::new());
                            ui.set_status_text(message.into());
                        }
                        Err(err) => {
                            ui.set_authenticating(false);
                            ui.set_password(SharedString::new());
                            ui.set_status_text(SharedString::new());
                            ui.set_error_text(err.to_string().into());
                        }
                    }
                });
            });
        });
    }

    // Power action callbacks (run D-Bus calls off the UI thread).
    let wire_power = |action: PowerAction, weak: slint::Weak<LoginWindow>, test_mode: bool| {
        move || {
            let reply_weak = weak.clone();
            std::thread::spawn(move || {
                let res = power::execute_power_action(action, test_mode);
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = reply_weak.upgrade() else {
                        return;
                    };
                    match res {
                        Ok(msg) => {
                            ui.set_error_text(SharedString::new());
                            ui.set_status_text(msg.into());
                        }
                        Err(err) => {
                            ui.set_status_text(SharedString::new());
                            ui.set_error_text(err.into());
                        }
                    }
                });
            });
        }
    };
    ui.on_power_sleep(wire_power(PowerAction::Sleep, ui.as_weak(), test_mode));
    ui.on_power_restart(wire_power(
        PowerAction::Restart,
        ui.as_weak(),
        test_mode,
    ));
    ui.on_power_shutdown(wire_power(
        PowerAction::ShutDown,
        ui.as_weak(),
        test_mode,
    ));

    // Live 1-second clock timer (+ 30-second battery poll).
    let clock_timer = slint::Timer::default();
    let tick_counter = Rc::new(RefCell::new(0u32));
    {
        let weak = ui.as_weak();
        let ticks = tick_counter.clone();
        clock_timer.start(
            slint::TimerMode::Repeated,
            Duration::from_secs(1),
            move || {
                let Some(ui) = weak.upgrade() else { return };
                refresh_clock(&ui);
                let mut count = ticks.borrow_mut();
                *count = count.wrapping_add(1);
                if (*count).is_multiple_of(30) {
                    refresh_battery(&ui);
                }
            },
        );
    }

    // Arm automated headless PNG snapshot when RUSTMA_SNAPSHOT_DIR is set.
    rustma_kit::snapshot::arm(&ui, "rustma-login-manager");

    ui.run().expect("failed to run LoginWindow event loop");
}
