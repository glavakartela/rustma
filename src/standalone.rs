// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Helpers for running Rustma Plasma Mobile as a standalone Wayland desktop
//! environment without KDE Plasma (`plasma-workspace`) or GLib (`gio`).

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Generates a sleek procedural Breeze Dark or Breeze Light wallpaper RGBA buffer
/// so a Plasma-free system without `/usr/share/wallpapers/Next` never renders a
/// broken solid-black background.
pub fn procedural_wallpaper_rgba(width: u32, height: u32, is_light: bool) -> Vec<u8> {
    let w = width.max(1) as usize;
    let h = height.max(1) as usize;
    let mut rgba = vec![0u8; w * h * 4];

    // Breeze-inspired multi-stop base palette + subtle luminous ribbon glows.
    let (top, mid, bot, glow_a, glow_b, ribbon) = if is_light {
        (
            [228.0_f32, 239.0, 248.0],
            [195.0_f32, 222.0, 242.0],
            [157.0_f32, 198.0, 229.0],
            [61.0_f32, 174.0, 233.0],   // Breeze cyan glow
            [126.0_f32, 176.0, 238.0],  // Soft sky glow
            [255.0_f32, 255.0, 255.0],
        )
    } else {
        (
            [17.0_f32, 28.0, 42.0],     // Deep Breeze midnight
            [22.0_f32, 46.0, 68.0],     // Ocean slate
            [14.0_f32, 22.0, 32.0],     // Charcoal indigo
            [41.0_f32, 128.0, 185.0],   // Plasma blue glow
            [29.0_f32, 153.0, 147.0],   // Breeze teal accent glow
            [61.0_f32, 174.0, 233.0],   // Crisp Breeze cyan ribbon
        )
    };

    let inv_w = if w > 1 { 1.0 / (w - 1) as f32 } else { 0.0 };
    let inv_h = if h > 1 { 1.0 / (h - 1) as f32 } else { 0.0 };

    for y in 0..h {
        let ny = y as f32 * inv_h;
        // 3-stop vertical blend
        let base = if ny < 0.5 {
            let t = ny * 2.0;
            [
                top[0] + (mid[0] - top[0]) * t,
                top[1] + (mid[1] - top[1]) * t,
                top[2] + (mid[2] - top[2]) * t,
            ]
        } else {
            let t = (ny - 0.5) * 2.0;
            [
                mid[0] + (bot[0] - mid[0]) * t,
                mid[1] + (bot[1] - mid[1]) * t,
                mid[2] + (bot[2] - mid[2]) * t,
            ]
        };

        for x in 0..w {
            let nx = x as f32 * inv_w;

            // Radial glow 1 (upper-right Breeze blue)
            let dx1 = nx - 0.78;
            let dy1 = ny - 0.24;
            let g1 = (-(dx1 * dx1 * 2.6 + dy1 * dy1 * 2.2)).exp() * if is_light { 0.26 } else { 0.42 };

            // Radial glow 2 (lower-left Breeze teal)
            let dx2 = nx - 0.18;
            let dy2 = ny - 0.72;
            let g2 = (-(dx2 * dx2 * 2.4 + dy2 * dy2 * 2.0)).exp() * if is_light { 0.22 } else { 0.34 };

            // Soft diagonal Next-style geometric light fold
            let wave = (nx * 1.15 - ny * 0.85 + 0.18).sin();
            let fold = (-(wave * wave) * 14.0).exp() * if is_light { 0.24 } else { 0.16 };

            // Second subtle opposing fold
            let wave2 = (nx * 0.70 + ny * 0.95 - 0.82).sin();
            let fold2 = (-(wave2 * wave2) * 18.0).exp() * if is_light { 0.16 } else { 0.10 };

            let mut r = base[0]
                + (glow_a[0] - base[0]) * g1
                + (glow_b[0] - base[0]) * g2
                + (ribbon[0] - base[0]) * (fold + fold2 * 0.6);
            let mut g = base[1]
                + (glow_a[1] - base[1]) * g1
                + (glow_b[1] - base[1]) * g2
                + (ribbon[1] - base[1]) * (fold + fold2 * 0.6);
            let mut b = base[2]
                + (glow_a[2] - base[2]) * g1
                + (glow_b[2] - base[2]) * g2
                + (ribbon[2] - base[2]) * (fold + fold2 * 0.6);

            // Subtle deterministic micro-dither to prevent 8-bit gradient banding
            let dither = (((x.wrapping_mul(37) ^ y.wrapping_mul(17)) & 3) as f32 - 1.5) * 0.35;
            r = (r + dither).clamp(0.0, 255.0);
            g = (g + dither).clamp(0.0, 255.0);
            b = (b + dither).clamp(0.0, 255.0);

            let idx = (y * w + x) * 4;
            rgba[idx] = r.round() as u8;
            rgba[idx + 1] = g.round() as u8;
            rgba[idx + 2] = b.round() as u8;
            rgba[idx + 3] = 255;
        }
    }

    rgba
}

/// Builds an in-memory procedural Breeze wallpaper `slint::Image`.
pub fn procedural_wallpaper_image(is_light: bool) -> slint::Image {
    let (w, h) = (360u32, 720u32);
    let rgba = procedural_wallpaper_rgba(w, h, is_light);
    slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
        &rgba, w, h,
    ))
}

/// Builds a softer, lower-resolution blurred procedural wallpaper `slint::Image`
/// for drawers, folders, and lockscreen/overlay backdrops.
pub fn procedural_blurred_wallpaper_image(is_light: bool) -> slint::Image {
    let (w, h) = (96u32, 192u32);
    let mut rgba = procedural_wallpaper_rgba(w, h, is_light);
    // Slightly darken/soften for readable overlay contrast
    let factor = if is_light { 0.94_f32 } else { 0.78_f32 };
    for px in rgba.chunks_exact_mut(4) {
        px[0] = (px[0] as f32 * factor).clamp(0.0, 255.0) as u8;
        px[1] = (px[1] as f32 * factor).clamp(0.0, 255.0) as u8;
        px[2] = (px[2] as f32 * factor).clamp(0.0, 255.0) as u8;
    }
    slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
        &rgba, w, h,
    ))
}

/// Parsed command specification from a FreeDesktop `.desktop` file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesktopLaunchSpec {
    pub program: String,
    pub args: Vec<String>,
    pub working_dir: Option<PathBuf>,
    pub terminal: bool,
}

/// Parses a FreeDesktop `Exec=` value per the Desktop Entry Specification,
/// splitting quoted/escaped arguments and stripping field codes
/// (`%u`, `%U`, `%f`, `%F`, `%i`, `%c`, `%k`, `%d`, `%D`, `%n`, `%N`, `%v`, `%m`)
/// while unescaping `%%` -> `%`.
pub fn parse_desktop_exec(exec_line: &str) -> Option<(String, Vec<String>)> {
    let mut raw_tokens: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut in_token = false;
    let mut quote: Option<char> = None;
    let mut chars = exec_line.chars().peekable();

    while let Some(ch) = chars.next() {
        match quote {
            Some('"') => {
                if ch == '\\' {
                    if let Some(next) = chars.next() {
                        current.push(next);
                    }
                } else if ch == '"' {
                    quote = None;
                } else {
                    current.push(ch);
                }
            }
            Some('\'') => {
                if ch == '\'' {
                    quote = None;
                } else {
                    current.push(ch);
                }
            }
            Some(_) => unreachable!(),
            None => {
                if ch.is_whitespace() {
                    if in_token {
                        raw_tokens.push(std::mem::take(&mut current));
                        in_token = false;
                    }
                } else if ch == '"' || ch == '\'' {
                    quote = Some(ch);
                    in_token = true;
                } else if ch == '\\' {
                    in_token = true;
                    if let Some(next) = chars.next() {
                        current.push(next);
                    }
                } else {
                    in_token = true;
                    current.push(ch);
                }
            }
        }
    }
    if in_token {
        raw_tokens.push(current);
    }

    let mut cleaned: Vec<String> = Vec::new();
    for tok in raw_tokens {
        let stripped = strip_field_codes(&tok);
        // Drop arguments that consisted solely of a field code (e.g. `%U`, `%f`).
        if stripped.is_empty() && tok.contains('%') {
            continue;
        }
        cleaned.push(stripped);
    }

    let mut iter = cleaned.into_iter();
    let program = iter.next()?;
    if program.is_empty() {
        return None;
    }
    Some((program, iter.collect()))
}

fn strip_field_codes(token: &str) -> String {
    let mut out = String::with_capacity(token.len());
    let mut chars = token.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '%' {
            match chars.peek().copied() {
                Some('%') => {
                    chars.next();
                    out.push('%');
                }
                Some(
                    'f' | 'F' | 'u' | 'U' | 'd' | 'D' | 'n' | 'N' | 'i' | 'c' | 'k' | 'v' | 'm',
                ) => {
                    chars.next();
                }
                _ => out.push('%'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}

/// Parses `[Desktop Entry]` from `.desktop` file contents into a `DesktopLaunchSpec`.
pub fn parse_desktop_entry_str(contents: &str) -> Option<DesktopLaunchSpec> {
    let mut in_entry = false;
    let mut exec_line: Option<String> = None;
    let mut working_dir: Option<PathBuf> = None;
    let mut terminal = false;

    for raw in contents.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_entry = &line[1..line.len() - 1] == "Desktop Entry";
            continue;
        }
        if !in_entry {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key.trim() {
            "Exec" if exec_line.is_none() => exec_line = Some(value.trim().to_owned()),
            "Path" if working_dir.is_none() => {
                let p = value.trim();
                if !p.is_empty() {
                    working_dir = Some(PathBuf::from(p));
                }
            }
            "Terminal" => terminal = value.trim().eq_ignore_ascii_case("true"),
            _ => {}
        }
    }

    let (program, args) = parse_desktop_exec(&exec_line?)?;
    Some(DesktopLaunchSpec {
        program,
        args,
        working_dir,
        terminal,
    })
}

/// Resolves an executable name or stale absolute path to an existing binary path.
pub fn resolve_program_path(program: &str) -> Option<String> {
    let p = Path::new(program);
    if p.is_absolute() && p.is_file() {
        return Some(program.to_owned());
    }
    let name = if p.is_absolute() {
        p.file_name()?.to_str()?
    } else {
        program
    };
    let mut candidates = Vec::new();
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join(name));
        }
    }
    if let Some(home) = env::var_os("HOME") {
        candidates.push(PathBuf::from(home).join(".local/bin").join(name));
    }
    candidates.push(PathBuf::from("/usr/lib/rustma").join(name));
    candidates.push(PathBuf::from("/usr/local/bin").join(name));
    candidates.push(PathBuf::from("/usr/bin").join(name));
    if let Ok(path_var) = env::var("PATH") {
        for dir in env::split_paths(&path_var) {
            candidates.push(dir.join(name));
        }
    }
    candidates
        .into_iter()
        .find(|c| c.is_file())
        .map(|c| c.to_string_lossy().into_owned())
}

/// Parses a `.desktop` file and resolves its `Exec=` executable path.
pub fn resolve_desktop_spec(desktop_path: &Path) -> Option<DesktopLaunchSpec> {
    let contents = fs::read_to_string(desktop_path).ok()?;
    let mut spec = parse_desktop_entry_str(&contents)?;
    if let Some(resolved) = resolve_program_path(&spec.program) {
        spec.program = resolved;
    }
    Some(spec)
}

fn resolve_missing_program(program: &str) -> Option<String> {
    let p = Path::new(program);
    if !p.is_absolute() || p.is_file() {
        return None;
    }
    resolve_program_path(program)
}

/// Launches a `.desktop` file: parses `Exec=` first so stale absolute paths
/// (e.g. from a moved checkout) still resolve to installed binaries in
/// `~/.local/bin` or `PATH`, tries `gio launch` when the entry's target exists,
/// and falls back directly to spawning `Exec=` on minimal systems without GLib.
pub fn launch_desktop_file(desktop_path: &Path) -> Result<(), String> {
    let parsed = fs::read_to_string(desktop_path)
        .ok()
        .and_then(|c| parse_desktop_entry_str(&c));

    if let Some(mut spec) = parsed {
        if let Some(resolved) = resolve_missing_program(&spec.program) {
            spec.program = resolved;
            return spawn_launch_spec(&spec);
        }
        if Path::new(&spec.program).is_absolute() && !Path::new(&spec.program).is_file() {
            return Err(format!(
                "executable '{}' not found for {}",
                spec.program,
                desktop_path.display()
            ));
        }
        if let Ok(mut child) = Command::new("gio")
            .arg("launch")
            .arg(desktop_path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            return Ok(());
        }
        return spawn_launch_spec(&spec);
    }

    if let Ok(mut child) = Command::new("gio")
        .arg("launch")
        .arg(desktop_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        return Ok(());
    }

    Err(format!("no valid Exec= in {}", desktop_path.display()))
}

/// Spawns a parsed `DesktopLaunchSpec` directly without `gio`.
pub fn spawn_launch_spec(spec: &DesktopLaunchSpec) -> Result<(), String> {
    if spec.terminal {
        for (term, flag) in [
            ("rustma-qmlkonsole", "-e"),
            ("konsole", "-e"),
            ("foot", "-e"),
            ("kitty", "-e"),
            ("alacritty", "-e"),
            ("xterm", "-e"),
        ] {
            let mut cmd = Command::new(term);
            cmd.arg(flag).arg(&spec.program).args(&spec.args);
            if let Some(dir) = &spec.working_dir {
                if dir.is_dir() {
                    cmd.current_dir(dir);
                }
            }
            if cmd
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .is_ok()
            {
                return Ok(());
            }
        }
    }

    let mut cmd = Command::new(&spec.program);
    cmd.args(&spec.args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(dir) = &spec.working_dir {
        if dir.is_dir() {
            cmd.current_dir(dir);
        }
    }
    cmd.spawn()
        .map(|_| ())
        .map_err(|e| format!("failed to spawn '{}': {e}", spec.program))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn procedural_wallpaper_generates_non_black_gradient_dark_and_light() {
        for is_light in [false, true] {
            let rgba = procedural_wallpaper_rgba(64, 128, is_light);
            assert_eq!(rgba.len(), 64 * 128 * 4);
            // Every pixel must be fully opaque.
            assert!(rgba.chunks_exact(4).all(|px| px[3] == 255));
            // Must not be flat solid black or a single flat color.
            let first = &rgba[0..3];
            let mid = &rgba[(64 * 64 + 32) * 4..(64 * 64 + 32) * 4 + 3];
            let last = &rgba[(64 * 127 + 63) * 4..(64 * 127 + 63) * 4 + 3];
            assert!(
                first != mid || mid != last,
                "gradient should vary across pixels"
            );
            let sum: u64 = rgba
                .chunks_exact(4)
                .map(|px| px[0] as u64 + px[1] as u64 + px[2] as u64)
                .sum();
            let avg = sum as f64 / (64.0 * 128.0 * 3.0);
            if is_light {
                assert!(avg > 150.0, "light wallpaper should be bright (avg={avg})");
            } else {
                assert!(avg > 18.0 && avg < 140.0, "dark wallpaper should be rich dark gradient (avg={avg})");
            }
        }
    }

    #[test]
    fn parses_desktop_exec_and_strips_field_codes() {
        let (prog, args) = parse_desktop_exec("firefox --new-window %u").unwrap();
        assert_eq!(prog, "firefox");
        assert_eq!(args, vec!["--new-window"]);

        let (prog, args) =
            parse_desktop_exec("\"/usr/bin/my app\" --title \"Hello %c\" %F %i %k --flag=100%%")
                .unwrap();
        assert_eq!(prog, "/usr/bin/my app");
        assert_eq!(args, vec!["--title", "Hello ", "--flag=100%"]);

        let (prog, args) = parse_desktop_exec("env FOO=bar plasma-settings -m kcm_wifi %U").unwrap();
        assert_eq!(prog, "env");
        assert_eq!(args, vec!["FOO=bar", "plasma-settings", "-m", "kcm_wifi"]);
    }

    #[test]
    fn parses_full_desktop_entry_without_gio() {
        let desktop = r#"
[Desktop Entry]
Type=Application
Name=Files
Exec=dolphin --select %U
Path=/tmp
Terminal=false

[Desktop Action NewWindow]
Exec=dolphin --new-window
"#;
        let spec = parse_desktop_entry_str(desktop).unwrap();
        assert_eq!(spec.program, "dolphin");
        assert_eq!(spec.args, vec!["--select"]);
        assert_eq!(spec.working_dir, Some(PathBuf::from("/tmp")));
        assert!(!spec.terminal);
    }
}
