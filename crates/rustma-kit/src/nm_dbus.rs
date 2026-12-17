// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Secure NetworkManager D-Bus Wi-Fi connection helpers.
//!
//! Uses `zbus::blocking::Connection::system()` directly over the system D-Bus
//! so Wi-Fi pre-shared keys are NEVER passed in process command-line arguments
//! (`argv` / `/proc/<pid>/cmdline`).

use std::collections::HashMap;
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Str, Value};

const NM_SERVICE: &str = "org.freedesktop.NetworkManager";
const NM_PATH: &str = "/org/freedesktop/NetworkManager";
const NM_IFACE: &str = "org.freedesktop.NetworkManager";
const NM_DEVICE_IFACE: &str = "org.freedesktop.NetworkManager.Device";
const NM_SETTINGS_PATH: &str = "/org/freedesktop/NetworkManager/Settings";
const NM_SETTINGS_IFACE: &str = "org.freedesktop.NetworkManager.Settings";
const NM_CONN_IFACE: &str = "org.freedesktop.NetworkManager.Settings.Connection";

/// NetworkManager `NM_DEVICE_TYPE_WIFI`.
const NM_DEVICE_TYPE_WIFI: u32 = 2;
/// NetworkManager `NM_DEVICE_STATE_UNMANAGED` / `NM_DEVICE_STATE_UNAVAILABLE`.
const NM_DEVICE_STATE_UNMANAGED: u32 = 10;
const NM_DEVICE_STATE_UNAVAILABLE: u32 = 20;

/// D-Bus `a{sa{sv}}` NetworkManager connection settings dictionary.
pub type ConnectionSettings = HashMap<String, HashMap<String, OwnedValue>>;

fn owned_str(s: &str) -> OwnedValue {
    OwnedValue::from(Str::from(s.to_owned()))
}

fn owned_bool(b: bool) -> OwnedValue {
    OwnedValue::from(b)
}

fn owned_bytes(bytes: &[u8]) -> OwnedValue {
    OwnedValue::try_from(Value::from(bytes.to_vec()))
        .expect("byte array converts to D-Bus OwnedValue")
}

/// Builds a NetworkManager `a{sa{sv}}` Wi-Fi connection settings dictionary.
///
/// - Open network (`password.is_empty()`): omits `802-11-wireless-security`.
/// - Secured network (`!password.is_empty()`): adds `802-11-wireless-security`
///   with `key-mgmt = "wpa-psk"` and `psk = password`.
pub fn build_wifi_connection_settings(ssid: &str, password: &str) -> ConnectionSettings {
    let mut settings: ConnectionSettings = HashMap::new();

    let mut connection = HashMap::new();
    connection.insert("id".to_string(), owned_str(ssid));
    connection.insert("type".to_string(), owned_str("802-11-wireless"));
    connection.insert("autoconnect".to_string(), owned_bool(true));
    settings.insert("connection".to_string(), connection);

    let mut wireless = HashMap::new();
    wireless.insert("ssid".to_string(), owned_bytes(ssid.as_bytes()));
    wireless.insert("mode".to_string(), owned_str("infrastructure"));
    settings.insert("802-11-wireless".to_string(), wireless);

    if !password.is_empty() {
        let mut security = HashMap::new();
        security.insert("key-mgmt".to_string(), owned_str("wpa-psk"));
        security.insert("psk".to_string(), owned_str(password));
        settings.insert("802-11-wireless-security".to_string(), security);
    }

    let mut ipv4 = HashMap::new();
    ipv4.insert("method".to_string(), owned_str("auto"));
    settings.insert("ipv4".to_string(), ipv4);

    let mut ipv6 = HashMap::new();
    ipv6.insert("method".to_string(), owned_str("auto"));
    settings.insert("ipv6".to_string(), ipv6);

    settings
}

/// Finds an active Wi-Fi device object path (`DeviceType == 2`) via NetworkManager.
fn find_wifi_device(conn: &Connection) -> Result<OwnedObjectPath, String> {
    let nm = Proxy::new(conn, NM_SERVICE, NM_PATH, NM_IFACE)
        .map_err(|e| format!("NetworkManager proxy failed: {e}"))?;

    let devices: Vec<OwnedObjectPath> = nm
        .call("GetDevices", &())
        .map_err(|e| format!("NetworkManager.GetDevices failed: {e}"))?;

    let mut fallback: Option<OwnedObjectPath> = None;

    for dev_path in devices {
        let (dev_type, state) = {
            let Ok(dev_proxy) = Proxy::new(conn, NM_SERVICE, dev_path.as_str(), NM_DEVICE_IFACE)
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
            return Ok(dev_path);
        }
        if fallback.is_none() {
            fallback = Some(dev_path);
        }
    }

    fallback.ok_or_else(|| "No Wi-Fi device found via NetworkManager".to_string())
}

/// Searches NetworkManager saved connections for an existing Wi-Fi profile matching `ssid`.
fn find_saved_wifi_connection(conn: &Connection, ssid: &str) -> Option<OwnedObjectPath> {
    let settings_proxy = Proxy::new(conn, NM_SERVICE, NM_SETTINGS_PATH, NM_SETTINGS_IFACE).ok()?;
    let connections: Vec<OwnedObjectPath> = settings_proxy.call("ListConnections", &()).ok()?;
    let target_ssid = ssid.as_bytes();

    for conn_path in connections {
        let map = {
            let Ok(c_proxy) = Proxy::new(conn, NM_SERVICE, conn_path.as_str(), NM_CONN_IFACE)
            else {
                continue;
            };
            let Ok(map) = c_proxy.call::<_, _, ConnectionSettings>("GetSettings", &()) else {
                continue;
            };
            map
        };

        let is_wifi = map
            .get("connection")
            .and_then(|c| c.get("type"))
            .and_then(|v| <&str>::try_from(v).ok())
            == Some("802-11-wireless");
        if !is_wifi {
            continue;
        }

        let ssid_matches = map
            .get("802-11-wireless")
            .and_then(|w| w.get("ssid"))
            .and_then(|v| v.try_clone().ok())
            .and_then(|v| Vec::<u8>::try_from(v).ok())
            .map(|b| b.as_slice() == target_ssid)
            .unwrap_or(false);

        if ssid_matches {
            return Some(conn_path);
        }
    }

    None
}

/// Connects to a Wi-Fi network over NetworkManager D-Bus without exposing credentials
/// in process command-line arguments.
///
/// - When `password` is empty and a saved NetworkManager profile for `ssid` already exists,
///   activates that saved profile cleanly via `ActivateConnection`.
/// - Otherwise builds an `a{sa{sv}}` connection dictionary and calls
///   `AddAndActivateConnection(settings, device_path, ObjectPath("/"))`.
pub fn connect_wifi(ssid: &str, password: &str) -> Result<(), String> {
    connect_hotspot_or_ap(ssid, password, None)
}

/// Connects to a Wi-Fi network or specific AccessPoint object path over NetworkManager D-Bus.
pub fn connect_hotspot_or_ap(
    ssid: &str,
    password: &str,
    ap_object_path: Option<&str>,
) -> Result<(), String> {
    let ssid = ssid.trim();
    if ssid.is_empty() {
        return Err("SSID must not be empty".to_string());
    }

    let specific_object = match ap_object_path {
        Some(path) if !path.is_empty() => {
            ObjectPath::try_from(path).map_err(|e| format!("Invalid AP object path: {e}"))?
        }
        _ => ObjectPath::try_from("/").expect("root object path is valid"),
    };

    let conn = Connection::system()
        .map_err(|e| format!("Failed to connect to system D-Bus: {e}"))?;
    let device_path = find_wifi_device(&conn)?;
    let nm = Proxy::new(&conn, NM_SERVICE, NM_PATH, NM_IFACE)
        .map_err(|e| format!("NetworkManager proxy failed: {e}"))?;

    // For already-saved connections without a new password, activate the existing profile.
    if password.is_empty() {
        if let Some(saved_conn) = find_saved_wifi_connection(&conn, ssid) {
            let _active: OwnedObjectPath = nm
                .call(
                    "ActivateConnection",
                    &(saved_conn.as_ref(), device_path.as_ref(), &specific_object),
                )
                .map_err(|e| format!("NetworkManager.ActivateConnection failed: {e}"))?;
            return Ok(());
        }
    }

    let settings = build_wifi_connection_settings(ssid, password);
    let (_conn_path, _active_path): (OwnedObjectPath, OwnedObjectPath) = nm
        .call(
            "AddAndActivateConnection",
            &(settings, device_path.as_ref(), &specific_object),
        )
        .map_err(|e| format!("NetworkManager.AddAndActivateConnection failed: {e}"))?;

    Ok(())
}

/// Disconnects the active Wi-Fi device via NetworkManager D-Bus.
pub fn disconnect_wifi() -> Result<(), String> {
    let conn = Connection::system()
        .map_err(|e| format!("Failed to connect to system D-Bus: {e}"))?;
    let device_path = find_wifi_device(&conn)?;
    let dev_proxy = Proxy::new(&conn, NM_SERVICE, device_path.as_str(), NM_DEVICE_IFACE)
        .map_err(|e| format!("NetworkManager device proxy failed: {e}"))?;

    dev_proxy
        .call::<_, _, ()>("Disconnect", &())
        .map_err(|e| format!("NetworkManager.Device.Disconnect failed: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_wifi_settings_dict_has_no_security_section() {
        let settings = build_wifi_connection_settings("PublicCafe", "");

        let conn = settings.get("connection").expect("connection section");
        assert_eq!(
            <&str>::try_from(conn.get("id").unwrap()).unwrap(),
            "PublicCafe"
        );
        assert_eq!(
            <&str>::try_from(conn.get("type").unwrap()).unwrap(),
            "802-11-wireless"
        );
        assert!(bool::try_from(conn.get("autoconnect").unwrap()).unwrap());

        let wifi = settings.get("802-11-wireless").expect("wireless section");
        let ssid_val = wifi.get("ssid").unwrap();
        assert_eq!(ssid_val.value_signature().as_str(), "ay");
        assert_eq!(
            Vec::<u8>::try_from(ssid_val.try_clone().unwrap()).unwrap(),
            b"PublicCafe".to_vec()
        );
        assert_eq!(
            <&str>::try_from(wifi.get("mode").unwrap()).unwrap(),
            "infrastructure"
        );

        assert!(
            !settings.contains_key("802-11-wireless-security"),
            "open network must not include 802-11-wireless-security"
        );

        let ipv4 = settings.get("ipv4").expect("ipv4 section");
        assert_eq!(<&str>::try_from(ipv4.get("method").unwrap()).unwrap(), "auto");

        let ipv6 = settings.get("ipv6").expect("ipv6 section");
        assert_eq!(<&str>::try_from(ipv6.get("method").unwrap()).unwrap(), "auto");
    }

    #[test]
    fn wpa_psk_settings_dict_includes_security_section() {
        let settings = build_wifi_connection_settings("HomeWiFi", "s3cr3t-passphrase");

        let sec = settings
            .get("802-11-wireless-security")
            .expect("security section for WPA-PSK");
        assert_eq!(
            <&str>::try_from(sec.get("key-mgmt").unwrap()).unwrap(),
            "wpa-psk"
        );
        assert_eq!(
            <&str>::try_from(sec.get("psk").unwrap()).unwrap(),
            "s3cr3t-passphrase"
        );
    }

    #[test]
    fn empty_ssid_rejected_before_dbus() {
        let err = connect_wifi("   ", "secret").unwrap_err();
        assert!(err.contains("SSID"));
    }

    #[test]
    fn module_never_spawns_cli_processes_with_passwords() {
        // Guard against regressions that re-introduce CLI subprocess calls exposing PSKs in argv.
        let src = include_str!("nm_dbus.rs");
        let code_before_tests = src.split("#[cfg(test)]").next().unwrap_or(src);
        assert!(
            !code_before_tests.contains("std::process::Command"),
            "nm_dbus must use D-Bus, never std::process::Command"
        );
        assert!(
            !code_before_tests.contains("nmcli"),
            "nm_dbus must use D-Bus, never nmcli"
        );
    }
}
