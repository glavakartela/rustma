// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Recent apps & KWin mobile window-policy backend.
//!
//! Window information comes from KWin: a small KWin script (loaded through
//! `org.kde.kwin.Scripting` via typed `zbus` D-Bus calls) watches the window
//! list and pushes it as JSON to the D-Bus service exported here. Actions
//! (activate / close / go-home) are sent back by loading one-shot KWin scripts.
//! Updates and thumbnail refreshes wake the UI event-driven via a registered
//! wake callback — zero polling timers required.

use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

const SERVICE: &str = "org.plasma.mobile.rust.Recents";
const PATH: &str = "/Recents";
const SCRIPT_NAME: &str = "plasma-mobile-rust-recents";

const KWIN_DEST: &str = "org.kde.KWin";
const KWIN_SCRIPTING_PATH: &str = "/Scripting";
const KWIN_SCRIPTING_IFACE: &str = "org.kde.kwin.Scripting";
const KWIN_SCRIPT_IFACE: &str = "org.kde.kwin.Script";
const KWIN_EFFECTS_PATH: &str = "/Effects";
const KWIN_EFFECTS_IFACE: &str = "org.kde.kwin.Effects";
const KWIN_VK_PATH: &str = "/VirtualKeyboard";
const KWIN_VK_IFACE: &str = "org.kde.kwin.VirtualKeyboard";
const DBUS_PROPS_IFACE: &str = "org.freedesktop.DBus.Properties";

#[derive(Clone, Debug, Default)]
pub struct WindowInfo {
    pub id: String,
    pub title: String,
    /// desktopFileName or resource class, used to find the icon.
    pub app: String,
    pub resource_class: String,
    pub active: bool,
    pub minimized: bool,
}

fn thumb_wake_tx() -> &'static Mutex<Option<Sender<()>>> {
    static TX: OnceLock<Mutex<Option<Sender<()>>>> = OnceLock::new();
    TX.get_or_init(|| Mutex::new(None))
}

fn trigger_thumb_refresh() {
    if let Ok(guard) = thumb_wake_tx().lock() {
        if let Some(tx) = guard.as_ref() {
            let _ = tx.send(());
        }
    }
}

pub fn normalize_app_token(raw: &str) -> String {
    let lower = raw
        .trim()
        .trim_end_matches(".desktop")
        .to_ascii_lowercase()
        .replace(['_', ' '], "-");
    let tail = lower.rsplit('.').next().unwrap_or(&lower);
    let stripped = tail
        .strip_prefix("rustma-")
        .or_else(|| tail.strip_prefix("plasma-mobile-"))
        .or_else(|| tail.strip_prefix("plasma-"))
        .or_else(|| tail.strip_prefix("kde-"))
        .unwrap_or(tail);
    stripped.to_owned()
}

/// Checks if a KWin window belongs to the given desktop entry / executable.
pub fn window_matches_app(
    w: &WindowInfo,
    storage_id: &str,
    exec_bin: &str,
    startup_wm_class: &str,
) -> bool {
    let sid_base = storage_id.trim_end_matches(".desktop");
    let win_fields = [w.app.trim_end_matches(".desktop"), w.resource_class.as_str()];
    for wf in win_fields {
        if wf.is_empty() {
            continue;
        }
        if !sid_base.is_empty() && wf.eq_ignore_ascii_case(sid_base) {
            return true;
        }
        if !exec_bin.is_empty() && wf.eq_ignore_ascii_case(exec_bin) {
            return true;
        }
        if !startup_wm_class.is_empty() && wf.eq_ignore_ascii_case(startup_wm_class) {
            return true;
        }
        let wf_norm = normalize_app_token(wf);
        if !wf_norm.is_empty() {
            if !sid_base.is_empty() && wf_norm == normalize_app_token(sid_base) {
                return true;
            }
            if !exec_bin.is_empty() && wf_norm == normalize_app_token(exec_bin) {
                return true;
            }
        }
    }
    // Fallback when a Wayland window does not set desktopFileName/resourceClass
    // cleanly (e.g. "Settings" / "Rustma Settings").
    let title_norm = normalize_app_token(&w.title);
    if !title_norm.is_empty() {
        if !sid_base.is_empty() && title_norm == normalize_app_token(sid_base) {
            return true;
        }
        if !exec_bin.is_empty() && title_norm == normalize_app_token(exec_bin) {
            return true;
        }
    }
    false
}

/// Returns the KWin internalId of an already-open window matching the given app.
pub fn find_window_for_app(
    storage_id: &str,
    exec_bin: &str,
    startup_wm_class: &str,
) -> Option<String> {
    let list = latest().lock().ok()?;
    list.iter()
        .find(|w| window_matches_app(w, storage_id, exec_bin, startup_wm_class))
        .map(|w| w.id.clone())
}

/// Returns KWin internalIds of all open Rustma Settings windows.
pub fn find_all_settings_windows() -> Vec<String> {
    let Ok(list) = latest().lock() else {
        return Vec::new();
    };
    list.iter()
        .filter(|w| {
            window_matches_app(
                w,
                "org.rustma.settings.desktop",
                "plasma-settings",
                "plasma-settings",
            )
        })
        .map(|w| w.id.clone())
        .collect()
}

/// Last window list pushed by the KWin script.
fn latest() -> &'static Mutex<Vec<WindowInfo>> {
    static LATEST: OnceLock<Mutex<Vec<WindowInfo>>> = OnceLock::new();
    LATEST.get_or_init(|| Mutex::new(Vec::new()))
}

type WakeCallback = Arc<dyn Fn() + Send + Sync>;

fn wake_slot() -> &'static Mutex<Option<WakeCallback>> {
    static WAKE: OnceLock<Mutex<Option<WakeCallback>>> = OnceLock::new();
    WAKE.get_or_init(|| Mutex::new(None))
}

fn subscriber_slot() -> &'static Mutex<Option<Sender<Vec<WindowInfo>>>> {
    static SUBSCRIBER: OnceLock<Mutex<Option<Sender<Vec<WindowInfo>>>>> = OnceLock::new();
    SUBSCRIBER.get_or_init(|| Mutex::new(None))
}

static STARTED: AtomicBool = AtomicBool::new(false);

fn notify_wake() {
    let cb = wake_slot().lock().ok().and_then(|g| g.clone());
    if let Some(cb) = cb {
        cb();
    }
}

// ---------------------------------------------------------------------------
// Window thumbnails (KWin's ScreenShot2 interface)
// ---------------------------------------------------------------------------

pub struct Thumb {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

fn thumbs() -> &'static Mutex<HashMap<String, Thumb>> {
    static THUMBS: OnceLock<Mutex<HashMap<String, Thumb>>> = OnceLock::new();
    THUMBS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Bumped whenever a thumbnail changed, so the UI knows to rebuild its model.
pub static THUMB_VERSION: AtomicU64 = AtomicU64::new(0);

pub fn thumbnail(id: &str) -> Option<(u32, u32, Vec<u8>)> {
    thumbs()
        .lock()
        .ok()?
        .get(id)
        .map(|t| (t.width, t.height, t.rgba.clone()))
}

fn capture_window(id: &str) -> Option<Thumb> {
    use std::os::fd::{FromRawFd, OwnedFd};
    let mut fds = [0i32; 2];
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        return None;
    }
    let (read_end, write_end) = unsafe {
        (
            std::fs::File::from_raw_fd(fds[0]),
            OwnedFd::from_raw_fd(fds[1]),
        )
    };
    let reader = thread::spawn(move || {
        let mut read_end = read_end;
        let mut data = Vec::new();
        let _ = read_end.read_to_end(&mut data);
        data
    });
    let connection = zbus::blocking::Connection::session().ok()?;
    let mut options: HashMap<&str, zbus::zvariant::Value<'_>> = HashMap::new();
    options.insert("include-cursor", false.into());
    options.insert("include-decoration", false.into());
    // Use native-resolution=true so KWin 6 never crops windows when display scaling != 1.0
    // (especially noticeable on tablet/HiDPI layouts); downscale_thumb_rgba scales cleanly.
    options.insert("native-resolution", true.into());
    let reply = connection.call_method(
        Some(KWIN_DEST),
        "/org/kde/KWin/ScreenShot2",
        Some("org.kde.KWin.ScreenShot2"),
        "CaptureWindow",
        &(id, options, zbus::zvariant::Fd::from(&write_end)),
    );
    drop(write_end);
    let reply = match reply {
        Ok(reply) => reply,
        Err(error) => {
            if std::env::var_os("PLASMA_MOBILE_DEBUG_KWIN").is_some() {
                eprintln!("thumbnail: capture failed: {error}");
            }
            return None;
        }
    };
    let meta: HashMap<String, zbus::zvariant::OwnedValue> = reply.body().deserialize().ok()?;
    let number = |key: &str| meta.get(key).and_then(|v| u32::try_from(v).ok());
    let (width, height, stride, format) = (
        number("width")?,
        number("height")?,
        number("stride")?,
        number("format")?,
    );
    let data = reader.join().ok()?;
    if width == 0 || height == 0 || data.len() < (stride * height) as usize {
        return None;
    }
    // QImage formats: 4/5/6 are BGRA in memory, 16/17/18 are RGBA.
    let swap = matches!(format, 4 | 5 | 6);
    let opaque = matches!(format, 4 | 16);
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height as usize {
        let row = &data[y * stride as usize..y * stride as usize + width as usize * 4];
        for px in row.chunks_exact(4) {
            let (r, g, b) = if swap {
                (px[2], px[1], px[0])
            } else {
                (px[0], px[1], px[2])
            };
            rgba.extend_from_slice(&[r, g, b, if opaque { 255 } else { px[3] }]);
        }
    }
    Some(capture_window_finish(width, height, rgba))
}

const THUMB_MAX_EDGE: u32 = 960;
const THUMB_MAX_EDGE_LOW_MEM: u32 = 480;
const THUMB_MAX_ENTRIES: usize = 8;

fn downscale_thumb_rgba(width: u32, height: u32, rgba: Vec<u8>, max_edge: u32) -> (u32, u32, Vec<u8>) {
    let long = width.max(height);
    if long <= max_edge || width == 0 || height == 0 {
        return (width, height, rgba);
    }
    let scale = max_edge as f32 / long as f32;
    let nw = ((width as f32 * scale).round() as u32).max(1);
    let nh = ((height as f32 * scale).round() as u32).max(1);
    let mut out = vec![0u8; (nw * nh * 4) as usize];
    let sw = width as usize;
    let sh = height as usize;
    let x_ratio = width as f32 / nw as f32;
    let y_ratio = height as f32 / nh as f32;
    for ny in 0..nh as usize {
        let fy = (ny as f32 + 0.5) * y_ratio - 0.5;
        let y0 = (fy.floor().max(0.0) as usize).min(sh - 1);
        let y1 = (y0 + 1).min(sh - 1);
        let wy = (fy - y0 as f32).clamp(0.0, 1.0);
        for nx in 0..nw as usize {
            let fx = (nx as f32 + 0.5) * x_ratio - 0.5;
            let x0 = (fx.floor().max(0.0) as usize).min(sw - 1);
            let x1 = (x0 + 1).min(sw - 1);
            let wx = (fx - x0 as f32).clamp(0.0, 1.0);

            let i00 = (y0 * sw + x0) * 4;
            let i10 = (y0 * sw + x1) * 4;
            let i01 = (y1 * sw + x0) * 4;
            let i11 = (y1 * sw + x1) * 4;
            let dst = (ny * nw as usize + nx) * 4;
            for c in 0..4 {
                let top = rgba[i00 + c] as f32 * (1.0 - wx) + rgba[i10 + c] as f32 * wx;
                let bot = rgba[i01 + c] as f32 * (1.0 - wx) + rgba[i11 + c] as f32 * wx;
                out[dst + c] = (top * (1.0 - wy) + bot * wy).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    (nw, nh, out)
}

fn trim_heap_after_free() {
    #[cfg(target_env = "gnu")]
    unsafe {
        libc::malloc_trim(0);
    }
}

fn capture_window_finish(width: u32, height: u32, rgba: Vec<u8>) -> Thumb {
    let low_mem = std::env::var_os("PLASMA_MOBILE_LOW_MEMORY").is_some()
        || plasma_mobile::appconfig::read_bool("General", "LowMemory", false);
    let max_edge = if low_mem {
        THUMB_MAX_EDGE_LOW_MEM
    } else {
        THUMB_MAX_EDGE
    };
    let (w, h, scaled) = downscale_thumb_rgba(width, height, rgba, max_edge);
    Thumb {
        width: w,
        height: h,
        rgba: scaled,
    }
}

fn refresh_thumbnail(id: &str) {
    if let Some(thumb) = capture_window(id) {
        let updated = if let Ok(mut map) = thumbs().lock() {
            if map.len() >= THUMB_MAX_ENTRIES && !map.contains_key(id) {
                if let Some(oldest) = map.keys().next().cloned() {
                    map.remove(&oldest);
                }
            }
            map.insert(id.to_owned(), thumb);
            THUMB_VERSION.fetch_add(1, Ordering::Relaxed);
            true
        } else {
            false
        };
        trim_heap_after_free();
        if updated {
            notify_wake();
        }
    }
}

/// The ScreenShot2 interface only answers to programs whose desktop file asks for it.
fn ensure_desktop_entry() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Some(home) = std::env::var_os("HOME") else {
        return;
    };
    let dir = PathBuf::from(home).join(".local/share/applications");
    let path = dir.join("org.plasma.mobile.rust.desktop");
    let exe = exe.to_string_lossy();
    let content = format!(
        "[Desktop Entry]\nType=Application\nName=Plasma Mobile (Rust shell)\nIcon=start-here-kde-plasma\nExec={exe}\nX-KDE-ExecutablePath={exe}\nNoDisplay=true\nX-KDE-DBUS-Restricted-Interfaces=org.kde.KWin.ScreenShot2\n"
    );
    if fs::read_to_string(&path)
        .map(|old| old == content)
        .unwrap_or(false)
    {
        return;
    }
    let _ = fs::create_dir_all(&dir);
    if fs::write(&path, content).is_ok() {
        let _ = Command::new("kbuildsycoca6")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        eprintln!(
            "Installed {}; restart the session once so KWin allows window thumbnails.",
            path.display()
        );
    }
}

struct Service;

#[zbus::interface(name = "org.plasma.mobile.rust.Recents")]
impl Service {
    /// Debug channel for the KWin script (its own `print` output is not visible).
    fn log(&self, msg: &str) {
        if std::env::var_os("PLASMA_MOBILE_DEBUG_KWIN").is_some() {
            eprintln!("kwin-script: {msg}");
        }
    }

    fn update(&self, json: &str) {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(json) else {
            return;
        };
        let Some(list) = value.as_array() else {
            return;
        };
        let windows = list
            .iter()
            .filter_map(|entry| {
                let text = |key: &str| {
                    entry
                        .get(key)
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_owned()
                };
                let id = text("id");
                if id.is_empty() {
                    return None;
                }
                Some(WindowInfo {
                    id,
                    title: text("title"),
                    app: text("app"),
                    resource_class: text("cls"),
                    active: entry
                        .get("active")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false),
                    minimized: entry.get("min").and_then(|v| v.as_bool()).unwrap_or(false),
                })
            })
            .collect::<Vec<_>>();
        let mut evicted = false;
        if let Ok(mut map) = thumbs().lock() {
            let before = map.len();
            map.retain(|id, _| windows.iter().any(|w| &w.id == id));
            evicted = map.len() < before;
        }
        if evicted {
            trim_heap_after_free();
        }
        if let Ok(mut last) = latest().lock() {
            *last = windows.clone();
        }
        if let Ok(guard) = subscriber_slot().lock() {
            if let Some(tx) = guard.as_ref() {
                let _ = tx.send(windows);
            }
        }
        trigger_thumb_refresh();
        notify_wake();
    }
}

pub struct Recents {
    pub updates: Receiver<Vec<WindowInfo>>,
}

fn runtime_dir() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
}

// ---------------------------------------------------------------------------
// Typed zbus KWin D-Bus helpers (zero busctl subprocesses)
// ---------------------------------------------------------------------------

fn unload_kwin_script(conn: &zbus::blocking::Connection, name: &str) {
    if let Ok(scripting) = zbus::blocking::Proxy::new(
        conn,
        KWIN_DEST,
        KWIN_SCRIPTING_PATH,
        KWIN_SCRIPTING_IFACE,
    ) {
        let _: Result<bool, _> = scripting.call("unloadScript", &(name,));
    }
}

/// Loads and runs a KWin script from source over typed session D-Bus.
fn run_kwin_script(name: &str, source: &str) -> bool {
    let path = runtime_dir().join(format!("{name}.js"));
    if fs::write(&path, source).is_err() {
        return false;
    }
    let path_str = path.to_string_lossy().into_owned();
    let Ok(conn) = zbus::blocking::Connection::session() else {
        return false;
    };
    let Ok(scripting) = zbus::blocking::Proxy::new(
        &conn,
        KWIN_DEST,
        KWIN_SCRIPTING_PATH,
        KWIN_SCRIPTING_IFACE,
    ) else {
        return false;
    };
    // Make sure an older instance with the same name is gone.
    let _: Result<bool, _> = scripting.call("unloadScript", &(name,));
    let Ok(id): Result<i32, _> = scripting.call("loadScript", &(path_str.as_str(), name)) else {
        return false;
    };
    if id < 0 {
        return false;
    }
    for script_path in [format!("/Scripting/Script{id}"), format!("/{id}")] {
        if let Ok(script) =
            zbus::blocking::Proxy::new(&conn, KWIN_DEST, script_path.as_str(), KWIN_SCRIPT_IFACE)
        {
            if script.call::<_, _, ()>("run", &()).is_ok() {
                return true;
            }
        }
    }
    scripting.call::<_, _, ()>("start", &()).is_ok()
}

fn load_kwin_effect(conn: &zbus::blocking::Connection, effect: &str) {
    if let Ok(effects) =
        zbus::blocking::Proxy::new(conn, KWIN_DEST, KWIN_EFFECTS_PATH, KWIN_EFFECTS_IFACE)
    {
        let _: Result<(), _> = effects.call("loadEffect", &(effect,));
    }
}

fn unload_kwin_effect(conn: &zbus::blocking::Connection, effect: &str) {
    if let Ok(effects) =
        zbus::blocking::Proxy::new(conn, KWIN_DEST, KWIN_EFFECTS_PATH, KWIN_EFFECTS_IFACE)
    {
        let _: Result<(), _> = effects.call("unloadEffect", &(effect,));
    }
}

fn set_kwin_effect(conn: &zbus::blocking::Connection, effect: &str, enabled: bool) {
    if enabled {
        load_kwin_effect(conn, effect);
    } else {
        unload_kwin_effect(conn, effect);
    }
}

fn apply_editor_kwin_effects_on(
    conn: &zbus::blocking::Connection,
    cfg: &plasma_mobile::appconfig::EditorConfig,
) {
    for (effect, enabled) in [
        ("wobblywindows", cfg.kwin_wobbly_windows),
        ("magiclamp", cfg.kwin_magic_lamp),
        ("blur", cfg.kwin_blur),
        ("diminactive", cfg.kwin_dim_inactive),
        ("translucency", cfg.kwin_translucency),
        ("cube", cfg.kwin_cube),
    ] {
        set_kwin_effect(conn, effect, enabled);
    }
}

/// Applies optional KWin effects configured under `[Editor]` in `plasmamobilerc`
/// (only active inside the mobile session where `manage_windows()` is true).
pub fn apply_editor_kwin_effects(cfg: plasma_mobile::appconfig::EditorConfig) {
    if !manage_windows() {
        return;
    }
    thread::spawn(move || {
        if let Ok(conn) = zbus::blocking::Connection::session() {
            apply_editor_kwin_effects_on(&conn, &cfg);
        }
    });
}

fn reconfigure_kwin(conn: &zbus::blocking::Connection) {
    if let Ok(kwin) = zbus::blocking::Proxy::new(conn, KWIN_DEST, "/KWin", KWIN_DEST) {
        let _: Result<(), _> = kwin.call("reconfigure", &());
    }
}

fn vk_set_property(conn: &zbus::blocking::Connection, prop: &str, value: bool) {
    if let Ok(props) =
        zbus::blocking::Proxy::new(conn, KWIN_DEST, KWIN_VK_PATH, DBUS_PROPS_IFACE)
    {
        let _: Result<(), _> =
            props.call("Set", &(KWIN_VK_IFACE, prop, zbus::zvariant::Value::from(value)));
    }
}

fn vk_get_property(conn: &zbus::blocking::Connection, prop: &str) -> Option<bool> {
    let props =
        zbus::blocking::Proxy::new(conn, KWIN_DEST, KWIN_VK_PATH, DBUS_PROPS_IFACE).ok()?;
    let val: zbus::zvariant::OwnedValue = props.call("Get", &(KWIN_VK_IFACE, prop)).ok()?;
    bool::try_from(val).ok()
}

/// Window management policy ("this KWin session is the mobile shell"): apps get no
/// frame and fill the screen below the status bar, the shell stays underneath and a
/// swipe from the bottom edge returns to it. Only enabled for the nested/real
/// mobile session (`PLASMA_MOBILE_DE=1`), never on a normal desktop.
pub fn manage_windows() -> bool {
    std::env::var("PLASMA_MOBILE_DE")
        .map(|v| v == "1")
        .unwrap_or(false)
}

/// Shared JS predicate helpers for KWin scripts.
const JS_WINDOW_PREDICATES: &str = r#"
var OVERLAY = "Plasma Mobile Overlay";
var NAVBAR = "Plasma Mobile Navigation";
var KEYBOARD = "Plasma Mobile Keyboard";
function isOverlay(w) { return w && w.pid === ourPid && String(w.caption) === OVERLAY; }
function isNav(w) { return w && w.pid === ourPid && String(w.caption) === NAVBAR; }
function isKeyboard(w) { return w && w.pid === ourPid && String(w.caption) === KEYBOARD; }
function isShell(w) { return w && w.pid === ourPid && !isOverlay(w) && !isNav(w) && !isKeyboard(w); }
function isInitialStart(w) {
    if (!w) return false;
    var cap = String(w.caption || "");
    var cls = String(w.resourceClass || "").toLowerCase();
    var dfn = String(w.desktopFileName || "").toLowerCase();
    return cap === "Initial Start"
        || cls.indexOf("initial-start") >= 0
        || cls.indexOf("initialstart") >= 0
        || dfn.indexOf("initial-start") >= 0
        || dfn.indexOf("initialstart") >= 0;
}
function isExternalApp(w) {
    return w
        && w.pid !== ourPid
        && !isInitialStart(w)
        && !w.desktopWindow
        && !w.dock
        && !w.notification
        && !w.onScreenDisplay
        && !w.criticalNotification;
}
"#;

fn monitor_script() -> String {
    let pid = std::process::id();
    let manage = manage_windows();
    // "Docked Mode" (convergence): applications keep normal desktop windows.
    let docked = crate::shellbackend::flag("convergenceModeEnabled", false);
    // "Auto Hide Panels": apps use the whole screen, the status bar is pulled in on demand.
    let autohide = crate::shellbackend::flag("autoHidePanelsEnabled", false);
    let top = plasma_mobile::appconfig::statusbar_height().round() as i32;
    let nav = plasma_mobile::appconfig::editor_config().navbar_height;
    format!(
        r#"
var ourPid = {pid};
var manage = {manage};
var docked = {docked};
var autohide = {autohide};
var TOP = autohide ? 0 : {top};
// Bottom strip kept free for the navigation bar (not in docked mode, which uses normal windows).
var NAV = {nav};
workspace._rustmaDocked = docked;
workspace._rustmaTop = TOP;
workspace._rustmaNav = NAV;
function dbg(m) {{ callDBus("{SERVICE}", "{PATH}", "{SERVICE}", "Log", String(m)); }}
{JS_WINDOW_PREDICATES}
var lastFocus = null;
function applyGeometry(w, tx, ty, tw, th, forcePos) {{
    if (!w || w.deleted || w._fitting) return;
    var isShellChrome = isOverlay(w) || isNav(w) || isKeyboard(w);
    if (!isShellChrome && !forcePos) {{
        var now = Date.now();
        var targetKey = tx + "," + ty + "," + tw + "," + th;
        if (w._lastFitTarget !== targetKey) {{
            w._lastFitTarget = targetKey;
            w._fitTries = 0;
            w._fitBlockedUntil = 0;
        }}
        if (w._fitBlockedUntil && now < w._fitBlockedUntil) {{
            return;
        }}
        if (w._fitBurstStart && (now - w._fitBurstStart) > 1200) {{
            w._fitBurstCount = 0;
            w._fitBurstStart = now;
        }} else if (!w._fitBurstStart) {{
            w._fitBurstStart = now;
            w._fitBurstCount = 0;
        }}
        if (w._fitLastMs && (now - w._fitLastMs) > 1500) {{
            w._fitTries = 0;
        }}
        w._fitTries = (w._fitTries || 0) + 1;
        w._fitBurstCount = (w._fitBurstCount || 0) + 1;
        w._fitLastMs = now;
        if (w._fitTries > 6 || w._fitBurstCount > 12) {{
            w._fitBlockedUntil = now + 2000;
            dbg("fit cooldown " + w.caption + " tries=" + w._fitTries + " burst=" + w._fitBurstCount);
            return;
        }}
    }}
    w._fitting = true;
    try {{
        w.frameGeometry = {{ x: tx, y: ty, width: tw, height: th }};
    }} finally {{
        w._fitting = false;
    }}
}}
function fit(w) {{
    if (!manage || !w || w.deleted || w._fitting) return;
    var curDocked = !!workspace._rustmaDocked;
    var curTop = workspace._rustmaTop !== undefined ? workspace._rustmaTop : TOP;
    var curNav = workspace._rustmaNav !== undefined ? workspace._rustmaNav : NAV;
    var isShellChrome = isOverlay(w) || isNav(w) || isKeyboard(w);
    if (isInitialStart(w)) {{
        var ia = workspace.clientArea(3, w);
        var ig = w.frameGeometry;
        if (ig.x !== ia.x || ig.y !== ia.y || ig.width !== ia.width || ig.height !== ia.height) {{
            applyGeometry(w, ia.x, ia.y, ia.width, ia.height, true);
        }}
        return;
    }}
    if (isOverlay(w)) {{
        // the overlay window sizes its own height; only pin it to the top-left, full width
        var oa = workspace.clientArea(3, w);
        var og = w.frameGeometry;
        if (og.x !== oa.x || og.y !== oa.y || og.width !== oa.width) {{
            applyGeometry(w, oa.x, oa.y, oa.width, og.height, true);
        }}
        return;
    }}
    if (isKeyboard(w)) {{
        // pinned flush to the bottom edge, full width; it sizes its own height
        var ka = workspace.clientArea(3, w);
        var kg = w.frameGeometry;
        var ky = ka.y + ka.height - kg.height;
        if (kg.x !== ka.x || kg.y !== ky || kg.width !== ka.width) {{
            applyGeometry(w, ka.x, ky, ka.width, kg.height, true);
        }}
        return;
    }}
    if (isNav(w)) {{
        // pinned to the bottom edge, full width; it sizes its own height
        var na = workspace.clientArea(3, w);
        var ng = w.frameGeometry;
        var ny = na.y + na.height - ng.height;
        if (ng.x !== na.x || ng.y !== ny || ng.width !== na.width) {{
            applyGeometry(w, na.x, ny, na.width, ng.height, true);
        }}
        return;
    }}
    var shell = isShell(w);
    if (!shell && curDocked) return;
    if (!shell && !(w.normalWindow && !w.skipTaskbar)) return;
    var a = workspace.clientArea(2, w);
    var top = shell ? 0 : curTop;
    var bottom = shell ? 0 : curNav;
    var g = w.frameGeometry;
    var tx = a.x;
    var ty = a.y + top;
    var tw = a.width;
    var th = a.height - top - bottom;
    var moved = (g.x !== tx || g.y !== ty);
    if (!isShellChrome && !moved && w._fitBlockedUntil && Date.now() < w._fitBlockedUntil) return;
    if (moved || g.width !== tw || g.height !== th) {{
        applyGeometry(w, tx, ty, tw, th, moved);
        dbg("fit " + w.caption + " -> " + w.frameGeometry.x + "," + w.frameGeometry.y + " " + w.frameGeometry.width + "x" + w.frameGeometry.height);
    }}
}}
function applyPolicy(w) {{
    if (!manage || !w || w.deleted) return;
    var curDocked = !!workspace._rustmaDocked;
    try {{
        dbg("policy " + w.caption + " normal=" + w.normalWindow + " skip=" + w.skipTaskbar + " shell=" + isShell(w) + " nb=" + w.noBorder + " docked=" + curDocked);
        if (isInitialStart(w)) {{
            if (!w.noBorder) w.noBorder = true;
            if (w.keepAbove) w.keepAbove = false;
            w.skipTaskbar = true;
            fit(w);
        }} else if (isOverlay(w) || isNav(w) || isKeyboard(w)) {{
            if (!w.noBorder) w.noBorder = true;
            if (!w.keepAbove) w.keepAbove = true;
            w.skipTaskbar = true;
            w.skipSwitcher = true;
            w.skipPager = true;
            fit(w);
        }} else if (isShell(w)) {{
            if (!w.noBorder) w.noBorder = true;
            if (!w.keepBelow) w.keepBelow = true;
            fit(w);
        }} else if (w.normalWindow && !w.skipTaskbar) {{
            if (curDocked) {{
                if (w.noBorder) w.noBorder = false;
            }} else {{
                if (!w.noBorder) w.noBorder = true;
                fit(w);
            }}
        }}
    }} catch (e) {{
        dbg("policy error: " + e);
    }}
}}
function setup(w) {{
    if (!manage || !w) return;
    w._fitBlockedUntil = 0;
    applyPolicy(w);
    if (w._policySetup) return;
    w._policySetup = true;
    // The window type / size is often only final after the first commits.
    function onGeomChanged() {{
        if (!w || w.deleted || w._fitting || w.minimized) return;
        applyPolicy(w);
    }}
    function cancelMoveInMobileMode() {{
        if (!w || w.deleted || w.minimized) return;
        if (workspace._rustmaDocked) return;
        if (isExternalApp(w) && w.normalWindow && !w.skipTaskbar) {{
            try {{ if (w.finishInteractiveMoveResize) w.finishInteractiveMoveResize(); }} catch (e) {{}}
            w._fitBlockedUntil = 0;
            applyPolicy(w);
        }}
    }}
    w.frameGeometryChanged.connect(onGeomChanged);
    if (w.bufferGeometryChanged) w.bufferGeometryChanged.connect(onGeomChanged);
    if (w.clientGeometryChanged) w.clientGeometryChanged.connect(onGeomChanged);
    if (w.interactiveMoveResizeStarted) w.interactiveMoveResizeStarted.connect(cancelMoveInMobileMode);
    if (w.interactiveMoveResizeStepped) w.interactiveMoveResizeStepped.connect(cancelMoveInMobileMode);
    if (w.interactiveMoveResizeFinished) w.interactiveMoveResizeFinished.connect(cancelMoveInMobileMode);
    if (w.moveResizedChanged) w.moveResizedChanged.connect(cancelMoveInMobileMode);
    w.captionChanged.connect(function () {{
        if (!w || w.deleted) return;
        applyPolicy(w);
    }});
}}
function goHome() {{
    var wins = workspace.windowList();
    var shell = null;
    for (var i = 0; i < wins.length; i++) {{
        var w = wins[i];
        if (!w) continue;
        if (w.pid === ourPid) {{ if (isShell(w)) shell = w; continue; }}
        if (isExternalApp(w)) {{
            try {{ w.keepAbove = false; }} catch (e) {{}}
            try {{ w.minimized = true; }} catch (e) {{}}
        }}
    }}
    if (shell) {{
        try {{ workspace.activeWindow = shell; }} catch (e) {{}}
    }}
}}
if (manage) {{
    try {{ registerScreenEdge(4, goHome); }} catch (e) {{}}
    try {{ registerTouchScreenEdge(4, goHome); }} catch (e) {{}}
}}
function interesting(w) {{
    return w && w.normalWindow && !w.skipTaskbar && w.pid !== ourPid && !isInitialStart(w);
}}
function snapshot() {{
    var list = [];
    var wins = workspace.windowList();
    for (var i = 0; i < wins.length; i++) {{
        var w = wins[i];
        if (!interesting(w)) continue;
        list.push({{
            id: String(w.internalId),
            title: String(w.caption),
            app: String(w.desktopFileName),
            cls: String(w.resourceClass),
            active: w === workspace.activeWindow,
            min: w.minimized
        }});
    }}
    callDBus("{SERVICE}", "{PATH}", "{SERVICE}", "Update", JSON.stringify(list));
}}
function watch(w) {{
    if (!interesting(w)) return;
    w.captionChanged.connect(snapshot);
    w.minimizedChanged.connect(snapshot);
}}
var existing = workspace.windowList();
for (var i = 0; i < existing.length; i++) {{ watch(existing[i]); setup(existing[i]); }}
workspace.windowAdded.connect(function (w) {{ dbg("added " + w.caption); setup(w); watch(w); snapshot(); }});
workspace.windowRemoved.connect(function () {{
    var wins = workspace.windowList();
    var shell = null;
    var anyVisible = false;
    for (var i = 0; i < wins.length; i++) {{
        var w = wins[i];
        if (!w) continue;
        if (isShell(w)) {{ shell = w; continue; }}
        if (isExternalApp(w) && !w.minimized) {{
            anyVisible = true;
        }}
    }}
    if (!anyVisible && shell) {{
        try {{ workspace.activeWindow = shell; }} catch (e) {{}}
    }}
    snapshot();
}});
workspace.windowActivated.connect(function (w) {{
    if (w && !isKeyboard(w) && !isNav(w) && !isOverlay(w)) {{
        lastFocus = w;
    }}
    applyPolicy(w);
    if (isKeyboard(w) && lastFocus && !lastFocus.deleted && !lastFocus.minimized) {{
        try {{ workspace.activeWindow = lastFocus; }} catch (e) {{}}
    }}
    snapshot();
}});
snapshot();
"#
    )
}

/// Re-reads the shell flags (docked mode, auto-hide panels) and reloads the KWin policy script.
pub fn reload_policy() {
    thread::spawn(|| {
        if !run_kwin_script(SCRIPT_NAME, &monitor_script()) {
            eprintln!("Could not reload the KWin window policy");
        }
    });
}

/// Ensures KWin animations are not globally disabled inside an isolated nested
/// session (`RUSTMA_KWIN_ISOLATED_CONFIG=1`). Never touches host `~/.config/kdeglobals`.
fn ensure_kwin_animations_enabled(conn: &zbus::blocking::Connection) {
    if std::env::var_os("RUSTMA_KWIN_ISOLATED_CONFIG").is_none() {
        return;
    }
    let kdeglobals = plasma_mobile::appconfig::config_dir().join("kdeglobals");
    let disabled = fs::read_to_string(&kdeglobals)
        .ok()
        .and_then(|text| {
            let mut in_kde = false;
            for line in text.lines() {
                let t = line.trim();
                if t.starts_with('[') && t.ends_with(']') {
                    in_kde = t == "[KDE]";
                } else if in_kde {
                    if let Some(val) = t.strip_prefix("AnimationDurationFactor=") {
                        return val.trim().parse::<f32>().ok().map(|v| v <= 0.0);
                    }
                }
            }
            None
        })
        .unwrap_or(false);
    if disabled {
        let _ = Command::new("kwriteconfig6")
            .args([
                "--file",
                "kdeglobals",
                "--group",
                "KDE",
                "--key",
                "AnimationDurationFactor",
                "1",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        reconfigure_kwin(conn);
    }
}

/// Starts the recents D-Bus service and KWin window policy without a wake closure.
/// Safe to call early (e.g. before Initial Start); a subsequent `start_with_wake`
/// seamlessly attaches the UI subscriber and wake callback to the running service.
pub fn start() -> Recents {
    start_with_wake(Arc::new(|| {}))
}

/// Starts (or re-subscribes to) the recents D-Bus service and KWin window policy,
/// invoking `wake` whenever the window list or any cached thumbnail changes.
pub fn start_with_wake(wake: WakeCallback) -> Recents {
    let (tx, rx) = mpsc::channel();
    if let Ok(mut slot) = wake_slot().lock() {
        *slot = Some(wake);
    }
    if let Ok(mut sub) = subscriber_slot().lock() {
        *sub = Some(tx);
    }

    if STARTED.swap(true, Ordering::SeqCst) {
        // Already running (e.g. started before Initial Start): deliver cached state now.
        let cached = latest().lock().map(|l| l.clone()).unwrap_or_default();
        if let Ok(guard) = subscriber_slot().lock() {
            if let Some(tx) = guard.as_ref() {
                let _ = tx.send(cached);
            }
        }
        notify_wake();
        return Recents { updates: rx };
    }

    // Keep a fresh thumbnail of whatever application is in front (async, off UI thread).
    // Wakes promptly (~350ms after KWin fits a newly opened/activated window) so previews
    // are always full-screen and sharp, with a slow 2.5s periodic refresh while visible.
    let (tw_tx, tw_rx) = mpsc::channel::<()>();
    if let Ok(mut slot) = thumb_wake_tx().lock() {
        *slot = Some(tw_tx);
    }
    thread::spawn(move || {
        ensure_desktop_entry();
        loop {
            match tw_rx.recv_timeout(Duration::from_millis(2500)) {
                Ok(()) => {
                    // Wait briefly for KWin's fit() policy and the app's first frame to settle.
                    thread::sleep(Duration::from_millis(380));
                    while tw_rx.try_recv().is_ok() {}
                }
                Err(_) => {}
            }
            let visible: Vec<String> = latest()
                .lock()
                .map(|l| {
                    l.iter()
                        .filter(|w| !w.minimized)
                        .map(|w| w.id.clone())
                        .collect()
                })
                .unwrap_or_default();
            for id in visible {
                refresh_thumbnail(&id);
            }
        }
    });

    let (ready_tx, ready_rx) = mpsc::channel::<()>();
    thread::spawn(move || {
        let connection = zbus::blocking::ConnectionBuilder::session()
            .and_then(|b| b.name(SERVICE))
            .and_then(|b| b.serve_at(PATH, Service))
            .and_then(|b| b.build());
        match connection {
            Ok(connection) => {
                if !run_kwin_script(SCRIPT_NAME, &monitor_script()) {
                    eprintln!("Recent apps: could not load the KWin script (is KWin running?)");
                }
                if manage_windows() {
                    ensure_kwin_animations_enabled(&connection);
                    // Open/close, minimize/unminimize, and window-switch animations (KWin 6 effect IDs).
                    for effect in [
                        "scale",
                        "squash",
                        "fade",
                        "fadingpopups",
                        "slidingpopups",
                        "maximize",
                        "slide",
                    ] {
                        load_kwin_effect(&connection, effect);
                    }
                    // Apply optional KWin effects persisted by rustma-editor in [Editor].
                    apply_editor_kwin_effects_on(
                        &connection,
                        &plasma_mobile::appconfig::editor_config(),
                    );
                    // Enable KWin's virtual keyboard ONLY inside our isolated DE session
                    // so `plasma-mobile-keyboard` (--inputmethod) activates automatically.
                    vk_set_property(&connection, "enabled", true);
                }
                let _ = ready_tx.send(());
                loop {
                    thread::sleep(Duration::from_secs(3600));
                }
            }
            Err(error) => {
                eprintln!("Recent apps service not started: {error}");
                let _ = ready_tx.send(());
            }
        }
    });

    // Wait briefly so the KWin policy is already active before subsequent windows map.
    if manage_windows() {
        let _ = ready_rx.recv_timeout(Duration::from_millis(500));
    }

    Recents { updates: rx }
}

fn js_string(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "\"\"".to_owned())
}

fn run_action(source: String) {
    thread::spawn(move || {
        let name = format!("plasma-mobile-rust-action-{}", std::process::id());
        run_kwin_script(&name, &source);
        thread::sleep(Duration::from_secs(2));
        if let Ok(conn) = zbus::blocking::Connection::session() {
            unload_kwin_script(&conn, &name);
        }
    });
}

/// Minimises every external application window immediately (including dialogs/utility/secondary
/// windows, clearing `keepAbove`). Thumbnails are captured asynchronously in the background
/// while windows are active/unminimized so `go_home()` never stalls on `ScreenShot2`.
pub fn go_home() {
    thread::spawn(|| {
        let pid = std::process::id();
        let name = format!("plasma-mobile-rust-home-{pid}");
        run_kwin_script(
            &name,
            &format!(
                r#"
var ourPid = {pid};
{JS_WINDOW_PREDICATES}
var wins = workspace.windowList();
var shell = null;
for (var i = 0; i < wins.length; i++) {{
    var w = wins[i];
    if (!w) continue;
    if (w.pid === ourPid) {{ if (isShell(w)) shell = w; continue; }}
    if (isExternalApp(w)) {{
        try {{ w.keepAbove = false; }} catch (e) {{}}
        try {{ w.minimized = true; }} catch (e) {{}}
    }}
}}
if (shell) {{
    try {{ workspace.activeWindow = shell; }} catch (e) {{}}
}}
"#
            ),
        );
        thread::sleep(Duration::from_secs(2));
        if let Ok(conn) = zbus::blocking::Connection::session() {
            unload_kwin_script(&conn, &name);
        }
    });
}

pub fn activate(id: &str) {
    run_action(format!(
        r#"
var wins = workspace.windowList();
for (var i = 0; i < wins.length; i++) {{
    if (String(wins[i].internalId) === {id}) {{
        wins[i].minimized = false;
        workspace.activeWindow = wins[i];
    }}
}}
"#,
        id = js_string(id)
    ));
}

#[allow(dead_code)]
pub fn close(id: &str) {
    close_many(&[id.to_owned()]);
}

/// Closes a set of KWin windows (e.g. all windows grouped under one app card).
pub fn close_many(ids: &[String]) {
    if ids.is_empty() {
        return;
    }
    let pid = std::process::id();
    let ids_json = serde_json::to_string(ids).unwrap_or_else(|_| "[]".to_owned());
    run_action(format!(
        r#"
var ourPid = {pid};
var targetIds = {ids_json};
{JS_WINDOW_PREDICATES}
function isTarget(w) {{
    var wid = String(w.internalId);
    for (var i = 0; i < targetIds.length; i++) {{
        if (targetIds[i] === wid) return true;
    }}
    return false;
}}
var wins = workspace.windowList();
var targets = [];
var shell = null;
for (var i = 0; i < wins.length; i++) {{
    var w = wins[i];
    if (!w) continue;
    if (isShell(w)) shell = w;
    if (isTarget(w)) targets.push(w);
}}
for (var t = 0; t < targets.length; t++) {{
    var target = targets[t];
    for (var j = 0; j < wins.length; j++) {{
        var c = wins[j];
        if (c && c !== target && c.transientFor === target) {{
            try {{ c.keepAbove = false; }} catch (e) {{}}
            try {{ c.minimized = true; }} catch (e) {{}}
            try {{ c.closeWindow(); }} catch (e) {{}}
        }}
    }}
    try {{ target.keepAbove = false; }} catch (e) {{}}
    try {{ target.minimized = true; }} catch (e) {{}}
    try {{ target.closeWindow(); }} catch (e) {{}}
}}
var anyVisible = false;
for (var k = 0; k < wins.length; k++) {{
    var u = wins[k];
    if (u && !isTarget(u) && isExternalApp(u) && !u.minimized) {{
        anyVisible = true;
    }}
}}
if (!anyVisible && shell) {{
    try {{ workspace.activeWindow = shell; }} catch (e) {{}}
}}
"#
    ));
}

pub fn close_all() {
    let pid = std::process::id();
    run_action(format!(
        r#"
var ourPid = {pid};
{JS_WINDOW_PREDICATES}
var wins = workspace.windowList();
var shell = null;
for (var i = 0; i < wins.length; i++) {{
    var w = wins[i];
    if (!w) continue;
    if (isShell(w)) {{ shell = w; continue; }}
    if (isExternalApp(w)) {{
        for (var j = 0; j < wins.length; j++) {{
            var c = wins[j];
            if (c && c !== w && c.transientFor === w) {{
                try {{ c.keepAbove = false; }} catch (e) {{}}
                try {{ c.minimized = true; }} catch (e) {{}}
                try {{ c.closeWindow(); }} catch (e) {{}}
            }}
        }}
        try {{ w.keepAbove = false; }} catch (e) {{}}
        try {{ w.minimized = true; }} catch (e) {{}}
        try {{ w.closeWindow(); }} catch (e) {{}}
    }}
}}
if (shell) {{
    try {{ workspace.activeWindow = shell; }} catch (e) {{}}
}}
"#
    ));
}

/// Requests KWin's session-local virtual keyboard (`plasma-mobile-keyboard`) to show or hide.
/// Safe no-op outside the Rustma DE session (`PLASMA_MOBILE_DE=1`).
pub fn set_virtual_keyboard_active(active: bool) {
    if !manage_windows() {
        return;
    }
    thread::spawn(move || {
        if let Ok(conn) = zbus::blocking::Connection::session() {
            if active {
                vk_set_property(&conn, "enabled", true);
            }
            vk_set_property(&conn, "active", active);
        }
    });
}

/// Toggles KWin's session-local virtual keyboard visibility (used by the NavBar button).
#[allow(dead_code)]
pub fn toggle_virtual_keyboard() {
    if !manage_windows() {
        return;
    }
    thread::spawn(|| {
        if let Ok(conn) = zbus::blocking::Connection::session() {
            let currently_active = vk_get_property(&conn, "active").unwrap_or(false);
            let next = !currently_active;
            if next {
                vk_set_property(&conn, "enabled", true);
            }
            vk_set_property(&conn, "active", next);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_rustma_settings_and_apps_by_exec_and_class() {
        let settings = WindowInfo {
            id: "1".into(),
            title: "Settings".into(),
            app: String::new(),
            resource_class: "plasma-settings".into(),
            active: true,
            minimized: false,
        };
        assert!(window_matches_app(
            &settings,
            "org.rustma.settings.desktop",
            "plasma-settings",
            ""
        ));
        assert!(!window_matches_app(
            &settings,
            "org.rustma.kcalc.desktop",
            "rustma-kcalc",
            ""
        ));

        let calc = WindowInfo {
            id: "2".into(),
            title: "RustCalc".into(),
            app: "rustma-kcalc".into(),
            resource_class: "rustma-kcalc".into(),
            active: false,
            minimized: true,
        };
        assert!(window_matches_app(
            &calc,
            "org.rustma.kcalc.desktop",
            "rustma-kcalc",
            ""
        ));
    }
}
