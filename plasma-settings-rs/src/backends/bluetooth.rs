// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Bluetooth backend via `bluetoothctl` and `rfkill`.

use super::{has_tool, run_cmd, strip_ansi};
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub struct BtDevice {
    pub mac: String,
    pub name: String,
    pub paired: bool,
    pub connected: bool,
}

#[derive(Clone, Debug)]
pub struct BluetoothState {
    pub powered: bool,
    pub discoverable: bool,
    pub status: String,
    pub devices: Vec<BtDevice>,
}

pub fn bluetooth_state() -> BluetoothState {
    // Check rfkill first as fallback for adapter presence / soft-block
    let mut rfkill_unblocked = false;
    if has_tool("rfkill") {
        let (ok, out, _) = run_cmd("rfkill", &["list", "bluetooth"]);
        if ok && !out.trim().is_empty() {
            rfkill_unblocked = out.contains("Soft blocked: no") && out.contains("Hard blocked: no");
        }
    }

    if !has_tool("bluetoothctl") {
        return BluetoothState {
            powered: rfkill_unblocked,
            discoverable: false,
            status: "bluetoothctl is not installed.".into(),
            devices: Vec::new(),
        };
    }

    let (ok_show, out_show, err_show) = run_cmd("bluetoothctl", &["show"]);
    if !ok_show || out_show.contains("No default controller") || out_show.contains("Failed to connect") {
        let msg = if !err_show.trim().is_empty() {
            err_show.lines().next().unwrap_or("BlueZ unavailable").trim().to_string()
        } else {
            out_show.lines().next().unwrap_or("Bluetooth daemon unavailable").trim().to_string()
        };
        return BluetoothState {
            powered: rfkill_unblocked,
            discoverable: false,
            status: msg,
            devices: Vec::new(),
        };
    }

    let clean_show = strip_ansi(&out_show);
    let mut powered = false;
    let mut discoverable = false;
    for line in clean_show.lines() {
        let l = line.trim();
        if let Some(val) = l.strip_prefix("Powered:") {
            powered = val.trim().eq_ignore_ascii_case("yes");
        } else if let Some(val) = l.strip_prefix("Discoverable:") {
            discoverable = val.trim().eq_ignore_ascii_case("yes");
        }
    }

    let mut devices_map: HashMap<String, BtDevice> = HashMap::new();

    // All known devices
    let (ok_dev, out_dev, _) = run_cmd("bluetoothctl", &["devices"]);
    if ok_dev {
        for line in strip_ansi(&out_dev).lines() {
            if let Some(rest) = line.trim().strip_prefix("Device ") {
                let mut parts = rest.splitn(2, ' ');
                if let (Some(mac), Some(name)) = (parts.next(), parts.next()) {
                    devices_map.insert(
                        mac.to_string(),
                        BtDevice {
                            mac: mac.to_string(),
                            name: name.trim().to_string(),
                            paired: false,
                            connected: false,
                        },
                    );
                }
            }
        }
    }

    // Paired devices
    let (ok_paired, out_paired, _) = run_cmd("bluetoothctl", &["devices", "Paired"]);
    if ok_paired {
        for line in strip_ansi(&out_paired).lines() {
            if let Some(rest) = line.trim().strip_prefix("Device ") {
                if let Some(mac) = rest.split_whitespace().next() {
                    if let Some(d) = devices_map.get_mut(mac) {
                        d.paired = true;
                    }
                }
            }
        }
    }

    // Connected devices
    let (ok_conn, out_conn, _) = run_cmd("bluetoothctl", &["devices", "Connected"]);
    if ok_conn {
        for line in strip_ansi(&out_conn).lines() {
            if let Some(rest) = line.trim().strip_prefix("Device ") {
                if let Some(mac) = rest.split_whitespace().next() {
                    if let Some(d) = devices_map.get_mut(mac) {
                        d.connected = true;
                        d.paired = true;
                    }
                }
            }
        }
    }

    let mut devices: Vec<BtDevice> = devices_map.into_values().collect();
    devices.sort_by(|a, b| {
        b.connected
            .cmp(&a.connected)
            .then_with(|| b.paired.cmp(&a.paired))
            .then_with(|| a.name.cmp(&b.name))
    });

    let status = if !powered {
        "Bluetooth is turned off".into()
    } else if devices.is_empty() {
        "No devices found. Tap Scan to discover nearby devices.".into()
    } else {
        let conn_count = devices.iter().filter(|d| d.connected).count();
        if conn_count > 0 {
            format!("{conn_count} connected, {} total", devices.len())
        } else {
            format!("{} device(s) available", devices.len())
        }
    };

    BluetoothState {
        powered,
        discoverable,
        status,
        devices,
    }
}

pub fn bluetooth_set_power(on: bool) -> String {
    if has_tool("rfkill") {
        let _ = run_cmd("rfkill", &[if on { "unblock" } else { "block" }, "bluetooth"]);
    }
    if has_tool("bluetoothctl") {
        let (ok, _, err) = run_cmd("bluetoothctl", &["power", if on { "on" } else { "off" }]);
        if ok {
            return if on { "Bluetooth enabled".into() } else { "Bluetooth disabled".into() };
        }
        return format!("Bluetooth power error: {}", err.trim());
    }
    if on { "Bluetooth unblocked".into() } else { "Bluetooth blocked".into() }
}

pub fn bluetooth_set_discoverable(on: bool) -> String {
    let (ok, _, err) = run_cmd("bluetoothctl", &["discoverable", if on { "on" } else { "off" }]);
    if ok {
        if on { "Device is now discoverable".into() } else { "Discoverable turned off".into() }
    } else {
        format!("Discoverable error: {}", err.trim())
    }
}

pub fn bluetooth_scan_short() -> String {
    if !has_tool("bluetoothctl") {
        return "bluetoothctl unavailable".into();
    }
    // bluetoothctl --timeout 5 scan on
    let (ok, _, err) = run_cmd("bluetoothctl", &["--timeout", "4", "scan", "on"]);
    if ok {
        "Scan finished".into()
    } else {
        format!("Scan note: {}", err.lines().next().unwrap_or("completed").trim())
    }
}

pub fn bluetooth_connect(mac: &str) -> String {
    let (ok, _, err) = run_cmd("bluetoothctl", &["connect", mac]);
    if ok {
        format!("Connected to {mac}")
    } else {
        format!("Connect failed: {}", err.lines().next().unwrap_or("error").trim())
    }
}

pub fn bluetooth_disconnect(mac: &str) -> String {
    let (ok, _, err) = run_cmd("bluetoothctl", &["disconnect", mac]);
    if ok {
        format!("Disconnected {mac}")
    } else {
        format!("Disconnect failed: {}", err.lines().next().unwrap_or("error").trim())
    }
}

pub fn bluetooth_pair(mac: &str) -> String {
    let _ = run_cmd("bluetoothctl", &["trust", mac]);
    let (ok, _, err) = run_cmd("bluetoothctl", &["pair", mac]);
    if ok {
        let _ = run_cmd("bluetoothctl", &["connect", mac]);
        format!("Paired with {mac}")
    } else {
        format!("Pair failed: {}", err.lines().next().unwrap_or("error").trim())
    }
}
