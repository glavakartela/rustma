// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! System power actions via `org.freedesktop.login1` D-Bus plus battery and hostname readers.

use std::path::Path;

const LOGIND_DEST: &str = "org.freedesktop.login1";
const LOGIND_MANAGER_PATH: &str = "/org/freedesktop/login1";
const LOGIND_MANAGER_IFACE: &str = "org.freedesktop.login1.Manager";

/// System power actions exposed by the login screen bottom bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerAction {
    Sleep,
    Restart,
    ShutDown,
}

impl PowerAction {
    pub fn label(self) -> &'static str {
        match self {
            PowerAction::Sleep => "Sleep",
            PowerAction::Restart => "Restart",
            PowerAction::ShutDown => "Shut Down",
        }
    }

    fn logind_method(self) -> &'static str {
        match self {
            PowerAction::Sleep => "Suspend",
            PowerAction::Restart => "Reboot",
            PowerAction::ShutDown => "PowerOff",
        }
    }
}

/// Executes a system power action via `org.freedesktop.login1.Manager`,
/// or safely simulates it when `test_mode` is enabled.
pub fn execute_power_action(action: PowerAction, test_mode: bool) -> Result<String, String> {
    if test_mode {
        return Ok(format!("Test mode: {} action simulated.", action.label()));
    }

    let conn = zbus::blocking::Connection::system()
        .map_err(|err| format!("Unable to connect to system D-Bus: {err}"))?;
    let proxy = zbus::blocking::Proxy::new(
        &conn,
        LOGIND_DEST,
        LOGIND_MANAGER_PATH,
        LOGIND_MANAGER_IFACE,
    )
    .map_err(|err| format!("Unable to reach logind manager: {err}"))?;

    proxy
        .call::<_, _, ()>(action.logind_method(), &(false,))
        .map_err(|err| format!("{} failed: {err}", action.label()))?;

    Ok(format!("{} requested.", action.label()))
}

/// Reads the system hostname from `/etc/hostname` (with kernel procfs fallback).
pub fn read_hostname() -> String {
    for path in ["/etc/hostname", "/proc/sys/kernel/hostname"] {
        if let Ok(content) = std::fs::read_to_string(path) {
            let trimmed = content.trim();
            if !trimmed.is_empty() {
                return trimmed.to_owned();
            }
        }
    }
    "localhost".to_owned()
}

/// Snapshot of system battery level and charging state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BatteryStatus {
    pub percent: Option<u8>,
    pub charging: bool,
}

impl BatteryStatus {
    /// Returns the best matching Breeze Dark status icon name for this battery level.
    pub fn breeze_icon_name(self) -> &'static str {
        let Some(pct) = self.percent else {
            return "battery";
        };
        if self.charging {
            match pct {
                95..=100 => "battery-100-charging",
                75..=94 => "battery-080-charging",
                55..=74 => "battery-060-charging",
                35..=54 => "battery-040-charging",
                15..=34 => "battery-020-charging",
                _ => "battery-caution-charging",
            }
        } else {
            match pct {
                95..=100 => "battery-100",
                75..=94 => "battery-080",
                55..=74 => "battery-060",
                35..=54 => "battery-040",
                15..=34 => "battery-020",
                _ => "battery-caution",
            }
        }
    }
}

fn read_battery_from_dir(power_supply_dir: &Path) -> BatteryStatus {
    let Ok(entries) = std::fs::read_dir(power_supply_dir) else {
        return BatteryStatus::default();
    };

    let mut paths: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();

    let mut fallback: Option<BatteryStatus> = None;
    for path in paths {
        let cap_path = path.join("capacity");
        let Ok(cap_str) = std::fs::read_to_string(&cap_path) else {
            continue;
        };
        let Ok(raw_pct) = cap_str.trim().parse::<u16>() else {
            continue;
        };
        let pct = raw_pct.min(100) as u8;
        let charging = std::fs::read_to_string(path.join("status"))
            .map(|s| {
                let s = s.trim();
                s.eq_ignore_ascii_case("Charging") || s.eq_ignore_ascii_case("Full")
            })
            .unwrap_or(false);

        let is_battery = std::fs::read_to_string(path.join("type"))
            .map(|t| t.trim().eq_ignore_ascii_case("Battery"))
            .unwrap_or(false);

        let status = BatteryStatus {
            percent: Some(pct),
            charging,
        };
        if is_battery {
            return status;
        }
        if fallback.is_none() {
            fallback = Some(status);
        }
    }

    fallback.unwrap_or_default()
}

/// Reads the current battery percentage and charging status from `/sys/class/power_supply`.
pub fn read_battery_status() -> BatteryStatus {
    read_battery_from_dir(Path::new("/sys/class/power_supply"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_mode_power_actions_do_not_invoke_dbus() {
        let msg = execute_power_action(PowerAction::Sleep, true).unwrap();
        assert!(msg.contains("Sleep"));
        let msg = execute_power_action(PowerAction::Restart, true).unwrap();
        assert!(msg.contains("Restart"));
        let msg = execute_power_action(PowerAction::ShutDown, true).unwrap();
        assert!(msg.contains("Shut Down"));
    }

    #[test]
    fn reads_battery_capacity_and_charging_from_sysfs_layout() {
        let unique = format!(
            "rustma-login-test-bat-{}-{}",
            std::process::id(),
            chrono::Local::now().timestamp_nanos_opt().unwrap_or(0)
        );
        let root = std::env::temp_dir().join(unique);
        let bat = root.join("BAT0");
        std::fs::create_dir_all(&bat).unwrap();
        std::fs::write(bat.join("type"), "Battery\n").unwrap();
        std::fs::write(bat.join("capacity"), "82\n").unwrap();
        std::fs::write(bat.join("status"), "Charging\n").unwrap();

        let status = read_battery_from_dir(&root);
        assert_eq!(
            status,
            BatteryStatus {
                percent: Some(82),
                charging: true,
            }
        );
        assert_eq!(status.breeze_icon_name(), "battery-080-charging");

        let _ = std::fs::remove_dir_all(&root);
    }
}
