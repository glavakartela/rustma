// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Display & Screen + Night Color backends (`/sys/class/backlight`, `org.freedesktop.login1`,
//! `kscreen-doctor`, `kwinrc`).

use super::{has_tool, kconfig_path, kwin_reconfigure, run_cmd, strip_ansi};
use crate::config;
use std::fs;
use std::path::PathBuf;

pub const SCALE_VALUES: &[&str] = &["0.75", "1.0", "1.25", "1.5", "1.75", "2.0", "2.25", "2.5", "3.0"];
pub const DEFAULT_SCALE_INDEX: i32 = 1; // 1.0 (100%)
pub const ORIENTATION_VALUES: &[&str] = &["normal", "left", "right", "inverted"];
pub const NIGHT_MODES: &[&str] = &["Constant", "Location", "Times"];

#[derive(Clone, Debug)]
pub struct DisplayState {
    pub brightness: i32,
    pub output_name: String,
    pub resolution: String,
    pub scale_index: i32,
    pub orientation_index: i32,
    pub auto_rotate: bool,
    pub status: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedKscreenOutput {
    pub output_name: String,
    pub resolution: String,
    pub scale_index: Option<i32>,
    pub orientation_index: Option<i32>,
}

pub fn closest_scale_index(scale: f32) -> i32 {
    let mut best = DEFAULT_SCALE_INDEX as usize;
    let mut best_diff = f32::MAX;
    for (i, s) in SCALE_VALUES.iter().enumerate() {
        if let Ok(v) = s.parse::<f32>() {
            let d = (v - scale).abs();
            if d < best_diff {
                best_diff = d;
                best = i;
            }
        }
    }
    best as i32
}

fn format_mode_token(tok: &str) -> Option<String> {
    if !tok.contains('*') {
        return None;
    }
    let clean_tok = tok.trim_end_matches(&['*', '!'][..]);
    let res_part = clean_tok
        .split_once(':')
        .map(|(_, rest)| rest)
        .unwrap_or(clean_tok);
    if !res_part.contains('x') {
        return None;
    }
    let mut out = if let Some((dims, hz)) = res_part.split_once('@') {
        let hz_clean = hz.strip_suffix(".00").unwrap_or(hz);
        format!("{dims} @ {hz_clean}")
    } else {
        res_part.to_string()
    };
    if res_part.contains('@') && !out.ends_with("Hz") {
        out.push_str(" Hz");
    }
    Some(out)
}

/// Parses `kscreen-doctor -o` output across ALL outputs and returns the first
/// output that is actually `enabled` (never blindly picking a `disabled` first output).
pub fn parse_kscreen_outputs(raw: &str) -> Option<ParsedKscreenOutput> {
    #[derive(Default)]
    struct Block {
        name: String,
        enabled: bool,
        resolution: String,
        scale_index: Option<i32>,
        orientation_index: Option<i32>,
    }

    let clean = strip_ansi(raw);
    let mut blocks: Vec<Block> = Vec::new();
    let mut current: Option<Block> = None;

    for line in clean.lines() {
        let l = line.trim();
        if l.is_empty() {
            continue;
        }
        if l.starts_with("Output:") {
            if let Some(prev) = current.take() {
                blocks.push(prev);
            }
            let parts: Vec<&str> = l.split_whitespace().collect();
            if parts.len() >= 3 {
                let mut blk = Block {
                    name: parts[2].to_string(),
                    ..Block::default()
                };
                if parts.iter().any(|&p| p.eq_ignore_ascii_case("enabled")) {
                    blk.enabled = true;
                }
                current = Some(blk);
            }
            continue;
        }

        let Some(blk) = current.as_mut() else {
            continue;
        };

        if l.eq_ignore_ascii_case("enabled") || l.starts_with("enabled ") {
            blk.enabled = true;
        } else if l.eq_ignore_ascii_case("disabled") || l.starts_with("disabled ") {
            blk.enabled = false;
        } else if let Some(rest) = l.strip_prefix("Scale:") {
            if let Some(tok) = rest.split_whitespace().next() {
                if let Ok(sc) = tok.parse::<f32>() {
                    blk.scale_index = Some(closest_scale_index(sc));
                }
            }
        } else if let Some(rest) = l.strip_prefix("Rotation:") {
            if let Some(tok) = rest.split_whitespace().next() {
                let idx = match tok.to_ascii_lowercase().as_str() {
                    "1" | "normal" => 0,
                    "2" | "left" => 1,
                    "8" | "right" => 2,
                    "4" | "inverted" => 3,
                    _ => 0,
                };
                blk.orientation_index = Some(idx);
            }
        } else if blk.resolution.is_empty() && (l.starts_with("Modes:") || l.contains('*')) {
            for tok in l.split_whitespace() {
                if let Some(formatted) = format_mode_token(tok) {
                    blk.resolution = formatted;
                    break;
                }
            }
        }
    }
    if let Some(last) = current.take() {
        blocks.push(last);
    }

    let chosen = blocks.into_iter().find(|b| b.enabled && !b.name.is_empty())?;
    Some(ParsedKscreenOutput {
        output_name: chosen.name,
        resolution: chosen.resolution,
        scale_index: chosen.scale_index,
        orientation_index: chosen.orientation_index,
    })
}

fn find_backlight() -> Option<PathBuf> {
    let dir = fs::read_dir("/sys/class/backlight").ok()?;
    let mut entries: Vec<PathBuf> = dir.flatten().map(|e| e.path()).collect();
    entries.sort();
    entries.into_iter().next()
}

fn read_backlight_info() -> Option<(PathBuf, String, u32)> {
    let bl = find_backlight()?;
    let device_name = bl.file_name()?.to_string_lossy().into_owned();
    let max: u32 = fs::read_to_string(bl.join("max_brightness"))
        .ok()?
        .trim()
        .parse()
        .ok()?;
    if max == 0 {
        return None;
    }
    Some((bl, device_name, max))
}

fn read_backlight_pct() -> Option<i32> {
    let (bl, _, max) = read_backlight_info()?;
    let cur: f64 = fs::read_to_string(bl.join("brightness"))
        .ok()?
        .trim()
        .parse()
        .ok()?;
    Some(((cur / max as f64) * 100.0).round().clamp(0.0, 100.0) as i32)
}

fn set_brightness_login1(device_name: &str, raw: u32) -> bool {
    let Ok(conn) = zbus::blocking::Connection::system() else {
        return false;
    };
    conn.call_method(
        Some("org.freedesktop.login1"),
        "/org/freedesktop/login1/session/auto",
        Some("org.freedesktop.login1.Session"),
        "SetBrightness",
        &("backlight", device_name, raw),
    )
    .is_ok()
}

fn has_graphical_session() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some() || std::env::var_os("DISPLAY").is_some()
}

fn drm_fallback_output() -> (String, String) {
    if let Ok(entries) = fs::read_dir("/sys/class/drm") {
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        for p in paths {
            let status = fs::read_to_string(p.join("status")).unwrap_or_default();
            if status.trim() == "connected" {
                let fname = p.file_name().unwrap_or_default().to_string_lossy().to_string();
                let short_name = fname
                    .split_once('-')
                    .map(|(_, rest)| rest.to_string())
                    .unwrap_or(fname);
                let mode = fs::read_to_string(p.join("modes"))
                    .ok()
                    .and_then(|s| s.lines().next().map(|l| l.trim().to_string()))
                    .unwrap_or_else(|| "Unknown".into());
                return (short_name, mode);
            }
        }
    }
    ("eDP-1".into(), "Unknown".into())
}

pub fn display_state() -> DisplayState {
    let brightness = read_backlight_pct().unwrap_or_else(|| {
        config::read_value("Display", "Brightness")
            .and_then(|v| v.parse().ok())
            .unwrap_or(80)
    });
    let auto_rotate = config::read_bool("Display", "AutoRotate", true);
    let mut output_name = String::new();
    let mut resolution = String::new();
    let mut scale_index: i32 = config::read_value("Display", "Scale")
        .and_then(|v| v.parse::<f32>().ok())
        .map(closest_scale_index)
        .or_else(|| {
            config::read_value("Display", "ScaleIndex").and_then(|v| v.parse().ok())
        })
        .unwrap_or(DEFAULT_SCALE_INDEX);
    let mut orientation_index: i32 = config::read_value("Display", "OrientationIndex")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);

    if has_graphical_session() && has_tool("kscreen-doctor") {
        let (ok, out, _) = run_cmd("kscreen-doctor", &["-o"]);
        if ok {
            if let Some(parsed) = parse_kscreen_outputs(&out) {
                output_name = parsed.output_name;
                resolution = parsed.resolution;
                if let Some(sc_idx) = parsed.scale_index {
                    scale_index = sc_idx;
                }
                if let Some(rot_idx) = parsed.orientation_index {
                    orientation_index = rot_idx;
                }
            }
        }
    }

    if output_name.is_empty() || resolution.is_empty() {
        let (drm_name, drm_mode) = drm_fallback_output();
        if output_name.is_empty() {
            output_name = drm_name;
        }
        if resolution.is_empty() {
            resolution = drm_mode;
        }
    }
    let status = format!("Active output: {output_name} ({resolution})");

    DisplayState {
        brightness,
        output_name,
        resolution,
        scale_index: scale_index.clamp(0, (SCALE_VALUES.len() - 1) as i32),
        orientation_index: orientation_index.clamp(0, (ORIENTATION_VALUES.len() - 1) as i32),
        auto_rotate,
        status,
    }
}

pub fn set_brightness(percent: i32) -> String {
    let pct = percent.clamp(5, 100);
    config::write_value("Display", "Brightness", &pct.to_string());

    let bl_info = read_backlight_info();

    // 1. Primary: org.freedesktop.login1 SetBrightness (works for unprivileged users
    //    without root, video group, or KDE PowerDevil).
    if let Some((_, ref dev_name, max)) = bl_info {
        let raw = ((pct as f64 / 100.0) * (max as f64))
            .round()
            .clamp(1.0, max as f64) as u32;
        if set_brightness_login1(dev_name, raw) {
            return format!("Brightness set to {pct}%");
        }
    }

    // 2. Fallback: brightnessctl
    if has_tool("brightnessctl") {
        let arg = format!("{pct}%");
        let (ok, _, _) = run_cmd("brightnessctl", &["set", &arg]);
        if ok {
            return format!("Brightness set to {pct}%");
        }
    }

    // 3. Fallback: direct sysfs write (+ PowerDevil D-Bus last resort)
    if let Some((ref bl, _, max)) = bl_info {
        let raw = ((pct as f64 / 100.0) * (max as f64))
            .round()
            .clamp(1.0, max as f64) as u32;
        if fs::write(bl.join("brightness"), raw.to_string()).is_ok() {
            return format!("Brightness set to {pct}%");
        }
        if has_tool("qdbus6") {
            let raw_str = raw.to_string();
            let (ok, _, _) = run_cmd(
                "qdbus6",
                &[
                    "org.kde.Solid.PowerManagement",
                    "/org/kde/Solid/PowerManagement/Actions/BrightnessControl",
                    "org.kde.Solid.PowerManagement.Actions.BrightnessControl.setBrightness",
                    &raw_str,
                ],
            );
            if ok {
                return format!("Brightness set to {pct}%");
            }
        }
    }

    format!("Brightness target saved ({pct}%)")
}

pub fn set_display_scale(output_name: &str, scale_index: i32) -> String {
    let idx = scale_index.clamp(0, (SCALE_VALUES.len() - 1) as i32) as usize;
    let val = SCALE_VALUES[idx];
    let pct = (val.parse::<f32>().unwrap_or(1.0) * 100.0).round() as i32;

    config::write_value("Display", "ScaleIndex", &idx.to_string());
    config::write_value("Display", "Scale", val);
    config::write_value_in(&kconfig_path("kwinrc"), "Wayland", "Scale", val);

    if has_graphical_session() && has_tool("kscreen-doctor") && !output_name.is_empty() {
        let arg = format!("output.{output_name}.scale.{val}");
        let (ok, _, err) = run_cmd("kscreen-doctor", &[&arg]);
        if ok {
            return format!("Scale set to {pct}% on {output_name}");
        }
        return format!(
            "Scale {pct}% saved (kscreen-doctor: {})",
            err.lines().next().unwrap_or("err")
        );
    }
    format!("Scale saved ({pct}%)")
}

pub fn set_display_orientation(output_name: &str, orientation_index: i32) -> String {
    let idx = orientation_index.clamp(0, (ORIENTATION_VALUES.len() - 1) as i32) as usize;
    let val = ORIENTATION_VALUES[idx];

    config::write_value("Display", "OrientationIndex", &idx.to_string());
    config::write_value("Display", "Orientation", val);
    config::write_value_in(&kconfig_path("kwinrc"), "Wayland", "Orientation", val);

    if has_graphical_session() && has_tool("kscreen-doctor") && !output_name.is_empty() {
        let arg = format!("output.{output_name}.rotation.{val}");
        let (ok, _, err) = run_cmd("kscreen-doctor", &[&arg]);
        if ok {
            return format!("Orientation set to {val} on {output_name}");
        }
        return format!(
            "Orientation {val} saved (kscreen-doctor: {})",
            err.lines().next().unwrap_or("err")
        );
    }
    format!("Orientation saved ({val})")
}

pub fn set_auto_rotate(enabled: bool) {
    config::write_bool("Display", "AutoRotate", enabled);
    config::write_bool_in(&kconfig_path("kwinrc"), "Screen", "AutoRotate", enabled);
}

// ========================================================================= Night Color

#[derive(Clone, Debug)]
pub struct NightColorState {
    pub enabled: bool,
    pub temperature: i32,
    pub mode_index: i32, // 0 = Always (Constant), 1 = Sunset to Sunrise (Location), 2 = Manual (Times)
    pub status: String,
}

pub fn night_color_state() -> NightColorState {
    let kwinrc = kconfig_path("kwinrc");
    let enabled = config::read_bool_in(&kwinrc, "NightColor", "Active", false);
    let temperature: i32 = config::read_value_in(&kwinrc, "NightColor", "NightTemperature")
        .and_then(|v| v.parse().ok())
        .unwrap_or(4500)
        .clamp(1700, 6500);
    let mode_str = config::read_value_in(&kwinrc, "NightColor", "Mode").unwrap_or_else(|| "Location".into());
    let mode_index = match mode_str.as_str() {
        "Constant" => 0,
        "Times" => 2,
        _ => 1,
    };
    let status = if enabled {
        format!("Night Color active ({temperature} K)")
    } else {
        "Night Color is off".into()
    };
    NightColorState {
        enabled,
        temperature,
        mode_index,
        status,
    }
}

pub fn save_night_color(enabled: bool, temperature: i32, mode_index: i32) -> String {
    let kwinrc = kconfig_path("kwinrc");
    let temp = temperature.clamp(1700, 6500);
    let mode = NIGHT_MODES
        .get(mode_index.clamp(0, 2) as usize)
        .copied()
        .unwrap_or("Location");
    config::write_bool_in(&kwinrc, "NightColor", "Active", enabled);
    config::write_value_in(&kwinrc, "NightColor", "NightTemperature", &temp.to_string());
    config::write_value_in(&kwinrc, "NightColor", "Mode", mode);
    kwin_reconfigure();
    if enabled {
        format!("Night Color active ({temp} K, {mode})")
    } else {
        "Night Color disabled".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kscreen_doctor_skips_disabled_first_output_and_picks_enabled_second() {
        let sample = "\
\x1b[01;32mOutput: 1 HDMI-A-1\x1b[0;0m
\tdisabled
\tconnected
\tpriority 0
\tHDMI
\tModes:  1:1920x1080@60*!  2:1280x720@60
\tGeometry: 0,0 1920x1080
\tScale: 1
\tRotation: 1
\x1b[01;32mOutput: 2 eDP-1 c4b82e10-1234-5678\x1b[0;0m
\tenabled
\tconnected
\tpriority 1
\tPanel
\tModes:  1:1920x1080@144.00*!  2:1920x1080@60.00
\tGeometry: 0,0 1280x720
\tScale: 1.5
\tRotation: 2
";
        let parsed = parse_kscreen_outputs(sample).expect("should find enabled output");
        assert_eq!(parsed.output_name, "eDP-1");
        assert_eq!(parsed.resolution, "1920x1080 @ 144 Hz");
        assert_eq!(parsed.scale_index, Some(3)); // 1.5 -> index 3
        assert_eq!(parsed.orientation_index, Some(1)); // Rotation 2 -> left (index 1)
    }

    #[test]
    fn kscreen_doctor_parses_mobile_dsi_output_with_high_scale() {
        let sample = "\
Output: 1 DSI-1
\tenabled
\tconnected
\tModes:  0:1080x2160@60*!
\tScale: 2.25
\tRotation: 1
";
        let parsed = parse_kscreen_outputs(sample).expect("should parse DSI-1");
        assert_eq!(parsed.output_name, "DSI-1");
        assert_eq!(parsed.resolution, "1080x2160 @ 60 Hz");
        assert_eq!(parsed.scale_index, Some(6)); // 2.25 -> index 6
        assert_eq!(parsed.orientation_index, Some(0)); // normal
    }

    #[test]
    fn kscreen_doctor_returns_none_when_no_output_is_enabled() {
        let sample = "\
Output: 1 HDMI-A-1
\tdisabled
\tdisconnected
\tScale: 1
Output: 2 DP-1
\tdisabled
\tconnected
\tScale: 2
";
        assert!(parse_kscreen_outputs(sample).is_none());
    }

    #[test]
    fn scale_values_cover_desktop_and_mobile_range() {
        assert_eq!(
            SCALE_VALUES,
            &["0.75", "1.0", "1.25", "1.5", "1.75", "2.0", "2.25", "2.5", "3.0"]
        );
        assert_eq!(closest_scale_index(0.75), 0);
        assert_eq!(closest_scale_index(1.0), 1);
        assert_eq!(closest_scale_index(2.25), 6);
        assert_eq!(closest_scale_index(3.0), 8);
    }
}
