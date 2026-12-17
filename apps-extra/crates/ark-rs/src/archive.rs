// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Archive backend for `rustma-ark` (KDE Ark port).
//!
//! Uses real system tools (`/usr/bin/{tar,gzip,bzip2,xz,zstd,zip,unzip,zipinfo,7z,unrar}`)
//! to inspect, verify, extract, create, and update archives, and constructs a
//! hierarchical virtual directory tree for breadcrumb browsing.

use rustma_extra_common::util::{format_bytes, format_system_time, home_dir};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArchiveFormat {
    Tar,
    TarGz,
    TarXz,
    TarBz2,
    TarZst,
    Zip,
    SevenZ,
    Rar,
}

impl ArchiveFormat {
    pub fn detect(path: &Path) -> Option<Self> {
        let lower = path
            .file_name()
            .map(|n| n.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
            Some(Self::TarGz)
        } else if lower.ends_with(".tar.xz") || lower.ends_with(".txz") {
            Some(Self::TarXz)
        } else if lower.ends_with(".tar.bz2") || lower.ends_with(".tbz2") || lower.ends_with(".tbz")
        {
            Some(Self::TarBz2)
        } else if lower.ends_with(".tar.zst") || lower.ends_with(".tzst") {
            Some(Self::TarZst)
        } else if lower.ends_with(".tar") {
            Some(Self::Tar)
        } else if lower.ends_with(".zip") {
            Some(Self::Zip)
        } else if lower.ends_with(".7z") {
            Some(Self::SevenZ)
        } else if lower.ends_with(".rar") {
            Some(Self::Rar)
        } else {
            None
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Tar => "TAR Archive",
            Self::TarGz => "Gzip-compressed TAR (.tar.gz)",
            Self::TarXz => "XZ-compressed TAR (.tar.xz)",
            Self::TarBz2 => "Bzip2-compressed TAR (.tar.bz2)",
            Self::TarZst => "Zstandard TAR (.tar.zst)",
            Self::Zip => "ZIP Archive (.zip)",
            Self::SevenZ => "7-Zip Archive (.7z)",
            Self::Rar => "RAR Archive (.rar)",
        }
    }

    pub fn short_ext(self) -> &'static str {
        match self {
            Self::Tar => ".tar",
            Self::TarGz => ".tar.gz",
            Self::TarXz => ".tar.xz",
            Self::TarBz2 => ".tar.bz2",
            Self::TarZst => ".tar.zst",
            Self::Zip => ".zip",
            Self::SevenZ => ".7z",
            Self::Rar => ".rar",
        }
    }

    pub fn icon_name(self) -> &'static str {
        match self {
            Self::Zip => "application-zip",
            Self::SevenZ => "application-x-7z-compressed",
            Self::Rar => "application-x-rar",
            Self::Tar | Self::TarGz | Self::TarXz | Self::TarBz2 | Self::TarZst => {
                "application-x-tar"
            }
        }
    }

    pub fn supports_add(self) -> bool {
        matches!(self, Self::Zip | Self::SevenZ | Self::Tar)
    }

    /// Stem without multi-part archive extensions like `.tar.gz`.
    pub fn strip_stem(path: &Path) -> String {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "extracted".into());
        for ext in [
            ".tar.gz", ".tar.xz", ".tar.bz2", ".tar.zst", ".tgz", ".txz", ".tbz2", ".tzst", ".tar",
            ".zip", ".7z", ".rar",
        ] {
            if name.len() > ext.len() {
                let split_at = name.len() - ext.len();
                if name.is_char_boundary(split_at) && name[split_at..].eq_ignore_ascii_case(ext) {
                    return name[..split_at].to_string();
                }
            }
        }
        name
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompressionLevel {
    Fast,
    Normal,
    Ultra,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawArchiveEntry {
    /// Normalized relative path inside archive (no leading `./` or `/`, no trailing `/`).
    pub path: String,
    pub is_dir: bool,
    pub uncompressed_size: u64,
    pub compressed_size: Option<u64>,
    pub modified: String,
    pub permissions: String,
}

#[derive(Clone, Debug)]
pub struct DisplayEntry {
    pub full_path: String,
    pub name: String,
    pub rel_subtitle: String,
    pub is_dir: bool,
    pub uncompressed_size: u64,
    pub compressed_size: Option<u64>,
    pub modified: String,
    pub permissions: String,
    pub icon_name: &'static str,
    pub child_count: usize,
}

impl DisplayEntry {
    pub fn size_text(&self) -> String {
        if self.is_dir {
            if self.child_count == 1 {
                "1 item".into()
            } else {
                format!("{} items", self.child_count)
            }
        } else {
            format_bytes(self.uncompressed_size)
        }
    }

    pub fn compressed_text(&self) -> String {
        if self.is_dir {
            if self.uncompressed_size > 0 {
                format_bytes(self.uncompressed_size)
            } else {
                String::new()
            }
        } else if let Some(c) = self.compressed_size {
            format_bytes(c)
        } else {
            "—".into()
        }
    }

    pub fn ratio_text(&self) -> String {
        if self.is_dir || self.uncompressed_size == 0 {
            return String::new();
        }
        if let Some(c) = self.compressed_size {
            let pct = if c >= self.uncompressed_size {
                0.0
            } else {
                (1.0 - (c as f64 / self.uncompressed_size as f64)) * 100.0
            };
            format!("{:.0}%", pct.clamp(0.0, 100.0))
        } else {
            String::new()
        }
    }
}

#[derive(Clone, Debug)]
pub struct ArchiveSummary {
    pub path: PathBuf,
    pub name: String,
    pub format: ArchiveFormat,
    pub archive_size: u64,
    pub total_uncompressed: u64,
    pub total_compressed: u64,
    pub file_count: usize,
    pub dir_count: usize,
    pub entries: Vec<RawArchiveEntry>,
}

impl ArchiveSummary {
    pub fn overall_ratio_text(&self) -> String {
        if self.total_uncompressed == 0 {
            return "0%".into();
        }
        let packed = if self.total_compressed > 0 {
            self.total_compressed
        } else {
            self.archive_size
        };
        if packed >= self.total_uncompressed {
            "0%".into()
        } else {
            let saved = (1.0 - packed as f64 / self.total_uncompressed as f64) * 100.0;
            format!("{:.1}% saved", saved.clamp(0.0, 99.9))
        }
    }
}

#[derive(Clone, Debug)]
pub struct DiscoveredArchive {
    pub path: PathBuf,
    pub name: String,
    pub parent_label: String,
    pub format: ArchiveFormat,
    pub size_text: String,
    pub modified_text: String,
    pub mtime_secs: u64,
}

pub fn normalize_member_path(raw: &str) -> (String, bool) {
    let mut s = raw.trim().replace('\\', "/");
    let had_trailing_slash = s.ends_with('/');
    while let Some(rest) = s.strip_prefix("./") {
        s = rest.to_string();
    }
    while let Some(rest) = s.strip_prefix('/') {
        s = rest.to_string();
    }
    while s.ends_with('/') {
        s.pop();
    }
    (s, had_trailing_slash)
}

pub fn icon_for_filename(name: &str, is_dir: bool) -> &'static str {
    if is_dir {
        return "folder";
    }
    let lower = name.to_lowercase();
    if lower.ends_with(".tar.gz")
        || lower.ends_with(".tgz")
        || lower.ends_with(".tar.xz")
        || lower.ends_with(".tar.bz2")
        || lower.ends_with(".tar.zst")
        || lower.ends_with(".tar")
    {
        return "application-x-tar";
    }
    let ext = Path::new(&lower)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");
    match ext {
        "zip" => "application-zip",
        "7z" => "application-x-7z-compressed",
        "rar" => "application-x-rar",
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "bmp" => "image-x-generic",
        "mp3" | "ogg" | "flac" | "wav" | "opus" | "m4a" => "audio-x-generic",
        "mp4" | "mkv" | "webm" | "avi" | "mov" => "video-x-generic",
        "pdf" => "application-pdf",
        "html" | "htm" | "xml" => "text-html",
        "sh" | "py" | "rs" | "js" | "ts" | "c" | "cpp" | "h" | "go" | "slint" | "toml" | "json"
        | "yaml" | "yml" => "text-x-script",
        "bin" | "elf" | "so" | "AppImage" => "application-x-executable",
        _ => "text-x-generic",
    }
}

/// Parses `tar -tvf` output (`LC_ALL=C`).
/// Example:
/// `-rw-rw-rw- evgeniy/evgeniy 600 2026-12-17 13:41 src/hello.txt`
pub fn parse_tar_listing(output: &str) -> Vec<RawArchiveEntry> {
    let mut entries = Vec::new();
    for line in output.lines() {
        let trimmed = line.trim_end();
        if trimmed.is_empty() {
            continue;
        }
        // Split into 6 whitespace-delimited fields where the 6th is the rest of the line (path).
        let mut parts = trimmed.split_whitespace();
        let Some(perms) = parts.next() else { continue };
        let Some(_owner) = parts.next() else { continue };
        let Some(size_str) = parts.next() else { continue };
        let Some(date_str) = parts.next() else { continue };
        let Some(time_str) = parts.next() else { continue };
        // Locate start of path after time_str to preserve spaces in filenames!
        let Some(path_raw) = extract_tail_after_nth_token(trimmed, 5) else {
            continue;
        };
        // Strip symlink target (`a -> b`) or hardlink (`a link to b`)
        let clean_raw = path_raw
            .split(" -> ")
            .next()
            .unwrap_or(path_raw)
            .split(" link to ")
            .next()
            .unwrap_or(path_raw);
        let (path, slash_dir) = normalize_member_path(clean_raw);
        if path.is_empty() || path == "." {
            continue;
        }
        let is_dir = perms.starts_with('d') || slash_dir;
        let size = size_str.parse::<u64>().unwrap_or(0);
        entries.push(RawArchiveEntry {
            path,
            is_dir,
            uncompressed_size: size,
            compressed_size: None,
            modified: format!("{date_str} {time_str}"),
            permissions: perms.to_string(),
        });
    }
    entries
}

/// Parses `zipinfo -l` output (`LC_ALL=C`).
/// Example:
/// `-rw-rw-rw-  3.0 unx      600 tx       21 defN 26-Dec-17 13:41 src/hello.txt`
pub fn parse_zipinfo_listing(output: &str) -> Vec<RawArchiveEntry> {
    let mut entries = Vec::new();
    for line in output.lines() {
        let trimmed = line.trim_end();
        if trimmed.is_empty()
            || trimmed.starts_with("Archive:")
            || trimmed.starts_with("Zip file size:")
            || trimmed.contains("bytes uncompressed")
        {
            continue;
        }
        let tokens: Vec<&str> = trimmed.split_whitespace().collect();
        if tokens.len() < 10 {
            continue;
        }
        let perms = tokens[0];
        let Ok(uncompressed) = tokens[3].parse::<u64>() else {
            continue;
        };
        let Ok(compressed) = tokens[5].parse::<u64>() else {
            continue;
        };
        let date_str = tokens[7];
        let time_str = tokens[8];
        let Some(path_raw) = extract_tail_after_nth_token(trimmed, 9) else {
            continue;
        };
        let (path, slash_dir) = normalize_member_path(path_raw);
        if path.is_empty() || path == "." {
            continue;
        }
        let is_dir = perms.starts_with('d') || slash_dir;
        entries.push(RawArchiveEntry {
            path,
            is_dir,
            uncompressed_size: uncompressed,
            compressed_size: Some(compressed),
            modified: format!("{date_str} {time_str}"),
            permissions: perms.to_string(),
        });
    }
    entries
}

/// Fallback parser for `unzip -l` output (`LC_ALL=C`).
pub fn parse_unzip_listing(output: &str) -> Vec<RawArchiveEntry> {
    let mut entries = Vec::new();
    let mut in_body = false;
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("---------") {
            in_body = !in_body;
            continue;
        }
        if !in_body || trimmed.is_empty() {
            continue;
        }
        let tokens: Vec<&str> = trimmed.split_whitespace().collect();
        if tokens.len() < 4 {
            continue;
        }
        let Ok(size) = tokens[0].parse::<u64>() else {
            continue;
        };
        let Some(path_raw) = extract_tail_after_nth_token(trimmed, 3) else {
            continue;
        };
        let (path, slash_dir) = normalize_member_path(path_raw);
        if path.is_empty() || path == "." {
            continue;
        }
        entries.push(RawArchiveEntry {
            path,
            is_dir: slash_dir,
            uncompressed_size: size,
            compressed_size: None,
            modified: format!("{} {}", tokens[1], tokens[2]),
            permissions: String::new(),
        });
    }
    entries
}

/// Parses `7z l -slt` output.
pub fn parse_7z_slt_listing(output: &str) -> Vec<RawArchiveEntry> {
    let mut entries = Vec::new();
    let mut in_entries = false;
    let mut cur: HashMap<String, String> = HashMap::new();

    let flush = |map: &mut HashMap<String, String>, out: &mut Vec<RawArchiveEntry>| {
        if let Some(raw_path) = map.get("Path") {
            let (path, slash_dir) = normalize_member_path(raw_path);
            if !path.is_empty() && path != "." {
                let attrs = map.get("Attributes").cloned().unwrap_or_default();
                let folder_flag = map.get("Folder").map(|v| v == "+").unwrap_or(false);
                let is_dir = folder_flag
                    || slash_dir
                    || attrs.starts_with('D')
                    || attrs.contains(" d");
                let uncompressed = map
                    .get("Size")
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(0);
                let compressed = map
                    .get("Packed Size")
                    .and_then(|s| s.parse::<u64>().ok());
                let modified = map
                    .get("Modified")
                    .map(|m| m.chars().take(16).collect::<String>())
                    .unwrap_or_default();
                out.push(RawArchiveEntry {
                    path,
                    is_dir,
                    uncompressed_size: uncompressed,
                    compressed_size: compressed,
                    modified,
                    permissions: attrs,
                });
            }
        }
        map.clear();
    };

    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed == "----------" {
            in_entries = true;
            cur.clear();
            continue;
        }
        if !in_entries {
            continue;
        }
        if trimmed.is_empty() {
            flush(&mut cur, &mut entries);
            continue;
        }
        if let Some((k, v)) = trimmed.split_once(" = ") {
            cur.insert(k.trim().to_string(), v.trim().to_string());
        } else if let Some((k, v)) = trimmed.split_once('=') {
            cur.insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    flush(&mut cur, &mut entries);
    entries
}

/// Parses `unrar lt` technical listing output.
pub fn parse_unrar_lt_listing(output: &str) -> Vec<RawArchiveEntry> {
    let mut entries = Vec::new();
    let mut cur: HashMap<String, String> = HashMap::new();

    let flush = |map: &mut HashMap<String, String>, out: &mut Vec<RawArchiveEntry>| {
        if let Some(raw_path) = map.get("Name") {
            let (path, slash_dir) = normalize_member_path(raw_path);
            if !path.is_empty() && path != "." {
                let kind = map.get("Type").map(|s| s.to_lowercase()).unwrap_or_default();
                let is_dir = slash_dir || kind.contains("dir");
                let uncompressed = map
                    .get("Size")
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(0);
                let compressed = map
                    .get("Packed size")
                    .and_then(|s| s.parse::<u64>().ok());
                let modified = map
                    .get("mtime")
                    .map(|m| m.chars().take(16).collect::<String>())
                    .unwrap_or_default();
                let permissions = map.get("Attributes").cloned().unwrap_or_default();
                out.push(RawArchiveEntry {
                    path,
                    is_dir,
                    uncompressed_size: uncompressed,
                    compressed_size: compressed,
                    modified,
                    permissions,
                });
            }
        }
        map.clear();
    };

    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            flush(&mut cur, &mut entries);
            continue;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            let key = k.trim();
            if matches!(
                key,
                "Name" | "Type" | "Size" | "Packed size" | "mtime" | "Attributes"
            ) {
                if key == "Name" && cur.contains_key("Name") {
                    flush(&mut cur, &mut entries);
                }
                cur.insert(key.to_string(), v.trim().to_string());
            }
        }
    }
    flush(&mut cur, &mut entries);
    entries
}

fn extract_tail_after_nth_token(line: &str, count: usize) -> Option<&str> {
    let bytes = line.as_bytes();
    let mut i = 0;
    let mut seen = 0;
    while i < bytes.len() && seen < count {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            return None;
        }
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        seen += 1;
    }
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if i < bytes.len() {
        line.get(i..)
    } else {
        None
    }
}

/// Lists and summarizes an archive on disk using the appropriate system binary.
pub fn open_archive(path: &Path) -> Result<ArchiveSummary, String> {
    if !path.is_file() {
        return Err(format!("Archive not found: {}", path.display()));
    }
    let format = ArchiveFormat::detect(path)
        .ok_or_else(|| format!("Unsupported archive format: {}", path.display()))?;
    let archive_size = fs::metadata(path).map(|m| m.len()).unwrap_or(0);

    let entries = match format {
        ArchiveFormat::Tar
        | ArchiveFormat::TarGz
        | ArchiveFormat::TarXz
        | ArchiveFormat::TarBz2
        | ArchiveFormat::TarZst => {
            let mut cmd = Command::new("tar");
            cmd.env("LC_ALL", "C");
            if format == ArchiveFormat::TarZst {
                cmd.arg("--zstd");
            }
            let out = cmd
                .arg("-tvf")
                .arg(path)
                .output()
                .map_err(|e| format!("Failed to run tar: {e}"))?;
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                return Err(if err.is_empty() {
                    "tar failed to read archive".into()
                } else {
                    err
                });
            }
            parse_tar_listing(&String::from_utf8_lossy(&out.stdout))
        }
        ArchiveFormat::Zip => {
            let out = Command::new("zipinfo")
                .env("LC_ALL", "C")
                .arg("-l")
                .arg(path)
                .output();
            match out {
                Ok(o) if o.status.success() => {
                    parse_zipinfo_listing(&String::from_utf8_lossy(&o.stdout))
                }
                _ => {
                    let out = Command::new("unzip")
                        .env("LC_ALL", "C")
                        .arg("-l")
                        .arg(path)
                        .output()
                        .map_err(|e| format!("Failed to run unzip: {e}"))?;
                    if !out.status.success() {
                        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
                    }
                    parse_unzip_listing(&String::from_utf8_lossy(&out.stdout))
                }
            }
        }
        ArchiveFormat::SevenZ => {
            let out = Command::new("7z")
                .env("LC_ALL", "C")
                .args(["l", "-slt"])
                .arg(path)
                .output()
                .map_err(|e| format!("Failed to run 7z: {e}"))?;
            if !out.status.success() {
                return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
            }
            parse_7z_slt_listing(&String::from_utf8_lossy(&out.stdout))
        }
        ArchiveFormat::Rar => {
            let out = Command::new("unrar")
                .env("LC_ALL", "C")
                .arg("lt")
                .arg(path)
                .output()
                .map_err(|e| format!("Failed to run unrar: {e}"))?;
            if !out.status.success() {
                return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
            }
            parse_unrar_lt_listing(&String::from_utf8_lossy(&out.stdout))
        }
    };

    // Synthesize implicit parent directories so tree counts and navigation always work.
    let mut explicit_dirs: HashSet<String> = HashSet::new();
    let mut file_count = 0usize;
    let mut total_uncompressed = 0u64;
    let mut total_compressed = 0u64;

    for e in &entries {
        if e.is_dir {
            explicit_dirs.insert(e.path.clone());
        } else {
            file_count += 1;
            total_uncompressed = total_uncompressed.saturating_add(e.uncompressed_size);
            if let Some(c) = e.compressed_size {
                total_compressed = total_compressed.saturating_add(c);
            }
        }
        let mut cur = e.path.as_str();
        while let Some((parent, _)) = cur.rsplit_once('/') {
            if !parent.is_empty() {
                explicit_dirs.insert(parent.to_string());
            }
            cur = parent;
        }
    }

    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());

    Ok(ArchiveSummary {
        path: path.to_path_buf(),
        name,
        format,
        archive_size,
        total_uncompressed,
        total_compressed,
        file_count,
        dir_count: explicit_dirs.len(),
        entries,
    })
}

/// Lists direct children of `virtual_dir` (empty string = archive root) or searches across
/// the entire archive when `filter` is non-empty.
pub fn list_virtual_dir(
    entries: &[RawArchiveEntry],
    virtual_dir: &str,
    filter: &str,
) -> Vec<DisplayEntry> {
    let q = filter.trim().to_lowercase();
    if !q.is_empty() {
        let mut out: Vec<DisplayEntry> = entries
            .iter()
            .filter(|e| e.path.to_lowercase().contains(&q))
            .map(|e| {
                let (parent, name) = match e.path.rsplit_once('/') {
                    Some((p, n)) => (p.to_string(), n.to_string()),
                    None => (String::new(), e.path.clone()),
                };
                DisplayEntry {
                    full_path: e.path.clone(),
                    name: name.clone(),
                    rel_subtitle: parent,
                    is_dir: e.is_dir,
                    uncompressed_size: e.uncompressed_size,
                    compressed_size: e.compressed_size,
                    modified: e.modified.clone(),
                    permissions: e.permissions.clone(),
                    icon_name: icon_for_filename(&name, e.is_dir),
                    child_count: 0,
                }
            })
            .collect();
        out.sort_by(|a, b| {
            b.is_dir
                .cmp(&a.is_dir)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        return out;
    }

    let prefix = if virtual_dir.is_empty() {
        String::new()
    } else {
        format!("{virtual_dir}/")
    };

    // Map direct child name -> DisplayEntry
    let mut dirs: BTreeMap<String, DisplayEntry> = BTreeMap::new();
    let mut dir_direct_children: HashMap<String, HashSet<String>> = HashMap::new();
    let mut files: Vec<DisplayEntry> = Vec::new();

    for e in entries {
        let rest = if prefix.is_empty() {
            e.path.as_str()
        } else if let Some(r) = e.path.strip_prefix(&prefix) {
            r
        } else {
            continue;
        };
        if rest.is_empty() {
            continue;
        }
        if let Some((first, tail)) = rest.split_once('/') {
            let full = if prefix.is_empty() {
                first.to_string()
            } else {
                format!("{prefix}{first}")
            };
            let entry = dirs.entry(first.to_string()).or_insert_with(|| DisplayEntry {
                full_path: full,
                name: first.to_string(),
                rel_subtitle: String::new(),
                is_dir: true,
                uncompressed_size: 0,
                compressed_size: None,
                modified: e.modified.clone(),
                permissions: String::new(),
                icon_name: "folder",
                child_count: 0,
            });
            if !e.is_dir {
                entry.uncompressed_size = entry.uncompressed_size.saturating_add(e.uncompressed_size);
            }
            if let Some(sub_first) = tail.split('/').next() {
                if !sub_first.is_empty() {
                    dir_direct_children
                        .entry(first.to_string())
                        .or_default()
                        .insert(sub_first.to_string());
                }
            }
        } else if e.is_dir {
            let full = if prefix.is_empty() {
                rest.to_string()
            } else {
                format!("{prefix}{rest}")
            };
            let entry = dirs.entry(rest.to_string()).or_insert_with(|| DisplayEntry {
                full_path: full,
                name: rest.to_string(),
                rel_subtitle: String::new(),
                is_dir: true,
                uncompressed_size: 0,
                compressed_size: None,
                modified: e.modified.clone(),
                permissions: e.permissions.clone(),
                icon_name: "folder",
                child_count: 0,
            });
            if entry.modified.is_empty() {
                entry.modified = e.modified.clone();
            }
            if entry.permissions.is_empty() {
                entry.permissions = e.permissions.clone();
            }
        } else {
            files.push(DisplayEntry {
                full_path: e.path.clone(),
                name: rest.to_string(),
                rel_subtitle: String::new(),
                is_dir: false,
                uncompressed_size: e.uncompressed_size,
                compressed_size: e.compressed_size,
                modified: e.modified.clone(),
                permissions: e.permissions.clone(),
                icon_name: icon_for_filename(rest, false),
                child_count: 0,
            });
        }
    }

    let mut result: Vec<DisplayEntry> = dirs
        .into_iter()
        .map(|(k, mut d)| {
            d.child_count = dir_direct_children.get(&k).map(|s| s.len()).unwrap_or(0);
            d
        })
        .collect();
    result.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));

    files.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    result.extend(files);
    result
}

/// Builds breadcrumbs `(label, virtual_path)` for an archive virtual directory.
pub fn build_virtual_breadcrumbs(archive_name: &str, virtual_dir: &str) -> Vec<(String, String)> {
    let mut crumbs = vec![(archive_name.to_string(), String::new())];
    if virtual_dir.is_empty() {
        return crumbs;
    }
    let mut acc = String::new();
    for seg in virtual_dir.split('/').filter(|s| !s.is_empty()) {
        if !acc.is_empty() {
            acc.push('/');
        }
        acc.push_str(seg);
        crumbs.push((seg.to_string(), acc.clone()));
    }
    crumbs
}

/// Extracts all or selected members of `archive` to `dest_dir` (optionally inside a subfolder
/// named after the archive stem).
pub fn extract_archive(
    archive: &Path,
    format: ArchiveFormat,
    dest_dir: &Path,
    into_subfolder: bool,
    selected_members: &[String],
) -> Result<PathBuf, String> {
    let target = if into_subfolder {
        dest_dir.join(ArchiveFormat::strip_stem(archive))
    } else {
        dest_dir.to_path_buf()
    };
    fs::create_dir_all(&target)
        .map_err(|e| format!("Cannot create destination {}: {e}", target.display()))?;

    let output = match format {
        ArchiveFormat::Tar
        | ArchiveFormat::TarGz
        | ArchiveFormat::TarXz
        | ArchiveFormat::TarBz2
        | ArchiveFormat::TarZst => {
            let mut cmd = Command::new("tar");
            cmd.env("LC_ALL", "C");
            if format == ArchiveFormat::TarZst {
                cmd.arg("--zstd");
            }
            cmd.arg("-xf").arg(archive).arg("-C").arg(&target);
            for m in selected_members {
                cmd.arg(m);
            }
            cmd.output().map_err(|e| format!("tar failed: {e}"))?
        }
        ArchiveFormat::Zip => {
            let mut cmd = Command::new("unzip");
            cmd.env("LC_ALL", "C")
                .arg("-o")
                .arg(archive)
                .arg("-d")
                .arg(&target);
            for m in selected_members {
                cmd.arg(m);
                cmd.arg(format!("{m}/*"));
            }
            cmd.output().map_err(|e| format!("unzip failed: {e}"))?
        }
        ArchiveFormat::SevenZ => {
            let mut cmd = Command::new("7z");
            cmd.env("LC_ALL", "C")
                .arg("x")
                .arg("-y")
                .arg(format!("-o{}", target.display()))
                .arg(archive);
            for m in selected_members {
                cmd.arg(m);
            }
            cmd.output().map_err(|e| format!("7z failed: {e}"))?
        }
        ArchiveFormat::Rar => {
            let mut cmd = Command::new("unrar");
            cmd.env("LC_ALL", "C").args(["x", "-o+"]).arg(archive);
            for m in selected_members {
                cmd.arg(m);
            }
            cmd.arg(&target);
            cmd.output().map_err(|e| format!("unrar failed: {e}"))?
        }
    };

    // Note: unzip exits 11 if a wildcard pattern (e.g. file/*) matched nothing even though `file` extracted fine.
    let ok = output.status.success()
        || (format == ArchiveFormat::Zip
            && !selected_members.is_empty()
            && output.status.code() == Some(11));
    if !ok {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let detail = if !stderr.is_empty() { stderr } else { stdout };
        return Err(if detail.is_empty() {
            "Extraction failed".into()
        } else {
            detail
        });
    }
    Ok(target)
}

/// Tests integrity of `archive` using real `tar -tf`, `unzip -t`, `7z t`, `unrar t`.
pub fn test_archive_integrity(archive: &Path, format: ArchiveFormat) -> Result<String, String> {
    let output = match format {
        ArchiveFormat::Tar
        | ArchiveFormat::TarGz
        | ArchiveFormat::TarXz
        | ArchiveFormat::TarBz2
        | ArchiveFormat::TarZst => {
            let mut cmd = Command::new("tar");
            cmd.env("LC_ALL", "C");
            if format == ArchiveFormat::TarZst {
                cmd.arg("--zstd");
            }
            cmd.arg("-tf")
                .arg(archive)
                .output()
                .map_err(|e| format!("tar test failed: {e}"))?
        }
        ArchiveFormat::Zip => Command::new("unzip")
            .env("LC_ALL", "C")
            .arg("-t")
            .arg(archive)
            .output()
            .map_err(|e| format!("unzip test failed: {e}"))?,
        ArchiveFormat::SevenZ => Command::new("7z")
            .env("LC_ALL", "C")
            .arg("t")
            .arg(archive)
            .output()
            .map_err(|e| format!("7z test failed: {e}"))?,
        ArchiveFormat::Rar => Command::new("unrar")
            .env("LC_ALL", "C")
            .arg("t")
            .arg(archive)
            .output()
            .map_err(|e| format!("unrar test failed: {e}"))?,
    };

    if output.status.success() {
        Ok("Integrity test passed — no errors detected.".into())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let msg = if !stderr.is_empty() { stderr } else { stdout };
        Err(if msg.is_empty() {
            "Integrity test failed — archive may be corrupted.".into()
        } else {
            msg
        })
    }
}

/// Creates a new archive from `source_path` (file or directory).
pub fn create_archive(
    dest_dir: &Path,
    archive_name: &str,
    format: ArchiveFormat,
    level: CompressionLevel,
    source_path: &Path,
) -> Result<PathBuf, String> {
    if !source_path.exists() {
        return Err(format!("Source does not exist: {}", source_path.display()));
    }
    let clean_name = archive_name.trim();
    if clean_name.is_empty() {
        return Err("Archive name cannot be empty".into());
    }
    fs::create_dir_all(dest_dir)
        .map_err(|e| format!("Cannot create destination {}: {e}", dest_dir.display()))?;

    let ext = format.short_ext();
    let filename = if clean_name.to_lowercase().ends_with(ext) {
        clean_name.to_string()
    } else {
        format!("{clean_name}{ext}")
    };
    let dest_archive = dest_dir.join(&filename);
    if dest_archive.exists() {
        let _ = fs::remove_file(&dest_archive);
    }

    let parent = source_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("/"));
    let leaf = source_path
        .file_name()
        .ok_or_else(|| "Invalid source path".to_string())?;

    let output = match format {
        ArchiveFormat::TarGz => {
            let gz_opt = match level {
                CompressionLevel::Fast => "-1",
                CompressionLevel::Normal => "-6",
                CompressionLevel::Ultra => "-9",
            };
            Command::new("tar")
                .env("GZIP", gz_opt)
                .arg("-czf")
                .arg(&dest_archive)
                .arg("-C")
                .arg(parent)
                .arg(leaf)
                .output()
                .map_err(|e| format!("tar failed: {e}"))?
        }
        ArchiveFormat::TarXz => {
            let xz_opt = match level {
                CompressionLevel::Fast => "-1",
                CompressionLevel::Normal => "-6",
                CompressionLevel::Ultra => "-9",
            };
            Command::new("tar")
                .env("XZ_OPT", xz_opt)
                .arg("-cJf")
                .arg(&dest_archive)
                .arg("-C")
                .arg(parent)
                .arg(leaf)
                .output()
                .map_err(|e| format!("tar xz failed: {e}"))?
        }
        ArchiveFormat::TarZst => {
            let zst_lvl = match level {
                CompressionLevel::Fast => "zstd -1",
                CompressionLevel::Normal => "zstd -3",
                CompressionLevel::Ultra => "zstd -19",
            };
            Command::new("tar")
                .arg("-I")
                .arg(zst_lvl)
                .arg("-cf")
                .arg(&dest_archive)
                .arg("-C")
                .arg(parent)
                .arg(leaf)
                .output()
                .map_err(|e| format!("tar zstd failed: {e}"))?
        }
        ArchiveFormat::TarBz2 => Command::new("tar")
            .arg("-cjf")
            .arg(&dest_archive)
            .arg("-C")
            .arg(parent)
            .arg(leaf)
            .output()
            .map_err(|e| format!("tar bz2 failed: {e}"))?,
        ArchiveFormat::Tar => Command::new("tar")
            .arg("-cf")
            .arg(&dest_archive)
            .arg("-C")
            .arg(parent)
            .arg(leaf)
            .output()
            .map_err(|e| format!("tar failed: {e}"))?,
        ArchiveFormat::Zip => {
            let zip_lvl = match level {
                CompressionLevel::Fast => "-1",
                CompressionLevel::Normal => "-6",
                CompressionLevel::Ultra => "-9",
            };
            Command::new("zip")
                .current_dir(parent)
                .args(["-rq", zip_lvl])
                .arg(&dest_archive)
                .arg(leaf)
                .output()
                .map_err(|e| format!("zip failed: {e}"))?
        }
        ArchiveFormat::SevenZ => {
            let sz_lvl = match level {
                CompressionLevel::Fast => "-mx=1",
                CompressionLevel::Normal => "-mx=5",
                CompressionLevel::Ultra => "-mx=9",
            };
            Command::new("7z")
                .current_dir(parent)
                .args(["a", "-bd", sz_lvl])
                .arg(&dest_archive)
                .arg(leaf)
                .output()
                .map_err(|e| format!("7z failed: {e}"))?
        }
        ArchiveFormat::Rar => {
            return Err("Creating .rar archives is not supported (unrar is read-only)".into());
        }
    };

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            "Failed to create archive".into()
        } else {
            stderr
        });
    }
    Ok(dest_archive)
}

/// Adds a file or directory to an existing `.zip`, `.7z`, or `.tar` archive.
pub fn add_to_archive(
    archive: &Path,
    format: ArchiveFormat,
    source_path: &Path,
) -> Result<(), String> {
    if !source_path.exists() {
        return Err(format!("Path not found: {}", source_path.display()));
    }
    let parent = source_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("/"));
    let leaf = source_path
        .file_name()
        .ok_or_else(|| "Invalid source path".to_string())?;

    let output = match format {
        ArchiveFormat::Zip => Command::new("zip")
            .current_dir(parent)
            .args(["-rq"])
            .arg(archive)
            .arg(leaf)
            .output()
            .map_err(|e| format!("zip failed: {e}"))?,
        ArchiveFormat::SevenZ => Command::new("7z")
            .current_dir(parent)
            .args(["a", "-bd"])
            .arg(archive)
            .arg(leaf)
            .output()
            .map_err(|e| format!("7z failed: {e}"))?,
        ArchiveFormat::Tar => Command::new("tar")
            .arg("-rf")
            .arg(archive)
            .arg("-C")
            .arg(parent)
            .arg(leaf)
            .output()
            .map_err(|e| format!("tar failed: {e}"))?,
        _ => {
            return Err(format!(
                "Adding files in-place is supported for .zip, .7z, and .tar (not {})",
                format.short_ext()
            ));
        }
    };

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            "Failed to add files to archive".into()
        } else {
            stderr
        });
    }
    Ok(())
}

/// Discovers real archives in `~/Downloads`, `~/Documents`, and `~` for the landing picker.
pub fn discover_archives() -> Vec<DiscoveredArchive> {
    let home = home_dir();
    let roots = [
        (home.join("Downloads"), "Downloads"),
        (home.join("Documents"), "Documents"),
        (home.clone(), "Home"),
    ];
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut found = Vec::new();

    for (dir, label) in roots {
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for entry in rd.flatten() {
            let path = entry.path();
            if !path.is_file() || !seen.insert(path.clone()) {
                continue;
            }
            let Some(format) = ArchiveFormat::detect(&path) else {
                continue;
            };
            let meta = entry.metadata().ok();
            let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
            let mtime = meta.as_ref().and_then(|m| m.modified().ok());
            let mtime_secs = mtime
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let modified_text = mtime.map(format_system_time).unwrap_or_default();
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            found.push(DiscoveredArchive {
                path,
                name,
                parent_label: label.to_string(),
                format,
                size_text: format_bytes(size),
                modified_text,
                mtime_secs,
            });
        }
    }
    found.sort_by(|a, b| b.mtime_secs.cmp(&a.mtime_secs).then_with(|| a.name.cmp(&b.name)));
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_tar_listing_with_spaces() {
        let sample = "\
drwxr-xr-x user/user         0 2026-12-17 13:41 project/
-rw-r--r-- user/user      1024 2026-12-17 13:41 project/hello world.txt
-rw-r--r-- user/user       256 2026-12-17 13:41 ./project/sub/data.json
";
        let entries = parse_tar_listing(sample);
        assert_eq!(entries.len(), 3);
        assert!(entries[0].is_dir);
        assert_eq!(entries[0].path, "project");
        assert_eq!(entries[1].path, "project/hello world.txt");
        assert_eq!(entries[1].uncompressed_size, 1024);
        assert_eq!(entries[2].path, "project/sub/data.json");
    }

    #[test]
    fn test_parse_zipinfo_listing() {
        let sample = "\
Archive:  /tmp/test.zip
Zip file size: 657 bytes, number of entries: 2
drwxrwxrwx  3.0 unx        0 bx        0 stor 26-Dec-17 13:41 docs/
-rw-rw-rw-  3.0 unx      600 tx       21 defN 26-Dec-17 13:41 docs/readme notes.md
2 files, 600 bytes uncompressed, 21 bytes compressed:  96.5%
";
        let entries = parse_zipinfo_listing(sample);
        assert_eq!(entries.len(), 2);
        assert!(entries[0].is_dir);
        assert_eq!(entries[1].path, "docs/readme notes.md");
        assert_eq!(entries[1].uncompressed_size, 600);
        assert_eq!(entries[1].compressed_size, Some(21));
    }

    #[test]
    fn test_parse_7z_and_unrar_listings() {
        let sz = "\
7-Zip 26.06
----------
Path = src
Size = 0
Packed Size = 0
Modified = 2026-12-17 13:41:59
Attributes = D drwxrwxrwx

Path = src/main.rs
Size = 420
Packed Size = 180
Modified = 2026-12-17 13:41:59
Attributes = A -rw-r--r--
";
        let e7 = parse_7z_slt_listing(sz);
        assert_eq!(e7.len(), 2);
        assert!(e7[0].is_dir);
        assert_eq!(e7[1].path, "src/main.rs");
        assert_eq!(e7[1].compressed_size, Some(180));

        let rar = "\
Name: photos/img 1.png
Type: File
Size: 4096
Packed size: 2048
mtime: 2026-12-17 12:00:00
Attributes: -rw-r--r--
";
        let er = parse_unrar_lt_listing(rar);
        assert_eq!(er.len(), 1);
        assert_eq!(er[0].path, "photos/img 1.png");
        assert_eq!(er[0].uncompressed_size, 4096);
        assert_eq!(er[0].compressed_size, Some(2048));
    }

    #[test]
    fn test_virtual_tree_navigation_and_filter() {
        let entries = vec![
            RawArchiveEntry {
                path: "src/ui/Main.slint".into(),
                is_dir: false,
                uncompressed_size: 2000,
                compressed_size: Some(600),
                modified: "2026-12-17 10:00".into(),
                permissions: "-rw-r--r--".into(),
            },
            RawArchiveEntry {
                path: "src/main.rs".into(),
                is_dir: false,
                uncompressed_size: 1000,
                compressed_size: Some(400),
                modified: "2026-12-17 10:00".into(),
                permissions: "-rw-r--r--".into(),
            },
            RawArchiveEntry {
                path: "README.md".into(),
                is_dir: false,
                uncompressed_size: 500,
                compressed_size: Some(250),
                modified: "2026-12-17 10:00".into(),
                permissions: "-rw-r--r--".into(),
            },
        ];

        let root = list_virtual_dir(&entries, "", "");
        assert_eq!(root.len(), 2);
        assert!(root[0].is_dir);
        assert_eq!(root[0].name, "src");
        assert_eq!(root[0].child_count, 2);
        assert_eq!(root[0].uncompressed_size, 3000);
        assert_eq!(root[1].name, "README.md");

        let sub = list_virtual_dir(&entries, "src", "");
        assert_eq!(sub.len(), 2);
        assert_eq!(sub[0].name, "ui");
        assert_eq!(sub[1].name, "main.rs");

        let filtered = list_virtual_dir(&entries, "", "slint");
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].name, "Main.slint");
        assert_eq!(filtered[0].rel_subtitle, "src/ui");
    }

    #[test]
    fn test_create_list_test_extract_add_roundtrip() {
        let base = std::env::temp_dir().join(format!("ark-roundtrip-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let src = base.join("sample_project");
        fs::create_dir_all(src.join("nested")).unwrap();
        fs::write(src.join("notes.txt"), "KDE Ark Rust port test\n".repeat(30)).unwrap();
        fs::write(src.join("nested/config.toml"), "theme = \"breeze-dark\"\n").unwrap();

        // 1. Create .tar.gz and roundtrip
        let targz = create_archive(
            &base,
            "bundle",
            ArchiveFormat::TarGz,
            CompressionLevel::Normal,
            &src,
        )
        .expect("create tar.gz");
        assert!(targz.is_file());
        let summary = open_archive(&targz).expect("open tar.gz");
        assert_eq!(summary.file_count, 2);
        assert!(test_archive_integrity(&targz, ArchiveFormat::TarGz).is_ok());

        let out_tar = base.join("out_tar");
        let extracted = extract_archive(&targz, ArchiveFormat::TarGz, &out_tar, true, &[])
            .expect("extract tar.gz");
        assert!(extracted.join("sample_project/notes.txt").is_file());
        assert!(extracted.join("sample_project/nested/config.toml").is_file());

        // 2. Create .zip, add an extra file, and extract selected
        let zip_path = create_archive(
            &base,
            "bundle_zip",
            ArchiveFormat::Zip,
            CompressionLevel::Fast,
            &src,
        )
        .expect("create zip");
        let extra = base.join("extra.txt");
        fs::write(&extra, "added to existing zip").unwrap();
        add_to_archive(&zip_path, ArchiveFormat::Zip, &extra).expect("add to zip");

        let zip_summary = open_archive(&zip_path).expect("open zip");
        assert_eq!(zip_summary.file_count, 3);
        assert!(test_archive_integrity(&zip_path, ArchiveFormat::Zip).is_ok());

        let out_zip = base.join("out_zip");
        extract_archive(
            &zip_path,
            ArchiveFormat::Zip,
            &out_zip,
            false,
            &["extra.txt".into()],
        )
        .expect("extract selected zip");
        assert!(out_zip.join("extra.txt").is_file());

        let _ = fs::remove_dir_all(&base);
    }
}
