// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

use rustma_extra_common::util::{format_bytes, home_dir};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::env;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

pub const VIDEO_EXTENSIONS: &[&str] = &["mp4", "mkv", "webm", "avi", "mov"];
pub const AUDIO_EXTENSIONS: &[&str] = &["mp3", "flac", "ogg", "opus", "wav", "m4a"];
pub const SPEED_PRESETS: [f64; 5] = [0.5, 1.0, 1.25, 1.5, 2.0];

const MAX_SCAN_DEPTH: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaTrack {
    pub path: PathBuf,
    pub title: String,
    pub ext_upper: String,
    pub is_video: bool,
    pub size_bytes: u64,
    pub size_text: String,
    pub folder: String,
}

impl MediaTrack {
    pub fn from_path(path: PathBuf) -> Option<Self> {
        if !is_supported_media(&path) {
            return None;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let is_video = VIDEO_EXTENSIONS.contains(&ext.as_str());
        let title = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| path.display().to_string());
        let folder = path
            .parent()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "/".to_string());
        let size_bytes = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        Some(Self {
            path,
            title,
            ext_upper: ext.to_ascii_uppercase(),
            is_video,
            size_bytes,
            size_text: format_bytes(size_bytes),
            folder,
        })
    }
}

pub fn is_supported_media(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    let lower = ext.to_ascii_lowercase();
    VIDEO_EXTENSIONS.contains(&lower.as_str()) || AUDIO_EXTENSIONS.contains(&lower.as_str())
}

pub fn default_media_dirs() -> Vec<PathBuf> {
    let home = home_dir();
    vec![home.join("Videos"), home.join("Music")]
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

/// Scans `dirs` recursively (up to `MAX_SCAN_DEPTH`) and appends explicit `extra_files`.
pub fn scan_media_library(dirs: &[PathBuf], extra_files: &[PathBuf]) -> Vec<MediaTrack> {
    let mut seen = HashSet::new();
    let mut tracks = Vec::new();

    for extra in extra_files {
        if extra.is_dir() {
            collect_dir_media(extra, 0, &mut seen, &mut tracks);
        } else if extra.is_file() {
            let key = extra
                .canonicalize()
                .unwrap_or_else(|_| extra.to_path_buf());
            if seen.insert(key) {
                if let Some(track) = MediaTrack::from_path(extra.clone()) {
                    tracks.push(track);
                }
            }
        }
    }

    let mut discovered = Vec::new();
    for dir in dirs {
        if dir.is_dir() {
            collect_dir_media(dir, 0, &mut seen, &mut discovered);
        }
    }

    discovered.sort_by(|a, b| {
        a.title
            .to_lowercase()
            .cmp(&b.title.to_lowercase())
            .then_with(|| a.path.cmp(&b.path))
    });
    tracks.extend(discovered);
    tracks
}

fn collect_dir_media(
    dir: &Path,
    depth: usize,
    seen: &mut HashSet<PathBuf>,
    out: &mut Vec<MediaTrack>,
) {
    if depth > MAX_SCAN_DEPTH {
        return;
    }
    let Ok(read_dir) = fs::read_dir(dir) else {
        return;
    };
    for entry in read_dir.flatten() {
        let path = entry.path();
        if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            if name.starts_with('.') {
                continue;
            }
        }
        if path.is_dir() {
            collect_dir_media(&path, depth + 1, seen, out);
        } else if path.is_file() && is_supported_media(&path) {
            let key = path.canonicalize().unwrap_or_else(|_| path.clone());
            if seen.insert(key) {
                if let Some(track) = MediaTrack::from_path(path) {
                    out.push(track);
                }
            }
        }
    }
}

/// Formats playback duration in seconds as `MM:SS` or `HH:MM:SS` (when >= 1 hour).
pub fn format_duration(seconds: f64) -> String {
    if !seconds.is_finite() || seconds <= 0.0 {
        return "00:00".to_string();
    }
    let total = seconds.floor() as u64;
    let hours = total / 3600;
    let mins = (total % 3600) / 60;
    let secs = total % 60;
    if hours > 0 {
        format!("{hours}:{mins:02}:{secs:02}")
    } else {
        format!("{mins:02}:{secs:02}")
    }
}

/// Builds a newline-delimited JSON IPC command string for `mpv`.
pub fn build_ipc_command(args: Vec<Value>, request_id: u64) -> String {
    let payload = json!({
        "command": args,
        "request_id": request_id,
    });
    let mut s = payload.to_string();
    s.push('\n');
    s
}

#[derive(Debug, Clone, PartialEq)]
pub enum MpvMessage {
    Reply {
        request_id: Option<u64>,
        error: String,
        data: Value,
    },
    Event {
        name: String,
        reason: Option<String>,
    },
}

/// Parses one JSON line emitted by `mpv`'s IPC socket.
pub fn parse_ipc_line(line: &str) -> Option<MpvMessage> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    let v: Value = serde_json::from_str(trimmed).ok()?;
    let obj = v.as_object()?;
    if let Some(event) = obj.get("event").and_then(Value::as_str) {
        let reason = obj
            .get("reason")
            .and_then(Value::as_str)
            .map(ToOwned::to_owned);
        return Some(MpvMessage::Event {
            name: event.to_owned(),
            reason,
        });
    }
    let error = obj
        .get("error")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_owned();
    let request_id = obj.get("request_id").and_then(Value::as_u64);
    let data = obj.get("data").cloned().unwrap_or(Value::Null);
    Some(MpvMessage::Reply {
        request_id,
        error,
        data,
    })
}

pub fn check_mpv_available() -> bool {
    let Some(path_var) = env::var_os("PATH") else {
        return false;
    };
    for dir in env::split_paths(&path_var) {
        let candidate = dir.join("mpv");
        if candidate.is_file() {
            return true;
        }
    }
    false
}

#[derive(Debug, Clone, Default)]
pub struct PlaybackStatus {
    pub time_pos: f64,
    pub duration: f64,
    pub paused: bool,
    pub volume: f64,
    pub muted: bool,
    pub speed: f64,
    pub eof_reached: bool,
}

/// Manages a child `mpv` process controlled via Unix domain socket JSON IPC.
pub struct MpvController {
    socket_path: PathBuf,
    child: Option<Child>,
    stream: Option<UnixStream>,
    next_req_id: u64,
    mpv_available: bool,
}

impl MpvController {
    pub fn new() -> Self {
        let socket_path = PathBuf::from(format!("/tmp/rustma-haruna-{}.sock", std::process::id()));
        let mpv_available = check_mpv_available();
        Self {
            socket_path,
            child: None,
            stream: None,
            next_req_id: 1,
            mpv_available,
        }
    }

    pub fn is_mpv_available(&self) -> bool {
        self.mpv_available
    }

    pub fn is_running(&mut self) -> bool {
        if let Some(ref mut child) = self.child {
            match child.try_wait() {
                Ok(None) => return true,
                _ => {
                    self.child = None;
                    self.stream = None;
                }
            }
        }
        false
    }

    fn ensure_started(&mut self) -> Result<(), String> {
        if !self.mpv_available {
            return Err("mpv is not installed. Install mpv to enable media playback.".to_string());
        }
        if self.is_running() && self.stream.is_some() {
            return Ok(());
        }

        self.shutdown();
        let _ = fs::remove_file(&self.socket_path);

        let ipc_arg = format!("--input-ipc-server={}", self.socket_path.display());
        let child = Command::new("mpv")
            .args([
                "--idle=yes",
                "--keep-open=yes",
                "--no-terminal",
                "--force-window=no",
                &ipc_arg,
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Failed to launch mpv: {e}"))?;

        self.child = Some(child);

        // Wait up to 1.5s for mpv to create and bind the IPC socket
        let deadline = Instant::now() + Duration::from_millis(1500);
        while Instant::now() < deadline {
            if let Ok(stream) = UnixStream::connect(&self.socket_path) {
                let _ = stream.set_read_timeout(Some(Duration::from_millis(120)));
                let _ = stream.set_write_timeout(Some(Duration::from_millis(120)));
                self.stream = Some(stream);
                return Ok(());
            }
            thread::sleep(Duration::from_millis(35));
        }

        Err(format!(
            "Timed out connecting to mpv IPC socket {}",
            self.socket_path.display()
        ))
    }

    fn send_command(&mut self, args: Vec<Value>) -> Result<Value, String> {
        self.ensure_started()?;
        let req_id = self.next_req_id;
        self.next_req_id += 1;
        let payload = build_ipc_command(args, req_id);

        let Some(ref mut stream) = self.stream else {
            return Err("mpv IPC stream disconnected".to_string());
        };
        if let Err(err) = stream.write_all(payload.as_bytes()) {
            self.stream = None;
            return Err(format!("mpv IPC write error: {err}"));
        }

        let reader_stream = stream
            .try_clone()
            .map_err(|e| format!("mpv IPC clone error: {e}"))?;
        let mut reader = BufReader::new(reader_stream);
        let mut line = String::new();

        // Drain async events until we receive the reply matching `req_id`
        for _ in 0..12 {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) => {
                    self.stream = None;
                    return Err("mpv IPC connection closed".to_string());
                }
                Ok(_) => {
                    if let Some(MpvMessage::Reply {
                        request_id,
                        error,
                        data,
                    }) = parse_ipc_line(&line)
                    {
                        if request_id == Some(req_id) {
                            if error == "success" {
                                return Ok(data);
                            }
                            return Err(format!("mpv error: {error}"));
                        }
                    }
                }
                Err(_) => break,
            }
        }
        Ok(Value::Null)
    }

    pub fn load_file(&mut self, path: &Path, is_video: bool) -> Result<(), String> {
        // Show video window for video files, keep audio playback clean without blank window
        let _ = self.send_command(vec![
            json!("set_property"),
            json!("vid"),
            json!(if is_video { "auto" } else { "no" }),
        ]);
        let _ = self.send_command(vec![
            json!("set_property"),
            json!("force-window"),
            json!(if is_video { "yes" } else { "no" }),
        ]);
        self.send_command(vec![
            json!("loadfile"),
            json!(path.to_string_lossy().as_ref()),
            json!("replace"),
        ])?;
        let _ = self.set_pause(false);
        Ok(())
    }

    pub fn set_pause(&mut self, paused: bool) -> Result<(), String> {
        self.send_command(vec![json!("set_property"), json!("pause"), json!(paused)])?;
        Ok(())
    }

    pub fn seek_absolute(&mut self, secs: f64) -> Result<(), String> {
        self.send_command(vec![json!("seek"), json!(secs.max(0.0)), json!("absolute")])?;
        Ok(())
    }

    pub fn seek_relative(&mut self, delta: f64) -> Result<(), String> {
        self.send_command(vec![json!("seek"), json!(delta), json!("relative")])?;
        Ok(())
    }

    pub fn set_volume(&mut self, volume: f64) -> Result<(), String> {
        let clamped = volume.clamp(0.0, 100.0);
        self.send_command(vec![json!("set_property"), json!("volume"), json!(clamped)])?;
        Ok(())
    }

    pub fn set_mute(&mut self, muted: bool) -> Result<(), String> {
        self.send_command(vec![json!("set_property"), json!("mute"), json!(muted)])?;
        Ok(())
    }

    pub fn set_speed(&mut self, speed: f64) -> Result<(), String> {
        let clamped = speed.clamp(0.25, 4.0);
        self.send_command(vec![json!("set_property"), json!("speed"), json!(clamped)])?;
        Ok(())
    }

    pub fn set_loop_file(&mut self, enabled: bool) -> Result<(), String> {
        let mode = if enabled { "inf" } else { "no" };
        self.send_command(vec![json!("set_property"), json!("loop-file"), json!(mode)])?;
        Ok(())
    }

    pub fn poll_status(&mut self) -> Option<PlaybackStatus> {
        if !self.is_running() || self.stream.is_none() {
            return None;
        }
        let time_pos = self
            .send_command(vec![json!("get_property"), json!("time-pos")])
            .ok()
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        let duration = self
            .send_command(vec![json!("get_property"), json!("duration")])
            .ok()
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        let paused = self
            .send_command(vec![json!("get_property"), json!("pause")])
            .ok()
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let volume = self
            .send_command(vec![json!("get_property"), json!("volume")])
            .ok()
            .and_then(|v| v.as_f64())
            .unwrap_or(100.0);
        let muted = self
            .send_command(vec![json!("get_property"), json!("mute")])
            .ok()
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let speed = self
            .send_command(vec![json!("get_property"), json!("speed")])
            .ok()
            .and_then(|v| v.as_f64())
            .unwrap_or(1.0);
        let eof_reached = self
            .send_command(vec![json!("get_property"), json!("eof-reached")])
            .ok()
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        Some(PlaybackStatus {
            time_pos,
            duration,
            paused,
            volume,
            muted,
            speed,
            eof_reached,
        })
    }

    pub fn shutdown(&mut self) {
        if let Some(ref mut stream) = self.stream {
            let quit_cmd = build_ipc_command(vec![json!("quit")], self.next_req_id);
            self.next_req_id += 1;
            let _ = stream.write_all(quit_cmd.as_bytes());
        }
        self.stream = None;

        if let Some(mut child) = self.child.take() {
            let wait_deadline = Instant::now() + Duration::from_millis(250);
            let mut exited = false;
            while Instant::now() < wait_deadline {
                if let Ok(Some(_)) = child.try_wait() {
                    exited = true;
                    break;
                }
                thread::sleep(Duration::from_millis(20));
            }
            if !exited {
                let _ = child.kill();
                let _ = child.wait();
            }
        }

        let _ = fs::remove_file(&self.socket_path);
    }
}

impl Drop for MpvController {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_media_extension_filter() {
        for ext in [
            "mp4", "mkv", "webm", "avi", "mov", "mp3", "flac", "ogg", "opus", "wav", "m4a", "MP4",
            "FLAC",
        ] {
            let p = PathBuf::from(format!("/tmp/sample.{ext}"));
            assert!(is_supported_media(&p), "expected {ext} to be supported");
        }

        for bad in ["txt", "png", "jpg", "pdf", "rs", "srt", "json"] {
            let p = PathBuf::from(format!("/tmp/sample.{bad}"));
            assert!(!is_supported_media(&p), "expected {bad} to be rejected");
        }
        assert!(!is_supported_media(Path::new("/tmp/no_extension")));
    }

    #[test]
    fn test_format_duration_mm_ss_and_hh_mm_ss() {
        assert_eq!(format_duration(0.0), "00:00");
        assert_eq!(format_duration(-5.0), "00:00");
        assert_eq!(format_duration(f64::NAN), "00:00");
        assert_eq!(format_duration(9.9), "00:09");
        assert_eq!(format_duration(65.0), "01:05");
        assert_eq!(format_duration(3599.0), "59:59");
        assert_eq!(format_duration(3600.0), "1:00:00");
        assert_eq!(format_duration(3665.4), "1:01:05");
        assert_eq!(format_duration(10_825.0), "3:00:25");
    }

    #[test]
    fn test_mpv_ipc_command_and_reply_parser() {
        let cmd = build_ipc_command(vec![json!("set_property"), json!("pause"), json!(true)], 7);
        assert!(cmd.ends_with('\n'));
        let parsed_cmd: Value = serde_json::from_str(cmd.trim()).unwrap();
        assert_eq!(parsed_cmd["request_id"], json!(7));
        assert_eq!(parsed_cmd["command"], json!(["set_property", "pause", true]));

        let reply_line = r#"{"data":42.5,"request_id":7,"error":"success"}"#;
        let msg = parse_ipc_line(reply_line).unwrap();
        assert_eq!(
            msg,
            MpvMessage::Reply {
                request_id: Some(7),
                error: "success".to_string(),
                data: json!(42.5),
            }
        );

        let err_line = r#"{"request_id":9,"error":"property unavailable"}"#;
        let err_msg = parse_ipc_line(err_line).unwrap();
        assert_eq!(
            err_msg,
            MpvMessage::Reply {
                request_id: Some(9),
                error: "property unavailable".to_string(),
                data: Value::Null,
            }
        );

        let event_line = r#"{"event":"end-file","reason":"eof"}"#;
        let ev_msg = parse_ipc_line(event_line).unwrap();
        assert_eq!(
            ev_msg,
            MpvMessage::Event {
                name: "end-file".to_string(),
                reason: Some("eof".to_string()),
            }
        );

        assert_eq!(parse_ipc_line("   "), None);
        assert_eq!(parse_ipc_line("{not valid json"), None);
    }
}
