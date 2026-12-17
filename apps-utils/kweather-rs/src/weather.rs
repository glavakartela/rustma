// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

use crate::locations::SavedLocation;
use chrono::{Datelike, Local, NaiveDate, Timelike};
use rustma_utils_common::{icons, storage};
use serde::{Deserialize, Serialize};
use slint::Image;
use std::collections::HashMap;
use std::process::Command;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkyTheme {
    ClearDay,
    ClearNight,
    Cloudy,
    Rain,
    Snow,
    Storm,
}

impl SkyTheme {
    pub fn as_index(self) -> i32 {
        match self {
            SkyTheme::ClearDay => 0,
            SkyTheme::ClearNight => 1,
            SkyTheme::Cloudy => 2,
            SkyTheme::Rain => 3,
            SkyTheme::Snow => 4,
            SkyTheme::Storm => 5,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HourlyPoint {
    pub hour_label: String,
    pub temp_c: f32,
    pub weather_code: i32,
    pub is_day: bool,
    pub precip_prob: i32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DailyPoint {
    pub day_label: String,
    pub weather_code: i32,
    pub precip_prob: i32,
    pub min_c: f32,
    pub max_c: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ForecastData {
    pub location_id: String,
    pub temp_c: f32,
    pub feels_like_c: f32,
    pub high_c: f32,
    pub low_c: f32,
    pub humidity: i32,
    pub wind_kmh: f32,
    pub pressure_hpa: f32,
    pub uv_index: f32,
    pub weather_code: i32,
    pub is_day: bool,
    pub sunrise: String,
    pub sunset: String,
    pub updated_label: String,
    pub is_live: bool,
    pub hourly: Vec<HourlyPoint>,
    pub daily: Vec<DailyPoint>,
}

pub fn wmo_info(code: i32, is_day: bool) -> (&'static str, &'static str, SkyTheme) {
    match code {
        0 => (
            "Clear Sky",
            if is_day { "weather-clear" } else { "weather-clear-night" },
            if is_day { SkyTheme::ClearDay } else { SkyTheme::ClearNight },
        ),
        1 => (
            "Mainly Clear",
            if is_day { "weather-few-clouds" } else { "weather-few-clouds-night" },
            if is_day { SkyTheme::ClearDay } else { SkyTheme::ClearNight },
        ),
        2 => (
            "Partly Cloudy",
            if is_day { "weather-clouds" } else { "weather-clouds-night" },
            SkyTheme::Cloudy,
        ),
        3 => ("Overcast", "weather-many-clouds", SkyTheme::Cloudy),
        45 | 48 => ("Foggy", "weather-fog", SkyTheme::Cloudy),
        51 | 53 | 55 | 56 | 57 => (
            "Drizzle",
            if is_day {
                "weather-showers-scattered-day"
            } else {
                "weather-showers-scattered-night"
            },
            SkyTheme::Rain,
        ),
        61 | 63 | 65 | 66 | 67 | 80 | 81 | 82 => (
            "Rain",
            if is_day {
                "weather-showers-day"
            } else {
                "weather-showers-night"
            },
            SkyTheme::Rain,
        ),
        71 | 73 | 75 | 77 | 85 | 86 => ("Snow", "weather-snow", SkyTheme::Snow),
        95 | 96 | 99 => (
            "Thunderstorm",
            if is_day {
                "weather-storm-day"
            } else {
                "weather-storm-night"
            },
            SkyTheme::Storm,
        ),
        _ => ("Partly Cloudy", "weather-clouds", SkyTheme::Cloudy),
    }
}

pub fn weather_svg_icon(name: &str, px: u32) -> Image {
    let bytes: &'static [u8] = match name {
        "weather-clear" => include_bytes!("../assets/weather/weather-clear.svg"),
        "weather-clear-night" => include_bytes!("../assets/weather/weather-clear-night.svg"),
        "weather-few-clouds" => include_bytes!("../assets/weather/weather-few-clouds.svg"),
        "weather-few-clouds-night" => {
            include_bytes!("../assets/weather/weather-few-clouds-night.svg")
        }
        "weather-clouds" => include_bytes!("../assets/weather/weather-clouds.svg"),
        "weather-clouds-night" => include_bytes!("../assets/weather/weather-clouds-night.svg"),
        "weather-many-clouds" => include_bytes!("../assets/weather/weather-many-clouds.svg"),
        "weather-showers-day" => include_bytes!("../assets/weather/weather-showers-day.svg"),
        "weather-showers-night" => include_bytes!("../assets/weather/weather-showers-night.svg"),
        "weather-showers-scattered-day" => {
            include_bytes!("../assets/weather/weather-showers-scattered-day.svg")
        }
        "weather-showers-scattered-night" => {
            include_bytes!("../assets/weather/weather-showers-scattered-night.svg")
        }
        "weather-storm-day" => include_bytes!("../assets/weather/weather-storm-day.svg"),
        "weather-storm-night" => include_bytes!("../assets/weather/weather-storm-night.svg"),
        "weather-snow" => include_bytes!("../assets/weather/weather-snow.svg"),
        "weather-fog" => include_bytes!("../assets/weather/weather-fog.svg"),
        _ => include_bytes!("../assets/weather/weather-clouds.svg"),
    };
    icons::render_svg_bytes(bytes, px, None).unwrap_or_default()
}

pub fn format_temp(temp_c: f32, fahrenheit: bool) -> String {
    let val = if fahrenheit {
        temp_c * 9.0 / 5.0 + 32.0
    } else {
        temp_c
    };
    let rounded = val.round() + 0.0; // avoid -0.0
    format!("{rounded:.0}°")
}

pub fn format_temp_num(temp_c: f32, fahrenheit: bool) -> String {
    let val = if fahrenheit {
        temp_c * 9.0 / 5.0 + 32.0
    } else {
        temp_c
    };
    let rounded = val.round() + 0.0;
    format!("{rounded:.0}")
}

fn load_cache() -> HashMap<String, ForecastData> {
    storage::load_json("weather-cache.json").unwrap_or_default()
}

fn save_cache_entry(data: &ForecastData) {
    let mut map = load_cache();
    map.insert(data.location_id.clone(), data.clone());
    storage::save_json("weather-cache.json", &map);
}

pub fn load_cached(loc: &SavedLocation) -> Option<ForecastData> {
    let mut cached = load_cache().remove(&loc.id)?;
    cached.is_live = false;
    Some(cached)
}

/// Sample forecast ONLY used when `--debug-sample` CLI flag is explicitly passed for visual testing.
pub fn debug_sample_forecast(loc: &SavedLocation) -> ForecastData {
    let now = Local::now();
    let hour = now.hour() as i32;
    let hourly: Vec<HourlyPoint> = (0..12)
        .map(|i| {
            let h = (hour + i) % 24;
            let code = match i {
                0..=3 => 1,
                4..=7 => 2,
                8..=9 => 61,
                _ => 1,
            };
            let temp = 16.0 + ((i as f32) * 0.5).sin() * 3.0;
            HourlyPoint {
                hour_label: if i == 0 {
                    "Now".to_string()
                } else {
                    format!("{h:02}:00")
                },
                temp_c: temp,
                weather_code: code,
                is_day: (7..=19).contains(&h),
                precip_prob: if code == 61 { 60 } else if code == 2 { 20 } else { 5 },
            }
        })
        .collect();

    const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    let wd0 = now.weekday().num_days_from_monday() as usize;
    let spec: &[(i32, i32, f32, f32)] = &[
        (1, 10, 10.0, 19.0),
        (2, 20, 9.0, 17.0),
        (61, 65, 8.0, 14.0),
        (0, 5, 11.0, 21.0),
        (1, 10, 12.0, 22.0),
        (2, 25, 10.0, 18.0),
        (0, 5, 11.0, 20.0),
    ];
    let daily: Vec<DailyPoint> = spec
        .iter()
        .enumerate()
        .map(|(i, &(code, prob, min_c, max_c))| DailyPoint {
            day_label: if i == 0 {
                "Today".to_string()
            } else {
                WEEKDAYS[(wd0 + i) % 7].to_string()
            },
            weather_code: code,
            precip_prob: prob,
            min_c,
            max_c,
        })
        .collect();

    ForecastData {
        location_id: loc.id.clone(),
        temp_c: 17.0,
        feels_like_c: 16.0,
        high_c: 19.0,
        low_c: 10.0,
        humidity: 58,
        wind_kmh: 12.0,
        pressure_hpa: 1018.0,
        uv_index: 4.5,
        weather_code: 1,
        is_day: true,
        sunrise: "06:24".to_string(),
        sunset: "19:48".to_string(),
        updated_label: "Updated at 12:00".to_string(),
        is_live: true,
        hourly,
        daily,
    }
}

fn parse_day_label(iso_date: &str, idx: usize) -> String {
    if idx == 0 {
        return "Today".to_string();
    }
    if let Ok(d) = NaiveDate::parse_from_str(iso_date, "%Y-%m-%d") {
        return d.format("%a %e").to_string().replace("  ", " ");
    }
    iso_date.to_string()
}

fn extract_hhmm(iso: &str) -> String {
    iso.split('T')
        .nth(1)
        .map(|t| t.chars().take(5).collect())
        .unwrap_or_else(|| "07:00".to_string())
}

/// Fetches real live weather from Open-Meteo API via `curl`.
pub fn fetch_live_forecast(loc: &SavedLocation) -> Option<ForecastData> {
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={:.4}&longitude={:.4}&current=temperature_2m,relative_humidity_2m,apparent_temperature,is_day,weather_code,surface_pressure,wind_speed_10m&hourly=temperature_2m,weather_code,precipitation_probability,is_day&daily=weather_code,temperature_2m_max,temperature_2m_min,sunrise,sunset,uv_index_max,precipitation_probability_max&timezone=auto&forecast_days=7",
        loc.latitude, loc.longitude
    );
    let output = Command::new("curl")
        .args(["-sS", "--max-time", "6", &url])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let root: serde_json::Value = serde_json::from_slice(&output.stdout).ok()?;
    let cur = root.get("current")?;

    let temp_c = cur.get("temperature_2m")?.as_f64()? as f32;
    let feels_like_c = cur
        .get("apparent_temperature")
        .and_then(|v| v.as_f64())
        .unwrap_or(temp_c as f64) as f32;
    let humidity = cur
        .get("relative_humidity_2m")
        .and_then(|v| v.as_i64())
        .unwrap_or(50) as i32;
    let wind_kmh = cur
        .get("wind_speed_10m")
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0) as f32;
    let pressure_hpa = cur
        .get("surface_pressure")
        .and_then(|v| v.as_f64())
        .unwrap_or(1013.0) as f32;
    let weather_code = cur.get("weather_code").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
    let is_day = cur.get("is_day").and_then(|v| v.as_i64()).unwrap_or(1) == 1;
    let cur_time_prefix = cur
        .get("time")
        .and_then(|v| v.as_str())
        .map(|s| s.chars().take(13).collect::<String>())
        .unwrap_or_default();

    // Parse hourly
    let mut hourly = Vec::new();
    if let Some(h_obj) = root.get("hourly") {
        let times = h_obj.get("time").and_then(|v| v.as_array());
        let temps = h_obj.get("temperature_2m").and_then(|v| v.as_array());
        let codes = h_obj.get("weather_code").and_then(|v| v.as_array());
        let probs = h_obj
            .get("precipitation_probability")
            .and_then(|v| v.as_array());
        let days = h_obj.get("is_day").and_then(|v| v.as_array());

        if let (Some(times), Some(temps), Some(codes)) = (times, temps, codes) {
            let start_idx = times
                .iter()
                .position(|t| {
                    t.as_str()
                        .map(|s| s.starts_with(&cur_time_prefix))
                        .unwrap_or(false)
                })
                .unwrap_or(0);
            for (offset, i) in (start_idx..(start_idx + 18).min(times.len())).enumerate() {
                let t_str = times[i].as_str().unwrap_or("");
                let hhmm = extract_hhmm(t_str);
                hourly.push(HourlyPoint {
                    hour_label: if offset == 0 {
                        "Now".to_string()
                    } else {
                        hhmm
                    },
                    temp_c: temps.get(i).and_then(|v| v.as_f64()).unwrap_or(temp_c as f64) as f32,
                    weather_code: codes.get(i).and_then(|v| v.as_i64()).unwrap_or(0) as i32,
                    is_day: days
                        .and_then(|d| d.get(i))
                        .and_then(|v| v.as_i64())
                        .unwrap_or(1)
                        == 1,
                    precip_prob: probs
                        .and_then(|p| p.get(i))
                        .and_then(|v| v.as_i64())
                        .unwrap_or(0) as i32,
                });
            }
        }
    }

    // Parse daily
    let mut daily = Vec::new();
    let mut sunrise = "07:00".to_string();
    let mut sunset = "17:00".to_string();
    let mut uv_index = 0.0f32;
    if let Some(d_obj) = root.get("daily") {
        let dates = d_obj.get("time").and_then(|v| v.as_array());
        let maxes = d_obj.get("temperature_2m_max").and_then(|v| v.as_array());
        let mins = d_obj.get("temperature_2m_min").and_then(|v| v.as_array());
        let codes = d_obj.get("weather_code").and_then(|v| v.as_array());
        let probs = d_obj
            .get("precipitation_probability_max")
            .and_then(|v| v.as_array());

        if let Some(sr) = d_obj
            .get("sunrise")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
            .and_then(|v| v.as_str())
        {
            sunrise = extract_hhmm(sr);
        }
        if let Some(ss) = d_obj
            .get("sunset")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
            .and_then(|v| v.as_str())
        {
            sunset = extract_hhmm(ss);
        }
        if let Some(uv) = d_obj
            .get("uv_index_max")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
            .and_then(|v| v.as_f64())
        {
            uv_index = uv as f32;
        }

        if let (Some(dates), Some(maxes), Some(mins), Some(codes)) = (dates, maxes, mins, codes) {
            for i in 0..dates.len().min(7) {
                daily.push(DailyPoint {
                    day_label: parse_day_label(dates[i].as_str().unwrap_or(""), i),
                    weather_code: codes.get(i).and_then(|v| v.as_i64()).unwrap_or(0) as i32,
                    precip_prob: probs
                        .and_then(|p| p.get(i))
                        .and_then(|v| v.as_i64())
                        .unwrap_or(0) as i32,
                    min_c: mins.get(i).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32,
                    max_c: maxes.get(i).and_then(|v| v.as_f64()).unwrap_or(10.0) as f32,
                });
            }
        }
    }

    let high_c = daily.first().map(|d| d.max_c).unwrap_or(temp_c + 3.0);
    let low_c = daily.first().map(|d| d.min_c).unwrap_or(temp_c - 3.0);
    let updated_label = format!("Updated at {}", Local::now().format("%H:%M"));

    let data = ForecastData {
        location_id: loc.id.clone(),
        temp_c,
        feels_like_c,
        high_c,
        low_c,
        humidity,
        wind_kmh,
        pressure_hpa,
        uv_index,
        weather_code,
        is_day,
        sunrise,
        sunset,
        updated_label,
        is_live: true,
        hourly,
        daily,
    };
    save_cache_entry(&data);
    Some(data)
}
