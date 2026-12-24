// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! KDE Connect D-Bus client (`org.kde.kdeconnect`) with LAN UDP 1716 discovery fallback.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::{SocketAddr, UdpSocket};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use zbus::blocking::{Connection, Proxy};

pub const DBUS_SERVICE: &str = "org.kde.kdeconnect";
pub const DBUS_DAEMON_PATH: &str = "/modules/kdeconnect";
pub const DBUS_DAEMON_IFACE: &str = "org.kde.kdeconnect.daemon";
pub const DBUS_DEVICE_IFACE: &str = "org.kde.kdeconnect.device";
pub const DBUS_BATTERY_IFACE: &str = "org.kde.kdeconnect.device.battery";
pub const DBUS_PING_IFACE: &str = "org.kde.kdeconnect.device.ping";
pub const DBUS_FINDMYPHONE_IFACE: &str = "org.kde.kdeconnect.device.findmyphone";
pub const DBUS_SHARE_IFACE: &str = "org.kde.kdeconnect.device.share";
pub const DBUS_CLIPBOARD_IFACE: &str = "org.kde.kdeconnect.device.clipboard";
pub const DBUS_MPRIS_IFACE: &str = "org.kde.kdeconnect.device.mprisremote";
pub const DBUS_SFTP_IFACE: &str = "org.kde.kdeconnect.device.sftp";

pub const KDECONNECT_UDP_PORT: u16 = 1716;
pub const KDECONNECT_PROTOCOL_VERSION: u32 = 7;

/// Origin of a discovered KDE Connect device entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceSource {
    Daemon,
    LanUdp,
}

/// Complete snapshot of a KDE Connect peer device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    pub device_type: String,
    pub is_reachable: bool,
    pub is_paired: bool,
    pub is_pair_requested: bool,
    pub is_pair_requested_by_peer: bool,
    pub battery_charge: i32,
    pub battery_charging: bool,
    pub mpris_player: String,
    pub mpris_now_playing: String,
    pub mpris_playing: bool,
    pub sftp_mounted: bool,
    pub sftp_mount_point: String,
    pub source: DeviceSource,
    pub lan_address: String,
    pub protocol_version: u32,
}

/// Result of a full refresh pass (daemon status + devices).
#[derive(Clone, Debug)]
pub struct DiscoverySnapshot {
    pub daemon_running: bool,
    pub local_name: String,
    pub status_detail: String,
    pub devices: Vec<DeviceInfo>,
}

/// KDE Connect protocol v7 network packet envelope.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct IdentityPacket {
    pub id: u64,
    #[serde(rename = "type")]
    pub packet_type: String,
    pub body: IdentityBody,
}

/// Body payload of a `kdeconnect.identity` packet.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct IdentityBody {
    pub device_id: String,
    pub device_name: String,
    #[serde(default = "default_device_type")]
    pub device_type: String,
    #[serde(default = "default_protocol_version")]
    pub protocol_version: u32,
    #[serde(default = "default_tcp_port")]
    pub tcp_port: u16,
    #[serde(default)]
    pub incoming_capabilities: Vec<String>,
    #[serde(default)]
    pub outgoing_capabilities: Vec<String>,
}

fn default_device_type() -> String {
    "desktop".to_string()
}

fn default_protocol_version() -> u32 {
    KDECONNECT_PROTOCOL_VERSION
}

fn default_tcp_port() -> u16 {
    KDECONNECT_UDP_PORT
}

/// Sanitizes a KDE Connect device ID for safe use in a D-Bus object path segment.
/// D-Bus path elements only allow `[A-Za-z0-9_]`.
pub fn sanitize_dbus_id(device_id: &str) -> String {
    let cleaned: String = device_id
        .trim()
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '_' {
                ch
            } else {
                '_'
            }
        })
        .collect();
    cleaned
}

/// Returns `/modules/kdeconnect/devices/<id>` or `None` if the device ID is empty.
pub fn device_object_path(device_id: &str) -> Option<String> {
    let safe = sanitize_dbus_id(device_id);
    if safe.is_empty() {
        None
    } else {
        Some(format!("/modules/kdeconnect/devices/{safe}"))
    }
}

/// Returns `/modules/kdeconnect/devices/<id>/<plugin>` or `None` if either segment is empty.
pub fn plugin_object_path(device_id: &str, plugin: &str) -> Option<String> {
    let base = device_object_path(device_id)?;
    let safe_plugin = sanitize_dbus_id(plugin);
    if safe_plugin.is_empty() {
        None
    } else {
        Some(format!("{base}/{safe_plugin}"))
    }
}

/// Normalizes a KDE Connect device type string into a human-readable label.
pub fn format_device_type(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "phone" | "smartphone" => "Phone",
        "tablet" => "Tablet",
        "laptop" => "Laptop",
        "tv" => "TV",
        "desktop" => "Desktop",
        _ => "Device",
    }
}

/// Formats battery state for UI display.
pub fn format_battery_status(charge: i32, is_charging: bool) -> String {
    if !(0..=100).contains(&charge) {
        return "No battery data".to_string();
    }
    if is_charging {
        format!("{charge}% (Charging)")
    } else {
        format!("{charge}%")
    }
}

/// Formats a concise connection and pairing state summary for a device.
pub fn format_connection_state(dev: &DeviceInfo) -> String {
    if dev.source == DeviceSource::LanUdp {
        if dev.lan_address.is_empty() {
            return "LAN Discovered (Daemon stopped)".to_string();
        }
        return format!("LAN Discovered ({})", dev.lan_address);
    }
    match (dev.is_reachable, dev.is_paired, dev.is_pair_requested || dev.is_pair_requested_by_peer) {
        (true, true, _) => "Connected and Paired".to_string(),
        (true, false, true) => "Pairing Requested".to_string(),
        (true, false, false) => "Reachable (Unpaired)".to_string(),
        (false, true, _) => "Offline (Paired)".to_string(),
        (false, false, _) => "Offline".to_string(),
    }
}

/// Normalizes a user-supplied URL or local filesystem path for `/share` `shareUrl()`.
pub fn normalize_share_target(input: &str) -> Result<String, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("Enter a URL or local file path to share.".to_string());
    }
    if trimmed.contains("://") {
        return Ok(trimmed.to_string());
    }
    if trimmed.starts_with('/') {
        return Ok(format!("file://{trimmed}"));
    }
    if let Some(rest) = trimmed.strip_prefix("~/") {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/".to_string());
        return Ok(format!("file://{home}/{rest}"));
    }
    if Path::new(trimmed).exists() {
        if let Ok(abs) = std::fs::canonicalize(trimmed) {
            return Ok(format!("file://{}", abs.display()));
        }
    }
    Ok(format!("https://{trimmed}"))
}

/// Builds a valid KDE Connect v7 `kdeconnect.identity` JSON packet (terminated by newline).
pub fn build_identity_packet(device_id: &str, device_name: &str, device_type: &str) -> String {
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let packet = IdentityPacket {
        id: now_ms,
        packet_type: "kdeconnect.identity".to_string(),
        body: IdentityBody {
            device_id: device_id.to_string(),
            device_name: device_name.to_string(),
            device_type: device_type.to_string(),
            protocol_version: KDECONNECT_PROTOCOL_VERSION,
            tcp_port: KDECONNECT_UDP_PORT,
            incoming_capabilities: vec![
                "kdeconnect.ping".to_string(),
                "kdeconnect.battery".to_string(),
                "kdeconnect.clipboard".to_string(),
                "kdeconnect.share.request".to_string(),
            ],
            outgoing_capabilities: vec![
                "kdeconnect.ping".to_string(),
                "kdeconnect.findmyphone.request".to_string(),
                "kdeconnect.clipboard".to_string(),
                "kdeconnect.share.request".to_string(),
                "kdeconnect.mpris.request".to_string(),
            ],
        },
    };
    let mut json = serde_json::to_string(&packet).unwrap_or_default();
    json.push('\n');
    json
}

/// Parses a raw KDE Connect v7 identity JSON payload received over UDP 1716.
pub fn parse_identity_packet(raw: &str) -> Result<IdentityPacket, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Empty identity packet".to_string());
    }
    let packet: IdentityPacket =
        serde_json::from_str(trimmed).map_err(|e| format!("Invalid identity JSON: {e}"))?;
    if packet.packet_type != "kdeconnect.identity" {
        return Err(format!("Unexpected packet type: {}", packet.packet_type));
    }
    if packet.body.device_id.trim().is_empty() {
        return Err("Identity packet missing deviceId".to_string());
    }
    if packet.body.device_name.trim().is_empty() {
        return Err("Identity packet missing deviceName".to_string());
    }
    Ok(packet)
}

/// Returns the local machine hostname for identity packets and UI display.
pub fn local_hostname() -> String {
    std::fs::read_to_string("/etc/hostname")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var("HOSTNAME").ok().filter(|s| !s.is_empty()))
        .unwrap_or_else(|| "rustma-device".to_string())
}

fn local_ephemeral_id(hostname: &str) -> String {
    format!("rustma_{}", sanitize_dbus_id(hostname))
}

fn get_prop_or_call_string(proxy: &Proxy<'_>, prop: &str, method: &str) -> Option<String> {
    if let Ok(v) = proxy.get_property::<String>(prop) {
        return Some(v);
    }
    proxy.call::<_, _, String>(method, &()).ok()
}

fn get_prop_or_call_bool(proxy: &Proxy<'_>, prop: &str, method: &str) -> Option<bool> {
    if let Ok(v) = proxy.get_property::<bool>(prop) {
        return Some(v);
    }
    proxy.call::<_, _, bool>(method, &()).ok()
}

fn get_prop_or_call_i32(proxy: &Proxy<'_>, prop: &str, method: &str) -> Option<i32> {
    if let Ok(v) = proxy.get_property::<i32>(prop) {
        return Some(v);
    }
    proxy.call::<_, _, i32>(method, &()).ok()
}

fn query_device_dbus(conn: &Connection, device_id: &str) -> Option<DeviceInfo> {
    let path = device_object_path(device_id)?;
    let dev_proxy = Proxy::new(conn, DBUS_SERVICE, path.as_str(), DBUS_DEVICE_IFACE).ok()?;

    let name = get_prop_or_call_string(&dev_proxy, "name", "name")
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| device_id.to_string());
    let device_type =
        get_prop_or_call_string(&dev_proxy, "type", "type").unwrap_or_else(|| "phone".to_string());
    let is_reachable =
        get_prop_or_call_bool(&dev_proxy, "isReachable", "isReachable").unwrap_or(false);
    let is_paired = get_prop_or_call_bool(&dev_proxy, "isPaired", "isPaired")
        .or_else(|| get_prop_or_call_bool(&dev_proxy, "isTrusted", "isTrusted"))
        .unwrap_or(false);
    let is_pair_requested =
        get_prop_or_call_bool(&dev_proxy, "isPairRequested", "isPairRequested")
            .or_else(|| get_prop_or_call_bool(&dev_proxy, "hasPairingRequests", "hasPairingRequests"))
            .unwrap_or(false);
    let is_pair_requested_by_peer = get_prop_or_call_bool(
        &dev_proxy,
        "isPairRequestedByPeer",
        "isPairRequestedByPeer",
    )
    .unwrap_or(false);

    // Battery plugin
    let mut battery_charge = -1;
    let mut battery_charging = false;
    if let Some(bat_path) = plugin_object_path(device_id, "battery") {
        if let Ok(bat_proxy) = Proxy::new(conn, DBUS_SERVICE, bat_path.as_str(), DBUS_BATTERY_IFACE)
        {
            if let Some(c) = get_prop_or_call_i32(&bat_proxy, "charge", "charge") {
                battery_charge = c;
            }
            if let Some(ch) = get_prop_or_call_bool(&bat_proxy, "isCharging", "isCharging") {
                battery_charging = ch;
            }
        }
    }

    // MPRIS remote plugin
    let mut mpris_player = String::new();
    let mut mpris_now_playing = String::new();
    let mut mpris_playing = false;
    if is_reachable && is_paired {
        if let Some(mpris_path) = plugin_object_path(device_id, "mprisremote") {
            if let Ok(mp) = Proxy::new(conn, DBUS_SERVICE, mpris_path.as_str(), DBUS_MPRIS_IFACE) {
                mpris_player = get_prop_or_call_string(&mp, "player", "player").unwrap_or_default();
                mpris_now_playing =
                    get_prop_or_call_string(&mp, "nowPlaying", "nowPlaying").unwrap_or_default();
                mpris_playing =
                    get_prop_or_call_bool(&mp, "isPlaying", "isPlaying").unwrap_or(false);
            }
        }
    }

    // SFTP plugin
    let mut sftp_mounted = false;
    let mut sftp_mount_point = String::new();
    if is_reachable && is_paired {
        if let Some(sftp_path) = plugin_object_path(device_id, "sftp") {
            if let Ok(sp) = Proxy::new(conn, DBUS_SERVICE, sftp_path.as_str(), DBUS_SFTP_IFACE) {
                sftp_mounted =
                    get_prop_or_call_bool(&sp, "isMounted", "isMounted").unwrap_or(false);
                if sftp_mounted {
                    sftp_mount_point =
                        get_prop_or_call_string(&sp, "mountPoint", "mountPoint").unwrap_or_default();
                }
            }
        }
    }

    Some(DeviceInfo {
        id: device_id.to_string(),
        name,
        device_type,
        is_reachable,
        is_paired,
        is_pair_requested,
        is_pair_requested_by_peer,
        battery_charge,
        battery_charging,
        mpris_player,
        mpris_now_playing,
        mpris_playing,
        sftp_mounted,
        sftp_mount_point,
        source: DeviceSource::Daemon,
        lan_address: String::new(),
        protocol_version: KDECONNECT_PROTOCOL_VERSION,
    })
}

/// Broadcasts a KDE Connect v7 UDP identity packet on port 1716 and listens briefly for peers.
pub fn discover_lan_udp(timeout: Duration) -> Vec<DeviceInfo> {
    let host = local_hostname();
    let self_id = local_ephemeral_id(&host);
    let payload = build_identity_packet(&self_id, &host, "desktop");

    // Prefer binding port 1716 when kdeconnectd is stopped; fall back to an ephemeral port.
    let socket = match UdpSocket::bind(("0.0.0.0", KDECONNECT_UDP_PORT))
        .or_else(|_| UdpSocket::bind(("0.0.0.0", 0)))
    {
        Ok(s) => s,
        Err(_) => return Vec::new(),
    };

    let _ = socket.set_broadcast(true);
    let _ = socket.set_read_timeout(Some(Duration::from_millis(80)));

    let broadcast_addr: SocketAddr = ([255, 255, 255, 255], KDECONNECT_UDP_PORT).into();
    let _ = socket.send_to(payload.as_bytes(), broadcast_addr);

    let deadline = Instant::now() + timeout;
    let mut found: HashMap<String, DeviceInfo> = HashMap::new();
    let mut buf = [0u8; 4096];

    while Instant::now() < deadline {
        match socket.recv_from(&mut buf) {
            Ok((n, src)) => {
                if let Ok(text) = std::str::from_utf8(&buf[..n]) {
                    if let Ok(pkt) = parse_identity_packet(text) {
                        if pkt.body.device_id == self_id {
                            continue;
                        }
                        let addr_str = format!("{}:{}", src.ip(), pkt.body.tcp_port);
                        found.insert(
                            pkt.body.device_id.clone(),
                            DeviceInfo {
                                id: pkt.body.device_id,
                                name: pkt.body.device_name,
                                device_type: pkt.body.device_type,
                                is_reachable: true,
                                is_paired: false,
                                is_pair_requested: false,
                                is_pair_requested_by_peer: false,
                                battery_charge: -1,
                                battery_charging: false,
                                mpris_player: String::new(),
                                mpris_now_playing: String::new(),
                                mpris_playing: false,
                                sftp_mounted: false,
                                sftp_mount_point: String::new(),
                                source: DeviceSource::LanUdp,
                                lan_address: addr_str,
                                protocol_version: pkt.body.protocol_version,
                            },
                        );
                    }
                }
            }
            Err(_) => break,
        }
    }

    let mut list: Vec<DeviceInfo> = found.into_values().collect();
    list.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    list
}

/// Polls `org.kde.kdeconnect` over session D-Bus; falls back to LAN UDP 1716 discovery if stopped.
pub fn refresh_devices(trigger_network_probe: bool, udp_fallback_timeout: Duration) -> DiscoverySnapshot {
    let fallback_host = local_hostname();

    if let Ok(conn) = Connection::session() {
        if let Ok(daemon) = Proxy::new(&conn, DBUS_SERVICE, DBUS_DAEMON_PATH, DBUS_DAEMON_IFACE) {
            let ids_res: zbus::Result<Vec<String>> = daemon
                .call("devices", &(false, false))
                .or_else(|_| daemon.call("devices", &()));

            if let Ok(ids) = ids_res {
                if trigger_network_probe {
                    let _ = daemon.call::<_, _, ()>("forceOnNetworkChange", &());
                }
                let local_name = daemon
                    .call::<_, _, String>("announcedName", &())
                    .ok()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| fallback_host.clone());

                let mut devices: Vec<DeviceInfo> = ids
                    .iter()
                    .filter_map(|id| query_device_dbus(&conn, id))
                    .collect();

                devices.sort_by(|a, b| {
                    b.is_reachable
                        .cmp(&a.is_reachable)
                        .then_with(|| b.is_paired.cmp(&a.is_paired))
                        .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                });

                let reachable = devices.iter().filter(|d| d.is_reachable).count();
                let status_detail = format!(
                    "Daemon active ({} devices, {} reachable)",
                    devices.len(),
                    reachable
                );

                return DiscoverySnapshot {
                    daemon_running: true,
                    local_name,
                    status_detail,
                    devices,
                };
            }
        }
    }

    // Fallback: LAN UDP port 1716 discovery
    let lan_devices = if udp_fallback_timeout.is_zero() {
        Vec::new()
    } else {
        discover_lan_udp(udp_fallback_timeout)
    };
    let status_detail = if lan_devices.is_empty() {
        "kdeconnectd not running (UDP 1716 fallback)".to_string()
    } else {
        format!(
            "kdeconnectd not running ({} LAN peers via UDP 1716)",
            lan_devices.len()
        )
    };

    DiscoverySnapshot {
        daemon_running: false,
        local_name: fallback_host,
        status_detail,
        devices: lan_devices,
    }
}

/// Attempts to start the `kdeconnectd` daemon process.
pub fn start_kdeconnect_daemon() -> Result<String, String> {
    let candidates = [
        "kdeconnectd",
        "/usr/lib/kdeconnectd",
        "/usr/libexec/kdeconnectd",
        "/usr/lib/x86_64-linux-gnu/libexec/kdeconnectd",
        "/usr/lib64/libexec/kdeconnectd",
        "/usr/lib/kf6/kdeconnectd",
    ];

    for bin in candidates {
        if bin.starts_with('/') && !Path::new(bin).exists() {
            continue;
        }
        match Command::new(bin)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(_) => return Ok(format!("Started {bin}. Waiting for D-Bus registration...")),
            Err(_) => continue,
        }
    }

    Err("Could not locate kdeconnectd binary on this system. Install the kdeconnect package.".to_string())
}

fn session_conn() -> Result<Connection, String> {
    Connection::session().map_err(|e| format!("Session D-Bus unavailable: {e}"))
}

pub fn request_pairing(device_id: &str) -> Result<String, String> {
    let conn = session_conn()?;
    let path = device_object_path(device_id).ok_or_else(|| "Invalid device ID".to_string())?;
    let proxy = Proxy::new(&conn, DBUS_SERVICE, path.as_str(), DBUS_DEVICE_IFACE)
        .map_err(|e| format!("D-Bus proxy error: {e}"))?;
    proxy
        .call::<_, _, ()>("requestPairing", &())
        .or_else(|_| proxy.call::<_, _, ()>("requestPair", &()))
        .map_err(|e| format!("Pairing request failed: {e}"))?;
    Ok("Pairing request sent to device.".to_string())
}

pub fn accept_pairing(device_id: &str) -> Result<String, String> {
    let conn = session_conn()?;
    let path = device_object_path(device_id).ok_or_else(|| "Invalid device ID".to_string())?;
    let proxy = Proxy::new(&conn, DBUS_SERVICE, path.as_str(), DBUS_DEVICE_IFACE)
        .map_err(|e| format!("D-Bus proxy error: {e}"))?;
    proxy
        .call::<_, _, ()>("acceptPairing", &())
        .map_err(|e| format!("Accept pairing failed: {e}"))?;
    Ok("Accepted incoming pairing request.".to_string())
}

pub fn unpair_device(device_id: &str) -> Result<String, String> {
    let conn = session_conn()?;
    let path = device_object_path(device_id).ok_or_else(|| "Invalid device ID".to_string())?;
    let proxy = Proxy::new(&conn, DBUS_SERVICE, path.as_str(), DBUS_DEVICE_IFACE)
        .map_err(|e| format!("D-Bus proxy error: {e}"))?;
    proxy
        .call::<_, _, ()>("unpair", &())
        .map_err(|e| format!("Unpair failed: {e}"))?;
    Ok("Device unpaired.".to_string())
}

pub fn send_ping(device_id: &str) -> Result<String, String> {
    let conn = session_conn()?;
    let path = plugin_object_path(device_id, "ping").ok_or_else(|| "Invalid device ID".to_string())?;
    let proxy = Proxy::new(&conn, DBUS_SERVICE, path.as_str(), DBUS_PING_IFACE)
        .map_err(|e| format!("Ping plugin unavailable: {e}"))?;
    proxy
        .call::<_, _, ()>("sendPing", &("Ping from Rustma KDE Connect",))
        .or_else(|_| proxy.call::<_, _, ()>("sendPing", &()))
        .map_err(|e| format!("Failed to send ping: {e}"))?;
    Ok("Ping sent.".to_string())
}

pub fn ring_device(device_id: &str) -> Result<String, String> {
    let conn = session_conn()?;
    let path = plugin_object_path(device_id, "findmyphone")
        .ok_or_else(|| "Invalid device ID".to_string())?;
    let proxy = Proxy::new(&conn, DBUS_SERVICE, path.as_str(), DBUS_FINDMYPHONE_IFACE)
        .map_err(|e| format!("Find My Phone plugin unavailable: {e}"))?;
    proxy
        .call::<_, _, ()>("ring", &())
        .map_err(|e| format!("Ring failed: {e}"))?;
    Ok("Ringing remote device.".to_string())
}

pub fn send_clipboard(device_id: &str) -> Result<String, String> {
    let conn = session_conn()?;
    let path =
        plugin_object_path(device_id, "clipboard").ok_or_else(|| "Invalid device ID".to_string())?;
    let proxy = Proxy::new(&conn, DBUS_SERVICE, path.as_str(), DBUS_CLIPBOARD_IFACE)
        .map_err(|e| format!("Clipboard plugin unavailable: {e}"))?;
    proxy
        .call::<_, _, ()>("sendClipboard", &())
        .map_err(|e| format!("Failed to send clipboard: {e}"))?;
    Ok("Clipboard synced to device.".to_string())
}

pub fn share_url(device_id: &str, raw_target: &str) -> Result<String, String> {
    let url = normalize_share_target(raw_target)?;
    let conn = session_conn()?;
    let path =
        plugin_object_path(device_id, "share").ok_or_else(|| "Invalid device ID".to_string())?;
    let proxy = Proxy::new(&conn, DBUS_SERVICE, path.as_str(), DBUS_SHARE_IFACE)
        .map_err(|e| format!("Share plugin unavailable: {e}"))?;
    proxy
        .call::<_, _, ()>("shareUrl", &(url.as_str(),))
        .map_err(|e| format!("Share failed: {e}"))?;
    Ok(format!("Shared {url}"))
}

pub fn send_mpris_action(device_id: &str, action: &str) -> Result<String, String> {
    let valid = matches!(action, "PlayPause" | "Previous" | "Next" | "Stop");
    if !valid {
        return Err(format!("Unsupported MPRIS action: {action}"));
    }
    let conn = session_conn()?;
    let path = plugin_object_path(device_id, "mprisremote")
        .ok_or_else(|| "Invalid device ID".to_string())?;
    let proxy = Proxy::new(&conn, DBUS_SERVICE, path.as_str(), DBUS_MPRIS_IFACE)
        .map_err(|e| format!("MPRIS remote plugin unavailable: {e}"))?;
    proxy
        .call::<_, _, ()>("sendAction", &(action,))
        .map_err(|e| format!("Media control failed: {e}"))?;
    Ok(format!("Sent media command: {action}"))
}

pub fn mount_sftp(device_id: &str) -> Result<String, String> {
    let conn = session_conn()?;
    let path =
        plugin_object_path(device_id, "sftp").ok_or_else(|| "Invalid device ID".to_string())?;
    let proxy = Proxy::new(&conn, DBUS_SERVICE, path.as_str(), DBUS_SFTP_IFACE)
        .map_err(|e| format!("SFTP plugin unavailable: {e}"))?;
    let _ = proxy
        .call::<_, _, bool>("mountAndWait", &())
        .map(|_| ())
        .or_else(|_| proxy.call::<_, _, ()>("mount", &()))
        .map_err(|e| format!("SFTP mount failed: {e}"))?;
    let mount_point = get_prop_or_call_string(&proxy, "mountPoint", "mountPoint").unwrap_or_default();
    if mount_point.is_empty() {
        Ok("Requested SFTP mount on device.".to_string())
    } else {
        Ok(format!("Mounted remote storage at {mount_point}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_identity_packet_roundtrip_and_parse() {
        let json = build_identity_packet("dev_abc123", "Pixel 8", "phone");
        assert!(json.ends_with('\n'));
        let parsed = parse_identity_packet(&json).expect("valid v7 identity packet");
        assert_eq!(parsed.packet_type, "kdeconnect.identity");
        assert_eq!(parsed.body.device_id, "dev_abc123");
        assert_eq!(parsed.body.device_name, "Pixel 8");
        assert_eq!(parsed.body.device_type, "phone");
        assert_eq!(parsed.body.protocol_version, 7);
        assert_eq!(parsed.body.tcp_port, 1716);
        assert!(!parsed.body.incoming_capabilities.is_empty());
    }

    #[test]
    fn test_parse_identity_packet_rejects_invalid_inputs() {
        assert!(parse_identity_packet("").is_err());
        assert!(parse_identity_packet("{not json").is_err());
        assert!(parse_identity_packet(
            r#"{"id":1,"type":"kdeconnect.ping","body":{"deviceId":"a","deviceName":"b"}}"#
        )
        .is_err());
        assert!(parse_identity_packet(
            r#"{"id":1,"type":"kdeconnect.identity","body":{"deviceId":"","deviceName":"Phone"}}"#
        )
        .is_err());
        assert!(parse_identity_packet(
            r#"{"id":1,"type":"kdeconnect.identity","body":{"deviceId":"abc","deviceName":"   "}}"#
        )
        .is_err());
    }

    #[test]
    fn test_dbus_object_path_helpers() {
        assert_eq!(
            device_object_path("a1b2c3d4"),
            Some("/modules/kdeconnect/devices/a1b2c3d4".to_string())
        );
        assert_eq!(
            device_object_path("dev-12:34.56"),
            Some("/modules/kdeconnect/devices/dev_12_34_56".to_string())
        );
        assert_eq!(device_object_path("   "), None);

        assert_eq!(
            plugin_object_path("a1b2c3d4", "battery"),
            Some("/modules/kdeconnect/devices/a1b2c3d4/battery".to_string())
        );
        assert_eq!(
            plugin_object_path("a1b2c3d4", "findmyphone"),
            Some("/modules/kdeconnect/devices/a1b2c3d4/findmyphone".to_string())
        );
        assert_eq!(plugin_object_path("a1b2c3d4", ""), None);
    }

    #[test]
    fn test_device_state_formatting() {
        assert_eq!(format_device_type("phone"), "Phone");
        assert_eq!(format_device_type("LAPTOP"), "Laptop");
        assert_eq!(format_device_type("tablet"), "Tablet");
        assert_eq!(format_device_type("unknown"), "Device");

        assert_eq!(format_battery_status(85, false), "85%");
        assert_eq!(format_battery_status(42, true), "42% (Charging)");
        assert_eq!(format_battery_status(-1, false), "No battery data");

        let mut dev = DeviceInfo {
            id: "d1".into(),
            name: "Phone".into(),
            device_type: "phone".into(),
            is_reachable: true,
            is_paired: true,
            is_pair_requested: false,
            is_pair_requested_by_peer: false,
            battery_charge: 75,
            battery_charging: false,
            mpris_player: String::new(),
            mpris_now_playing: String::new(),
            mpris_playing: false,
            sftp_mounted: false,
            sftp_mount_point: String::new(),
            source: DeviceSource::Daemon,
            lan_address: String::new(),
            protocol_version: 7,
        };
        assert_eq!(format_connection_state(&dev), "Connected and Paired");

        dev.is_paired = false;
        assert_eq!(format_connection_state(&dev), "Reachable (Unpaired)");

        dev.is_pair_requested = true;
        assert_eq!(format_connection_state(&dev), "Pairing Requested");

        dev.source = DeviceSource::LanUdp;
        dev.lan_address = "192.168.1.42:1716".into();
        assert_eq!(
            format_connection_state(&dev),
            "LAN Discovered (192.168.1.42:1716)"
        );
    }

    #[test]
    fn test_normalize_share_target() {
        assert_eq!(
            normalize_share_target("https://kde.org").unwrap(),
            "https://kde.org"
        );
        assert_eq!(
            normalize_share_target("/tmp/photo.jpg").unwrap(),
            "file:///tmp/photo.jpg"
        );
        assert_eq!(
            normalize_share_target("kde.org/plasma").unwrap(),
            "https://kde.org/plasma"
        );
        assert!(normalize_share_target("   ").is_err());
    }
}
