// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Network backends: Wi-Fi, Hotspot, Wired/Ethernet, Cellular/Mobile Data via `nmcli` & `mmcli`.

use super::{has_tool, run_cmd};
use crate::config;
use std::collections::{HashMap, HashSet};

// ========================================================================= Wi-Fi

#[derive(Clone, Debug)]
pub struct WifiNetwork {
    pub ssid: String,
    pub signal: i32,
    pub secured: bool,
    pub security_label: String,
    pub connected: bool,
    pub saved: bool,
}

#[derive(Clone, Debug)]
pub struct WifiState {
    pub enabled: bool,
    pub status: String,
    pub networks: Vec<WifiNetwork>,
}

/// Split nmcli `-t` escaped lines (`:` delimiter, `\:` escaped colon).
pub fn split_nmcli_escaped(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut cur = String::new();
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(next) = chars.next() {
                cur.push(next);
            }
        } else if c == ':' {
            fields.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
    }
    fields.push(cur);
    fields
}

pub fn wifi_state() -> WifiState {
    if !has_tool("nmcli") {
        return WifiState {
            enabled: false,
            status: "NetworkManager (nmcli) is not installed.".into(),
            networks: Vec::new(),
        };
    }

    let (ok_radio, out_radio, err_radio) = run_cmd("nmcli", &["radio", "wifi"]);
    if !ok_radio {
        let msg = err_radio.lines().next().unwrap_or("NetworkManager unavailable").trim().to_string();
        return WifiState {
            enabled: false,
            status: format!("NetworkManager unavailable: {msg}"),
            networks: Vec::new(),
        };
    }
    let enabled = out_radio.trim().eq_ignore_ascii_case("enabled");

    // Saved wifi connection names
    let mut saved_set: HashSet<String> = HashSet::new();
    let (ok_con, out_con, _) = run_cmd("nmcli", &["-t", "-f", "NAME,TYPE", "connection", "show"]);
    if ok_con {
        for line in out_con.lines() {
            let parts = split_nmcli_escaped(line);
            if parts.len() >= 2 && parts[1].contains("wireless") {
                saved_set.insert(parts[0].clone());
            }
        }
    }

    let mut best_by_ssid: HashMap<String, WifiNetwork> = HashMap::new();
    if enabled {
        let (ok_list, out_list, _) = run_cmd(
            "nmcli",
            &["-t", "-f", "ACTIVE,SSID,SIGNAL,SECURITY", "device", "wifi", "list"],
        );
        if ok_list {
            for line in out_list.lines() {
                let parts = split_nmcli_escaped(line);
                if parts.len() < 4 {
                    continue;
                }
                let ssid = parts[1].trim().to_string();
                if ssid.is_empty() {
                    continue;
                }
                let connected = parts[0].trim().eq_ignore_ascii_case("yes") || parts[0].trim() == "*";
                let signal: i32 = parts[2].trim().parse().unwrap_or(0).clamp(0, 100);
                let sec_raw = parts[3].trim();
                let secured = !sec_raw.is_empty() && sec_raw != "--";
                let security_label = if secured { sec_raw.to_string() } else { "Open".into() };
                let saved = saved_set.contains(&ssid);

                let entry = WifiNetwork {
                    ssid: ssid.clone(),
                    signal,
                    secured,
                    security_label,
                    connected,
                    saved,
                };
                match best_by_ssid.get(&ssid) {
                    Some(prev) => {
                        if entry.connected || (!prev.connected && entry.signal > prev.signal) {
                            best_by_ssid.insert(ssid, entry);
                        }
                    }
                    None => {
                        best_by_ssid.insert(ssid, entry);
                    }
                }
            }
        }
    }

    let mut networks: Vec<WifiNetwork> = best_by_ssid.into_values().collect();
    networks.sort_by(|a, b| {
        b.connected
            .cmp(&a.connected)
            .then_with(|| b.saved.cmp(&a.saved))
            .then_with(|| b.signal.cmp(&a.signal))
            .then_with(|| a.ssid.cmp(&b.ssid))
    });

    let status = if !enabled {
        "Wi-Fi is turned off".into()
    } else if let Some(active) = networks.iter().find(|n| n.connected) {
        format!("Connected to {}", active.ssid)
    } else if networks.is_empty() {
        "No networks found. Tap Scan to refresh.".into()
    } else {
        format!("{} networks available", networks.len())
    };

    WifiState {
        enabled,
        status,
        networks,
    }
}

pub fn wifi_set_enabled(on: bool) -> String {
    let val = if on { "on" } else { "off" };
    let (ok, _, err) = run_cmd("nmcli", &["radio", "wifi", val]);
    if ok {
        if on { "Wi-Fi enabled".into() } else { "Wi-Fi disabled".into() }
    } else {
        format!("Failed: {}", err.trim())
    }
}

pub fn wifi_rescan() -> String {
    let (ok, _, err) = run_cmd("nmcli", &["device", "wifi", "rescan"]);
    if ok {
        "Scan complete".into()
    } else {
        format!("Scan error: {}", err.trim())
    }
}

pub fn wifi_connect(ssid: &str, password: &str) -> String {
    let (ok, out, err) = if password.is_empty() {
        run_cmd("nmcli", &["device", "wifi", "connect", ssid])
    } else {
        run_cmd("nmcli", &["device", "wifi", "connect", ssid, "password", password])
    };
    if ok {
        format!("Connected to {ssid}")
    } else {
        let msg = if !err.trim().is_empty() { err.trim() } else { out.trim() };
        format!("Connection failed: {msg}")
    }
}

pub fn wifi_disconnect(ssid: &str) -> String {
    let (ok, _, err) = run_cmd("nmcli", &["connection", "down", ssid]);
    if ok {
        format!("Disconnected from {ssid}")
    } else {
        // Fallback: disconnect wifi device directly
        let (ok_dev, out_dev, _) = run_cmd("nmcli", &["-t", "-f", "DEVICE,TYPE", "device"]);
        if ok_dev {
            for line in out_dev.lines() {
                let parts = split_nmcli_escaped(line);
                if parts.len() >= 2 && parts[1] == "wifi" {
                    let (ok2, _, _) = run_cmd("nmcli", &["device", "disconnect", &parts[0]]);
                    if ok2 {
                        return format!("Disconnected from {ssid}");
                    }
                }
            }
        }
        format!("Disconnect failed: {}", err.trim())
    }
}

pub fn wifi_forget(ssid: &str) -> String {
    let (ok, _, err) = run_cmd("nmcli", &["connection", "delete", ssid]);
    if ok {
        format!("Forgot network {ssid}")
    } else {
        format!("Could not forget {ssid}: {}", err.trim())
    }
}

// ========================================================================= Hotspot

#[derive(Clone, Debug)]
pub struct HotspotState {
    pub active: bool,
    pub ssid: String,
    pub password: String,
    pub status: String,
}

pub fn hotspot_state() -> HotspotState {
    let ssid = config::read_value("Hotspot", "SSID").unwrap_or_else(|| "PlasmaMobile".into());
    let password = config::read_value("Hotspot", "Password").unwrap_or_else(|| "12345678".into());
    let mut active = false;
    if has_tool("nmcli") {
        let (ok, out, _) = run_cmd("nmcli", &["-t", "-f", "NAME,TYPE,STATE", "connection", "show", "--active"]);
        if ok {
            for line in out.lines() {
                let parts = split_nmcli_escaped(line);
                if parts.len() >= 2 && (parts[0] == "Hotspot" || parts[0].eq_ignore_ascii_case("hotspot")) {
                    active = true;
                }
            }
        }
    }
    let status = if active {
        format!("Hotspot active ({ssid})")
    } else {
        "Hotspot is off".into()
    };
    HotspotState { active, ssid, password, status }
}

pub fn hotspot_save_config(ssid: &str, password: &str) {
    config::write_value("Hotspot", "SSID", ssid);
    config::write_value("Hotspot", "Password", password);
}

pub fn hotspot_set_active(on: bool, ssid: &str, password: &str) -> String {
    hotspot_save_config(ssid, password);
    if !has_tool("nmcli") {
        return "NetworkManager (nmcli) not installed".into();
    }
    if on {
        let ssid_eff = if ssid.trim().is_empty() { "PlasmaMobile" } else { ssid.trim() };
        let pw_eff = if password.len() < 8 { "12345678" } else { password };
        let (ok, out, err) = run_cmd(
            "nmcli",
            &["device", "wifi", "hotspot", "con-name", "Hotspot", "ssid", ssid_eff, "password", pw_eff],
        );
        if ok {
            format!("Hotspot started: {ssid_eff}")
        } else {
            let msg = if !err.trim().is_empty() { err.trim() } else { out.trim() };
            format!("Hotspot failed: {msg}")
        }
    } else {
        let (ok, _, err) = run_cmd("nmcli", &["connection", "down", "Hotspot"]);
        if ok {
            "Hotspot stopped".into()
        } else {
            format!("Could not stop hotspot: {}", err.trim())
        }
    }
}

// ========================================================================= Wired / Ethernet

#[derive(Clone, Debug)]
pub struct WiredDevice {
    pub device: String,
    pub state: String,
    pub connection: String,
    pub ip_address: String,
    pub connected: bool,
}

pub fn wired_devices() -> (Vec<WiredDevice>, String) {
    if !has_tool("nmcli") {
        return (Vec::new(), "NetworkManager (nmcli) is not installed.".into());
    }
    let (ok, out, err) = run_cmd("nmcli", &["-t", "-f", "DEVICE,TYPE,STATE,CONNECTION", "device"]);
    if !ok {
        let msg = err.lines().next().unwrap_or("NetworkManager unavailable").trim();
        return (Vec::new(), format!("NetworkManager unavailable: {msg}"));
    }
    let mut devices = Vec::new();
    for line in out.lines() {
        let parts = split_nmcli_escaped(line);
        if parts.len() < 4 {
            continue;
        }
        if parts[1] != "ethernet" {
            continue;
        }
        let dev = parts[0].clone();
        let state = parts[2].clone();
        let connection = if parts[3] == "--" { String::new() } else { parts[3].clone() };
        let connected = state == "connected";
        let mut ip_address = String::new();
        if connected {
            let (ok_ip, out_ip, _) = run_cmd("nmcli", &["-t", "-f", "IP4.ADDRESS", "device", "show", &dev]);
            if ok_ip {
                if let Some(first) = out_ip.lines().next() {
                    if let Some((_, val)) = first.split_once(':') {
                        ip_address = val.trim().to_string();
                    }
                }
            }
        }
        devices.push(WiredDevice {
            device: dev,
            state,
            connection,
            ip_address,
            connected,
        });
    }
    let status = if devices.is_empty() {
        "No Ethernet interfaces detected.".into()
    } else {
        format!("{} Ethernet interface(s) found", devices.len())
    };
    (devices, status)
}

pub fn wired_toggle(device: &str, connect: bool) -> String {
    let args = if connect {
        ["device", "connect", device]
    } else {
        ["device", "disconnect", device]
    };
    let (ok, _, err) = run_cmd("nmcli", &args);
    if ok {
        if connect {
            format!("Connected {device}")
        } else {
            format!("Disconnected {device}")
        }
    } else {
        format!("Failed: {}", err.trim())
    }
}

// ========================================================================= Cellular / Mobile Data

#[derive(Clone, Debug)]
pub struct ApnProfile {
    pub name: String,
    pub apn: String,
    pub active: bool,
}

#[derive(Clone, Debug)]
pub struct CellularState {
    pub modem_status: String,
    pub carrier: String,
    pub sim_status: String,
    pub mobile_data_enabled: bool,
    pub apns: Vec<ApnProfile>,
    pub status: String,
}

pub fn cellular_state() -> CellularState {
    let mut modem_status = "No cellular modem detected".to_string();
    let mut carrier = "—".to_string();
    let mut sim_status = "No SIM".to_string();

    if has_tool("mmcli") {
        let (ok, out, _) = run_cmd("mmcli", &["-L"]);
        if ok && !out.contains("No modems were found") {
            if let Some(modem_line) = out.lines().find(|l| l.contains("/Modem/")) {
                if let Some(idx_str) = modem_line.split("/Modem/").nth(1).and_then(|s| s.split_whitespace().next()) {
                    let (ok_m, out_m, _) = run_cmd("mmcli", &["-m", idx_str]);
                    if ok_m {
                        modem_status = format!("Modem #{idx_str} ready");
                        sim_status = "SIM inserted".into();
                        for line in out_m.lines() {
                            let l = line.trim();
                            if l.contains("operator name:") {
                                if let Some((_, v)) = l.split_once(':') {
                                    let v = v.trim();
                                    if !v.is_empty() && v != "--" {
                                        carrier = v.to_string();
                                    }
                                }
                            } else if l.contains("state:") && !l.contains("power state") && !l.contains("failed") {
                                if let Some((_, v)) = l.split_once(':') {
                                    let v = v.trim();
                                    if !v.is_empty() {
                                        modem_status = format!("Modem #{idx_str} ({v})");
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    let mut mobile_data_enabled = false;
    let mut apns = Vec::new();
    let mut active_names: HashSet<String> = HashSet::new();

    if has_tool("nmcli") {
        let (ok_w, out_w, _) = run_cmd("nmcli", &["radio", "wwan"]);
        if ok_w {
            mobile_data_enabled = out_w.trim().eq_ignore_ascii_case("enabled");
        }
        let (ok_a, out_a, _) = run_cmd("nmcli", &["-t", "-f", "NAME", "connection", "show", "--active"]);
        if ok_a {
            for line in out_a.lines() {
                active_names.insert(line.trim().to_string());
            }
        }
        let (ok_c, out_c, _) = run_cmd("nmcli", &["-t", "-f", "NAME,TYPE", "connection", "show"]);
        if ok_c {
            for line in out_c.lines() {
                let parts = split_nmcli_escaped(line);
                if parts.len() >= 2 && parts[1] == "gsm" {
                    let name = parts[0].clone();
                    let mut apn = String::new();
                    let (ok_d, out_d, _) = run_cmd("nmcli", &["-g", "gsm.apn", "connection", "show", &name]);
                    if ok_d {
                        apn = out_d.trim().to_string();
                    }
                    let active = active_names.contains(&name);
                    apns.push(ApnProfile { name, apn, active });
                }
            }
        }
    }

    let status = if apns.is_empty() {
        "No APN profiles configured".into()
    } else {
        format!("{} APN profile(s)", apns.len())
    };

    CellularState {
        modem_status,
        carrier,
        sim_status,
        mobile_data_enabled,
        apns,
        status,
    }
}

pub fn cellular_set_data(on: bool) -> String {
    let val = if on { "on" } else { "off" };
    let (ok, _, err) = run_cmd("nmcli", &["radio", "wwan", val]);
    if ok {
        if on { "Mobile data enabled".into() } else { "Mobile data disabled".into() }
    } else {
        format!("Failed: {}", err.trim())
    }
}

pub fn cellular_add_apn(name: &str, apn: &str) -> String {
    let name = name.trim();
    let apn = apn.trim();
    if name.is_empty() || apn.is_empty() {
        return "Enter both Profile Name and APN".into();
    }
    let (ok, _, err) = run_cmd(
        "nmcli",
        &["connection", "add", "type", "gsm", "ifname", "*", "con-name", name, "apn", apn],
    );
    if ok {
        format!("Added APN '{name}'")
    } else {
        format!("Could not add APN: {}", err.trim())
    }
}

pub fn cellular_delete_apn(name: &str) -> String {
    let (ok, _, err) = run_cmd("nmcli", &["connection", "delete", name]);
    if ok {
        format!("Deleted APN '{name}'")
    } else {
        format!("Could not delete APN: {}", err.trim())
    }
}
