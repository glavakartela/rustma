// DEPS: zbus = "5"
// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2023 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later OR LicenseRef-KDE-Accepted-GPL

use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};

const MODEM_MANAGER_SERVICE: &str = "org.freedesktop.ModemManager1";
const MODEM_MANAGER_PATH: &str = "/org/freedesktop/ModemManager1";
const MODEM_MANAGER_MODEM_INTERFACE: &str = "org.freedesktop.ModemManager1.Modem";
const MODEM_MANAGER_SIM_INTERFACE: &str = "org.freedesktop.ModemManager1.Sim";

const NETWORK_MANAGER_SERVICE: &str = "org.freedesktop.NetworkManager";
const NETWORK_MANAGER_PATH: &str = "/org/freedesktop/NetworkManager";
const NETWORK_MANAGER_INTERFACE: &str = "org.freedesktop.NetworkManager";
const NETWORK_MANAGER_DEVICE_INTERFACE: &str = "org.freedesktop.NetworkManager.Device";

const DBUS_OBJECT_MANAGER_INTERFACE: &str = "org.freedesktop.DBus.ObjectManager";

/// `NetworkManager::Setting::NotRequired`
const NM_SETTING_SECRET_NOT_REQUIRED: u32 = 0x04;
/// `NetworkManager::GsmSetting::NetworkType::Prefer4GLte`
const NM_GSM_NETWORK_TYPE_PREFER_4G_LTE: i32 = 5;

const APN_PROVIDERS_RELATIVE_PATH: &str = "plasma-mobile-apn-info/apns-full-conf.xml";

type ManagedObjects = HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct APNEntry {
    pub apn: String,
    pub carrier: String,
    pub protocol: String,
}

#[derive(Debug, Default)]
pub struct AutoDetectAPN;

impl AutoDetectAPN {
    pub fn new() -> Self {
        let instance = Self;
        instance.check_and_add_autodetected_apn();
        instance
    }

    /// Creates an instance without immediately running APN autodetection.
    pub fn without_startup_check() -> Self {
        Self
    }

    pub fn check_and_add_autodetected_apn(&self) {
        if !runtime_platform().iter().any(|p| p == "phone") {
            eprintln!(
                "[org.kde.plasma.autodetectapn] Not running APN autodetection because this is not a Plasma Mobile session..."
            );
            return;
        }

        eprintln!("[org.kde.plasma.autodetectapn] Running APN autodetection...");

        let conn = match Connection::system() {
            Ok(conn) => conn,
            Err(err) => {
                eprintln!(
                    "[org.kde.plasma.autodetectapn] Failed to connect to system D-Bus: {err}"
                );
                return;
            }
        };

        let managed_objects = match fetch_modem_manager_objects(&conn) {
            Ok(objects) => objects,
            Err(err) => {
                eprintln!(
                    "[org.kde.plasma.autodetectapn] Failed to query ModemManager devices: {err}"
                );
                return;
            }
        };

        for (device_path, interfaces) in &managed_objects {
            let Some(modem_props) = interfaces.get(MODEM_MANAGER_MODEM_INTERFACE) else {
                continue;
            };

            let mm_modem_uni = device_path.as_str();
            let Some(nm_modem_uni) = self.find_nm_modem(&conn, mm_modem_uni) else {
                continue;
            };

            let Some(sim_path) = modem_props
                .get("Sim")
                .and_then(value_as_object_path_string)
                .filter(|p| !p.is_empty() && p != "/")
            else {
                continue;
            };

            // Detect whether the modem already has an APN.
            // Matches C++ check on nmModem->availableConnections().
            match nm_device_available_connections(&conn, &nm_modem_uni) {
                Ok(conns) if !conns.is_empty() => {
                    eprintln!(
                        "[org.kde.plasma.autodetectapn] Modem {nm_modem_uni} already has a connection configured"
                    );
                    continue;
                }
                Ok(_) => {}
                Err(err) => {
                    eprintln!(
                        "[org.kde.plasma.autodetectapn] Failed to query connections for {nm_modem_uni}: {err}"
                    );
                    continue;
                }
            }

            let sim_info = match fetch_sim_info(&conn, &sim_path) {
                Ok(info) => info,
                Err(err) => {
                    eprintln!(
                        "[org.kde.plasma.autodetectapn] Failed to read SIM properties from {sim_path}: {err}"
                    );
                    continue;
                }
            };

            let detected_apn = match self.find_apn(
                &sim_info.operator_code,
                &sim_info.gid1,
                &sim_info.spn,
                &sim_info.imsi,
            ) {
                Some(entry) if !entry.apn.is_empty() => entry,
                _ => {
                    eprintln!(
                        "[org.kde.plasma.autodetectapn] Could not find an APN for the SIM with code {}",
                        sim_info.operator_code
                    );
                    continue;
                }
            };

            if let Err(err) = add_and_activate_gsm_connection(&conn, &nm_modem_uni, &detected_apn) {
                eprintln!(
                    "[org.kde.plasma.autodetectapn] Error adding autodetected connection: {err}"
                );
            } else {
                eprintln!(
                    "[org.kde.plasma.autodetectapn] Successfully autodetected {} with APN {} .",
                    detected_apn.carrier, detected_apn.apn
                );
            }
        }
    }

    pub fn find_nm_modem(&self, conn: &Connection, mm_modem_uni: &str) -> Option<String> {
        let nm_proxy = Proxy::new(
            conn,
            NETWORK_MANAGER_SERVICE,
            NETWORK_MANAGER_PATH,
            NETWORK_MANAGER_INTERFACE,
        )
        .ok()?;

        let devices: Vec<OwnedObjectPath> = nm_proxy.call("GetAllDevices", &()).ok()?;
        for device_path in devices {
            let Ok(device_proxy) = Proxy::new(
                conn,
                NETWORK_MANAGER_SERVICE,
                device_path.as_str(),
                NETWORK_MANAGER_DEVICE_INTERFACE,
            ) else {
                continue;
            };
            if let Ok(udi) = device_proxy.get_property::<String>("Udi") {
                if udi == mm_modem_uni {
                    return Some(device_path.to_string());
                }
            }
        }
        None
    }

    pub fn find_apn(
        &self,
        operator_code: &str,
        gid1: &str,
        spn: &str,
        imsi: &str,
    ) -> Option<APNEntry> {
        let providers_file = locate_generic_data_file(APN_PROVIDERS_RELATIVE_PATH)?;
        let content = fs::read_to_string(providers_file).ok()?;
        self.find_apn_from_str(&content, operator_code, gid1, spn, imsi)
    }

    pub fn find_apn_from_str(
        &self,
        xml: &str,
        operator_code: &str,
        gid1: &str,
        spn: &str,
        imsi: &str,
    ) -> Option<APNEntry> {
        let elements = parse_apn_elements(xml)?;
        let mut candidates: Vec<APNEntry> = Vec::new();

        for attrs in elements {
            // Only entries for internet.
            let apn_type = attrs.get("type").map(String::as_str).unwrap_or("");
            if !apn_type.contains("default") {
                continue;
            }

            let mcc = attrs.get("mcc").map(String::as_str).unwrap_or("");
            let mnc = attrs.get("mnc").map(String::as_str).unwrap_or("");
            let mccmnc = format!("{mcc}{mnc}");

            if mccmnc == operator_code {
                let entry = APNEntry {
                    apn: attrs.get("apn").cloned().unwrap_or_default(),
                    carrier: attrs.get("carrier").cloned().unwrap_or_default(),
                    protocol: attrs
                        .get("protocol")
                        .cloned()
                        .unwrap_or_else(|| "IPV4V6".to_string()),
                };
                candidates.push(entry.clone());

                let mvno_type = attrs.get("mvno_type").map(String::as_str).unwrap_or("");
                let mvno_match_data = attrs
                    .get("mvno_match_data")
                    .map(String::as_str)
                    .unwrap_or("");

                // Check if we have an MVNO match and prioritize that.
                if (!gid1.is_empty() && mvno_type == "gid" && mvno_match_data == gid1)
                    || (!spn.is_empty() && mvno_type == "spn" && mvno_match_data == spn)
                    || (!imsi.is_empty()
                        && mvno_type == "imsi"
                        && imsi.starts_with(mvno_match_data))
                {
                    return Some(entry);
                }
            }
        }

        candidates.into_iter().next()
    }
}

struct SimInfo {
    operator_code: String,
    gid1: String,
    spn: String,
    imsi: String,
}

fn fetch_modem_manager_objects(conn: &Connection) -> zbus::Result<ManagedObjects> {
    let proxy = Proxy::new(
        conn,
        MODEM_MANAGER_SERVICE,
        MODEM_MANAGER_PATH,
        DBUS_OBJECT_MANAGER_INTERFACE,
    )?;
    proxy.call("GetManagedObjects", &())
}

fn nm_device_available_connections(
    conn: &Connection,
    nm_device_path: &str,
) -> zbus::Result<Vec<OwnedObjectPath>> {
    let proxy = Proxy::new(
        conn,
        NETWORK_MANAGER_SERVICE,
        nm_device_path,
        NETWORK_MANAGER_DEVICE_INTERFACE,
    )?;
    proxy.get_property("AvailableConnections")
}

fn fetch_sim_info(conn: &Connection, sim_path: &str) -> zbus::Result<SimInfo> {
    let proxy = Proxy::new(
        conn,
        MODEM_MANAGER_SERVICE,
        sim_path,
        MODEM_MANAGER_SIM_INTERFACE,
    )?;

    let operator_code = proxy
        .get_property::<String>("OperatorIdentifier")
        .unwrap_or_default();
    let gid1 = proxy
        .get_property::<OwnedValue>("Gid1")
        .ok()
        .map(|v| gid1_value_to_string(&v))
        .unwrap_or_default();
    let spn = proxy
        .get_property::<String>("OperatorName")
        .unwrap_or_default();
    let imsi = proxy.get_property::<String>("Imsi").unwrap_or_default();

    Ok(SimInfo {
        operator_code,
        gid1,
        spn,
        imsi,
    })
}

fn add_and_activate_gsm_connection(
    conn: &Connection,
    nm_device_path: &str,
    detected_apn: &APNEntry,
) -> zbus::Result<()> {
    let mut settings: HashMap<String, HashMap<String, Value<'_>>> = HashMap::new();

    let mut connection_section: HashMap<String, Value<'_>> = HashMap::new();
    connection_section.insert("id".to_string(), Value::from(detected_apn.carrier.as_str()));
    let uuid = generate_uuid_v4();
    connection_section.insert("uuid".to_string(), Value::from(uuid.as_str()));
    connection_section.insert("type".to_string(), Value::from("gsm"));
    connection_section.insert("autoconnect".to_string(), Value::from(true));

    let login_name = current_login_name();
    if !login_name.is_empty() {
        let permission = format!("user:{login_name}:");
        connection_section.insert("permissions".to_string(), Value::from(vec![permission]));
    }
    settings.insert("connection".to_string(), connection_section);

    let mut gsm_section: HashMap<String, Value<'_>> = HashMap::new();
    gsm_section.insert("apn".to_string(), Value::from(detected_apn.apn.as_str()));
    gsm_section.insert(
        "password-flags".to_string(),
        Value::from(NM_SETTING_SECRET_NOT_REQUIRED),
    );
    gsm_section.insert(
        "network-type".to_string(),
        Value::from(NM_GSM_NETWORK_TYPE_PREFER_4G_LTE),
    );
    gsm_section.insert("home-only".to_string(), Value::from(false));
    settings.insert("gsm".to_string(), gsm_section);

    if detected_apn.protocol == "IPV6" || detected_apn.protocol == "IPV4V6" {
        let mut ipv6_section: HashMap<String, Value<'_>> = HashMap::new();
        ipv6_section.insert("method".to_string(), Value::from("auto"));
        settings.insert("ipv6".to_string(), ipv6_section);
    }

    let nm_proxy = Proxy::new(
        conn,
        NETWORK_MANAGER_SERVICE,
        NETWORK_MANAGER_PATH,
        NETWORK_MANAGER_INTERFACE,
    )?;

    let device_obj = ObjectPath::try_from(nm_device_path)?;
    let specific_obj = ObjectPath::try_from("/")?;
    let _reply: (OwnedObjectPath, OwnedObjectPath) = nm_proxy.call(
        "AddAndActivateConnection",
        &(settings, device_obj, specific_obj),
    )?;

    Ok(())
}

fn value_as_object_path_string(value: &OwnedValue) -> Option<String> {
    match &**value {
        Value::ObjectPath(path) => Some(path.as_str().to_string()),
        Value::Str(s) => Some(s.as_str().to_string()),
        _ => None,
    }
}

fn gid1_value_to_string(value: &OwnedValue) -> String {
    match &**value {
        Value::Str(s) => s.as_str().to_string(),
        Value::Array(arr) => {
            let mut hex = String::with_capacity(arr.len() * 2);
            for item in arr.iter() {
                if let Value::U8(b) = item {
                    hex.push_str(&format!("{b:02x}"));
                }
            }
            hex
        }
        _ => String::new(),
    }
}

fn runtime_platform() -> Vec<String> {
    env::var("PLASMA_PLATFORM")
        .unwrap_or_default()
        .split(|c| c == ',' || c == ':')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

fn current_login_name() -> String {
    env::var("USER")
        .or_else(|_| env::var("LOGNAME"))
        .unwrap_or_default()
}

fn locate_generic_data_file(relative_path: &str) -> Option<PathBuf> {
    let mut search_dirs: Vec<PathBuf> = Vec::new();

    if let Some(data_home) = env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        search_dirs.push(PathBuf::from(data_home));
    } else if let Some(home) = env::var_os("HOME").filter(|v| !v.is_empty()) {
        search_dirs.push(Path::new(&home).join(".local/share"));
    }

    let data_dirs = env::var_os("XDG_DATA_DIRS")
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    for dir in env::split_paths(&data_dirs) {
        if !dir.as_os_str().is_empty() {
            search_dirs.push(dir);
        }
    }

    search_dirs
        .into_iter()
        .map(|dir| dir.join(relative_path))
        .find(|candidate| candidate.is_file())
}

fn generate_uuid_v4() -> String {
    let mut bytes = [0u8; 16];
    let filled_from_urandom = fs::File::open("/dev/urandom")
        .and_then(|mut f| {
            use std::io::Read;
            f.read_exact(&mut bytes)
        })
        .is_ok();

    if !filled_from_urandom {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let pid = u128::from(std::process::id());
        let seed = nanos ^ (pid << 64) ^ 0x9e37_79b9_7f4a_7c15_u128;
        bytes = seed.to_le_bytes();
    }

    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;

    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15],
    )
}

fn parse_apn_elements(xml: &str) -> Option<Vec<HashMap<String, String>>> {
    let xml = xml.strip_prefix('\u{feff}').unwrap_or(xml);
    let mut i = 0;
    let bytes = xml.as_bytes();
    let mut in_apns = false;
    let mut elements = Vec::new();

    while i < bytes.len() {
        let Some(rel_lt) = xml[i..].find('<') else {
            break;
        };
        i += rel_lt;

        if xml[i..].starts_with("<!--") {
            let end = xml[i + 4..].find("-->")?;
            i += 4 + end + 3;
            continue;
        }
        if xml[i..].starts_with("<?") {
            let end = xml[i + 2..].find("?>")?;
            i += 2 + end + 2;
            continue;
        }
        if xml[i..].starts_with("<!") {
            let end = xml[i + 2..].find('>')?;
            i += 2 + end + 1;
            continue;
        }

        let Some(tag_end) = find_tag_end(xml, i + 1) else {
            return None;
        };
        let raw_tag = xml[i + 1..tag_end].trim();
        i = tag_end + 1;

        if let Some(closing) = raw_tag.strip_prefix('/') {
            if closing.trim() == "apns" {
                break;
            }
            continue;
        }

        let trimmed = raw_tag.strip_suffix('/').unwrap_or(raw_tag).trim();
        let name_end = trimmed
            .find(|c: char| c.is_ascii_whitespace())
            .unwrap_or(trimmed.len());
        let tag_name = &trimmed[..name_end];
        let attr_str = &trimmed[name_end..];

        if tag_name == "apns" {
            in_apns = true;
            continue;
        }

        if in_apns && tag_name == "apn" {
            elements.push(parse_xml_attributes(attr_str));
        }
    }

    if in_apns {
        Some(elements)
    } else {
        None
    }
}

fn find_tag_end(xml: &str, start: usize) -> Option<usize> {
    let mut quote: Option<u8> = None;
    for (offset, &b) in xml.as_bytes()[start..].iter().enumerate() {
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if b == b'"' || b == b'\'' => quote = Some(b),
            None if b == b'>' => return Some(start + offset),
            None => {}
        }
    }
    None
}

fn parse_xml_attributes(mut input: &str) -> HashMap<String, String> {
    let mut attrs = HashMap::new();
    loop {
        input = input.trim_start();
        if input.is_empty() {
            break;
        }

        let Some(eq_idx) = input.find('=') else {
            break;
        };
        let name = input[..eq_idx].trim();
        let rest = input[eq_idx + 1..].trim_start();
        let Some(quote_char) = rest.chars().next().filter(|&c| c == '"' || c == '\'') else {
            break;
        };
        let after_open = &rest[quote_char.len_utf8()..];
        let Some(close_idx) = after_open.find(quote_char) else {
            break;
        };
        let raw_value = &after_open[..close_idx];
        attrs.insert(name.to_string(), unescape_xml_entities(raw_value));
        input = &after_open[close_idx + quote_char.len_utf8()..];
    }
    attrs
}

fn unescape_xml_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_string();
    }

    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after_amp = &rest[amp + 1..];
        if let Some(semi) = after_amp.find(';') {
            let entity = &after_amp[..semi];
            match entity {
                "amp" => out.push('&'),
                "lt" => out.push('<'),
                "gt" => out.push('>'),
                "quot" => out.push('"'),
                "apos" => out.push('\''),
                _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                    if let Some(ch) = u32::from_str_radix(&entity[2..], 16)
                        .ok()
                        .and_then(char::from_u32)
                    {
                        out.push(ch);
                    } else {
                        out.push('&');
                        out.push_str(entity);
                        out.push(';');
                    }
                }
                _ if entity.starts_with('#') => {
                    if let Some(ch) = entity[1..].parse::<u32>().ok().and_then(char::from_u32) {
                        out.push(ch);
                    } else {
                        out.push('&');
                        out.push_str(entity);
                        out.push(';');
                    }
                }
                _ => {
                    out.push('&');
                    out.push_str(entity);
                    out.push(';');
                }
            }
            rest = &after_amp[semi + 1..];
        } else {
            out.push('&');
            rest = after_amp;
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<!-- header comment -->
<apns version="8">
  <apn carrier="Skip MMS" mcc="310" mnc="260" apn="mms" type="mms" />
  <apn carrier="AT&amp;T Default" mcc="310" mnc="410" apn="phone" type="default,supl" protocol="IPV4" />
  <apn carrier="Generic MVNO" mcc="310" mnc="260" apn="fast.t-mobile.com" type="default,mms" />
  <apn carrier="Mint Mobile" mcc="310" mnc="260" apn="Wholesale" type="default,supl" mvno_type="gid" mvno_match_data="756d" />
  <apn carrier="SPN Carrier" mcc="204" mnc="04" apn="spn.apn" type="default" mvno_type="spn" mvno_match_data="MySPN" />
  <apn carrier="IMSI Carrier" mcc="204" mnc="04" apn="imsi.apn" type="default" mvno_type="imsi" mvno_match_data="2040412" />
</apns>
"#;

    #[test]
    fn finds_default_apn_and_unescapes_entities() {
        let detector = AutoDetectAPN::without_startup_check();
        let entry = detector
            .find_apn_from_str(SAMPLE_XML, "310410", "", "", "")
            .expect("expected matching APN");
        assert_eq!(entry.apn, "phone");
        assert_eq!(entry.carrier, "AT&T Default");
        assert_eq!(entry.protocol, "IPV4");
    }

    #[test]
    fn defaults_protocol_to_ipv4v6_and_skips_non_default_types() {
        let detector = AutoDetectAPN::without_startup_check();
        let entry = detector
            .find_apn_from_str(SAMPLE_XML, "310260", "", "", "")
            .expect("expected fallback candidate");
        assert_eq!(entry.apn, "fast.t-mobile.com");
        assert_eq!(entry.carrier, "Generic MVNO");
        assert_eq!(entry.protocol, "IPV4V6");
    }

    #[test]
    fn prioritizes_gid_spn_and_imsi_mvno_matches() {
        let detector = AutoDetectAPN::without_startup_check();

        let gid_match = detector
            .find_apn_from_str(SAMPLE_XML, "310260", "756d", "", "")
            .unwrap();
        assert_eq!(gid_match.apn, "Wholesale");

        let spn_match = detector
            .find_apn_from_str(SAMPLE_XML, "20404", "", "MySPN", "")
            .unwrap();
        assert_eq!(spn_match.apn, "spn.apn");

        let imsi_match = detector
            .find_apn_from_str(SAMPLE_XML, "20404", "", "", "204041234567890")
            .unwrap();
        assert_eq!(imsi_match.apn, "imsi.apn");
    }
}
