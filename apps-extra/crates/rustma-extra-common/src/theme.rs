// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Shared Rustma Multi-Theme Engine loader for `apps-extra`.
//!
//! Reads the active theme ID from:
//! 1. `RUSTMA_THEME` environment variable (if set and non-empty, useful for tests/screenshots)
//! 2. `~/.config/plasmamobilerc` (`[Theme]` `activeTheme=<id>`, default `breeze-dark`)
//!
//! Built-in themes match the exact 8 themes shared with `plasma-settings-rs` and `rustma`,
//! and custom JSON themes are loaded from `~/.local/share/rustma/themes/<id>.json`.

use serde_json::Value;
use slint::Color;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub const DEFAULT_THEME_ID: &str = "breeze-dark";

/// Complete Rustma color theme definition matching the shared JSON schema.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThemeDef {
    pub id: String,
    pub name: String,
    pub author: String,
    pub is_light: bool,
    pub window_bg: String,
    pub card_bg: String,
    pub field_bg: String,
    pub header_bg: String,
    pub border: String,
    pub divider: String,
    pub text: String,
    pub secondary_text: String,
    pub accent: String,
    pub accent_pressed: String,
    pub positive: String,
    pub warning: String,
    pub negative: String,
    pub builtin: bool,
}

/// Resolved Slint color palette ready to apply to `global Theme` in `ui-common/Theme.slint`.
#[derive(Clone, Debug)]
pub struct ThemePalette {
    pub id: String,
    pub name: String,
    pub is_light: bool,
    pub window_bg: Color,
    pub view_bg: Color,
    pub header_bg: Color,
    pub card_bg: Color,
    pub button_bg: Color,
    pub button_hover: Color,
    pub button_pressed: Color,
    pub border: Color,
    pub separator: Color,
    pub input_bg: Color,
    pub text: Color,
    pub secondary_text: Color,
    pub disabled_text: Color,
    pub highlight: Color,
    pub highlight_pressed: Color,
    pub highlight_soft: Color,
    pub highlighted_text: Color,
    pub positive: Color,
    pub positive_pressed: Color,
    pub warning: Color,
    pub neutral: Color,
    pub negative: Color,
    pub negative_pressed: Color,
}

/// Returns the 8 built-in themes (exact IDs and hex values shared with `plasma-settings-rs` & `rustma`).
pub fn builtin_themes() -> Vec<ThemeDef> {
    vec![
        ThemeDef {
            id: "breeze-dark".into(),
            name: "Breeze Dark".into(),
            author: "KDE Breeze".into(),
            is_light: false,
            window_bg: "#1b1e20".into(),
            card_bg: "#232629".into(),
            field_bg: "#292c30".into(),
            header_bg: "#232629".into(),
            border: "#3e4349".into(),
            divider: "#31363b".into(),
            text: "#fcfcfc".into(),
            secondary_text: "#a1a9b1".into(),
            accent: "#3daee9".into(),
            accent_pressed: "#2980b9".into(),
            positive: "#27ae60".into(),
            warning: "#fdbc4b".into(),
            negative: "#da4453".into(),
            builtin: true,
        },
        ThemeDef {
            id: "breeze-light".into(),
            name: "Breeze Light".into(),
            author: "KDE Breeze".into(),
            is_light: true,
            window_bg: "#eff0f1".into(),
            card_bg: "#fcfcfc".into(),
            field_bg: "#ffffff".into(),
            header_bg: "#e3e5e7".into(),
            border: "#bdc3c7".into(),
            divider: "#d5d9dc".into(),
            text: "#232629".into(),
            secondary_text: "#5d656d".into(),
            accent: "#3daee9".into(),
            accent_pressed: "#2980b9".into(),
            positive: "#27ae60".into(),
            warning: "#f67400".into(),
            negative: "#da4453".into(),
            builtin: true,
        },
        ThemeDef {
            id: "amoled-black".into(),
            name: "AMOLED Black".into(),
            author: "Rustma".into(),
            is_light: false,
            window_bg: "#000000".into(),
            card_bg: "#0d0f11".into(),
            field_bg: "#16191d".into(),
            header_bg: "#080a0c".into(),
            border: "#272b30".into(),
            divider: "#1b1e22".into(),
            text: "#fcfcfc".into(),
            secondary_text: "#9aa2aa".into(),
            accent: "#3daee9".into(),
            accent_pressed: "#2980b9".into(),
            positive: "#2ecc71".into(),
            warning: "#fdbc4b".into(),
            negative: "#e74c3c".into(),
            builtin: true,
        },
        ThemeDef {
            id: "nordic".into(),
            name: "Nordic".into(),
            author: "Arctic Ice Studio".into(),
            is_light: false,
            window_bg: "#2e3440".into(),
            card_bg: "#3b4252".into(),
            field_bg: "#434c5e".into(),
            header_bg: "#292e39".into(),
            border: "#4c566a".into(),
            divider: "#434c5e".into(),
            text: "#eceff4".into(),
            secondary_text: "#d8dee9".into(),
            accent: "#88c0d0".into(),
            accent_pressed: "#5e81ac".into(),
            positive: "#a3be8c".into(),
            warning: "#ebcb8b".into(),
            negative: "#bf616a".into(),
            builtin: true,
        },
        ThemeDef {
            id: "catppuccin-mocha".into(),
            name: "Catppuccin Mocha".into(),
            author: "Catppuccin".into(),
            is_light: false,
            window_bg: "#1e1e2e".into(),
            card_bg: "#262637".into(),
            field_bg: "#313244".into(),
            header_bg: "#181825".into(),
            border: "#45475a".into(),
            divider: "#313244".into(),
            text: "#cdd6f4".into(),
            secondary_text: "#a6adc8".into(),
            accent: "#89b4fa".into(),
            accent_pressed: "#74c7ec".into(),
            positive: "#a6e3a1".into(),
            warning: "#f9e2af".into(),
            negative: "#f38ba8".into(),
            builtin: true,
        },
        ThemeDef {
            id: "gruvbox-dark".into(),
            name: "Gruvbox Dark".into(),
            author: "morhetz".into(),
            is_light: false,
            window_bg: "#1d2021".into(),
            card_bg: "#282828".into(),
            field_bg: "#3c3836".into(),
            header_bg: "#1d2021".into(),
            border: "#504945".into(),
            divider: "#3c3836".into(),
            text: "#ebdbb2".into(),
            secondary_text: "#a89984".into(),
            accent: "#fabd2f".into(),
            accent_pressed: "#d79921".into(),
            positive: "#b8bb26".into(),
            warning: "#fe8019".into(),
            negative: "#fb4934".into(),
            builtin: true,
        },
        ThemeDef {
            id: "dracula".into(),
            name: "Dracula".into(),
            author: "Dracula Theme".into(),
            is_light: false,
            window_bg: "#282a36".into(),
            card_bg: "#303341".into(),
            field_bg: "#3a3d4e".into(),
            header_bg: "#21222c".into(),
            border: "#44475a".into(),
            divider: "#383b4a".into(),
            text: "#f8f8f2".into(),
            secondary_text: "#a4acc4".into(),
            accent: "#bd93f9".into(),
            accent_pressed: "#9580ff".into(),
            positive: "#50fa7b".into(),
            warning: "#f1fa8c".into(),
            negative: "#ff5555".into(),
            builtin: true,
        },
        ThemeDef {
            id: "rose-pine-dawn".into(),
            name: "Rosé Pine Dawn".into(),
            author: "Rosé Pine".into(),
            is_light: true,
            window_bg: "#faf4ed".into(),
            card_bg: "#fffaf3".into(),
            field_bg: "#f2e9e1".into(),
            header_bg: "#f4ede8".into(),
            border: "#dfdad9".into(),
            divider: "#e4dcd6".into(),
            text: "#575279".into(),
            secondary_text: "#797593".into(),
            accent: "#d7827e".into(),
            accent_pressed: "#b4637a".into(),
            positive: "#286983".into(),
            warning: "#ea9d34".into(),
            negative: "#b4637a".into(),
            builtin: true,
        },
    ]
}

pub fn parse_hex_rgb(hex: &str) -> Option<(u8, u8, u8)> {
    let s = hex.trim().strip_prefix('#').unwrap_or(hex.trim());
    if s.len() == 6 || s.len() == 8 {
        let r = u8::from_str_radix(&s[0..2], 16).ok()?;
        let g = u8::from_str_radix(&s[2..4], 16).ok()?;
        let b = u8::from_str_radix(&s[4..6], 16).ok()?;
        Some((r, g, b))
    } else {
        None
    }
}

pub fn format_hex((r, g, b): (u8, u8, u8)) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

pub fn luminance((r, g, b): (u8, u8, u8)) -> f32 {
    0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32
}

pub fn mix_rgb(a: (u8, u8, u8), b: (u8, u8, u8), weight_b: f32) -> (u8, u8, u8) {
    let wb = weight_b.clamp(0.0, 1.0);
    let wa = 1.0 - wb;
    (
        (a.0 as f32 * wa + b.0 as f32 * wb).round().clamp(0.0, 255.0) as u8,
        (a.1 as f32 * wa + b.1 as f32 * wb).round().clamp(0.0, 255.0) as u8,
        (a.2 as f32 * wa + b.2 as f32 * wb).round().clamp(0.0, 255.0) as u8,
    )
}

fn darken_rgb((r, g, b): (u8, u8, u8), factor: f32) -> (u8, u8, u8) {
    let f = (1.0 - factor).clamp(0.0, 1.0);
    (
        (r as f32 * f).round().clamp(0.0, 255.0) as u8,
        (g as f32 * f).round().clamp(0.0, 255.0) as u8,
        (b as f32 * f).round().clamp(0.0, 255.0) as u8,
    )
}

fn sanitize_id(raw: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for c in raw.trim().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            last_dash = false;
        } else if (c == '-' || c == '_' || c == ' ' || c == '.') && !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "custom-theme".into()
    } else {
        trimmed
    }
}

impl ThemeDef {
    pub fn from_json_str(text: &str, fallback_id: Option<&str>) -> Result<Self, String> {
        let v: Value = serde_json::from_str(text).map_err(|e| format!("invalid JSON: {e}"))?;
        let obj = v
            .as_object()
            .ok_or_else(|| "theme JSON must be an object".to_string())?;

        let str_field = |key: &str| -> Option<String> {
            obj.get(key)
                .and_then(Value::as_str)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        };
        let req_hex = |key: &str| -> Result<String, String> {
            let raw = str_field(key).ok_or_else(|| format!("missing required color '{key}'"))?;
            let rgb = parse_hex_rgb(&raw)
                .ok_or_else(|| format!("invalid hex color for '{key}': {raw}"))?;
            Ok(format_hex(rgb))
        };
        let opt_hex = |key: &str, default: &str| -> String {
            str_field(key)
                .and_then(|s| parse_hex_rgb(&s).map(format_hex))
                .unwrap_or_else(|| default.to_string())
        };

        let window_bg = req_hex("window_bg")?;
        let win_rgb = parse_hex_rgb(&window_bg)
            .ok_or_else(|| format!("invalid hex color for 'window_bg': {window_bg}"))?;
        let is_light = obj
            .get("is_light")
            .and_then(Value::as_bool)
            .unwrap_or_else(|| luminance(win_rgb) >= 140.0);

        let default_text = if is_light { "#232629" } else { "#fcfcfc" };
        let default_text_rgb = if is_light { (35, 38, 41) } else { (252, 252, 252) };
        let text = opt_hex("text", default_text);
        let text_rgb = parse_hex_rgb(&text).unwrap_or(default_text_rgb);

        let default_card_rgb = mix_rgb(
            win_rgb,
            if is_light { (255, 255, 255) } else { text_rgb },
            0.06,
        );
        let card_bg = opt_hex("card_bg", &format_hex(default_card_rgb));
        let card_rgb = parse_hex_rgb(&card_bg).unwrap_or(default_card_rgb);
        let field_bg = opt_hex(
            "field_bg",
            &format_hex(mix_rgb(
                card_rgb,
                if is_light { (255, 255, 255) } else { text_rgb },
                0.06,
            )),
        );
        let header_bg = opt_hex("header_bg", &card_bg);
        let border = opt_hex("border", &format_hex(mix_rgb(win_rgb, text_rgb, 0.22)));
        let divider = opt_hex("divider", &format_hex(mix_rgb(win_rgb, text_rgb, 0.14)));
        let secondary_text = opt_hex(
            "secondary_text",
            &format_hex(mix_rgb(text_rgb, win_rgb, 0.35)),
        );
        let accent = opt_hex("accent", "#3daee9");
        let accent_rgb = parse_hex_rgb(&accent).unwrap_or((61, 174, 233));
        let accent_pressed = opt_hex("accent_pressed", &format_hex(darken_rgb(accent_rgb, 0.2)));
        let positive = opt_hex("positive", "#27ae60");
        let warning = opt_hex("warning", if is_light { "#f67400" } else { "#fdbc4b" });
        let negative = opt_hex("negative", "#da4453");

        let name = str_field("name")
            .or_else(|| str_field("id"))
            .or_else(|| fallback_id.map(String::from))
            .unwrap_or_else(|| "Custom Theme".into());
        let id = sanitize_id(
            &str_field("id")
                .or_else(|| fallback_id.map(String::from))
                .unwrap_or_else(|| name.clone()),
        );
        let author = str_field("author").unwrap_or_else(|| "Custom".into());

        Ok(ThemeDef {
            id,
            name,
            author,
            is_light,
            window_bg,
            card_bg,
            field_bg,
            header_bg,
            border,
            divider,
            text,
            secondary_text,
            accent,
            accent_pressed,
            positive,
            warning,
            negative,
            builtin: false,
        })
    }
}

fn config_home() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::util::home_dir().join(".config"))
}

fn data_home() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::util::home_dir().join(".local/share"))
}

pub fn plasmamobilerc_path() -> PathBuf {
    config_home().join("plasmamobilerc")
}

pub fn custom_themes_dir() -> PathBuf {
    data_home().join("rustma").join("themes")
}

/// Parses an INI-style `plasmamobilerc` string for `[Theme] activeTheme=<id>`.
pub fn parse_active_theme_from_rc(text: &str) -> Option<String> {
    let mut in_theme = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        if let Some(section) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            in_theme = section.trim() == "Theme";
        } else if in_theme {
            if let Some((k, v)) = trimmed.split_once('=') {
                if k.trim() == "activeTheme" {
                    let val = v.trim();
                    if !val.is_empty() {
                        return Some(val.to_string());
                    }
                }
            }
        }
    }
    None
}

/// Returns the active theme ID (`RUSTMA_THEME` env override > `~/.config/plasmamobilerc` > `breeze-dark`).
pub fn active_theme_id() -> String {
    if let Ok(env_id) = std::env::var("RUSTMA_THEME") {
        let trimmed = env_id.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    if let Ok(text) = fs::read_to_string(plasmamobilerc_path()) {
        if let Some(id) = parse_active_theme_from_rc(&text) {
            return id;
        }
    }
    DEFAULT_THEME_ID.to_string()
}

/// Loads a custom JSON theme from `dir/<id>.json` (or scanning `dir/*.json` for matching `"id"`).
pub fn load_custom_theme_from_dir(dir: &Path, id: &str) -> Option<ThemeDef> {
    let direct = dir.join(format!("{id}.json"));
    if direct.is_file() {
        if let Ok(text) = fs::read_to_string(&direct) {
            if let Ok(t) = ThemeDef::from_json_str(&text, Some(id)) {
                return Some(t);
            }
        }
    }
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        if stem.ends_with("-export") {
            continue;
        }
        if let Ok(text) = fs::read_to_string(&path) {
            if let Ok(t) = ThemeDef::from_json_str(&text, Some(&stem)) {
                if t.id == id {
                    return Some(t);
                }
            }
        }
    }
    None
}

/// Resolves a theme by ID across built-ins and `~/.local/share/rustma/themes/*.json`.
pub fn resolve_theme_by_id(id: &str) -> ThemeDef {
    let builtins = builtin_themes();
    if let Some(found) = builtins.iter().find(|t| t.id == id) {
        return found.clone();
    }
    if let Some(custom) = load_custom_theme_from_dir(&custom_themes_dir(), id) {
        return custom;
    }
    builtins.into_iter().next().unwrap()
}

/// Resolves the currently active `ThemeDef`.
pub fn active_theme() -> ThemeDef {
    let id = active_theme_id();
    resolve_theme_by_id(&id)
}

/// Modification stamp of `plasmamobilerc` for live theme reload polling.
pub fn theme_stamp() -> Option<SystemTime> {
    fs::metadata(plasmamobilerc_path())
        .and_then(|m| m.modified())
        .ok()
}

fn rgb_c((r, g, b): (u8, u8, u8)) -> Color {
    Color::from_rgb_u8(r, g, b)
}

impl ThemePalette {
    pub fn from_def(def: &ThemeDef) -> Self {
        let win = parse_hex_rgb(&def.window_bg).unwrap_or((27, 30, 32));
        let card = parse_hex_rgb(&def.card_bg).unwrap_or((35, 38, 41));
        let field = parse_hex_rgb(&def.field_bg).unwrap_or((41, 44, 48));
        let header = parse_hex_rgb(&def.header_bg).unwrap_or((35, 38, 41));
        let border = parse_hex_rgb(&def.border).unwrap_or((62, 67, 73));
        let divider = parse_hex_rgb(&def.divider).unwrap_or((49, 54, 59));
        let text = parse_hex_rgb(&def.text).unwrap_or((252, 252, 252));
        let secondary = parse_hex_rgb(&def.secondary_text).unwrap_or((161, 169, 177));
        let accent = parse_hex_rgb(&def.accent).unwrap_or((61, 174, 233));
        let accent_pressed = parse_hex_rgb(&def.accent_pressed).unwrap_or((41, 128, 185));
        let positive = parse_hex_rgb(&def.positive).unwrap_or((39, 174, 96));
        let warning = parse_hex_rgb(&def.warning).unwrap_or((253, 188, 75));
        let negative = parse_hex_rgb(&def.negative).unwrap_or((218, 68, 83));

        // Breeze-style view surface: slightly deeper on dark themes, crisp white/card on light themes.
        let view = if def.is_light {
            card
        } else {
            darken_rgb(win, 0.20)
        };
        let input = if def.is_light {
            field
        } else {
            darken_rgb(win, 0.22)
        };
        let btn_bg = if def.is_light {
            mix_rgb(card, win, 0.35)
        } else {
            field
        };
        let btn_hover = if def.is_light {
            mix_rgb(btn_bg, text, 0.08)
        } else {
            mix_rgb(field, text, 0.07)
        };
        let btn_pressed = if def.is_light {
            mix_rgb(btn_bg, text, 0.14)
        } else {
            mix_rgb(field, text, 0.13)
        };
        let disabled = mix_rgb(secondary, win, 0.15);
        let highlighted_text = if luminance(accent) >= 168.0 {
            Color::from_rgb_u8(24, 26, 28)
        } else {
            Color::from_rgb_u8(255, 255, 255)
        };
        let highlight_soft = Color::from_argb_u8(
            if def.is_light { 0x26 } else { 0x2e },
            accent.0,
            accent.1,
            accent.2,
        );
        let neutral = if def.is_light {
            (230, 108, 0)
        } else {
            (246, 116, 0)
        };

        Self {
            id: def.id.clone(),
            name: def.name.clone(),
            is_light: def.is_light,
            window_bg: rgb_c(win),
            view_bg: rgb_c(view),
            header_bg: rgb_c(header),
            card_bg: rgb_c(card),
            button_bg: rgb_c(btn_bg),
            button_hover: rgb_c(btn_hover),
            button_pressed: rgb_c(btn_pressed),
            border: rgb_c(border),
            separator: rgb_c(divider),
            input_bg: rgb_c(input),
            text: rgb_c(text),
            secondary_text: rgb_c(secondary),
            disabled_text: rgb_c(disabled),
            highlight: rgb_c(accent),
            highlight_pressed: rgb_c(accent_pressed),
            highlight_soft,
            highlighted_text,
            positive: rgb_c(positive),
            positive_pressed: rgb_c(darken_rgb(positive, 0.16)),
            warning: rgb_c(warning),
            neutral: rgb_c(neutral),
            negative: rgb_c(negative),
            negative_pressed: rgb_c(darken_rgb(negative, 0.16)),
        }
    }
}

/// Loads and resolves the active `ThemePalette`.
pub fn active_palette() -> ThemePalette {
    ThemePalette::from_def(&active_theme())
}

/// Macro to apply a `ThemePalette` to a crate's Slint `Theme` global.
///
/// Usage: `let pal = rustma_extra_common::apply_theme_to_slint!(&ui, Theme);`
#[macro_export]
macro_rules! apply_theme_to_slint {
    ($window:expr, $theme_global:ty) => {{
        let palette = $crate::theme::active_palette();
        $crate::apply_palette_to_slint!($window, $theme_global, &palette);
        palette
    }};
}

/// Applies an already-resolved `&ThemePalette` to a crate's Slint `Theme` global.
#[macro_export]
macro_rules! apply_palette_to_slint {
    ($window:expr, $theme_global:ty, $palette:expr) => {{
        let p: &$crate::theme::ThemePalette = $palette;
        let t = ($window).global::<$theme_global>();
        t.set_is_light(p.is_light);
        t.set_window_bg(p.window_bg);
        t.set_view_bg(p.view_bg);
        t.set_header_bg(p.header_bg);
        t.set_card_bg(p.card_bg);
        t.set_button_bg(p.button_bg);
        t.set_button_hover(p.button_hover);
        t.set_button_pressed(p.button_pressed);
        t.set_border(p.border);
        t.set_separator(p.separator);
        t.set_input_bg(p.input_bg);
        t.set_text(p.text);
        t.set_secondary_text(p.secondary_text);
        t.set_disabled_text(p.disabled_text);
        t.set_highlight(p.highlight);
        t.set_highlight_pressed(p.highlight_pressed);
        t.set_highlight_soft(p.highlight_soft);
        t.set_highlighted_text(p.highlighted_text);
        t.set_positive(p.positive);
        t.set_positive_pressed(p.positive_pressed);
        t.set_warning(p.warning);
        t.set_neutral(p.neutral);
        t.set_negative(p.negative);
        t.set_negative_pressed(p.negative_pressed);
    }};
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_eight_builtin_themes() {
        let themes = builtin_themes();
        assert_eq!(themes.len(), 8);
        let ids: Vec<&str> = themes.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                "breeze-dark",
                "breeze-light",
                "amoled-black",
                "nordic",
                "catppuccin-mocha",
                "gruvbox-dark",
                "dracula",
                "rose-pine-dawn",
            ]
        );
        assert!(!themes[0].is_light);
        assert!(themes[1].is_light);
        assert!(themes[7].is_light);
    }

    #[test]
    fn test_parse_plasmamobilerc() {
        let rc = "\
[General]
something=1

[Theme]
activeTheme=breeze-light
autoApplyImported=true
";
        assert_eq!(
            parse_active_theme_from_rc(rc).as_deref(),
            Some("breeze-light")
        );
        assert_eq!(parse_active_theme_from_rc("[General]\nfoo=bar\n"), None);
    }

    #[test]
    fn test_custom_json_theme_loading() {
        let dir = std::env::temp_dir().join(format!("rustma-theme-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let json = r##"{
            "id": "solar-test",
            "name": "Solar Test",
            "author": "UnitTest",
            "is_light": true,
            "window_bg": "#fdf6e3",
            "card_bg": "#eee8d5",
            "text": "#073642",
            "accent": "#268bd2"
        }"##;
        fs::write(dir.join("solar-test.json"), json).unwrap();

        let loaded = load_custom_theme_from_dir(&dir, "solar-test").expect("custom theme");
        assert_eq!(loaded.id, "solar-test");
        assert_eq!(loaded.name, "Solar Test");
        assert!(loaded.is_light);
        assert_eq!(loaded.window_bg, "#fdf6e3");
        assert_eq!(loaded.accent, "#268bd2");

        let pal = ThemePalette::from_def(&loaded);
        assert!(pal.is_light);
        assert_eq!(pal.window_bg, Color::from_rgb_u8(0xfd, 0xf6, 0xe3));

        let _ = fs::remove_dir_all(&dir);
    }
}
