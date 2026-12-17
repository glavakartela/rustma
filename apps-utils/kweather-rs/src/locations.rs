// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

use rustma_utils_common::storage;
use serde::{Deserialize, Serialize};
use std::process::Command;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedLocation {
    pub id: String,
    pub name: String,
    pub region: String,
    pub country: String,
    pub latitude: f64,
    pub longitude: f64,
}

impl SavedLocation {
    pub fn subtitle(&self) -> String {
        if self.region.is_empty() {
            self.country.clone()
        } else if self.country.is_empty() {
            self.region.clone()
        } else {
            format!("{}, {}", self.region, self.country)
        }
    }
}

/// Only used when the user passes `--debug-sample` on the command line for UI preview/testing.
pub fn debug_sample_location() -> SavedLocation {
    SavedLocation {
        id: "debug_kyiv".to_string(),
        name: "Kyiv".to_string(),
        region: "Kyiv".to_string(),
        country: "Ukraine".to_string(),
        latitude: 50.4501,
        longitude: 30.5234,
    }
}

/// Loads saved user locations from `~/.local/share/rustma/weather-locations.json`.
/// Never pre-seeds fake cities; returns an empty list if none are saved yet.
pub fn load_locations() -> Vec<SavedLocation> {
    storage::load_json::<Vec<SavedLocation>>("weather-locations.json").unwrap_or_default()
}

pub fn save_locations(locations: &[SavedLocation]) {
    storage::save_json("weather-locations.json", &locations);
}

fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Searches the real Open-Meteo Geocoding API via `curl`.
/// Returns `Err` when offline or the API cannot be reached.
pub fn search_cities(query: &str) -> Result<Vec<SavedLocation>, String> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(Vec::new());
    }

    let url = format!(
        "https://geocoding-api.open-meteo.com/v1/search?name={}&count=10&language=en&format=json",
        url_encode(q)
    );
    let output = Command::new("curl")
        .args(["-sS", "--max-time", "5", &url])
        .output()
        .map_err(|_| "Unable to connect to Open-Meteo".to_string())?;

    if !output.status.success() {
        return Err("Unable to connect to Open-Meteo".to_string());
    }

    let v: serde_json::Value = serde_json::from_slice(&output.stdout)
        .map_err(|_| "Invalid response from Open-Meteo".to_string())?;

    let Some(arr) = v.get("results").and_then(|r| r.as_array()) else {
        return Ok(Vec::new());
    };

    let results: Vec<SavedLocation> = arr
        .iter()
        .filter_map(|item| {
            let name = item.get("name")?.as_str()?.to_string();
            let lat = item.get("latitude")?.as_f64()?;
            let lon = item.get("longitude")?.as_f64()?;
            let region = item
                .get("admin1")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            let country = item
                .get("country")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
            let id = format!(
                "{}_{:.2}_{:.2}",
                name.to_ascii_lowercase().replace(' ', "_"),
                lat,
                lon
            );
            Some(SavedLocation {
                id,
                name,
                region,
                country,
                latitude: lat,
                longitude: lon,
            })
        })
        .collect();

    Ok(results)
}
