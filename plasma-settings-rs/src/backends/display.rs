// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Display & Screen + Night Color backends (`/sys/class/backlight`, `kscreen-doctor`, `kwinrc`).

use super::{has_tool, kconfig_path, kwin_reconfigure, run_cmd, strip_ansi};
use crate::config;
use std::fs;
use std::path::PathBuf;

pub const SCALE_VALUES: &[&str] = &["0.5", "0.75", "1", "1.25", "1.5", "1.75", "2", "2.5", "3"];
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

fn find_backlight() -> Option<PathBuf> {
    let dir = fs::read_dir("/sys/class/backlight").ok()?;
    let mut entries: Vec<PathBuf> = dir.flatten().map(|e| e.path()).collect();
    entries.sort();
    entries.into_iter().next()
}

fn read_backlight_pct() -> Option<i32> {
    let bl = find_backlight()?;
    let cur: f64 = fs::read_to_string(bl.join("brightness")).ok()?.trim().parse().ok()?;
    let max: f64 = fs::read_to_string(bl.join("max_brightness")).ok()?.trim().parse().ok()?;
    if max <= 0.0 {
        return None;
    }
    Some(((cur / max) * 100.0).round().clamp(0.0, 100.0) as i32)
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
    let mut scale_index: i32 = config::read_value("Display", "ScaleIndex")
        .and_then(|v| v.parse().ok())
        .unwrap_or(2); // 100%
    let mut orientation_index: i32 = config::read_value("Display", "OrientationIndex")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);

    if has_graphical_session() && has_tool("kscreen-doctor") {
        let (ok, out, _) = run_cmd("kscreen-doctor", &["-o"]);
        if ok {
            let clean = strip_ansi(&out);
            let mut in_first_enabled = false;
            for line in clean.lines() {
                let l = line.trim();
                if l.starts_with("Output:") {
                    // "Output: 1 eDP-1 ..."
                    let parts: Vec<&str> = l.split_whitespace().collect();
                    if parts.len() >= 3 && output_name.is_empty() {
                        output_name = parts[2].to_string();
                        in_first_enabled = true;
                    } else {
                        in_first_enabled = false;
                    }
                } else if in_first_enabled {
                    if let Some(rest) = l.strip_prefix("Scale:") {
                        if let Ok(sc) = rest.trim().parse::<f32>() {
                            // Find closest scale index
                            let mut best = 2usize;
                            let mut best_diff = f32::MAX;
                            for (i, s) in SCALE_VALUES.iter().enumerate() {
                                if let Ok(v) = s.parse::<f32>() {
                                    let d = (v - sc).abs();
                                    if d < best_diff {
                                        best_diff = d;
                                        best = i;
                                    }
                                }
                            }
                            scale_index = best as i32;
                        }
                    } else if let Some(rest) = l.strip_prefix("Rotation:") {
                        let r = rest.trim();
                        orientation_index = match r {
                            "1" | "normal" => 0,
                            "2" | "left" => 1,
                            "8" | "right" => 2,
                            "4" | "inverted" => 3,
                            _ => 0,
                        };
                    } else if l.contains("Modes:") || l.contains('*') {
                        // Look for token ending with `*!` or `*`
                        for tok in l.split_whitespace() {
                            if tok.contains('*') {
                                let clean_tok = tok.trim_end_matches(&['*', '!'][..]);
                                if let Some((_, res_part)) = clean_tok.split_once(':') {
                                    resolution = res_part.replace('@', " @ ");
                                    if !resolution.ends_with("Hz") {
                                        resolution.push_str(" Hz");
                                    }
                                    break;
                                }
                            }
                        }
                    }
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

    if has_tool("brightnessctl") {
        let arg = format!("{pct}%");
        let (ok, _, _) = run_cmd("brightnessctl", &["set", &arg]);
        if ok {
            return format!("Brightness set to {pct}%");
        }
    }

    if let Some(bl) = find_backlight() {
        if let Ok(max_str) = fs::read_to_string(bl.join("max_brightness")) {
            if let Ok(max) = max_str.trim().parse::<f64>() {
                let raw = ((pct as f64 / 100.0) * max).round() as u64;
                if fs::write(bl.join("brightness"), raw.to_string()).is_ok() {
                    return format!("Brightness set to {pct}%");
                }
                // Try PowerDevil D-Bus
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
        }
    }
    format!("Brightness target saved ({pct}%)")
}

pub fn set_display_scale(output_name: &str, scale_index: i32) -> String {
    let idx = scale_index.clamp(0, (SCALE_VALUES.len() - 1) as i32) as usize;
    config::write_value("Display", "ScaleIndex", &idx.to_string());
    let val = SCALE_VALUES[idx];
    if has_graphical_session() && has_tool("kscreen-doctor") && !output_name.is_empty() {
        let arg = format!("output.{output_name}.scale.{val}");
        let (ok, _, err) = run_cmd("kscreen-doctor", &[&arg]);
        if ok {
            return format!("Scale set to {}%", (val.parse::<f32>().unwrap_or(1.0) * 100.0) as i32);
        }
        return format!("Scale saved (kscreen-doctor: {})", err.lines().next().unwrap_or("err"));
    }
    format!("Scale set to {}%", (val.parse::<f32>().unwrap_or(1.0) * 100.0) as i32)
}

pub fn set_display_orientation(output_name: &str, orientation_index: i32) -> String {
    let idx = orientation_index.clamp(0, (ORIENTATION_VALUES.len() - 1) as i32) as usize;
    config::write_value("Display", "OrientationIndex", &idx.to_string());
    let val = ORIENTATION_VALUES[idx];
    if has_graphical_session() && has_tool("kscreen-doctor") && !output_name.is_empty() {
        let arg = format!("output.{output_name}.rotation.{val}");
        let (ok, _, err) = run_cmd("kscreen-doctor", &[&arg]);
        if ok {
            return format!("Orientation set to {val}");
        }
        return format!("Orientation saved ({})", err.lines().next().unwrap_or("err"));
    }
    format!("Orientation set to {val}")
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
