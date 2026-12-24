// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Tiny INI reader/writer for `plasmamobilerc`.
//!
//! The shell must keep working without KDE's `kreadconfig6` / `kwriteconfig6`
//! helpers, so the settings that belong to the shell itself live in a plain
//! INI file read and written here.

use std::env;
use std::fs;
use std::path::PathBuf;

pub fn config_dir() -> PathBuf {
    env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn config_file() -> PathBuf {
    config_dir().join("plasmamobilerc")
}

pub fn read_value(group: &str, key: &str) -> Option<String> {
    let text = fs::read_to_string(config_file()).ok()?;
    let mut current = String::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some(name) = line
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            current = name.trim().to_string();
            continue;
        }
        if current == group {
            if let Some((name, value)) = line.split_once('=') {
                if name.trim() == key {
                    return Some(value.trim().to_string());
                }
            }
        }
    }
    None
}

pub fn read_bool(group: &str, key: &str, default: bool) -> bool {
    match read_value(group, key).as_deref().map(str::trim) {
        Some("true") | Some("1") | Some("yes") => true,
        Some("false") | Some("0") | Some("no") => false,
        _ => default,
    }
}

pub fn write_value(group: &str, key: &str, value: &str) -> bool {
    let path = config_file();
    if let Some(parent) = path.parent() {
        if fs::create_dir_all(parent).is_err() {
            return false;
        }
    }
    let original = fs::read_to_string(&path).unwrap_or_default();
    let mut lines: Vec<String> = original.lines().map(str::to_string).collect();
    let mut current = String::new();
    let mut section_start: Option<usize> = None;
    let mut section_end = lines.len();
    let mut key_index: Option<usize> = None;

    for (index, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if let Some(name) = trimmed
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            if current == group {
                section_end = index;
                break;
            }
            current = name.trim().to_string();
            if current == group {
                section_start = Some(index);
            }
            continue;
        }
        if current == group {
            if let Some((name, _)) = trimmed.split_once('=') {
                if name.trim() == key {
                    key_index = Some(index);
                    break;
                }
            }
        }
    }

    let new_line = format!("{key}={value}");
    if let Some(index) = key_index {
        lines[index] = new_line;
    } else if let Some(start) = section_start {
        // Insert after the last non-empty line of this section.
        let mut insert_at = section_end;
        while insert_at > start + 1 && lines[insert_at - 1].trim().is_empty() {
            insert_at -= 1;
        }
        lines.insert(insert_at, new_line);
    } else {
        if !lines.is_empty() && !lines.last().map_or(true, |line| line.trim().is_empty()) {
            lines.push(String::new());
        }
        lines.push(format!("[{group}]"));
        lines.push(new_line);
    }

    let mut output = lines.join("\n");
    output.push('\n');
    fs::write(path, output).is_ok()
}

pub fn write_bool(group: &str, key: &str, value: bool) -> bool {
    write_value(group, key, if value { "true" } else { "false" })
}

// ---------------------------------------------------------------------------
// Asset quality
// ---------------------------------------------------------------------------

/// Parts of the shell whose icon/asset raster size can be tuned independently.
///
/// Each area has a key in the `[Assets]` group of plasmamobilerc whose value is the
/// edge length in pixels (`128` = 128x128), e.g.
///
/// ```ini
/// [Assets]
/// statusbar_quality_assets=96
/// shade_quality_assets=96
/// apps_quality_assets=192
/// ```
///
/// SVG icons are rasterised at that size (and cached); bitmap icons are picked to be
/// closest to it. Lower values save memory and start-up time, higher ones look
/// sharper on dense screens. Values are read once at start-up.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AssetArea {
    /// Status bar indicators (wifi, battery, signal, ...).
    StatusBar,
    /// The pull-down shade: quick settings tiles, notification icons, power menu.
    Shade,
    /// Application icons on the homescreens and in the app drawer.
    Apps,
    /// Window previews in the recent-apps view (longest edge in pixels).
    Recents,
}

pub const ASSETS_GROUP: &str = "Assets";
pub const ASSET_QUALITY_MIN: u32 = 16;
pub const ASSET_QUALITY_MAX: u32 = 1024;

impl AssetArea {
    pub const ALL: [AssetArea; 4] = [AssetArea::StatusBar, AssetArea::Shade, AssetArea::Apps, AssetArea::Recents];

    pub fn key(self) -> &'static str {
        match self {
            AssetArea::StatusBar => "statusbar_quality_assets",
            AssetArea::Shade => "shade_quality_assets",
            AssetArea::Apps => "apps_quality_assets",
            AssetArea::Recents => "recents_quality_assets",
        }
    }

    pub fn default_px(self) -> u32 {
        #[cfg(feature = "lite")]
        {
            match self {
                AssetArea::StatusBar => 48,
                AssetArea::Shade => 48,
                AssetArea::Apps => 64,
                AssetArea::Recents => 480,
            }
        }
        #[cfg(not(feature = "lite"))]
        {
            match self {
                AssetArea::StatusBar => 96,
                AssetArea::Shade => 96,
                AssetArea::Apps => 192,
                AssetArea::Recents => 1280,
            }
        }
    }

    /// Typical on-screen edge length (logical px) of the area's icons; `0` = not an icon.
    fn display_hint(self) -> f32 {
        match self {
            AssetArea::StatusBar => 18.0,
            AssetArea::Shade => 22.0,
            AssetArea::Apps => 48.0,
            AssetArea::Recents => 0.0,
        }
    }

    /// Edge length actually used for rasterising.
    ///
    /// The configured quality is an upper limit. Sources larger than the physical
    /// on-screen size get shrunk by FemtoVG/software without mip-mapping, which makes
    /// icons look jagged ("shakal"). Because `svgicon` supersamples SVGs at 2x and
    /// area-averages both SVGs and oversized PNGs down to exact target size, matching
    /// 1x physical size (`hint * scale`) produces razor-sharp, alias-free icons.
    pub fn px(self) -> u32 {
        let quality = self.quality();
        let hint = self.display_hint();
        if hint <= 0.0 || !downscale_guard() {
            return quality;
        }
        let ideal = (hint * display_scale()).ceil() as u32;
        quality.min(ideal.max(ASSET_QUALITY_MIN))
    }

    /// Configured edge length in pixels (clamped to a sane range).
    pub fn quality(self) -> u32 {
        use std::collections::HashMap;
        use std::sync::OnceLock;
        static VALUES: OnceLock<HashMap<AssetArea, u32>> = OnceLock::new();
        *VALUES
            .get_or_init(|| {
                AssetArea::ALL
                    .iter()
                    .map(|area| (*area, area.read_quality()))
                    .collect()
            })
            .get(&self)
            .unwrap_or(&self.default_px())
    }

    fn read_quality(self) -> u32 {
        match read_value(ASSETS_GROUP, self.key()) {
            Some(text) => {
                // Accept "128" as well as "128x128".
                let digits = text.trim().split(|c| c == 'x' || c == 'X').next().unwrap_or("");
                match digits.trim().parse::<u32>() {
                    Ok(px) => px.clamp(ASSET_QUALITY_MIN, ASSET_QUALITY_MAX),
                    Err(_) => {
                        eprintln!(
                            "invalid {}='{}' in plasmamobilerc; using {}",
                            self.key(),
                            text,
                            self.default_px()
                        );
                        self.default_px()
                    }
                }
            }
            None => self.default_px(),
        }
    }
}

/// Writes any missing `*_quality_assets` key with its default so the options are
/// visible (and editable) in plasmamobilerc. Existing values are never touched.
pub fn ensure_asset_quality_defaults() {
    if read_value(STATUSBAR_GROUP, "height").is_none() {
        write_value(STATUSBAR_GROUP, "height", "auto");
    }
    if read_value(ASSETS_GROUP, "softness").is_none() {
        write_value(ASSETS_GROUP, "softness", "auto");
    }
    for area in AssetArea::ALL {
        if read_value(ASSETS_GROUP, area.key()).is_none() {
            write_value(ASSETS_GROUP, area.key(), &area.default_px().to_string());
        }
    }
}

fn downscale_guard() -> bool {
    use std::sync::OnceLock;
    static GUARD: OnceLock<bool> = OnceLock::new();
    *GUARD.get_or_init(|| read_bool(ASSETS_GROUP, "downscale_guard", true))
}

static DISPLAY_SCALE_BITS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Scale factor of the screen (2.0 = HiDPI). Set by the shell once its window knows it.
pub fn set_display_scale(scale: f32) {
    if scale.is_finite() && scale > 0.0 {
        DISPLAY_SCALE_BITS.store(scale.to_bits(), std::sync::atomic::Ordering::Relaxed);
    }
}

pub fn display_scale() -> f32 {
    let bits = DISPLAY_SCALE_BITS.load(std::sync::atomic::Ordering::Relaxed);
    if bits != 0 {
        return f32::from_bits(bits);
    }
    std::env::var("SLINT_SCALE_FACTOR")
        .ok()
        .and_then(|v| v.parse::<f32>().ok())
        .filter(|v| *v > 0.0)
        .unwrap_or(1.0)
}

// ---------------------------------------------------------------------------
// Status bar
// ---------------------------------------------------------------------------

pub const STATUSBAR_GROUP: &str = "StatusBar";
pub const STATUSBAR_HEIGHT_DEFAULT: f32 = 28.0;

/// Height of the top status bar in logical pixels.
///
/// `height=` in `[StatusBar]` of plasmamobilerc: a number (20..=72) or `auto` (the
/// default), which derives it from the screen density (~0.27 px per PPI, clamped to
/// 28..=44), so a 17" laptop panel gets a bar that is actually usable. Icons and text of
/// the bar scale with it, and the area reserved for it (KWin placement, overlay size,
/// home screen margin) follows.
pub fn statusbar_height() -> f32 {
    use std::sync::OnceLock;
    static HEIGHT: OnceLock<f32> = OnceLock::new();
    *HEIGHT.get_or_init(|| {
        let configured = read_value(STATUSBAR_GROUP, "height").map(|v| v.trim().to_ascii_lowercase());
        match configured.as_deref() {
            None | Some("") | Some("auto") => display_ppi()
                .map(|ppi| (ppi * 0.27).round().clamp(28.0, 44.0))
                .unwrap_or(STATUSBAR_HEIGHT_DEFAULT),
            Some(text) => text
                .trim_end_matches("px")
                .trim()
                .parse::<f32>()
                .map(|v| v.clamp(20.0, 72.0))
                .unwrap_or(STATUSBAR_HEIGHT_DEFAULT),
        }
    })
}

/// Pixel density of the built-in / first connected display, from its EDID (physical
/// size) and current mode. `None` if it cannot be determined (virtual screens, VMs).
pub fn display_ppi() -> Option<f32> {
    use std::sync::OnceLock;
    static PPI: OnceLock<Option<f32>> = OnceLock::new();
    *PPI.get_or_init(|| {
        let mut found: Vec<(bool, f32)> = Vec::new();
        for entry in std::fs::read_dir("/sys/class/drm").ok()?.flatten() {
            let dir = entry.path();
            let connected = std::fs::read_to_string(dir.join("status"))
                .map(|s| s.trim() == "connected")
                .unwrap_or(false);
            if !connected {
                continue;
            }
            let Ok(edid) = std::fs::read(dir.join("edid")) else { continue };
            if edid.len() < 23 || edid[21] == 0 {
                continue;
            }
            let width_inch = edid[21] as f32 / 2.54;
            let Ok(modes) = std::fs::read_to_string(dir.join("modes")) else { continue };
            let Some(width_px) = modes
                .lines()
                .next()
                .and_then(|line| line.split('x').next())
                .and_then(|w| w.trim().parse::<f32>().ok())
            else {
                continue;
            };
            let internal = entry.file_name().to_string_lossy().contains("eDP");
            found.push((internal, width_px / width_inch));
        }
        found.iter().find(|(internal, _)| *internal).or_else(|| found.first()).map(|(_, ppi)| *ppi)
    })
}

/// Softness of rasterised small icons (0.0 = crisp .. 1.0 = very soft).
///
/// `softness=` in `[Assets]`: `auto` (default), `off` or a number 0..1. On low-density
/// screens a light blur hides the stair-stepping of thin diagonals and makes icons
/// look as if the display had more pixels; `auto` enables it by density
/// (< 110 PPI: 0.5, < 150 PPI: 0.3, otherwise off).
pub fn softness() -> f32 {
    #[cfg(feature = "lite")]
    {
        return 0.0;
    }
    #[cfg(not(feature = "lite"))]
    {
        use std::sync::OnceLock;
        static SOFT: OnceLock<f32> = OnceLock::new();
        *SOFT.get_or_init(|| {
            let configured = read_value(ASSETS_GROUP, "softness").map(|v| v.trim().to_ascii_lowercase());
            match configured.as_deref() {
                // Supersampled area-average rasterisation is already anti-aliased cleanly;
                // extra post-blur only makes icons muddy unless explicitly requested.
                None | Some("") | Some("auto") | Some("off") | Some("false") | Some("none") => 0.0,
                Some(text) => text.parse::<f32>().map(|v| v.clamp(0.0, 1.0)).unwrap_or(0.0),
            }
        })
    }
}

// ---------------------------------------------------------------------------
// Folio homescreen grid settings ([Folio] in plasmamobilerc)
// ---------------------------------------------------------------------------

pub const FOLIO_GROUP: &str = "Folio";
pub const FOLIO_DEFAULT_COLUMNS: i32 = 4;
pub const FOLIO_DEFAULT_ROWS: i32 = 6;
pub const FOLIO_MIN_COLUMNS: i32 = 3;
pub const FOLIO_MAX_COLUMNS: i32 = 6;
pub const FOLIO_MIN_ROWS: i32 = 4;
pub const FOLIO_MAX_ROWS: i32 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FolioGridConfig {
    pub columns: i32,
    pub rows: i32,
}

impl Default for FolioGridConfig {
    fn default() -> Self {
        Self {
            columns: FOLIO_DEFAULT_COLUMNS,
            rows: FOLIO_DEFAULT_ROWS,
        }
    }
}

pub fn parse_folio_grid(columns: Option<&str>, rows: Option<&str>) -> FolioGridConfig {
    let cols = columns
        .and_then(|v| v.trim().parse::<i32>().ok())
        .unwrap_or(FOLIO_DEFAULT_COLUMNS)
        .clamp(FOLIO_MIN_COLUMNS, FOLIO_MAX_COLUMNS);
    let r = rows
        .and_then(|v| v.trim().parse::<i32>().ok())
        .unwrap_or(FOLIO_DEFAULT_ROWS)
        .clamp(FOLIO_MIN_ROWS, FOLIO_MAX_ROWS);
    FolioGridConfig { columns: cols, rows: r }
}

/// Reads Folio grid size from `[Folio]` in `plasmamobilerc`.
/// Prefers `columns` / `rows` (matching `plasma-settings-rs`), falling back to
/// legacy `homeScreenColumns` / `homeScreenRows`, defaulting to `4x6`.
pub fn folio_grid_config() -> FolioGridConfig {
    let cols = read_value(FOLIO_GROUP, "columns")
        .or_else(|| read_value(FOLIO_GROUP, "homeScreenColumns"));
    let rows = read_value(FOLIO_GROUP, "rows")
        .or_else(|| read_value(FOLIO_GROUP, "homeScreenRows"));
    parse_folio_grid(cols.as_deref(), rows.as_deref())
}

/// Persists Folio grid size to `[Folio]` (`columns`/`rows` + legacy keys).
pub fn write_folio_grid_config(columns: i32, rows: i32) {
    let cols = columns.clamp(FOLIO_MIN_COLUMNS, FOLIO_MAX_COLUMNS);
    let r = rows.clamp(FOLIO_MIN_ROWS, FOLIO_MAX_ROWS);
    write_value(FOLIO_GROUP, "columns", &cols.to_string());
    write_value(FOLIO_GROUP, "rows", &r.to_string());
    write_value(FOLIO_GROUP, "homeScreenColumns", &cols.to_string());
    write_value(FOLIO_GROUP, "homeScreenRows", &r.to_string());
}

// ---------------------------------------------------------------------------
// Virtual keyboard settings ([Keyboard] in plasmamobilerc)
// ---------------------------------------------------------------------------

pub const KEYBOARD_GROUP: &str = "Keyboard";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyboardConfig {
    pub enabled_languages: Vec<i32>,
    pub default_language: i32,
    pub show_number_hints: bool,
    pub key_magnifier: bool,
    pub auto_capitalize: bool,
    pub height_preset: i32,
    pub haptics_enabled: bool,
    pub sound_enabled: bool,
}

impl Default for KeyboardConfig {
    fn default() -> Self {
        Self {
            enabled_languages: vec![0, 1, 2],
            default_language: 0,
            show_number_hints: true,
            key_magnifier: true,
            auto_capitalize: true,
            height_preset: 1,
            haptics_enabled: true,
            sound_enabled: false,
        }
    }
}

impl KeyboardConfig {
    pub fn kb_height_px(&self) -> f32 {
        match self.height_preset {
            0 => 212.0,
            2 => 264.0,
            _ => 236.0,
        }
    }

    pub fn window_height_px(&self) -> f32 {
        self.kb_height_px() + 6.0
    }
}

pub fn parse_layout_code(token: &str) -> Option<i32> {
    match token.trim().to_ascii_lowercase().as_str() {
        "0" | "en" | "us" | "en_us" | "en-us" | "english" => Some(0),
        "1" | "ru" | "ru_ru" | "ru-ru" | "russian" => Some(1),
        "2" | "uk" | "ua" | "uk_ua" | "uk-ua" | "ukrainian" => Some(2),
        "3" | "de" | "de_de" | "de-de" | "german" | "deutsch" => Some(3),
        "4" | "fr" | "fr_fr" | "fr-fr" | "french" | "français" => Some(4),
        "5" | "es" | "es_es" | "es-es" | "spanish" | "español" => Some(5),
        "6" | "pl" | "pl_pl" | "pl-pl" | "polish" | "polski" => Some(6),
        _ => None,
    }
}

pub fn parse_enabled_layouts(raw: &str) -> Vec<i32> {
    let mut out = Vec::new();
    for part in raw.split(|c| c == ',' || c == ';' || c == ' ') {
        if let Some(id) = parse_layout_code(part) {
            if !out.contains(&id) {
                out.push(id);
            }
        }
    }
    if out.is_empty() {
        vec![0, 1, 2]
    } else {
        out
    }
}

pub fn resolve_default_layout(raw: Option<&str>, enabled: &[i32]) -> i32 {
    if let Some(id) = raw.and_then(parse_layout_code) {
        if enabled.contains(&id) {
            return id;
        }
    }
    enabled.first().copied().unwrap_or(0)
}

fn read_keyboard_bool_with_legacy(primary: &str, legacy: &str, default: bool) -> bool {
    if read_value(KEYBOARD_GROUP, primary).is_some() {
        read_bool(KEYBOARD_GROUP, primary, default)
    } else {
        read_bool(KEYBOARD_GROUP, legacy, default)
    }
}

pub fn keyboard_config() -> KeyboardConfig {
    let enabled_languages = read_value(KEYBOARD_GROUP, "enabledLayouts")
        .map(|raw| parse_enabled_layouts(&raw))
        .unwrap_or_else(|| vec![0, 1, 2]);
    let raw_default = read_value(KEYBOARD_GROUP, "defaultLayout")
        .or_else(|| read_value(KEYBOARD_GROUP, "Language"));
    let default_language = resolve_default_layout(raw_default.as_deref(), &enabled_languages);
    let show_number_hints = read_bool(KEYBOARD_GROUP, "showNumberHints", true);
    let key_magnifier = read_bool(KEYBOARD_GROUP, "keyMagnifier", true);
    let auto_capitalize = read_keyboard_bool_with_legacy("autoCapitalize", "AutoCapitalize", true);
    let haptics_enabled = read_keyboard_bool_with_legacy("hapticsEnabled", "Haptics", true);
    let sound_enabled = read_bool(KEYBOARD_GROUP, "soundEnabled", false);
    let height_preset = match read_value(KEYBOARD_GROUP, "heightPreset")
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("0") | Some("compact") | Some("small") => 0,
        Some("2") | Some("tall") | Some("large") => 2,
        _ => 1,
    };
    KeyboardConfig {
        enabled_languages,
        default_language,
        show_number_hints,
        key_magnifier,
        auto_capitalize,
        height_preset,
        haptics_enabled,
        sound_enabled,
    }
}

fn tool_in_path(name: &str) -> bool {
    env::var_os("PATH")
        .map(|paths| env::split_paths(&paths).any(|dir| dir.join(name).is_file()))
        .unwrap_or(false)
}

/// Non-blocking key press haptic/sound feedback governed by `[Keyboard]`
/// `hapticsEnabled` and `soundEnabled` in `~/.config/plasmamobilerc`.
pub fn trigger_key_feedback(haptics_enabled: bool, sound_enabled: bool) {
    if env::var_os("RUSTMA_HEADLESS").is_some() {
        return;
    }
    if haptics_enabled {
        static HAS_FBCLI: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *HAS_FBCLI.get_or_init(|| tool_in_path("fbcli")) {
            let _ = std::process::Command::new("fbcli")
                .args(["-E", "button-pressed"])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn();
        }
    }
    if sound_enabled {
        static HAS_CANBERRA: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *HAS_CANBERRA.get_or_init(|| tool_in_path("canberra-gtk-play")) {
            let _ = std::process::Command::new("canberra-gtk-play")
                .args(["-i", "audio-volume-change"])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn();
        }
    }
}

// ---------------------------------------------------------------------------
// Live [Editor] customization settings ([Editor] in plasmamobilerc)
// ---------------------------------------------------------------------------

pub const EDITOR_GROUP: &str = "Editor";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EditorConfig {
    pub corner_radius: i32,
    pub dock_radius: i32,
    pub dock_margin_x: i32,
    pub dock_bottom_offset: i32,
    pub dock_opacity: i32,
    pub navbar_height: i32,
    pub pill_width: i32,
    pub pill_height: i32,
    pub qs_tile_radius: i32,
    pub recents_card_radius: i32,
    pub kwin_wobbly_windows: bool,
    pub kwin_magic_lamp: bool,
    pub kwin_blur: bool,
    pub kwin_dim_inactive: bool,
    pub kwin_translucency: bool,
    pub kwin_cube: bool,
    pub kwin_animation_speed: f32,
}

impl Default for EditorConfig {
    fn default() -> Self {
        Self {
            corner_radius: 5,
            dock_radius: 0,
            dock_margin_x: 0,
            dock_bottom_offset: 0,
            dock_opacity: 20,
            navbar_height: 24,
            pill_width: 110,
            pill_height: 4,
            qs_tile_radius: 5,
            recents_card_radius: 5,
            kwin_wobbly_windows: false,
            kwin_magic_lamp: false,
            kwin_blur: !cfg!(feature = "lite"),
            kwin_dim_inactive: false,
            kwin_translucency: false,
            kwin_cube: false,
            kwin_animation_speed: 1.0,
        }
    }
}

impl EditorConfig {
    pub fn kwin_effects_differ(&self, other: &Self) -> bool {
        self.kwin_wobbly_windows != other.kwin_wobbly_windows
            || self.kwin_magic_lamp != other.kwin_magic_lamp
            || self.kwin_blur != other.kwin_blur
            || self.kwin_dim_inactive != other.kwin_dim_inactive
            || self.kwin_translucency != other.kwin_translucency
            || self.kwin_cube != other.kwin_cube
    }
}

fn parse_i32_clamped(raw: Option<&str>, default: i32, min: i32, max: i32) -> i32 {
    raw.and_then(|v| v.trim().parse::<i32>().ok())
        .unwrap_or(default)
        .clamp(min, max)
}

fn parse_f32_clamped(raw: Option<&str>, default: f32, min: f32, max: f32) -> f32 {
    raw.and_then(|v| v.trim().parse::<f32>().ok())
        .filter(|v| v.is_finite())
        .unwrap_or(default)
        .clamp(min, max)
}

fn parse_bool_str(raw: Option<&str>, default: bool) -> bool {
    match raw.map(str::trim) {
        Some("true") | Some("1") | Some("yes") => true,
        Some("false") | Some("0") | Some("no") => false,
        _ => default,
    }
}

/// Parses an `[Editor]` config using a custom key lookup closure (accepts
/// `snake_case`, `camelCase`, and `rustma-editor`'s unprefixed KWin keys,
/// applying defaults and clamping).
pub fn parse_editor_config<F: Fn(&str) -> Option<String>>(lookup: F) -> EditorConfig {
    let get = |keys: &[&str]| keys.iter().find_map(|k| lookup(k));
    let def = EditorConfig::default();
    let raw_anim_speed = get(&["kwin_animation_speed", "kwinAnimationSpeed"])
        .map(|s| parse_f32_clamped(Some(s.as_str()), def.kwin_animation_speed, 0.25, 2.0))
        .or_else(|| {
            get(&["animation_speed", "animationSpeed"]).map(|s| {
                let parsed = s
                    .trim()
                    .parse::<f32>()
                    .ok()
                    .filter(|v| v.is_finite())
                    .map(|v| if v > 2.0 { v / 100.0 } else { v })
                    .unwrap_or(def.kwin_animation_speed);
                parsed.clamp(0.25, 2.0)
            })
        })
        .unwrap_or(def.kwin_animation_speed);

    EditorConfig {
        corner_radius: parse_i32_clamped(get(&["corner_radius", "cornerRadius"]).as_deref(), def.corner_radius, 0, 28),
        dock_radius: parse_i32_clamped(get(&["dock_radius", "dockRadius"]).as_deref(), def.dock_radius, 0, 28),
        dock_margin_x: parse_i32_clamped(get(&["dock_margin_x", "dockMarginX"]).as_deref(), def.dock_margin_x, 0, 24),
        dock_bottom_offset: parse_i32_clamped(get(&["dock_bottom_offset", "dockBottomOffset"]).as_deref(), def.dock_bottom_offset, 0, 36),
        dock_opacity: parse_i32_clamped(get(&["dock_opacity", "dockOpacity"]).as_deref(), def.dock_opacity, 0, 100),
        navbar_height: parse_i32_clamped(get(&["navbar_height", "navbarHeight"]).as_deref(), def.navbar_height, 16, 40),
        pill_width: parse_i32_clamped(get(&["pill_width", "pillWidth"]).as_deref(), def.pill_width, 60, 180),
        pill_height: parse_i32_clamped(get(&["pill_height", "pillHeight"]).as_deref(), def.pill_height, 2, 8),
        qs_tile_radius: parse_i32_clamped(get(&["qs_tile_radius", "qsTileRadius"]).as_deref(), def.qs_tile_radius, 0, 24),
        recents_card_radius: parse_i32_clamped(get(&["recents_card_radius", "recentsCardRadius"]).as_deref(), def.recents_card_radius, 0, 24),
        kwin_wobbly_windows: parse_bool_str(get(&["kwin_wobbly_windows", "kwinWobblyWindows", "wobbly_windows", "wobblyWindows"]).as_deref(), def.kwin_wobbly_windows),
        kwin_magic_lamp: parse_bool_str(get(&["kwin_magic_lamp", "kwinMagicLamp", "magic_lamp", "magicLamp"]).as_deref(), def.kwin_magic_lamp),
        kwin_blur: parse_bool_str(get(&["kwin_blur", "kwinBlur", "blur"]).as_deref(), def.kwin_blur),
        kwin_dim_inactive: parse_bool_str(get(&["kwin_dim_inactive", "kwinDimInactive", "dim_inactive", "dimInactive"]).as_deref(), def.kwin_dim_inactive),
        kwin_translucency: parse_bool_str(get(&["kwin_translucency", "kwinTranslucency", "translucency"]).as_deref(), def.kwin_translucency),
        kwin_cube: parse_bool_str(get(&["kwin_cube", "kwinCube", "cube"]).as_deref(), def.kwin_cube),
        kwin_animation_speed: raw_anim_speed,
    }
}

/// Reads live `[Editor]` customization settings from `~/.config/plasmamobilerc`.
pub fn editor_config() -> EditorConfig {
    let text = match fs::read_to_string(config_file()) {
        Ok(t) => t,
        Err(_) => return EditorConfig::default(),
    };
    let mut map = std::collections::HashMap::new();
    let mut current = String::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some(name) = line
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            current = name.trim().to_string();
            continue;
        }
        if current == EDITOR_GROUP {
            if let Some((name, value)) = line.split_once('=') {
                map.insert(name.trim().to_string(), value.trim().to_string());
            }
        }
    }
    parse_editor_config(|k| map.get(k).cloned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_enabled_layouts_and_deduplicates() {
        assert_eq!(parse_enabled_layouts("en, ru, uk, de, en"), vec![0, 1, 2, 3]);
        assert_eq!(parse_enabled_layouts("fr;es pl"), vec![4, 5, 6]);
        assert_eq!(parse_enabled_layouts("unknown"), vec![0, 1, 2]);
        assert_eq!(parse_enabled_layouts(""), vec![0, 1, 2]);
    }

    #[test]
    fn resolves_default_layout_within_enabled() {
        assert_eq!(resolve_default_layout(Some("uk"), &[0, 1, 2]), 2);
        assert_eq!(resolve_default_layout(Some("de"), &[0, 1, 2]), 0);
        assert_eq!(resolve_default_layout(Some("fr"), &[3, 4, 5]), 4);
        assert_eq!(resolve_default_layout(None, &[2, 6]), 2);
    }

    #[test]
    fn height_presets_match_spec() {
        assert_eq!(KeyboardConfig { height_preset: 0, ..Default::default() }.kb_height_px(), 212.0);
        assert_eq!(KeyboardConfig { height_preset: 1, ..Default::default() }.kb_height_px(), 236.0);
        assert_eq!(KeyboardConfig { height_preset: 2, ..Default::default() }.kb_height_px(), 264.0);
    }

    #[test]
    fn folio_grid_defaults_to_4x6_and_clamps_bounds() {
        assert_eq!(FolioGridConfig::default(), FolioGridConfig { columns: 4, rows: 6 });
        assert_eq!(parse_folio_grid(None, None), FolioGridConfig { columns: 4, rows: 6 });
        assert_eq!(parse_folio_grid(Some("5"), Some("7")), FolioGridConfig { columns: 5, rows: 7 });
        assert_eq!(parse_folio_grid(Some("1"), Some("20")), FolioGridConfig { columns: 3, rows: 8 });
        assert_eq!(parse_folio_grid(Some("bad"), Some("")), FolioGridConfig { columns: 4, rows: 6 });
    }

    #[test]
    fn editor_config_defaults_match_spec() {
        let cfg = parse_editor_config(|_| None);
        assert_eq!(cfg, EditorConfig::default());
        assert_eq!(cfg.corner_radius, 5);
        assert_eq!(cfg.dock_radius, 0);
        assert_eq!(cfg.dock_margin_x, 0);
        assert_eq!(cfg.dock_bottom_offset, 0);
        assert_eq!(cfg.dock_opacity, 20);
        assert_eq!(cfg.navbar_height, 24);
        assert_eq!(cfg.pill_width, 110);
        assert_eq!(cfg.pill_height, 4);
        assert_eq!(cfg.qs_tile_radius, 5);
        assert_eq!(cfg.recents_card_radius, 5);
        assert!(!cfg.kwin_wobbly_windows);
        assert!(!cfg.kwin_magic_lamp);
        assert_eq!(cfg.kwin_blur, !cfg!(feature = "lite"));
        assert!(!cfg.kwin_dim_inactive);
        assert!(!cfg.kwin_translucency);
        assert!(!cfg.kwin_cube);
        assert!((cfg.kwin_animation_speed - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn editor_config_clamps_out_of_range_and_parses_values() {
        let low = parse_editor_config(|k| match k {
            "corner_radius" => Some("-5".into()),
            "dock_radius" => Some("-10".into()),
            "dock_margin_x" => Some("-1".into()),
            "dock_bottom_offset" => Some("-3".into()),
            "dock_opacity" => Some("-20".into()),
            "navbar_height" => Some("4".into()),
            "pill_width" => Some("10".into()),
            "pill_height" => Some("0".into()),
            "qs_tile_radius" => Some("-2".into()),
            "recents_card_radius" => Some("-1".into()),
            "kwin_wobbly_windows" => Some("true".into()),
            "kwin_magic_lamp" => Some("1".into()),
            "kwin_blur" => Some("false".into()),
            "kwin_dim_inactive" => Some("yes".into()),
            "kwin_translucency" => Some("true".into()),
            "kwin_cube" => Some("1".into()),
            "kwin_animation_speed" => Some("0.01".into()),
            _ => None,
        });
        assert_eq!(low.corner_radius, 0);
        assert_eq!(low.dock_radius, 0);
        assert_eq!(low.dock_margin_x, 0);
        assert_eq!(low.dock_bottom_offset, 0);
        assert_eq!(low.dock_opacity, 0);
        assert_eq!(low.navbar_height, 16);
        assert_eq!(low.pill_width, 60);
        assert_eq!(low.pill_height, 2);
        assert_eq!(low.qs_tile_radius, 0);
        assert_eq!(low.recents_card_radius, 0);
        assert!(low.kwin_wobbly_windows);
        assert!(low.kwin_magic_lamp);
        assert!(!low.kwin_blur);
        assert!(low.kwin_dim_inactive);
        assert!(low.kwin_translucency);
        assert!(low.kwin_cube);
        assert!((low.kwin_animation_speed - 0.25).abs() < f32::EPSILON);

        let high = parse_editor_config(|k| match k {
            "corner_radius" => Some("99".into()),
            "dock_radius" => Some("99".into()),
            "dock_margin_x" => Some("99".into()),
            "dock_bottom_offset" => Some("99".into()),
            "dock_opacity" => Some("250".into()),
            "navbar_height" => Some("100".into()),
            "pill_width" => Some("500".into()),
            "pill_height" => Some("40".into()),
            "qs_tile_radius" => Some("99".into()),
            "recents_card_radius" => Some("99".into()),
            "kwin_animation_speed" => Some("9.5".into()),
            _ => None,
        });
        assert_eq!(high.corner_radius, 28);
        assert_eq!(high.dock_radius, 28);
        assert_eq!(high.dock_margin_x, 24);
        assert_eq!(high.dock_bottom_offset, 36);
        assert_eq!(high.dock_opacity, 100);
        assert_eq!(high.navbar_height, 40);
        assert_eq!(high.pill_width, 180);
        assert_eq!(high.pill_height, 8);
        assert_eq!(high.qs_tile_radius, 24);
        assert_eq!(high.recents_card_radius, 24);
        assert!((high.kwin_animation_speed - 2.0).abs() < f32::EPSILON);

        // Non-finite floats fall back to default 1.0; camelCase and rustma-editor unprefixed keys work.
        let camel = parse_editor_config(|k| match k {
            "dockRadius" => Some("16".into()),
            "qsTileRadius" => Some("18".into()),
            "wobbly_windows" => Some("true".into()),
            "blur" => Some("false".into()),
            "animation_speed" => Some("150".into()),
            _ => None,
        });
        assert_eq!(camel.dock_radius, 16);
        assert_eq!(camel.qs_tile_radius, 18);
        assert!(camel.kwin_wobbly_windows);
        assert!(!camel.kwin_blur);
        assert!((camel.kwin_animation_speed - 1.5).abs() < f32::EPSILON);

        let nan_speed = parse_editor_config(|k| match k {
            "kwinAnimationSpeed" => Some("NaN".into()),
            _ => None,
        });
        assert!((nan_speed.kwin_animation_speed - 1.0).abs() < f32::EPSILON);
    }
}
