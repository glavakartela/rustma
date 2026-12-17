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
    match rustma_kit::nm_dbus::connect_wifi(ssid, password) {
        Ok(()) => format!("Connected to {ssid}"),
        Err(msg) => format!("Connection failed: {msg}"),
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

const HOTSPOT_PW_ALPHABET: &[u8] =
    b"abcdefghjkmnpqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ23456789";
const HOTSPOT_PW_LEN: usize = 12;

/// Generates a 12-character random alphanumeric hotspot passphrase from `/dev/urandom`
/// (with a fallback mixing PID + timestamp nanos if `/dev/urandom` is unreadable).
pub fn generate_hotspot_password() -> String {
    use std::io::Read;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static FALLBACK_COUNTER: AtomicU64 = AtomicU64::new(0);

    let alphabet = HOTSPOT_PW_ALPHABET;
    let limit = (u8::MAX as usize / alphabet.len()) * alphabet.len();
    let mut out = String::with_capacity(HOTSPOT_PW_LEN);

    if let Ok(mut file) = std::fs::File::open("/dev/urandom") {
        let mut buf = [0u8; 32];
        while out.len() < HOTSPOT_PW_LEN {
            if file.read_exact(&mut buf).is_err() {
                break;
            }
            for &b in &buf {
                if (b as usize) < limit {
                    out.push(alphabet[(b as usize) % alphabet.len()] as char);
                    if out.len() == HOTSPOT_PW_LEN {
                        break;
                    }
                }
            }
        }
    }

    if out.len() < HOTSPOT_PW_LEN {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        let pid = std::process::id() as u64;
        let seq = FALLBACK_COUNTER.fetch_add(1, Ordering::Relaxed);
        let mut state = nanos
            ^ pid.wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ seq.wrapping_mul(0xBF58_476D_1CE4_E5B9);
        while out.len() < HOTSPOT_PW_LEN {
            state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = state;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^= z >> 31;
            let idx = (z as usize) % alphabet.len();
            out.push(alphabet[idx] as char);
        }
    }

    out
}

pub fn hotspot_state() -> HotspotState {
    let ssid = config::read_value("Hotspot", "SSID").unwrap_or_else(|| "PlasmaMobile".into());
    let password = match config::read_value("Hotspot", "Password") {
        Some(pw) if pw.trim().len() >= 8 => pw,
        _ => {
            let generated = generate_hotspot_password();
            config::write_value("Hotspot", "Password", &generated);
            generated
        }
    };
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

fn build_hotspot_settings(
    ssid: &str,
    psk: &str,
) -> Result<rustma_kit::nm_dbus::ConnectionSettings, String> {
    use zbus::zvariant::{OwnedValue, Str, Value};

    let mut settings: rustma_kit::nm_dbus::ConnectionSettings = HashMap::new();

    let mut connection = HashMap::new();
    connection.insert("id".to_string(), OwnedValue::from(Str::from("Hotspot")));
    connection.insert(
        "type".to_string(),
        OwnedValue::from(Str::from("802-11-wireless")),
    );
    connection.insert("autoconnect".to_string(), OwnedValue::from(false));
    settings.insert("connection".to_string(), connection);

    let mut wireless = HashMap::new();
    let ssid_val = OwnedValue::try_from(Value::from(ssid.as_bytes().to_vec()))
        .map_err(|e| format!("Failed to encode SSID: {e}"))?;
    wireless.insert("ssid".to_string(), ssid_val);
    wireless.insert("mode".to_string(), OwnedValue::from(Str::from("ap")));
    wireless.insert("band".to_string(), OwnedValue::from(Str::from("bg")));
    settings.insert("802-11-wireless".to_string(), wireless);

    let mut security = HashMap::new();
    security.insert(
        "key-mgmt".to_string(),
        OwnedValue::from(Str::from("wpa-psk")),
    );
    security.insert(
        "psk".to_string(),
        OwnedValue::from(Str::from(psk.to_owned())),
    );
    settings.insert("802-11-wireless-security".to_string(), security);

    let mut ipv4 = HashMap::new();
    ipv4.insert("method".to_string(), OwnedValue::from(Str::from("shared")));
    settings.insert("ipv4".to_string(), ipv4);

    let mut ipv6 = HashMap::new();
    ipv6.insert("method".to_string(), OwnedValue::from(Str::from("ignore")));
    settings.insert("ipv6".to_string(), ipv6);

    Ok(settings)
}

fn start_hotspot_dbus(ssid: &str, psk: &str) -> Result<(), String> {
    use zbus::blocking::{Connection, Proxy};
    use zbus::zvariant::{ObjectPath, OwnedObjectPath};

    const NM_SERVICE: &str = "org.freedesktop.NetworkManager";
    const NM_PATH: &str = "/org/freedesktop/NetworkManager";
    const NM_IFACE: &str = "org.freedesktop.NetworkManager";
    const NM_DEVICE_IFACE: &str = "org.freedesktop.NetworkManager.Device";
    const NM_SETTINGS_PATH: &str = "/org/freedesktop/NetworkManager/Settings";
    const NM_SETTINGS_IFACE: &str = "org.freedesktop.NetworkManager.Settings";
    const NM_CONN_IFACE: &str = "org.freedesktop.NetworkManager.Settings.Connection";
    const NM_DEVICE_TYPE_WIFI: u32 = 2;
    const NM_DEVICE_STATE_UNMANAGED: u32 = 10;
    const NM_DEVICE_STATE_UNAVAILABLE: u32 = 20;

    let conn = Connection::system()
        .map_err(|e| format!("Failed to connect to system D-Bus: {e}"))?;
    let nm = Proxy::new(&conn, NM_SERVICE, NM_PATH, NM_IFACE)
        .map_err(|e| format!("NetworkManager proxy failed: {e}"))?;

    let devices: Vec<OwnedObjectPath> = nm
        .call("GetDevices", &())
        .map_err(|e| format!("NetworkManager.GetDevices failed: {e}"))?;

    let mut wifi_dev: Option<OwnedObjectPath> = None;
    let mut fallback: Option<OwnedObjectPath> = None;
    for dev_path in devices {
        let (dev_type, state) = {
            let Ok(dev_proxy) = Proxy::new(&conn, NM_SERVICE, dev_path.as_str(), NM_DEVICE_IFACE)
            else {
                continue;
            };
            let Ok(dev_type) = dev_proxy.get_property::<u32>("DeviceType") else {
                continue;
            };
            let state = dev_proxy.get_property::<u32>("State").unwrap_or(0);
            (dev_type, state)
        };
        if dev_type != NM_DEVICE_TYPE_WIFI {
            continue;
        }
        if state != NM_DEVICE_STATE_UNMANAGED && state != NM_DEVICE_STATE_UNAVAILABLE {
            wifi_dev = Some(dev_path);
            break;
        }
        if fallback.is_none() {
            fallback = Some(dev_path);
        }
    }
    let device_path = wifi_dev
        .or(fallback)
        .ok_or_else(|| "No Wi-Fi device found via NetworkManager".to_string())?;

    let settings = build_hotspot_settings(ssid, psk)?;
    let root_obj = ObjectPath::try_from("/")
        .map_err(|e| format!("Invalid root object path: {e}"))?;

    // If a "Hotspot" saved connection already exists, update it in place and activate it.
    if let Ok(settings_proxy) = Proxy::new(&conn, NM_SERVICE, NM_SETTINGS_PATH, NM_SETTINGS_IFACE) {
        if let Ok(conns) = settings_proxy.call::<_, _, Vec<OwnedObjectPath>>("ListConnections", &()) {
            for conn_path in conns {
                let Ok(c_proxy) = Proxy::new(&conn, NM_SERVICE, conn_path.as_str(), NM_CONN_IFACE)
                else {
                    continue;
                };
                let Ok(map) = c_proxy
                    .call::<_, _, rustma_kit::nm_dbus::ConnectionSettings>("GetSettings", &())
                else {
                    continue;
                };
                let is_hotspot = map
                    .get("connection")
                    .and_then(|c| c.get("id"))
                    .and_then(|v| <&str>::try_from(v).ok())
                    .map(|id| id == "Hotspot")
                    .unwrap_or(false);
                if is_hotspot {
                    c_proxy
                        .call::<_, _, ()>("Update", &(settings,))
                        .map_err(|e| format!("NetworkManager.Connection.Update failed: {e}"))?;
                    let _active: OwnedObjectPath = nm
                        .call(
                            "ActivateConnection",
                            &(conn_path.as_ref(), device_path.as_ref(), &root_obj),
                        )
                        .map_err(|e| format!("NetworkManager.ActivateConnection failed: {e}"))?;
                    return Ok(());
                }
            }
        }
    }

    let (_conn_path, _active_path): (OwnedObjectPath, OwnedObjectPath) = nm
        .call(
            "AddAndActivateConnection",
            &(settings, device_path.as_ref(), &root_obj),
        )
        .map_err(|e| format!("NetworkManager.AddAndActivateConnection failed: {e}"))?;

    Ok(())
}

pub fn hotspot_set_active(on: bool, ssid: &str, password: &str) -> (String, String) {
    let ssid_eff = if ssid.trim().is_empty() {
        "PlasmaMobile"
    } else {
        ssid.trim()
    };
    if on {
        let (pw_eff, generated) = if password.trim().len() < 8 {
            (generate_hotspot_password(), true)
        } else {
            (password.to_string(), false)
        };
        hotspot_save_config(ssid_eff, &pw_eff);
        let status = match start_hotspot_dbus(ssid_eff, &pw_eff) {
            Ok(()) if generated => {
                format!("Hotspot started: {ssid_eff} (new password generated: {pw_eff})")
            }
            Ok(()) => format!("Hotspot started: {ssid_eff}"),
            Err(msg) if generated => {
                format!("Hotspot failed (new password generated: {pw_eff}): {msg}")
            }
            Err(msg) => format!("Hotspot failed: {msg}"),
        };
        (status, pw_eff)
    } else {
        let pw_saved = if password.trim().len() >= 8 {
            password.to_string()
        } else {
            config::read_value("Hotspot", "Password")
                .filter(|pw| pw.trim().len() >= 8)
                .unwrap_or_else(generate_hotspot_password)
        };
        hotspot_save_config(ssid_eff, &pw_saved);
        if !has_tool("nmcli") {
            return ("NetworkManager (nmcli) not installed".into(), pw_saved);
        }
        let (ok, _, err) = run_cmd("nmcli", &["connection", "down", "Hotspot"]);
        let status = if ok {
            "Hotspot stopped".into()
        } else {
            format!("Could not stop hotspot: {}", err.trim())
        };
        (status, pw_saved)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotspot_settings_use_ap_mode_and_wpa_psk() {
        let settings = build_hotspot_settings("PlasmaMobile", "s3cr3t-hotspot").expect("settings");
        let wifi = settings.get("802-11-wireless").expect("wifi section");
        assert_eq!(<&str>::try_from(wifi.get("mode").unwrap()).unwrap(), "ap");
        let sec = settings
            .get("802-11-wireless-security")
            .expect("security section");
        assert_eq!(<&str>::try_from(sec.get("key-mgmt").unwrap()).unwrap(), "wpa-psk");
        assert_eq!(
            <&str>::try_from(sec.get("psk").unwrap()).unwrap(),
            "s3cr3t-hotspot"
        );
        let ipv4 = settings.get("ipv4").expect("ipv4 section");
        assert_eq!(<&str>::try_from(ipv4.get("method").unwrap()).unwrap(), "shared");
    }

    #[test]
    fn no_password_passed_to_nmcli_argv() {
        let src = include_str!("network.rs");
        let code = src.split("#[cfg(test)]").next().unwrap_or(src);
        assert!(
            !code.contains("\"password\""),
            "network.rs must never pass password arguments in nmcli argv"
        );
    }

    #[test]
    fn generated_hotspot_password_is_valid_and_distinct() {
        let weak_default = concat!("1234", "5678");
        let mut seen = HashSet::new();
        for _ in 0..16 {
            let pw = generate_hotspot_password();
            assert_eq!(pw.len(), HOTSPOT_PW_LEN);
            assert!(
                pw.bytes().all(|b| HOTSPOT_PW_ALPHABET.contains(&b)),
                "password contains unexpected character: {pw}"
            );
            assert_ne!(pw, weak_default);
            seen.insert(pw);
        }
        assert!(
            seen.len() > 1,
            "generate_hotspot_password should produce distinct values across calls"
        );
    }

    #[test]
    fn no_hardcoded_weak_hotspot_password() {
        let src = include_str!("network.rs");
        let weak_default = concat!("1234", "5678");
        assert!(
            !src.contains(weak_default),
            "network.rs must not contain the hardcoded weak hotspot password"
        );
    }
}
