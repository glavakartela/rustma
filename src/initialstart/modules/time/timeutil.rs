// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2023 by Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::env;
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

pub const FORMAT24H: &str = "HH:mm:ss";
pub const FORMAT12H: &str = "h:mm:ss ap";

const KDE_GLOBALS_FILE: &str = "kdeglobals";
const LOCALE_GROUP: &str = "Locale";
const TIME_FORMAT_KEY: &str = "TimeFormat";

// NOTE(port): initialstart/modules/time/timezonemodel.cpp is not ported yet,
// so TimeZoneModel and TimeZoneFilterProxy are represented locally until that module exists.
#[derive(Debug, Clone, Default)]
pub struct TimeZoneModel;

impl TimeZoneModel {
    pub fn new() -> Self {
        Self
    }
}

#[derive(Debug, Clone, Default)]
pub struct TimeZoneFilterProxy {
    source_model: Option<Arc<Mutex<TimeZoneModel>>>,
}

impl TimeZoneFilterProxy {
    pub fn new() -> Self {
        Self { source_model: None }
    }

    pub fn set_source_model(&mut self, source_model: Option<Arc<Mutex<TimeZoneModel>>>) {
        self.source_model = source_model;
    }

    pub fn source_model(&self) -> Option<&Arc<Mutex<TimeZoneModel>>> {
        self.source_model.as_ref()
    }
}

pub struct TimeUtil {
    is_24_hour_time: bool,
    #[allow(dead_code)]
    time_zone_model: Arc<Mutex<TimeZoneModel>>,
    filter_model: TimeZoneFilterProxy,
    is_24_hour_time_changed_handlers: Vec<Box<dyn FnMut() + 'static>>,
    current_time_zone_changed_handlers: Vec<Box<dyn FnMut() + 'static>>,
}

impl fmt::Debug for TimeUtil {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TimeUtil")
            .field("is_24_hour_time", &self.is_24_hour_time)
            .field("filter_model", &self.filter_model)
            .finish()
    }
}

impl Default for TimeUtil {
    fn default() -> Self {
        Self::new()
    }
}

impl TimeUtil {
    pub fn new() -> Self {
        let time_zone_model = Arc::new(Mutex::new(TimeZoneModel::new()));
        let mut filter_model = TimeZoneFilterProxy::new();
        filter_model.set_source_model(Some(Arc::clone(&time_zone_model)));

        // retrieve is24HourTime
        let config_path = config_file_path(KDE_GLOBALS_FILE);
        let time_format = read_ini_entry(&config_path, LOCALE_GROUP, TIME_FORMAT_KEY)
            .unwrap_or_else(|| FORMAT24H.to_string());
        let is_24_hour_time = time_format == FORMAT24H;

        Self {
            is_24_hour_time,
            time_zone_model,
            filter_model,
            is_24_hour_time_changed_handlers: Vec::new(),
            current_time_zone_changed_handlers: Vec::new(),
        }
    }

    pub fn is_24_hour_time(&self) -> bool {
        self.is_24_hour_time
    }

    pub fn set_is_24_hour_time(&mut self, is_24_hour_time: bool) {
        if is_24_hour_time != self.is_24_hour_time {
            let config_path = config_file_path(KDE_GLOBALS_FILE);
            let value = if is_24_hour_time {
                FORMAT24H
            } else {
                FORMAT12H
            };
            // NOTE(port): KConfig::Notify D-Bus change broadcast is not emitted directly;
            // the updated TimeFormat is written and synced to kdeglobals on disk.
            let _ = write_and_sync_ini_entry(&config_path, LOCALE_GROUP, TIME_FORMAT_KEY, value);

            self.is_24_hour_time = is_24_hour_time;
            self.emit_is_24_hour_time_changed();
        }
    }

    pub fn current_time_zone(&self) -> String {
        system_time_zone_id()
    }

    pub fn set_current_time_zone(&mut self, time_zone: impl Into<String>) {
        let time_zone = time_zone.into();
        let _ = Command::new("timedatectl")
            .args(["set-timezone", &time_zone])
            .status();
        self.emit_current_time_zone_changed();
    }

    pub fn time_zones(&self) -> &TimeZoneFilterProxy {
        &self.filter_model
    }

    pub fn time_zones_mut(&mut self) -> &mut TimeZoneFilterProxy {
        &mut self.filter_model
    }

    pub fn on_is_24_hour_time_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.is_24_hour_time_changed_handlers
            .push(Box::new(handler));
    }

    pub fn on_current_time_zone_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.current_time_zone_changed_handlers
            .push(Box::new(handler));
    }

    fn emit_is_24_hour_time_changed(&mut self) {
        for handler in &mut self.is_24_hour_time_changed_handlers {
            handler();
        }
    }

    fn emit_current_time_zone_changed(&mut self) {
        for handler in &mut self.current_time_zone_changed_handlers {
            handler();
        }
    }
}

fn config_file_path(file_name: &str) -> PathBuf {
    if let Some(xdg_config_home) = env::var_os("XDG_CONFIG_HOME") {
        if !xdg_config_home.is_empty() {
            return PathBuf::from(xdg_config_home).join(file_name);
        }
    }
    if let Some(home) = env::var_os("HOME") {
        if !home.is_empty() {
            return PathBuf::from(home).join(".config").join(file_name);
        }
    }
    PathBuf::from(".config").join(file_name)
}

fn read_ini_entry(path: &Path, group: &str, key: &str) -> Option<String> {
    let content = fs::read_to_string(path).ok()?;
    let mut in_group = false;

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            let section = &trimmed[1..trimmed.len() - 1];
            in_group = section == group;
            continue;
        }
        if in_group {
            if let Some((k, v)) = trimmed.split_once('=') {
                if k.trim() == key {
                    return Some(v.trim().to_string());
                }
            }
        }
    }

    None
}

fn write_and_sync_ini_entry(path: &Path, group: &str, key: &str, value: &str) -> io::Result<()> {
    let existing = fs::read_to_string(path).unwrap_or_default();
    let mut output_lines: Vec<String> = Vec::new();
    let mut in_group = false;
    let mut found_group = false;
    let mut replaced = false;

    for line in existing.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if in_group && !replaced {
                output_lines.push(format!("{key}={value}"));
                replaced = true;
            }
            let section = &trimmed[1..trimmed.len() - 1];
            in_group = section == group;
            if in_group {
                found_group = true;
            }
            output_lines.push(line.to_string());
            continue;
        }

        if in_group && !trimmed.is_empty() && !trimmed.starts_with('#') && !trimmed.starts_with(';')
        {
            if let Some((k, _)) = trimmed.split_once('=') {
                if k.trim() == key {
                    if !replaced {
                        output_lines.push(format!("{key}={value}"));
                        replaced = true;
                    }
                    continue;
                }
            }
        }

        output_lines.push(line.to_string());
    }

    if found_group && !replaced {
        output_lines.push(format!("{key}={value}"));
    } else if !found_group {
        if output_lines.last().is_some_and(|last| !last.is_empty()) {
            output_lines.push(String::new());
        }
        output_lines.push(format!("[{group}]"));
        output_lines.push(format!("{key}={value}"));
    }

    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }

    let mut file = File::create(path)?;
    let mut serialized = output_lines.join("\n");
    if !serialized.is_empty() {
        serialized.push('\n');
    }
    file.write_all(serialized.as_bytes())?;
    file.sync_all()
}

fn system_time_zone_id() -> String {
    if let Ok(tz) = env::var("TZ") {
        let tz = tz.trim().trim_start_matches(':');
        if !tz.is_empty() {
            return tz.to_string();
        }
    }

    if let Ok(target) = fs::read_link("/etc/localtime") {
        let target_str = target.to_string_lossy();
        if let Some((_, zone)) = target_str.split_once("zoneinfo/") {
            let zone = zone.trim_matches('/');
            if !zone.is_empty() {
                return zone.to_string();
            }
        }
    }

    if let Ok(zone) = fs::read_to_string("/etc/timezone") {
        let zone = zone.trim();
        if !zone.is_empty() {
            return zone.to_string();
        }
    }

    "UTC".to_string()
}
