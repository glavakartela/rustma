// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Real filesystem operations, FreeDesktop Trash, `/proc/mounts` + `statvfs` storage scanner,
//! recursive copy/move, sibling launcher (`rustma-ark`, `rustma-qmlkonsole`), and SHA-256 / CRC32
//! checksum calculator for `rustma-dolphin`.

use rustma_extra_common::util::{format_bytes, format_system_time, home_dir};
use std::collections::HashSet;
use std::ffi::{CStr, CString};
use std::fs;
use std::io::Read;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortBy {
    Name,
    Size,
    Modified,
    Type,
}

#[derive(Clone, Debug)]
pub struct PlaceEntry {
    pub label: String,
    pub path: PathBuf,
    pub icon_name: &'static str,
}

#[derive(Clone, Debug)]
pub struct StorageDevice {
    pub label: String,
    pub mount_point: PathBuf,
    pub fs_type: String,
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub icon_name: &'static str,
}

impl StorageDevice {
    pub fn ratio(&self) -> f32 {
        if self.total_bytes == 0 {
            0.0
        } else {
            (self.used_bytes as f64 / self.total_bytes as f64).clamp(0.0, 1.0) as f32
        }
    }

    pub fn usage_text(&self) -> String {
        format!(
            "{} / {}",
            format_bytes(self.used_bytes),
            format_bytes(self.total_bytes)
        )
    }
}

#[derive(Clone, Debug)]
pub struct FileEntry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub is_hidden: bool,
    pub is_archive: bool,
    pub is_image: bool,
    pub size: u64,
    pub size_text: String,
    pub modified_secs: u64,
    pub modified_text: String,
    pub mime_label: &'static str,
    pub icon_name: &'static str,
    pub permissions_text: String,
    pub owner_group: String,
}

#[derive(Clone, Debug)]
pub struct ChecksumResult {
    pub bytes: u64,
    pub crc32_hex: String,
    pub sha256_hex: String,
}

pub fn trash_dir() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".local/share"))
        .join("Trash")
}

pub fn trash_files_dir() -> PathBuf {
    trash_dir().join("files")
}

pub fn default_places() -> Vec<PlaceEntry> {
    let home = home_dir();
    let trash_files = trash_files_dir();
    let _ = fs::create_dir_all(&trash_files);
    let trash_has_items = fs::read_dir(&trash_files)
        .ok()
        .and_then(|mut rd| rd.next())
        .is_some();

    let mut places = vec![PlaceEntry {
        label: "Home".into(),
        path: home.clone(),
        icon_name: "user-home",
    }];

    for (label, sub, icon) in [
        ("Desktop", "Desktop", "user-desktop"),
        ("Documents", "Documents", "folder-documents"),
        ("Downloads", "Downloads", "folder-downloads"),
        ("Pictures", "Pictures", "folder-pictures"),
        ("Music", "Music", "folder-music"),
        ("Videos", "Videos", "folder-videos"),
    ] {
        let p = home.join(sub);
        if p.is_dir() {
            places.push(PlaceEntry {
                label: label.into(),
                path: p,
                icon_name: icon,
            });
        }
    }

    places.push(PlaceEntry {
        label: "Trash".into(),
        path: trash_files,
        icon_name: if trash_has_items {
            "user-trash-full"
        } else {
            "user-trash"
        },
    });
    places.push(PlaceEntry {
        label: "Root (/)".into(),
        path: PathBuf::from("/"),
        icon_name: "folder-root",
    });
    places
}

pub fn is_archive_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    for ext in [
        ".tar.gz", ".tgz", ".tar.xz", ".txz", ".tar.bz2", ".tbz2", ".tar.zst", ".tzst", ".tar",
        ".zip", ".7z", ".rar",
    ] {
        if lower.ends_with(ext) {
            return true;
        }
    }
    false
}

pub fn is_image_name(name: &str) -> bool {
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_lowercase())
        .unwrap_or_default();
    matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif")
}

pub fn classify_file(name: &str, is_dir: bool) -> (&'static str, &'static str) {
    if is_dir {
        return ("Folder", "folder");
    }
    let lower = name.to_lowercase();
    if lower.ends_with(".tar.gz")
        || lower.ends_with(".tgz")
        || lower.ends_with(".tar.xz")
        || lower.ends_with(".tar.bz2")
        || lower.ends_with(".tar.zst")
        || lower.ends_with(".tar")
    {
        return ("TAR Archive", "application-x-tar");
    }
    let ext = Path::new(&lower)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");
    match ext {
        "zip" => ("ZIP Archive", "application-zip"),
        "7z" => ("7-Zip Archive", "application-x-7z-compressed"),
        "rar" => ("RAR Archive", "application-x-rar"),
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "svg" | "bmp" => ("Image", "image-x-generic"),
        "mp3" | "ogg" | "flac" | "wav" | "opus" | "m4a" => ("Audio", "audio-x-generic"),
        "mp4" | "mkv" | "webm" | "avi" | "mov" => ("Video", "video-x-generic"),
        "pdf" => ("PDF Document", "application-pdf"),
        "html" | "htm" | "xml" => ("Web Document", "text-html"),
        "rs" | "py" | "sh" | "js" | "ts" | "c" | "cpp" | "h" | "go" | "slint" | "toml" | "json"
        | "yaml" | "yml" => ("Source / Script", "text-x-script"),
        "txt" | "md" | "log" | "cfg" | "ini" | "conf" => ("Plain Text", "text-x-generic"),
        "appimage" | "bin" | "elf" | "so" => ("Executable", "application-x-executable"),
        _ => ("File", "text-x-generic"),
    }
}

pub fn format_permissions(mode: u32, is_dir: bool) -> String {
    let mut s = String::with_capacity(17);
    s.push(if is_dir { 'd' } else { '-' });
    for shift in [6, 3, 0] {
        let bits = (mode >> shift) & 0o7;
        s.push(if bits & 4 != 0 { 'r' } else { '-' });
        s.push(if bits & 2 != 0 { 'w' } else { '-' });
        s.push(if bits & 1 != 0 { 'x' } else { '-' });
    }
    format!("{s} ({:04o})", mode & 0o7777)
}

fn resolve_owner_group(uid: u32, gid: u32) -> String {
    let user = unsafe {
        let pw = libc::getpwuid(uid);
        if !pw.is_null() && !(*pw).pw_name.is_null() {
            CStr::from_ptr((*pw).pw_name).to_string_lossy().into_owned()
        } else {
            uid.to_string()
        }
    };
    let group = unsafe {
        let gr = libc::getgrgid(gid);
        if !gr.is_null() && !(*gr).gr_name.is_null() {
            CStr::from_ptr((*gr).gr_name).to_string_lossy().into_owned()
        } else {
            gid.to_string()
        }
    };
    format!("{user}:{group}")
}

/// Lists directory contents with Dolphin sort/filter options.
pub fn list_directory(
    dir: &Path,
    show_hidden: bool,
    folders_first: bool,
    sort_by: SortBy,
    sort_asc: bool,
    filter: &str,
) -> Result<Vec<FileEntry>, String> {
    let rd = fs::read_dir(dir).map_err(|e| format!("Cannot read {}: {e}", dir.display()))?;
    let q = filter.trim().to_lowercase();
    let mut out = Vec::new();

    for item in rd.flatten() {
        let name = item.file_name().to_string_lossy().into_owned();
        let is_hidden = name.starts_with('.');
        if !show_hidden && is_hidden {
            continue;
        }
        if !q.is_empty() && !name.to_lowercase().contains(&q) {
            continue;
        }
        let path = item.path();
        let meta = fs::metadata(&path).or_else(|_| item.metadata()).ok();
        let is_dir = meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
        let size = if is_dir {
            0
        } else {
            meta.as_ref().map(|m| m.len()).unwrap_or(0)
        };
        let size_text = if is_dir {
            let count = fs::read_dir(&path)
                .map(|r| r.count())
                .unwrap_or(0);
            if count == 1 {
                "1 item".into()
            } else {
                format!("{count} items")
            }
        } else {
            format_bytes(size)
        };
        let mtime = meta.as_ref().and_then(|m| m.modified().ok());
        let modified_secs = mtime
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let modified_text = mtime.map(format_system_time).unwrap_or_default();
        let mode = meta
            .as_ref()
            .map(|m| m.permissions().mode())
            .unwrap_or(0o644);
        let owner_group = meta
            .as_ref()
            .map(|m| resolve_owner_group(m.uid(), m.gid()))
            .unwrap_or_else(|| "—".into());

        let (mime_label, icon_name) = classify_file(&name, is_dir);
        let is_archive = !is_dir && is_archive_name(&name);
        let is_image = !is_dir && is_image_name(&name);

        out.push(FileEntry {
            name,
            path,
            is_dir,
            is_hidden,
            is_archive,
            is_image,
            size,
            size_text,
            modified_secs,
            modified_text,
            mime_label,
            icon_name,
            permissions_text: format_permissions(mode, is_dir),
            owner_group,
        });
    }

    out.sort_by(|a, b| {
        if folders_first && a.is_dir != b.is_dir {
            return b.is_dir.cmp(&a.is_dir);
        }
        let ord = match sort_by {
            SortBy::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            SortBy::Size => a
                .size
                .cmp(&b.size)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
            SortBy::Modified => a
                .modified_secs
                .cmp(&b.modified_secs)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
            SortBy::Type => a
                .mime_label
                .cmp(b.mime_label)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
        };
        if sort_asc {
            ord
        } else {
            ord.reverse()
        }
    });

    Ok(out)
}

/// Builds clickable `(label, path)` breadcrumb segments.
/// Starts at `Home` when `path` is inside the user's home directory (matching KDE Dolphin).
pub fn build_breadcrumbs(path: &Path) -> Vec<(String, PathBuf)> {
    let home = home_dir();
    if home != Path::new("/") {
        if let Ok(rel) = path.strip_prefix(&home) {
            let mut crumbs = vec![("Home".into(), home.clone())];
            let mut acc = home;
            for comp in rel.components() {
                if let std::path::Component::Normal(seg) = comp {
                    acc.push(seg);
                    crumbs.push((seg.to_string_lossy().into_owned(), acc.clone()));
                }
            }
            return crumbs;
        }
    }
    let mut crumbs = Vec::new();
    let mut acc = PathBuf::new();
    for comp in path.components() {
        use std::path::Component;
        match comp {
            Component::RootDir => {
                acc.push("/");
                crumbs.push(("/".into(), acc.clone()));
            }
            Component::Normal(seg) => {
                acc.push(seg);
                crumbs.push((seg.to_string_lossy().into_owned(), acc.clone()));
            }
            _ => {}
        }
    }
    if crumbs.is_empty() {
        crumbs.push(("/".into(), PathBuf::from("/")));
    }
    crumbs
}

fn unescape_mount_path(raw: &str) -> String {
    raw.replace("\\040", " ")
        .replace("\\011", "\t")
        .replace("\\012", "\n")
        .replace("\\134", "\\")
}

/// Parses `/proc/mounts` text and filters to real physical / user storage mount points.
pub fn parse_proc_mounts(text: &str) -> Vec<(String, PathBuf, String)> {
    let ignored_fs = [
        "proc",
        "sysfs",
        "devtmpfs",
        "devpts",
        "tmpfs",
        "cgroup",
        "cgroup2",
        "pstore",
        "securityfs",
        "debugfs",
        "tracefs",
        "configfs",
        "fusectl",
        "mqueue",
        "hugetlbfs",
        "autofs",
        "efivarfs",
        "bpf",
        "ramfs",
        "nsfs",
        "overlay",
        "squashfs",
        "fuse.portal",
        "fuse.gvfsd-fuse",
        "fuse.snapfuse",
    ];
    let mut seen_mounts: HashSet<PathBuf> = HashSet::new();
    let mut out = Vec::new();

    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let Some(device) = parts.next() else { continue };
        let Some(mp_raw) = parts.next() else { continue };
        let Some(fs_type) = parts.next() else { continue };

        if ignored_fs.contains(&fs_type) {
            continue;
        }
        let mp_str = unescape_mount_path(mp_raw);
        let mp = PathBuf::from(&mp_str);

        let interesting_mount = mp_str == "/"
            || mp_str == "/home"
            || mp_str.starts_with("/run/media/")
            || mp_str.starts_with("/media/")
            || mp_str.starts_with("/mnt/");

        if !interesting_mount || !seen_mounts.insert(mp.clone()) {
            continue;
        }
        out.push((device.to_string(), mp, fs_type.to_string()));
    }
    out
}

fn statvfs_usage(path: &Path) -> Option<(u64, u64)> {
    let c_path = CString::new(path.to_string_lossy().as_bytes()).ok()?;
    unsafe {
        let mut st: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(c_path.as_ptr(), &mut st) != 0 {
            return None;
        }
        let frsize = if st.f_frsize > 0 {
            st.f_frsize as u64
        } else {
            st.f_bsize as u64
        };
        let total = (st.f_blocks as u64).saturating_mul(frsize);
        let avail = (st.f_bavail as u64).saturating_mul(frsize);
        let free = (st.f_bfree as u64).saturating_mul(frsize);
        let used = total.saturating_sub(free.min(total));
        let _ = avail;
        Some((used, total))
    }
}

/// Discovers real storage devices & mounts from `/proc/mounts` + `libc::statvfs`.
pub fn list_storage_devices() -> Vec<StorageDevice> {
    let text = fs::read_to_string("/proc/mounts").unwrap_or_default();
    let parsed = parse_proc_mounts(&text);
    let mut devices = Vec::new();

    for (_dev, mp, fs_type) in parsed {
        if !mp.is_dir() {
            continue;
        }
        let Some((used, total)) = statvfs_usage(&mp) else {
            continue;
        };
        if total == 0 {
            continue;
        }
        let mp_str = mp.to_string_lossy();
        let (label, icon) = if mp_str == "/" {
            ("System Root".to_string(), "drive-harddisk")
        } else if mp_str == "/home" {
            ("Home Volume".to_string(), "drive-harddisk")
        } else if mp_str.starts_with("/run/media/") || mp_str.starts_with("/media/") {
            let name = mp
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| mp_str.into_owned());
            (name, "drive-removable-media")
        } else {
            let name = mp
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| mp_str.into_owned());
            (name, "drive-harddisk")
        };

        devices.push(StorageDevice {
            label,
            mount_point: mp,
            fs_type,
            total_bytes: total,
            used_bytes: used,
            icon_name: icon,
        });
    }

    if !devices.iter().any(|d| d.mount_point == Path::new("/")) {
        if let Some((used, total)) = statvfs_usage(Path::new("/")) {
            if total > 0 {
                devices.insert(
                    0,
                    StorageDevice {
                        label: "System Root".into(),
                        mount_point: PathBuf::from("/"),
                        fs_type: "rootfs".into(),
                        total_bytes: total,
                        used_bytes: used,
                        icon_name: "drive-harddisk",
                    },
                );
            }
        }
    }
    devices
}

/// Picks a non-colliding destination path when copying into a directory that already contains `name`.
fn unique_target_path(dest_dir: &Path, name: &str) -> PathBuf {
    let candidate = dest_dir.join(name);
    if !candidate.exists() {
        return candidate;
    }
    let p = Path::new(name);
    let stem = p
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| name.to_string());
    let ext = p
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();

    for i in 1..1000 {
        let suffix = if i == 1 {
            " (copy)".to_string()
        } else {
            format!(" (copy {i})")
        };
        let next = dest_dir.join(format!("{stem}{suffix}{ext}"));
        if !next.exists() {
            return next;
        }
    }
    dest_dir.join(format!("{name}.copy"))
}

/// Recursively copies a file or directory to `dest_dir`.
pub fn copy_path_into(src: &Path, dest_dir: &Path) -> Result<PathBuf, String> {
    if !src.exists() {
        return Err(format!("Source does not exist: {}", src.display()));
    }
    fs::create_dir_all(dest_dir)
        .map_err(|e| format!("Cannot create {}: {e}", dest_dir.display()))?;
    let name = src
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .ok_or_else(|| "Invalid source filename".to_string())?;
    let dst = unique_target_path(dest_dir, &name);

    // Prevent copying a directory into itself
    if src.is_dir() {
        if let (Ok(c_src), Ok(c_dst_dir)) = (fs::canonicalize(src), fs::canonicalize(dest_dir)) {
            if c_dst_dir.starts_with(&c_src) {
                return Err("Cannot copy a folder into itself".into());
            }
        }
    }

    copy_recursive_exact(src, &dst)?;
    Ok(dst)
}

fn copy_recursive_exact(src: &Path, dst: &Path) -> Result<(), String> {
    let meta = fs::symlink_metadata(src)
        .map_err(|e| format!("Cannot inspect {}: {e}", src.display()))?;
    if meta.is_dir() {
        fs::create_dir_all(dst)
            .map_err(|e| format!("Cannot create directory {}: {e}", dst.display()))?;
        let rd = fs::read_dir(src)
            .map_err(|e| format!("Cannot read directory {}: {e}", src.display()))?;
        for entry in rd.flatten() {
            let child_src = entry.path();
            let child_dst = dst.join(entry.file_name());
            copy_recursive_exact(&child_src, &child_dst)?;
        }
        Ok(())
    } else {
        fs::copy(src, dst)
            .map_err(|e| format!("Failed copying {} -> {}: {e}", src.display(), dst.display()))?;
        let _ = fs::set_permissions(dst, meta.permissions());
        Ok(())
    }
}

/// Moves a file or directory into `dest_dir` (uses `fs::rename`, with EXDEV recursive copy+remove fallback).
pub fn move_path_into(src: &Path, dest_dir: &Path) -> Result<PathBuf, String> {
    if !src.exists() {
        return Err(format!("Source does not exist: {}", src.display()));
    }
    fs::create_dir_all(dest_dir)
        .map_err(|e| format!("Cannot create {}: {e}", dest_dir.display()))?;
    let name = src
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .ok_or_else(|| "Invalid source filename".to_string())?;
    let dst = unique_target_path(dest_dir, &name);
    if src == dst {
        return Ok(dst);
    }
    if src.is_dir() {
        if let (Ok(c_src), Ok(c_dst_dir)) = (fs::canonicalize(src), fs::canonicalize(dest_dir)) {
            if c_dst_dir.starts_with(&c_src) {
                return Err("Cannot move a folder into itself".into());
            }
        }
    }
    match fs::rename(src, &dst) {
        Ok(()) => Ok(dst),
        Err(_) => {
            copy_recursive_exact(src, &dst)?;
            if src.is_dir() {
                fs::remove_dir_all(src)
                    .map_err(|e| format!("Moved copy succeeded but could not remove original: {e}"))?;
            } else {
                fs::remove_file(src)
                    .map_err(|e| format!("Moved copy succeeded but could not remove original: {e}"))?;
            }
            Ok(dst)
        }
    }
}

fn url_encode_trash_path(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let mut out = String::with_capacity(raw.len());
    for b in raw.bytes() {
        let keep = b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.' | b'~');
        if keep {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn format_iso_deletion_date() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as libc::time_t)
        .unwrap_or(0);
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&secs, &mut tm).is_null() {
            return "1970-01-01T00:00:00".into();
        }
        format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
            tm.tm_year + 1900,
            tm.tm_mon + 1,
            tm.tm_mday,
            tm.tm_hour,
            tm.tm_min,
            tm.tm_sec
        )
    }
}

/// Moves `src` to the FreeDesktop Trash (`<trash_root>/{files,info}`) creating a valid `.trashinfo`.
pub fn move_to_trash_in(src: &Path, trash_root: &Path) -> Result<PathBuf, String> {
    if !src.exists() {
        return Err(format!("Cannot trash missing path: {}", src.display()));
    }
    let files_dir = trash_root.join("files");
    let info_dir = trash_root.join("info");
    fs::create_dir_all(&files_dir)
        .map_err(|e| format!("Cannot create trash files dir: {e}"))?;
    fs::create_dir_all(&info_dir)
        .map_err(|e| format!("Cannot create trash info dir: {e}"))?;

    let orig_name = src
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .ok_or_else(|| "Invalid filename".to_string())?;

    let mut trash_name = orig_name.clone();
    let mut counter = 1u32;
    while files_dir.join(&trash_name).exists()
        || info_dir.join(format!("{trash_name}.trashinfo")).exists()
    {
        counter += 1;
        trash_name = format!("{orig_name}.{counter}");
    }

    let abs_orig = fs::canonicalize(src).unwrap_or_else(|_| src.to_path_buf());
    let info_content = format!(
        "[Trash Info]\nPath={}\nDeletionDate={}\n",
        url_encode_trash_path(&abs_orig),
        format_iso_deletion_date()
    );
    let info_path = info_dir.join(format!("{trash_name}.trashinfo"));
    fs::write(&info_path, info_content)
        .map_err(|e| format!("Failed writing .trashinfo: {e}"))?;

    let dest_file = files_dir.join(&trash_name);
    if let Err(err) = fs::rename(src, &dest_file) {
        if let Err(copy_err) = copy_recursive_exact(src, &dest_file) {
            let _ = fs::remove_file(&info_path);
            return Err(format!("Move to Trash failed ({err}; {copy_err})"));
        }
        if src.is_dir() {
            let _ = fs::remove_dir_all(src);
        } else {
            let _ = fs::remove_file(src);
        }
    }
    Ok(dest_file)
}

pub fn move_to_trash(src: &Path) -> Result<PathBuf, String> {
    move_to_trash_in(src, &trash_dir())
}

pub fn permanent_delete(path: &Path) -> Result<(), String> {
    let meta = fs::symlink_metadata(path)
        .map_err(|e| format!("Cannot delete {}: {e}", path.display()))?;
    if meta.is_dir() {
        fs::remove_dir_all(path).map_err(|e| format!("Delete folder failed: {e}"))
    } else {
        fs::remove_file(path).map_err(|e| format!("Delete file failed: {e}"))
    }
}

pub fn rename_entry(path: &Path, new_name: &str) -> Result<PathBuf, String> {
    let trimmed = new_name.trim();
    if trimmed.is_empty() || trimmed.contains('/') {
        return Err("Invalid filename".into());
    }
    let parent = path
        .parent()
        .ok_or_else(|| "Cannot rename root directory".to_string())?;
    let target = parent.join(trimmed);
    if target.exists() {
        return Err(format!("'{trimmed}' already exists"));
    }
    fs::rename(path, &target).map_err(|e| format!("Rename failed: {e}"))?;
    Ok(target)
}

pub fn create_folder(dir: &Path, name: &str) -> Result<PathBuf, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.contains('/') {
        return Err("Invalid folder name".into());
    }
    let target = dir.join(trimmed);
    fs::create_dir(&target).map_err(|e| format!("Create folder failed: {e}"))?;
    Ok(target)
}

pub fn create_text_file(dir: &Path, name: &str) -> Result<PathBuf, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed.contains('/') {
        return Err("Invalid filename".into());
    }
    let target = dir.join(trimmed);
    if target.exists() {
        return Err(format!("'{trimmed}' already exists"));
    }
    fs::write(&target, "").map_err(|e| format!("Create file failed: {e}"))?;
    Ok(target)
}

/// Compresses one or more items inside `cwd` into `<archive_name>.tar.gz` or `<archive_name>.zip`.
pub fn compress_selection(
    cwd: &Path,
    paths: &[PathBuf],
    archive_name: &str,
    as_zip: bool,
) -> Result<PathBuf, String> {
    if paths.is_empty() {
        return Err("No items selected to compress".into());
    }
    let clean = archive_name.trim();
    if clean.is_empty() {
        return Err("Archive name cannot be empty".into());
    }
    let ext = if as_zip { ".zip" } else { ".tar.gz" };
    let filename = if clean.to_lowercase().ends_with(ext) {
        clean.to_string()
    } else {
        format!("{clean}{ext}")
    };
    let dest = cwd.join(&filename);
    let names: Vec<String> = paths
        .iter()
        .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .collect();
    if names.is_empty() {
        return Err("No valid items to compress".into());
    }

    let output = if as_zip {
        Command::new("zip")
            .current_dir(cwd)
            .arg("-rq")
            .arg(&dest)
            .args(&names)
            .output()
            .map_err(|e| format!("zip failed: {e}"))?
    } else {
        Command::new("tar")
            .current_dir(cwd)
            .arg("-czf")
            .arg(&dest)
            .args(&names)
            .output()
            .map_err(|e| format!("tar failed: {e}"))?
    };

    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if err.is_empty() {
            "Compression failed".into()
        } else {
            err
        });
    }
    Ok(dest)
}

fn find_sibling_binary(name: &str) -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

pub fn launch_in_ark(path: &Path) -> Result<(), String> {
    let bin = find_sibling_binary("rustma-ark")
        .or_else(|| find_sibling_binary("ark"))
        .ok_or_else(|| "rustma-ark binary not found".to_string())?;
    Command::new(bin)
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Failed launching Ark: {e}"))
}

pub fn open_with_xdg(path: &Path) -> Result<(), String> {
    Command::new("xdg-open")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Failed to open file: {e}"))
}

pub fn open_terminal_here(dir: &Path) -> Result<String, String> {
    let candidates = ["rustma-qmlkonsole", "konsole", "x-terminal-emulator"];
    for name in candidates {
        if let Some(bin) = find_sibling_binary(name) {
            let mut cmd = Command::new(&bin);
            cmd.current_dir(dir);
            if name == "konsole" {
                cmd.arg("--workdir").arg(dir);
            }
            cmd.stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            cmd.spawn()
                .map_err(|e| format!("Failed launching {name}: {e}"))?;
            return Ok(format!("Opened {name} in {}", dir.display()));
        }
    }
    Err("Terminal binary (rustma-qmlkonsole / konsole) not found".into())
}

// =========================================================================
// Pure-Rust SHA-256 + IEEE CRC32 Checksum (zero extra crate dependencies)
// =========================================================================

struct Sha256 {
    state: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_bits: u64,
}

impl Sha256 {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    fn new() -> Self {
        Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            buf: [0u8; 64],
            buf_len: 0,
            total_bits: 0,
        }
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(Self::K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        let vals = [a, b, c, d, e, f, g, h];
        for i in 0..8 {
            self.state[i] = self.state[i].wrapping_add(vals[i]);
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.total_bits = self.total_bits.wrapping_add((data.len() as u64) * 8);
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(data.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&data[..take]);
            self.buf_len += take;
            data = &data[take..];
            if self.buf_len == 64 {
                let blk = self.buf;
                self.compress(&blk);
                self.buf_len = 0;
            }
        }
        while data.len() >= 64 {
            let mut blk = [0u8; 64];
            blk.copy_from_slice(&data[..64]);
            self.compress(&blk);
            data = &data[64..];
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    fn finalize_hex(mut self) -> String {
        let bits = self.total_bits;
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            for b in &mut self.buf[self.buf_len..64] {
                *b = 0;
            }
            let blk = self.buf;
            self.compress(&blk);
            self.buf = [0u8; 64];
            self.buf_len = 0;
        } else {
            for b in &mut self.buf[self.buf_len..56] {
                *b = 0;
            }
        }
        self.buf[56..64].copy_from_slice(&bits.to_be_bytes());
        let blk = self.buf;
        self.compress(&blk);
        let mut out = String::with_capacity(64);
        for word in self.state {
            out.push_str(&format!("{word:08x}"));
        }
        out
    }
}

fn crc32_update(mut crc: u32, data: &[u8]) -> u32 {
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xedb88320;
            } else {
                crc >>= 1;
            }
        }
    }
    crc
}

/// Computes SHA-256, CRC32, and total byte count for a file.
pub fn compute_file_checksums(path: &Path) -> Result<ChecksumResult, String> {
    let mut f = fs::File::open(path).map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
    let mut sha = Sha256::new();
    let mut crc: u32 = 0xffff_ffff;
    let mut total = 0u64;
    let mut buf = [0u8; 32768];
    loop {
        let n = f
            .read(&mut buf)
            .map_err(|e| format!("Read error: {e}"))?;
        if n == 0 {
            break;
        }
        total += n as u64;
        sha.update(&buf[..n]);
        crc = crc32_update(crc, &buf[..n]);
    }
    Ok(ChecksumResult {
        bytes: total,
        crc32_hex: format!("{:08x}", !crc),
        sha256_hex: sha.finalize_hex(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_proc_mounts() {
        let sample = "\
proc /proc proc rw,nosuid,nodev,noexec,relatime 0 0
sysfs /sys sysfs rw,nosuid,nodev,noexec,relatime 0 0
/dev/nvme0n1p2 / ext4 rw,relatime 0 0
/dev/nvme0n1p3 /home btrfs rw,relatime 0 0
tmpfs /run tmpfs rw,nosuid,nodev 0 0
/dev/sdb1 /run/media/evgeniy/USB\\040Drive vfat rw 0 0
";
        let mounts = parse_proc_mounts(sample);
        assert_eq!(mounts.len(), 3);
        assert_eq!(mounts[0].1, PathBuf::from("/"));
        assert_eq!(mounts[1].1, PathBuf::from("/home"));
        assert_eq!(mounts[2].1, PathBuf::from("/run/media/evgeniy/USB Drive"));
    }

    #[test]
    fn test_freedesktop_trash_info() {
        let base = std::env::temp_dir().join(format!("dolphin-trash-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let file = base.join("hello world.txt");
        fs::write(&file, "trash me").unwrap();
        let trash_root = base.join("Trash");

        let trashed = move_to_trash_in(&file, &trash_root).expect("move to trash");
        assert!(!file.exists());
        assert!(trashed.is_file());
        let info = trash_root.join("info").join("hello world.txt.trashinfo");
        assert!(info.is_file());
        let text = fs::read_to_string(&info).unwrap();
        assert!(text.contains("[Trash Info]"));
        assert!(text.contains("hello%20world.txt"));
        assert!(text.contains("DeletionDate="));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_recursive_copy_and_move() {
        let base = std::env::temp_dir().join(format!("dolphin-cp-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let src = base.join("dir_a");
        let dst_a = base.join("dest_copy");
        let dst_b = base.join("dest_move");
        fs::create_dir_all(src.join("nested")).unwrap();
        fs::write(src.join("nested/data.txt"), "abc123").unwrap();

        let copied = copy_path_into(&src, &dst_a).expect("copy recursive");
        assert!(copied.join("nested/data.txt").is_file());
        assert!(src.join("nested/data.txt").is_file());

        let moved = move_path_into(&src, &dst_b).expect("move recursive");
        assert!(moved.join("nested/data.txt").is_file());
        assert!(!src.exists());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_sha256_and_crc32_known_vectors() {
        let base = std::env::temp_dir().join(format!("dolphin-hash-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let f = base.join("abc.txt");
        fs::write(&f, b"abc").unwrap();

        let res = compute_file_checksums(&f).expect("checksum");
        assert_eq!(res.bytes, 3);
        assert_eq!(res.crc32_hex, "352441c2");
        assert_eq!(
            res.sha256_hex,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );

        let _ = fs::remove_dir_all(&base);
    }
}
