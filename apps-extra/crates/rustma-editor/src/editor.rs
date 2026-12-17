// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Rustma Editor backend: KWin effects & physics, pixel-level shell geometry,
//! custom Theme Color Studio JSON generation, and preset export/import.
//!
//! Isolation guarantee: KWin settings are written ONLY to Rustma's isolated
//! runtime & persistent directories (`${XDG_RUNTIME_DIR:-/tmp}/rustma-kwin-config/kwinrc`
//! and `~/.config/rustma-kwin/kwinrc`), NEVER modifying the host desktop's `~/.config/kwinrc`.

use rustma_extra_common::theme::{format_hex, luminance, mix_rgb};
use rustma_extra_common::util::home_dir;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::thread;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutPreset {
    Classic,
    FloatingDock,
    Compact,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EditorState {
    // --- KWin Effects & Physics ---
    pub wobbly_windows: bool,
    pub wobbly_stiffness: i32,
    pub wobbly_drag: i32,
    pub wobbly_move: bool,
    pub wobbly_resize: bool,

    pub magic_lamp: bool,
    pub squash: bool,
    pub scale: bool,
    pub scale_duration: i32,
    pub scale_in: i32,
    pub scale_out: i32,
    pub animation_speed: i32,

    pub blur: bool,
    pub blur_strength: i32,
    pub blur_noise: i32,
    pub background_contrast: bool,
    pub translucency: bool,
    pub dim_inactive: bool,
    pub cube: bool,
    pub zoom: bool,

    // --- Pixel-Level Shell & Homescreen Geometry ---
    pub statusbar_height: i32,
    pub navbar_height: i32,
    pub pill_width: i32,
    pub pill_height: i32,
    pub dock_radius: i32,
    pub dock_margin_x: i32,
    pub dock_bottom_offset: i32,
    pub dock_opacity: i32,
    pub icon_size_px: i32,
    pub columns: i32,
    pub rows: i32,
    pub corner_radius: i32,
    pub qs_tile_radius: i32,
    pub recents_card_radius: i32,

    // --- Theme Color Studio ---
    pub theme_name: String,
    pub accent_rgb: [u8; 3],
    pub window_bg_rgb: [u8; 3],
    pub card_bg_rgb: [u8; 3],
    pub border_rgb: [u8; 3],
    pub text_rgb: [u8; 3],
    pub activate_saved_theme: bool,
}

impl Default for EditorState {
    fn default() -> Self {
        Self {
            // KWin Effects & Physics
            wobbly_windows: false,
            wobbly_stiffness: 10,
            wobbly_drag: 85,
            wobbly_move: true,
            wobbly_resize: true,

            magic_lamp: false,
            squash: true,
            scale: true,
            scale_duration: 240,
            scale_in: 82,
            scale_out: 72,
            animation_speed: 100,

            blur: true,
            blur_strength: 10,
            blur_noise: 0,
            background_contrast: true,
            translucency: false,
            dim_inactive: false,
            cube: false,
            zoom: false,

            // Pixel-Level Shell & Homescreen Geometry
            statusbar_height: 28,
            navbar_height: 24,
            pill_width: 110,
            pill_height: 4,
            dock_radius: 0,
            dock_margin_x: 0,
            dock_bottom_offset: 0,
            dock_opacity: 20,
            icon_size_px: 48,
            columns: 4,
            rows: 6,
            corner_radius: 12,
            qs_tile_radius: 12,
            recents_card_radius: 12,

            // Theme Color Studio (Breeze Dark defaults)
            theme_name: "My Breeze Studio".into(),
            accent_rgb: [0x3d, 0xae, 0xe9],
            window_bg_rgb: [0x1b, 0x1e, 0x20],
            card_bg_rgb: [0x23, 0x26, 0x29],
            border_rgb: [0x3e, 0x43, 0x49],
            text_rgb: [0xfc, 0xfc, 0xfc],
            activate_saved_theme: true,
        }
    }
}

impl EditorState {
    pub fn clamped(&self) -> Self {
        let mut s = self.clone();
        s.wobbly_stiffness = s.wobbly_stiffness.clamp(1, 100);
        s.wobbly_drag = s.wobbly_drag.clamp(1, 100);
        s.scale_duration = s.scale_duration.clamp(80, 600);
        s.scale_in = s.scale_in.clamp(50, 100);
        s.scale_out = s.scale_out.clamp(50, 100);
        s.animation_speed = s.animation_speed.clamp(25, 200);
        s.blur_strength = s.blur_strength.clamp(1, 15);
        s.blur_noise = s.blur_noise.clamp(0, 15);

        s.statusbar_height = s.statusbar_height.clamp(24, 44);
        s.navbar_height = s.navbar_height.clamp(16, 40);
        s.pill_width = s.pill_width.clamp(60, 180);
        s.pill_height = s.pill_height.clamp(2, 8);
        s.dock_radius = s.dock_radius.clamp(0, 28);
        s.dock_margin_x = s.dock_margin_x.clamp(0, 24);
        s.dock_bottom_offset = s.dock_bottom_offset.clamp(0, 36);
        s.dock_opacity = s.dock_opacity.clamp(0, 100);
        s.icon_size_px = s.icon_size_px.clamp(32, 64);
        s.columns = s.columns.clamp(3, 6);
        s.rows = s.rows.clamp(4, 8);
        s.corner_radius = s.corner_radius.clamp(0, 28);
        s.qs_tile_radius = s.qs_tile_radius.clamp(4, 24);
        s.recents_card_radius = s.recents_card_radius.clamp(4, 24);
        s
    }

    pub fn apply_layout_preset(&mut self, preset: LayoutPreset) {
        match preset {
            LayoutPreset::Classic => {
                self.statusbar_height = 28;
                self.navbar_height = 24;
                self.pill_width = 110;
                self.pill_height = 4;
                self.dock_radius = 0;
                self.dock_margin_x = 0;
                self.dock_bottom_offset = 0;
                self.dock_opacity = 20;
                self.icon_size_px = 48;
                self.columns = 4;
                self.rows = 6;
                self.corner_radius = 12;
                self.qs_tile_radius = 12;
                self.recents_card_radius = 12;
            }
            LayoutPreset::FloatingDock => {
                self.statusbar_height = 30;
                self.navbar_height = 22;
                self.pill_width = 128;
                self.pill_height = 5;
                self.dock_radius = 22;
                self.dock_margin_x = 14;
                self.dock_bottom_offset = 14;
                self.dock_opacity = 68;
                self.icon_size_px = 48;
                self.columns = 4;
                self.rows = 6;
                self.corner_radius = 16;
                self.qs_tile_radius = 16;
                self.recents_card_radius = 18;
            }
            LayoutPreset::Compact => {
                self.statusbar_height = 24;
                self.navbar_height = 18;
                self.pill_width = 88;
                self.pill_height = 3;
                self.dock_radius = 12;
                self.dock_margin_x = 8;
                self.dock_bottom_offset = 6;
                self.dock_opacity = 35;
                self.icon_size_px = 40;
                self.columns = 5;
                self.rows = 7;
                self.corner_radius = 8;
                self.qs_tile_radius = 10;
                self.recents_card_radius = 10;
            }
        }
    }

    /// Maps `animation_speed` (25..=200 where 100 = 1.0x) to KWin's discrete `[Compositing] AnimationSpeed` (1..=5).
    pub fn kwin_compositing_speed(&self) -> i32 {
        let s = self.animation_speed.clamp(25, 200);
        if s <= 40 {
            1
        } else if s <= 75 {
            2
        } else if s <= 125 {
            3
        } else if s <= 165 {
            4
        } else {
            5
        }
    }

    /// Maps `animation_speed` (25..=200 where 100 = 1.0x) to KDE's `[KDE] AnimationDurationFactor`.
    pub fn kde_duration_factor(&self) -> f32 {
        100.0 / self.animation_speed.clamp(25, 200) as f32
    }

    /// Returns the list of KWin effect plugin names and their desired enabled state.
    pub fn kwin_effect_states(&self) -> [(&'static str, bool); 10] {
        [
            ("wobblywindows", self.wobbly_windows),
            ("magiclamp", self.magic_lamp),
            ("squash", self.squash),
            ("scale", self.scale),
            ("blur", self.blur),
            ("contrast", self.background_contrast),
            ("translucency", self.translucency),
            ("diminactive", self.dim_inactive),
            ("cube", self.cube),
            ("zoom", self.zoom),
        ]
    }
}

// ---------------------------------------------------------------------------
// Paths (strictly isolated from host ~/.config/kwinrc)
// ---------------------------------------------------------------------------

pub fn host_config_home() -> PathBuf {
    std::env::var_os("RUSTMA_HOST_XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()))
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".config"))
}

pub fn data_home() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".local/share"))
}

pub fn plasmamobilerc_path() -> PathBuf {
    // Prefer XDG_CONFIG_HOME (matches rustma-extra-common & headless isolated tests),
    // falling back to ~/.config/plasmamobilerc.
    std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".config"))
        .join("plasmamobilerc")
}

pub fn runtime_kwin_dir() -> PathBuf {
    if let Some(override_dir) = std::env::var_os("RUSTMA_KWIN_CONFIG_DIR").filter(|v| !v.is_empty())
    {
        return PathBuf::from(override_dir);
    }
    std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/tmp"))
        .join("rustma-kwin-config")
}

pub fn persistent_kwin_dir() -> PathBuf {
    host_config_home().join("rustma-kwin")
}

pub fn custom_themes_dir() -> PathBuf {
    data_home().join("rustma").join("themes")
}

pub fn default_preset_path() -> PathBuf {
    data_home().join("rustma").join("editor-preset.json")
}

pub fn expand_tilde(raw: &str) -> PathBuf {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("~/") {
        home_dir().join(rest)
    } else if trimmed == "~" {
        home_dir()
    } else {
        PathBuf::from(trimmed)
    }
}

// ---------------------------------------------------------------------------
// INI Parsing & Updating for plasmamobilerc
// ---------------------------------------------------------------------------

type IniMap = HashMap<String, HashMap<String, String>>;

fn parse_ini(text: &str) -> IniMap {
    let mut map: IniMap = HashMap::new();
    let mut section = String::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        if let Some(name) = trimmed
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            section = name.trim().to_string();
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            map.entry(section.clone())
                .or_default()
                .insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    map
}

fn ini_get<'a>(ini: &'a IniMap, group: &str, keys: &[&str]) -> Option<&'a str> {
    let sec = ini.get(group)?;
    for k in keys {
        if let Some(val) = sec.get(*k) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return Some(trimmed);
            }
        }
    }
    None
}

fn parse_bool(raw: Option<&str>, default: bool) -> bool {
    match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("true") | Some("1") | Some("yes") => true,
        Some("false") | Some("0") | Some("no") => false,
        _ => default,
    }
}

fn parse_i32(raw: Option<&str>, default: i32) -> i32 {
    raw.and_then(|s| s.trim().trim_end_matches("px").parse::<i32>().ok())
        .unwrap_or(default)
}

fn parse_rgb_hex(raw: Option<&str>, default: [u8; 3]) -> [u8; 3] {
    raw.and_then(rustma_extra_common::theme::parse_hex_rgb)
        .map(|(r, g, b)| [r, g, b])
        .unwrap_or(default)
}

fn set_ini_key_in_lines(lines: &mut Vec<String>, group: &str, key: &str, value: &str) {
    let mut current = String::new();
    let mut section_start: Option<usize> = None;
    let mut section_end = lines.len();
    let mut key_index: Option<usize> = None;

    for (idx, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if let Some(name) = trimmed
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            if current == group {
                section_end = idx;
                break;
            }
            current = name.trim().to_string();
            if current == group {
                section_start = Some(idx);
            }
            continue;
        }
        if current == group {
            if let Some((k, _)) = trimmed.split_once('=') {
                if k.trim() == key {
                    key_index = Some(idx);
                    break;
                }
            }
        }
    }

    let new_line = format!("{key}={value}");
    if let Some(idx) = key_index {
        lines[idx] = new_line;
    } else if let Some(start) = section_start {
        let mut insert_at = section_end;
        while insert_at > start + 1 && lines[insert_at - 1].trim().is_empty() {
            insert_at -= 1;
        }
        lines.insert(insert_at, new_line);
    } else {
        if !lines.is_empty() && !lines.last().is_none_or(|l| l.trim().is_empty()) {
            lines.push(String::new());
        }
        lines.push(format!("[{group}]"));
        lines.push(new_line);
    }
}

pub fn update_ini_file(path: &Path, entries: &[(&str, &str, String)]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
    }
    let original = fs::read_to_string(path).unwrap_or_default();
    let mut lines: Vec<String> = original.lines().map(str::to_string).collect();
    for (group, key, value) in entries {
        set_ini_key_in_lines(&mut lines, group, key, value);
    }
    let mut out = lines.join("\n");
    out.push('\n');
    fs::write(path, out).map_err(|e| format!("failed to write {}: {e}", path.display()))
}

pub fn load_state_from_rc(path: &Path) -> EditorState {
    let Ok(text) = fs::read_to_string(path) else {
        return EditorState::default();
    };
    let ini = parse_ini(&text);
    let d = EditorState::default();

    let state = EditorState {
        // KWin Effects & Physics
        wobbly_windows: parse_bool(
            ini_get(&ini, "Editor", &["wobbly_windows", "wobblyWindows"]),
            d.wobbly_windows,
        ),
        wobbly_stiffness: parse_i32(
            ini_get(&ini, "Editor", &["wobbly_stiffness", "wobblyStiffness"]),
            d.wobbly_stiffness,
        ),
        wobbly_drag: parse_i32(
            ini_get(&ini, "Editor", &["wobbly_drag", "wobblyDrag"]),
            d.wobbly_drag,
        ),
        wobbly_move: parse_bool(
            ini_get(&ini, "Editor", &["wobbly_move", "wobblyMove"]),
            d.wobbly_move,
        ),
        wobbly_resize: parse_bool(
            ini_get(&ini, "Editor", &["wobbly_resize", "wobblyResize"]),
            d.wobbly_resize,
        ),
        magic_lamp: parse_bool(
            ini_get(&ini, "Editor", &["magic_lamp", "magicLamp"]),
            d.magic_lamp,
        ),
        squash: parse_bool(ini_get(&ini, "Editor", &["squash"]), d.squash),
        scale: parse_bool(ini_get(&ini, "Editor", &["scale"]), d.scale),
        scale_duration: parse_i32(
            ini_get(&ini, "Editor", &["scale_duration", "scaleDuration"]),
            d.scale_duration,
        ),
        scale_in: parse_i32(
            ini_get(&ini, "Editor", &["scale_in", "scaleIn"]),
            d.scale_in,
        ),
        scale_out: parse_i32(
            ini_get(&ini, "Editor", &["scale_out", "scaleOut"]),
            d.scale_out,
        ),
        animation_speed: parse_i32(
            ini_get(&ini, "Editor", &["animation_speed", "animationSpeed"]),
            d.animation_speed,
        ),
        blur: parse_bool(ini_get(&ini, "Editor", &["blur"]), d.blur),
        blur_strength: parse_i32(
            ini_get(&ini, "Editor", &["blur_strength", "blurStrength"]),
            d.blur_strength,
        ),
        blur_noise: parse_i32(
            ini_get(&ini, "Editor", &["blur_noise", "blurNoise"]),
            d.blur_noise,
        ),
        background_contrast: parse_bool(
            ini_get(
                &ini,
                "Editor",
                &["background_contrast", "backgroundContrast"],
            ),
            d.background_contrast,
        ),
        translucency: parse_bool(ini_get(&ini, "Editor", &["translucency"]), d.translucency),
        dim_inactive: parse_bool(
            ini_get(&ini, "Editor", &["dim_inactive", "dimInactive"]),
            d.dim_inactive,
        ),
        cube: parse_bool(ini_get(&ini, "Editor", &["cube"]), d.cube),
        zoom: parse_bool(ini_get(&ini, "Editor", &["zoom"]), d.zoom),

        // Shell & Homescreen Geometry
        statusbar_height: parse_i32(
            ini_get(&ini, "Editor", &["statusbar_height", "statusbarHeight"])
                .or_else(|| ini_get(&ini, "StatusBar", &["height"])),
            d.statusbar_height,
        ),
        navbar_height: parse_i32(
            ini_get(&ini, "Editor", &["navbar_height", "navbarHeight"]),
            d.navbar_height,
        ),
        pill_width: parse_i32(
            ini_get(&ini, "Editor", &["pill_width", "pillWidth"]),
            d.pill_width,
        ),
        pill_height: parse_i32(
            ini_get(&ini, "Editor", &["pill_height", "pillHeight"]),
            d.pill_height,
        ),
        dock_radius: parse_i32(
            ini_get(&ini, "Editor", &["dock_radius", "dockRadius"]),
            d.dock_radius,
        ),
        dock_margin_x: parse_i32(
            ini_get(&ini, "Editor", &["dock_margin_x", "dockMarginX"]),
            d.dock_margin_x,
        ),
        dock_bottom_offset: parse_i32(
            ini_get(
                &ini,
                "Editor",
                &["dock_bottom_offset", "dockBottomOffset"],
            ),
            d.dock_bottom_offset,
        ),
        dock_opacity: parse_i32(
            ini_get(&ini, "Editor", &["dock_opacity", "dockOpacity"]),
            d.dock_opacity,
        ),
        icon_size_px: parse_i32(
            ini_get(&ini, "Editor", &["icon_size_px", "iconSizePx"]),
            d.icon_size_px,
        ),
        columns: parse_i32(
            ini_get(&ini, "Editor", &["columns"])
                .or_else(|| ini_get(&ini, "Folio", &["columns", "homeScreenColumns"])),
            d.columns,
        ),
        rows: parse_i32(
            ini_get(&ini, "Editor", &["rows"])
                .or_else(|| ini_get(&ini, "Folio", &["rows", "homeScreenRows"])),
            d.rows,
        ),
        corner_radius: parse_i32(
            ini_get(&ini, "Editor", &["corner_radius", "cornerRadius"])
                .or_else(|| ini_get(&ini, "Settings", &["CornerRadius"])),
            d.corner_radius,
        ),
        qs_tile_radius: parse_i32(
            ini_get(&ini, "Editor", &["qs_tile_radius", "qsTileRadius"]),
            d.qs_tile_radius,
        ),
        recents_card_radius: parse_i32(
            ini_get(
                &ini,
                "Editor",
                &["recents_card_radius", "recentsCardRadius"],
            ),
            d.recents_card_radius,
        ),

        // Theme Studio
        theme_name: ini_get(&ini, "Editor", &["theme_name", "themeName"])
            .map(str::to_string)
            .unwrap_or(d.theme_name),
        accent_rgb: parse_rgb_hex(ini_get(&ini, "Editor", &["studio_accent"]), d.accent_rgb),
        window_bg_rgb: parse_rgb_hex(
            ini_get(&ini, "Editor", &["studio_window_bg"]),
            d.window_bg_rgb,
        ),
        card_bg_rgb: parse_rgb_hex(ini_get(&ini, "Editor", &["studio_card_bg"]), d.card_bg_rgb),
        border_rgb: parse_rgb_hex(ini_get(&ini, "Editor", &["studio_border"]), d.border_rgb),
        text_rgb: parse_rgb_hex(ini_get(&ini, "Editor", &["studio_text"]), d.text_rgb),
        activate_saved_theme: parse_bool(
            ini_get(&ini, "Editor", &["activate_saved_theme"]),
            d.activate_saved_theme,
        ),
    };

    state.clamped()
}

pub fn save_state_to_rc(path: &Path, raw_state: &EditorState) -> Result<(), String> {
    let s = raw_state.clamped();
    let b = |v: bool| if v { "true" } else { "false" }.to_string();
    let hex = |rgb: [u8; 3]| format_hex((rgb[0], rgb[1], rgb[2]));

    let entries: Vec<(&str, &str, String)> = vec![
        // [Editor] KWin Effects & Physics
        ("Editor", "wobbly_windows", b(s.wobbly_windows)),
        ("Editor", "wobbly_stiffness", s.wobbly_stiffness.to_string()),
        ("Editor", "wobbly_drag", s.wobbly_drag.to_string()),
        ("Editor", "wobbly_move", b(s.wobbly_move)),
        ("Editor", "wobbly_resize", b(s.wobbly_resize)),
        ("Editor", "magic_lamp", b(s.magic_lamp)),
        ("Editor", "squash", b(s.squash)),
        ("Editor", "scale", b(s.scale)),
        ("Editor", "scale_duration", s.scale_duration.to_string()),
        ("Editor", "scale_in", s.scale_in.to_string()),
        ("Editor", "scale_out", s.scale_out.to_string()),
        ("Editor", "animation_speed", s.animation_speed.to_string()),
        ("Editor", "blur", b(s.blur)),
        ("Editor", "blur_strength", s.blur_strength.to_string()),
        ("Editor", "blur_noise", s.blur_noise.to_string()),
        ("Editor", "background_contrast", b(s.background_contrast)),
        ("Editor", "translucency", b(s.translucency)),
        ("Editor", "dim_inactive", b(s.dim_inactive)),
        ("Editor", "cube", b(s.cube)),
        ("Editor", "zoom", b(s.zoom)),
        // [Editor] Pixel-Level Shell & Homescreen Geometry
        ("Editor", "statusbar_height", s.statusbar_height.to_string()),
        ("Editor", "navbar_height", s.navbar_height.to_string()),
        ("Editor", "pill_width", s.pill_width.to_string()),
        ("Editor", "pill_height", s.pill_height.to_string()),
        ("Editor", "dock_radius", s.dock_radius.to_string()),
        ("Editor", "dock_margin_x", s.dock_margin_x.to_string()),
        (
            "Editor",
            "dock_bottom_offset",
            s.dock_bottom_offset.to_string(),
        ),
        ("Editor", "dock_opacity", s.dock_opacity.to_string()),
        ("Editor", "icon_size_px", s.icon_size_px.to_string()),
        ("Editor", "columns", s.columns.to_string()),
        ("Editor", "rows", s.rows.to_string()),
        ("Editor", "corner_radius", s.corner_radius.to_string()),
        ("Editor", "qs_tile_radius", s.qs_tile_radius.to_string()),
        (
            "Editor",
            "recents_card_radius",
            s.recents_card_radius.to_string(),
        ),
        // [Editor] Theme Color Studio state
        ("Editor", "theme_name", s.theme_name.clone()),
        ("Editor", "studio_accent", hex(s.accent_rgb)),
        ("Editor", "studio_window_bg", hex(s.window_bg_rgb)),
        ("Editor", "studio_card_bg", hex(s.card_bg_rgb)),
        ("Editor", "studio_border", hex(s.border_rgb)),
        ("Editor", "studio_text", hex(s.text_rgb)),
        (
            "Editor",
            "activate_saved_theme",
            b(s.activate_saved_theme),
        ),
        // Synchronize live shell groups ([StatusBar], [Folio], [Settings])
        ("StatusBar", "height", s.statusbar_height.to_string()),
        ("Folio", "columns", s.columns.to_string()),
        ("Folio", "rows", s.rows.to_string()),
        ("Folio", "homeScreenColumns", s.columns.to_string()),
        ("Folio", "homeScreenRows", s.rows.to_string()),
        ("Settings", "CornerRadius", s.corner_radius.to_string()),
    ];

    update_ini_file(path, &entries)
}

// ---------------------------------------------------------------------------
// Isolated KWin 6 Config Generation (NEVER touches host ~/.config/kwinrc)
// ---------------------------------------------------------------------------

pub fn render_kwinrc(raw_state: &EditorState) -> String {
    let s = raw_state.clamped();
    let b = |v: bool| if v { "true" } else { "false" };
    let scale_in = format!("{:.2}", s.scale_in as f32 / 100.0);
    let scale_out = format!("{:.2}", s.scale_out as f32 / 100.0);

    format!(
        "\
[Compositing]
AnimationSpeed={speed}

[Plugins]
wobblywindowsEnabled={wobbly}
magiclampEnabled={magic_lamp}
squashEnabled={squash}
scaleEnabled={scale}
blurEnabled={blur}
contrastEnabled={contrast}
translucencyEnabled={translucency}
diminactiveEnabled={dim_inactive}
cubeEnabled={cube}
zoomEnabled={zoom}
fadeEnabled=true
fadingpopupsEnabled=true
slidingpopupsEnabled=true
maximizeEnabled=true
slideEnabled=true

[Effect-wobblywindows]
Stiffness={stiffness}
Drag={drag}
MoveWobble={wobbly_move}
ResizeWobble={wobbly_resize}

[Effect-scale]
Duration={scale_duration}
InScale={scale_in}
OutScale={scale_out}

[Effect-squash]
Duration={scale_duration}

[Effect-blur]
BlurStrength={blur_strength}
NoiseStrength={blur_noise}
",
        speed = s.kwin_compositing_speed(),
        wobbly = b(s.wobbly_windows),
        magic_lamp = b(s.magic_lamp),
        squash = b(s.squash),
        scale = b(s.scale),
        blur = b(s.blur),
        contrast = b(s.background_contrast),
        translucency = b(s.translucency),
        dim_inactive = b(s.dim_inactive),
        cube = b(s.cube),
        zoom = b(s.zoom),
        stiffness = s.wobbly_stiffness,
        drag = s.wobbly_drag,
        wobbly_move = b(s.wobbly_move),
        wobbly_resize = b(s.wobbly_resize),
        scale_duration = s.scale_duration,
        scale_in = scale_in,
        scale_out = scale_out,
        blur_strength = s.blur_strength,
        blur_noise = s.blur_noise,
    )
}

pub fn render_kdeglobals(raw_state: &EditorState) -> String {
    let s = raw_state.clamped();
    format!(
        "[KDE]\nAnimationDurationFactor={:.2}\n",
        s.kde_duration_factor()
    )
}

pub fn write_kwin_configs_to(dir: &Path, state: &EditorState) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("failed to create {}: {e}", dir.display()))?;
    fs::write(dir.join("kwinrc"), render_kwinrc(state))
        .map_err(|e| format!("failed to write kwinrc in {}: {e}", dir.display()))?;
    fs::write(dir.join("kdeglobals"), render_kdeglobals(state))
        .map_err(|e| format!("failed to write kdeglobals in {}: {e}", dir.display()))?;
    Ok(())
}

/// Writes Rustma's isolated KWin configuration to BOTH runtime and persistent Rustma KWin dirs.
pub fn write_isolated_kwin_configs(state: &EditorState) -> Result<(), String> {
    write_kwin_configs_to(&runtime_kwin_dir(), state)?;
    write_kwin_configs_to(&persistent_kwin_dir(), state)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Live KWin D-Bus Applier (background worker thread, non-blocking)
// ---------------------------------------------------------------------------

pub struct KWinApplier {
    tx: Sender<EditorState>,
}

impl KWinApplier {
    pub fn spawn() -> Self {
        let (tx, rx) = mpsc::channel::<EditorState>();
        thread::spawn(move || {
            while let Ok(mut latest) = rx.recv() {
                // Coalesce rapid bursts so only the final state hits D-Bus.
                while let Ok(newer) = rx.try_recv() {
                    latest = newer;
                }
                if std::env::var_os("RUSTMA_HEADLESS").is_some() {
                    continue;
                }
                let _ = apply_kwin_dbus_live(&latest);
            }
        });
        Self { tx }
    }

    pub fn apply_async(&self, state: &EditorState) {
        let _ = self.tx.send(state.clamped());
    }
}

fn apply_kwin_dbus_live(state: &EditorState) -> Result<(), String> {
    let conn = zbus::blocking::Connection::session()
        .map_err(|e| format!("D-Bus session unavailable: {e}"))?;

    for (effect_name, enabled) in state.kwin_effect_states() {
        let method = if enabled { "loadEffect" } else { "unloadEffect" };
        let _ = conn.call_method(
            Some("org.kde.KWin"),
            "/Effects",
            Some("org.kde.kwin.Effects"),
            method,
            &(effect_name,),
        );
    }

    conn.call_method(
        Some("org.kde.KWin"),
        "/KWin",
        Some("org.kde.KWin"),
        "reconfigure",
        &(),
    )
    .map_err(|e| format!("KWin reconfigure failed: {e}"))?;

    Ok(())
}

// ---------------------------------------------------------------------------
// Theme Color Studio JSON Export
// ---------------------------------------------------------------------------

pub fn slugify_theme_name(raw: &str) -> String {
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

fn darken((r, g, b): (u8, u8, u8), factor: f32) -> (u8, u8, u8) {
    let f = (1.0 - factor).clamp(0.0, 1.0);
    (
        (r as f32 * f).round().clamp(0.0, 255.0) as u8,
        (g as f32 * f).round().clamp(0.0, 255.0) as u8,
        (b as f32 * f).round().clamp(0.0, 255.0) as u8,
    )
}

pub fn build_custom_theme_json(state: &EditorState) -> (String, String) {
    let display_name = {
        let t = state.theme_name.trim();
        if t.is_empty() {
            "Custom Theme".to_string()
        } else {
            t.to_string()
        }
    };
    let slug = slugify_theme_name(&display_name);
    let win = (
        state.window_bg_rgb[0],
        state.window_bg_rgb[1],
        state.window_bg_rgb[2],
    );
    let card = (
        state.card_bg_rgb[0],
        state.card_bg_rgb[1],
        state.card_bg_rgb[2],
    );
    let border = (
        state.border_rgb[0],
        state.border_rgb[1],
        state.border_rgb[2],
    );
    let text = (state.text_rgb[0], state.text_rgb[1], state.text_rgb[2]);
    let accent = (
        state.accent_rgb[0],
        state.accent_rgb[1],
        state.accent_rgb[2],
    );

    let is_light = luminance(win) >= 140.0;
    let field = mix_rgb(card, if is_light { (255, 255, 255) } else { text }, 0.06);
    let divider = mix_rgb(win, border, 0.55);
    let secondary_text = mix_rgb(text, win, 0.35);
    let accent_pressed = darken(accent, 0.20);

    let val = serde_json::json!({
        "id": slug,
        "name": display_name,
        "author": "Rustma Editor",
        "is_light": is_light,
        "window_bg": format_hex(win),
        "card_bg": format_hex(card),
        "field_bg": format_hex(field),
        "header_bg": format_hex(card),
        "border": format_hex(border),
        "divider": format_hex(divider),
        "text": format_hex(text),
        "secondary_text": format_hex(secondary_text),
        "accent": format_hex(accent),
        "accent_pressed": format_hex(accent_pressed),
        "positive": "#27ae60",
        "warning": if is_light { "#f67400" } else { "#fdbc4b" },
        "negative": "#da4453",
    });

    let pretty = serde_json::to_string_pretty(&val).unwrap_or_else(|_| val.to_string());
    (slug, pretty)
}

pub fn save_custom_theme_to(
    themes_dir: &Path,
    rc_path: &Path,
    state: &EditorState,
) -> Result<(String, PathBuf), String> {
    let (slug, json) = build_custom_theme_json(state);
    fs::create_dir_all(themes_dir)
        .map_err(|e| format!("failed to create {}: {e}", themes_dir.display()))?;
    let out_path = themes_dir.join(format!("{slug}.json"));
    fs::write(&out_path, format!("{json}\n"))
        .map_err(|e| format!("failed to write {}: {e}", out_path.display()))?;

    if state.activate_saved_theme {
        update_ini_file(rc_path, &[("Theme", "activeTheme", slug.clone())])?;
    }
    Ok((slug, out_path))
}

// ---------------------------------------------------------------------------
// Preset Export / Import
// ---------------------------------------------------------------------------

pub fn export_preset_to(path: &Path, state: &EditorState) -> Result<PathBuf, String> {
    let clamped = state.clamped();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
    }
    let json = serde_json::to_string_pretty(&clamped)
        .map_err(|e| format!("failed to serialize preset: {e}"))?;
    fs::write(path, format!("{json}\n"))
        .map_err(|e| format!("failed to write {}: {e}", path.display()))?;
    Ok(path.to_path_buf())
}

pub fn import_preset_from(path: &Path) -> Result<EditorState, String> {
    let raw = fs::read_to_string(path)
        .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    let parsed: EditorState =
        serde_json::from_str(&raw).map_err(|e| format!("invalid preset JSON: {e}"))?;
    Ok(parsed.clamped())
}

// ---------------------------------------------------------------------------
// Unit Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use rustma_extra_common::theme::ThemeDef;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn unique_temp_dir(label: &str) -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "rustma-editor-test-{}-{}-{n}",
            label,
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn editor_state_json_roundtrip_and_clamping() {
        let mut st = EditorState::default();
        st.wobbly_windows = true;
        st.wobbly_stiffness = 22;
        st.wobbly_drag = 78;
        st.magic_lamp = true;
        st.blur_strength = 13;
        st.blur_noise = 4;
        st.animation_speed = 150;
        st.statusbar_height = 34;
        st.navbar_height = 28;
        st.pill_width = 140;
        st.pill_height = 6;
        st.dock_radius = 20;
        st.dock_margin_x = 12;
        st.dock_bottom_offset = 16;
        st.dock_opacity = 70;
        st.icon_size_px = 52;
        st.columns = 5;
        st.rows = 7;
        st.corner_radius = 18;
        st.qs_tile_radius = 16;
        st.recents_card_radius = 20;
        st.theme_name = "Neon Breeze".into();
        st.accent_rgb = [0x00, 0xd4, 0xff];

        let dir = unique_temp_dir("roundtrip");
        let preset_path = dir.join("editor-preset.json");
        export_preset_to(&preset_path, &st).expect("export preset");
        let loaded = import_preset_from(&preset_path).expect("import preset");
        assert_eq!(loaded, st);

        // Verify clamping on out-of-bounds values
        let mut oob = st.clone();
        oob.wobbly_stiffness = 999;
        oob.statusbar_height = 5;
        oob.columns = 99;
        oob.blur_strength = -3;
        let clamped = oob.clamped();
        assert_eq!(clamped.wobbly_stiffness, 100);
        assert_eq!(clamped.statusbar_height, 24);
        assert_eq!(clamped.columns, 6);
        assert_eq!(clamped.blur_strength, 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn plasmamobilerc_editor_read_write_preserves_other_sections() {
        let dir = unique_temp_dir("rc");
        let rc = dir.join("plasmamobilerc");
        fs::write(
            &rc,
            "[General]\nnavigationPanelEnabled=true\n\n[Theme]\nactiveTheme=nordic\n",
        )
        .unwrap();

        let mut st = EditorState::default();
        st.wobbly_windows = true;
        st.wobbly_stiffness = 18;
        st.wobbly_drag = 90;
        st.magic_lamp = true;
        st.blur_strength = 12;
        st.statusbar_height = 32;
        st.navbar_height = 26;
        st.pill_width = 126;
        st.pill_height = 5;
        st.dock_radius = 18;
        st.dock_margin_x = 10;
        st.dock_bottom_offset = 12;
        st.dock_opacity = 60;
        st.icon_size_px = 54;
        st.columns = 5;
        st.rows = 7;
        st.corner_radius = 16;
        st.qs_tile_radius = 14;
        st.recents_card_radius = 18;

        save_state_to_rc(&rc, &st).expect("save rc");
        let raw = fs::read_to_string(&rc).unwrap();
        assert!(raw.contains("navigationPanelEnabled=true"));
        assert!(raw.contains("activeTheme=nordic"));
        assert!(raw.contains("[Editor]"));
        assert!(raw.contains("[StatusBar]"));
        assert!(raw.contains("height=32"));
        assert!(raw.contains("[Folio]"));
        assert!(raw.contains("columns=5"));
        assert!(raw.contains("rows=7"));

        let reloaded = load_state_from_rc(&rc);
        assert_eq!(reloaded, st);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn kwinrc_effect_generation_matches_kwin6_schema() {
        let mut st = EditorState::default();
        st.wobbly_windows = true;
        st.wobbly_stiffness = 15;
        st.wobbly_drag = 80;
        st.wobbly_move = true;
        st.wobbly_resize = false;
        st.magic_lamp = true;
        st.blur = true;
        st.blur_strength = 12;
        st.blur_noise = 3;
        st.scale = true;
        st.scale_duration = 300;
        st.scale_in = 85;
        st.scale_out = 70;
        st.cube = true;
        st.animation_speed = 150;

        let dir = unique_temp_dir("kwin");
        write_kwin_configs_to(&dir, &st).expect("write kwin configs");

        let kwinrc = fs::read_to_string(dir.join("kwinrc")).unwrap();
        assert!(kwinrc.contains("[Plugins]"));
        assert!(kwinrc.contains("wobblywindowsEnabled=true"));
        assert!(kwinrc.contains("magiclampEnabled=true"));
        assert!(kwinrc.contains("blurEnabled=true"));
        assert!(kwinrc.contains("cubeEnabled=true"));
        assert!(kwinrc.contains("[Effect-wobblywindows]"));
        assert!(kwinrc.contains("Stiffness=15"));
        assert!(kwinrc.contains("Drag=80"));
        assert!(kwinrc.contains("MoveWobble=true"));
        assert!(kwinrc.contains("ResizeWobble=false"));
        assert!(kwinrc.contains("[Effect-blur]"));
        assert!(kwinrc.contains("BlurStrength=12"));
        assert!(kwinrc.contains("NoiseStrength=3"));
        assert!(kwinrc.contains("[Effect-scale]"));
        assert!(kwinrc.contains("Duration=300"));
        assert!(kwinrc.contains("InScale=0.85"));
        assert!(kwinrc.contains("OutScale=0.70"));

        let kdeglobals = fs::read_to_string(dir.join("kdeglobals")).unwrap();
        assert!(kdeglobals.contains("AnimationDurationFactor=0.67"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn custom_theme_json_export_and_activation() {
        let dir = unique_temp_dir("theme");
        let themes_dir = dir.join("themes");
        let rc = dir.join("plasmamobilerc");

        let mut st = EditorState::default();
        st.theme_name = "Ocean Night 2026".into();
        st.accent_rgb = [0x22, 0xb8, 0xcf];
        st.window_bg_rgb = [0x10, 0x18, 0x20];
        st.card_bg_rgb = [0x18, 0x24, 0x30];
        st.border_rgb = [0x30, 0x45, 0x58];
        st.text_rgb = [0xf4, 0xf8, 0xfc];
        st.activate_saved_theme = true;

        let (slug, path) = save_custom_theme_to(&themes_dir, &rc, &st).expect("save custom theme");
        assert_eq!(slug, "ocean-night-2026");
        assert!(path.is_file());

        let json = fs::read_to_string(&path).unwrap();
        let def = ThemeDef::from_json_str(&json, Some(&slug)).expect("valid rustma theme schema");
        assert_eq!(def.id, "ocean-night-2026");
        assert_eq!(def.name, "Ocean Night 2026");
        assert_eq!(def.accent, "#22b8cf");
        assert_eq!(def.window_bg, "#101820");
        assert_eq!(def.card_bg, "#182430");
        assert_eq!(def.border, "#304558");
        assert_eq!(def.text, "#f4f8fc");
        assert!(!def.is_light);

        let rc_text = fs::read_to_string(&rc).unwrap();
        assert!(rc_text.contains("[Theme]"));
        assert!(rc_text.contains("activeTheme=ocean-night-2026"));

        let _ = fs::remove_dir_all(&dir);
    }
}
