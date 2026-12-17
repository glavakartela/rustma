// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Virtual Keyboard & Input, Notifications, and Screen Locker backends.

use super::{has_tool, kconfig_path};
use crate::config;
use std::process::{Command, Stdio};

// ========================================================================= Virtual Keyboard & Input

pub struct KeyboardLayoutSpec {
    pub code: &'static str,
    pub name: &'static str,
    pub variant: &'static str,
}

pub const ALL_LAYOUTS: &[KeyboardLayoutSpec] = &[
    KeyboardLayoutSpec { code: "en", name: "English (US)", variant: "QWERTY · en" },
    KeyboardLayoutSpec { code: "ru", name: "Русский", variant: "ЙЦУКЕН · ru" },
    KeyboardLayoutSpec { code: "uk", name: "Українська", variant: "ЙЦУКЕН · uk" },
    KeyboardLayoutSpec { code: "de", name: "Deutsch", variant: "QWERTZ · de" },
    KeyboardLayoutSpec { code: "fr", name: "Français", variant: "AZERTY · fr" },
    KeyboardLayoutSpec { code: "es", name: "Español", variant: "QWERTY · es" },
    KeyboardLayoutSpec { code: "pl", name: "Polski", variant: "QWERTY · pl" },
];

pub const HEIGHT_PRESETS: &[&str] = &["Compact", "Normal", "Tall"];

#[derive(Clone, Debug)]
pub struct KeyboardLayoutEntry {
    pub code: String,
    pub name: String,
    pub variant: String,
    pub enabled: bool,
    pub is_default: bool,
    pub can_disable: bool,
}

#[derive(Clone, Debug)]
pub struct KeyboardInputState {
    pub enabled: bool,
    pub language_index: i32, // 0 = English, 1 = Русский (for embedded VKB)
    pub layouts: Vec<KeyboardLayoutEntry>,
    pub default_layout: String,
    pub height_index: i32, // 0 = Compact, 1 = Normal, 2 = Tall
    pub show_number_hints: bool,
    pub key_magnifier: bool,
    pub auto_capitalize: bool,
    pub haptics: bool,
    pub sound_enabled: bool,
    pub nav_mode_index: i32, // 0 = Gestures, 1 = Buttons
}

fn read_enabled_layouts() -> Vec<String> {
    let raw = config::read_value("Keyboard", "enabledLayouts").unwrap_or_else(|| "en,ru,uk".into());
    let mut active: Vec<String> = Vec::new();
    for part in raw.split(|c| c == ',' || c == ';' || c == ' ') {
        let code = part.trim().to_lowercase();
        if ALL_LAYOUTS.iter().any(|l| l.code == code) && !active.contains(&code) {
            active.push(code);
        }
    }
    if active.is_empty() {
        active.push("en".into());
    }
    active
}

fn read_bool_with_legacy(primary: &str, legacy: &str, default: bool) -> bool {
    if config::read_value("Keyboard", primary).is_some() {
        config::read_bool("Keyboard", primary, default)
    } else {
        config::read_bool("Keyboard", legacy, default)
    }
}

pub fn keyboard_input_state() -> KeyboardInputState {
    let enabled = config::read_bool("Keyboard", "Enabled", true);
    let enabled_codes = read_enabled_layouts();
    let enabled_count = enabled_codes.len();

    let raw_default = config::read_value("Keyboard", "defaultLayout")
        .or_else(|| config::read_value("Keyboard", "Language"))
        .unwrap_or_else(|| enabled_codes[0].clone())
        .trim()
        .to_lowercase();
    let default_layout = if enabled_codes.iter().any(|c| c == &raw_default) {
        raw_default
    } else {
        enabled_codes[0].clone()
    };

    let language_index = ALL_LAYOUTS
        .iter()
        .position(|l| l.code == default_layout)
        .unwrap_or(0) as i32;

    let layouts: Vec<KeyboardLayoutEntry> = ALL_LAYOUTS
        .iter()
        .map(|spec| {
            let is_enabled = enabled_codes.iter().any(|c| c == spec.code);
            KeyboardLayoutEntry {
                code: spec.code.to_string(),
                name: spec.name.to_string(),
                variant: spec.variant.to_string(),
                enabled: is_enabled,
                is_default: default_layout == spec.code,
                can_disable: !(is_enabled && enabled_count <= 1),
            }
        })
        .collect();

    let height_str = config::read_value("Keyboard", "heightPreset").unwrap_or_else(|| "Normal".into());
    let height_index = HEIGHT_PRESETS
        .iter()
        .position(|p| p.eq_ignore_ascii_case(height_str.trim()))
        .unwrap_or(1) as i32;

    let show_number_hints = config::read_bool("Keyboard", "showNumberHints", true);
    let key_magnifier = config::read_bool("Keyboard", "keyMagnifier", true);
    let auto_capitalize = read_bool_with_legacy("autoCapitalize", "AutoCapitalize", true);
    let haptics = read_bool_with_legacy("hapticsEnabled", "Haptics", true);
    let sound_enabled = config::read_bool("Keyboard", "soundEnabled", false);
    let nav_buttons = if config::read_value("General", "navigationPanelEnabled").is_some() {
        config::read_bool("General", "navigationPanelEnabled", false)
    } else {
        config::read_bool("General", "NavigationPanelEnabled", false)
    };
    let nav_mode_index = if nav_buttons { 1 } else { 0 };

    KeyboardInputState {
        enabled,
        language_index,
        layouts,
        default_layout,
        height_index,
        show_number_hints,
        key_magnifier,
        auto_capitalize,
        haptics,
        sound_enabled,
        nav_mode_index,
    }
}

pub fn set_keyboard_enabled(enabled: bool) {
    config::write_bool("Keyboard", "Enabled", enabled);
    // Notify KWin VirtualKeyboard D-Bus if available (non-blocking)
    if has_tool("qdbus6") {
        let _ = Command::new("qdbus6")
            .args([
                "org.kde.KWin",
                "/VirtualKeyboard",
                "org.freedesktop.DBus.Properties.Set",
                "org.kde.kwin.VirtualKeyboard",
                "enabled",
                if enabled { "true" } else { "false" },
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}

pub fn toggle_keyboard_layout(code: &str, enable: bool) -> (KeyboardInputState, String) {
    let code = code.trim().to_lowercase();
    if !ALL_LAYOUTS.iter().any(|l| l.code == code) {
        return (keyboard_input_state(), String::new());
    }

    let mut active = read_enabled_layouts();
    if enable {
        if !active.contains(&code) {
            active.push(code.clone());
        }
    } else {
        if active.len() <= 1 && active.contains(&code) {
            return (
                keyboard_input_state(),
                "At least one keyboard layout must remain enabled.".into(),
            );
        }
        active.retain(|c| c != &code);
    }

    // Preserve canonical layout order for deterministic CSV
    let ordered: Vec<&str> = ALL_LAYOUTS
        .iter()
        .map(|l| l.code)
        .filter(|c| active.iter().any(|a| a == c))
        .collect();
    let csv = ordered.join(",");
    config::write_value("Keyboard", "enabledLayouts", &csv);

    // Ensure defaultLayout stays among enabled layouts
    let cur_default = config::read_value("Keyboard", "defaultLayout")
        .or_else(|| config::read_value("Keyboard", "Language"))
        .unwrap_or_else(|| ordered[0].to_string())
        .trim()
        .to_lowercase();
    if !ordered.contains(&cur_default.as_str()) {
        config::write_value("Keyboard", "defaultLayout", ordered[0]);
        config::write_value("Keyboard", "Language", ordered[0]);
    }

    let st = keyboard_input_state();
    (st, format!("Enabled layouts: {csv}"))
}

pub fn set_default_keyboard_layout(code: &str) -> (KeyboardInputState, String) {
    let code = code.trim().to_lowercase();
    if !ALL_LAYOUTS.iter().any(|l| l.code == code) {
        return (keyboard_input_state(), String::new());
    }
    let mut active = read_enabled_layouts();
    if !active.contains(&code) {
        active.push(code.clone());
        let ordered: Vec<&str> = ALL_LAYOUTS
            .iter()
            .map(|l| l.code)
            .filter(|c| active.iter().any(|a| a == c))
            .collect();
        config::write_value("Keyboard", "enabledLayouts", &ordered.join(","));
    }
    config::write_value("Keyboard", "defaultLayout", &code);
    config::write_value("Keyboard", "Language", &code);
    let label = ALL_LAYOUTS
        .iter()
        .find(|l| l.code == code)
        .map(|l| l.name)
        .unwrap_or(&code);
    (keyboard_input_state(), format!("Default layout set to {label}"))
}

pub fn set_keyboard_language(index: i32) {
    let code = ALL_LAYOUTS
        .get(index.max(0) as usize)
        .map(|l| l.code)
        .unwrap_or("en");
    let _ = set_default_keyboard_layout(code);
}

pub fn set_keyboard_height(index: i32) {
    let idx = index.clamp(0, (HEIGHT_PRESETS.len() - 1) as i32) as usize;
    config::write_value("Keyboard", "heightPreset", HEIGHT_PRESETS[idx]);
}

pub fn set_keyboard_number_hints(enabled: bool) {
    config::write_bool("Keyboard", "showNumberHints", enabled);
}

pub fn set_keyboard_magnifier(enabled: bool) {
    config::write_bool("Keyboard", "keyMagnifier", enabled);
}

pub fn set_keyboard_haptics(enabled: bool) {
    config::write_bool("Keyboard", "hapticsEnabled", enabled);
    config::write_bool("Keyboard", "Haptics", enabled);
}

pub fn set_keyboard_auto_cap(enabled: bool) {
    config::write_bool("Keyboard", "autoCapitalize", enabled);
    config::write_bool("Keyboard", "AutoCapitalize", enabled);
}

pub fn set_keyboard_sound(enabled: bool) {
    config::write_bool("Keyboard", "soundEnabled", enabled);
}

pub fn set_nav_mode(index: i32) {
    // 0 = Gestures (navigationPanelEnabled=false), 1 = Buttons (navigationPanelEnabled=true)
    config::write_bool("General", "navigationPanelEnabled", index == 1);
}

// ========================================================================= Notifications

#[derive(Clone, Debug)]
pub struct NotificationsState {
    pub dnd: bool,
    pub popups: bool,
    pub lock_screen: bool,
    pub sounds: bool,
}

pub fn notifications_state() -> NotificationsState {
    let pnr = kconfig_path("plasmanotifyrc");
    let dnd = config::read_bool("Notifications", "DoNotDisturb", false);
    let popups = config::read_bool("Notifications", "ShowPopups", true);
    let lock_screen = config::read_bool(
        "Notifications",
        "ShowOnLockScreen",
        config::read_bool_in(&pnr, "Notifications", "ShowOnLockScreen", true),
    );
    let sounds = config::read_bool("Notifications", "Sounds", true);
    NotificationsState {
        dnd,
        popups,
        lock_screen,
        sounds,
    }
}

pub fn set_notifications_dnd(enabled: bool) {
    config::write_bool("Notifications", "DoNotDisturb", enabled);
    let pnr = kconfig_path("plasmanotifyrc");
    config::write_value_in(&pnr, "DoNotDisturb", "Until", if enabled { "2099-12-31T23:59:59" } else { "" });
}

pub fn set_notifications_popups(enabled: bool) {
    config::write_bool("Notifications", "ShowPopups", enabled);
    let pnr = kconfig_path("plasmanotifyrc");
    config::write_bool_in(&pnr, "Notifications", "ShowPopups", enabled);
}

pub fn set_notifications_lock_screen(enabled: bool) {
    config::write_bool("Notifications", "ShowOnLockScreen", enabled);
    let pnr = kconfig_path("plasmanotifyrc");
    config::write_bool_in(&pnr, "Notifications", "ShowOnLockScreen", enabled);
}

pub fn set_notifications_sounds(enabled: bool) {
    config::write_bool("Notifications", "Sounds", enabled);
}

// ========================================================================= Screen Locker

pub const LOCK_TIMEOUT_MINS: &[i32] = &[1, 2, 5, 10, 15];

#[derive(Clone, Debug)]
pub struct ScreenLockerState {
    pub autolock: bool,
    pub timeout_index: i32,
    pub lock_on_resume: bool,
}

pub fn screen_locker_state() -> ScreenLockerState {
    let rc = kconfig_path("kscreenlockerrc");
    let autolock = config::read_bool_in(&rc, "Daemon", "Autolock", true);
    let mins: i32 = config::read_value_in(&rc, "Daemon", "Timeout")
        .and_then(|v| v.parse().ok())
        .unwrap_or(5);
    let timeout_index = LOCK_TIMEOUT_MINS
        .iter()
        .position(|&m| m == mins)
        .unwrap_or(2) as i32;
    let lock_on_resume = config::read_bool_in(&rc, "Daemon", "LockOnResume", true);
    ScreenLockerState {
        autolock,
        timeout_index,
        lock_on_resume,
    }
}

pub fn set_screen_locker_autolock(enabled: bool) {
    config::write_bool_in(&kconfig_path("kscreenlockerrc"), "Daemon", "Autolock", enabled);
}

pub fn set_screen_locker_timeout(index: i32) {
    let idx = index.clamp(0, (LOCK_TIMEOUT_MINS.len() - 1) as i32) as usize;
    let mins = LOCK_TIMEOUT_MINS[idx];
    config::write_value_in(&kconfig_path("kscreenlockerrc"), "Daemon", "Timeout", &mins.to_string());
}

pub fn set_screen_locker_on_resume(enabled: bool) {
    config::write_bool_in(&kconfig_path("kscreenlockerrc"), "Daemon", "LockOnResume", enabled);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_layouts_and_persistence() {
        let dir = std::env::temp_dir().join(format!(
            "plasma-settings-kb-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // SAFETY: single-threaded test binary (or isolated env var used only by this test)
        unsafe { std::env::set_var("XDG_CONFIG_HOME", &dir); }

        assert_eq!(ALL_LAYOUTS.len(), 7);

        let st0 = keyboard_input_state();
        assert_eq!(st0.default_layout, "en");
        assert!(st0.layouts.iter().find(|l| l.code == "en").unwrap().enabled);
        assert!(st0.layouts.iter().find(|l| l.code == "ru").unwrap().enabled);
        assert!(st0.layouts.iter().find(|l| l.code == "uk").unwrap().enabled);

        // Enable German
        let (st1, _) = toggle_keyboard_layout("de", true);
        assert!(st1.layouts.iter().find(|l| l.code == "de").unwrap().enabled);
        assert_eq!(
            config::read_value("Keyboard", "enabledLayouts").as_deref(),
            Some("en,ru,uk,de")
        );

        // Set Ukrainian as default
        let (st2, _) = set_default_keyboard_layout("uk");
        assert_eq!(st2.default_layout, "uk");
        assert_eq!(st2.language_index, 2);
        assert_eq!(
            config::read_value("Keyboard", "defaultLayout").as_deref(),
            Some("uk")
        );

        // Disable ru, uk, de -> default falls back to en, and en cannot be disabled
        let _ = toggle_keyboard_layout("ru", false);
        let _ = toggle_keyboard_layout("de", false);
        let (st3, _) = toggle_keyboard_layout("uk", false);
        assert_eq!(st3.default_layout, "en");
        assert!(!st3.layouts.iter().find(|l| l.code == "en").unwrap().can_disable);

        // Attempting to disable last active layout must fail and keep en enabled
        let (st4, msg) = toggle_keyboard_layout("en", false);
        assert!(st4.layouts.iter().find(|l| l.code == "en").unwrap().enabled);
        assert!(msg.contains("At least one"));

        // Persist height, hints, magnifier, autocap, haptics, sound
        set_keyboard_height(2);
        set_keyboard_number_hints(false);
        set_keyboard_magnifier(false);
        set_keyboard_auto_cap(false);
        set_keyboard_haptics(false);
        set_keyboard_sound(true);
        let st5 = keyboard_input_state();
        assert_eq!(st5.height_index, 2);
        assert!(!st5.show_number_hints);
        assert!(!st5.key_magnifier);
        assert!(!st5.auto_capitalize);
        assert!(!st5.haptics);
        assert!(st5.sound_enabled);
        assert_eq!(
            config::read_value("Keyboard", "heightPreset").as_deref(),
            Some("Tall")
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
