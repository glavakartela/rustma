// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Recent apps backend.
//!
//! Window information comes from KWin: a small KWin script (loaded through
//! `org.kde.kwin.Scripting`) watches the window list and pushes it as JSON to
//! the D-Bus service exported here. Actions (activate / close) are sent back
//! by loading one-shot KWin scripts. Requires KWin (Wayland or X11) on the
//! session bus; without it the list simply stays empty.

use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;

const SERVICE: &str = "org.plasma.mobile.rust.Recents";
const PATH: &str = "/Recents";
const SCRIPT_NAME: &str = "plasma-mobile-rust-recents";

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

/// Last window list pushed by the KWin script.
fn latest() -> &'static Mutex<Vec<WindowInfo>> {
    static LATEST: OnceLock<Mutex<Vec<WindowInfo>>> = OnceLock::new();
    LATEST.get_or_init(|| Mutex::new(Vec::new()))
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
    thumbs().lock().ok()?.get(id).map(|t| (t.width, t.height, t.rgba.clone()))
}

fn capture_window(id: &str) -> Option<Thumb> {
    use std::os::fd::{FromRawFd, OwnedFd};
    let mut fds = [0i32; 2];
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        return None;
    }
    let (read_end, write_end) = unsafe { (std::fs::File::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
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
    options.insert("native-resolution", false.into());
    let reply = connection.call_method(
        Some("org.kde.KWin"),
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
    let (width, height, stride, format) = (number("width")?, number("height")?, number("stride")?, number("format")?);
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
            let (r, g, b) = if swap { (px[2], px[1], px[0]) } else { (px[0], px[1], px[2]) };
            rgba.extend_from_slice(&[r, g, b, if opaque { 255 } else { px[3] }]);
        }
    }
    Some(Thumb { width, height, rgba })
}

fn refresh_thumbnail(id: &str) {
    if let Some(thumb) = capture_window(id) {
        if let Ok(mut map) = thumbs().lock() {
            map.insert(id.to_owned(), thumb);
            THUMB_VERSION.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// The ScreenShot2 interface only answers to programs whose desktop file asks for it.
fn ensure_desktop_entry() {
    let Ok(exe) = std::env::current_exe() else { return };
    let Some(home) = std::env::var_os("HOME") else { return };
    let dir = PathBuf::from(home).join(".local/share/applications");
    let path = dir.join("org.plasma.mobile.rust.desktop");
    let exe = exe.to_string_lossy();
    let content = format!(
        "[Desktop Entry]\nType=Application\nName=Plasma Mobile (Rust shell)\nIcon=start-here-kde-plasma\nExec={exe}\nX-KDE-ExecutablePath={exe}\nNoDisplay=true\nX-KDE-DBUS-Restricted-Interfaces=org.kde.KWin.ScreenShot2\n"
    );
    if fs::read_to_string(&path).map(|old| old == content).unwrap_or(false) {
        return;
    }
    let _ = fs::create_dir_all(&dir);
    if fs::write(&path, content).is_ok() {
        let _ = Command::new("kbuildsycoca6").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
        eprintln!("Installed {}; restart the session once so KWin allows window thumbnails.", path.display());
    }
}

struct Service {
    tx: Sender<Vec<WindowInfo>>,
}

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
                    active: entry.get("active").and_then(|v| v.as_bool()).unwrap_or(false),
                    minimized: entry.get("min").and_then(|v| v.as_bool()).unwrap_or(false),
                })
            })
            .collect::<Vec<_>>();
        if let Ok(mut map) = thumbs().lock() {
            map.retain(|id, _| windows.iter().any(|w| &w.id == id));
        }
        if let Ok(mut last) = latest().lock() {
            *last = windows.clone();
        }
        let _ = self.tx.send(windows);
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

fn busctl(args: &[&str]) -> Option<String> {
    let output = Command::new("busctl")
        .arg("--user")
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Loads and runs a KWin script from source. Returns once it was started.
fn run_kwin_script(name: &str, source: &str) -> bool {
    let path = runtime_dir().join(format!("{name}.js"));
    if fs::write(&path, source).is_err() {
        return false;
    }
    let path = path.to_string_lossy().into_owned();
    // Make sure an older instance with the same name is gone.
    let _ = busctl(&["call", "org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting", "unloadScript", "s", name]);
    let Some(reply) = busctl(&["call", "org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting", "loadScript", "ss", &path, name])
    else {
        return false;
    };
    // Reply looks like: "i 12"
    let Some(id) = reply.split_whitespace().nth(1).and_then(|v| v.parse::<i32>().ok()) else {
        return false;
    };
    for script_path in [format!("/Scripting/Script{id}"), format!("/{id}")] {
        if busctl(&["call", "org.kde.KWin", &script_path, "org.kde.kwin.Script", "run"]).is_some() {
            return true;
        }
    }
    false
}

/// Window management policy ("this KWin session is the mobile shell"): apps get no
/// frame and fill the screen below the status bar, the shell stays underneath and a
/// swipe from the bottom edge returns to it. Only enabled for the nested/real
/// mobile session (`PLASMA_MOBILE_DE=1`), never on a normal desktop.
pub fn manage_windows() -> bool {
    std::env::var("PLASMA_MOBILE_DE").map(|v| v == "1").unwrap_or(false)
}

fn monitor_script() -> String {
    let pid = std::process::id();
    let manage = manage_windows();
    // "Docked Mode" (convergence): applications keep normal desktop windows.
    let docked = crate::shellbackend::flag("convergenceModeEnabled", false);
    // "Auto Hide Panels": apps use the whole screen, the status bar is pulled in on demand.
    let autohide = crate::shellbackend::flag("autoHidePanelsEnabled", false);
    let top = plasma_mobile::appconfig::statusbar_height().round() as i32;
    format!(
        r#"
var ourPid = {pid};
var manage = {manage};
var docked = {docked};
var autohide = {autohide};
var TOP = autohide ? 0 : {top};
// Bottom strip kept free for the navigation bar (not in docked mode, which uses normal windows).
var NAV = 24;
function dbg(m) {{ callDBus("{SERVICE}", "{PATH}", "{SERVICE}", "Log", String(m)); }}
var OVERLAY = "Plasma Mobile Overlay";
var NAVBAR = "Plasma Mobile Navigation";
var KEYBOARD = "Plasma Mobile Keyboard";
var lastFocus = null;
function isOverlay(w) {{ return w && w.pid === ourPid && String(w.caption) === OVERLAY; }}
function isNav(w) {{ return w && w.pid === ourPid && String(w.caption) === NAVBAR; }}
function isKeyboard(w) {{ return w && w.pid === ourPid && String(w.caption) === KEYBOARD; }}
function isShell(w) {{ return w && w.pid === ourPid && !isOverlay(w) && !isNav(w) && !isKeyboard(w); }}
function fit(w) {{
    if (!manage || !w || w._fitting) return;
    if (isOverlay(w)) {{
        // the overlay window sizes its own height; only pin it to the top-left, full width
        var oa = workspace.clientArea(3, w);
        var og = w.frameGeometry;
        if (og.x !== oa.x || og.y !== oa.y || og.width !== oa.width) {{
            w._fitting = true;
            w.frameGeometry = {{ x: oa.x, y: oa.y, width: oa.width, height: og.height }};
            w._fitting = false;
        }}
        return;
    }}
    if (isKeyboard(w)) {{
        // pinned flush to the bottom edge, full width; it sizes its own height
        var ka = workspace.clientArea(3, w);
        var kg = w.frameGeometry;
        var ky = ka.y + ka.height - kg.height;
        if (kg.x !== ka.x || kg.y !== ky || kg.width !== ka.width) {{
            w._fitting = true;
            w.frameGeometry = {{ x: ka.x, y: ky, width: ka.width, height: kg.height }};
            w._fitting = false;
        }}
        return;
    }}
    if (isNav(w)) {{
        // pinned to the bottom edge, full width; it sizes its own height
        var na = workspace.clientArea(3, w);
        var ng = w.frameGeometry;
        var ny = na.y + na.height - ng.height;
        if (ng.x !== na.x || ng.y !== ny || ng.width !== na.width) {{
            w._fitting = true;
            w.frameGeometry = {{ x: na.x, y: ny, width: na.width, height: ng.height }};
            w._fitting = false;
        }}
        return;
    }}
    var shell = isShell(w);
    if (!shell && docked) return;
    if (!shell && !(w.normalWindow && !w.skipTaskbar)) return;
    var a = workspace.clientArea(2, w);
    var top = shell ? 0 : TOP;
    var bottom = shell ? 0 : NAV;
    var g = w.frameGeometry;
    if (g.x !== a.x || g.y !== a.y + top || g.width !== a.width || g.height !== a.height - top - bottom) {{
        w._fitting = true;
        w.frameGeometry = {{ x: a.x, y: a.y + top, width: a.width, height: a.height - top - bottom }};
        w._fitting = false;
        dbg("fit " + w.caption + " -> " + w.frameGeometry.x + "," + w.frameGeometry.y + " " + w.frameGeometry.width + "x" + w.frameGeometry.height);
    }}
}}
function applyPolicy(w) {{
    if (!manage || !w) return;
    try {{
        dbg("policy " + w.caption + " normal=" + w.normalWindow + " skip=" + w.skipTaskbar + " shell=" + isShell(w) + " nb=" + w.noBorder);
        if (isOverlay(w) || isNav(w) || isKeyboard(w)) {{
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
            if (docked) {{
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
    applyPolicy(w);
    // The window type / size is often only final after the first commits.
    w.frameGeometryChanged.connect(function () {{ applyPolicy(w); }});
    w.captionChanged.connect(function () {{ applyPolicy(w); }});
}}
function goHome() {{
    var wins = workspace.windowList();
    var shell = null;
    for (var i = 0; i < wins.length; i++) {{
        var w = wins[i];
        if (w.pid === ourPid) {{ if (isShell(w)) shell = w; continue; }}
        if (w.normalWindow && !w.skipTaskbar) w.minimized = true;
    }}
    if (shell) workspace.activeWindow = shell;
}}
if (manage) {{
    try {{ registerScreenEdge(4, goHome); }} catch (e) {{}}
    try {{ registerTouchScreenEdge(4, goHome); }} catch (e) {{}}
}}
function interesting(w) {{
    return w && w.normalWindow && !w.skipTaskbar && w.pid !== ourPid;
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
workspace.windowRemoved.connect(snapshot);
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
fn ensure_kwin_animations_enabled() {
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
        let _ = busctl(&["call", "org.kde.KWin", "/KWin", "org.kde.KWin", "reconfigure"]);
    }
}

pub fn start() -> Recents {
    let (tx, rx) = mpsc::channel();
    ensure_desktop_entry();

    // Keep a fresh thumbnail of whatever application is in front.
    thread::spawn(|| loop {
        thread::sleep(Duration::from_millis(2500));
        let visible: Vec<String> = latest()
            .lock()
            .map(|l| l.iter().filter(|w| !w.minimized).map(|w| w.id.clone()).collect())
            .unwrap_or_default();
        for id in visible {
            refresh_thumbnail(&id);
        }
    });

    thread::spawn(move || {
        let connection = zbus::blocking::ConnectionBuilder::session()
            .and_then(|b| b.name(SERVICE))
            .and_then(|b| b.serve_at(PATH, Service { tx }))
            .and_then(|b| b.build());
        match connection {
            Ok(_connection) => {
                // Give the bus a moment, then start the KWin side.
                thread::sleep(Duration::from_millis(300));
                if !run_kwin_script(SCRIPT_NAME, &monitor_script()) {
                    eprintln!("Recent apps: could not load the KWin script (is KWin running?)");
                }
                if manage_windows() {
                    ensure_kwin_animations_enabled();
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
                        let _ = busctl(&["call", "org.kde.KWin", "/Effects", "org.kde.kwin.Effects", "loadEffect", "s", effect]);
                    }
                    // Enable KWin's virtual keyboard ONLY inside our isolated DE session
                    // so `plasma-mobile-keyboard` (--inputmethod) activates automatically.
                    let _ = busctl(&[
                        "set-property",
                        "org.kde.KWin",
                        "/VirtualKeyboard",
                        "org.kde.kwin.VirtualKeyboard",
                        "enabled",
                        "b",
                        "true",
                    ]);
                }
                loop {
                    thread::sleep(Duration::from_secs(3600));
                }
            }
            Err(error) => eprintln!("Recent apps service not started: {error}"),
        }
    });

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
        let _ = busctl(&["call", "org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting", "unloadScript", "s", &name]);
    });
}

/// Minimises every application (like Plasma Mobile's "go home"), after taking fresh
/// thumbnails of what is on screen for the recent-apps view.
pub fn go_home() {
    thread::spawn(|| {
        let visible: Vec<String> = latest()
            .lock()
            .map(|l| l.iter().filter(|w| !w.minimized).map(|w| w.id.clone()).collect())
            .unwrap_or_default();
        for id in visible {
            refresh_thumbnail(&id);
        }
        let name = format!("plasma-mobile-rust-home-{}", std::process::id());
        run_kwin_script(
            &name,
            &format!(
                r#"
var wins = workspace.windowList();
var shell = null;
for (var i = 0; i < wins.length; i++) {{
    var w = wins[i];
    if (w.pid === {pid}) {{ if (String(w.caption).indexOf("Plasma Mobile Overlay") < 0 && String(w.caption).indexOf("Plasma Mobile Navigation") < 0 && String(w.caption).indexOf("Plasma Mobile Keyboard") < 0) shell = w; continue; }}
    if (w.normalWindow && !w.skipTaskbar) w.minimized = true;
}}
if (shell) workspace.activeWindow = shell;
"#,
                pid = std::process::id()
            ),
        );
        thread::sleep(Duration::from_secs(2));
        let _ = busctl(&["call", "org.kde.KWin", "/Scripting", "org.kde.kwin.Scripting", "unloadScript", "s", &name]);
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

pub fn close(id: &str) {
    run_action(format!(
        r#"
var wins = workspace.windowList();
for (var i = 0; i < wins.length; i++) {{
    if (String(wins[i].internalId) === {id}) {{
        wins[i].closeWindow();
    }}
}}
"#,
        id = js_string(id)
    ));
}

pub fn close_all() {
    let pid = std::process::id();
    run_action(format!(
        r#"
var wins = workspace.windowList();
for (var i = 0; i < wins.length; i++) {{
    var w = wins[i];
    if (w && w.normalWindow && !w.skipTaskbar && w.pid !== {pid}) {{
        w.closeWindow();
    }}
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
    let val = if active { "true" } else { "false" };
    thread::spawn(move || {
        if active {
            let _ = busctl(&[
                "set-property",
                "org.kde.KWin",
                "/VirtualKeyboard",
                "org.kde.kwin.VirtualKeyboard",
                "enabled",
                "b",
                "true",
            ]);
        }
        let _ = busctl(&[
            "set-property",
            "org.kde.KWin",
            "/VirtualKeyboard",
            "org.kde.kwin.VirtualKeyboard",
            "active",
            "b",
            val,
        ]);
    });
}

/// Toggles KWin's session-local virtual keyboard visibility (used by the NavBar button).
#[allow(dead_code)]
pub fn toggle_virtual_keyboard() {
    if !manage_windows() {
        return;
    }
    thread::spawn(|| {
        let currently_active = busctl(&[
            "get-property",
            "org.kde.KWin",
            "/VirtualKeyboard",
            "org.kde.kwin.VirtualKeyboard",
            "active",
        ])
        .map(|s| s.contains("true"))
        .unwrap_or(false);
        let next = if currently_active { "false" } else { "true" };
        if !currently_active {
            let _ = busctl(&[
                "set-property",
                "org.kde.KWin",
                "/VirtualKeyboard",
                "org.kde.kwin.VirtualKeyboard",
                "enabled",
                "b",
                "true",
            ]);
        }
        let _ = busctl(&[
            "set-property",
            "org.kde.KWin",
            "/VirtualKeyboard",
            "org.kde.kwin.VirtualKeyboard",
            "active",
            "b",
            next,
        ]);
    });
}
