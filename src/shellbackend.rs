// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

// SPDX-License-Identifier: GPL-2.0-or-later
//! Backend for the Plasma Mobile style shell overlay: status bar indicators,
//! quick settings, brightness and a org.freedesktop.Notifications server.
//!
//! Everything that can block (nmcli, bluetoothctl, D-Bus, ...) runs on worker
//! threads; the UI thread only drains channels, so the shell never stalls.

use std::collections::HashMap;
use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::OnceLock;

static KEYBOARD_PANEL_VISIBLE: AtomicBool = AtomicBool::new(false);

pub fn keyboard_panel_visible() -> bool {
    KEYBOARD_PANEL_VISIBLE.load(Ordering::Relaxed)
}

pub fn set_keyboard_panel_visible(visible: bool) {
    KEYBOARD_PANEL_VISIBLE.store(visible, Ordering::Relaxed);
}
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use plasma_mobile::appconfig::AssetArea;
use plasma_mobile::initialstart_system as system;

const MOBILE_RC: &str = "plasmamobilerc";

// ---------------------------------------------------------------------------
// Data shared with the UI thread
// ---------------------------------------------------------------------------

#[derive(Clone, Default)]
pub struct TileState {
    pub id: &'static str,
    pub title: &'static str,
    pub status: String,
    pub on: bool,
    pub closes: bool,
    pub icons: Vec<&'static str>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioDevice {
    pub id: u32,
    pub name: String,
    pub default: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MediaInfo {
    pub active: bool,
    pub playing: bool,
    pub bus_name: String,
    pub player_name: String,
    pub title: String,
    pub artist: String,
    pub art_url: String,
}

#[derive(Clone, Default)]
pub struct Snapshot {
    pub tiles: Vec<TileState>,
    pub battery: Option<(u8, bool)>,
    pub wifi_on: bool,
    pub wifi_signal: u8,
    pub bt_on: bool,
    pub has_modem: bool,
    pub modem_signal: u8,
    pub wifi_connected: bool,
    pub volume: Option<(u8, bool)>,
    pub mic_volume: Option<(u8, bool)>,
    pub output_devices: Vec<AudioDevice>,
    pub input_devices: Vec<AudioDevice>,
    pub brightness: Option<f32>,
    pub dark: bool,
    pub autohide: bool,
    pub media: MediaInfo,
}

pub enum NotifEvent {
    Show {
        id: u32,
        app: String,
        icon: String,
        desktop_entry: String,
        summary: String,
        body: String,
        transient: bool,
    },
    Close(u32),
}

struct ErrorNotifBus {
    tx: Option<Sender<NotifEvent>>,
    pending: Vec<NotifEvent>,
}

static ERROR_NOTIF_BUS: OnceLock<Mutex<ErrorNotifBus>> = OnceLock::new();
static INTERNAL_NOTIF_ID: AtomicU32 = AtomicU32::new(0x7000_0000);

fn error_notif_bus() -> &'static Mutex<ErrorNotifBus> {
    ERROR_NOTIF_BUS.get_or_init(|| {
        Mutex::new(ErrorNotifBus {
            tx: None,
            pending: Vec::new(),
        })
    })
}

fn install_error_notif_sender(tx: Sender<NotifEvent>) {
    if let Ok(mut bus) = error_notif_bus().lock() {
        for event in bus.pending.drain(..) {
            let _ = tx.send(event);
        }
        bus.tx = Some(tx);
    }
}

fn crashes_log_path() -> PathBuf {
    let base = env::var_os("XDG_STATE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    base.join("rustma").join("crashes.log")
}

fn format_local_timestamp() -> String {
    let secs = unix_time() as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let ok = unsafe { !libc::localtime_r(&secs, &mut tm).is_null() };
    if ok {
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
            tm.tm_year + 1900,
            tm.tm_mon + 1,
            tm.tm_mday,
            tm.tm_hour,
            tm.tm_min,
            tm.tm_sec,
        )
    } else {
        format!("{secs}")
    }
}

fn append_crash_log_at(path: &Path, app_name: &str, summary: &str, detail: &str) {
    const MAX_LOG_BYTES: u64 = 128 * 1024;
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let needs_truncate = fs::metadata(path)
        .map(|m| m.len() > MAX_LOG_BYTES)
        .unwrap_or(false);
    let open_res = if needs_truncate {
        OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(path)
    } else {
        OpenOptions::new().create(true).append(true).open(path)
    };
    if let Ok(mut file) = open_res {
        let ts = format_local_timestamp();
        let clean = |s: &str| s.replace(['\r', '\n'], " ").trim().to_owned();
        let app_c = clean(app_name);
        let sum_c = clean(summary);
        let det_c = clean(detail);
        let _ = if det_c.is_empty() {
            writeln!(file, "[{ts}] [{app_c}] {sum_c}")
        } else {
            writeln!(file, "[{ts}] [{app_c}] {sum_c}: {det_c}")
        };
    }
}

/// Reports an application launch failure or crash: appends a timestamped line
/// to `~/.local/state/rustma/crashes.log` and enqueues an immediate native
/// shell notification with icon `dialog-error`.
pub fn report_app_error(app_name: &str, summary: &str, detail: &str) {
    let app = if app_name.trim().is_empty() {
        "Rustma"
    } else {
        app_name.trim()
    };
    let summary_text = if summary.trim().is_empty() {
        "Application error"
    } else {
        summary.trim()
    };
    let detail_text = detail.trim();

    append_crash_log_at(&crashes_log_path(), app, summary_text, detail_text);

    let id = INTERNAL_NOTIF_ID.fetch_add(1, Ordering::Relaxed);
    let event = NotifEvent::Show {
        id,
        app: app.to_owned(),
        icon: "dialog-error".to_owned(),
        desktop_entry: String::new(),
        summary: summary_text.to_owned(),
        body: detail_text.to_owned(),
        transient: false,
    };

    if let Ok(mut bus) = error_notif_bus().lock() {
        if let Some(ref tx) = bus.tx {
            if let Err(mpsc::SendError(ev)) = tx.send(event) {
                bus.pending.push(ev);
            }
        } else {
            bus.pending.push(event);
        }
    }
}

struct Shared {
    dnd: AtomicBool,
    caffeine: Mutex<Option<Child>>,
    recorder: Mutex<Option<Child>>,
    last: Mutex<Snapshot>,
    wake: Mutex<Sender<()>>,
    brightness: Mutex<Sender<f32>>,
    volume: Mutex<Sender<f32>>,
    mic_volume: Mutex<Sender<f32>>,
    has_accel: AtomicBool,
}

pub struct Backend {
    shared: Arc<Shared>,
    pub snapshots: Receiver<Snapshot>,
    pub events: Receiver<NotifEvent>,
}

impl Backend {
    pub fn start() -> Self {
        let (snap_tx, snap_rx) = mpsc::channel();
        let (wake_tx, wake_rx) = mpsc::channel();
        let (bright_tx, bright_rx) = mpsc::channel::<f32>();
        let (vol_tx, vol_rx) = mpsc::channel::<f32>();
        let (mic_vol_tx, mic_vol_rx) = mpsc::channel::<f32>();
        let (event_tx, event_rx) = mpsc::channel();
        install_error_notif_sender(event_tx.clone());

        let shared = Arc::new(Shared {
            dnd: AtomicBool::new(flag("doNotDisturb", false)),
            has_accel: AtomicBool::new(false),
            caffeine: Mutex::new(None),
            recorder: Mutex::new(None),
            last: Mutex::new(Snapshot::default()),
            wake: Mutex::new(wake_tx),
            brightness: Mutex::new(bright_tx),
            volume: Mutex::new(vol_tx),
            mic_volume: Mutex::new(mic_vol_tx),
        });

        {
            let shared = shared.clone();
            thread::spawn(move || {
                let mut mpris_conn: Option<zbus::blocking::Connection> = None;
                loop {
                    let snapshot = probe(&shared, &mut mpris_conn);
                    if let Ok(mut last) = shared.last.lock() {
                        *last = snapshot.clone();
                    }
                    if snap_tx.send(snapshot).is_err() {
                        break;
                    }
                    let _ = wake_rx.recv_timeout(Duration::from_secs(3));
                    while wake_rx.try_recv().is_ok() {}
                }
            });
        }

        // Brightness writes run off the UI thread (logind D-Bus / brightnessctl / sysfs);
        // coalesce rapid slider drags to the latest value.
        {
            let shared = shared.clone();
            thread::spawn(move || {
                while let Ok(mut value) = bright_rx.recv() {
                    while let Ok(newer) = bright_rx.try_recv() {
                        value = newer;
                    }
                    system::set_brightness_percent((value * 100.0).clamp(1.0, 100.0));
                    if let Ok(sender) = shared.wake.lock() {
                        let _ = sender.send(());
                    }
                }
            });
        }

        // Volume writes: coalesce to the latest slider value.
        {
            let shared = shared.clone();
            thread::spawn(move || {
                while let Ok(mut value) = vol_rx.recv() {
                    while let Ok(newer) = vol_rx.try_recv() {
                        value = newer;
                    }
                    let level = format!("{:.2}", value.clamp(0.0, 1.0));
                    let _ = run("wpctl", &["set-volume", "@DEFAULT_AUDIO_SINK@", &level]);
                    if let Ok(sender) = shared.wake.lock() {
                        let _ = sender.send(());
                    }
                }
            });
        }

        // Microphone volume writes: coalesce to the latest slider value.
        {
            let shared = shared.clone();
            thread::spawn(move || {
                while let Ok(mut value) = mic_vol_rx.recv() {
                    while let Ok(newer) = mic_vol_rx.try_recv() {
                        value = newer;
                    }
                    let level = format!("{:.2}", value.clamp(0.0, 1.0));
                    let _ = run("wpctl", &["set-volume", "@DEFAULT_AUDIO_SOURCE@", &level]);
                    if let Ok(sender) = shared.wake.lock() {
                        let _ = sender.send(());
                    }
                }
            });
        }

        thread::spawn(move || run_notification_server(event_tx));
        {
            let shared = shared.clone();
            thread::spawn(move || rotation_worker(shared));
        }

        Backend {
            shared,
            snapshots: snap_rx,
            events: event_rx,
        }
    }

    pub fn dnd(&self) -> bool {
        self.shared.dnd.load(Ordering::Relaxed)
    }

    pub fn set_dnd(&self, enabled: bool) {
        self.shared.dnd.store(enabled, Ordering::Relaxed);
        let shared = self.shared.clone();
        thread::spawn(move || {
            set_flag("doNotDisturb", enabled);
            if let Ok(sender) = shared.wake.lock() {
                let _ = sender.send(());
            }
        });
    }

    pub fn set_brightness(&self, value: f32) {
        if let Ok(sender) = self.shared.brightness.lock() {
            let _ = sender.send(value);
        }
    }

    pub fn set_volume(&self, value: f32) {
        if let Ok(sender) = self.shared.volume.lock() {
            let _ = sender.send(value);
        }
    }

    pub fn toggle_mute(&self) {
        let shared = self.shared.clone();
        thread::spawn(move || {
            let _ = run("wpctl", &["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"]);
            if let Ok(sender) = shared.wake.lock() {
                let _ = sender.send(());
            }
        });
    }

    pub fn set_default_audio_device(&self, id: u32) {
        let shared = self.shared.clone();
        let is_input = shared
            .last
            .lock()
            .map(|snap| snap.input_devices.iter().any(|d| d.id == id))
            .unwrap_or(false);
        thread::spawn(move || {
            let id_str = id.to_string();
            if run("wpctl", &["set-default", &id_str]).is_none() {
                let cmd = if is_input { "set-default-source" } else { "set-default-sink" };
                let _ = run("pactl", &[cmd, &id_str]);
            }
            thread::sleep(Duration::from_millis(80));
            if let Ok(sender) = shared.wake.lock() {
                let _ = sender.send(());
            }
        });
    }

    pub fn set_mic_volume(&self, value: f32) {
        if let Ok(sender) = self.shared.mic_volume.lock() {
            let _ = sender.send(value);
        }
    }

    pub fn toggle_mic_mute(&self) {
        let shared = self.shared.clone();
        thread::spawn(move || {
            let _ = run("wpctl", &["set-mute", "@DEFAULT_AUDIO_SOURCE@", "toggle"]);
            if let Ok(sender) = shared.wake.lock() {
                let _ = sender.send(());
            }
        });
    }

    pub fn refresh(&self, delay_ms: u64) {
        let shared = self.shared.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(delay_ms));
            if let Ok(sender) = shared.wake.lock() {
                let _ = sender.send(());
            }
        });
    }

    /// Tap on a tile. Runs on a worker thread.
    pub fn activate(&self, id: &str) {
        let id = id.to_owned();
        let shared = self.shared.clone();
        let snapshot = shared.last.lock().map(|s| s.clone()).unwrap_or_default();
        let is_on = snapshot
            .tiles
            .iter()
            .find(|tile| tile.id == id)
            .map(|tile| tile.on)
            .unwrap_or(false);
        thread::spawn(move || {
            toggle(&shared, &id, is_on, &snapshot);
            thread::sleep(Duration::from_millis(700));
            if let Ok(sender) = shared.wake.lock() {
                let _ = sender.send(());
            }
        });
    }

    /// Long press on a tile: open the matching settings page (off the UI thread).
    pub fn open_settings_for(&self, id: &str) {
        let module = match id {
            "wifi" | "airplane" | "mobiledata" | "hotspot" => "kcm_mobile_wifi",
            "bluetooth" => "kcm_bluetooth",
            "audio" => "kcm_pulseaudio",
            "battery" | "caffeine" => "kcm_mobile_power",
            "dark" => "kcm_mobile_theme",
            "nightcolor" => "kcm_nightlight",
            "dnd" => "kcm_notifications",
            _ => "",
        };
        thread::spawn(move || open_settings(module));
    }

    pub fn power(&self, action: &str) {
        let action = action.to_owned();
        thread::spawn(move || {
            let _ = Command::new("systemctl").arg(action).status();
        });
    }

    /// Invokes an MPRIS2 playback control method (`"PlayPause"`, `"Next"`, or `"Previous"`)
    /// asynchronously on a background thread so the UI thread never blocks.
    pub fn media_command(&self, bus_name: &str, method: &str) {
        let method: &'static str = match method {
            "PlayPause" => "PlayPause",
            "Next" => "Next",
            "Previous" => "Previous",
            _ => return,
        };
        let target = if !bus_name.is_empty() {
            bus_name.to_owned()
        } else {
            self.shared
                .last
                .lock()
                .map(|s| s.media.bus_name.clone())
                .unwrap_or_default()
        };
        if target.is_empty() {
            return;
        }
        let shared = self.shared.clone();
        thread::spawn(move || {
            if let Ok(conn) = zbus::blocking::Connection::session() {
                let _ = conn.call_method(
                    Some(target.as_str()),
                    "/org/mpris/MediaPlayer2",
                    Some("org.mpris.MediaPlayer2.Player"),
                    method,
                    &(),
                );
            }
            thread::sleep(Duration::from_millis(120));
            if let Ok(sender) = shared.wake.lock() {
                let _ = sender.send(());
            }
        });
    }
}

// ---------------------------------------------------------------------------
// Auto-rotate: follows the accelerometer (iio-sensor-proxy) while the
// "autoRotateEnabled" flag is set and rotates the output with kscreen-doctor.
// ---------------------------------------------------------------------------

fn kscreen_outputs() -> Vec<String> {
    let Some(text) = run("kscreen-doctor", &["-o"]) else {
        return Vec::new();
    };
    // Strip ANSI colour codes, then collect only `enabled` outputs.
    let mut clean = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            for n in chars.by_ref() {
                if n == 'm' {
                    break;
                }
            }
        } else {
            clean.push(c);
        }
    }
    let mut out = Vec::new();
    let mut current: Option<String> = None;
    let mut enabled = false;
    for line in clean.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("Output:") {
            if enabled {
                if let Some(name) = current.take() {
                    out.push(name);
                }
            }
            current = trimmed.split_whitespace().nth(2).map(str::to_owned);
            enabled = false;
        } else if trimmed.eq_ignore_ascii_case("enabled") {
            enabled = true;
        } else if trimmed.eq_ignore_ascii_case("disabled") {
            enabled = false;
        }
    }
    if enabled {
        if let Some(name) = current {
            out.push(name);
        }
    }
    out
}

fn apply_rotation(orientation: &str) {
    let rotation = match orientation {
        "normal" => "none",
        "bottom-up" => "inverted",
        "left-up" => "right",
        "right-up" => "left",
        _ => return,
    };
    for output in kscreen_outputs() {
        let setting = format!("output.{output}.rotation.{rotation}");
        let _ = run("kscreen-doctor", &[setting.as_str()]);
    }
}

fn rotation_worker(shared: Arc<Shared>) {
    let accel = run(
        "busctl",
        &["--system", "get-property", "net.hadess.SensorProxy", "/net/hadess/SensorProxy", "net.hadess.SensorProxy", "HasAccelerometer"],
    )
    .map(|s| s.contains("true"))
    .unwrap_or(false);
    shared.has_accel.store(accel, Ordering::Relaxed);
    if !accel || !which("monitor-sensor") {
        return;
    }
    let mut child: Option<Child> = None;
    loop {
        let wanted = flag("autoRotateEnabled", true);
        if wanted && child.is_none() {
            if let Ok(mut c) = Command::new("monitor-sensor")
                .arg("--accel")
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
            {
                if let Some(out) = c.stdout.take() {
                    thread::spawn(move || {
                        use std::io::{BufRead, BufReader};
                        for line in BufReader::new(out).lines().map_while(Result::ok) {
                            if let Some(pos) = line.find("orientation") {
                                let rest = &line[pos..];
                                if let Some(value) = rest.split(|c: char| c == ':' || c == ' ').filter(|p| !p.is_empty()).nth(1) {
                                    apply_rotation(value.trim_matches(|c: char| c == ')' || c == '('));
                                }
                            }
                        }
                    });
                }
                child = Some(c);
            }
        } else if !wanted {
            if let Some(mut c) = child.take() {
                let _ = c.kill();
                let _ = c.wait();
            }
        }
        thread::sleep(Duration::from_secs(1));
    }
}

// ---------------------------------------------------------------------------
// Probing
// ---------------------------------------------------------------------------

fn run(program: &str, args: &[&str]) -> Option<String> {
    // Parsed output ("enabled", "yes", "Powered: yes", ...) is English-only:
    // force the C locale, otherwise a localized session (ru_RU, uk_UA, ...)
    // makes every state probe wrong and the toggles flip the wrong way.
    let output = Command::new(program)
        .args(args)
        .env("LC_ALL", "C")
        .env("LANG", "C")
        .env("LANGUAGE", "C")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn spawn_detached(program: &str, args: &[&str]) -> bool {
    Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|mut child| {
            // reap in the background so we do not leave zombies
            thread::spawn(move || {
                let _ = child.wait();
            });
        })
        .is_ok()
}

fn config_file() -> PathBuf {
    env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("."))
        .join(MOBILE_RC)
}

pub fn flag(key: &str, default: bool) -> bool {
    system::read_ini_bool(&config_file(), "General", key, default)
}

fn set_flag(key: &str, value: bool) {
    system::set_ini_value(
        &config_file(),
        "General",
        key,
        if value { "true" } else { "false" },
    );
}

fn split_nmcli(line: &str) -> Vec<String> {
    let mut fields = vec![String::new()];
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                if let Some(next) = chars.next() {
                    fields.last_mut().unwrap().push(next);
                }
            }
            ':' => fields.push(String::new()),
            other => fields.last_mut().unwrap().push(other),
        }
    }
    fields
}

fn battery() -> Option<(u8, bool)> {
    for entry in fs::read_dir("/sys/class/power_supply").ok()?.flatten() {
        let path = entry.path();
        let kind = fs::read_to_string(path.join("type")).unwrap_or_default();
        if kind.trim() != "Battery" {
            continue;
        }
        let capacity: u8 = fs::read_to_string(path.join("capacity"))
            .ok()?
            .trim()
            .parse()
            .ok()?;
        let status = fs::read_to_string(path.join("status")).unwrap_or_default();
        let charging = matches!(status.trim(), "Charging" | "Full");
        return Some((capacity.min(100), charging));
    }
    None
}

fn probe(shared: &Shared, mpris_conn: &mut Option<zbus::blocking::Connection>) -> Snapshot {
    let wifi_on = run("nmcli", &["radio", "wifi"])
        .map(|s| s.trim() == "enabled")
        .unwrap_or(false);

    let mut ssid = String::new();
    let mut signal = 0u8;
    let mut wifi_connected = false;
    if wifi_on {
        if let Some(list) = run(
            "nmcli",
            &["-t", "-f", "ACTIVE,SSID,SIGNAL", "dev", "wifi", "list", "--rescan", "no"],
        ) {
            for line in list.lines() {
                let fields = split_nmcli(line);
                if fields.len() >= 3 && fields[0] == "yes" {
                    wifi_connected = true;
                    ssid = fields[1].clone();
                    signal = fields[2].parse().unwrap_or(0);
                    break;
                }
            }
        }
    }

    let hotspot_name = run("nmcli", &["-t", "-f", "NAME,TYPE", "con", "show", "--active"])
        .and_then(|s| {
            s.lines()
                .map(split_nmcli)
                .find(|f| f.first().map(|n| n.starts_with("Hotspot")).unwrap_or(false))
                .and_then(|f| f.into_iter().next())
        });
    let hotspot = hotspot_name.is_some();

    let airplane = run("rfkill", &["-n", "-o", "SOFT"])
        .map(|s| {
            let lines: Vec<&str> = s.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
            !lines.is_empty() && lines.iter().all(|l| *l == "blocked")
        })
        .unwrap_or(false);

    let bt_on = run("bluetoothctl", &["show"])
        .map(|s| s.contains("Powered: yes"))
        .unwrap_or(false);

    let volume = run("wpctl", &["get-volume", "@DEFAULT_AUDIO_SINK@"])
        .and_then(|s| parse_wpctl_volume(&s));
    let mic_volume = run("wpctl", &["get-volume", "@DEFAULT_AUDIO_SOURCE@"])
        .and_then(|s| parse_wpctl_volume(&s));
    let (output_devices, input_devices) = probe_audio_devices();

    let battery = battery();
    let modem = system::cellular_info();
    let brightness = system::brightness().map(|(c, m)| (c / m).clamp(0.0, 1.0));
    let dark = !plasma_mobile::theme::active_theme().is_light;

    let keyboard = keyboard_panel_visible()
        || run(
            "busctl",
            &["--user", "get-property", "org.kde.KWin", "/VirtualKeyboard", "org.kde.kwin.VirtualKeyboard", "active"],
        )
        .map(|s| s.contains("true"))
        .unwrap_or(false);

    let nightcolor = system::read_ini_bool(
        &config_dir().join("kwinrc"),
        "NightColor",
        "Active",
        false,
    );

    let waydroid = if which("waydroid") {
        if Path::new("/var/lib/waydroid/waydroid.cfg").exists() {
            let running = run("waydroid", &["status"])
                .map(|s| s.contains("RUNNING"))
                .unwrap_or(false);
            Some(running)
        } else {
            None
        }
    } else {
        None
    };

    let recording = shared.recorder.lock().map(|r| r.is_some()).unwrap_or(false);
    let caffeine = shared.caffeine.lock().map(|r| r.is_some()).unwrap_or(false);
    let dnd = shared.dnd.load(Ordering::Relaxed);

    let on_off = |value: bool| if value { "On" } else { "Off" }.to_owned();
    let (volume_text, volume_icon) = match volume {
        Some((v, m)) => {
            let icon = if m || v == 0 {
                "audio-volume-muted"
            } else if v < 34 {
                "audio-volume-low"
            } else if v < 67 {
                "audio-volume-medium"
            } else {
                "audio-volume-high"
            };
            (format!("{v}%"), icon)
        }
        None => ("No audio devices".to_owned(), "audio-volume-muted"),
    };
    let battery_text = battery
        .map(|(p, _)| format!("{p}%"))
        .unwrap_or_else(|| "No battery".to_owned());
    let battery_charging = battery.map(|(_, c)| c).unwrap_or(false);

    let t = |id, title, status: String, on, closes, icons: Vec<&'static str>| TileState {
        id,
        title,
        status,
        on,
        closes,
        icons,
    };

    let _ = shared.has_accel.load(Ordering::Relaxed);
    let auto_rotate = flag("autoRotateEnabled", true);
    let autohide_enabled = flag("autoHidePanelsEnabled", false);
    let docked_enabled = flag("convergenceModeEnabled", false);

    // Order, titles, icons, and statuses match Plasma Mobile's quicksettings tiles.
    let tiles = vec![
        t("bluetooth", "Bluetooth", on_off(bt_on), bt_on, false,
            if bt_on { vec!["network-bluetooth-activated", "network-bluetooth"] } else { vec!["network-bluetooth"] }),
        t("rotate", "Auto-rotate", on_off(auto_rotate), auto_rotate, false,
            vec!["rotation-allowed", "object-rotate-right", "screen-rotation"]),
        t("settings", "Settings", "Tap to open".into(), false, true,
            vec!["configure", "preferences-system", "systemsettings"]),
        t("airplane", "Airplane Mode", on_off(airplane), airplane, false,
            if airplane { vec!["network-flightmode-on"] } else { vec!["network-flightmode-off", "network-flightmode-on"] }),
        t("audio", "Sound", volume_text, false, true,
            vec![volume_icon, "audio-volume-high"]),
        t("battery", "Battery", battery_text, false, false,
            if battery_charging { vec!["battery-full-charging", "battery-full"] } else { vec!["battery-full"] }),
        t("record", if recording { "Recording…" } else { "Record Screen" },
            if recording { "Screen is being captured…".into() } else { "Tap to start recording".into() },
            recording, true, vec!["camera-video-symbolic", "camera-video", "media-record"]),
        t("nightcolor", "Night Color", on_off(nightcolor), nightcolor, false,
            vec!["redshift-status-on", "night-light", "weather-clear-night"]),
        t("screenshot", "Screenshot", "Tap to screenshot".into(), false, true,
            vec!["view-fullscreen-symbolic", "accessories-screenshot", "spectacle"]),
        t("power", "Shut Down", "Open power menu".into(), false, true,
            vec!["system-shutdown-symbolic", "system-shutdown"]),
        t("dnd", "Do Not Disturb", on_off(dnd), dnd, false,
            if dnd { vec!["notifications-disabled"] } else { vec!["notifications", "notifications-disabled"] }),
        t("caffeine", "Caffeine",
            if caffeine { "Tap to disable sleep suspension".into() } else { "Tap to suspend sleep".into() },
            caffeine, false, vec!["system-suspend-hibernate", "system-suspend-inhibited", "preferences-system-power"]),
        t("keyboard", "Virtual Keyboard", on_off(keyboard), keyboard, false,
            vec!["input-keyboard-virtual", "input-keyboard"]),
        t("hotspot", "Hotspot",
            hotspot_name.unwrap_or_else(|| "Off".into()),
            hotspot, false, vec!["network-wireless-hotspot", "network-wireless"]),
        t("waydroid", "Waydroid",
            match waydroid { Some(true) => "Running".into(), Some(false) => "Stopped".into(), None => "Not initialized".into() },
            waydroid == Some(true), false, vec!["folder-android-symbolic", "folder-android", "smartphone"]),
        t("autohide", "Auto Hide Panels", on_off(autohide_enabled), autohide_enabled, false,
            vec!["view-fullscreen", "window-minimize"]),
        t("dark", "Dark Mode", on_off(dark), dark, false,
            vec!["lighttable", "contrast", "preferences-desktop-theme"]),
        t("docked", "Docked Mode", on_off(docked_enabled), docked_enabled, false,
            vec!["computer", "preferences-desktop-display-randr", "video-display"]),
        t("wifi", "Wi-Fi",
            if !wifi_on { "Off".into() } else if ssid.is_empty() { "Not connected".into() } else { ssid },
            wifi_on, false,
            if wifi_on { vec![wifi_icon_name(wifi_connected, signal), "network-wireless"] } else { vec!["network-wireless-disconnected", "network-wireless"] }),
        t("mobiledata", "Mobile Data",
            match &modem { None => "No SIM inserted".into(), Some(info) => if info.enabled { if info.carrier.is_empty() { "On".into() } else { info.carrier.clone() } } else { "Off".into() } },
            modem.as_ref().map(|m| m.enabled).unwrap_or(false), false,
            vec!["network-modem", mobile_icon_name(modem.as_ref().map(|m| m.signal).unwrap_or(0)), "network-mobile"]),
    ];

    let media = probe_mpris2(mpris_conn);

    Snapshot {
        autohide: autohide_enabled,
        tiles,
        battery,
        wifi_on,
        wifi_signal: signal,
        bt_on,
        has_modem: modem.is_some(),
        modem_signal: modem.as_ref().map(|m| m.signal).unwrap_or(0),
        wifi_connected,
        volume,
        mic_volume,
        output_devices,
        input_devices,
        brightness,
        dark,
        media,
    }
}

// ---------------------------------------------------------------------------
// MPRIS2 Media Player probing
// ---------------------------------------------------------------------------

fn pretty_mpris_player_name(bus_name: &str) -> String {
    let suffix = bus_name
        .strip_prefix("org.mpris.MediaPlayer2.")
        .unwrap_or(bus_name);
    let base = suffix.split('.').next().unwrap_or(suffix);
    let mut chars = base.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

fn value_as_string(val: &zbus::zvariant::Value<'_>) -> Option<String> {
    match val {
        zbus::zvariant::Value::Str(s) => Some(s.as_str().trim().to_owned()),
        zbus::zvariant::Value::Value(inner) => value_as_string(inner),
        _ => None,
    }
}

fn value_as_artist(val: &zbus::zvariant::Value<'_>) -> Option<String> {
    match val {
        zbus::zvariant::Value::Str(s) => {
            let t = s.as_str().trim();
            if t.is_empty() { None } else { Some(t.to_owned()) }
        }
        zbus::zvariant::Value::Array(arr) => {
            let parts: Vec<String> = arr
                .iter()
                .filter_map(value_as_string)
                .filter(|s| !s.is_empty())
                .collect();
            if parts.is_empty() {
                None
            } else {
                Some(parts.join(", "))
            }
        }
        zbus::zvariant::Value::Value(inner) => value_as_artist(inner),
        _ => None,
    }
}

fn extract_mpris_metadata_value(val: &zbus::zvariant::Value<'_>) -> (String, String, String) {
    match val {
        zbus::zvariant::Value::Dict(dict) => {
            let mut title = String::new();
            let mut artist = String::new();
            let mut art_url = String::new();
            for (k, v) in dict.iter() {
                if let Some(key) = value_as_string(k) {
                    match key.as_str() {
                        "xesam:title" => {
                            if let Some(t) = value_as_string(v) {
                                title = t;
                            }
                        }
                        "xesam:artist" => {
                            if let Some(a) = value_as_artist(v) {
                                artist = a;
                            }
                        }
                        "mpris:artUrl" => {
                            if let Some(u) = value_as_string(v) {
                                art_url = u;
                            }
                        }
                        _ => {}
                    }
                }
            }
            (title, artist, art_url)
        }
        zbus::zvariant::Value::Value(inner) => extract_mpris_metadata_value(inner),
        _ => Default::default(),
    }
}

fn query_mpris_player(
    conn: &zbus::blocking::Connection,
    bus_name: &str,
) -> Option<MediaInfo> {
    let props_msg = conn
        .call_method(
            Some(bus_name),
            "/org/mpris/MediaPlayer2",
            Some("org.freedesktop.DBus.Properties"),
            "GetAll",
            &("org.mpris.MediaPlayer2.Player",),
        )
        .ok()?;
    let props: HashMap<String, zbus::zvariant::OwnedValue> =
        props_msg.body().deserialize().ok()?;

    let status = props
        .get("PlaybackStatus")
        .and_then(|v| value_as_string(v))
        .unwrap_or_default();
    let playing = match status.as_str() {
        "Playing" => true,
        "Paused" => false,
        _ => return None,
    };

    let (title, artist, art_url) = props
        .get("Metadata")
        .map(|v| extract_mpris_metadata_value(v))
        .unwrap_or_default();

    let player_name = conn
        .call_method(
            Some(bus_name),
            "/org/mpris/MediaPlayer2",
            Some("org.freedesktop.DBus.Properties"),
            "Get",
            &("org.mpris.MediaPlayer2", "Identity"),
        )
        .ok()
        .and_then(|m| m.body().deserialize::<zbus::zvariant::OwnedValue>().ok())
        .and_then(|v| value_as_string(&v))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| pretty_mpris_player_name(bus_name));

    Some(MediaInfo {
        active: true,
        playing,
        bus_name: bus_name.to_owned(),
        player_name,
        title,
        artist,
        art_url,
    })
}

fn probe_mpris2(conn_slot: &mut Option<zbus::blocking::Connection>) -> MediaInfo {
    if conn_slot.is_none() {
        *conn_slot = zbus::blocking::Connection::session().ok();
    }
    let Some(conn) = conn_slot.as_ref() else {
        return MediaInfo::default();
    };
    let names_msg = match conn.call_method(
        Some("org.freedesktop.DBus"),
        "/org/freedesktop/DBus",
        Some("org.freedesktop.DBus"),
        "ListNames",
        &(),
    ) {
        Ok(msg) => msg,
        Err(_) => {
            *conn_slot = None;
            return MediaInfo::default();
        }
    };
    let Ok(names) = names_msg.body().deserialize::<Vec<String>>() else {
        return MediaInfo::default();
    };

    let mut paused: Option<MediaInfo> = None;
    for name in names {
        if !name.starts_with("org.mpris.MediaPlayer2.") {
            continue;
        }
        if let Some(info) = query_mpris_player(conn, &name) {
            if info.playing {
                return info;
            }
            if paused.is_none() {
                paused = Some(info);
            }
        }
    }
    paused.unwrap_or_default()
}

fn parse_wpctl_volume(s: &str) -> Option<(u8, bool)> {
    let muted = s.contains("MUTED");
    let value: f32 = s.split_whitespace().nth(1)?.parse().ok()?;
    Some(((value * 100.0).round().clamp(0.0, 150.0) as u8, muted))
}

fn is_monitor_source(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains(".monitor") || lower.starts_with("monitor of ")
}

/// Parses `wpctl status` into `(output_devices, input_devices)` (Audio Sinks & Sources),
/// filtering out `.monitor` loopback sources and stripping `[vol: ...]` suffixes.
pub fn parse_wpctl_status(text: &str) -> (Vec<AudioDevice>, Vec<AudioDevice>) {
    let mut outputs = Vec::new();
    let mut inputs = Vec::new();
    let mut in_audio = false;
    let mut section = "";

    for raw in text.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        // Top-level sections start at column 0 without tree drawing characters
        // (supports both UTF-8 box drawing and ASCII fallback under LC_ALL=C).
        if !raw.starts_with(' ')
            && !raw.starts_with('│')
            && !raw.starts_with('├')
            && !raw.starts_with('└')
            && !raw.starts_with('|')
            && !raw.starts_with('`')
        {
            in_audio = trimmed == "Audio";
            section = "";
            continue;
        }
        if !in_audio {
            continue;
        }

        let clean = trimmed
            .trim_start_matches(|c: char| {
                matches!(c, '│' | '├' | '└' | '─' | '|' | '-' | '`' | ' ')
            })
            .trim();
        if clean.is_empty() {
            continue;
        }
        if clean.ends_with(':') {
            section = match clean {
                "Sinks:" => "sinks",
                "Sources:" => "sources",
                _ => "",
            };
            continue;
        }
        if section.is_empty() {
            continue;
        }

        let (default, rest) = if let Some(after_star) = clean.strip_prefix('*') {
            (true, after_star.trim_start())
        } else {
            (false, clean)
        };

        let Some((id_part, name_part)) = rest.split_once('.') else {
            continue;
        };
        let Ok(id) = id_part.trim().parse::<u32>() else {
            continue;
        };

        let mut name = name_part.trim();
        if let Some(bracket_idx) = name.rfind("[vol:") {
            name = name[..bracket_idx].trim();
        }
        if name.is_empty() {
            continue;
        }

        if section == "sources" && is_monitor_source(name) {
            continue;
        }

        let dev = AudioDevice {
            id,
            name: name.to_string(),
            default,
        };
        if section == "sinks" {
            outputs.push(dev);
        } else if section == "sources" {
            inputs.push(dev);
        }
    }

    (outputs, inputs)
}

pub fn parse_pactl_short(
    text: &str,
    default_name: Option<&str>,
    filter_monitors: bool,
) -> Vec<AudioDevice> {
    let default_name = default_name.map(str::trim);
    let mut out = Vec::new();
    for line in text.lines() {
        let mut cols = line.split('\t');
        let Some(id_str) = cols.next() else { continue };
        let Some(raw_name) = cols.next() else { continue };
        let Ok(id) = id_str.trim().parse::<u32>() else { continue };
        let raw_name = raw_name.trim();
        if raw_name.is_empty() || (filter_monitors && is_monitor_source(raw_name)) {
            continue;
        }
        let default = default_name == Some(raw_name);
        out.push(AudioDevice {
            id,
            name: raw_name.to_string(),
            default,
        });
    }
    out
}

fn probe_audio_devices() -> (Vec<AudioDevice>, Vec<AudioDevice>) {
    if let Some(status) = run("wpctl", &["status"]) {
        let (outputs, inputs) = parse_wpctl_status(&status);
        if !outputs.is_empty() || !inputs.is_empty() {
            return (outputs, inputs);
        }
    }
    let default_sink = run("pactl", &["get-default-sink"]);
    let default_source = run("pactl", &["get-default-source"]);
    let outputs = run("pactl", &["list", "short", "sinks"])
        .map(|s| parse_pactl_short(&s, default_sink.as_deref(), false))
        .unwrap_or_default();
    let inputs = run("pactl", &["list", "short", "sources"])
        .map(|s| parse_pactl_short(&s, default_source.as_deref(), true))
        .unwrap_or_default();
    (outputs, inputs)
}

fn config_dir() -> PathBuf {
    config_file().parent().map(Path::to_path_buf).unwrap_or_default()
}

fn which(program: &str) -> bool {
    env::var_os("PATH")
        .map(|paths| env::split_paths(&paths).any(|dir| dir.join(program).is_file()))
        .unwrap_or(false)
}

/// Breeze icon for a Wi-Fi link, rounded to the nearest 20 % step like plasma-nm.
pub fn wifi_icon_name(connected: bool, signal: u8) -> &'static str {
    if !connected {
        return "network-wireless-disconnected";
    }
    match (signal as u32 + 10) / 20 {
        0 => "network-wireless-connected-00",
        1 => "network-wireless-connected-20",
        2 => "network-wireless-connected-40",
        3 => "network-wireless-connected-60",
        4 => "network-wireless-connected-80",
        _ => "network-wireless-connected-100",
    }
}

/// Breeze icon for the cellular signal quality (0-100 %).
pub fn mobile_icon_name(signal: u8) -> &'static str {
    match (signal as u32 + 10) / 20 {
        0 => "network-mobile-0",
        1 => "network-mobile-20",
        2 => "network-mobile-40",
        3 => "network-mobile-60",
        4 => "network-mobile-80",
        _ => "network-mobile-100",
    }
}

pub fn battery_icon_name(battery: Option<(u8, bool)>) -> &'static str {
    const LEVELS: [&str; 22] = [
        "battery-000", "battery-000-charging", "battery-010", "battery-010-charging",
        "battery-020", "battery-020-charging", "battery-030", "battery-030-charging",
        "battery-040", "battery-040-charging", "battery-050", "battery-050-charging",
        "battery-060", "battery-060-charging", "battery-070", "battery-070-charging",
        "battery-080", "battery-080-charging", "battery-090", "battery-090-charging",
        "battery-100", "battery-100-charging",
    ];
    match battery {
        Some((percent, charging)) => {
            let step = ((percent as usize + 5) / 10).min(10);
            LEVELS[step * 2 + charging as usize]
        }
        None => "battery-missing",
    }
}

// ---------------------------------------------------------------------------
// Actions
// ---------------------------------------------------------------------------

/// Finds our Rust `plasma-settings` binary:
/// 1. `PATH` (`/usr/bin/plasma-settings`, `~/.local/bin/plasma-settings`)
/// 2. `/usr/lib/rustma/plasma-settings`
/// 3. Nested `rustma/plasma-settings-rs/target/{release,debug}/plasma-settings`
/// 4. Sibling `../plasma-settings-rs/target/{release,debug}/plasma-settings`
fn find_rust_settings() -> Option<PathBuf> {
    if which("plasma-settings") {
        return Some(PathBuf::from("plasma-settings"));
    }
    let lib_bin = PathBuf::from("/usr/lib/rustma/plasma-settings");
    if lib_bin.is_file() {
        return Some(lib_bin);
    }
    if let Ok(exe) = env::current_exe() {
        // Walk ancestors in order so repo-local `rustma/plasma-settings-rs` is
        // checked BEFORE sibling `../plasma-settings-rs`.
        for ancestor in exe.ancestors().take(5) {
            for profile in ["release", "debug"] {
                let candidate = ancestor
                    .join("plasma-settings-rs")
                    .join("target")
                    .join(profile)
                    .join("plasma-settings");
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

pub fn open_settings(module: &str) {
    let existing = crate::recents::find_all_settings_windows();
    if let Some(first) = existing.first() {
        if module.is_empty() {
            crate::recents::activate(first);
            return;
        }
        // Replace existing Settings window(s) when jumping to a specific module
        // so Settings never stacks multiple duplicate windows in Recents.
        crate::recents::close_many(&existing);
        thread::sleep(Duration::from_millis(120));
    }
    if let Some(bin) = find_rust_settings() {
        let bin_str = bin.to_string_lossy().into_owned();
        let args: Vec<&str> = match module {
            "" => vec![],
            "kcm_mobile_info" | "kcm_about-distro" | "native:system" => {
                vec!["--open", "native:system"]
            }
            "native:shell" | "native:themes" => vec!["--open", module],
            other => vec!["-m", other],
        };
        if spawn_detached(&bin_str, &args) {
            return;
        }
    }
    let tries: [(&str, Vec<&str>); 3] = [
        ("plasma-open-settings", if module.is_empty() { vec![] } else { vec![module] }),
        ("systemsettings", if module.is_empty() { vec![] } else { vec![module] }),
        ("kcmshell6", if module.is_empty() { vec!["kcm_mobile_info"] } else { vec![module] }),
    ];
    for (program, args) in tries {
        if which(program) && spawn_detached(program, &args) {
            return;
        }
    }
    eprintln!("No settings application found to open '{module}'");
}

fn toggle(shared: &Shared, id: &str, is_on: bool, snapshot: &Snapshot) {
    let onoff = if is_on { "off" } else { "on" };
    match id {
        "wifi" => {
            let _ = run("nmcli", &["radio", "wifi", onoff]);
        }
        "bluetooth" => {
            if run("bluetoothctl", &["power", onoff]).is_none() {
                let _ = run("rfkill", &[if is_on { "block" } else { "unblock" }, "bluetooth"]);
            }
        }
        "airplane" => {
            if is_on {
                let _ = run("rfkill", &["unblock", "all"]);
            } else {
                let _ = run("rfkill", &["block", "all"]);
            }
        }
        "audio" => {
            let _ = run("wpctl", &["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"]);
        }
        "battery" => open_settings("kcm_mobile_power"),
        "settings" => open_settings(""),
        "dark" => {
            let next_dark = !is_on;
            plasma_mobile::theme::set_active_theme(if next_dark { "breeze-dark" } else { "breeze-light" });
            if env::var_os("RUSTMA_HEADLESS").is_none() {
                system::set_dark_mode(next_dark);
            }
        }
        "nightcolor" => {
            let value = if is_on { "false" } else { "true" };
            let _ = run("kwriteconfig6", &["--file", "kwinrc", "--group", "NightColor", "--key", "Active", value]);
            let _ = run("busctl", &["--user", "call", "org.kde.KWin", "/KWin", "org.kde.KWin", "reconfigure"]);
        }
        "keyboard" => {
            let next = !is_on;
            let value = if next { "true" } else { "false" };
            set_flag("virtualKeyboardEnabled", next);
            let _ = run(
                "busctl",
                &["--user", "set-property", "org.kde.KWin", "/VirtualKeyboard", "org.kde.kwin.VirtualKeyboard", "enabled", "b", value],
            );
            // Also immediately summon/hide the keyboard when toggled from Quick Settings
            // inside the Rustma DE session so the user sees immediate feedback.
            if crate::recents::manage_windows() {
                let _ = run(
                    "busctl",
                    &["--user", "set-property", "org.kde.KWin", "/VirtualKeyboard", "org.kde.kwin.VirtualKeyboard", "active", "b", value],
                );
            }
        }
        "hotspot" => {
            if is_on {
                let _ = run("nmcli", &["connection", "down", "Hotspot"]);
            } else {
                let _ = run("nmcli", &["device", "wifi", "hotspot"]);
            }
        }
        "mobiledata" => {
            if snapshot.has_modem {
                if let Some(info) = system::cellular_info() {
                    system::set_cellular_enabled(&info.modem_id, !is_on);
                }
            }
        }
        "rotate" => set_flag("autoRotateEnabled", !is_on),
        "autohide" => {
            set_flag("autoHidePanelsEnabled", !is_on);
            crate::recents::reload_policy();
        }
        "docked" => {
            set_flag("convergenceModeEnabled", !is_on);
            crate::recents::reload_policy();
        }
        "screenshot" => {
            // give the drawer time to close before capturing
            thread::sleep(Duration::from_millis(700));
            if which("spectacle") {
                spawn_detached("spectacle", &["-b", "-f", "-n"]);
            } else if which("grim") {
                let dir = env::var_os("HOME").map(PathBuf::from).unwrap_or_default().join("Pictures");
                let _ = fs::create_dir_all(&dir);
                let file = dir.join(format!("screenshot-{}.png", unix_time()));
                spawn_detached("grim", &[file.to_string_lossy().as_ref()]);
            }
        }
        "record" => {
            if let Ok(mut slot) = shared.recorder.lock() {
                if let Some(mut child) = slot.take() {
                    // SIGINT lets the recorder finalise the file
                    unsafe { libc::kill(child.id() as i32, libc::SIGINT) };
                    thread::spawn(move || {
                        let _ = child.wait();
                    });
                } else {
                    let dir = env::var_os("HOME").map(PathBuf::from).unwrap_or_default().join("Videos");
                    let _ = fs::create_dir_all(&dir);
                    let file = dir.join(format!("screencast-{}.mp4", unix_time()));
                    let file = file.to_string_lossy().into_owned();
                    let child = if which("wf-recorder") {
                        Command::new("wf-recorder").args(["-f", &file]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()
                    } else {
                        Command::new("spectacle").args(["-b", "-R", "s", "-o", &file]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()
                    };
                    match child {
                        Ok(child) => *slot = Some(child),
                        Err(error) => eprintln!("Could not start screen recording: {error}"),
                    }
                }
            }
        }
        "caffeine" => {
            if let Ok(mut slot) = shared.caffeine.lock() {
                if let Some(mut child) = slot.take() {
                    let _ = child.kill();
                    let _ = child.wait();
                } else if let Ok(child) = Command::new("systemd-inhibit")
                    .args(["--what=idle:sleep", "--who=Plasma Mobile", "--why=Caffeine", "sleep", "infinity"])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                {
                    *slot = Some(child);
                }
            }
        }
        "waydroid" => {
            if is_on {
                spawn_detached("waydroid", &["session", "stop"]);
            } else if Path::new("/var/lib/waydroid/waydroid.cfg").exists() {
                spawn_detached("waydroid", &["session", "start"]);
            }
        }
        _ => {}
    }
}

fn unix_time() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Clock
// ---------------------------------------------------------------------------

pub fn clock() -> (String, String) {
    let secs = rustma_kit::timefmt::now_unix_secs();
    (
        rustma_kit::timefmt::format_hm(secs, true),
        rustma_kit::timefmt::format_date_long(secs),
    )
}

// ---------------------------------------------------------------------------
// Icons
// ---------------------------------------------------------------------------

#[derive(Default)]
pub struct IconCache {
    map: HashMap<String, Option<PathBuf>>,
}

impl IconCache {
    /// Icons of the pull-down shade (quick settings, notifications, power menu).
    #[allow(dead_code)]
    pub fn load(&mut self, names: &[&str], dark: bool) -> slint::Image {
        self.load_for(AssetArea::Shade, names, dark)
    }

    /// Loads a monochrome icon rasterised at exact physical pixel size for `logical_px`
    /// (`logical_px * display_scale()`, capped by `AssetArea::Shade.quality()`).
    /// Matching the display size 1:1 prevents unmipmapped downscaling from breaking
    /// 1px strokes in Breeze monochrome icons.
    pub fn load_px(&mut self, names: &[&str], dark: bool, logical_px: u32) -> slint::Image {
        let cap = AssetArea::Shade.quality().max(12);
        let px = ((logical_px as f32 * plasma_mobile::appconfig::display_scale())
            .round()
            .max(12.0) as u32)
            .min(cap);
        self.load_exact_px(names, dark, px)
    }

    /// Loads a monochrome icon rasterised at the quality configured for `area`
    /// (`statusbar_quality_assets`, `shade_quality_assets` in plasmamobilerc).
    #[allow(dead_code)]
    pub fn load_for(&mut self, area: AssetArea, names: &[&str], dark: bool) -> slint::Image {
        self.load_exact_px(names, dark, area.px())
    }

    fn load_exact_px(&mut self, names: &[&str], dark: bool, px: u32) -> slint::Image {
        for name in names.iter().filter(|n| !n.is_empty()) {
            let key = format!("{dark}:{px}:{name}");
            let path = self
                .map
                .entry(key)
                .or_insert_with(|| find_icon(name, dark, px))
                .clone();
            if let Some(path) = path {
                let png = crate::svgicon::png_for(&path, px);
                if let Some(Ok(image)) = png.map(|p| slint::Image::load_from_path(&p)) {
                    return image;
                }
                if let Ok(image) = slint::Image::load_from_path(&path) {
                    return image;
                }
            }
        }
        eprintln!("icon not found: {names:?}");
        slint::Image::default()
    }
}

pub fn current_user_name() -> String {
    let uid = unsafe { libc::getuid() };
    if let Ok(passwd) = fs::read_to_string("/etc/passwd") {
        for line in passwd.lines() {
            let fields: Vec<&str> = line.split(':').collect();
            if fields.len() >= 5 && fields[2].parse::<u32>().ok() == Some(uid) {
                let gecos = fields[4].split(',').next().unwrap_or("").trim();
                if !gecos.is_empty() {
                    return gecos.to_owned();
                }
                if !fields[0].is_empty() {
                    return fields[0].to_owned();
                }
            }
        }
    }
    env::var("USER").unwrap_or_else(|_| "User".to_owned())
}

/// Monochrome (recolourable) icon for tiles / indicators. Full-colour application
/// icons are deliberately never returned: they get tinted by the UI and would turn
/// into solid blobs.
fn find_icon(name: &str, dark: bool, px: u32) -> Option<PathBuf> {
    let themes = crate::icontheme::theme_chain(dark);
    let symbolic = format!("{name}-symbolic");
    crate::icontheme::find(name, crate::icontheme::MONO_CONTEXTS, px, &themes)
        .or_else(|| crate::icontheme::find(&symbolic, crate::icontheme::MONO_CONTEXTS, px, &themes))
        .or_else(|| crate::icontheme::find(&symbolic, &["mimetypes"], px, &themes))
        .or_else(|| crate::icontheme::find(name, &["mimetypes"], px, &themes))
        .or_else(|| crate::icontheme::find(name, &["places"], px, &themes))
        .or_else(|| crate::icontheme::find(&symbolic, &["places"], px, &themes))
}

// ---------------------------------------------------------------------------
// org.freedesktop.Notifications
// ---------------------------------------------------------------------------

struct NotificationServer {
    tx: Sender<NotifEvent>,
    next_id: u32,
}

fn strip_markup(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_tag = false;
    for c in text.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl NotificationServer {
    fn get_capabilities(&self) -> Vec<String> {
        vec!["body".into(), "body-markup".into(), "persistence".into(), "icon-static".into()]
    }

    #[allow(clippy::too_many_arguments)]
    fn notify(
        &mut self,
        app_name: String,
        replaces_id: u32,
        app_icon: String,
        summary: String,
        body: String,
        _actions: Vec<String>,
        hints: HashMap<String, zbus::zvariant::OwnedValue>,
        _expire_timeout: i32,
    ) -> u32 {
        let id = if replaces_id != 0 {
            replaces_id
        } else {
            self.next_id = self.next_id.wrapping_add(1).max(1);
            self.next_id
        };
        let hint_string = |key: &str| -> String {
            hints
                .get(key)
                .and_then(|v| <&str>::try_from(v).ok())
                .map(str::to_owned)
                .unwrap_or_default()
        };
        let transient = hints
            .get("transient")
            .and_then(|v| bool::try_from(v).ok())
            .unwrap_or(false);
        let mut icon = app_icon;
        if icon.is_empty() {
            icon = hint_string("image-path");
        }
        let _ = self.tx.send(NotifEvent::Show {
            id,
            app: app_name,
            icon,
            desktop_entry: hint_string("desktop-entry"),
            summary: strip_markup(&summary),
            body: strip_markup(&body),
            transient,
        });
        id
    }

    fn close_notification(&self, id: u32) {
        let _ = self.tx.send(NotifEvent::Close(id));
    }

    fn get_server_information(&self) -> (String, String, String, String) {
        (
            "Plasma Mobile (Rust)".into(),
            "KDE".into(),
            env!("CARGO_PKG_VERSION").into(),
            "1.2".into(),
        )
    }
}

fn run_notification_server(tx: Sender<NotifEvent>) {
    let server = NotificationServer { tx, next_id: 0 };
    let connection = zbus::blocking::ConnectionBuilder::session()
        .and_then(|b| b.name("org.freedesktop.Notifications"))
        .and_then(|b| b.serve_at("/org/freedesktop/Notifications", server))
        .and_then(|b| b.build());
    match connection {
        Ok(_connection) => {
            // keep the connection (and the served object) alive for the process lifetime
            loop {
                thread::sleep(Duration::from_secs(3600));
            }
        }
        Err(error) => {
            eprintln!(
                "Notification service not started (another daemon owns the name?): {error}"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_wpctl_sinks_and_sources_filtering_monitors() {
        let sample = "\
PipeWire 'pipewire-0' [1.2.6, user@host]
 └─ Clients:
        32. WirePlumber

Audio
 ├─ Devices:
 │      42. Built-in Audio                     [alsa]
 │
 ├─ Sinks:
 │  *   47. Built-in Audio Analog Stereo       [vol: 0.75]
 │      58. HDMI / DisplayPort                 [vol: 1.00 MUTED]
 │
 ├─ Sources:
 │  *   48. Built-in Audio Microphone          [vol: 0.85]
 │      59. USB Headset Mono                   [vol: 0.60]
 │      60. Built-in Audio Analog Stereo.monitor [vol: 1.00]
 │      61. Monitor of HDMI / DisplayPort      [vol: 1.00]
 │
 └─ Streams:

Video
 ├─ Devices:
 └─ Sinks:
        99. Virtual Camera
";
        let (outputs, inputs) = parse_wpctl_status(sample);
        assert_eq!(outputs, vec![
            AudioDevice { id: 47, name: "Built-in Audio Analog Stereo".into(), default: true },
            AudioDevice { id: 58, name: "HDMI / DisplayPort".into(), default: false },
        ]);
        assert_eq!(inputs, vec![
            AudioDevice { id: 48, name: "Built-in Audio Microphone".into(), default: true },
            AudioDevice { id: 59, name: "USB Headset Mono".into(), default: false },
        ]);
    }

    #[test]
    fn parses_ascii_wpctl_status_under_c_locale() {
        let sample = "\
Audio
 |- Sinks:
 |  *   47. Speakers [vol: 0.50]
 |      52. Bluetooth Headphones [vol: 0.90]
 |- Sources:
 |  *   48. Internal Mic [vol: 0.70]
 |      61. Speakers.monitor [vol: 1.00]
 `- Streams:
";
        let (outputs, inputs) = parse_wpctl_status(sample);
        assert_eq!(outputs.len(), 2);
        assert_eq!(outputs[0], AudioDevice { id: 47, name: "Speakers".into(), default: true });
        assert_eq!(outputs[1], AudioDevice { id: 52, name: "Bluetooth Headphones".into(), default: false });
        assert_eq!(inputs, vec![
            AudioDevice { id: 48, name: "Internal Mic".into(), default: true },
        ]);
    }

    #[test]
    fn parses_pactl_short_and_filters_monitors() {
        let raw = "1\talsa_input.pci-0000_00_1f.3.analog-stereo\tPipeWire\ts32le 2ch 48000Hz\tRUNNING\n\
                   2\talsa_output.pci-0000_00_1f.3.analog-stereo.monitor\tPipeWire\ts32le 2ch 48000Hz\tIDLE\n\
                   3\talsa_input.usb-Headset.mono\tPipeWire\ts16le 1ch 48000Hz\tSUSPENDED\n";
        let devs = parse_pactl_short(raw, Some("alsa_input.usb-Headset.mono"), true);
        assert_eq!(devs, vec![
            AudioDevice { id: 1, name: "alsa_input.pci-0000_00_1f.3.analog-stereo".into(), default: false },
            AudioDevice { id: 3, name: "alsa_input.usb-Headset.mono".into(), default: true },
        ]);
    }

    #[test]
    fn pretty_mpris_player_name_strips_prefix_and_instance() {
        assert_eq!(pretty_mpris_player_name("org.mpris.MediaPlayer2.spotify"), "Spotify");
        assert_eq!(pretty_mpris_player_name("org.mpris.MediaPlayer2.vlc.instance42"), "Vlc");
    }

    #[test]
    fn append_crash_log_writes_single_line_and_truncates_over_limit() {
        let dir = env::temp_dir().join(format!("rustma-crashlog-test-{}", std::process::id()));
        let log = dir.join("crashes.log");
        let _ = fs::remove_file(&log);

        append_crash_log_at(&log, "TestApp", "Launch failed", "line1\nline2");
        let content = fs::read_to_string(&log).expect("read log");
        assert!(content.contains("[TestApp] Launch failed: line1 line2"));
        assert_eq!(content.lines().count(), 1);

        // Over 128 KB triggers truncation before writing the new line.
        fs::write(&log, vec![b'x'; 130 * 1024]).expect("write big log");
        append_crash_log_at(&log, "TestApp", "After truncate", "ok");
        let content2 = fs::read_to_string(&log).expect("read truncated log");
        assert!(content2.len() < 1024);
        assert!(content2.contains("After truncate: ok"));

        let _ = fs::remove_dir_all(&dir);
    }
}
