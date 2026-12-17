// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Live application of the active Rustma theme to Slint's `global Theme`, plus
//! lightweight INI parsing helpers for KDE `.colors` and `kdeglobals`.

use crate::themes::{self, luminance, parse_hex_rgb, ThemeDef};
use crate::{Main, Theme};
use slint::{Color, ComponentHandle};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::SystemTime;

pub(crate) type Ini = HashMap<(String, String), String>;

pub(crate) fn parse(text: &str, into: &mut Ini) {
    let mut group = String::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            group = name.to_owned();
        } else if let Some((key, value)) = line.split_once('=') {
            into.insert((group.clone(), key.trim().to_owned()), value.trim().to_owned());
        }
    }
}

fn config_home() -> PathBuf {
    crate::config::config_dir()
}

fn kdeglobals() -> PathBuf {
    config_home().join("kdeglobals")
}

/// Modification stamp of files that influence theme / font / corner radius.
pub fn stamp() -> (Option<SystemTime>, Option<SystemTime>) {
    let rc = std::fs::metadata(crate::config::config_file())
        .and_then(|m| m.modified())
        .ok();
    let kde = std::fs::metadata(kdeglobals())
        .and_then(|m| m.modified())
        .ok();
    (rc, kde)
}

pub(crate) fn rgb(ini: &Ini, group: &str, key: &str) -> Option<(u8, u8, u8)> {
    let value = ini.get(&(group.to_owned(), key.to_owned()))?;
    let mut parts = value.split(',').map(|p| p.trim().parse::<u8>());
    Some((parts.next()?.ok()?, parts.next()?.ok()?, parts.next()?.ok()?))
}

fn hex_color(hex: &str, fallback: (u8, u8, u8)) -> Color {
    let (r, g, b) = parse_hex_rgb(hex).unwrap_or(fallback);
    Color::from_rgb_u8(r, g, b)
}

fn hex_alpha(hex: &str, alpha: u8, fallback: (u8, u8, u8)) -> Color {
    let (r, g, b) = parse_hex_rgb(hex).unwrap_or(fallback);
    Color::from_argb_u8(alpha, r, g, b)
}

/// Applies an explicit `ThemeDef` immediately to the Slint `Theme` global.
pub fn apply_def(window: &Main, def: &ThemeDef) {
    let theme = window.global::<Theme>();

    let window_c = hex_color(&def.window_bg, (27, 30, 32));
    let card_c = hex_color(&def.card_bg, (35, 38, 41));
    let field_c = hex_color(&def.field_bg, (41, 44, 48));
    let header_c = hex_color(&def.header_bg, (35, 38, 41));
    let border_c = hex_color(&def.border, (62, 67, 73));
    let divider_c = hex_color(&def.divider, (49, 54, 59));
    let text_c = hex_color(&def.text, (252, 252, 252));
    let secondary_c = hex_color(&def.secondary_text, (161, 169, 177));
    let accent_rgb = parse_hex_rgb(&def.accent).unwrap_or((61, 174, 233));
    let accent_c = Color::from_rgb_u8(accent_rgb.0, accent_rgb.1, accent_rgb.2);
    let accent_pressed_c = hex_color(&def.accent_pressed, (41, 128, 185));
    let positive_c = hex_color(&def.positive, (39, 174, 96));
    let warning_c = hex_color(&def.warning, (253, 188, 75));
    let negative_c = hex_color(&def.negative, (218, 68, 83));

    // Pick crisp high-contrast foreground on accent pills/buttons (e.g. dark ink on Gruvbox yellow).
    let on_accent = if luminance(accent_rgb) >= 168.0 {
        Color::from_rgb_u8(24, 26, 28)
    } else {
        Color::from_rgb_u8(255, 255, 255)
    };

    theme.set_is_light(def.is_light);
    theme.set_window(window_c);
    theme.set_view(window_c);
    theme.set_header(header_c);
    theme.set_card(card_c);
    theme.set_field(field_c);
    theme.set_border(border_c);
    theme.set_divider(divider_c);
    theme.set_separator(divider_c);
    theme.set_text(text_c);
    theme.set_subtle(secondary_c);
    theme.set_secondary(secondary_c);
    theme.set_highlight(accent_c);
    theme.set_accent_pressed(accent_pressed_c);
    theme.set_on_highlight(on_accent);
    theme.set_hover(hex_alpha(&def.accent, if def.is_light { 0x1c } else { 0x22 }, accent_rgb));
    theme.set_pressed(hex_alpha(&def.accent, if def.is_light { 0x36 } else { 0x48 }, accent_rgb));
    theme.set_positive(positive_c);
    theme.set_warning(warning_c);
    theme.set_negative(negative_c);

    // Optional font family from kdeglobals ("Noto Sans,10,-1,5,400,...")
    if let Ok(text) = std::fs::read_to_string(kdeglobals()) {
        let mut ini = Ini::new();
        parse(&text, &mut ini);
        if let Some(font) = ini.get(&("General".to_owned(), "font".to_owned())) {
            if let Some(family) = font.split(',').next() {
                let family = family.trim();
                if !family.is_empty() {
                    theme.set_font_family(family.into());
                }
            }
        }
    }

    // [Settings] CornerRadius=<px> in plasmamobilerc overrides the default rounding
    if let Some(px) = crate::config::read_value("Settings", "CornerRadius")
        .and_then(|v| v.trim().parse::<f32>().ok())
    {
        theme.set_corner_radius(px.clamp(0.0, 24.0));
    }
}

/// Reads the active theme from `~/.config/plasmamobilerc` (`[Theme] activeTheme`)
/// and applies it to `window`. Returns the applied `ThemeDef`.
pub fn apply(window: &Main) -> ThemeDef {
    let def = themes::active_theme();
    apply_def(window, &def);
    def
}

/// Re-applies the active theme whenever `plasmamobilerc` or `kdeglobals` changes
/// via Linux inotify (0% CPU, zero periodic timer wakeups while idle).
pub fn watch(window: &Main) {
    let dir = config_home();
    let _ = std::fs::create_dir_all(&dir);
    let last = std::sync::Arc::new(std::sync::Mutex::new(stamp()));
    let weak = window.as_weak();
    rustma_kit::inotify::watch_paths(vec![dir], move || {
        let now = stamp();
        let changed = {
            let mut guard = last.lock().unwrap_or_else(|e| e.into_inner());
            if *guard != now {
                *guard = now;
                true
            } else {
                false
            }
        };
        if changed {
            let weak_ui = weak.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(window) = weak_ui.upgrade() {
                    apply(&window);
                }
            });
        }
    });
}
