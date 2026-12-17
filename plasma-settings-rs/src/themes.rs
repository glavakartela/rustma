// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Multi-theme engine and theme importer/exporter for Rustma & Plasma Settings.
//!
//! - Active theme ID is persisted in `~/.config/plasmamobilerc` under
//!   `[Theme]` `activeTheme=<id>` (default `breeze-dark`).
//! - Custom imported/exported themes live in `~/.local/share/rustma/themes/<id>.json`.
//! - Supports importing both Rustma `.json` theme files and KDE Plasma `.colors`
//!   schemes (including 1-tap discovery of system `/usr/share/color-schemes/*.colors`
//!   and `~/.local/share/color-schemes/*.colors`).

use crate::config;
use crate::theme::{parse as parse_ini, rgb as ini_rgb, Ini};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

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

/// A discovered system/user KDE `.colors` file ready for 1-tap import.
#[derive(Clone, Debug)]
pub struct DiscoveredKdeScheme {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
    pub is_light: bool,
    /// `[window_bg, card_bg, accent, text]` preview swatches.
    pub swatches: [(u8, u8, u8); 4],
}

/// Returns the 8 built-in themes (exact IDs and hex values shared with `rustma`).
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

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default()
}

pub fn data_home() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".local/share"))
}

pub fn custom_themes_dir() -> PathBuf {
    data_home().join("rustma").join("themes")
}

fn kde_scheme_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![data_home().join("color-schemes")];
    let system = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    for d in system.split(':').filter(|d| !d.is_empty()) {
        let candidate = Path::new(d).join("color-schemes");
        if !dirs.contains(&candidate) {
            dirs.push(candidate);
        }
    }
    let fallback = PathBuf::from("/usr/share/color-schemes");
    if !dirs.contains(&fallback) {
        dirs.push(fallback);
    }
    dirs
}

pub fn parse_hex_rgb(hex: &str) -> Option<(u8, u8, u8)> {
    let s = hex.trim().strip_prefix('#').unwrap_or(hex.trim());
    if s.len() == 6 {
        let r = u8::from_str_radix(&s[0..2], 16).ok()?;
        let g = u8::from_str_radix(&s[2..4], 16).ok()?;
        let b = u8::from_str_radix(&s[4..6], 16).ok()?;
        Some((r, g, b))
    } else if s.len() == 8 {
        // #RRGGBBAA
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

pub fn sanitize_id(raw: &str) -> String {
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
    pub fn to_json_string(&self) -> String {
        let obj = json!({
            "id": self.id,
            "name": self.name,
            "author": self.author,
            "is_light": self.is_light,
            "window_bg": self.window_bg,
            "card_bg": self.card_bg,
            "field_bg": self.field_bg,
            "header_bg": self.header_bg,
            "border": self.border,
            "divider": self.divider,
            "text": self.text,
            "secondary_text": self.secondary_text,
            "accent": self.accent,
            "accent_pressed": self.accent_pressed,
            "positive": self.positive,
            "warning": self.warning,
            "negative": self.negative,
        });
        serde_json::to_string_pretty(&obj).unwrap_or_else(|_| obj.to_string())
    }

    pub fn from_json_str(text: &str, fallback_id: Option<&str>) -> Result<Self, String> {
        let v: Value = serde_json::from_str(text).map_err(|e| format!("invalid JSON: {e}"))?;
        let obj = v.as_object().ok_or_else(|| "theme JSON must be an object".to_string())?;

        let str_field = |key: &str| -> Option<String> {
            obj.get(key)
                .and_then(Value::as_str)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        };
        let req_hex = |key: &str| -> Result<String, String> {
            let raw = str_field(key).ok_or_else(|| format!("missing required color '{key}'"))?;
            let rgb = parse_hex_rgb(&raw).ok_or_else(|| format!("invalid hex color for '{key}': {raw}"))?;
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

        let default_card_rgb = mix_rgb(win_rgb, if is_light { (255, 255, 255) } else { text_rgb }, 0.06);
        let card_bg = opt_hex("card_bg", &format_hex(default_card_rgb));
        let card_rgb = parse_hex_rgb(&card_bg).unwrap_or(default_card_rgb);
        let field_bg = opt_hex(
            "field_bg",
            &format_hex(mix_rgb(card_rgb, if is_light { (255, 255, 255) } else { text_rgb }, 0.06)),
        );
        let header_bg = opt_hex("header_bg", &card_bg);
        let border = opt_hex("border", &format_hex(mix_rgb(win_rgb, text_rgb, 0.22)));
        let divider = opt_hex("divider", &format_hex(mix_rgb(win_rgb, text_rgb, 0.14)));
        let secondary_text = opt_hex("secondary_text", &format_hex(mix_rgb(text_rgb, win_rgb, 0.35)));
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

    pub fn swatches(&self) -> [(u8, u8, u8); 4] {
        [
            parse_hex_rgb(&self.window_bg).unwrap_or((27, 30, 32)),
            parse_hex_rgb(&self.card_bg).unwrap_or((35, 38, 41)),
            parse_hex_rgb(&self.accent).unwrap_or((61, 174, 233)),
            parse_hex_rgb(&self.text).unwrap_or((252, 252, 252)),
        ]
    }
}

/// Parses a KDE `.colors` INI file into a `ThemeDef`.
///
/// Supports `[General] Name=...`, `[Colors:Window]`, `[Colors:View]`,
/// `[Colors:Button]`, `[Colors:Header]`, `[Colors:Selection]`, and `R,G,B`
/// triplets (with optional 4th alpha value). Automatically determines
/// `is_light` from window background luminance.
pub fn parse_kde_colors(text: &str, fallback_stem: &str) -> Result<ThemeDef, String> {
    let mut ini = Ini::new();
    parse_ini(text, &mut ini);

    let has_colors = ini.keys().any(|(g, _)| {
        matches!(
            g.as_str(),
            "Colors:Window" | "Colors:View" | "Colors:Button" | "Colors:Selection"
        )
    });
    if !has_colors {
        return Err("file does not contain KDE [Colors:*] sections".into());
    }

    let get_rgb = |group: &str, key: &str| ini_rgb(&ini, group, key);

    let win_rgb = get_rgb("Colors:Window", "BackgroundNormal")
        .or_else(|| get_rgb("Colors:View", "BackgroundNormal"))
        .ok_or_else(|| "missing [Colors:Window] BackgroundNormal".to_string())?;
    let is_light = luminance(win_rgb) >= 140.0;

    let text_rgb = get_rgb("Colors:Window", "ForegroundNormal")
        .or_else(|| get_rgb("Colors:View", "ForegroundNormal"))
        .unwrap_or(if is_light { (35, 38, 41) } else { (252, 252, 252) });

    let view_bg = get_rgb("Colors:View", "BackgroundNormal");
    let win_alt = get_rgb("Colors:Window", "BackgroundAlternate");
    let card_rgb = match view_bg {
        Some(v) if v != win_rgb => v,
        _ => match win_alt {
            Some(a) if a != win_rgb => a,
            _ => mix_rgb(win_rgb, if is_light { (255, 255, 255) } else { text_rgb }, 0.05),
        },
    };

    let field_rgb = get_rgb("Colors:Button", "BackgroundNormal").unwrap_or_else(|| {
        mix_rgb(card_rgb, if is_light { (255, 255, 255) } else { text_rgb }, 0.05)
    });

    let header_rgb = get_rgb("Colors:Header", "BackgroundNormal")
        .or_else(|| get_rgb("Colors:Window", "BackgroundAlternate"))
        .unwrap_or(win_rgb);

    let secondary_rgb = get_rgb("Colors:Window", "ForegroundInactive")
        .or_else(|| get_rgb("Colors:View", "ForegroundInactive"))
        .unwrap_or_else(|| mix_rgb(text_rgb, win_rgb, 0.36));

    let accent_rgb = get_rgb("Colors:Selection", "BackgroundNormal")
        .or_else(|| get_rgb("Colors:Window", "DecorationFocus"))
        .or_else(|| get_rgb("Colors:Button", "DecorationFocus"))
        .unwrap_or((61, 174, 233));

    let accent_pressed_rgb = darken_rgb(accent_rgb, 0.20);

    let positive_rgb = get_rgb("Colors:Window", "ForegroundPositive")
        .or_else(|| get_rgb("Colors:View", "ForegroundPositive"))
        .unwrap_or((39, 174, 96));

    let warning_rgb = get_rgb("Colors:Window", "ForegroundNeutral")
        .or_else(|| get_rgb("Colors:View", "ForegroundNeutral"))
        .unwrap_or(if is_light { (246, 116, 0) } else { (253, 188, 75) });

    let negative_rgb = get_rgb("Colors:Window", "ForegroundNegative")
        .or_else(|| get_rgb("Colors:View", "ForegroundNegative"))
        .unwrap_or((218, 68, 83));

    let border_rgb = mix_rgb(win_rgb, text_rgb, if is_light { 0.22 } else { 0.18 });
    let divider_rgb = mix_rgb(win_rgb, text_rgb, if is_light { 0.14 } else { 0.12 });

    let name = ini
        .get(&("General".to_owned(), "Name".to_owned()))
        .cloned()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            if fallback_stem.is_empty() {
                "Imported KDE Scheme".into()
            } else {
                fallback_stem.to_string()
            }
        });

    let raw_id = if fallback_stem.is_empty() || fallback_stem.eq_ignore_ascii_case("colors") {
        name.as_str()
    } else {
        fallback_stem
    };
    let mut id = sanitize_id(raw_id);
    if builtin_themes().iter().any(|b| b.id == id) {
        id = format!("kde-{id}");
    }

    Ok(ThemeDef {
        id,
        name,
        author: "KDE Color Scheme".into(),
        is_light,
        window_bg: format_hex(win_rgb),
        card_bg: format_hex(card_rgb),
        field_bg: format_hex(field_rgb),
        header_bg: format_hex(header_rgb),
        border: format_hex(border_rgb),
        divider: format_hex(divider_rgb),
        text: format_hex(text_rgb),
        secondary_text: format_hex(secondary_rgb),
        accent: format_hex(accent_rgb),
        accent_pressed: format_hex(accent_pressed_rgb),
        positive: format_hex(positive_rgb),
        warning: format_hex(warning_rgb),
        negative: format_hex(negative_rgb),
        builtin: false,
    })
}

/// Active theme ID from `~/.config/plasmamobilerc` `[Theme]` `activeTheme`.
pub fn active_theme_id() -> String {
    config::read_value("Theme", "activeTheme")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_THEME_ID.to_string())
}

/// Auto-apply imported themes preference from `~/.config/plasmamobilerc`.
pub fn auto_apply_imported() -> bool {
    config::read_bool("Theme", "autoApplyImported", true)
}

pub fn set_auto_apply_imported(enabled: bool) {
    config::write_bool("Theme", "autoApplyImported", enabled);
}

/// Loads all custom themes from `~/.local/share/rustma/themes/*.json`.
pub fn custom_themes() -> Vec<ThemeDef> {
    let dir = custom_themes_dir();
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("json"))
        .collect();
    files.sort();

    let builtin_ids: Vec<String> = builtin_themes().into_iter().map(|t| t.id).collect();
    let mut out = Vec::new();
    for file in files {
        let stem = file
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        if stem.ends_with("-export") {
            continue;
        }
        let Ok(text) = fs::read_to_string(&file) else {
            continue;
        };
        if let Ok(mut theme) = ThemeDef::from_json_str(&text, Some(&stem)) {
            theme.builtin = false;
            if !builtin_ids.contains(&theme.id) && !out.iter().any(|t: &ThemeDef| t.id == theme.id) {
                out.push(theme);
            }
        }
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}

/// Returns all themes: the 8 built-in themes in canonical order followed by custom themes.
pub fn list_themes() -> Vec<ThemeDef> {
    let mut themes = builtin_themes();
    themes.extend(custom_themes());
    themes
}

/// Resolves the currently active `ThemeDef` (falls back to `breeze-dark`).
pub fn active_theme() -> ThemeDef {
    let id = active_theme_id();
    let all = list_themes();
    all.into_iter()
        .find(|t| t.id == id)
        .unwrap_or_else(|| builtin_themes().into_iter().next().unwrap())
}

/// Sets `id` as the active theme in `~/.config/plasmamobilerc` `[Theme] activeTheme`.
pub fn set_active_theme(id: &str) -> Result<ThemeDef, String> {
    let found = list_themes()
        .into_iter()
        .find(|t| t.id == id)
        .ok_or_else(|| format!("Theme '{id}' not found"))?;
    if !config::write_value("Theme", "activeTheme", &found.id) {
        return Err("Failed to write plasmamobilerc".into());
    }
    Ok(found)
}

/// Persists a custom `ThemeDef` to `~/.local/share/rustma/themes/<id>.json`.
pub fn save_custom_theme(theme: &ThemeDef) -> Result<PathBuf, String> {
    let dir = custom_themes_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let target = dir.join(format!("{}.json", theme.id));
    fs::write(&target, theme.to_json_string())
        .map_err(|e| format!("cannot write {}: {e}", target.display()))?;
    Ok(target)
}

/// Imports a `.json` Rustma theme or a KDE `.colors` file into `~/.local/share/rustma/themes/<id>.json`.
pub fn import_theme_file(path: &Path) -> Result<ThemeDef, String> {
    let expanded = expand_tilde(path);
    if !expanded.is_file() {
        return Err(format!("File not found: {}", expanded.display()));
    }
    let text = fs::read_to_string(&expanded)
        .map_err(|e| format!("Could not read {}: {e}", expanded.display()))?;
    let stem = expanded
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = expanded
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();

    let mut theme = if ext == "json" || text.trim_start().starts_with('{') {
        ThemeDef::from_json_str(&text, Some(&stem))?
    } else if ext == "colors" || text.contains("[Colors:") {
        parse_kde_colors(&text, &stem)?
    } else {
        return Err("Unsupported file format (expected .json or KDE .colors)".into());
    };

    if builtin_themes().iter().any(|b| b.id == theme.id) {
        theme.id = format!("custom-{}", theme.id);
    }
    theme.builtin = false;
    save_custom_theme(&theme)?;
    Ok(theme)
}

/// Exports the active theme to `~/.local/share/rustma/themes/<id>-export.json`.
pub fn export_current_theme() -> Result<PathBuf, String> {
    let theme = active_theme();
    let dir = custom_themes_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let target = dir.join(format!("{}-export.json", theme.id));
    fs::write(&target, theme.to_json_string())
        .map_err(|e| format!("cannot write {}: {e}", target.display()))?;
    Ok(target)
}

/// Deletes a custom imported theme (built-in themes cannot be deleted).
/// If the deleted theme was active, switches back to `breeze-dark`.
pub fn delete_custom_theme(id: &str) -> Result<String, String> {
    if builtin_themes().iter().any(|b| b.id == id) {
        return Err("Built-in themes cannot be deleted".into());
    }
    let dir = custom_themes_dir();
    let direct = dir.join(format!("{id}.json"));
    let mut removed = false;
    if direct.is_file() {
        fs::remove_file(&direct).map_err(|e| format!("Could not delete theme: {e}"))?;
        removed = true;
    } else if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            if let Ok(txt) = fs::read_to_string(&p) {
                if let Ok(t) = ThemeDef::from_json_str(&txt, None) {
                    if t.id == id {
                        fs::remove_file(&p).map_err(|e| format!("Could not delete theme: {e}"))?;
                        removed = true;
                        break;
                    }
                }
            }
        }
    }
    if !removed {
        return Err(format!("Custom theme '{id}' not found"));
    }
    if active_theme_id() == id {
        let _ = set_active_theme(DEFAULT_THEME_ID);
    }
    Ok(format!("Deleted custom theme '{id}'"))
}

/// Scans `/usr/share/color-schemes/*.colors` and `~/.local/share/color-schemes/*.colors`
/// so the user can import any installed KDE Plasma color scheme in 1 tap.
pub fn list_discovered_kde_schemes() -> Vec<DiscoveredKdeScheme> {
    let mut out: Vec<DiscoveredKdeScheme> = Vec::new();
    for dir in kde_scheme_dirs() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        let mut files: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("colors"))
            .collect();
        files.sort();
        for file in files {
            let Some(stem) = file.file_stem().map(|s| s.to_string_lossy().into_owned()) else {
                continue;
            };
            if out.iter().any(|s| s.id.eq_ignore_ascii_case(&stem)) {
                continue;
            }
            let Ok(text) = fs::read_to_string(&file) else {
                continue;
            };
            let Ok(parsed) = parse_kde_colors(&text, &stem) else {
                continue;
            };
            out.push(DiscoveredKdeScheme {
                id: stem,
                name: parsed.name.clone(),
                path: file,
                is_light: parsed.is_light,
                swatches: parsed.swatches(),
            });
        }
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}

fn expand_tilde(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    if let Some(rest) = raw.strip_prefix("~/") {
        home().join(rest)
    } else if raw == "~" {
        home()
    } else {
        path.to_path_buf()
    }
}

/// CLI `--import` helper: imports a `.json` theme, `.colors` scheme, folder, or archive.
pub fn import(path: &Path) -> Result<Vec<String>, String> {
    let expanded = expand_tilde(path);
    let mut notes = Vec::new();
    if expanded.is_dir() {
        import_dir(&expanded, 0, &mut notes);
    } else {
        let ext = expanded
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if ext == "json" || ext == "colors" {
            let theme = import_theme_file(&expanded)?;
            notes.push(format!("theme {}", theme.name));
        } else {
            let tmp = std::env::temp_dir().join(format!("plasma-settings-import-{}", std::process::id()));
            let _ = fs::remove_dir_all(&tmp);
            fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
            let status = if ext == "zip" {
                Command::new("unzip")
                    .arg("-q")
                    .arg("-o")
                    .arg(&expanded)
                    .arg("-d")
                    .arg(&tmp)
                    .status()
            } else {
                Command::new("bsdtar")
                    .arg("-xf")
                    .arg(&expanded)
                    .arg("-C")
                    .arg(&tmp)
                    .status()
            };
            if !status.map(|s| s.success()).unwrap_or(false) {
                let _ = fs::remove_dir_all(&tmp);
                return Err("could not unpack the archive".into());
            }
            import_dir(&tmp, 0, &mut notes);
            let _ = fs::remove_dir_all(&tmp);
        }
    }
    if notes.is_empty() {
        Err("nothing importable found (.json themes, .colors schemes, icon themes)".into())
    } else {
        Ok(notes)
    }
}

fn import_dir(dir: &Path, depth: u32, notes: &mut Vec<String>) {
    if depth > 5 {
        return;
    }
    if dir.join("index.theme").is_file() {
        if let Ok(text) = fs::read_to_string(dir.join("index.theme")) {
            if text.contains("[Icon Theme]") {
                if let Some(name) = dir.file_name() {
                    let icons_dir = data_home().join("icons");
                    let _ = fs::create_dir_all(&icons_dir);
                    if Command::new("cp")
                        .arg("-r")
                        .arg(dir)
                        .arg(&icons_dir)
                        .status()
                        .map(|s| s.success())
                        .unwrap_or(false)
                    {
                        notes.push(format!("icon theme {}", name.to_string_lossy()));
                    }
                    return;
                }
            }
        }
    }
    let lnf = dir.join("contents/colors");
    if lnf.is_file() {
        if let Ok(text) = fs::read_to_string(&lnf) {
            let name = dir
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if let Ok(theme) = parse_kde_colors(&text, &name) {
                if save_custom_theme(&theme).is_ok() {
                    notes.push(format!("theme {}", theme.name));
                }
            }
        }
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            import_dir(&path, depth + 1, notes);
        } else if matches!(
            path.extension().and_then(|e| e.to_str()),
            Some("colors") | Some("json")
        ) {
            if let Ok(theme) = import_theme_file(&path) {
                notes.push(format!("theme {}", theme.name));
            }
        }
    }
}

/// Native file chooser (kdialog or zenity); `None` if cancelled or unavailable.
pub fn pick(folder: bool) -> Option<PathBuf> {
    let output = if which("kdialog") {
        let mut cmd = Command::new("kdialog");
        if folder {
            cmd.arg("--getexistingdirectory").arg(home());
        } else {
            cmd.arg("--getopenfilename")
                .arg(home())
                .arg("*.json *.colors *.zip *.tar.gz *.tgz *.tar.xz *.tar.zst|Rustma & KDE Themes");
        }
        cmd.output().ok()?
    } else if which("zenity") {
        let mut cmd = Command::new("zenity");
        cmd.arg("--file-selection").arg("--title=Import Theme (.json / .colors)");
        if folder {
            cmd.arg("--directory");
        }
        cmd.output().ok()?
    } else {
        return None;
    };
    let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (!text.is_empty()).then(|| PathBuf::from(text))
}

fn which(tool: &str) -> bool {
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|dir| dir.join(tool).is_file()))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_themes_match_spec() {
        let list = builtin_themes();
        assert_eq!(list.len(), 8);
        let ids: Vec<&str> = list.iter().map(|t| t.id.as_str()).collect();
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
        assert!(!list[0].is_light);
        assert!(list[1].is_light);
        assert!(list[7].is_light);
        for t in &list {
            assert!(parse_hex_rgb(&t.window_bg).is_some(), "window_bg in {}", t.id);
            assert!(parse_hex_rgb(&t.card_bg).is_some(), "card_bg in {}", t.id);
            assert!(parse_hex_rgb(&t.accent).is_some(), "accent in {}", t.id);
            assert!(parse_hex_rgb(&t.text).is_some(), "text in {}", t.id);
        }
    }

    #[test]
    fn json_theme_roundtrip() {
        let original = builtin_themes()
            .into_iter()
            .find(|t| t.id == "catppuccin-mocha")
            .unwrap();
        let serialized = original.to_json_string();
        let mut parsed = ThemeDef::from_json_str(&serialized, None).expect("roundtrip JSON");
        parsed.builtin = true;
        assert_eq!(parsed, original);
    }

    #[test]
    fn parse_kde_dark_and_light_colors_with_optional_alpha() {
        let dark_sample = r#"
[General]
Name=Midnight Custom

[Colors:Window]
BackgroundNormal=24,26,32,255
BackgroundAlternate=32,35,44
ForegroundNormal=240,242,248
ForegroundInactive=150,158,172
ForegroundPositive=46,204,113
ForegroundNeutral=241,196,15
ForegroundNegative=231,76,60

[Colors:Button]
BackgroundNormal=42,46,56

[Colors:Selection]
BackgroundNormal=137,180,250,255
"#;
        let dark = parse_kde_colors(dark_sample, "MidnightCustom").expect("parse dark .colors");
        assert_eq!(dark.name, "Midnight Custom");
        assert!(!dark.is_light);
        assert_eq!(dark.window_bg, "#181a20");
        assert_eq!(dark.card_bg, "#20232c");
        assert_eq!(dark.field_bg, "#2a2e38");
        assert_eq!(dark.accent, "#89b4fa");
        assert_eq!(dark.text, "#f0f2f8");

        let light_sample = r#"
[General]
Name=Solar Paper

[Colors:Window]
BackgroundNormal=245,243,238
ForegroundNormal=34,36,40
ForegroundInactive=100,104,110

[Colors:View]
BackgroundNormal=255,255,255

[Colors:Button]
BackgroundNormal=252,252,250

[Colors:Selection]
BackgroundNormal=41,128,185
"#;
        let light = parse_kde_colors(light_sample, "SolarPaper").expect("parse light .colors");
        assert_eq!(light.name, "Solar Paper");
        assert!(light.is_light);
        assert_eq!(light.window_bg, "#f5f3ee");
        assert_eq!(light.card_bg, "#ffffff");
        assert_eq!(light.field_bg, "#fcfcfa");
        assert_eq!(light.accent, "#2980b9");
    }
}
