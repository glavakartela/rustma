// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

use rustma_extra_common::icons::render_svg_rgba;
use rustma_extra_common::util::{format_bytes, format_system_time, home_dir};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug)]
pub struct PhotoEntry {
    pub path: PathBuf,
    pub name: String,
    pub folder_path: PathBuf,
    pub folder_name: String,
    pub size_bytes: u64,
    pub size_text: String,
    pub modified_secs: u64,
    pub modified_text: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug)]
pub struct FolderAlbum {
    pub path: PathBuf,
    pub name: String,
    pub count: usize,
    pub cover_path: PathBuf,
}

pub fn is_supported_image(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "webp" | "svg"
    )
}

pub fn default_scan_dirs() -> Vec<PathBuf> {
    let home = home_dir();
    vec![home.join("Pictures"), home.join("Downloads"), home.join("DCIM")]
}

fn walk_images(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 4 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str.starts_with('.') {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() {
            walk_images(&path, depth + 1, out);
        } else if meta.is_file() && is_supported_image(&path) {
            out.push(path);
        }
    }
}

pub fn scan_photos(roots: &[PathBuf]) -> Vec<PhotoEntry> {
    let mut paths = Vec::new();
    for root in roots {
        if root.is_dir() {
            walk_images(root, 0, &mut paths);
        }
    }
    // Deduplicate canonicalized/exact paths
    paths.sort();
    paths.dedup();

    let mut entries = Vec::with_capacity(paths.len());
    for path in paths {
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        let modified = meta.modified().unwrap_or(UNIX_EPOCH);
        let modified_secs = modified
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| String::from("image"));
        let folder_path = path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("/"));
        let folder_name = folder_path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| folder_path.to_string_lossy().into_owned());
        let size_bytes = meta.len();

        entries.push(PhotoEntry {
            path,
            name,
            folder_path,
            folder_name,
            size_bytes,
            size_text: format_bytes(size_bytes),
            modified_secs,
            modified_text: format_system_time(modified),
            width: 0,
            height: 0,
        });
    }

    // Sort newest mtime first, tie-break by name
    entries.sort_by(|a, b| {
        b.modified_secs
            .cmp(&a.modified_secs)
            .then_with(|| a.name.cmp(&b.name))
    });
    entries
}

pub fn build_folder_albums(photos: &[PhotoEntry]) -> Vec<FolderAlbum> {
    let mut grouped: BTreeMap<PathBuf, Vec<&PhotoEntry>> = BTreeMap::new();
    for p in photos {
        grouped.entry(p.folder_path.clone()).or_default().push(p);
    }
    let mut albums: Vec<FolderAlbum> = grouped
        .into_iter()
        .map(|(path, items)| {
            let name = items[0].folder_name.clone();
            let cover_path = items[0].path.clone();
            FolderAlbum {
                path,
                name,
                count: items.len(),
                cover_path,
            }
        })
        .collect();
    albums.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    albums
}

fn is_svg(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("svg"))
        .unwrap_or(false)
}

/// Renders a center-cropped square thumbnail (`thumb_px × thumb_px`) as raw RGBA8 pixels.
pub fn generate_thumbnail_rgba(path: &Path, thumb_px: u32) -> Option<(u32, u32, Vec<u8>)> {
    if is_svg(path) {
        let data = fs::read(path).ok()?;
        return render_svg_rgba(&data, thumb_px);
    }
    let img = image::open(path).ok()?;
    let thumb = img.resize_to_fill(thumb_px, thumb_px, image::imageops::FilterType::Triangle);
    let rgba = thumb.to_rgba8();
    Some((rgba.width(), rgba.height(), rgba.into_raw()))
}

/// Loads full-resolution image (capped reasonably to 1600px for smooth software/mobile viewing)
/// with `rotation_steps` (0..3 -> 0°, 90°, 180°, 270° clockwise) and returns `(Image, orig_w, orig_h)`.
pub fn load_viewer_image(path: &Path, rotation_steps: u8) -> Option<(Image, u32, u32)> {
    let rot = rotation_steps % 4;
    if is_svg(path) {
        let data = fs::read(path).ok()?;
        let (w, h, rgba) = render_svg_rgba(&data, 720)?;
        let img_buf = image::RgbaImage::from_raw(w, h, rgba)?;
        let dyn_img = image::DynamicImage::ImageRgba8(img_buf);
        let rotated = apply_rotation(dyn_img, rot);
        let out = rotated.to_rgba8();
        let spb = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
            out.as_raw(),
            out.width(),
            out.height(),
        );
        return Some((Image::from_rgba8(spb), w, h));
    }

    let img = image::open(path).ok()?;
    let orig_w = img.width();
    let orig_h = img.height();
    let scaled = if orig_w.max(orig_h) > 1440 {
        img.resize(1440, 1440, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let rotated = apply_rotation(scaled, rot);
    let rgba = rotated.to_rgba8();
    let spb = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
        rgba.as_raw(),
        rgba.width(),
        rgba.height(),
    );
    Some((Image::from_rgba8(spb), orig_w, orig_h))
}

fn apply_rotation(img: image::DynamicImage, rot: u8) -> image::DynamicImage {
    match rot % 4 {
        1 => img.rotate90(),
        2 => img.rotate180(),
        3 => img.rotate270(),
        _ => img,
    }
}

pub fn probe_dimensions(path: &Path) -> (u32, u32) {
    if is_svg(path) {
        if let Ok(data) = fs::read(path) {
            if let Some((w, h, _)) = render_svg_rgba(&data, 256) {
                return (w, h);
            }
        }
        return (0, 0);
    }
    image::image_dimensions(path).unwrap_or((0, 0))
}

#[allow(dead_code)]
pub fn _touch_time_helper(_t: SystemTime) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_supported_image_extensions() {
        assert!(is_supported_image(Path::new("/a/b/photo.jpg")));
        assert!(is_supported_image(Path::new("/a/b/photo.JPEG")));
        assert!(is_supported_image(Path::new("/a/b/pic.png")));
        assert!(is_supported_image(Path::new("/a/b/pic.webp")));
        assert!(is_supported_image(Path::new("/a/b/vector.svg")));
        assert!(!is_supported_image(Path::new("/a/b/notes.md")));
        assert!(!is_supported_image(Path::new("/a/b/video.mp4")));
    }
}
