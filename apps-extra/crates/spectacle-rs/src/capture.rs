// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

use rustma_extra_common::util::{format_bytes, format_system_time, home_dir};
use std::collections::HashMap;
use std::env;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::unix::io::{AsFd, FromRawFd, RawFd};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};
use zbus::blocking::Connection;
use zbus::zvariant::{Fd, OwnedValue, Value};

const KWIN_SCREENSHOT2_SERVICE: &str = "org.kde.KWin.ScreenShot2";
const KWIN_SCREENSHOT2_PATH: &str = "/org/kde/KWin/ScreenShot2";
const KWIN_SCREENSHOT2_INTERFACE: &str = "org.kde.KWin.ScreenShot2";

pub const DELAY_PRESETS: [u32; 4] = [0, 3, 5, 10];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureMode {
    FullScreen,
    ActiveWindow,
}

impl CaptureMode {
    pub fn from_index(idx: i32) -> Self {
        match idx {
            1 => Self::ActiveWindow,
            _ => Self::FullScreen,
        }
    }

    pub fn parse_str(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "fullscreen" | "full" | "full-screen" | "full_screen" | "screen" | "0" => {
                Some(Self::FullScreen)
            }
            "activewindow" | "active" | "window" | "active-window" | "active_window" | "1" => {
                Some(Self::ActiveWindow)
            }
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::FullScreen => "Full Screen",
            Self::ActiveWindow => "Active Window",
        }
    }
}

/// Parses a delay value such as `"0"`, `"3s"`, `"5"`, `"10s"`.
pub fn parse_delay_secs(raw: &str) -> Option<u32> {
    let trimmed = raw.trim().to_ascii_lowercase();
    let num_str = trimmed.strip_suffix('s').unwrap_or(&trimmed).trim();
    let val = num_str.parse::<u32>().ok()?;
    if val <= 60 {
        Some(val)
    } else {
        None
    }
}

pub fn delay_from_preset_index(idx: i32) -> u32 {
    DELAY_PRESETS
        .get(idx.max(0) as usize)
        .copied()
        .unwrap_or(0)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenshotEntry {
    pub path: PathBuf,
    pub filename: String,
    pub size_bytes: u64,
    pub size_text: String,
    pub modified_text: String,
    pub modified_secs: u64,
}

#[derive(Debug, Clone)]
pub struct CaptureResult {
    pub path: PathBuf,
    pub backend: &'static str,
}

/// Generates a standard Spectacle filename: `Screenshot_YYYYMMDD_HHMMSS.png`.
pub fn generate_screenshot_filename(unix_secs: i64) -> String {
    let stamp = rustma_kit::timefmt::format_ymd_hms_compact(unix_secs).replace('-', "_");
    format!("Screenshot_{stamp}.png")
}

/// Resolves a non-colliding screenshot path in `dir` for the given timestamp.
pub fn unique_screenshot_path(dir: &Path, unix_secs: i64) -> PathBuf {
    let base_name = generate_screenshot_filename(unix_secs);
    let candidate = dir.join(&base_name);
    if !candidate.exists() {
        return candidate;
    }
    let stem = base_name.trim_end_matches(".png");
    for suffix in 1u32..1000 {
        let next = dir.join(format!("{stem}_{suffix}.png"));
        if !next.exists() {
            return next;
        }
    }
    candidate
}

pub fn pictures_location() -> PathBuf {
    if let Ok(dir) = env::var("XDG_PICTURES_DIR") {
        if !dir.trim().is_empty() {
            return PathBuf::from(dir);
        }
    }

    let home = home_dir();
    let config_dir = env::var("XDG_CONFIG_HOME")
        .ok()
        .filter(|d| !d.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".config"));

    if let Ok(contents) = fs::read_to_string(config_dir.join("user-dirs.dirs")) {
        for line in contents.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("XDG_PICTURES_DIR=") {
                let unquoted = rest.trim().trim_matches('"');
                let expanded = if let Some(suffix) = unquoted.strip_prefix("$HOME") {
                    format!("{}{suffix}", home.display())
                } else {
                    unquoted.to_owned()
                };
                if !expanded.is_empty() {
                    return PathBuf::from(expanded);
                }
            }
        }
    }

    home.join("Pictures")
}

pub fn screenshots_dir() -> PathBuf {
    pictures_location().join("Screenshots")
}

pub fn is_screenshot_image(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "webp"
    )
}

/// Lists screenshot image files in `dir`, newest first, up to `limit` entries.
pub fn list_recent_screenshots(dir: &Path, limit: usize) -> Vec<ScreenshotEntry> {
    let Ok(read_dir) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    for item in read_dir.flatten() {
        let path = item.path();
        if !path.is_file() || !is_screenshot_image(&path) {
            continue;
        }
        let Ok(meta) = item.metadata() else {
            continue;
        };
        let size_bytes = meta.len();
        let modified = meta.modified().unwrap_or(UNIX_EPOCH);
        let modified_secs = modified
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let filename = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        entries.push(ScreenshotEntry {
            path,
            filename,
            size_bytes,
            size_text: format_bytes(size_bytes),
            modified_text: format_system_time(modified),
            modified_secs,
        });
    }

    entries.sort_by(|a, b| {
        b.modified_secs
            .cmp(&a.modified_secs)
            .then_with(|| b.filename.cmp(&a.filename))
    });
    if entries.len() > limit {
        entries.truncate(limit);
    }
    entries
}

pub fn expand_tilde(input: &str) -> PathBuf {
    let trimmed = input.trim();
    if trimmed == "~" {
        return home_dir();
    }
    if let Some(rest) = trimmed.strip_prefix("~/") {
        return home_dir().join(rest);
    }
    PathBuf::from(trimmed)
}

/// Captures a screenshot and writes PNG output to `target_path`.
/// Tries KWin `org.kde.KWin.ScreenShot2` D-Bus first, then `grim`, then `spectacle -b`.
pub fn capture_screenshot(mode: CaptureMode, target_path: &Path) -> Result<CaptureResult, String> {
    if let Some(parent) = target_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create directory {}: {e}", parent.display()))?;
    }

    let mut errors = Vec::new();

    match capture_via_kwin_dbus(mode, target_path) {
        Ok(()) => {
            return Ok(CaptureResult {
                path: target_path.to_path_buf(),
                backend: "KWin ScreenShot2 D-Bus",
            });
        }
        Err(err) => errors.push(format!("KWin D-Bus: {err}")),
    }

    if mode == CaptureMode::FullScreen {
        match capture_via_grim(target_path) {
            Ok(()) => {
                return Ok(CaptureResult {
                    path: target_path.to_path_buf(),
                    backend: "grim",
                });
            }
            Err(err) => errors.push(format!("grim: {err}")),
        }
    }

    match capture_via_spectacle_cli(mode, target_path) {
        Ok(()) => {
            return Ok(CaptureResult {
                path: target_path.to_path_buf(),
                backend: "spectacle CLI",
            });
        }
        Err(err) => errors.push(format!("spectacle: {err}")),
    }

    Err(format!(
        "Screenshot capture failed across all backends ({})",
        errors.join("; ")
    ))
}

fn capture_via_kwin_dbus(mode: CaptureMode, target_path: &Path) -> Result<(), String> {
    let conn = Connection::session().map_err(|e| format!("session bus unavailable: {e}"))?;

    match mode {
        CaptureMode::FullScreen => {
            if let Ok((meta, raw_bytes)) = kwin_call_capture_workspace(&conn) {
                return save_raw_kwin_image(&meta, &raw_bytes, target_path);
            }
            let screen = first_connected_drm_output();
            let (meta, raw_bytes) = kwin_call_capture_screen(&conn, &screen)?;
            save_raw_kwin_image(&meta, &raw_bytes, target_path)
        }
        CaptureMode::ActiveWindow => {
            let (meta, raw_bytes) = kwin_call_capture_active_window(&conn)?;
            save_raw_kwin_image(&meta, &raw_bytes, target_path)
        }
    }
}

fn open_cloexec_pipe() -> Result<(RawFd, File), String> {
    let mut fds = [0 as libc::c_int; 2];
    // SAFETY: `fds` is a valid 2-element array of `c_int`.
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        return Err(format!("pipe2 failed: {}", io::Error::last_os_error()));
    }
    // SAFETY: `fds[1]` is a newly opened write end owned by the returned `File`.
    let write_end = unsafe { File::from_raw_fd(fds[1]) };
    Ok((fds[0], write_end))
}

fn kwin_call_capture_workspace(
    conn: &Connection,
) -> Result<(HashMap<String, OwnedValue>, Vec<u8>), String> {
    let (read_fd, write_end) = open_cloexec_pipe()?;
    let mut options: HashMap<&str, Value<'_>> = HashMap::new();
    options.insert("native-resolution", Value::from(true));
    options.insert("include-cursor", Value::from(false));

    let fd_arg = Fd::from(write_end.as_fd());
    let reply = conn.call_method(
        Some(KWIN_SCREENSHOT2_SERVICE),
        KWIN_SCREENSHOT2_PATH,
        Some(KWIN_SCREENSHOT2_INTERFACE),
        "CaptureWorkspace",
        &(options, fd_arg),
    );
    drop(write_end);

    finish_kwin_pipe_reply(reply, read_fd)
}

fn kwin_call_capture_screen(
    conn: &Connection,
    screen_name: &str,
) -> Result<(HashMap<String, OwnedValue>, Vec<u8>), String> {
    let (read_fd, write_end) = open_cloexec_pipe()?;
    let mut options: HashMap<&str, Value<'_>> = HashMap::new();
    options.insert("native-resolution", Value::from(true));
    options.insert("include-cursor", Value::from(false));

    let fd_arg = Fd::from(write_end.as_fd());
    let reply = conn.call_method(
        Some(KWIN_SCREENSHOT2_SERVICE),
        KWIN_SCREENSHOT2_PATH,
        Some(KWIN_SCREENSHOT2_INTERFACE),
        "CaptureScreen",
        &(screen_name, options, fd_arg),
    );
    drop(write_end);

    finish_kwin_pipe_reply(reply, read_fd)
}

fn kwin_call_capture_active_window(
    conn: &Connection,
) -> Result<(HashMap<String, OwnedValue>, Vec<u8>), String> {
    let (read_fd, write_end) = open_cloexec_pipe()?;
    let mut options: HashMap<&str, Value<'_>> = HashMap::new();
    options.insert("include-decoration", Value::from(true));
    options.insert("include-shadow", Value::from(true));
    options.insert("native-resolution", Value::from(true));

    let fd_arg = Fd::from(write_end.as_fd());
    let reply = conn.call_method(
        Some(KWIN_SCREENSHOT2_SERVICE),
        KWIN_SCREENSHOT2_PATH,
        Some(KWIN_SCREENSHOT2_INTERFACE),
        "CaptureActiveWindow",
        &(options, fd_arg),
    );
    drop(write_end);

    finish_kwin_pipe_reply(reply, read_fd)
}

fn finish_kwin_pipe_reply(
    reply: zbus::Result<zbus::Message>,
    read_fd: RawFd,
) -> Result<(HashMap<String, OwnedValue>, Vec<u8>), String> {
    // SAFETY: `read_fd` is owned here and closed automatically when `read_file` drops.
    let mut read_file = unsafe { File::from_raw_fd(read_fd) };
    let msg = reply.map_err(|e| format!("method call failed: {e}"))?;
    let meta: HashMap<String, OwnedValue> = msg
        .body()
        .deserialize()
        .map_err(|e| format!("invalid metadata reply: {e}"))?;

    let mut raw = Vec::new();
    read_file
        .read_to_end(&mut raw)
        .map_err(|e| format!("failed reading pixel stream: {e}"))?;
    Ok((meta, raw))
}

fn meta_u32(meta: &HashMap<String, OwnedValue>, key: &str) -> Option<u32> {
    let val = meta.get(key)?;
    extract_u32(&**val)
}

fn extract_u32(v: &Value<'_>) -> Option<u32> {
    match v {
        Value::U32(n) => Some(*n),
        Value::I32(n) => u32::try_from(*n).ok(),
        Value::U64(n) => u32::try_from(*n).ok(),
        Value::I64(n) => u32::try_from(*n).ok(),
        Value::U16(n) => Some(u32::from(*n)),
        Value::U8(n) => Some(u32::from(*n)),
        Value::Value(inner) => extract_u32(inner),
        _ => None,
    }
}

fn meta_str<'a>(meta: &'a HashMap<String, OwnedValue>, key: &str) -> Option<&'a str> {
    let val = meta.get(key)?;
    match &**val {
        Value::Str(s) => Some(s.as_str()),
        Value::Value(inner) => match &**inner {
            Value::Str(s) => Some(s.as_str()),
            _ => None,
        },
        _ => None,
    }
}

fn save_raw_kwin_image(
    meta: &HashMap<String, OwnedValue>,
    raw: &[u8],
    target_path: &Path,
) -> Result<(), String> {
    if let Some(kind) = meta_str(meta, "type") {
        if kind != "raw" {
            return Err(format!("unsupported KWin metadata type: {kind}"));
        }
    }
    let width = meta_u32(meta, "width").ok_or("missing width in KWin metadata")?;
    let height = meta_u32(meta, "height").ok_or("missing height in KWin metadata")?;
    let format = meta_u32(meta, "format").ok_or("missing format in KWin metadata")?;
    let stride = meta_u32(meta, "stride").map(|s| s as usize);

    let rgba = convert_qimage_to_rgba8(width, height, format, stride, raw)?;
    write_rgba_png(target_path, width, height, &rgba)
}

pub fn convert_qimage_to_rgba8(
    width: u32,
    height: u32,
    format: u32,
    explicit_stride: Option<usize>,
    data: &[u8],
) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 {
        return Err("empty image dimensions".to_string());
    }
    let bpp = match format {
        4 | 5 | 6 | 17 | 18 | 19 => 4usize,
        13 | 26 => 3usize,
        24 => 1usize,
        other => return Err(format!("unsupported QImage format: {other}")),
    };
    let w = width as usize;
    let h = height as usize;
    let min_row = w.checked_mul(bpp).ok_or("image row overflow")?;
    let bytes_per_line = explicit_stride.unwrap_or_else(|| (min_row + 3) & !3);
    if bytes_per_line < min_row {
        return Err("invalid image stride".to_string());
    }
    let needed = bytes_per_line
        .checked_mul(h)
        .ok_or("image buffer size overflow")?;
    if data.len() < needed {
        return Err(format!(
            "truncated pixel stream: got {} bytes, expected at least {needed}",
            data.len()
        ));
    }

    let mut out = Vec::with_capacity(w * h * 4);
    match format {
        4 | 5 | 6 => {
            for y in 0..h {
                let row = &data[y * bytes_per_line..];
                for x in 0..w {
                    let px = u32::from_ne_bytes([
                        row[x * 4],
                        row[x * 4 + 1],
                        row[x * 4 + 2],
                        row[x * 4 + 3],
                    ]);
                    let mut r = ((px >> 16) & 0xff) as u8;
                    let mut g = ((px >> 8) & 0xff) as u8;
                    let mut b = (px & 0xff) as u8;
                    let a = if format == 4 {
                        0xff
                    } else {
                        ((px >> 24) & 0xff) as u8
                    };
                    if format == 6 && a > 0 && a < 255 {
                        r = unpremultiply(r, a);
                        g = unpremultiply(g, a);
                        b = unpremultiply(b, a);
                    }
                    out.extend_from_slice(&[r, g, b, a]);
                }
            }
        }
        17 | 18 | 19 => {
            for y in 0..h {
                let row = &data[y * bytes_per_line..];
                for x in 0..w {
                    let mut r = row[x * 4];
                    let mut g = row[x * 4 + 1];
                    let mut b = row[x * 4 + 2];
                    let a = if format == 19 { 0xff } else { row[x * 4 + 3] };
                    if format == 18 && a > 0 && a < 255 {
                        r = unpremultiply(r, a);
                        g = unpremultiply(g, a);
                        b = unpremultiply(b, a);
                    }
                    out.extend_from_slice(&[r, g, b, a]);
                }
            }
        }
        13 => {
            for y in 0..h {
                let row = &data[y * bytes_per_line..];
                for x in 0..w {
                    out.extend_from_slice(&[row[x * 3], row[x * 3 + 1], row[x * 3 + 2], 0xff]);
                }
            }
        }
        26 => {
            for y in 0..h {
                let row = &data[y * bytes_per_line..];
                for x in 0..w {
                    out.extend_from_slice(&[row[x * 3 + 2], row[x * 3 + 1], row[x * 3], 0xff]);
                }
            }
        }
        24 => {
            for y in 0..h {
                let row = &data[y * bytes_per_line..];
                for &v in &row[..w] {
                    out.extend_from_slice(&[v, v, v, 0xff]);
                }
            }
        }
        _ => unreachable!(),
    }

    Ok(out)
}

fn unpremultiply(channel: u8, alpha: u8) -> u8 {
    let a = alpha as u16;
    ((channel as u16 * 255 + (a / 2)) / a).min(255) as u8
}

pub fn write_rgba_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
    let file = File::create(path).map_err(|e| format!("create {}: {e}", path.display()))?;
    let mut encoder = png::Encoder::new(io::BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder
        .write_header()
        .map_err(|e| format!("PNG header error: {e}"))?;
    writer
        .write_image_data(rgba)
        .map_err(|e| format!("PNG write error: {e}"))
}

fn first_connected_drm_output() -> String {
    if let Ok(entries) = fs::read_dir("/sys/class/drm") {
        let mut connected = Vec::new();
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            if let Some((_, connector)) = name_str.split_once('-') {
                let status_path = entry.path().join("status");
                if let Ok(status) = fs::read_to_string(status_path) {
                    if status.trim() == "connected" {
                        connected.push(connector.to_owned());
                    }
                }
            }
        }
        connected.sort();
        if let Some(first) = connected.into_iter().next() {
            return first;
        }
    }
    String::new()
}

fn capture_via_grim(target_path: &Path) -> Result<(), String> {
    let status = Command::new("grim")
        .arg(target_path)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("exec error: {e}"))?;
    if status.status.success() && target_path.exists() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&status.stderr).trim().to_string();
        Err(if stderr.is_empty() {
            format!("exit code {:?}", status.status.code())
        } else {
            stderr
        })
    }
}

fn capture_via_spectacle_cli(mode: CaptureMode, target_path: &Path) -> Result<(), String> {
    let mode_flag = match mode {
        CaptureMode::FullScreen => "-f",
        CaptureMode::ActiveWindow => "-a",
    };
    let output = Command::new("spectacle")
        .args(["-b", "-n", mode_flag, "-o"])
        .arg(target_path)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("exec error: {e}"))?;
    if output.status.success() && target_path.exists() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(if stderr.is_empty() {
            format!("exit code {:?}", output.status.code())
        } else {
            stderr
        })
    }
}

/// Copies a PNG file to the Wayland clipboard using `wl-copy --type image/png`.
pub fn copy_image_to_clipboard(path: &Path) -> Result<(), String> {
    let bytes = fs::read(path).map_err(|e| format!("read image failed: {e}"))?;
    let mut child = Command::new("wl-copy")
        .args(["--type", "image/png"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Could not launch wl-copy: {e}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(&bytes)
            .map_err(|e| format!("Failed writing PNG to wl-copy: {e}"))?;
    }

    let output = child
        .wait_with_output()
        .map_err(|e| format!("wl-copy wait failed: {e}"))?;
    if output.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(if err.is_empty() {
            "wl-copy exited with an error".to_string()
        } else {
            err
        })
    }
}

pub fn save_screenshot_as(src: &Path, dest: &Path) -> Result<PathBuf, String> {
    if let Some(parent) = dest.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Could not create folder {}: {e}", parent.display()))?;
        }
    }
    fs::copy(src, dest).map_err(|e| format!("Could not save to {}: {e}", dest.display()))?;
    Ok(dest.to_path_buf())
}

pub fn delete_screenshot(path: &Path) -> Result<(), String> {
    fs::remove_file(path).map_err(|e| format!("Could not delete {}: {e}", path.display()))
}

pub fn open_screenshots_folder(dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir)
        .map_err(|e| format!("Could not create folder {}: {e}", dir.display()))?;
    Command::new("xdg-open")
        .arg(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Could not launch xdg-open: {e}"))?;
    Ok(())
}

pub fn now_unix_secs() -> i64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(e) => -(e.duration().as_secs() as i64),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_generate_screenshot_filename_format() {
        let name = generate_screenshot_filename(1_797_517_805);
        assert!(name.starts_with("Screenshot_"));
        assert!(name.ends_with(".png"));
        // Length: "Screenshot_" (11) + "YYYYMMDD_HHMMSS" (15) + ".png" (4) = 30
        assert_eq!(name.len(), 30);
        let stamp = &name["Screenshot_".len()..name.len() - ".png".len()];
        assert_eq!(stamp.as_bytes()[8], b'_');
        assert!(stamp
            .bytes()
            .enumerate()
            .all(|(i, b)| i == 8 || b.is_ascii_digit()));
    }

    #[test]
    fn test_mode_and_delay_parsing() {
        assert_eq!(CaptureMode::parse_str("fullscreen"), Some(CaptureMode::FullScreen));
        assert_eq!(CaptureMode::parse_str("Full-Screen"), Some(CaptureMode::FullScreen));
        assert_eq!(CaptureMode::parse_str("active_window"), Some(CaptureMode::ActiveWindow));
        assert_eq!(CaptureMode::parse_str("window"), Some(CaptureMode::ActiveWindow));
        assert_eq!(CaptureMode::parse_str("invalid"), None);

        assert_eq!(parse_delay_secs("0"), Some(0));
        assert_eq!(parse_delay_secs("3s"), Some(3));
        assert_eq!(parse_delay_secs("5S"), Some(5));
        assert_eq!(parse_delay_secs("10s"), Some(10));
        assert_eq!(parse_delay_secs("-1"), None);
        assert_eq!(parse_delay_secs("999s"), None);
        assert_eq!(parse_delay_secs("abc"), None);

        assert_eq!(delay_from_preset_index(0), 0);
        assert_eq!(delay_from_preset_index(1), 3);
        assert_eq!(delay_from_preset_index(2), 5);
        assert_eq!(delay_from_preset_index(3), 10);
    }

    #[test]
    fn test_list_recent_screenshots_sorting_and_filtering() {
        let dir = std::env::temp_dir().join(format!(
            "rustma-spectacle-list-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        fs::write(dir.join("notes.txt"), b"ignore me").unwrap();
        fs::write(dir.join("Screenshot_20261220_100000.png"), b"png1").unwrap();
        fs::write(dir.join("Screenshot_20261221_120000.png"), b"png22").unwrap();
        fs::write(dir.join("Screenshot_20261222_140000.webp"), b"webp333").unwrap();

        let listed = list_recent_screenshots(&dir, 10);
        assert_eq!(listed.len(), 3);
        assert!(listed.iter().all(|e| e.filename != "notes.txt"));
        // Limit truncation works
        let top2 = list_recent_screenshots(&dir, 2);
        assert_eq!(top2.len(), 2);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_qimage_rgba_conversion_and_png_encoding() {
        let dir = std::env::temp_dir().join(format!(
            "rustma-spectacle-png-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        // 2x1 Format_RGBA8888 (17)
        let raw = [255u8, 0, 0, 255, 0, 128, 255, 255];
        let rgba = convert_qimage_to_rgba8(2, 1, 17, Some(8), &raw).unwrap();
        assert_eq!(rgba, raw);

        let out_path = dir.join("test.png");
        write_rgba_png(&out_path, 2, 1, &rgba).unwrap();
        let bytes = fs::read(&out_path).unwrap();
        assert_eq!(&bytes[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);

        let _ = fs::remove_dir_all(&dir);
    }
}
