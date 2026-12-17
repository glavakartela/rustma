// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

use rustma_extra_common::util::{
    format_bytes, format_filename_timestamp, format_system_time, home_dir,
};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioFormat {
    Wav,
    Ogg,
    Flac,
}

impl AudioFormat {
    pub fn ext(self) -> &'static str {
        match self {
            AudioFormat::Wav => "wav",
            AudioFormat::Ogg => "ogg",
            AudioFormat::Flac => "flac",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            AudioFormat::Wav => "WAV",
            AudioFormat::Ogg => "OGG",
            AudioFormat::Flac => "FLAC",
        }
    }
}

#[derive(Clone, Debug)]
pub struct RecordingEntry {
    pub path: PathBuf,
    pub name: String,
    pub size_bytes: u64,
    pub size_text: String,
    pub duration_secs: f32,
    pub duration_text: String,
    pub modified_secs: u64,
    pub modified_text: String,
}

pub fn recordings_dir() -> PathBuf {
    home_dir().join("Recordings")
}

pub fn command_exists(bin: &str) -> bool {
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|p| p.join(bin).is_file()))
        .unwrap_or(false)
}

pub fn detect_record_backend() -> &'static str {
    if command_exists("pw-record") {
        "PipeWire"
    } else if command_exists("arecord") {
        "ALSA"
    } else {
        "Unavailable"
    }
}

pub fn is_audio_file(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "wav" | "ogg" | "opus" | "flac" | "mp3" | "m4a"
    )
}

/// Parses exact duration in seconds from a RIFF/WAVE header if present.
pub fn parse_wav_duration_secs(path: &Path, file_size: u64) -> Option<f32> {
    let mut f = fs::File::open(path).ok()?;
    let mut header = [0u8; 44];
    let n = f.read(&mut header).ok()?;
    if n < 36 || &header[0..4] != b"RIFF" || &header[8..12] != b"WAVE" {
        return None;
    }
    let byte_rate = u32::from_le_bytes([header[28], header[29], header[30], header[31]]);
    if byte_rate == 0 {
        return None;
    }
    let data_bytes = file_size.saturating_sub(44) as f32;
    Some((data_bytes / byte_rate as f32).max(0.0))
}

pub fn estimate_duration_secs(path: &Path, size_bytes: u64) -> f32 {
    if let Some(secs) = parse_wav_duration_secs(path, size_bytes) {
        return secs;
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    let bytes_per_sec = match ext.as_str() {
        "wav" => 88200.0,
        "ogg" | "opus" | "mp3" | "m4a" => 12000.0,
        "flac" => 40000.0,
        _ => 16000.0,
    };
    (size_bytes as f32 / bytes_per_sec).max(0.5)
}

pub fn format_duration_short(secs: f32) -> String {
    let total = secs.round().max(0.0) as u64;
    let mins = total / 60;
    let rem = total % 60;
    format!("{mins:02}:{rem:02}")
}

pub fn format_timer_tenths(secs: f32) -> String {
    let clamped = secs.max(0.0);
    let mins = (clamped as u64) / 60;
    let rem_secs = (clamped as u64) % 60;
    let tenths = ((clamped * 10.0) as u64) % 10;
    format!("{mins:02}:{rem_secs:02}.{tenths}")
}

pub fn scan_recordings() -> Vec<RecordingEntry> {
    let dir = recordings_dir();
    let Ok(rd) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut entries = Vec::new();
    for item in rd.flatten() {
        let path = item.path();
        if !path.is_file() || !is_audio_file(&path) {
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
        let name = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| String::from("Recording"));
        let duration_secs = estimate_duration_secs(&path, size_bytes);
        entries.push(RecordingEntry {
            path,
            name,
            size_bytes,
            size_text: format_bytes(size_bytes),
            duration_secs,
            duration_text: format_duration_short(duration_secs),
            modified_secs,
            modified_text: format_system_time(modified),
        });
    }
    entries.sort_by(|a, b| b.modified_secs.cmp(&a.modified_secs));
    entries
}

pub struct ActiveRecorder {
    child: Child,
    pub output_path: PathBuf,
}

impl ActiveRecorder {
    pub fn start(format: AudioFormat, sample_rate: u32) -> Result<Self, String> {
        let dir = recordings_dir();
        fs::create_dir_all(&dir).map_err(|e| format!("Failed to create ~/Recordings: {e}"))?;

        let stamp = format_filename_timestamp(SystemTime::now());
        let filename = format!("Recording_{stamp}.{}", format.ext());
        let output_path = dir.join(filename);

        let child = if command_exists("pw-record") {
            let mut cmd = Command::new("pw-record");
            cmd.arg("--rate")
                .arg(sample_rate.to_string())
                .arg("--channels")
                .arg("1");
            if format == AudioFormat::Wav || format == AudioFormat::Flac {
                cmd.arg("--format").arg("s16");
            }
            cmd.arg(&output_path)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| format!("pw-record failed: {e}"))?
        } else if command_exists("arecord") {
            Command::new("arecord")
                .arg("-f")
                .arg("S16_LE")
                .arg("-r")
                .arg(sample_rate.to_string())
                .arg("-c")
                .arg("1")
                .arg("-t")
                .arg("wav")
                .arg(&output_path)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| format!("arecord failed: {e}"))?
        } else {
            return Err("Neither pw-record nor arecord is available on this system.".to_string());
        };

        Ok(Self { child, output_path })
    }

    pub fn pause(&self) {
        let pid = self.child.id() as libc::pid_t;
        unsafe {
            libc::kill(pid, libc::SIGSTOP);
        }
    }

    pub fn resume(&self) {
        let pid = self.child.id() as libc::pid_t;
        unsafe {
            libc::kill(pid, libc::SIGCONT);
        }
    }

    pub fn stop(mut self, discard: bool) {
        let pid = self.child.id() as libc::pid_t;
        unsafe {
            // Ensure unpaused so SIGINT can be handled and WAV/OGG headers flushed.
            libc::kill(pid, libc::SIGCONT);
            libc::kill(pid, libc::SIGINT);
        }
        for _ in 0..25 {
            if let Ok(Some(_)) = self.child.try_wait() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        if discard {
            let _ = fs::remove_file(&self.output_path);
        }
    }
}

pub struct ActivePlayer {
    child: Child,
}

impl ActivePlayer {
    pub fn start(path: &Path) -> Result<Self, String> {
        let child = if command_exists("pw-play") {
            Command::new("pw-play")
                .arg(path)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| format!("pw-play failed: {e}"))?
        } else if command_exists("paplay") {
            Command::new("paplay")
                .arg(path)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| format!("paplay failed: {e}"))?
        } else {
            return Err("Neither pw-play nor paplay is available.".to_string());
        };
        Ok(Self { child })
    }

    pub fn is_finished(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(Some(_)))
    }

    pub fn pause(&self) {
        let pid = self.child.id() as libc::pid_t;
        unsafe {
            libc::kill(pid, libc::SIGSTOP);
        }
    }

    pub fn resume(&self) {
        let pid = self.child.id() as libc::pid_t;
        unsafe {
            libc::kill(pid, libc::SIGCONT);
        }
    }

    pub fn stop(mut self) {
        let pid = self.child.id() as libc::pid_t;
        unsafe {
            libc::kill(pid, libc::SIGCONT);
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_timers() {
        assert_eq!(format_timer_tenths(0.0), "00:00.0");
        assert_eq!(format_timer_tenths(65.4), "01:05.4");
        assert_eq!(format_duration_short(125.0), "02:05");
    }

    #[test]
    fn test_is_audio_file() {
        assert!(is_audio_file(Path::new("/tmp/a.wav")));
        assert!(is_audio_file(Path::new("/tmp/a.OGG")));
        assert!(!is_audio_file(Path::new("/tmp/a.txt")));
    }
}
