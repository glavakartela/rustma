// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

use chrono::{DateTime, Datelike, FixedOffset, Local, Utc};
use rustma_utils_common::storage;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WorldCity {
    pub id: String,
    pub city: String,
    pub region: String,
    /// UTC offset in minutes (e.g. +120 for UTC+2, +330 for Kolkata UTC+5:30).
    pub utc_offset_mins: i32,
}

pub fn catalog() -> Vec<WorldCity> {
    let entries: &[(&str, &str, &str, i32)] = &[
        ("kyiv", "Kyiv", "Ukraine (EET)", 120),
        ("london", "London", "United Kingdom (GMT)", 0),
        ("paris", "Paris", "France (CET)", 60),
        ("berlin", "Berlin", "Germany (CET)", 60),
        ("warsaw", "Warsaw", "Poland (CET)", 60),
        ("madrid", "Madrid", "Spain (CET)", 60),
        ("rome", "Rome", "Italy (CET)", 60),
        ("istanbul", "Istanbul", "Turkey (TRT)", 180),
        ("dubai", "Dubai", "UAE (GST)", 240),
        ("mumbai", "Mumbai", "India (IST)", 330),
        ("bangkok", "Bangkok", "Thailand (ICT)", 420),
        ("singapore", "Singapore", "Singapore (SGT)", 480),
        ("beijing", "Beijing", "China (CST)", 480),
        ("seoul", "Seoul", "South Korea (KST)", 540),
        ("tokyo", "Tokyo", "Japan (JST)", 540),
        ("sydney", "Sydney", "Australia (AEDT)", 660),
        ("auckland", "Auckland", "New Zealand (NZDT)", 780),
        ("new_york", "New York", "United States (EST)", -300),
        ("toronto", "Toronto", "Canada (EST)", -300),
        ("chicago", "Chicago", "United States (CST)", -360),
        ("denver", "Denver", "United States (MST)", -420),
        ("los_angeles", "Los Angeles", "United States (PST)", -480),
        ("sao_paulo", "São Paulo", "Brazil (BRT)", -180),
        ("mexico_city", "Mexico City", "Mexico (CST)", -360),
        ("cairo", "Cairo", "Egypt (EET)", 120),
        ("johannesburg", "Johannesburg", "South Africa (SAST)", 120),
        ("utc", "UTC", "Coordinated Universal Time", 0),
    ];
    entries
        .iter()
        .map(|(id, city, region, off)| WorldCity {
            id: (*id).to_string(),
            city: (*city).to_string(),
            region: (*region).to_string(),
            utc_offset_mins: *off,
        })
        .collect()
}

pub fn load_saved() -> Vec<WorldCity> {
    storage::load_json::<Vec<WorldCity>>("world-clocks.json").unwrap_or_default()
}

pub fn save(cities: &[WorldCity]) {
    storage::save_json("world-clocks.json", &cities);
}

pub fn local_tz_label() -> String {
    let local: DateTime<Local> = Local::now();
    let offset_secs = local.offset().local_minus_utc();
    let sign = if offset_secs >= 0 { "+" } else { "-" };
    let abs_mins = offset_secs.abs() / 60;
    let h = abs_mins / 60;
    let m = abs_mins % 60;
    let tz_name = std::env::var("TZ")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| {
            std::fs::read_to_string("/etc/timezone")
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        })
        .or_else(|| {
            std::fs::read_link("/etc/localtime").ok().and_then(|p| {
                let s = p.to_string_lossy().into_owned();
                s.split("zoneinfo/").nth(1).map(|z| z.to_string())
            })
        })
        .unwrap_or_else(|| "Local Time".to_string());
    if m == 0 {
        format!("{tz_name} · UTC{sign}{h}")
    } else {
        format!("{tz_name} · UTC{sign}{h}:{m:02}")
    }
}

pub fn format_city_time(city: &WorldCity, now_utc: DateTime<Utc>, local_now: DateTime<Local>) -> (String, String) {
    let offset = FixedOffset::east_opt(city.utc_offset_mins * 60)
        .unwrap_or_else(|| FixedOffset::east_opt(0).unwrap());
    let city_dt = now_utc.with_timezone(&offset);
    let time_str = city_dt.format("%H:%M").to_string();

    let local_off_mins = local_now.offset().local_minus_utc() / 60;
    let diff_mins = city.utc_offset_mins - local_off_mins;
    let day_diff = city_dt.num_days_from_ce() - local_now.num_days_from_ce();
    let day_word = match day_diff {
        0 => "Today",
        1 => "Tomorrow",
        -1 => "Yesterday",
        _ => "",
    };

    let diff_str = if diff_mins == 0 {
        "Same time".to_string()
    } else {
        let sign = if diff_mins > 0 { "+" } else { "-" };
        let abs_m = diff_mins.abs();
        if abs_m % 60 == 0 {
            format!("{sign}{}h", abs_m / 60)
        } else {
            format!("{sign}{}h {}m", abs_m / 60, abs_m % 60)
        }
    };

    let subtitle = if day_word.is_empty() {
        format!("{} · {}", city.region, diff_str)
    } else {
        format!("{day_word}, {diff_str}")
    };

    (time_str, subtitle)
}
