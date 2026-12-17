// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

use rustma_extra_common::util::{format_bytes, format_system_time, home_dir};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::UNIX_EPOCH;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortBy {
    Name,
    Size,
    Modified,
}

impl SortBy {
    pub fn from_index(idx: i32) -> Self {
        match idx {
            1 => SortBy::Size,
            2 => SortBy::Modified,
            _ => SortBy::Name,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SortBy::Name => "Name",
            SortBy::Size => "Size",
            SortBy::Modified => "Modified",
        }
    }
}

#[derive(Clone, Debug)]
pub struct PlaceItem {
    pub label: String,
    pub path: PathBuf,
    pub icon_name: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BreadcrumbSegment {
    pub label: String,
    pub path: PathBuf,
}

#[derive(Clone, Debug)]
pub struct FileEntry {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    pub is_hidden: bool,
    pub is_symlink: bool,
    pub size_bytes: u64,
    pub size_text: String,
    pub modified_secs: u64,
    pub modified_text: String,
    pub permissions_text: String,
    pub mime_label: &'static str,
    pub icon_name: &'static str,
    pub child_count: Option<usize>,
}

pub fn default_places() -> Vec<PlaceItem> {
    let home = home_dir();
    vec![
        PlaceItem {
            label: "Home".to_string(),
            path: home.clone(),
            icon_name: "user-home",
        },
        PlaceItem {
            label: "Downloads".to_string(),
            path: home.join("Downloads"),
            icon_name: "folder-downloads",
        },
        PlaceItem {
            label: "Documents".to_string(),
            path: home.join("Documents"),
            icon_name: "folder-documents",
        },
        PlaceItem {
            label: "Pictures".to_string(),
            path: home.join("Pictures"),
            icon_name: "folder-pictures",
        },
        PlaceItem {
            label: "Music".to_string(),
            path: home.join("Music"),
            icon_name: "folder-music",
        },
        PlaceItem {
            label: "Videos".to_string(),
            path: home.join("Videos"),
            icon_name: "folder-videos",
        },
        PlaceItem {
            label: "Root (/)".to_string(),
            path: PathBuf::from("/"),
            icon_name: "drive-harddisk",
        },
    ]
}

pub fn build_breadcrumbs(path: &Path) -> Vec<BreadcrumbSegment> {
    let mut segs = Vec::new();
    let mut acc = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::RootDir => {
                acc.push("/");
                segs.push(BreadcrumbSegment {
                    label: "/".to_string(),
                    path: acc.clone(),
                });
            }
            Component::Normal(part) => {
                acc.push(part);
                segs.push(BreadcrumbSegment {
                    label: part.to_string_lossy().into_owned(),
                    path: acc.clone(),
                });
            }
            _ => {}
        }
    }
    if segs.is_empty() {
        segs.push(BreadcrumbSegment {
            label: "/".to_string(),
            path: PathBuf::from("/"),
        });
    }
    segs
}

pub fn format_unix_mode(mode: u32, is_dir: bool) -> String {
    let mut s = String::with_capacity(10);
    s.push(if is_dir { 'd' } else { '-' });
    let flags = [
        (0o400, 'r'),
        (0o200, 'w'),
        (0o100, 'x'),
        (0o040, 'r'),
        (0o020, 'w'),
        (0o010, 'x'),
        (0o004, 'r'),
        (0o002, 'w'),
        (0o001, 'x'),
    ];
    for (bit, ch) in flags {
        s.push(if mode & bit != 0 { ch } else { '-' });
    }
    s
}

/// Maps a file path to a Breeze Dark MIME icon name and human-readable type description.
pub fn mime_info_for(path: &Path, is_dir: bool) -> (&'static str, &'static str) {
    if is_dir {
        let lower = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.to_ascii_lowercase())
            .unwrap_or_default();
        let icon = match lower.as_str() {
            "downloads" => "folder-downloads",
            "documents" => "folder-documents",
            "pictures" | "dcim" => "folder-pictures",
            "music" => "folder-music",
            "videos" => "folder-videos",
            _ => "folder",
        };
        return (icon, "Folder");
    }

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();

    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "bmp" | "ico" | "avif" => {
            ("image-x-generic", "Image")
        }
        "mp3" | "wav" | "ogg" | "opus" | "flac" | "m4a" | "aac" => ("audio-x-generic", "Audio"),
        "mp4" | "mkv" | "webm" | "avi" | "mov" | "m4v" => ("video-x-generic", "Video"),
        "pdf" => ("application-pdf", "PDF Document"),
        "md" | "markdown" => ("text-markdown", "Markdown Document"),
        "txt" | "log" | "csv" | "ini" | "cfg" | "conf" | "toml" | "yaml" | "yml" | "json"
        | "xml" => ("text-x-generic", "Text File"),
        "rs" | "py" | "sh" | "bash" | "c" | "h" | "cpp" | "js" | "ts" | "slint" | "qml" => {
            ("text-x-script", "Source / Script")
        }
        "zip" | "tar" | "gz" | "xz" | "bz2" | "zst" | "7z" | "rar" => {
            ("application-x-archive", "Archive")
        }
        _ => ("application-octet-stream", "File"),
    }
}

pub fn list_directory(
    dir: &Path,
    show_hidden: bool,
    sort_by: SortBy,
    search_query: &str,
) -> Result<Vec<FileEntry>, String> {
    let rd = fs::read_dir(dir).map_err(|e| format!("Cannot read {}: {e}", dir.display()))?;
    let query = search_query.trim().to_lowercase();
    let mut entries = Vec::new();

    for item in rd.flatten() {
        let path = item.path();
        let name = item.file_name().to_string_lossy().into_owned();
        let is_hidden = name.starts_with('.');
        if is_hidden && !show_hidden {
            continue;
        }
        if !query.is_empty() && !name.to_lowercase().contains(&query) {
            continue;
        }

        let sym_meta = fs::symlink_metadata(&path).ok();
        let is_symlink = sym_meta
            .as_ref()
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false);
        let meta = match fs::metadata(&path).ok().or(sym_meta) {
            Some(m) => m,
            None => continue,
        };

        let is_dir = meta.is_dir();
        let size_bytes = if is_dir { 0 } else { meta.len() };
        let modified = meta.modified().unwrap_or(UNIX_EPOCH);
        let modified_secs = modified
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let mode = meta.permissions().mode();
        let permissions_text = format_unix_mode(mode, is_dir);
        let (icon_name, mime_label) = mime_info_for(&path, is_dir);

        let child_count = if is_dir {
            fs::read_dir(&path)
                .ok()
                .map(|r| {
                    r.flatten()
                        .filter(|e| {
                            show_hidden || !e.file_name().to_string_lossy().starts_with('.')
                        })
                        .count()
                })
        } else {
            None
        };

        let size_text = if is_dir {
            match child_count {
                Some(1) => "1 item".to_string(),
                Some(n) => format!("{n} items"),
                None => "Folder".to_string(),
            }
        } else {
            format_bytes(size_bytes)
        };

        entries.push(FileEntry {
            path,
            name,
            is_dir,
            is_hidden,
            is_symlink,
            size_bytes,
            size_text,
            modified_secs,
            modified_text: format_system_time(modified),
            permissions_text,
            mime_label,
            icon_name,
            child_count,
        });
    }

    // Always place folders before files, then apply chosen sort key
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| match sort_by {
                SortBy::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
                SortBy::Size => b
                    .size_bytes
                    .cmp(&a.size_bytes)
                    .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
                SortBy::Modified => b
                    .modified_secs
                    .cmp(&a.modified_secs)
                    .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
            })
    });

    Ok(entries)
}

pub fn create_folder(parent: &Path, name: &str) -> Result<PathBuf, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." || trimmed.contains('/') {
        return Err("Invalid folder name.".to_string());
    }
    let target = parent.join(trimmed);
    if target.exists() {
        return Err(format!("\"{trimmed}\" already exists."));
    }
    fs::create_dir(&target).map_err(|e| format!("Failed to create folder: {e}"))?;
    Ok(target)
}

pub fn rename_entry(path: &Path, new_name: &str) -> Result<PathBuf, String> {
    let trimmed = new_name.trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." || trimmed.contains('/') {
        return Err("Invalid name.".to_string());
    }
    let Some(parent) = path.parent() else {
        return Err("Cannot rename root directory.".to_string());
    };
    let target = parent.join(trimmed);
    if target == path {
        return Ok(target);
    }
    if target.exists() {
        return Err(format!("\"{trimmed}\" already exists."));
    }
    fs::rename(path, &target).map_err(|e| format!("Rename failed: {e}"))?;
    Ok(target)
}

pub fn delete_entry(path: &Path) -> Result<(), String> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("Cannot inspect item: {e}"))?;
    if meta.is_dir() {
        fs::remove_dir_all(path).map_err(|e| format!("Failed to delete folder: {e}"))
    } else {
        fs::remove_file(path).map_err(|e| format!("Failed to delete file: {e}"))
    }
}

pub fn open_with_xdg(path: &Path) -> Result<(), String> {
    Command::new("xdg-open")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Failed to launch xdg-open: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_build_breadcrumbs() {
        let segs = build_breadcrumbs(Path::new("/home/user/Pictures"));
        assert_eq!(segs.len(), 4);
        assert_eq!(segs[0].label, "/");
        assert_eq!(segs[0].path, PathBuf::from("/"));
        assert_eq!(segs[1].label, "home");
        assert_eq!(segs[2].label, "user");
        assert_eq!(segs[3].label, "Pictures");
        assert_eq!(segs[3].path, PathBuf::from("/home/user/Pictures"));
    }

    #[test]
    fn test_mime_info_for() {
        assert_eq!(mime_info_for(Path::new("/a/photo.jpg"), false).0, "image-x-generic");
        assert_eq!(mime_info_for(Path::new("/a/song.flac"), false).0, "audio-x-generic");
        assert_eq!(mime_info_for(Path::new("/a/doc.pdf"), false).0, "application-pdf");
        assert_eq!(mime_info_for(Path::new("/a/note.md"), false).0, "text-markdown");
        assert_eq!(mime_info_for(Path::new("/a/Downloads"), true).0, "folder-downloads");
        assert_eq!(mime_info_for(Path::new("/a/Work"), true).0, "folder");
    }

    #[test]
    fn test_format_unix_mode() {
        assert_eq!(format_unix_mode(0o755, true), "drwxr-xr-x");
        assert_eq!(format_unix_mode(0o644, false), "-rw-r--r--");
    }

    #[test]
    fn test_directory_ops_and_sorting() {
        let base = std::env::temp_dir().join(format!("rustma-files-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();

        let sub = create_folder(&base, "Alpha").unwrap();
        assert!(sub.is_dir());
        fs::write(base.join(".secret"), b"hidden").unwrap();
        fs::write(base.join("small.txt"), b"hi").unwrap();
        fs::write(base.join("big.pdf"), vec![0u8; 4096]).unwrap();

        let visible = list_directory(&base, false, SortBy::Name, "").unwrap();
        assert_eq!(visible.len(), 3);
        assert!(visible[0].is_dir);
        assert_eq!(visible[0].name, "Alpha");
        assert_eq!(visible[1].name, "big.pdf");
        assert_eq!(visible[2].name, "small.txt");

        let with_hidden = list_directory(&base, true, SortBy::Size, "").unwrap();
        assert_eq!(with_hidden.len(), 4);
        assert_eq!(with_hidden[0].name, "Alpha");
        assert_eq!(with_hidden[1].name, "big.pdf");

        let renamed = rename_entry(&base.join("small.txt"), "tiny.txt").unwrap();
        assert!(renamed.is_file());
        delete_entry(&renamed).unwrap();
        assert!(!renamed.exists());

        let _ = fs::remove_dir_all(&base);
    }
}
