// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Battery & Power backend (`/sys/class/power_supply/*`, `powerprofilesctl`, `powerdevilrc`).

use super::{has_tool, kconfig_path, run_cmd};
use crate::config;
use std::fs;
use std::path::PathBuf;

pub const POWER_PROFILES: &[&str] = &["power-saver", "balanced", "performance"];
pub const DIM_TIMEOUT_SECS: &[i32] = &[60, 120, 300, 600, 0];
pub const SUSPEND_TIMEOUT_SECS: &[i32] = &[120, 300, 600, 1800, 0];

#[derive(Clone, Debug)]
pub struct PowerState {
    pub has_battery: bool,
    pub percentage: i32,
    pub status_text: String,
    pub power_draw: String,
    pub health_text: String,
    pub cycles_text: String,
    pub technology: String,
    pub model_text: String,
    pub profile_index: i32,
    pub dim_index: i32,
    pub suspend_index: i32,
    pub note: String,
}

fn read_trim(path: &PathBuf) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn read_f64(path: &PathBuf) -> Option<f64> {
    read_trim(path)?.parse::<f64>().ok()
}

pub fn power_state() -> PowerState {
    let mut has_battery = false;
    let mut percentage = 100;
    let mut status_text = "AC Power".to_string();
    let mut power_draw = "—".to_string();
    let mut health_text = "—".to_string();
    let mut cycles_text = "—".to_string();
    let mut technology = "—".to_string();
    let mut model_text = "—".to_string();

    if let Ok(entries) = fs::read_dir("/sys/class/power_supply") {
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        for p in paths {
            let ptype = read_trim(&p.join("type")).unwrap_or_default();
            if ptype == "Battery" {
                has_battery = true;
                percentage = read_f64(&p.join("capacity")).unwrap_or(0.0).round().clamp(0.0, 100.0) as i32;
                status_text = read_trim(&p.join("status")).unwrap_or_else(|| "Unknown".into());

                if let Some(uw) = read_f64(&p.join("power_now")) {
                    power_draw = format!("{:.2} W", uw.abs() / 1_000_000.0);
                } else if let (Some(ua), Some(uv)) = (read_f64(&p.join("current_now")), read_f64(&p.join("voltage_now"))) {
                    let watts = (ua.abs() * uv.abs()) / 1_000_000_000_000.0;
                    power_draw = format!("{watts:.2} W ({:.2} V)", uv / 1_000_000.0);
                }

                // Battery health: energy_full / energy_full_design OR charge_full / charge_full_design
                let health_pair = match (read_f64(&p.join("energy_full")), read_f64(&p.join("energy_full_design"))) {
                    (Some(f), Some(d)) if d > 0.0 => Some((f, d, "Wh", 1_000_000.0)),
                    _ => match (read_f64(&p.join("charge_full")), read_f64(&p.join("charge_full_design"))) {
                        (Some(f), Some(d)) if d > 0.0 => Some((f, d, "mAh", 1_000.0)),
                        _ => None,
                    },
                };
                if let Some((full, design, unit, div)) = health_pair {
                    let pct = ((full / design) * 100.0).round().clamp(0.0, 120.0) as i32;
                    health_text = format!("{pct}% ({:.0} / {:.0} {unit})", full / div, design / div);
                }

                if let Some(cyc) = read_trim(&p.join("cycle_count")) {
                    if cyc != "0" && cyc != "-1" {
                        cycles_text = cyc;
                    } else {
                        cycles_text = "Not reported".into();
                    }
                } else {
                    cycles_text = "Not reported".into();
                }

                technology = read_trim(&p.join("technology")).unwrap_or_else(|| "Unknown".into());
                let mfg = read_trim(&p.join("manufacturer")).unwrap_or_default();
                let mdl = read_trim(&p.join("model_name")).unwrap_or_default();
                model_text = format!("{mfg} {mdl}").trim().to_string();
                if model_text.is_empty() {
                    model_text = p.file_name().unwrap_or_default().to_string_lossy().to_string();
                }
                break;
            }
        }
    }

    // Power profile
    let mut profile_index = config::read_value("Power", "Profile")
        .and_then(|v| POWER_PROFILES.iter().position(|p| *p == v))
        .unwrap_or(1) as i32;
    let mut note = String::new();
    if has_tool("powerprofilesctl") {
        let (ok, out, _) = run_cmd("powerprofilesctl", &["get"]);
        if ok {
            let trimmed = out.trim();
            if let Some(pos) = POWER_PROFILES.iter().position(|p| *p == trimmed) {
                profile_index = pos as i32;
            }
            note = format!("Active power profile: {trimmed}");
        }
    }

    let dim_val: i32 = config::read_value("Power", "DimTimeout")
        .and_then(|v| v.parse().ok())
        .unwrap_or(120);
    let dim_index = DIM_TIMEOUT_SECS.iter().position(|&s| s == dim_val).unwrap_or(1) as i32;

    let susp_val: i32 = config::read_value("Power", "SuspendTimeout")
        .and_then(|v| v.parse().ok())
        .unwrap_or(300);
    let suspend_index = SUSPEND_TIMEOUT_SECS.iter().position(|&s| s == susp_val).unwrap_or(1) as i32;

    PowerState {
        has_battery,
        percentage,
        status_text,
        power_draw,
        health_text,
        cycles_text,
        technology,
        model_text,
        profile_index,
        dim_index,
        suspend_index,
        note,
    }
}

pub fn set_power_profile(index: i32) -> String {
    let idx = index.clamp(0, (POWER_PROFILES.len() - 1) as i32) as usize;
    let prof = POWER_PROFILES[idx];
    config::write_value("Power", "Profile", prof);
    if has_tool("powerprofilesctl") {
        let (ok, _, err) = run_cmd("powerprofilesctl", &["set", prof]);
        if ok {
            return format!("Power profile switched to {prof}");
        }
        return format!("Saved {prof} ({})", err.lines().next().unwrap_or("daemon inactive").trim());
    }
    format!("Saved power profile: {prof}")
}

pub fn set_dim_timeout(index: i32) {
    let idx = index.clamp(0, (DIM_TIMEOUT_SECS.len() - 1) as i32) as usize;
    let secs = DIM_TIMEOUT_SECS[idx];
    config::write_value("Power", "DimTimeout", &secs.to_string());
    let pd = kconfig_path("powerdevilrc");
    config::write_value_in(&pd, "Battery][DimDisplay", "idleTime", &(secs * 1000).to_string());
}

pub fn set_suspend_timeout(index: i32) {
    let idx = index.clamp(0, (SUSPEND_TIMEOUT_SECS.len() - 1) as i32) as usize;
    let secs = SUSPEND_TIMEOUT_SECS[idx];
    config::write_value("Power", "SuspendTimeout", &secs.to_string());
    let pd = kconfig_path("powerdevilrc");
    config::write_value_in(&pd, "Battery][SuspendSession", "idleTime", &(secs * 1000).to_string());
}
