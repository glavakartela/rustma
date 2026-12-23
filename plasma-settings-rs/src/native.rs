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
        "wallpaper-size" => &WALLPAPER_SIZE,
        _ => return None,
    })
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
