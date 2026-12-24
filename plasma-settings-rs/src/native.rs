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
pub const ZYGOTE: Choice = Choice { group: "Performance", key: "ZygoteEnabled", values: &["false", "true"], default: 1 };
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
        "zygote" => &ZYGOTE,
        "wallpaper-size" => &WALLPAPER_SIZE,
        _ => return None,
    })
}

fn zygote_socket_path() -> std::path::PathBuf {
    if let Some(rt) = std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()) {
        return std::path::PathBuf::from(rt).join("rustma-zygote.sock");
    }
    let uid = unsafe { libc::getuid() };
    std::path::PathBuf::from(format!("/tmp/rustma-zygote-{uid}.sock"))
}

fn send_zygote_cmd(cmd: &str) -> Option<String> {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;
    use std::time::Duration;
    let mut stream = UnixStream::connect(zygote_socket_path()).ok()?;
    let timeout = Duration::from_millis(120);
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    stream.write_all(cmd.as_bytes()).ok()?;
    stream.write_all(b"\n").ok()?;
    stream.flush().ok()?;
    let mut reader = BufReader::new(stream);
    let mut reply = String::new();
    reader.read_line(&mut reply).ok()?;
    Some(reply.trim().to_owned())
}

fn find_zygote_bin() -> Option<std::path::PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let p = dir.join("rustma-zygote");
            if p.is_file() {
                return Some(p);
            }
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        let p = std::path::PathBuf::from(home).join(".local/bin/rustma-zygote");
        if p.is_file() {
            return Some(p);
        }
    }
    for sys in ["/usr/lib/rustma/rustma-zygote", "/usr/bin/rustma-zygote"] {
        let p = std::path::PathBuf::from(sys);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

pub fn zygote_status_text() -> String {
    if let Some(reply) = send_zygote_cmd("PING") {
        let parts: Vec<&str> = reply.split_whitespace().collect();
        if parts.len() >= 5 && parts[0] == "PONG" {
            let rss_kb: u64 = parts[2].parse().unwrap_or(0);
            let libs = parts[3];
            let launches = parts[4];
            let rss_mb = rss_kb as f64 / 1024.0;
            return format!("Running · {rss_mb:.1} MB RSS · {libs} libs preloaded · {launches} launches");
        }
    }
    if ZYGOTE.current() == 1 {
        "Enabled (starts with next session or tap On)".into()
    } else {
        "Off — apps launch directly without preloaded daemon".into()
    }
}

pub fn apply_zygote_toggle(enabled: bool) -> String {
    if enabled {
        if send_zygote_cmd("PING").is_none() {
            if let Some(bin) = find_zygote_bin() {
                let _ = std::process::Command::new(bin)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn();
                std::thread::sleep(std::time::Duration::from_millis(120));
            }
        }
    } else {
        let _ = send_zygote_cmd("SHUTDOWN");
        std::thread::sleep(std::time::Duration::from_millis(60));
    }
    zygote_status_text()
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
    ]
}
