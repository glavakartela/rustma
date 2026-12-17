// DEPS: libc = "0.2", zbus = "4"
/*
// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
 * SPDX-FileCopyrightText: 2015 Marco Martin <mart@kde.org>
 * SPDX-FileCopyrightText: 2018 Bhushan Shah <bshah@kde.org>
 * SPDX-FileCopyrightText: 2022 by Devin Lin <devin@kde.org>
 *
 * SPDX-License-Identifier: GPL-2.0-or-later
 */

use std::collections::HashMap;
use std::env;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::unix::io::{AsFd, FromRawFd, RawFd};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use zbus::blocking::Connection;
use zbus::zvariant::{OwnedValue, Value};

pub const SCREENSHOT_DELAY: u64 = 200;

const KWIN_SCREENSHOT2_SERVICE: &str = "org.kde.KWin.ScreenShot2";
const KWIN_SCREENSHOT2_PATH: &str = "/org/kde/KWin/ScreenShot2";
const KWIN_SCREENSHOT2_INTERFACE: &str = "org.kde.KWin.ScreenShot2";

const NOTIFICATIONS_SERVICE: &str = "org.freedesktop.Notifications";
const NOTIFICATIONS_PATH: &str = "/org/freedesktop/Notifications";
const NOTIFICATIONS_INTERFACE: &str = "org.freedesktop.Notifications";
const NOTIFICATION_COMPONENT_NAME: &str = "plasma_mobile_quicksetting_screenshot";

/// Value stored inside screenshot metadata maps (ported from `QVariant`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VariantValue {
    String(String),
    UInt(u32),
    Int(i32),
    UInt64(u64),
    Int64(i64),
    Bool(bool),
}

impl VariantValue {
    pub fn to_uint(&self) -> Option<u32> {
        match *self {
            Self::UInt(v) => Some(v),
            Self::Int(v) => u32::try_from(v).ok(),
            Self::UInt64(v) => u32::try_from(v).ok(),
            Self::Int64(v) => u32::try_from(v).ok(),
            Self::String(ref s) => s.trim().parse::<u32>().ok(),
            Self::Bool(b) => Some(u32::from(b)),
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s.as_str()),
            _ => None,
        }
    }
}

impl From<String> for VariantValue {
    fn from(value: String) -> Self {
        Self::String(value)
    }
}

impl From<&str> for VariantValue {
    fn from(value: &str) -> Self {
        Self::String(value.to_owned())
    }
}

impl From<u32> for VariantValue {
    fn from(value: u32) -> Self {
        Self::UInt(value)
    }
}

impl From<i32> for VariantValue {
    fn from(value: i32) -> Self {
        Self::Int(value)
    }
}

impl From<bool> for VariantValue {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

pub type VariantMap = HashMap<String, VariantValue>;

/// Raw screenshot pixel buffer matching `QImage` format semantics.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScreenImage {
    pub width: u32,
    pub height: u32,
    pub format: u32,
    pub bytes_per_line: usize,
    pub data: Vec<u8>,
}

impl ScreenImage {
    pub fn is_null(&self) -> bool {
        self.width == 0 || self.height == 0 || self.data.is_empty()
    }

    pub fn size_in_bytes(&self) -> usize {
        self.data.len()
    }

    /// Saves the image as a PNG file at `path`.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if self.is_null() {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "image is null"));
        }
        let rgba = self.to_rgba8()?;
        let png = encode_png_rgba(self.width, self.height, &rgba);
        fs::write(path, png)
    }

    fn to_rgba8(&self) -> io::Result<Vec<u8>> {
        let w = self.width as usize;
        let h = self.height as usize;
        let mut out = Vec::with_capacity(w * h * 4);

        // QImage::Format numeric values used by KWin ScreenShot2:
        // 4 = Format_RGB32, 5 = Format_ARGB32, 6 = Format_ARGB32_Premultiplied,
        // 13 = Format_RGB888, 17 = Format_RGBA8888, 18 = Format_RGBA8888_Premultiplied,
        // 19 = Format_RGBX8888, 24 = Format_Grayscale8, 26 = Format_BGR888.
        match self.format {
            4 | 5 | 6 => {
                for y in 0..h {
                    let row = &self.data[y * self.bytes_per_line..];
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
                        let a = if self.format == 4 {
                            0xff
                        } else {
                            ((px >> 24) & 0xff) as u8
                        };
                        if self.format == 6 && a > 0 && a < 255 {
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
                    let row = &self.data[y * self.bytes_per_line..];
                    for x in 0..w {
                        let mut r = row[x * 4];
                        let mut g = row[x * 4 + 1];
                        let mut b = row[x * 4 + 2];
                        let a = if self.format == 19 {
                            0xff
                        } else {
                            row[x * 4 + 3]
                        };
                        if self.format == 18 && a > 0 && a < 255 {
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
                    let row = &self.data[y * self.bytes_per_line..];
                    for x in 0..w {
                        out.extend_from_slice(&[row[x * 3], row[x * 3 + 1], row[x * 3 + 2], 0xff]);
                    }
                }
            }
            26 => {
                for y in 0..h {
                    let row = &self.data[y * self.bytes_per_line..];
                    for x in 0..w {
                        out.extend_from_slice(&[row[x * 3 + 2], row[x * 3 + 1], row[x * 3], 0xff]);
                    }
                }
            }
            24 => {
                for y in 0..h {
                    let row = &self.data[y * self.bytes_per_line..];
                    for &v in &row[..w] {
                        out.extend_from_slice(&[v, v, v, 0xff]);
                    }
                }
            }
            other => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("Unsupported QImage format: {other}"),
                ));
            }
        }

        Ok(out)
    }
}

fn unpremultiply(channel: u8, alpha: u8) -> u8 {
    let a = alpha as u16;
    ((channel as u16 * 255 + (a / 2)) / a).min(255) as u8
}

fn bytes_per_pixel_for_format(format: u32) -> Option<usize> {
    match format {
        4 | 5 | 6 | 17 | 18 | 19 => Some(4),
        13 | 26 => Some(3),
        24 => Some(1),
        _ => None,
    }
}

fn allocate_image(metadata: &VariantMap) -> ScreenImage {
    let Some(width) = metadata.get("width").and_then(VariantValue::to_uint) else {
        return ScreenImage::default();
    };
    let Some(height) = metadata.get("height").and_then(VariantValue::to_uint) else {
        return ScreenImage::default();
    };
    let Some(format) = metadata.get("format").and_then(VariantValue::to_uint) else {
        return ScreenImage::default();
    };

    let Some(bpp) = bytes_per_pixel_for_format(format) else {
        return ScreenImage::default();
    };
    let Some(row_bytes) = (width as usize).checked_mul(bpp) else {
        return ScreenImage::default();
    };
    // QImage aligns each scanline to a 32-bit (4-byte) boundary.
    let bytes_per_line = (row_bytes + 3) & !3;
    let Some(total_bytes) = bytes_per_line.checked_mul(height as usize) else {
        return ScreenImage::default();
    };
    if total_bytes == 0 {
        return ScreenImage::default();
    }

    ScreenImage {
        width,
        height,
        format,
        bytes_per_line,
        data: vec![0u8; total_bytes],
    }
}

fn read_image(file_descriptor: RawFd, metadata: &VariantMap) -> ScreenImage {
    if file_descriptor < 0 {
        return ScreenImage::default();
    }

    // SAFETY: Ownership of the open pipe file descriptor is transferred here
    // (mirroring QFileDevice::AutoCloseHandle), so dropping `file` closes it.
    let mut file = unsafe { File::from_raw_fd(file_descriptor) };

    let mut result = allocate_image(metadata);
    if result.is_null() {
        return ScreenImage::default();
    }

    if let Err(err) = file.read_exact(&mut result.data) {
        eprintln!("Failed reading screenshot stream: {err}");
        return ScreenImage::default();
    }

    result
}

/// Utility for capturing screenshots via `org.kde.KWin.ScreenShot2`.
#[derive(Debug, Clone, Default)]
pub struct ScreenShotUtil {
    screen_name: Option<String>,
}

impl ScreenShotUtil {
    pub fn new() -> Self {
        Self { screen_name: None }
    }

    /// Sets an explicit target screen name (defaults to the first detected output).
    pub fn set_screen_name(&mut self, screen_name: impl Into<String>) {
        self.screen_name = Some(screen_name.into());
    }

    pub fn take_screen_shot(&self) {
        let explicit_screen = self.screen_name.clone();

        // wait ~200 ms to wait for rest of animations
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(SCREENSHOT_DELAY));

            let mut pipe_fds = [0 as libc::c_int; 2];
            // SAFETY: `pipe_fds` points to a valid 2-element array of `c_int`.
            if unsafe { libc::pipe2(pipe_fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
                eprintln!("Could not take screenshot");
                return;
            }

            let pipe_file_descriptor: RawFd = pipe_fds[0];
            // SAFETY: `pipe_fds[1]` is a newly opened pipe write fd from `pipe2`.
            let write_end = unsafe { File::from_raw_fd(pipe_fds[1]) };

            // We don't have access to the ScreenPool so we'll just take the first screen
            let screen_name = explicit_screen.unwrap_or_else(first_screen_name);

            let mut options: HashMap<&str, Value<'_>> = HashMap::new();
            options.insert("native-resolution", Value::from(true));
            options.insert("hide-caller-windows", Value::from(false));

            let conn = match Connection::session() {
                Ok(c) => c,
                Err(err) => {
                    eprintln!("Screenshot request failed: {err}");
                    // SAFETY: Close unused read fd on failure.
                    unsafe { libc::close(pipe_file_descriptor) };
                    return;
                }
            };

            let fd_arg = zbus::zvariant::Fd::from(write_end.as_fd());
            let reply = conn.call_method(
                Some(KWIN_SCREENSHOT2_SERVICE),
                KWIN_SCREENSHOT2_PATH,
                Some(KWIN_SCREENSHOT2_INTERFACE),
                "CaptureScreen",
                &(screen_name, options, fd_arg),
            );
            drop(write_end);

            let message = match reply {
                Ok(msg) => msg,
                Err(err) => {
                    eprintln!("Screenshot request failed: {err}");
                    // SAFETY: Close unused read fd on failure.
                    unsafe { libc::close(pipe_file_descriptor) };
                    return;
                }
            };

            let raw_metadata: HashMap<String, OwnedValue> = match message.body().deserialize() {
                Ok(map) => map,
                Err(err) => {
                    eprintln!("Screenshot request failed: {err}");
                    // SAFETY: Close unused read fd on failure.
                    unsafe { libc::close(pipe_file_descriptor) };
                    return;
                }
            };

            let metadata = dbus_map_to_variant_map(raw_metadata);
            ScreenShotUtil::new().handle_meta_data_received(&metadata, pipe_file_descriptor);
        });
    }

    pub fn handle_meta_data_received(&self, metadata: &VariantMap, fd: RawFd) {
        let meta_type = metadata
            .get("type")
            .and_then(VariantValue::as_str)
            .unwrap_or("");
        if meta_type != "raw" {
            eprintln!("Unsupported metadata type: {meta_type}");
            if fd >= 0 {
                // SAFETY: Close the passed descriptor when metadata is rejected.
                unsafe { libc::close(fd) };
            }
            return;
        }

        let metadata_owned = metadata.clone();
        thread::spawn(move || {
            let result = read_image(fd, &metadata_owned);

            let Some(pictures_dir) = pictures_location() else {
                eprintln!("Couldn't find a writable location for the screenshot!");
                return;
            };
            let screenshots_dir = pictures_dir.join("Screenshots");
            if let Err(err) = fs::create_dir_all(&screenshots_dir) {
                eprintln!(
                    "Couldn't create folder at {} to take screenshot: {err}",
                    screenshots_dir.display()
                );
                return;
            }

            let file_path = screenshots_dir.join(format!("Screenshot_{}.png", current_timestamp()));
            if result.is_null() || result.save(&file_path).is_err() {
                eprintln!("Screenshot failed");
            } else {
                send_captured_notification(&file_path);
            }
        });
    }
}

fn dbus_map_to_variant_map(raw: HashMap<String, OwnedValue>) -> VariantMap {
    let mut out = HashMap::with_capacity(raw.len());
    for (k, v) in raw {
        if let Some(converted) = owned_value_to_variant(&v) {
            out.insert(k, converted);
        }
    }
    out
}

fn owned_value_to_variant(value: &OwnedValue) -> Option<VariantValue> {
    match &**value {
        Value::Str(s) => Some(VariantValue::String(s.as_str().to_owned())),
        Value::U32(v) => Some(VariantValue::UInt(*v)),
        Value::I32(v) => Some(VariantValue::Int(*v)),
        Value::U64(v) => Some(VariantValue::UInt64(*v)),
        Value::I64(v) => Some(VariantValue::Int64(*v)),
        Value::U16(v) => Some(VariantValue::UInt(u32::from(*v))),
        Value::I16(v) => Some(VariantValue::Int(i32::from(*v))),
        Value::U8(v) => Some(VariantValue::UInt(u32::from(*v))),
        Value::Bool(v) => Some(VariantValue::Bool(*v)),
        Value::Value(inner) => match &**inner {
            Value::Str(s) => Some(VariantValue::String(s.as_str().to_owned())),
            Value::U32(v) => Some(VariantValue::UInt(*v)),
            Value::I32(v) => Some(VariantValue::Int(*v)),
            Value::U64(v) => Some(VariantValue::UInt64(*v)),
            Value::I64(v) => Some(VariantValue::Int64(*v)),
            Value::Bool(v) => Some(VariantValue::Bool(*v)),
            _ => None,
        },
        _ => None,
    }
}

fn first_screen_name() -> String {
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

fn pictures_location() -> Option<PathBuf> {
    if let Ok(dir) = env::var("XDG_PICTURES_DIR") {
        if !dir.is_empty() {
            return Some(PathBuf::from(dir));
        }
    }

    let home = env::var("HOME").ok().filter(|h| !h.is_empty());
    let config_dir = env::var("XDG_CONFIG_HOME")
        .ok()
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .or_else(|| home.as_ref().map(|h| PathBuf::from(h).join(".config")));

    if let Some(cfg) = config_dir {
        if let Ok(contents) = fs::read_to_string(cfg.join("user-dirs.dirs")) {
            for line in contents.lines() {
                let trimmed = line.trim();
                if let Some(rest) = trimmed.strip_prefix("XDG_PICTURES_DIR=") {
                    let unquoted = rest.trim().trim_matches('"');
                    let expanded = if let Some(suffix) = unquoted.strip_prefix("$HOME") {
                        match home.as_ref() {
                            Some(h) => format!("{h}{suffix}"),
                            None => continue,
                        }
                    } else {
                        unquoted.to_owned()
                    };
                    if !expanded.is_empty() {
                        return Some(PathBuf::from(expanded));
                    }
                }
            }
        }
    }

    home.map(|h| PathBuf::from(h).join("Pictures"))
}

fn current_timestamp() -> String {
    // SAFETY: `libc::time` and `libc::localtime_r` operate on valid stack pointers.
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm = std::mem::zeroed::<libc::tm>();
        if libc::localtime_r(&now, &mut tm).is_null() {
            return "19700101_000000".to_owned();
        }
        format!(
            "{:04}{:02}{:02}_{:02}{:02}{:02}",
            tm.tm_year + 1900,
            tm.tm_mon + 1,
            tm.tm_mday,
            tm.tm_hour,
            tm.tm_min,
            tm.tm_sec
        )
    }
}

fn send_captured_notification(file_path: &Path) {
    let path_str = file_path.to_string_lossy().into_owned();
    let body = format!("New screenshot saved to {path_str}");
    let url = format!("file://{path_str}");

    let Ok(conn) = Connection::session() else {
        return;
    };

    let mut hints: HashMap<&str, Value<'_>> = HashMap::new();
    hints.insert("x-kde-eventId", Value::from("captured"));
    hints.insert("x-kde-urls", Value::from(vec![url]));

    let actions: Vec<&str> = Vec::new();
    let _ = conn.call_method(
        Some(NOTIFICATIONS_SERVICE),
        NOTIFICATIONS_PATH,
        Some(NOTIFICATIONS_INTERFACE),
        "Notify",
        &(
            NOTIFICATION_COMPONENT_NAME,
            0u32,
            "",
            "New Screenshot",
            body.as_str(),
            actions,
            hints,
            -1i32,
        ),
    );
}

fn encode_png_rgba(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let stride = width as usize * 4;
    let mut scanlines = Vec::with_capacity((stride + 1) * height as usize);
    for y in 0..height as usize {
        scanlines.push(0); // Filter type 0 (None)
        scanlines.extend_from_slice(&rgba[y * stride..(y + 1) * stride]);
    }

    let zlib_data = zlib_store(&scanlines);

    let mut png = Vec::with_capacity(8 + 25 + 12 + zlib_data.len() + 12);
    png.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8-bit RGBA, non-interlaced
    write_png_chunk(&mut png, b"IHDR", &ihdr);
    write_png_chunk(&mut png, b"IDAT", &zlib_data);
    write_png_chunk(&mut png, b"IEND", &[]);
    png
}

fn zlib_store(data: &[u8]) -> Vec<u8> {
    const MAX_BLOCK: usize = 65_535;
    let mut out = Vec::with_capacity(data.len() + 16);
    // Zlib header: CMF=0x78 (deflate, 32K window), FLG=0x01 (no dict, FCHECK valid).
    out.extend_from_slice(&[0x78, 0x01]);

    if data.is_empty() {
        out.push(0x01);
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(!0u16).to_le_bytes());
    } else {
        let mut offset = 0;
        while offset < data.len() {
            let end = (offset + MAX_BLOCK).min(data.len());
            let chunk = &data[offset..end];
            let is_last = end == data.len();
            let len = chunk.len() as u16;
            out.push(u8::from(is_last));
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&(!len).to_le_bytes());
            out.extend_from_slice(chunk);
            offset = end;
        }
    }

    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

fn adler32(data: &[u8]) -> u32 {
    const MOD_ADLER: u32 = 65_521;
    let mut s1: u32 = 1;
    let mut s2: u32 = 0;
    for &b in data {
        s1 = (s1 + u32::from(b)) % MOD_ADLER;
        s2 = (s2 + s1) % MOD_ADLER;
    }
    (s2 << 16) | s1
}

fn write_png_chunk(out: &mut Vec<u8>, chunk_type: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(chunk_type);
    out.extend_from_slice(data);
    let crc = crc32(chunk_type, data);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn crc32(chunk_type: &[u8; 4], data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in chunk_type.iter().chain(data.iter()) {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}
