// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Wayland and X11 desktop session discovery from standard Freedesktop session directories.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Display server protocol for a discovered session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionKind {
    Wayland,
    X11,
}

impl SessionKind {
    pub fn as_label(self) -> &'static str {
        match self {
            SessionKind::Wayland => "Wayland",
            SessionKind::X11 => "X11",
        }
    }

    pub fn xdg_session_type(self) -> &'static str {
        match self {
            SessionKind::Wayland => "wayland",
            SessionKind::X11 => "x11",
        }
    }
}

/// A parsed desktop session entry ready for display and launch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopSession {
    pub id: String,
    pub name: String,
    pub exec: String,
    pub comment: String,
    pub desktop_names: Vec<String>,
    pub kind: SessionKind,
    pub source_path: PathBuf,
}

/// Parses a `.desktop` session file's `[Desktop Entry]` section.
pub fn parse_desktop_session(
    id: &str,
    contents: &str,
    kind: SessionKind,
    source_path: PathBuf,
) -> Option<DesktopSession> {
    let mut in_desktop_entry = false;
    let mut name: Option<String> = None;
    let mut exec: Option<String> = None;
    let mut comment = String::new();
    let mut desktop_names = Vec::new();
    let mut hidden = false;
    let mut no_display = false;

    for raw_line in contents.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_desktop_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_desktop_entry {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        match key {
            "Name" => {
                if !value.is_empty() {
                    name = Some(value.to_owned());
                }
            }
            "Exec" => {
                if !value.is_empty() {
                    exec = Some(value.to_owned());
                }
            }
            "Comment" => {
                comment = value.to_owned();
            }
            "DesktopNames" => {
                desktop_names = value
                    .split(';')
                    .map(str::trim)
                    .filter(|part| !part.is_empty())
                    .map(str::to_owned)
                    .collect();
            }
            "Hidden" => {
                hidden = value.eq_ignore_ascii_case("true");
            }
            "NoDisplay" => {
                no_display = value.eq_ignore_ascii_case("true");
            }
            _ => {}
        }
    }

    if hidden || no_display {
        return None;
    }

    Some(DesktopSession {
        id: id.to_owned(),
        name: name?,
        exec: exec?,
        comment,
        desktop_names,
        kind,
        source_path,
    })
}

fn session_sort_rank(session: &DesktopSession) -> u8 {
    if session.id == "plasma-mobile-rust" {
        0
    } else if session.kind == SessionKind::Wayland {
        1
    } else {
        2
    }
}

/// Sorts sessions so `plasma-mobile-rust` comes first, followed by other Wayland
/// sessions, and then X11 sessions.
pub fn sort_sessions(sessions: &mut [DesktopSession]) {
    sessions.sort_by(|a, b| {
        session_sort_rank(a)
            .cmp(&session_sort_rank(b))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.id.cmp(&b.id))
    });
}

fn scan_session_dir(
    dir: &Path,
    kind: SessionKind,
    seen_ids: &mut HashSet<String>,
    out: &mut Vec<DesktopSession>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("desktop"))
        .collect();
    paths.sort();

    for path in paths {
        let Some(id) = path.file_stem().and_then(|s| s.to_str()).map(str::to_owned) else {
            continue;
        };
        if seen_ids.contains(&id) {
            continue;
        }
        let Ok(contents) = std::fs::read_to_string(&path) else {
            continue;
        };
        if let Some(session) = parse_desktop_session(&id, &contents, kind, path) {
            seen_ids.insert(session.id.clone());
            out.push(session);
        }
    }
}

/// Discovers Wayland and X11 desktop sessions across standard directories,
/// deduplicating by session ID and sorting Plasma Mobile (Rust) first.
pub fn discover_sessions() -> Vec<DesktopSession> {
    let mut dirs: Vec<(PathBuf, SessionKind)> = Vec::new();

    if let Ok(home) = std::env::var("HOME") {
        let trimmed = home.trim();
        if !trimmed.is_empty() {
            dirs.push((
                PathBuf::from(trimmed).join(".local/share/wayland-sessions"),
                SessionKind::Wayland,
            ));
        }
    }
    dirs.push((
        PathBuf::from("/usr/local/share/wayland-sessions"),
        SessionKind::Wayland,
    ));
    dirs.push((
        PathBuf::from("/usr/share/wayland-sessions"),
        SessionKind::Wayland,
    ));
    dirs.push((PathBuf::from("/usr/share/xsessions"), SessionKind::X11));

    let mut seen_ids = HashSet::new();
    let mut sessions = Vec::new();
    for (dir, kind) in dirs {
        scan_session_dir(&dir, kind, &mut seen_ids, &mut sessions);
    }

    sort_sessions(&mut sessions);

    if sessions.is_empty() {
        sessions.push(DesktopSession {
            id: "plasma-mobile-rust".to_owned(),
            name: "Plasma Mobile (Rust)".to_owned(),
            exec: "start-plasma-mobile-rust".to_owned(),
            comment: "Standalone Rustma Plasma Mobile Wayland session".to_owned(),
            desktop_names: vec!["KDE".to_owned(), "Rustma".to_owned()],
            kind: SessionKind::Wayland,
            source_path: PathBuf::from("/usr/share/wayland-sessions/plasma-mobile-rust.desktop"),
        });
    }

    sessions
}

/// Splits a `.desktop` `Exec=` string into argv tokens while stripping Freedesktop
/// field codes such as `%u` or `%F`.
pub fn split_exec_command(exec: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;

    for ch in exec.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            continue;
        }
        match ch {
            '\\' if !in_single => {
                escaped = true;
            }
            '\'' if !in_double => {
                in_single = !in_single;
            }
            '"' if !in_single => {
                in_double = !in_double;
            }
            c if c.is_whitespace() && !in_single && !in_double => {
                if !current.is_empty() {
                    args.push(std::mem::take(&mut current));
                }
            }
            _ => current.push(ch),
        }
    }
    if !current.is_empty() {
        args.push(current);
    }

    args.into_iter()
        .filter(|tok| {
            !(tok.len() == 2
                && tok.starts_with('%')
                && matches!(
                    tok.as_bytes()[1],
                    b'f' | b'F' | b'u' | b'U' | b'i' | b'c' | b'k' | b'd' | b'D' | b'n' | b'N'
                ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_desktop_file_and_ignores_localized_keys_and_actions() {
        let content = "\
[Desktop Entry]
Type=Application
Name=Plasma Mobile (Rust)
Name[uk]=Plasma Mobile (Rust) UK
Comment=Standalone Slint-based Rustma Plasma Mobile Wayland session
Exec=/usr/bin/start-plasma-mobile-rust
DesktopNames=KDE;Rustma;

[Desktop Action Extra]
Name=Ignored Action
Exec=/bin/false
";
        let session = parse_desktop_session(
            "plasma-mobile-rust",
            content,
            SessionKind::Wayland,
            PathBuf::from("/usr/share/wayland-sessions/plasma-mobile-rust.desktop"),
        )
        .expect("session should parse");

        assert_eq!(session.id, "plasma-mobile-rust");
        assert_eq!(session.name, "Plasma Mobile (Rust)");
        assert_eq!(session.exec, "/usr/bin/start-plasma-mobile-rust");
        assert_eq!(session.desktop_names, vec!["KDE", "Rustma"]);
        assert_eq!(session.kind, SessionKind::Wayland);
    }

    #[test]
    fn skips_hidden_and_nodisplay_sessions() {
        let hidden = "[Desktop Entry]\nName=Hidden\nExec=/bin/true\nHidden=true\n";
        assert!(parse_desktop_session("hidden", hidden, SessionKind::Wayland, PathBuf::new()).is_none());

        let nodisplay = "[Desktop Entry]\nName=NoDisplay\nExec=/bin/true\nNoDisplay=true\n";
        assert!(parse_desktop_session("nd", nodisplay, SessionKind::X11, PathBuf::new()).is_none());
    }

    #[test]
    fn sorts_plasma_mobile_rust_first_then_wayland_then_x11() {
        let mut sessions = vec![
            DesktopSession {
                id: "xfce".into(),
                name: "Xfce Session".into(),
                exec: "startxfce4".into(),
                comment: String::new(),
                desktop_names: vec!["XFCE".into()],
                kind: SessionKind::X11,
                source_path: PathBuf::new(),
            },
            DesktopSession {
                id: "plasma".into(),
                name: "Plasma (Wayland)".into(),
                exec: "startplasma-wayland".into(),
                comment: String::new(),
                desktop_names: vec!["KDE".into()],
                kind: SessionKind::Wayland,
                source_path: PathBuf::new(),
            },
            DesktopSession {
                id: "gnome".into(),
                name: "GNOME".into(),
                exec: "gnome-session".into(),
                comment: String::new(),
                desktop_names: vec!["GNOME".into()],
                kind: SessionKind::Wayland,
                source_path: PathBuf::new(),
            },
            DesktopSession {
                id: "plasma-mobile-rust".into(),
                name: "Plasma Mobile (Rust)".into(),
                exec: "start-plasma-mobile-rust".into(),
                comment: String::new(),
                desktop_names: vec!["KDE".into(), "Rustma".into()],
                kind: SessionKind::Wayland,
                source_path: PathBuf::new(),
            },
            DesktopSession {
                id: "i3".into(),
                name: "i3".into(),
                exec: "i3".into(),
                comment: String::new(),
                desktop_names: vec!["i3".into()],
                kind: SessionKind::X11,
                source_path: PathBuf::new(),
            },
        ];

        sort_sessions(&mut sessions);

        let ids: Vec<&str> = sessions.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, vec!["plasma-mobile-rust", "gnome", "plasma", "i3", "xfce"]);
    }

    #[test]
    fn splits_exec_with_quotes_and_strips_field_codes() {
        let cmd = split_exec_command("\"/usr/local/bin/my session\" --flag 'arg two' %U");
        assert_eq!(cmd, vec!["/usr/local/bin/my session", "--flag", "arg two"]);
    }
}
