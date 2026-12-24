// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Configuration (`/etc/rustma-login.conf` + `.d/*.conf`) and persistent last-login
//! state (`/var/lib/rustma-login/state.json`) for the standalone Display Manager.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const DEFAULT_CONFIG_PATH: &str = "/etc/rustma-login.conf";
pub const DEFAULT_CONFIG_DROPIN_DIR: &str = "/etc/rustma-login.conf.d";
pub const DEFAULT_STATE_PATH: &str = "/var/lib/rustma-login/state.json";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginConfig {
    /// Linux virtual terminal number (e.g. 1 for `/dev/tty1`).
    pub vt: u32,
    /// Unprivileged system user used to run the Wayland greeter compositor.
    pub greeter_user: String,
    /// Wayland compositor for the greeter: `"auto"`, `"kwin_wayland"`, `"cage"`, or a binary path.
    pub compositor: String,
    /// Default desktop session ID when no user preference is saved.
    pub default_session: String,
    /// Path to persistent last-user / last-session JSON state file.
    pub state_file: PathBuf,
    /// Optional user to log in automatically on boot (replaces tinydm autologin).
    pub autologin_user: Option<String>,
    /// Session ID to launch for autologin (defaults to `default_session`).
    pub autologin_session: String,
    /// If true, automatically log back in after the user logs out.
    pub autologin_relogin: bool,
    /// PAM service name for interactive login.
    pub pam_service: String,
    /// PAM service name for autologin and greeter sessions.
    pub pam_autologin_service: String,
}

impl Default for LoginConfig {
    fn default() -> Self {
        Self {
            vt: 1,
            greeter_user: "greeter".to_owned(),
            compositor: "auto".to_owned(),
            default_session: "plasma-mobile-rust".to_owned(),
            state_file: PathBuf::from(DEFAULT_STATE_PATH),
            autologin_user: None,
            autologin_session: "plasma-mobile-rust".to_owned(),
            autologin_relogin: false,
            pam_service: "rustma-login".to_owned(),
            pam_autologin_service: "rustma-autologin".to_owned(),
        }
    }
}

impl LoginConfig {
    /// Loads `/etc/rustma-login.conf` (or custom path) plus any `*.conf` drop-ins.
    pub fn load(config_path: Option<&Path>) -> Self {
        let mut cfg = Self::default();
        let main_path = config_path.unwrap_or_else(|| Path::new(DEFAULT_CONFIG_PATH));
        if let Ok(text) = fs::read_to_string(main_path) {
            cfg.apply_ini(&text);
        }

        if config_path.is_none() {
            let dropin_dir = Path::new(DEFAULT_CONFIG_DROPIN_DIR);
            if let Ok(entries) = fs::read_dir(dropin_dir) {
                let mut files: Vec<PathBuf> = entries
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("conf"))
                    .collect();
                files.sort();
                for path in files {
                    if let Ok(text) = fs::read_to_string(&path) {
                        cfg.apply_ini(&text);
                    }
                }
            }
        }
        cfg
    }

    /// Parses KDE/SDDM-compatible INI sections (`[General]`, `[Autologin]`).
    pub fn apply_ini(&mut self, text: &str) {
        let mut section = String::new();
        for raw_line in text.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            if let Some(rest) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                section = rest.trim().to_ascii_lowercase();
                continue;
            }
            let Some((raw_key, raw_val)) = line.split_once('=') else {
                continue;
            };
            let key = raw_key.trim().to_ascii_lowercase();
            let val = raw_val.trim();

            match (section.as_str(), key.as_str()) {
                ("general", "vt") | ("general", "tty") => {
                    if let Ok(n) = val.parse::<u32>() {
                        if (1..=63).contains(&n) {
                            self.vt = n;
                        }
                    }
                }
                ("general", "greeteruser") | ("general", "greeter_user") => {
                    if !val.is_empty() {
                        self.greeter_user = val.to_owned();
                    }
                }
                ("general", "compositor") => {
                    if !val.is_empty() {
                        self.compositor = val.to_owned();
                    }
                }
                ("general", "defaultsession") | ("general", "default_session") => {
                    if !val.is_empty() {
                        self.default_session = val.to_owned();
                    }
                }
                ("general", "statefile") | ("general", "state_file") => {
                    if !val.is_empty() {
                        self.state_file = PathBuf::from(val);
                    }
                }
                ("general", "pamservice") | ("general", "pam_service") => {
                    if !val.is_empty() {
                        self.pam_service = val.to_owned();
                    }
                }
                ("general", "pamautologinservice") | ("general", "pam_autologin_service") => {
                    if !val.is_empty() {
                        self.pam_autologin_service = val.to_owned();
                    }
                }
                ("autologin", "user") => {
                    if val.is_empty() {
                        self.autologin_user = None;
                    } else {
                        self.autologin_user = Some(val.to_owned());
                    }
                }
                ("autologin", "session") => {
                    if !val.is_empty() {
                        self.autologin_session = val.to_owned();
                    }
                }
                ("autologin", "relogin") => {
                    self.autologin_relogin = matches!(
                        val.to_ascii_lowercase().as_str(),
                        "1" | "true" | "yes" | "on"
                    );
                }
                _ => {}
            }
        }
    }
}

/// Persistent last-used username and session ID (replaces `/var/lib/tinydm/default-session.desktop`).
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoginState {
    #[serde(default)]
    pub last_user: Option<String>,
    #[serde(default)]
    pub last_session: Option<String>,
}

impl LoginState {
    pub fn load(path: &Path) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("json.tmp");
        let data = serde_json::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        fs::write(&tmp, data)?;
        fs::rename(&tmp, path)?;
        Ok(())
    }
}

/// Writes an `[Autologin]` drop-in file (`/etc/rustma-login.conf.d/10-autologin.conf`).
pub fn write_autologin_dropin(
    dropin_path: &Path,
    user: Option<&str>,
    session: Option<&str>,
    relogin: bool,
) -> std::io::Result<()> {
    if let Some(parent) = dropin_path.parent() {
        fs::create_dir_all(parent)?;
    }
    let user_val = user.unwrap_or("").trim();
    let sess_val = session.unwrap_or("plasma-mobile-rust").trim();
    let relogin_val = if relogin { "true" } else { "false" };
    let body = format!(
        "# Managed by rustma-login-manager\n\
         [Autologin]\n\
         User={user_val}\n\
         Session={sess_val}\n\
         Relogin={relogin_val}\n"
    );
    fs::write(dropin_path, body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_general_and_autologin_ini_sections() {
        let mut cfg = LoginConfig::default();
        cfg.apply_ini(
            r#"
            # Rustma Login Manager config
            [General]
            Vt=7
            GreeterUser=plasmalogin
            Compositor=kwin_wayland
            DefaultSession=plasma-mobile-rust

            [Autologin]
            User=evgeniy
            Session=plasma-mobile-rust
            Relogin=true
            "#,
        );
        assert_eq!(cfg.vt, 7);
        assert_eq!(cfg.greeter_user, "plasmalogin");
        assert_eq!(cfg.compositor, "kwin_wayland");
        assert_eq!(cfg.autologin_user.as_deref(), Some("evgeniy"));
        assert_eq!(cfg.autologin_session, "plasma-mobile-rust");
        assert!(cfg.autologin_relogin);

        // Clearing Autologin User in a later drop-in disables autologin cleanly.
        cfg.apply_ini("[Autologin]\nUser=\n");
        assert!(cfg.autologin_user.is_none());
    }

    #[test]
    fn login_state_round_trips_on_disk() {
        let dir = std::env::temp_dir().join(format!("rustma-lm-state-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("state.json");
        let st = LoginState {
            last_user: Some("evgeniy".into()),
            last_session: Some("plasma-mobile-rust".into()),
        };
        st.save(&path).expect("save state");
        let loaded = LoginState::load(&path);
        assert_eq!(loaded, st);
        let _ = fs::remove_dir_all(&dir);
    }
}
