// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Pages of this application that configure the Rust shell itself (values live in
//! `~/.config/plasmamobilerc`, the same file the shell reads at start-up).

use crate::config;
use crate::model::{Kind, Node};

pub const SHELL_PAGE: &str = "native:shell";
pub const HOMESCREEN_PAGE: &str = "kcm_mobile_homescreen";
pub const THEMES_PAGE: &str = "native:themes";
pub const ABOUT_SYSTEM_PAGE: &str = "native:system";
pub const ZYGOTE_PAGE: &str = "native:zygote";

pub struct Choice {
    pub group: &'static str,
    pub key: &'static str,
    /// Values written to the file, parallel to the labels in the UI.
    pub values: &'static [&'static str],
    pub default: usize,
}

pub const HOMESCREEN: Choice = Choice { group: "General", key: "DefaultHomescreen", values: &["Folio", "Halcyon"], default: 0 };
pub const STATUS_HEIGHT: Choice = Choice { group: "StatusBar", key: "height", values: &["auto", "28", "32", "36", "40", "44"], default: 0 };
pub const Q_STATUSBAR: Choice = Choice { group: "Assets", key: "statusbar_quality_assets", values: &["64", "96", "128", "192", "256", "384", "512"], default: 1 };
pub const Q_SHADE: Choice = Choice { group: "Assets", key: "shade_quality_assets", values: &["64", "96", "128", "192", "256", "384", "512"], default: 1 };
pub const Q_APPS: Choice = Choice { group: "Assets", key: "apps_quality_assets", values: &["64", "96", "128", "192", "256", "384", "512"], default: 3 };
pub const Q_RECENTS: Choice = Choice { group: "Assets", key: "recents_quality_assets", values: &["640", "960", "1280", "1920"], default: 2 };
pub const SOFTNESS: Choice = Choice { group: "Assets", key: "softness", values: &["auto", "off", "0.3", "0.5", "0.8"], default: 0 };

pub const RENDERER: Choice = Choice { group: "General", key: "Renderer", values: &["auto", "gpu", "software"], default: 0 };
pub const LOW_MEMORY: Choice = Choice { group: "General", key: "LowMemory", values: &["false", "true"], default: 0 };
pub const ZYGOTE_ENABLED: Choice = Choice { group: "Performance", key: "ZygoteEnabled", values: &["false", "true"], default: 1 };
pub const PREWARM_PRESS: Choice = Choice { group: "Performance", key: "PrewarmOnPress", values: &["false", "true"], default: 1 };
pub const WALLPAPER_SIZE: Choice = Choice { group: "Assets", key: "wallpaper_size", values: &["auto", "1920x1080", "1920x1200", "2560x1600", "1080x1920", "1080x2160", "1080x2400", "original"], default: 0 };

pub fn choice_for(key: &str) -> Option<&'static Choice> {
    Some(match key {
        "homescreen" => &HOMESCREEN,
        "height" => &STATUS_HEIGHT,
        "q-statusbar" => &Q_STATUSBAR,
        "q-shade" => &Q_SHADE,
        "q-apps" => &Q_APPS,
        "q-recents" => &Q_RECENTS,
        "softness" => &SOFTNESS,
        "renderer" => &RENDERER,
        "low-memory" => &LOW_MEMORY,
        "zygote" => &ZYGOTE_ENABLED,
        "prewarm-press" => &PREWARM_PRESS,
        "wallpaper-size" => &WALLPAPER_SIZE,
        _ => return None,
    })
}

pub const WARM_APP_CATALOG: &[(&str, &str)] = &[
    ("rustma-angelfish", "RustFish Browser"),
    ("rustma-zygote", "Rustma COW Zygote"),
    ("plasma-settings", "Rustma Settings"),
    ("rustma-qmlkonsole", "Rustsole Terminal"),
    ("rustma-dolphin", "Rustphin Files"),
    ("rustma-kcalc", "RustCalc"),
    ("rustma-dialer", "RustPhone"),
    ("rustma-spacebar", "RustSMS"),
    ("rustma-okteta", "RustHex Editor"),
    ("rustma-kwrite", "RustWrite"),
    ("rustma-koko", "RustGallery"),
    ("rustma-kclock", "RustClock"),
    ("rustma-partitionmanager", "RustDisks"),
];

#[derive(Debug, Default, Clone)]
pub struct ZygoteLiveStatus {
    pub running: bool,
    pub pid: u64,
    pub private_dirty_kb: u64,
    pub shared_clean_kb: u64,
    pub usap_ready: bool,
    pub launches: u64,
    pub avg_spawn_us: u64,
    pub apps_count: u64,
    pub icons_preloaded: u64,
}

fn zygote_socket_path() -> std::path::PathBuf {
    if let Ok(dir) = std::env::var("XDG_RUNTIME_DIR") {
        if !dir.is_empty() {
            return std::path::PathBuf::from(dir).join("rustma-zygote.sock");
        }
    }
    let uid = unsafe { libc::getuid() };
    std::path::PathBuf::from(format!("/tmp/rustma-zygote-{uid}.sock"))
}

fn zygote_cmd(cmd: &str) -> Option<String> {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    let mut stream = UnixStream::connect(zygote_socket_path()).ok()?;
    let timeout = Duration::from_millis(300);
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    stream.write_all(cmd.as_bytes()).ok()?;
    stream.write_all(b"\n").ok()?;
    stream.flush().ok()?;
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let trimmed = line.trim().to_owned();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

pub fn query_zygote_status() -> ZygoteLiveStatus {
    let Some(reply) = zygote_cmd("PING") else {
        return ZygoteLiveStatus::default();
    };
    let Some(json_str) = reply.strip_prefix("PONG ") else {
        return ZygoteLiveStatus::default();
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json_str) else {
        return ZygoteLiveStatus::default();
    };
    ZygoteLiveStatus {
        running: true,
        pid: v["pid"].as_u64().unwrap_or(0),
        private_dirty_kb: v["private_dirty_kb"].as_u64().unwrap_or(0),
        shared_clean_kb: v["shared_clean_kb"].as_u64().unwrap_or(0),
        usap_ready: v["usap_ready"].as_bool().unwrap_or(false),
        launches: v["launches"].as_u64().unwrap_or(0),
        avg_spawn_us: v["avg_spawn_us"].as_u64().unwrap_or(0),
        apps_count: v["apps_count"].as_u64().unwrap_or(22),
        icons_preloaded: v["icons_preloaded"].as_u64().unwrap_or(0),
    }
}

fn prewarm_file(path: &std::path::Path) -> bool {
    use std::os::unix::io::AsRawFd;
    let Ok(file) = std::fs::File::open(path) else {
        return false;
    };
    let fd = file.as_raw_fd();
    unsafe { libc::posix_fadvise(fd, 0, 0, libc::POSIX_FADV_WILLNEED) == 0 }
}

pub fn preloader_status_text() -> String {
    let st = query_zygote_status();
    if st.running {
        let priv_mb = st.private_dirty_kb as f64 / 1024.0;
        let cow_mb = st.shared_clean_kb as f64 / 1024.0;
        let usap = if st.usap_ready { "USAP ready" } else { "USAP off" };
        if st.launches > 0 {
            format!(
                "Running (PID {}) · {} apps · Private {:.1} MB · COW {:.1} MB · {} · {} launches ({} us avg)",
                st.pid, st.apps_count, priv_mb, cow_mb, usap, st.launches, st.avg_spawn_us
            )
        } else {
            format!(
                "Running (PID {}) · {} apps · Private {:.1} MB · COW {:.1} MB · {} · {} icons cached",
                st.pid, st.apps_count, priv_mb, cow_mb, usap, st.icons_preloaded
            )
        }
    } else if preloader_option("ZygoteEnabled", true) {
        "Enabled (starts automatically inside Rustma shell session)".into()
    } else {
        "Disabled (apps launch directly without COW Zygote)".into()
    }
}

fn touch_zygote_nonce() {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    config::write_value("Performance", "ZygoteNonce", &ms.to_string());
}

pub fn set_zygote_enabled(enabled: bool) -> String {
    config::write_bool("Performance", "ZygoteEnabled", enabled);
    if !enabled {
        let _ = zygote_cmd("SHUTDOWN");
        std::thread::sleep(std::time::Duration::from_millis(80));
        "COW Zygote stopped (apps will launch directly)".into()
    } else {
        touch_zygote_nonce();
        std::thread::sleep(std::time::Duration::from_millis(250));
        if query_zygote_status().running {
            "COW Zygote started by shell".into()
        } else {
            "Enabled (starts automatically inside Rustma shell)".into()
        }
    }
}

pub fn set_zygote_usap(enabled: bool) -> String {
    config::write_bool("Performance", "ZygoteUsap", enabled);
    let cmd = if enabled { "SET_USAP 1" } else { "SET_USAP 0" };
    if zygote_cmd(cmd).is_some() {
        if enabled {
            "USAP warm standby process armed".into()
        } else {
            "USAP warm standby disabled (direct COW fork active)".into()
        }
    } else {
        "Saved USAP setting".into()
    }
}

pub fn restart_zygote() -> String {
    config::write_bool("Performance", "ZygoteEnabled", true);
    let _ = zygote_cmd("SHUTDOWN");
    std::thread::sleep(std::time::Duration::from_millis(120));
    touch_zygote_nonce();
    std::thread::sleep(std::time::Duration::from_millis(350));
    let st = query_zygote_status();
    if st.running {
        format!("Restarted COW Zygote (PID {})", st.pid)
    } else {
        "Requested shell to restart COW Zygote".into()
    }
}

pub fn preloader_rewarm_now() -> String {
    let mut dirs = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            dirs.push(dir.to_path_buf());
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        dirs.push(std::path::PathBuf::from(home).join(".local/bin"));
    }
    dirs.push(std::path::PathBuf::from("/usr/lib/rustma"));
    dirs.push(std::path::PathBuf::from("/usr/bin"));

    let mut warmed = 0usize;
    for (bin, _, enabled) in preloader_warm_apps() {
        if !enabled {
            continue;
        }
        for dir in &dirs {
            let p = dir.join(&bin);
            if p.is_file() {
                if prewarm_file(&p) {
                    warmed += 1;
                }
                break;
            }
        }
    }
    format!("Prewarmed {warmed} app binaries into kernel page cache")
}

pub fn preloader_warm_apps() -> Vec<(String, String, bool)> {
    let selected: std::collections::HashSet<String> = config::read_value("Performance", "WarmApps")
        .map(|raw| {
            raw.split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .filter(|s: &std::collections::HashSet<String>| !s.is_empty())
        .unwrap_or_else(|| {
            [
                "plasma-settings",
                "rustma-angelfish",
                "rustma-qmlkonsole",
                "rustma-dolphin",
                "rustma-kcalc",
                "rustma-dialer",
                "rustma-spacebar",
                "rustma-okteta",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect()
        });
    WARM_APP_CATALOG
        .iter()
        .map(|(id, label)| ((*id).to_owned(), (*label).to_owned(), selected.contains(*id)))
        .collect()
}

pub fn preloader_set_warm_app(app_id: &str, enabled: bool) -> Vec<(String, String, bool)> {
    let mut current = preloader_warm_apps();
    for item in &mut current {
        if item.0 == app_id {
            item.2 = enabled;
        }
    }
    let csv: Vec<&str> = current
        .iter()
        .filter(|(_, _, on)| *on)
        .map(|(id, _, _)| id.as_str())
        .collect();
    config::write_value("Performance", "WarmApps", &csv.join(","));
    current
}

pub fn preloader_option(key: &str, default: bool) -> bool {
    config::read_bool("Performance", key, default)
}

pub fn set_preloader_option(key: &str, enabled: bool) {
    config::write_bool("Performance", key, enabled);
}

impl Choice {
    /// Index of the value stored in the file (accepts `256x256` and any letter case).
    pub fn current(&self) -> usize {
        let Some(raw) = config::read_value(self.group, self.key) else { return self.default };
        let raw = raw.trim().to_lowercase();
        if let Some(index) = self.values.iter().position(|v| v.to_lowercase() == raw) {
            return index;
        }
        let raw = raw.split('x').next().unwrap_or("").trim().to_owned();
        self.values
            .iter()
            .position(|v| v.to_lowercase() == raw)
            .unwrap_or(self.default)
    }

    pub fn store(&self, index: usize) {
        if let Some(value) = self.values.get(index) {
            config::write_value(self.group, self.key, value);
        }
    }
}

pub fn guard_enabled() -> bool {
    config::read_bool("Assets", "downscale_guard", true)
}

pub fn set_guard(enabled: bool) {
    config::write_bool("Assets", "downscale_guard", enabled);
}

pub fn nodes() -> Vec<Node> {
    let keywords = |words: &[&str]| words.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    vec![
        Node {
            kind: Kind::Native,
            id: SHELL_PAGE.into(),
            name: "Shell & Display".into(),
            description: "Homescreen, status bar size, icon quality".into(),
            icon: "preferences-desktop-display".into(),
            weight: 0,
            keywords: keywords(&["homescreen", "folio", "halcyon", "status bar", "statusbar", "icons", "quality", "assets", "blur", "softness", "dpi", "scale", "panel"]),
            children: Vec::new(),
            is_root_category: false,
        },
        Node {
            kind: Kind::Native,
            id: HOMESCREEN_PAGE.into(),
            name: "Homescreen".into(),
            description: "Folio grid size (4×6), columns & rows".into(),
            icon: "user-home".into(),
            weight: 1,
            keywords: keywords(&["homescreen", "folio", "grid", "columns", "rows", "layout", "4x6", "5x6", "5x7", "launcher", "рабочий стол", "сетка"]),
            children: Vec::new(),
            is_root_category: false,
        },
        Node {
            kind: Kind::Native,
            id: THEMES_PAGE.into(),
            name: "Appearance & Themes".into(),
            description: "Multi-theme engine, import .json & KDE .colors".into(),
            icon: "preferences-desktop-color".into(),
            weight: 2,
            keywords: keywords(&["theme", "themes", "appearance", "colour", "color", "scheme", "breeze", "amoled", "nordic", "catppuccin", "gruvbox", "dracula", "rose", "dark", "light", "import", "export", "look and feel"]),
            children: Vec::new(),
            is_root_category: false,
        },
        Node {
            kind: Kind::Native,
            id: ABOUT_SYSTEM_PAGE.into(),
            name: "About this System".into(),
            description: "OS, kernel, CPU P/E cores, GPUs, memory, storage, cameras".into(),
            icon: "hwinfo".into(),
            weight: 3,
            keywords: keywords(&[
                "about", "system", "info", "information", "о системе", "система",
                "cpu", "processor", "cores", "ядра", "процессор",
                "memory", "ram", "память", "озу",
                "gpu", "graphics", "видеокарта", "гпу",
                "kernel", "linux", "ядро", "distro", "дистрибутив", "kde", "hardware", "storage", "camera", "webcam", "display",
            ]),
            children: Vec::new(),
            is_root_category: false,
        },
        Node {
            kind: Kind::Native,
            id: ZYGOTE_PAGE.into(),
            name: "App Preloader (Zygote)".into(),
            description: "True COW fork-without-exec + USAP standby for instant launches".into(),
            icon: "speedometer".into(),
            weight: 4,
            keywords: keywords(&[
                "zygote", "usap", "cow", "fork", "preloader", "preload", "prewarm", "fast", "speed", "performance",
                "boost", "ускорение", "запуск", "предзагрузка", "быстрый", "зуготе",
            ]),
            children: Vec::new(),
            is_root_category: false,
        },
    ]
}
