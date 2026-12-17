// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Discovery of KCM plugins.
//!
//! KDE keeps the module metadata (name, icon, category, keywords, form factors)
//! inside the plugin itself: Qt >= 6.12 embeds it as CBOR in an ELF note called
//! `qt-project!`. We read it straight from the `.so` files, so no Qt/KDE libraries
//! are needed to build the module list.

use crate::cbor;
use crate::desktopfile::languages;
use serde_json::Value;
use std::collections::HashSet;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default)]
pub struct Plugin {
    pub id: String,
    pub name: String,
    pub description: String,
    pub icon: String,
    pub keywords: Vec<String>,
    pub parent_category: String,
    pub parent_category_v2: String,
    pub weight: i32,
    pub form_factors: Vec<String>,
    pub only_platforms: Vec<String>,
    pub hidden: bool,
    pub path: PathBuf,
}

fn plugin_roots() -> Vec<PathBuf> {
    if let Ok(paths) = std::env::var("QT_PLUGIN_PATH") {
        return paths
            .split(':')
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
            .collect();
    }
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(home) = std::env::var_os("HOME") {
        roots.push(PathBuf::from(home).join(".local/lib/qt6/plugins"));
    }
    for fixed in [
        "/usr/lib/qt6/plugins",
        "/usr/lib64/qt6/plugins",
        "/usr/lib/x86_64-linux-gnu/qt6/plugins",
        "/usr/lib/aarch64-linux-gnu/qt6/plugins",
        "/usr/local/lib/qt6/plugins",
    ] {
        roots.push(PathBuf::from(fixed));
    }
    roots
}

pub fn find_plugins() -> Vec<Plugin> {
    find_plugins_in_roots(&plugin_roots())
}

pub fn find_plugins_in_roots(roots: &[PathBuf]) -> Vec<Plugin> {
    let langs = languages();
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for root in roots {
        for sub in ["kcms", "plasma/kcms", "plasma/kcms/systemsettings"] {
            let Ok(entries) = std::fs::read_dir(root.join(sub)) else { continue };
            let mut files: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().map(|e| e == "so").unwrap_or(false))
                .collect();
            files.sort();
            for file in files {
                if let Some(plugin) = read_plugin(&file, &langs) {
                    if seen.insert(plugin.id.clone()) {
                        out.push(plugin);
                    }
                }
            }
        }
    }
    out
}

/// Built-in standalone Rustma module catalog so Settings works 100% natively
/// without KDE Plasma `.so` KCM plugins installed (e.g. standalone Arch Linux / ARM64).
pub fn standalone_catalog() -> Vec<Plugin> {
    let make = |id: &str,
                name: &str,
                description: &str,
                icon: &str,
                parent_category: &str,
                weight: i32,
                keywords: &[&str]|
     -> Plugin {
        Plugin {
            id: id.to_owned(),
            name: name.to_owned(),
            description: description.to_owned(),
            icon: icon.to_owned(),
            keywords: keywords.iter().map(|s| s.to_lowercase()).collect(),
            parent_category: parent_category.to_owned(),
            parent_category_v2: String::new(),
            weight,
            form_factors: vec![
                "handset".into(),
                "tablet".into(),
                "desktop".into(),
                "mediacenter".into(),
                "all".into(),
            ],
            only_platforms: Vec::new(),
            hidden: false,
            path: PathBuf::new(),
        }
    };

    vec![
        // ---- Networking
        make(
            "kcm_mobile_wifi",
            "Wi-Fi & Network",
            "Connect to wireless networks and manage saved Wi-Fi profiles",
            "network-wireless",
            "network",
            10,
            &["wifi", "wi-fi", "wireless", "wlan", "internet", "network", "ssid", "вайфай", "сеть"],
        ),
        make(
            "kcm_cellular_network",
            "Cellular",
            "Mobile data, SIM card status, carrier, and APN settings",
            "auth-sim",
            "network",
            20,
            &["cellular", "mobile data", "sim", "lte", "4g", "5g", "apn", "modem", "carrier", "сотовая"],
        ),
        make(
            "kcm_mobile_hotspot",
            "Hotspot",
            "Share internet connection via portable Wi-Fi hotspot",
            "network-wireless-hotspot",
            "network",
            30,
            &["hotspot", "tethering", "access point", "ap", "share", "точка доступа"],
        ),
        make(
            "kcm_mobile_wired",
            "Wired Network",
            "Ethernet interfaces and wired connection status",
            "network-wired",
            "network",
            40,
            &["wired", "ethernet", "lan", "cable", "проводная сеть"],
        ),
        // ---- Connected Devices
        make(
            "kcm_bluetooth",
            "Bluetooth",
            "Pair and connect wireless headphones, keyboards, and devices",
            "preferences-system-bluetooth",
            "hardware",
            10,
            &["bluetooth", "wireless", "pair", "headphones", "audio", "блютуз"],
        ),
        make(
            "kcm_mobile_power",
            "Power & Battery",
            "Battery health, power profiles, screen dimming, and suspend",
            "preferences-system-power-management",
            "hardware",
            20,
            &["power", "battery", "energy", "charging", "suspend", "sleep", "питание", "батарея"],
        ),
        make(
            "kcm_disks",
            "Storage",
            "Internal storage capacity, disk usage, and available space",
            "preferences-system-disks",
            "removable-storage",
            30,
            &["storage", "disks", "disk", "space", "internal", "partition", "память", "хранилище"],
        ),
        // ---- Input & Output
        make(
            "kcm_kscreen",
            "Display & Brightness",
            "Screen brightness, resolution, scaling, and orientation",
            "preferences-desktop-display",
            "display",
            10,
            &["display", "screen", "brightness", "monitor", "scale", "rotation", "экран", "яркость"],
        ),
        make(
            "kcm_nightlight",
            "Night Color",
            "Warm colour temperature at night to reduce eye strain",
            "redshift-status-on",
            "display",
            20,
            &["night", "nightlight", "blue light", "color temperature", "ночной режим"],
        ),
        make(
            "kcm_pulseaudio",
            "Sound",
            "Output volume, microphone level, and audio devices",
            "audio-volume-high",
            "audio-and-video",
            10,
            &["sound", "audio", "volume", "speaker", "microphone", "pulseaudio", "pipewire", "звук", "громкость"],
        ),
        make(
            "kcm_plasmakeyboard",
            "Keyboard & Input",
            "Virtual keyboard layouts, height, haptics, and navigation bar",
            "preferences-desktop-keyboard",
            "keyboard",
            10,
            &["keyboard", "input", "virtual keyboard", "layout", "typing", "haptics", "клавиатура", "ввод"],
        ),
        // ---- Appearance & Style
        make(
            "kcm_lookandfeel",
            "Appearance & Themes",
            "Switch themes, accent colours, and import KDE colour schemes",
            "preferences-desktop-color",
            "themes",
            10,
            &["appearance", "theme", "themes", "colors", "breeze", "dark", "light", "look and feel", "оформление", "темы"],
        ),
        make(
            "kcm_icons",
            "Icons",
            "Select system icon theme",
            "preferences-desktop-icons",
            "themes",
            20,
            &["icons", "icon theme", "breeze", "значки"],
        ),
        make(
            "kcm_fonts",
            "Fonts",
            "System font family and default text size",
            "preferences-desktop-font",
            "font",
            10,
            &["fonts", "font", "typography", "text size", "шрифты"],
        ),
        make(
            "kcm_animations",
            "Animations",
            "UI transition speed and motion smoothness",
            "preferences-desktop-effects",
            "appearance",
            40,
            &["animations", "motion", "speed", "transitions", "анимации"],
        ),
        // ---- Workspace
        make(
            "kcm_mobile_homescreen",
            "Homescreen",
            "Folio grid layout (4×6), columns, rows, and default launcher",
            "user-home",
            "workspace",
            10,
            &["homescreen", "folio", "halcyon", "grid", "columns", "rows", "launcher", "рабочий стол"],
        ),
        make(
            "kcm_notifications",
            "Notifications",
            "Do Not Disturb, banners, lock-screen alerts, and sounds",
            "preferences-desktop-notification",
            "workspace",
            20,
            &["notifications", "alerts", "dnd", "do not disturb", "popups", "уведомления"],
        ),
        // ---- Apps & Windows
        make(
            "kcm_componentchooser",
            "Default Applications",
            "Choose default browser, terminal, and file manager",
            "preferences-desktop-default-applications",
            "applications-defaults",
            10,
            &["default", "applications", "apps", "browser", "terminal", "file manager", "приложения"],
        ),
        // ---- Personalization
        make(
            "kcm_users",
            "Users",
            "Current user account details, groups, and login shell",
            "preferences-desktop-user",
            "personalization",
            10,
            &["users", "account", "profile", "user", "пользователи"],
        ),
        make(
            "kcm_feedback",
            "Feedback & Accounts",
            "Telemetry preferences and online account settings",
            "preferences-desktop-user-password",
            "personalization",
            20,
            &["feedback", "telemetry", "accounts", "privacy"],
        ),
        // ---- Security & Privacy
        make(
            "kcm_screenlocker",
            "Screen Locking",
            "Auto-lock timeout and lock on wake from suspend",
            "preferences-desktop-user-password",
            "security-privacy",
            10,
            &["screen", "lock", "locker", "security", "timeout", "блокировка"],
        ),
        // ---- Language & Time
        make(
            "kcm_clock",
            "Time & Date",
            "24-hour clock, NTP synchronization, and timezone",
            "preferences-system-time",
            "regionalsettings",
            10,
            &["time", "date", "clock", "timezone", "ntp", "время", "дата", "часы"],
        ),
        make(
            "kcm_regionandlang",
            "Region & Language",
            "System locale, language, and regional formats",
            "preferences-desktop-locale",
            "regionalsettings",
            20,
            &["region", "language", "locale", "formats", "язык", "регион"],
        ),
        // ---- System
        make(
            "kcm_mobile_info",
            "Info / About KDE",
            "System overview, hardware specifications, and software versions",
            "hwinfo",
            "system-administration",
            10,
            &["info", "about", "kde", "system", "hardware", "kernel", "cpu", "ram", "gpu", "о системе"],
        ),
        make(
            "kcm_autostart",
            "Autostart",
            "Manage applications launched automatically on login",
            "system-run",
            "system-administration",
            20,
            &["autostart", "startup", "boot", "login", "автозапуск"],
        ),
    ]
}

fn metadata_value(path: &Path) -> Option<Value> {
    let mut buf = Vec::new();
    File::open(path).ok()?.take(2 << 20).read_to_end(&mut buf).ok()?;
    let marker = b"qt-project!\0";
    let at = buf.windows(marker.len()).position(|w| w == marker)?;
    let desc = at + marker.len();
    for skip in [4usize, 0, 1, 2, 3, 5, 6, 8] {
        let mut pos = desc + skip;
        if let Some(value) = cbor::decode(&buf, &mut pos) {
            if value.get("4").map(Value::is_object).unwrap_or(false) {
                return Some(value);
            }
        }
    }
    None
}

fn string_of(map: &Value, key: &str, langs: &[String]) -> String {
    for lang in langs {
        if let Some(Value::String(s)) = map.get(format!("{key}[{lang}]")) {
            return s.clone();
        }
    }
    match map.get(key) {
        Some(Value::String(s)) => s.clone(),
        _ => String::new(),
    }
}

fn list_of(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::Array(a)) => a.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect(),
        Some(Value::String(s)) => s.split(',').map(|p| p.trim().to_owned()).filter(|p| !p.is_empty()).collect(),
        _ => Vec::new(),
    }
}

fn read_plugin(path: &Path, langs: &[String]) -> Option<Plugin> {
    let root = metadata_value(path)?;
    let md = root.get("4")?;
    let kplugin = md.get("KPlugin")?;
    let stem = path.file_stem()?.to_string_lossy().into_owned();
    let id = match kplugin.get("Id") {
        Some(Value::String(s)) if !s.is_empty() => s.clone(),
        _ => stem,
    };

    let mut keywords: Vec<String> = Vec::new();
    let mut add = |text: String| {
        keywords.extend(text.split(',').map(|k| k.trim().to_lowercase()).filter(|k| !k.is_empty()));
    };
    add(string_of(md, "X-KDE-Keywords", langs));
    add(string_of(md, "X-KDE-Keywords", &[]));

    Some(Plugin {
        id,
        name: string_of(kplugin, "Name", langs),
        description: string_of(kplugin, "Description", langs),
        icon: string_of(kplugin, "Icon", &[]),
        keywords,
        parent_category: string_of(md, "X-KDE-System-Settings-Parent-Category", &[]),
        parent_category_v2: string_of(md, "X-KDE-System-Settings-Parent-Category-V2", &[]),
        weight: md.get("X-KDE-Weight").and_then(Value::as_i64).unwrap_or(100) as i32,
        form_factors: list_of(kplugin.get("FormFactors")),
        only_platforms: list_of(md.get("X-KDE-OnlyShowOnQtPlatforms")),
        hidden: kplugin.get("Hidden").and_then(Value::as_bool).unwrap_or(false),
        path: path.to_path_buf(),
    })
}

/// Same rules as Plasma Settings' `ModulesModel` filter: Qt platform and form factor.
pub fn is_suitable(plugin: &Plugin, form_factor: &str) -> bool {
    if plugin.hidden {
        return false;
    }
    if !plugin.only_platforms.is_empty() {
        let platform = if std::env::var_os("WAYLAND_DISPLAY").is_some() { "wayland" } else { "xcb" };
        if !plugin.only_platforms.iter().any(|p| platform.starts_with(p.as_str())) {
            return false;
        }
    }
    if form_factor == "all" {
        return true;
    }
    for factor in &plugin.form_factors {
        if factor == "all" || factor == form_factor {
            return true;
        }
    }
    // KCMs without form factors are desktop-only
    form_factor == "desktop" && plugin.form_factors.is_empty()
}
