// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

mod locations;
mod weather;

use locations::SavedLocation;
use rustma_utils_common::{icons, snapshot};
use slint::{ModelRc, SharedString, VecModel};
use std::sync::{Arc, Mutex};
use weather::ForecastData;

slint::include_modules!();

/// View state matching KWeather QML pages:
/// 0 = Empty (DefaultPage: no locations added)
/// 1 = Loading (fetching live weather, no cache yet)
/// 2 = Ready (live or real cached forecast)
/// 3 = Error (offline / fetch failed and no cached forecast)
struct AppState {
    locations: Vec<SavedLocation>,
    active_index: usize,
    fahrenheit: bool,
    forecast: Option<ForecastData>,
    fetch_failed: bool,
    search_results: Vec<SavedLocation>,
    theme_override: Option<i32>,
    debug_sample: bool,
}

fn sync_forecast_ui(ui: &MainWindow, state: &AppState) {
    ui.set_use_fahrenheit(state.fahrenheit);

    if state.locations.is_empty() {
        ui.set_view_state(0);
        ui.set_city_name("Weather".into());
        return;
    }

    let loc = &state.locations[state.active_index];
    ui.set_city_name(loc.name.clone().into());

    let Some(f) = &state.forecast else {
        ui.set_view_state(if state.fetch_failed { 3 } else { 1 });
        return;
    };

    ui.set_view_state(2);
    let fahr = state.fahrenheit;
    let (desc, icon_name, sky_theme) = weather::wmo_info(f.weather_code, f.is_day);

    ui.set_updated_text(f.updated_label.clone().into());
    ui.set_sky_theme(state.theme_override.unwrap_or_else(|| sky_theme.as_index()));
    ui.set_temp_number(weather::format_temp_num(f.temp_c, fahr).into());
    ui.set_temp_unit(if fahr { "°F" } else { "°C" }.into());
    ui.set_condition_text(desc.into());
    ui.set_condition_icon(weather::weather_svg_icon(icon_name, 96));
    ui.set_feels_like_text(format!("Feels like {}", weather::format_temp(f.feels_like_c, fahr)).into());
    ui.set_hi_lo_text(
        format!(
            "H: {}  L: {}",
            weather::format_temp(f.high_c, fahr),
            weather::format_temp(f.low_c, fahr)
        )
        .into(),
    );

    ui.set_humidity_text(format!("{}%", f.humidity).into());
    ui.set_wind_text(format!("{:.0} km/h", f.wind_kmh).into());
    ui.set_pressure_text(format!("{:.0} hPa", f.pressure_hpa).into());
    ui.set_uv_text(format!("{:.1}", f.uv_index).into());
    ui.set_sunrise_text(f.sunrise.clone().into());
    ui.set_sunset_text(f.sunset.clone().into());

    let hourly: Vec<HourlyItem> = f
        .hourly
        .iter()
        .map(|h| {
            let (_, ic, _) = weather::wmo_info(h.weather_code, h.is_day);
            HourlyItem {
                hour: h.hour_label.clone().into(),
                temp: weather::format_temp(h.temp_c, fahr).into(),
                precip: format!("{}%", h.precip_prob).into(),
                has_precip: h.precip_prob >= 15,
                icon: weather::weather_svg_icon(ic, 84),
            }
        })
        .collect();
    ui.set_hourly(ModelRc::new(VecModel::from(hourly)));

    let week_min = f
        .daily
        .iter()
        .map(|d| d.min_c)
        .fold(f32::INFINITY, f32::min);
    let week_max = f
        .daily
        .iter()
        .map(|d| d.max_c)
        .fold(f32::NEG_INFINITY, f32::max);
    let span = (week_max - week_min).max(1.0);

    let daily: Vec<DailyItem> = f
        .daily
        .iter()
        .map(|d| {
            let (desc_d, ic, _) = weather::wmo_info(d.weather_code, true);
            let start = ((d.min_c - week_min) / span).clamp(0.0, 0.92);
            let width = ((d.max_c - d.min_c) / span).clamp(0.08, 1.0 - start);
            DailyItem {
                day: d.day_label.clone().into(),
                description: desc_d.into(),
                precip: format!("{}%", d.precip_prob).into(),
                has_precip: d.precip_prob >= 15,
                min_temp: weather::format_temp(d.min_c, fahr).into(),
                max_temp: weather::format_temp(d.max_c, fahr).into(),
                bar_start: start,
                bar_width: width,
                icon: weather::weather_svg_icon(ic, 78),
            }
        })
        .collect();
    ui.set_daily(ModelRc::new(VecModel::from(daily)));
}

fn sync_locations_ui(ui: &MainWindow, state: &AppState) {
    let active_id = state
        .locations
        .get(state.active_index)
        .map(|l| l.id.as_str())
        .unwrap_or("");
    let items: Vec<LocationItem> = state
        .locations
        .iter()
        .map(|l| LocationItem {
            id: l.id.clone().into(),
            name: l.name.clone().into(),
            subtitle: l.subtitle().into(),
            is_active: l.id == active_id,
        })
        .collect();
    ui.set_saved_locations(ModelRc::new(VecModel::from(items)));
}

fn sync_search_results_ui(ui: &MainWindow, state: &AppState) {
    let items: Vec<SearchCityItem> = state
        .search_results
        .iter()
        .map(|c| SearchCityItem {
            id: c.id.clone().into(),
            name: c.name.clone().into(),
            subtitle: c.subtitle().into(),
            latitude: c.latitude as f32,
            longitude: c.longitude as f32,
        })
        .collect();
    ui.set_search_results(ModelRc::new(VecModel::from(items)));
}

fn trigger_async_fetch(ui: &MainWindow, state: &Arc<Mutex<AppState>>) {
    let loc = {
        let mut s = state.lock().unwrap();
        if s.debug_sample || s.locations.is_empty() {
            return;
        }
        s.fetch_failed = false;
        if s.forecast.is_none() {
            ui.set_view_state(1);
        }
        s.locations[s.active_index].clone()
    };
    ui.set_loading(true);
    let weak = ui.as_weak();
    let st_weak = Arc::downgrade(state);

    let loc_id = loc.id.clone();
    std::thread::spawn(move || {
        let fetched = weather::fetch_live_forecast(&loc);
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else { return };
            ui.set_loading(false);
            if let Some(st) = st_weak.upgrade() {
                let mut s = st.lock().unwrap();
                let still_active = s
                    .locations
                    .get(s.active_index)
                    .map(|l| l.id == loc_id)
                    .unwrap_or(false);
                if !still_active {
                    return;
                }
                match fetched {
                    Some(data) => {
                        s.forecast = Some(data);
                        s.fetch_failed = false;
                        sync_forecast_ui(&ui, &s);
                    }
                    None => {
                        s.fetch_failed = true;
                        if let Some(ref mut cached) = s.forecast {
                            if !cached.updated_label.contains("Cached") {
                                cached.updated_label = format!("Cached · {}", cached.updated_label);
                            }
                        }
                        sync_forecast_ui(&ui, &s);
                    }
                }
            }
        });
    });
}

pub fn run_with_args(args: &[String]) -> i32 {
    snapshot::install_headless_if_requested();

    let debug_sample = args.iter().skip(1).any(|a| a == "--debug-sample");

    let ui = MainWindow::new().expect("failed to create MainWindow");
    ui.set_icon_location(icons::breeze_icon("find-location", 60));
    ui.set_icon_refresh(icons::breeze_icon("view-refresh", 60));
    ui.set_icon_back(icons::breeze_icon("go-previous", 60));
    ui.set_icon_add(icons::breeze_icon("list-add", 54));
    ui.set_icon_delete(icons::breeze_icon("edit-delete", 54));
    ui.set_icon_close(icons::breeze_icon("window-close", 54));
    ui.set_icon_offline(icons::breeze_icon("network-disconnect", 144));
    ui.set_icon_weather_hero(weather::weather_svg_icon("weather-few-clouds", 192));

    let theme_override = std::env::var("RUSTMA_KWEATHER_THEME").ok().and_then(|t| {
        match t.to_ascii_lowercase().as_str() {
            "clear" | "day" => Some(0),
            "night" => Some(1),
            "cloudy" => Some(2),
            "rain" => Some(3),
            "snow" => Some(4),
            "storm" => Some(5),
            _ => None,
        }
    });

    let (locs, initial_forecast, initial_failed) = if debug_sample {
        let loc = locations::debug_sample_location();
        let fc = weather::debug_sample_forecast(&loc);
        (vec![loc], Some(fc), false)
    } else {
        let locs = locations::load_locations();
        let cached = locs.first().and_then(weather::load_cached);
        let failed = !locs.is_empty() && cached.is_none() && std::env::var_os("RUSTMA_HEADLESS").is_some();
        (locs, cached, failed)
    };

    let state = Arc::new(Mutex::new(AppState {
        locations: locs,
        active_index: 0,
        fahrenheit: false,
        forecast: initial_forecast,
        fetch_failed: initial_failed,
        search_results: Vec::new(),
        theme_override,
        debug_sample,
    }));

    if std::env::var_os("RUSTMA_KWEATHER_LOCATIONS").is_some() {
        ui.set_locations_open(true);
    }

    {
        let s = state.lock().unwrap();
        sync_forecast_ui(&ui, &s);
        sync_locations_ui(&ui, &s);
        sync_search_results_ui(&ui, &s);
    }

    if !debug_sample && std::env::var_os("RUSTMA_HEADLESS").is_none() {
        trigger_async_fetch(&ui, &state);
    }

    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_toggle_unit(move || {
            let mut s = st.lock().unwrap();
            s.fahrenheit = !s.fahrenheit;
            if let Some(ui) = weak.upgrade() {
                sync_forecast_ui(&ui, &s);
            }
        });
    }

    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_refresh_requested(move || {
            if let Some(ui) = weak.upgrade() {
                trigger_async_fetch(&ui, &st);
            }
        });
    }

    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_select_location(move |id: SharedString| {
            let mut s = st.lock().unwrap();
            if let Some(idx) = s.locations.iter().position(|l| l.id == id.as_str()) {
                s.active_index = idx;
                s.fetch_failed = false;
                s.forecast = if s.debug_sample {
                    Some(weather::debug_sample_forecast(&s.locations[idx]))
                } else {
                    weather::load_cached(&s.locations[idx])
                };
                if let Some(ui) = weak.upgrade() {
                    sync_forecast_ui(&ui, &s);
                    sync_locations_ui(&ui, &s);
                    let is_dbg = s.debug_sample;
                    drop(s);
                    if !is_dbg {
                        trigger_async_fetch(&ui, &st);
                    }
                }
            }
        });
    }

    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_remove_location(move |id: SharedString| {
            let mut s = st.lock().unwrap();
            if let Some(pos) = s.locations.iter().position(|l| l.id == id.as_str()) {
                s.locations.remove(pos);
                if !s.debug_sample {
                    locations::save_locations(&s.locations);
                }
                if s.locations.is_empty() {
                    s.active_index = 0;
                    s.forecast = None;
                    s.fetch_failed = false;
                } else {
                    if s.active_index >= s.locations.len() {
                        s.active_index = s.locations.len() - 1;
                    }
                    s.forecast = weather::load_cached(&s.locations[s.active_index]);
                    s.fetch_failed = false;
                }
                if let Some(ui) = weak.upgrade() {
                    sync_forecast_ui(&ui, &s);
                    sync_locations_ui(&ui, &s);
                    let need_fetch = !s.debug_sample && !s.locations.is_empty();
                    drop(s);
                    if need_fetch {
                        trigger_async_fetch(&ui, &st);
                    }
                }
            }
        });
    }

    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_search_cities(move |q: SharedString| {
            let query = q.to_string();
            let Some(ui) = weak.upgrade() else { return };
            let trimmed = query.trim().to_string();
            if trimmed.is_empty() {
                ui.set_searching(false);
                ui.set_search_error("".into());
                let mut s = st.lock().unwrap();
                s.search_results.clear();
                sync_search_results_ui(&ui, &s);
                return;
            }
            if trimmed.len() < 2 {
                return;
            }
            ui.set_searching(true);
            ui.set_search_error("".into());
            let w2 = weak.clone();
            let st_w = Arc::downgrade(&st);
            std::thread::spawn(move || {
                let res = locations::search_cities(&trimmed);
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = w2.upgrade() else { return };
                    ui.set_searching(false);
                    if let Some(st) = st_w.upgrade() {
                        let mut s = st.lock().unwrap();
                        match res {
                            Ok(results) => {
                                ui.set_search_error("".into());
                                s.search_results = results;
                            }
                            Err(msg) => {
                                ui.set_search_error(msg.into());
                                s.search_results.clear();
                            }
                        }
                        sync_search_results_ui(&ui, &s);
                    }
                });
            });
        });
    }

    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_add_searched_city(move |idx| {
            let mut s = st.lock().unwrap();
            let Some(chosen) = s.search_results.get(idx as usize).cloned() else {
                return;
            };
            if let Some(existing) = s.locations.iter().position(|l| l.id == chosen.id) {
                s.active_index = existing;
            } else {
                s.locations.push(chosen);
                s.active_index = s.locations.len() - 1;
                if !s.debug_sample {
                    locations::save_locations(&s.locations);
                }
            }
            s.fetch_failed = false;
            s.forecast = weather::load_cached(&s.locations[s.active_index]);
            if let Some(ui) = weak.upgrade() {
                sync_forecast_ui(&ui, &s);
                sync_locations_ui(&ui, &s);
                let is_dbg = s.debug_sample;
                drop(s);
                if !is_dbg {
                    trigger_async_fetch(&ui, &st);
                }
            }
        });
    }

    let snap_tag = std::env::var("RUSTMA_SNAPSHOT_TAG").unwrap_or_else(|_| "kweather".to_string());
    snapshot::arm(&ui, &snap_tag);

    ui.run().expect("kweather-rs event loop failed");
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_temp_formatting() {
        assert_eq!(weather::format_temp(0.0, false), "0°");
        assert_eq!(weather::format_temp(0.0, true), "32°");
        assert_eq!(weather::format_temp(100.0, true), "212°");
        assert_eq!(weather::format_temp(-0.1, false), "0°");
    }

    #[test]
    fn test_wmo_mapping() {
        assert_eq!(weather::wmo_info(0, true).0, "Clear Sky");
        assert_eq!(weather::wmo_info(61, true).0, "Rain");
        assert_eq!(weather::wmo_info(71, true).0, "Snow");
        assert_eq!(weather::wmo_info(95, false).0, "Thunderstorm");
    }
}
