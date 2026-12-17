// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2026 KDE Community
// SPDX-License-Identifier: GPL-2.0-or-later

//! Small system-integration helpers used by the Slint Initial Start wizard.
//!
//! The original implementation talks to NetworkManager, ModemManager and
//! systemd through their D-Bus APIs. This standalone port shells out to the
//! command line tools that ship with those services, which keeps the wizard
//! usable without pulling in the whole Qt/KDE stack.

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

use crate::initialstart_modules_time_timeutil::TimeUtil;
use crate::initialstart_modules_time_timezonemodel::TimeZoneModel;

const CONFIG_FILE: &str = "plasmamobilerc";
const KDE_GLOBALS_FILE: &str = "kdeglobals";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WifiNetwork {
    pub ssid: String,
    pub signal: i32,
    pub secure: bool,
    pub connected: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CellularInfo {
    pub modem_id: String,
    pub carrier: String,
    pub enabled: bool,
    /// Signal quality in percent as reported by ModemManager.
    pub signal: u8,
}

fn config_home() -> PathBuf {
    env::var_os("XDG_CONFIG_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."))
}

fn config_path(file: &str) -> PathBuf {
    config_home().join(file)
}

/// Runs a command with a stable English locale so its machine-readable output
/// can be parsed regardless of the user's session language.
fn localized_command(program: &str) -> Command {
    let mut command = Command::new(program);
    command.env("LC_ALL", "C");
    command
}

// ---------------------------------------------------------------------------
// Time and date
// ---------------------------------------------------------------------------

pub fn available_time_zones() -> Vec<String> {
    TimeZoneModel::new().time_zones().to_vec()
}

pub fn current_time_zone() -> String {
    TimeUtil::new().current_time_zone()
}

pub fn is_24_hour_time() -> bool {
    TimeUtil::new().is_24_hour_time()
}

pub fn set_24_hour_time(enabled: bool) {
    TimeUtil::new().set_is_24_hour_time(enabled);
}

pub fn set_time_zone(time_zone: &str) -> Result<(), String> {
    let output = Command::new("timedatectl")
        .args(["set-timezone", time_zone])
        .output()
        .map_err(|error| format!("Could not run timedatectl: {error}"))?;

    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        Err(stderr.trim().to_string())
    }
}

// ---------------------------------------------------------------------------
// Appearance
// ---------------------------------------------------------------------------

pub fn is_dark_mode() -> bool {
    read_ini_value(&config_path(KDE_GLOBALS_FILE), "General", "ColorScheme")
        .map(|scheme| scheme.to_ascii_lowercase().contains("dark"))
        .unwrap_or(true)
}

pub fn set_dark_mode(enabled: bool) {
    let scheme = if enabled { "BreezeDark" } else { "BreezeLight" };
    let applied = Command::new("plasma-apply-colorscheme")
        .arg(scheme)
        .status()
        .map(|status| status.success())
        .unwrap_or(false);

    if !applied {
        set_ini_value(
            &config_path(KDE_GLOBALS_FILE),
            "General",
            "ColorScheme",
            scheme,
        );
    }
}

const BRIGHTNESS_SERVICE: &str = "org.kde.Solid.PowerManagement";
const BRIGHTNESS_PATH: &str = "/org/kde/Solid/PowerManagement/Actions/BrightnessControl";

fn dbus_brightness() -> Option<(f32, f32)> {
    for program in ["qdbus6", "qdbus"] {
        let current = Command::new(program)
            .args([BRIGHTNESS_SERVICE, BRIGHTNESS_PATH, "brightness"])
            .output();
        let maximum = Command::new(program)
            .args([BRIGHTNESS_SERVICE, BRIGHTNESS_PATH, "brightnessMax"])
            .output();
        let (Ok(current), Ok(maximum)) = (current, maximum) else {
            continue;
        };
        if !current.status.success() || !maximum.status.success() {
            continue;
        }
        let Ok(current) = String::from_utf8_lossy(&current.stdout)
            .trim()
            .parse::<f32>()
        else {
            continue;
        };
        let Ok(maximum) = String::from_utf8_lossy(&maximum.stdout)
            .trim()
            .parse::<f32>()
        else {
            continue;
        };
        if maximum > 0.0 {
            return Some((current, maximum));
        }
    }
    None
}

fn dbus_set_brightness(raw: u32) -> bool {
    for program in ["qdbus6", "qdbus"] {
        let status = Command::new(program)
            .args([
                BRIGHTNESS_SERVICE,
                BRIGHTNESS_PATH,
                "setBrightnessSilent",
                &raw.to_string(),
            ])
            .status();
        if status.map(|status| status.success()).unwrap_or(false) {
            return true;
        }
    }
    false
}

pub fn brightness() -> Option<(f32, f32)> {
    if let Some(value) = dbus_brightness() {
        return Some(value);
    }

    let directory = fs::read_dir("/sys/class/backlight").ok()?;
    for entry in directory.flatten() {
        let path = entry.path();
        let Ok(current) = fs::read_to_string(path.join("brightness")) else {
            continue;
        };
        let Ok(maximum) = fs::read_to_string(path.join("max_brightness")) else {
            continue;
        };
        let Ok(current) = current.trim().parse::<f32>() else {
            continue;
        };
        let Ok(maximum) = maximum.trim().parse::<f32>() else {
            continue;
        };
        if maximum > 0.0 {
            return Some((current, maximum));
        }
    }
    None
}

pub fn set_brightness_percent(percent: f32) {
    let percent = percent.clamp(0.0, 100.0);

    if let Some((_, maximum)) = brightness() {
        let raw = (percent / 100.0 * maximum).round() as u32;
        if dbus_set_brightness(raw) {
            return;
        }
    }

    let maximum = fs::read_dir("/sys/class/backlight")
        .ok()
        .and_then(|directory| {
            directory.flatten().find_map(|entry| {
                fs::read_to_string(entry.path().join("max_brightness"))
                    .ok()
                    .and_then(|raw| raw.trim().parse::<f32>().ok())
                    .filter(|maximum| *maximum > 0.0)
            })
        });
    if let Some(maximum) = maximum {
        let directory = fs::read_dir("/sys/class/backlight").ok();
        if let Some(directory) = directory {
            for entry in directory.flatten() {
                let path = entry.path().join("brightness");
                let raw = (percent / 100.0 * maximum).round() as u32;
                if fs::write(&path, raw.to_string()).is_ok() {
                    return;
                }
            }
        }
    }

    let _ = Command::new("brightnessctl")
        .args(["set", &format!("{percent:.0}%")])
        .status();
}

// ---------------------------------------------------------------------------
// System navigation
// ---------------------------------------------------------------------------

pub fn navigation_panel_enabled() -> bool {
    read_ini_bool(
        &config_path(CONFIG_FILE),
        "General",
        "navigationPanelEnabled",
        true,
    )
}

pub fn set_navigation_panel_enabled(enabled: bool) {
    let path = config_path(CONFIG_FILE);
    set_ini_value(
        &path,
        "General",
        "navigationPanelEnabled",
        bool_str(enabled),
    );
    set_ini_value(&path, "General", "gesturePanelEnabled", bool_str(!enabled));
}

// ---------------------------------------------------------------------------
// Wi-Fi (NetworkManager)
// ---------------------------------------------------------------------------

pub fn wifi_available() -> bool {
    localized_command("nmcli")
        .arg("--version")
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

pub fn wifi_enabled() -> bool {
    localized_command("nmcli")
        .args(["radio", "wifi"])
        .output()
        .ok()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim() == "enabled")
        .unwrap_or(false)
}

pub fn mobile_data_enabled() -> bool {
    localized_command("nmcli")
        .args(["radio", "wwan"])
        .output()
        .ok()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim() == "enabled")
        .unwrap_or(false)
}

pub fn bluetooth_available() -> bool {
    Command::new("bluetoothctl")
        .arg("show")
        .output()
        .map(|output| {
            let text = String::from_utf8_lossy(&output.stdout).to_lowercase();
            output.status.success()
                && text.contains("controller")
                && !text.contains("no default controller")
        })
        .unwrap_or(false)
}

pub fn bluetooth_enabled() -> bool {
    Command::new("bluetoothctl")
        .arg("show")
        .output()
        .ok()
        .map(|output| {
            String::from_utf8_lossy(&output.stdout)
                .to_lowercase()
                .contains("powered: yes")
        })
        .unwrap_or(false)
}

// ---------------------------------------------------------------------------
// Status bar
// ---------------------------------------------------------------------------

/// Local wall-clock time formatted as HH:MM (or H:MM AM/PM) via timezone-aware `rustma_kit::timefmt`.
pub fn clock_text() -> String {
    rustma_kit::timefmt::format_now_hm(is_24_hour_time())
}

/// Battery percentage and whether the battery is currently charging.
pub fn battery_status() -> (i32, bool) {
    let mut level = 100;
    let mut charging = false;
    let Ok(entries) = fs::read_dir("/sys/class/power_supply") else {
        return (level, charging);
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if !name.to_string_lossy().starts_with("BAT") {
            continue;
        }
        if let Ok(text) = fs::read_to_string(entry.path().join("capacity")) {
            if let Ok(value) = text.trim().parse::<i32>() {
                level = value.clamp(0, 100);
            }
        }
        if let Ok(text) = fs::read_to_string(entry.path().join("status")) {
            charging = matches!(text.trim(), "Charging" | "Full");
        }
        break;
    }
    (level, charging)
}

pub fn wifi_networks(rescan: bool) -> Vec<WifiNetwork> {
    if rescan {
        let _ = localized_command("nmcli")
            .args(["device", "wifi", "rescan"])
            .output();
    }

    let output = match localized_command("nmcli")
        .args([
            "--terse",
            "--fields",
            "SSID,SIGNAL,SECURITY,ACTIVE",
            "device",
            "wifi",
            "list",
        ])
        .output()
    {
        Ok(output) if output.status.success() => output,
        _ => return Vec::new(),
    };

    let mut networks: Vec<WifiNetwork> = Vec::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let fields = split_nmcli_line(line);
        if fields.len() < 4 {
            continue;
        }
        let ssid = fields[0].trim().to_string();
        if ssid.is_empty() {
            continue;
        }
        let signal = fields[1].trim().parse::<i32>().unwrap_or(0);
        let security = fields[2].trim();
        let secure = !security.is_empty() && security != "--";
        let connected = fields[3].trim() == "yes";

        if let Some(existing) = networks.iter_mut().find(|network| network.ssid == ssid) {
            existing.connected |= connected;
            if signal > existing.signal {
                existing.signal = signal;
            }
            existing.secure |= secure;
        } else {
            networks.push(WifiNetwork {
                ssid,
                signal,
                secure,
                connected,
            });
        }
    }

    networks.sort_by(|left, right| {
        right
            .connected
            .cmp(&left.connected)
            .then(right.signal.cmp(&left.signal))
            .then(left.ssid.cmp(&right.ssid))
    });
    networks
}

/// Connects to a Wi-Fi network over NetworkManager D-Bus via `rustma_kit::nm_dbus`
/// so Wi-Fi credentials are NEVER leaked in process command-line arguments (`argv`).
pub fn connect_wifi(ssid: &str, password: &str) -> Result<(), String> {
    rustma_kit::nm_dbus::connect_wifi(ssid, password)
}

fn split_nmcli_line(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut current = String::new();
    let mut characters = line.chars();

    while let Some(character) = characters.next() {
        match character {
            '\\' => {
                if let Some(escaped) = characters.next() {
                    current.push(escaped);
                }
            }
            ':' => fields.push(std::mem::take(&mut current)),
            _ => current.push(character),
        }
    }
    fields.push(current);
    fields
}

// ---------------------------------------------------------------------------
// Cellular (ModemManager)
// ---------------------------------------------------------------------------

pub fn cellular_info() -> Option<CellularInfo> {
    let output = localized_command("mmcli").arg("-L").output().ok()?;
    if !output.status.success() {
        return None;
    }

    let listing = String::from_utf8_lossy(&output.stdout);
    let modem_id = listing
        .lines()
        .flat_map(|line| line.split_whitespace())
        .find_map(|word| {
            word.strip_prefix("/org/freedesktop/ModemManager1/Modem/")
                .map(str::to_string)
        })?;

    let mut carrier = String::new();
    let mut enabled = true;
    let mut signal = 0u8;

    if let Ok(output) = localized_command("mmcli")
        .args(["-m", &modem_id, "--output-keyvalue"])
        .output()
    {
        for line in String::from_utf8_lossy(&output.stdout).lines() {
            if let Some((key, value)) = line.split_once(':') {
                let value = value.trim();
                match key.trim() {
                    "modem.generic.operator-name" if !value.is_empty() => {
                        carrier = value.to_string();
                    }
                    "modem.generic.power-state" => {
                        enabled = value.eq_ignore_ascii_case("on");
                    }
                    "modem.generic.signal-quality.value" => {
                        signal = value.parse().unwrap_or(0);
                    }
                    _ => {}
                }
            }
        }
    }

    if carrier.is_empty() {
        carrier = "Cellular modem".to_string();
    }

    Some(CellularInfo {
        modem_id,
        carrier,
        enabled,
        signal,
    })
}

pub fn set_cellular_enabled(modem_id: &str, enabled: bool) {
    let _ = localized_command("mmcli")
        .args([
            "-m",
            modem_id,
            if enabled { "--enable" } else { "--disable" },
        ])
        .status();
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CellularProfileInfo {
    pub uni: String,
    pub name: String,
    pub apn: String,
    pub username: String,
    pub password: String,
    pub network_type: String,
    pub active: bool,
}

pub fn cellular_profiles() -> Vec<CellularProfileInfo> {
    let output = match localized_command("nmcli")
        .args(["--terse", "--fields", "UUID,NAME,TYPE,ACTIVE", "connection", "show"])
        .output()
    {
        Ok(output) if output.status.success() => output,
        _ => return Vec::new(),
    };

    let mut profiles = Vec::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let fields = split_nmcli_line(line);
        if fields.len() < 4 || fields[2].trim() != "gsm" {
            continue;
        }
        let uni = fields[0].trim().to_string();
        let name = fields[1].trim().to_string();
        let active = fields[3].trim() == "yes";

        let mut apn = String::new();
        let mut username = String::new();
        if let Ok(detail) = localized_command("nmcli")
            .args([
                "--terse",
                "--get-values",
                "gsm.apn,gsm.username",
                "connection",
                "show",
                &uni,
            ])
            .output()
        {
            if detail.status.success() {
                let text = String::from_utf8_lossy(&detail.stdout);
                let mut lines = text.lines();
                apn = lines.next().unwrap_or("").trim().to_string();
                username = lines.next().unwrap_or("").trim().to_string();
            }
        }

        profiles.push(CellularProfileInfo {
            uni,
            name,
            apn,
            username,
            password: String::new(),
            network_type: "4G/3G/2G".to_string(),
            active,
        });
    }
    profiles
}

pub fn activate_cellular_profile(uni: &str) {
    let _ = localized_command("nmcli")
        .args(["connection", "up", "uuid", uni])
        .status();
}

/// Saves or updates a GSM/APN profile directly over NetworkManager D-Bus so
/// credentials are never exposed in process command-line arguments (`argv`).
pub fn save_cellular_profile(
    edit_uni: &str,
    name: &str,
    apn: &str,
    username: &str,
    password: &str,
) {
    use std::collections::HashMap;
    use zbus::blocking::{Connection, Proxy};
    use zbus::zvariant::{OwnedObjectPath, OwnedValue, Str};

    let Ok(conn) = Connection::system() else {
        return;
    };
    let Ok(settings_proxy) = Proxy::new(
        &conn,
        "org.freedesktop.NetworkManager",
        "/org/freedesktop/NetworkManager/Settings",
        "org.freedesktop.NetworkManager.Settings",
    ) else {
        return;
    };

    let s = |v: &str| OwnedValue::from(Str::from(v.to_owned()));
    let mut profile: HashMap<String, HashMap<String, OwnedValue>> = HashMap::new();

    let mut connection = HashMap::new();
    connection.insert("id".to_string(), s(name));
    connection.insert("type".to_string(), s("gsm"));
    if !edit_uni.is_empty() {
        connection.insert("uuid".to_string(), s(edit_uni));
    }
    profile.insert("connection".to_string(), connection);

    let mut gsm = HashMap::new();
    gsm.insert("apn".to_string(), s(apn));
    if !username.is_empty() {
        gsm.insert("username".to_string(), s(username));
    }
    if !password.is_empty() {
        gsm.insert("password".to_string(), s(password));
    }
    profile.insert("gsm".to_string(), gsm);

    let mut ipv4 = HashMap::new();
    ipv4.insert("method".to_string(), s("auto"));
    profile.insert("ipv4".to_string(), ipv4);

    let mut ipv6 = HashMap::new();
    ipv6.insert("method".to_string(), s("auto"));
    profile.insert("ipv6".to_string(), ipv6);

    if edit_uni.is_empty() {
        let _: Result<OwnedObjectPath, _> = settings_proxy.call("AddConnection", &(profile,));
    } else if let Ok(path) =
        settings_proxy.call::<_, _, OwnedObjectPath>("GetConnectionByUuid", &(edit_uni,))
    {
        if let Ok(conn_proxy) = Proxy::new(
            &conn,
            "org.freedesktop.NetworkManager",
            path.as_str(),
            "org.freedesktop.NetworkManager.Settings.Connection",
        ) {
            let _: Result<(), _> = conn_proxy.call("Update", &(profile,));
        }
    }
}

pub fn remove_cellular_profile(uni: &str) {
    let _ = localized_command("nmcli")
        .args(["connection", "delete", "uuid", uni])
        .status();
}

// ---------------------------------------------------------------------------
// Saved Wi-Fi profiles (NetworkManager)
// ---------------------------------------------------------------------------

pub fn saved_wifi_ssids() -> Vec<String> {
    let output = match localized_command("nmcli")
        .args(["--terse", "--fields", "NAME,TYPE", "connection", "show"])
        .output()
    {
        Ok(output) if output.status.success() => output,
        _ => return Vec::new(),
    };

    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let fields = split_nmcli_line(line);
            if fields.len() >= 2 && fields[1].trim() == "802-11-wireless" {
                let name = fields[0].trim();
                if !name.is_empty() {
                    return Some(name.to_string());
                }
            }
            None
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Display scaling (KScreen via kscreen-doctor, matching prepareutil.cpp)
// ---------------------------------------------------------------------------

pub const SCALING_OPTIONS: [i32; 11] = [50, 75, 100, 125, 150, 175, 200, 225, 250, 275, 300];

fn primary_kscreen_output() -> Option<(String, i32)> {
    let output = localized_command("kscreen-doctor")
        .arg("-j")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).ok()?;
    let outputs = json.get("outputs")?.as_array()?;

    let mut best: Option<(u64, String, i32)> = None;
    for item in outputs {
        let enabled = item.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
        if !enabled {
            continue;
        }
        let Some(name) = item.get("name").and_then(|v| v.as_str()) else {
            continue;
        };
        let priority = item
            .get("priority")
            .and_then(|v| v.as_u64())
            .unwrap_or(u64::MAX);
        let scale = item
            .get("scale")
            .and_then(|v| v.as_f64())
            .unwrap_or(1.0);
        let percent = (scale * 100.0).round() as i32;
        if best.as_ref().is_none_or(|(best_prio, _, _)| priority <= *best_prio) {
            best = Some((priority, name.to_string(), percent));
        }
    }
    best.map(|(_, name, percent)| (name, percent))
}

pub fn display_scaling() -> i32 {
    primary_kscreen_output()
        .map(|(_, percent)| percent)
        .unwrap_or(100)
}

pub fn set_display_scaling(percent: i32) -> bool {
    let Some((name, _)) = primary_kscreen_output() else {
        return false;
    };
    let scale = f64::from(percent) / 100.0;
    let arg = format!("output.{name}.scale.{scale:.2}");
    localized_command("kscreen-doctor")
        .arg(arg)
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

// ---------------------------------------------------------------------------
// Tiny KConfig-style INI helpers
// ---------------------------------------------------------------------------

fn bool_str(value: bool) -> &'static str {
    if value {
        "true"
    } else {
        "false"
    }
}

pub fn read_ini_bool(path: &std::path::Path, group: &str, key: &str, fallback: bool) -> bool {
    read_ini_value(path, group, key)
        .map(|value| value.eq_ignore_ascii_case("true") || value == "1")
        .unwrap_or(fallback)
}

pub fn read_ini_value(path: &std::path::Path, group: &str, key: &str) -> Option<String> {
    let contents = fs::read_to_string(path).ok()?;
    let mut in_group = false;
    for raw_line in contents.lines() {
        let line = raw_line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            in_group = &line[1..line.len() - 1] == group;
            continue;
        }
        if !in_group {
            continue;
        }
        if let Some((candidate, value)) = line.split_once('=') {
            if candidate.trim() == key {
                return Some(value.trim().to_string());
            }
        }
    }
    None
}

pub fn set_ini_value(path: &std::path::Path, group: &str, key: &str, value: &str) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let existing = fs::read_to_string(path).unwrap_or_default();
    let updated = upsert_ini_entry(&existing, group, key, value);
    let _ = fs::write(path, updated);
}

fn upsert_ini_entry(contents: &str, group: &str, key: &str, value: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut in_target = false;
    let mut found_group = false;
    let mut wrote_key = false;

    for raw_line in contents.lines() {
        let trimmed = raw_line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if in_target && !wrote_key {
                out.push(format!("{key}={value}"));
                wrote_key = true;
            }
            in_target = &trimmed[1..trimmed.len() - 1] == group;
            if in_target {
                found_group = true;
            }
            out.push(raw_line.to_string());
            continue;
        }
        if in_target {
            if let Some((existing_key, _)) = trimmed.split_once('=') {
                if existing_key.trim() == key {
                    out.push(format!("{key}={value}"));
                    wrote_key = true;
                    continue;
                }
            }
        }
        out.push(raw_line.to_string());
    }

    if in_target && !wrote_key {
        out.push(format!("{key}={value}"));
        wrote_key = true;
    }

    if !found_group {
        if !out.is_empty() && !out.last().is_some_and(String::is_empty) {
            out.push(String::new());
        }
        out.push(format!("[{group}]"));
        out.push(format!("{key}={value}"));
    } else if !wrote_key {
        out.push(format!("{key}={value}"));
    }

    let mut result = out.join("\n");
    result.push('\n');
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nmcli_fields_are_unescaped() {
        let fields = split_nmcli_line(r"my\:network:70:WPA2:yes");
        assert_eq!(fields, vec!["my:network", "70", "WPA2", "yes"]);
    }

    #[test]
    fn ini_upsert_replaces_and_appends() {
        let initial = "[General]\nfoo=1\n\n[Other]\nbar=2\n";
        let updated = upsert_ini_entry(initial, "General", "foo", "3");
        assert!(updated.contains("foo=3"));
        assert!(!updated.contains("foo=1"));

        let updated = upsert_ini_entry(&updated, "General", "baz", "true");
        assert!(updated.contains("baz=true"));
        assert!(updated.contains("[Other]"));
        assert!(updated.contains("bar=2"));
    }
}
