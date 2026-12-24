// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Size-aware freedesktop icon lookup.
//!
//! The old lookups returned the *first* file that existed while walking a fixed
//! list of themes, so a 16 px PNG from `hicolor` beat the scalable SVG from the
//! real theme and icons came out blurry. Here every theme directory is scanned
//! once (cached), all candidates are scored and the best one wins:
//!
//!   * SVG always beats PNG (it can be rasterised at any size),
//!   * between PNGs the one closest to the wanted size wins, upscaling is
//!     penalised much harder than downscaling,
//!   * earlier themes in the chain and earlier contexts win ties.

use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// Contexts holding monochrome (recolourable) icons.
pub const MONO_CONTEXTS: &[&str] = &["status", "actions", "devices", "panel", "preferences", "categories", "places"];
/// Contexts holding full-colour application icons.
pub const APP_CONTEXTS: &[&str] = &[
    "apps",
    "places",
    "categories",
    "devices",
    "preferences",
    "actions",
    "status",
    "mimetypes",
];

#[derive(Clone)]
struct Dir {
    path: PathBuf,
    context: String,
}

fn data_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let home = env::var_os("HOME").map(PathBuf::from);
    if let Some(data) = env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        dirs.push(PathBuf::from(data));
    } else if let Some(home) = &home {
        dirs.push(home.join(".local/share"));
    }
    for dir in env::var("XDG_DATA_DIRS")
        .unwrap_or_else(|_| "/usr/local/share:/usr/share".to_owned())
        .split(':')
        .filter(|d| !d.is_empty())
    {
        dirs.push(PathBuf::from(dir));
    }
    if let Some(home) = &home {
        dirs.push(home.join(".local/share/flatpak/exports/share"));
    }
    dirs.push(PathBuf::from("/var/lib/flatpak/exports/share"));
    dirs
}

/// Parses `"48x48"`, `"48"`, `"24x24@2"` -> `(design_size, pixel_size)`.
/// `"scalable"`/`"symbolic"` -> `Some((0, 0))`.
fn parse_size_pair(name: &str) -> Option<(u32, u32)> {
    if name == "scalable" || name == "symbolic" {
        return Some((0, 0));
    }
    let mut parts = name.split('@');
    let base = parts.next()?;
    let scale = parts
        .next()
        .and_then(|s| s.trim_end_matches('x').parse::<u32>().ok())
        .unwrap_or(1);
    let design = base.split('x').next()?.parse::<u32>().ok()?;
    Some((design, design * scale))
}

fn parse_size(name: &str) -> Option<u32> {
    parse_size_pair(name).map(|(_, px)| px)
}

fn scan_theme(root: &Path) -> Vec<Dir> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, Vec<Dir>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(found) = cache.lock().ok().and_then(|c| c.get(root).cloned()) {
        return found;
    }

    let mut out = Vec::new();
    if let Ok(level1) = fs::read_dir(root) {
        for e1 in level1.flatten() {
            let p1 = e1.path();
            if !p1.is_dir() {
                continue;
            }
            let n1 = e1.file_name().to_string_lossy().into_owned();
            let Ok(level2) = fs::read_dir(&p1) else { continue };
            for e2 in level2.flatten() {
                let p2 = e2.path();
                if !p2.is_dir() {
                    continue;
                }
                let n2 = e2.file_name().to_string_lossy().into_owned();
                // "48x48/apps" (hicolor style) or "apps/48" (breeze style)
                let context = if parse_size(&n1).is_some() {
                    n2
                } else if parse_size(&n2).is_some() {
                    n1.clone()
                } else {
                    continue;
                };
                out.push(Dir { path: p2, context });
            }
        }
    }
    if let Ok(mut c) = cache.lock() {
        c.insert(root.to_path_buf(), out.clone());
    }
    out
}

fn dir_size_pair(path: &Path) -> (u32, u32) {
    path.components()
        .rev()
        .take(2)
        .filter_map(|c| parse_size_pair(&c.as_os_str().to_string_lossy()))
        .next()
        .unwrap_or((0, 0))
}

/// Icon theme chain, best first. `dark` prefers the dark variant of Breeze.
pub fn theme_chain(dark: bool) -> Vec<String> {
    let mut chain: Vec<String> = Vec::new();
    if let Some(user) = user_icon_theme() {
        chain.push(user);
    }
    if dark {
        chain.push("breeze-dark".into());
    }
    for t in ["breeze", "breeze-dark", "Qogir", "Papirus", "Adwaita", "hicolor"] {
        chain.push(t.into());
    }
    let mut seen = std::collections::HashSet::new();
    chain.retain(|t| seen.insert(t.clone()));
    chain
}

fn user_icon_theme() -> Option<String> {
    static THEME: OnceLock<Option<String>> = OnceLock::new();
    THEME
        .get_or_init(|| {
            let home = env::var_os("HOME").map(PathBuf::from)?;
            let text = fs::read_to_string(home.join(".config/kdeglobals")).ok()?;
            let mut in_icons = false;
            for line in text.lines() {
                let line = line.trim();
                if line.starts_with('[') {
                    in_icons = line == "[Icons]";
                } else if in_icons {
                    if let Some(v) = line.strip_prefix("Theme=") {
                        let v = v.trim();
                        if !v.is_empty() {
                            return Some(v.to_owned());
                        }
                    }
                }
            }
            None
        })
        .clone()
}

/// Finds the best file for `name` in `contexts` for roughly `target` px.
pub fn find(name: &str, contexts: &[&str], target: u32, themes: &[String]) -> Option<PathBuf> {
    let direct = Path::new(name);
    if direct.is_absolute() {
        return direct.is_file().then(|| direct.to_path_buf());
    }

    static RESULTS: OnceLock<Mutex<HashMap<String, Option<PathBuf>>>> = OnceLock::new();
    let results = RESULTS.get_or_init(|| Mutex::new(HashMap::new()));
    let key = format!("{name}|{}|{target}|{}", contexts.join(","), themes.join(","));
    if let Some(hit) = results.lock().ok().and_then(|r| r.get(&key).cloned()) {
        return hit;
    }

    let bases = data_dirs();
    let mut best: Option<(u32, PathBuf)> = None;
    for (rank, theme) in themes.iter().enumerate() {
        for base in &bases {
            let root = base.join("icons").join(theme);
            if !root.is_dir() {
                continue;
            }
            for dir in scan_theme(&root) {
                let Some(ctx_idx) = contexts.iter().position(|c| *c == dir.context) else {
                    continue;
                };
                let (design, size) = dir_size_pair(&dir.path);
                let is_symbolic_dir = dir
                    .path
                    .components()
                    .rev()
                    .take(2)
                    .any(|c| c.as_os_str().to_string_lossy().eq_ignore_ascii_case("symbolic"));
                for ext in ["svg", "svgz", "png"] {
                    let file = dir.path.join(format!("{name}.{ext}"));
                    if !file.is_file() {
                        continue;
                    }
                    let score = if ext == "png" {
                        let pen = if size >= target {
                            (size - target) / 2
                        } else {
                            (target - size) * 4
                        };
                        200 + pen
                    } else {
                        // SVGs in Breeze have different artwork per design size:
                        // 16/22/24 are simplified monochrome/schematic icons while 48/64/96
                        // (and scalable) are full-detail colour icons.
                        let size_pen = if design == 0 {
                            // scalable/symbolic directory
                            if is_symbolic_dir && target >= 32 { 60 } else { 4 }
                        } else if target >= 32 {
                            // Prefer detailed 48/64/96/128 icons; strongly avoid 16/22/24!
                            if design >= 48 {
                                (design.abs_diff(target.clamp(48, 96))) / 8
                            } else if design >= 32 {
                                25
                            } else {
                                // 16 / 22 / 24 simplified icons should lose to 48+ SVGs AND good PNGs
                                180 + (32 - design) * 4
                            }
                        } else {
                            // Small status/action icons: prefer 22/24/32/16 matching target
                            design.abs_diff(target.clamp(16, 24))
                        };
                        size_pen
                    } + rank as u32 * 5
                        + ctx_idx as u32 * 2;
                    if best.as_ref().map(|(s, _)| score < *s).unwrap_or(true) {
                        best = Some((score, file));
                    }
                }
            }
        }
    }

    let found = best.map(|(_, p)| p).or_else(|| {
        for base in &bases {
            for ext in ["svg", "png"] {
                let p = base.join("pixmaps").join(format!("{name}.{ext}"));
                if p.is_file() {
                    return Some(p);
                }
            }
        }
        None
    });
    if let Ok(mut r) = results.lock() {
        r.insert(key, found.clone());
    }
    found
}
