// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Standalone Plasma Mobile on-screen keyboard (`plasma-mobile-keyboard`).
//!
//! Renders `ui/keyboard/Main.slint` and injects typed keys via Linux `/dev/uinput`
//! (with Unicode fallback via `wtype` / Ctrl+Shift+U) so it works under Wayland
//! (KWin or any other compositor).
//!
//! Headless snapshot / preview:
//!   PLASMA_MOBILE_DEBUG_KEYBOARD=shifted|qwerty|capslock|symbols|symbols2|ru|uk|de|fr|es|pl|emoji|lang-picker|magnifier|extended
//!   PLASMA_MOBILE_HEIGHT=300 OUT=/tmp/keyboard-shots scripts/shot.sh target/debug/plasma-mobile-keyboard

use plasma_mobile::appconfig::{self, KeyboardConfig};
use plasma_mobile::uinput_kb::KeyInjector;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::cell::{Cell, RefCell};
use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

mod keyboard_im;

mod keyboard_ui {
    include!(concat!(env!("OUT_DIR"), "/keyboard.rs"));
}

pub(crate) fn apply_keyboard_theme(window: &keyboard_ui::Main) {
    let pal = plasma_mobile::theme::active_theme().to_palette();
    let kt = window.global::<keyboard_ui::KeyboardTheme>();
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

pub(crate) fn apply_keyboard_config(
    window: &keyboard_ui::Main,
    last_default_lang: &Cell<Option<i32>>,
) -> KeyboardConfig {
    apply_keyboard_theme(window);
    let cfg = appconfig::keyboard_config();
    window.set_enabled_languages(ModelRc::new(VecModel::from(cfg.enabled_languages.clone())));
    window.set_show_number_hints(cfg.show_number_hints);
    window.set_magnifier_enabled(cfg.key_magnifier);
    window.set_auto_capitalize(cfg.auto_capitalize);
    window.set_kb_height_preset(cfg.height_preset);
    let default_changed = last_default_lang.get() != Some(cfg.default_language);
    last_default_lang.set(Some(cfg.default_language));
    if default_changed || !cfg.enabled_languages.contains(&window.get_language()) {
        window.set_language(cfg.default_language);
    }
    cfg
}

fn find_rust_settings_bin() -> Option<PathBuf> {
    if env::var_os("PATH")
        .map(|paths| env::split_paths(&paths).any(|dir| dir.join("plasma-settings").is_file()))
        .unwrap_or(false)
    {
        return Some(PathBuf::from("plasma-settings"));
    }
    let lib_bin = PathBuf::from("/usr/lib/rustma/plasma-settings");
    if lib_bin.is_file() {
        return Some(lib_bin);
    }
    if let Ok(exe) = env::current_exe() {
        // Walk ancestors in order: `rustma/plasma-settings-rs/target/{release,debug}`
        // is checked before sibling `../plasma-settings-rs/target/{release,debug}`.
        for ancestor in exe.ancestors().take(5) {
            for profile in ["release", "debug"] {
                let candidate = ancestor
                    .join("plasma-settings-rs")
                    .join("target")
                    .join(profile)
                    .join("plasma-settings");
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

pub(crate) fn open_keyboard_settings() {
    if let Some(bin) = find_rust_settings_bin() {
        if Command::new(&bin)
            .args(["-m", "kcm_plasmakeyboard"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .is_ok()
        {
            return;
        }
    }
    let tries: [(&str, &[&str]); 3] = [
        ("plasma-open-settings", &["kcm_plasmakeyboard"]),
        ("systemsettings", &["kcm_plasmakeyboard"]),
        ("kcmshell6", &["kcm_plasmakeyboard"]),
    ];
    for (prog, args) in tries {
        if Command::new(prog)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .is_ok()
        {
            return;
        }
    }
}

fn apply_preview(window: &keyboard_ui::Main, mode: &str) {
    match mode {
        "qwerty" | "en" => {
            window.set_layer(0);
            window.set_shift_state(0);
            window.set_language(0);
        }
        "shifted" => {
            window.set_layer(0);
            window.set_shift_state(1);
            window.set_language(0);
        }
        "capslock" => {
            window.set_layer(0);
            window.set_shift_state(2);
            window.set_language(0);
        }
        "symbols" => {
            window.set_layer(1);
            window.set_language(0);
        }
        "symbols2" => {
            window.set_layer(2);
            window.set_language(0);
        }
        "ru" => {
            window.set_layer(0);
            window.set_shift_state(1);
            window.set_language(1);
        }
        "uk" => {
            window.set_layer(0);
            window.set_shift_state(1);
            window.set_language(2);
        }
        "de" => {
            window.set_layer(0);
            window.set_shift_state(1);
            window.set_language(3);
        }
        "fr" => {
            window.set_layer(0);
            window.set_shift_state(1);
            window.set_language(4);
        }
        "es" => {
            window.set_layer(0);
            window.set_shift_state(1);
            window.set_language(5);
        }
        "pl" => {
            window.set_layer(0);
            window.set_shift_state(1);
            window.set_language(6);
        }
        "emoji" => {
            window.set_layer(3);
            window.set_emoji_category(0);
        }
        "lang-picker" | "lang_picker" | "picker" => {
            window.set_layer(0);
            window.set_shift_state(0);
            window.set_language(0);
            window.set_enabled_languages(ModelRc::new(VecModel::from(vec![0, 1, 2, 3, 4])));
            window.set_lang_picker_visible(true);
        }
        "magnifier" => {
            window.set_layer(0);
            window.set_shift_state(1);
            window.set_language(0);
            let h = window.window().size().height as f32 / window.window().scale_factor().max(1.0);
            let kb_top = (h - 236.0).max(0.0);
            window.set_magnifier_text("E".into());
            window.set_magnifier_anchor_x(92.0);
            window.set_magnifier_anchor_y(kb_top + 5.0);
            window.set_magnifier_visible(true);
        }
        "extended" => {
            window.set_layer(0);
            window.set_shift_state(0);
            window.set_language(0);
            let h = window.window().size().height as f32 / window.window().scale_factor().max(1.0);
            let kb_top = (h - 236.0).max(0.0);
            let chars: Vec<SharedString> = ["3", "è", "é", "ê", "ë", "€"]
                .iter()
                .map(|s| SharedString::from(*s))
                .collect();
            window.set_extended_chars(ModelRc::new(VecModel::from(chars)));
            window.set_extended_anchor_x(92.0);
            window.set_extended_anchor_y(kb_top + 5.0);
            window.set_extended_visible(true);
        }
        _ => {}
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!(
            "Usage: plasma-mobile-keyboard [--preview <mode>] [--show-pill]\n\n\
             When spawned by KWin Wayland via `--inputmethod`, automatically runs\n\
             as a native zwp_input_method_v1 / zwp_input_panel_v1 virtual keyboard.\n\n\
             Modes: qwerty | shifted | capslock | symbols | symbols2 | ru | uk | de | fr | es | pl | emoji | lang-picker | magnifier | extended\n\
             Also respects PLASMA_MOBILE_DEBUG_KEYBOARD=<mode>."
        );
        return Ok(());
    }

    // Native KWin Wayland Input Method mode (passed by `kwin_wayland --inputmethod`).
    if env::var_os("WAYLAND_SOCKET").is_some()
        && env::var_os("RUSTMA_HEADLESS").is_none()
        && !args.iter().any(|a| a == "--preview")
    {
        return keyboard_im::run_wayland_input_method();
    }

    plasma_mobile::snapshot::install_headless_if_requested();

    let preview_arg = args
        .windows(2)
        .find(|w| w[0] == "--preview")
        .map(|w| w[1].clone())
        .or_else(|| env::var("PLASMA_MOBILE_DEBUG_KEYBOARD").ok());
    let show_pill = args.iter().any(|a| a == "--show-pill")
        || env::var_os("RUSTMA_HEADLESS").is_some();

    let window = keyboard_ui::Main::new()?;
    window.set_show_gesture_pill(show_pill);
    let last_default_lang = Cell::new(None);
    let cfg = apply_keyboard_config(&window, &last_default_lang);
    let haptics = cfg.haptics_enabled;
    let sound = cfg.sound_enabled;

    // Event-driven theme & config watch via Linux inotify (0% idle CPU, zero polling timers).
    {
        let cfg_dir = appconfig::config_dir();
        let themes_dir = plasma_mobile::theme::custom_themes_dir();
        let _ = fs::create_dir_all(&cfg_dir);
        let _ = fs::create_dir_all(&themes_dir);
        let weak = window.as_weak();
        let last_stamp = Arc::new(Mutex::new((
            plasma_mobile::theme::theme_content_stamp(),
            appconfig::keyboard_config(),
        )));
        rustma_kit::inotify::watch_files(
            vec![
                (cfg_dir, vec!["plasmamobilerc".into(), "kdeglobals".into()]),
                (themes_dir, vec!["*.json".into()]),
            ],
            move || {
                let now = (
                    plasma_mobile::theme::theme_content_stamp(),
                    appconfig::keyboard_config(),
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
                if changed {
                    let weak = weak.clone();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(ui) = weak.upgrade() {
                            let lang = Cell::new(Some(ui.get_language()));
                            apply_keyboard_config(&ui, &lang);
                        }
                    });
                }
            },
        );
    }

    // Open virtual uinput keyboard when running interactively (not in headless snapshot mode).
    let injector = Rc::new(RefCell::new(KeyInjector::new(
        env::var_os("RUSTMA_HEADLESS").is_none(),
    )));

    window.on_key_pressed(move |key| {
        appconfig::trigger_key_feedback(haptics, sound);
        injector.borrow_mut().send_key(key.as_str());
    });

    window.on_hide_requested(|| {
        let _ = slint::quit_event_loop();
    });

    window.on_open_settings(|| {
        open_keyboard_settings();
    });

    if let Some(mode) = preview_arg {
        let mode = mode.trim().to_ascii_lowercase();
        let weak = window.as_weak();
        slint::Timer::single_shot(Duration::from_millis(80), move || {
            if let Some(window) = weak.upgrade() {
                apply_preview(&window, &mode);
            }
        });
    }

    plasma_mobile::snapshot::arm(&window, "keyboard");
    window.run()?;
    Ok(())
}
