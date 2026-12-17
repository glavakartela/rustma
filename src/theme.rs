// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Shared Multi-Theme Engine matching the `plasma-settings-rs` theme contract.
//!
//! - Active theme ID is stored in `~/.config/plasmamobilerc` under `[Theme] activeTheme=<id>`
//!   (default: `breeze-dark`).
//! - 8 built-in themes: Breeze Dark, Breeze Light, AMOLED Black, Nordic,
//!   Catppuccin Mocha, Gruvbox Dark, Dracula, Rosé Pine Dawn.
//! - Custom imported JSON themes are read from `~/.local/share/rustma/themes/*.json`
//!   (or `$XDG_DATA_HOME/rustma/themes/*.json`).

use crate::appconfig;
use slint::Color;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub const THEME_GROUP: &str = "Theme";
pub const ACTIVE_THEME_KEY: &str = "activeTheme";
pub const DEFAULT_THEME_ID: &str = "breeze-dark";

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
}

/// Resolved Slint colors for a theme, ready to apply to Shell, Folio, Halcyon, or VirtualKeyboard.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThemePalette {
    pub is_light: bool,
    pub window_bg: Color,
    pub card_bg: Color,
    pub field_bg: Color,
    pub header_bg: Color,
    pub border: Color,
    pub divider: Color,
    pub text: Color,
    pub secondary_text: Color,
    pub accent: Color,
    pub accent_pressed: Color,
    pub on_accent: Color,
    pub positive: Color,
    pub warning: Color,
    pub negative: Color,
    // VirtualKeyboard derived tones
    pub kb_bg: Color,
    pub kb_key_bg: Color,
    pub kb_key_pressed: Color,
    pub kb_action_bg: Color,
    pub kb_action_pressed: Color,
    pub kb_popup_bg: Color,
}

pub fn parse_hex_rgb(hex: &str) -> Option<(u8, u8, u8)> {
    let s = hex.trim().strip_prefix('#').unwrap_or(hex.trim());
    if s.len() == 6 {
        let r = u8::from_str_radix(&s[0..2], 16).ok()?;
        let g = u8::from_str_radix(&s[2..4], 16).ok()?;
        let b = u8::from_str_radix(&s[4..6], 16).ok()?;
        Some((r, g, b))
    } else if s.len() == 8 {
        // Support #RRGGBBAA by taking RGB channels
        let r = u8::from_str_radix(&s[0..2], 16).ok()?;
        let g = u8::from_str_radix(&s[2..4], 16).ok()?;
        let b = u8::from_str_radix(&s[4..6], 16).ok()?;
        Some((r, g, b))
    } else {
        None
    }
}

pub fn to_slint_color(hex: &str, fallback: (u8, u8, u8)) -> Color {
    let (r, g, b) = parse_hex_rgb(hex).unwrap_or(fallback);
    Color::from_rgb_u8(r, g, b)
}

fn srgb_luminance((r, g, b): (u8, u8, u8)) -> f32 {
    let lin = |c: u8| {
        let v = c as f32 / 255.0;
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
}

fn shift_rgb((r, g, b): (u8, u8, u8), delta: i16) -> (u8, u8, u8) {
    (
        (r as i16 + delta).clamp(0, 255) as u8,
        (g as i16 + delta).clamp(0, 255) as u8,
        (b as i16 + delta).clamp(0, 255) as u8,
    )
}

impl ThemeDef {
    pub fn to_palette(&self) -> ThemePalette {
        let window_rgb = parse_hex_rgb(&self.window_bg).unwrap_or((0x1b, 0x1e, 0x20));
        let card_rgb = parse_hex_rgb(&self.card_bg).unwrap_or((0x23, 0x26, 0x29));
        let field_rgb = parse_hex_rgb(&self.field_bg).unwrap_or((0x29, 0x2c, 0x30));
        let header_rgb = parse_hex_rgb(&self.header_bg).unwrap_or(window_rgb);
        let border_rgb = parse_hex_rgb(&self.border).unwrap_or((0x3b, 0x40, 0x46));
        let divider_rgb = parse_hex_rgb(&self.divider).unwrap_or(border_rgb);
        let text_rgb = parse_hex_rgb(&self.text).unwrap_or((0xfc, 0xfc, 0xfc));
        let secondary_rgb = parse_hex_rgb(&self.secondary_text).unwrap_or((0xa1, 0xa9, 0xb1));
        let accent_rgb = parse_hex_rgb(&self.accent).unwrap_or((0x3d, 0xae, 0xe9));
        let accent_pressed_rgb = parse_hex_rgb(&self.accent_pressed).unwrap_or_else(|| shift_rgb(accent_rgb, -24));
        let positive_rgb = parse_hex_rgb(&self.positive).unwrap_or((0x27, 0xae, 0x60));
        let warning_rgb = parse_hex_rgb(&self.warning).unwrap_or((0xf6, 0x74, 0x00));
        let negative_rgb = parse_hex_rgb(&self.negative).unwrap_or((0xda, 0x44, 0x53));

        // Pick crisp foreground on accent: bright pastel/yellow accents (Catppuccin, Nordic, Gruvbox)
        // use deep charcoal ink, while classic Breeze blue / Dracula / Rosé Pine use crisp white.
        let white = (0xff, 0xff, 0xff);
        let dark_ink = (0x18, 0x1a, 0x1d);
        let on_accent_rgb = if srgb_luminance(accent_rgb) > 0.44 {
            dark_ink
        } else {
            white
        };

        let (kb_bg_rgb, kb_key_rgb, kb_key_pressed_rgb, kb_action_rgb, kb_action_pressed_rgb, kb_popup_rgb) =
            if self.is_light {
                (
                    window_rgb,
                    field_rgb,
                    shift_rgb(field_rgb, -20),
                    header_rgb,
                    shift_rgb(header_rgb, -22),
                    card_rgb,
                )
            } else {
                (
                    window_rgb,
                    field_rgb,
                    shift_rgb(field_rgb, 20),
                    card_rgb,
                    shift_rgb(card_rgb, 20),
                    card_rgb,
                )
            };

        let rgb = |(r, g, b): (u8, u8, u8)| Color::from_rgb_u8(r, g, b);
        ThemePalette {
            is_light: self.is_light,
            window_bg: rgb(window_rgb),
            card_bg: rgb(card_rgb),
            field_bg: rgb(field_rgb),
            header_bg: rgb(header_rgb),
            border: rgb(border_rgb),
            divider: rgb(divider_rgb),
            text: rgb(text_rgb),
            secondary_text: rgb(secondary_rgb),
            accent: rgb(accent_rgb),
            accent_pressed: rgb(accent_pressed_rgb),
            on_accent: rgb(on_accent_rgb),
            positive: rgb(positive_rgb),
            warning: rgb(warning_rgb),
            negative: rgb(negative_rgb),
            kb_bg: rgb(kb_bg_rgb),
            kb_key_bg: rgb(kb_key_rgb),
            kb_key_pressed: rgb(kb_key_pressed_rgb),
            kb_action_bg: rgb(kb_action_rgb),
            kb_action_pressed: rgb(kb_action_pressed_rgb),
            kb_popup_bg: rgb(kb_popup_rgb),
        }
    }
}

/// The 8 built-in themes matching `plasma-settings-rs`.
pub fn builtin_themes() -> Vec<ThemeDef> {
    vec![
        ThemeDef {
            id: "breeze-dark".into(),
            name: "Breeze Dark".into(),
            author: "KDE".into(),
            is_light: false,
            window_bg: "#1b1e20".into(),
            card_bg: "#232629".into(),
            field_bg: "#292c30".into(),
            header_bg: "#202326".into(),
            border: "#3b4046".into(),
            divider: "#31363b".into(),
            text: "#fcfcfc".into(),
            secondary_text: "#a1a9b1".into(),
            accent: "#3daee9".into(),
            accent_pressed: "#2a95cc".into(),
            positive: "#27ae60".into(),
            warning: "#f67400".into(),
            negative: "#da4453".into(),
        },
        ThemeDef {
            id: "breeze-light".into(),
            name: "Breeze Light".into(),
            author: "KDE".into(),
            is_light: true,
            window_bg: "#eff0f1".into(),
            card_bg: "#fcfcfc".into(),
            field_bg: "#ffffff".into(),
            header_bg: "#e3e5e7".into(),
            border: "#bdc3c7".into(),
            divider: "#d5d8dc".into(),
            text: "#232629".into(),
            secondary_text: "#6c737a".into(),
            accent: "#3daee9".into(),
            accent_pressed: "#2a95cc".into(),
            positive: "#27ae60".into(),
            warning: "#f67400".into(),
            negative: "#da4453".into(),
        },
        ThemeDef {
            id: "amoled-black".into(),
            name: "AMOLED Black".into(),
            author: "Rustma".into(),
            is_light: false,
            window_bg: "#000000".into(),
            card_bg: "#0d0f11".into(),
            field_bg: "#16191d".into(),
            header_bg: "#08090b".into(),
            border: "#252a30".into(),
            divider: "#1c2026".into(),
            text: "#fcfcfc".into(),
            secondary_text: "#98a0a8".into(),
            accent: "#3daee9".into(),
            accent_pressed: "#2a95cc".into(),
            positive: "#27ae60".into(),
            warning: "#f67400".into(),
            negative: "#da4453".into(),
        },
        ThemeDef {
            id: "nordic".into(),
            name: "Nordic".into(),
            author: "Nord".into(),
            is_light: false,
            window_bg: "#2e3440".into(),
            card_bg: "#3b4252".into(),
            field_bg: "#434c5e".into(),
            header_bg: "#343b48".into(),
            border: "#4c566a".into(),
            divider: "#434c5e".into(),
            text: "#eceff4".into(),
            secondary_text: "#b8c2d1".into(),
            accent: "#88c0d0".into(),
            accent_pressed: "#6caab9".into(),
            positive: "#a3be8c".into(),
            warning: "#ebcb8b".into(),
            negative: "#bf616a".into(),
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
            accent_pressed: "#749de0".into(),
            positive: "#a6e3a1".into(),
            warning: "#f9e2af".into(),
            negative: "#f38ba8".into(),
        },
        ThemeDef {
            id: "gruvbox-dark".into(),
            name: "Gruvbox Dark".into(),
            author: "morhetz".into(),
            is_light: false,
            window_bg: "#1d2021".into(),
            card_bg: "#282828".into(),
            field_bg: "#3c3836".into(),
            header_bg: "#242424".into(),
            border: "#504945".into(),
            divider: "#3c3836".into(),
            text: "#ebdbb2".into(),
            secondary_text: "#a89984".into(),
            accent: "#fabd2f".into(),
            accent_pressed: "#d79921".into(),
            positive: "#b8bb26".into(),
            warning: "#fe8019".into(),
            negative: "#fb4934".into(),
        },
        ThemeDef {
            id: "dracula".into(),
            name: "Dracula".into(),
            author: "Dracula".into(),
            is_light: false,
            window_bg: "#282a36".into(),
            card_bg: "#303341".into(),
            field_bg: "#3a3d4e".into(),
            header_bg: "#21222c".into(),
            border: "#44475a".into(),
            divider: "#3b3e4f".into(),
            text: "#f8f8f2".into(),
            secondary_text: "#b4b9d6".into(),
            accent: "#bd93f9".into(),
            accent_pressed: "#9f72e0".into(),
            positive: "#50fa7b".into(),
            warning: "#ffb86c".into(),
            negative: "#ff5555".into(),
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
            divider: "#e4dcd5".into(),
            text: "#575279".into(),
            secondary_text: "#797593".into(),
            accent: "#d7827e".into(),
            accent_pressed: "#b4637a".into(),
            positive: "#56949f".into(),
            warning: "#ea9d34".into(),
            negative: "#b4637a".into(),
        },
    ]
}

pub fn custom_themes_dir() -> PathBuf {
    let base = env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("rustma").join("themes")
}

/// Parses a custom theme JSON string using the `plasma-settings-rs` theme schema.
pub fn parse_theme_json(text: &str, fallback_id: Option<&str>) -> Option<ThemeDef> {
    let val: serde_json::Value = serde_json::from_str(text).ok()?;
    let obj = val.as_object()?;

    let id = obj
        .get("id")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| fallback_id.map(str::to_owned))?;

    let is_light = obj
        .get("is_light")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);

    let base = builtin_themes()
        .into_iter()
        .find(|t| t.id == if is_light { "breeze-light" } else { "breeze-dark" })
        .unwrap();

    let str_field = |key: &str, default: &str| -> String {
        obj.get(key)
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| default.to_owned())
    };
    let color_field = |key: &str, default: &str| -> String {
        obj.get(key)
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| parse_hex_rgb(s).is_some())
            .map(str::to_owned)
            .unwrap_or_else(|| default.to_owned())
    };

    let name = str_field("name", &id);
    let author = str_field("author", "Custom");

    Some(ThemeDef {
        id,
        name,
        author,
        is_light,
        window_bg: color_field("window_bg", &base.window_bg),
        card_bg: color_field("card_bg", &base.card_bg),
        field_bg: color_field("field_bg", &base.field_bg),
        header_bg: color_field("header_bg", &base.header_bg),
        border: color_field("border", &base.border),
        divider: color_field("divider", &base.divider),
        text: color_field("text", &base.text),
        secondary_text: color_field("secondary_text", &base.secondary_text),
        accent: color_field("accent", &base.accent),
        accent_pressed: color_field("accent_pressed", &base.accent_pressed),
        positive: color_field("positive", &base.positive),
        warning: color_field("warning", &base.warning),
        negative: color_field("negative", &base.negative),
    })
}

/// Loads custom JSON themes from `dir`.
pub fn load_custom_themes_from(dir: &Path) -> Vec<ThemeDef> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("json"))
                    .unwrap_or(false)
        })
        .collect();
    files.sort();
    let mut out = Vec::new();
    for file in files {
        let stem = file.file_stem().and_then(|s| s.to_str());
        if let Ok(text) = fs::read_to_string(&file) {
            if let Some(theme) = parse_theme_json(&text, stem) {
                out.push(theme);
            }
        }
    }
    out
}

/// Returns all built-in themes plus any custom imported themes in `~/.local/share/rustma/themes/`.
pub fn all_themes() -> Vec<ThemeDef> {
    all_themes_with_dir(&custom_themes_dir())
}

pub fn all_themes_with_dir(custom_dir: &Path) -> Vec<ThemeDef> {
    let mut list = builtin_themes();
    for custom in load_custom_themes_from(custom_dir) {
        if let Some(slot) = list.iter_mut().find(|t| t.id == custom.id) {
            *slot = custom;
        } else {
            list.push(custom);
        }
    }
    list
}

/// Reads `[Theme] activeTheme` from `plasmamobilerc`, falling back to `breeze-dark`.
pub fn active_theme_id() -> String {
    appconfig::read_value(THEME_GROUP, ACTIVE_THEME_KEY)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_THEME_ID.to_string())
}

/// Persists `[Theme] activeTheme=<id>` into `plasmamobilerc`.
pub fn set_active_theme(id: &str) -> bool {
    let id = id.trim();
    if id.is_empty() {
        return false;
    }
    appconfig::write_value(THEME_GROUP, ACTIVE_THEME_KEY, id)
}

/// Resolves `id` against built-in + custom themes, falling back to `breeze-dark`.
pub fn resolve_theme_with_dir(id: &str, custom_dir: &Path) -> ThemeDef {
    let list = all_themes_with_dir(custom_dir);
    list.iter()
        .find(|t| t.id.eq_ignore_ascii_case(id.trim()))
        .cloned()
        .unwrap_or_else(|| list.into_iter().next().unwrap())
}

/// Returns the currently active theme definition.
pub fn active_theme() -> ThemeDef {
    resolve_theme_with_dir(&active_theme_id(), &custom_themes_dir())
}

/// Returns a lightweight change stamp for `plasmamobilerc` and `~/.local/share/rustma/themes`.
pub fn theme_stamp() -> (Option<SystemTime>, Option<SystemTime>, String) {
    let cfg_mtime = fs::metadata(appconfig::config_file())
        .and_then(|m| m.modified())
        .ok();
    let dir_mtime = fs::metadata(custom_themes_dir())
        .and_then(|m| m.modified())
        .ok();
    (cfg_mtime, dir_mtime, active_theme_id())
}

/// Content-aware theme stamp: tracks the active theme ID plus `(filename, mtime, len)`
/// of any `*.json` files in `~/.local/share/rustma/themes/`.
///
/// Unlike raw `plasmamobilerc` mtime, this ignores unrelated writes to other groups
/// (layout, DND, rotation, etc.) so self-writes never cause reload loops.
pub fn theme_content_stamp() -> (String, Vec<(String, Option<SystemTime>, u64)>) {
    let mut json_files: Vec<(String, Option<SystemTime>, u64)> = fs::read_dir(custom_themes_dir())
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.to_ascii_lowercase().ends_with(".json") {
                return None;
            }
            let meta = entry.metadata().ok()?;
            Some((name, meta.modified().ok(), meta.len()))
        })
        .collect();
    json_files.sort_by(|a, b| a.0.cmp(&b.0));
    (active_theme_id(), json_files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eight_builtin_themes_match_spec() {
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
        let bd = &themes[0];
        assert!(!bd.is_light);
        assert_eq!(bd.window_bg, "#1b1e20");
        assert_eq!(bd.card_bg, "#232629");
        assert_eq!(bd.field_bg, "#292c30");
        assert_eq!(bd.accent, "#3daee9");

        let bl = &themes[1];
        assert!(bl.is_light);
        assert_eq!(bl.window_bg, "#eff0f1");
        assert_eq!(bl.card_bg, "#fcfcfc");
        assert_eq!(bl.field_bg, "#ffffff");
        assert_eq!(bl.text, "#232629");

        let rpd = &themes[7];
        assert!(rpd.is_light);
        assert_eq!(rpd.window_bg, "#faf4ed");
        assert_eq!(rpd.accent, "#d7827e");
        assert_eq!(rpd.text, "#575279");
    }

    #[test]
    fn custom_json_theme_loads_and_unknown_falls_back_to_breeze_dark() {
        let dir = env::temp_dir().join(format!("rustma-theme-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let custom_json = r##"{
            "id": "tokyo-night",
            "name": "Tokyo Night",
            "author": "Test",
            "is_light": false,
            "window_bg": "#1a1b26",
            "card_bg": "#24283b",
            "field_bg": "#2f3549",
            "header_bg": "#16161e",
            "border": "#414868",
            "divider": "#292e42",
            "text": "#c0caf5",
            "secondary_text": "#7aa2f7",
            "accent": "#7aa2f7",
            "accent_pressed": "#5d84d6",
            "positive": "#9ece6a",
            "warning": "#e0af68",
            "negative": "#f7768e"
        }"##;
        fs::write(dir.join("tokyo-night.json"), custom_json).unwrap();
        fs::write(dir.join("broken.json"), "{ not valid json").unwrap();

        let all = all_themes_with_dir(&dir);
        assert_eq!(all.len(), 9);
        let tokyo = resolve_theme_with_dir("tokyo-night", &dir);
        assert_eq!(tokyo.name, "Tokyo Night");
        assert_eq!(tokyo.window_bg, "#1a1b26");
        assert_eq!(tokyo.accent, "#7aa2f7");

        let fallback = resolve_theme_with_dir("nonexistent-theme-xyz", &dir);
        assert_eq!(fallback.id, "breeze-dark");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn palette_computes_high_contrast_on_accent() {
        let gruvbox = builtin_themes()
            .into_iter()
            .find(|t| t.id == "gruvbox-dark")
            .unwrap()
            .to_palette();
        // #fabd2f is bright yellow, so on_accent must be dark ink for contrast
        assert!(gruvbox.on_accent.red() < 60);

        let breeze = builtin_themes()
            .into_iter()
            .find(|t| t.id == "breeze-dark")
            .unwrap()
            .to_palette();
        assert_eq!(breeze.window_bg, Color::from_rgb_u8(0x1b, 0x1e, 0x20));
        assert_eq!(breeze.accent, Color::from_rgb_u8(0x3d, 0xae, 0xe9));
    }
}
