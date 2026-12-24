// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Crisp 1:1 pixel-hinted Breeze Dark/Light SVG icon resolver & rasterizer for Slint.
//!
//! Breeze monochrome 16/22/24/32px icons are hand-aligned to integer pixel grids:
//! when the SVG's intrinsic size matches the target size within 1px, we render at 1:1
//! so 1px strokes remain razor-sharp. Otherwise we supersample 2x and area-average down.

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

const ICON_THEMES: &[&str] = &["breeze-dark", "breeze"];
const ICON_CATEGORIES: &[&str] = &[
    "actions",
    "places",
    "mimetypes",
    "status",
    "devices",
    "apps",
    "categories",
];

fn size_order_for(px: u32) -> &'static [&'static str] {
    if px <= 18 {
        &["16", "22", "24", "32", "48", "symbolic"]
    } else if px <= 23 {
        &["22", "24", "16", "32", "48", "symbolic"]
    } else if px <= 28 {
        &["24", "22", "32", "48", "16", "symbolic"]
    } else if px <= 38 {
        &["32", "48", "24", "22", "64", "16", "symbolic"]
    } else {
        &["48", "64", "32", "24", "22", "16", "symbolic"]
    }
}

fn size_bucket(px: u32) -> u8 {
    if px <= 18 {
        0
    } else if px <= 23 {
        1
    } else if px <= 28 {
        2
    } else if px <= 38 {
        3
    } else {
        4
    }
}

type PathCacheMap = HashMap<(String, u8), Option<PathBuf>>;
type PixelCacheMap = HashMap<(String, u32, Option<String>), (u32, u32, Vec<u8>)>;

fn path_cache() -> &'static Mutex<PathCacheMap> {
    static CACHE: OnceLock<Mutex<PathCacheMap>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn pixel_cache() -> &'static Mutex<PixelCacheMap> {
    static CACHE: OnceLock<Mutex<PixelCacheMap>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Resolves a Breeze Dark/Light SVG icon path using the standard 24px size preference.
pub fn find_breeze_icon(name: &str) -> Option<PathBuf> {
    find_breeze_icon_for_size(name, 24)
}

/// Resolves the best-matching Breeze Dark/Light SVG icon path for target pixel size `px`.
pub fn find_breeze_icon_for_size(name: &str, px: u32) -> Option<PathBuf> {
    let bucket = size_bucket(px);
    if let Ok(guard) = path_cache().lock() {
        if let Some(found) = guard.get(&(name.to_owned(), bucket)) {
            return found.clone();
        }
    }

    let sizes = size_order_for(px);
    let mut result = None;
    'outer: for theme in ICON_THEMES {
        let base = Path::new("/usr/share/icons").join(theme);
        if !base.is_dir() {
            continue;
        }
        for size in sizes {
            for cat in ICON_CATEGORIES {
                let candidate = base.join(cat).join(size).join(format!("{name}.svg"));
                if candidate.is_file() {
                    result = Some(candidate);
                    break 'outer;
                }
            }
        }
    }

    if let Ok(mut guard) = path_cache().lock() {
        guard.insert((name.to_owned(), bucket), result.clone());
    }
    result
}

/// Replaces Breeze Dark/Light monochrome text color tokens (`#fcfcfc`, `#eff0f1`, `#f2f2f2`,
/// `#232629`, `currentColor`) with `hex_color` in an SVG document.
pub fn tint_breeze_svg(data: &[u8], hex_color: &str) -> Vec<u8> {
    String::from_utf8_lossy(data)
        .replace("#fcfcfc", hex_color)
        .replace("#eff0f1", hex_color)
        .replace("#f2f2f2", hex_color)
        .replace("#232629", hex_color)
        .replace("currentColor", hex_color)
        .into_bytes()
}

fn downscale_premul(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    if sw == dw && sh == dh {
        return src.to_vec();
    }
    let mut dst = vec![0u8; (dw * dh * 4) as usize];
    let sx_ratio = sw as f32 / dw as f32;
    let sy_ratio = sh as f32 / dh as f32;

    for dy in 0..dh {
        let fy0 = dy as f32 * sy_ratio;
        let fy1 = (dy + 1) as f32 * sy_ratio;
        let iy0 = (fy0.floor() as u32).min(sh.saturating_sub(1));
        let iy1 = (fy1.ceil() as u32).min(sh).max(iy0 + 1);

        for dx in 0..dw {
            let fx0 = dx as f32 * sx_ratio;
            let fx1 = (dx + 1) as f32 * sx_ratio;
            let ix0 = (fx0.floor() as u32).min(sw.saturating_sub(1));
            let ix1 = (fx1.ceil() as u32).min(sw).max(ix0 + 1);

            let mut acc = [0.0f32; 4];
            let mut weight_sum = 0.0f32;
            for sy in iy0..iy1 {
                let wy = (fy1.min((sy + 1) as f32) - fy0.max(sy as f32)).max(0.0);
                for sx in ix0..ix1 {
                    let wx = (fx1.min((sx + 1) as f32) - fx0.max(sx as f32)).max(0.0);
                    let w = wx * wy;
                    let i = ((sy * sw + sx) * 4) as usize;
                    acc[0] += src[i] as f32 * w;
                    acc[1] += src[i + 1] as f32 * w;
                    acc[2] += src[i + 2] as f32 * w;
                    acc[3] += src[i + 3] as f32 * w;
                    weight_sum += w;
                }
            }
            let o = ((dy * dw + dx) * 4) as usize;
            if weight_sum > 0.0 {
                let inv = 1.0 / weight_sum;
                for c in 0..4 {
                    dst[o + c] = (acc[c] * inv).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
    dst
}

fn premul_to_straight(premul: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; premul.len()];
    for i in (0..premul.len()).step_by(4) {
        let a = premul[i + 3];
        out[i + 3] = a;
        if a == 255 {
            out[i] = premul[i];
            out[i + 1] = premul[i + 1];
            out[i + 2] = premul[i + 2];
        } else if a > 0 {
            let af = 255.0 / a as f32;
            out[i] = (premul[i] as f32 * af).round().clamp(0.0, 255.0) as u8;
            out[i + 1] = (premul[i + 1] as f32 * af).round().clamp(0.0, 255.0) as u8;
            out[i + 2] = (premul[i + 2] as f32 * af).round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

/// Rasterizes raw SVG bytes into straight RGBA8 pixels `(width, height, rgba)`.
///
/// Uses crisp 1:1 pixel-hinted rendering when the SVG's intrinsic dimension matches `px`
/// within 1px, and 2x supersampling + area-average downscale otherwise.
pub fn render_svg_rgba(data: &[u8], px: u32) -> Option<(u32, u32, Vec<u8>)> {
    let px = px.max(12);
    let tree = resvg::usvg::Tree::from_data(data, &resvg::usvg::Options::default()).ok()?;
    let size = tree.size();
    let longest = size.width().max(size.height());
    if longest <= 0.0 {
        return None;
    }
    let dst_scale = px as f32 / longest;
    let dw = (size.width() * dst_scale).round().max(1.0) as u32;
    let dh = (size.height() * dst_scale).round().max(1.0) as u32;

    // Native pixel-hinted 1:1 rasterization when intrinsic SVG matches target px.
    let native_match = (longest - px as f32).abs() <= 1.0;
    let ss: u32 = if native_match || dw.max(dh) > 256 { 1 } else { 2 };
    let sw = dw * ss;
    let sh = dh * ss;
    let render_scale = dst_scale * ss as f32;

    let mut pixmap = resvg::tiny_skia::Pixmap::new(sw, sh)?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(render_scale, render_scale),
        &mut pixmap.as_mut(),
    );

    let premul = if ss > 1 {
        downscale_premul(pixmap.data(), sw, sh, dw, dh)
    } else {
        pixmap.data().to_vec()
    };
    let straight = premul_to_straight(&premul);
    Some((dw, dh, straight))
}

/// Rasterizes raw SVG bytes to a `slint::Image`.
pub fn render_svg_bytes(data: &[u8], px: u32) -> Option<Image> {
    let (w, h, rgba) = render_svg_rgba(data, px)?;
    let buf = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&rgba, w, h);
    Some(Image::from_rgba8(buf))
}

/// Rasterizes raw SVG bytes to a `slint::Image`, optionally recoloring Breeze monochrome
/// tokens to `monochrome_tint` (e.g. `Some("#ffffff")`).
pub fn render_svg_bytes_tinted(
    data: &[u8],
    px: u32,
    monochrome_tint: Option<&str>,
) -> Option<Image> {
    if let Some(hex) = monochrome_tint {
        let patched = tint_breeze_svg(data, hex);
        render_svg_bytes(&patched, px)
    } else {
        render_svg_bytes(data, px)
    }
}

/// Alias for [`render_svg_bytes`].
pub fn load_svg_bytes(data: &[u8], px: u32) -> Option<Image> {
    render_svg_bytes(data, px)
}

/// Loads and rasterizes an SVG file from disk into a `slint::Image`.
pub fn load_svg_path(path: &Path, px: u32) -> Option<Image> {
    let data = std::fs::read(path).ok()?;
    render_svg_bytes(&data, px)
}

/// Alias for [`load_svg_path`].
pub fn load_svg_file(path: &Path, px: u32) -> Option<Image> {
    load_svg_path(path, px)
}

fn load_cached(name: &str, px: u32, tint: Option<&str>) -> Image {
    let key = (name.to_owned(), px, tint.map(str::to_owned));
    if let Ok(guard) = pixel_cache().lock() {
        if let Some((w, h, rgba)) = guard.get(&key) {
            let buf = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(rgba, *w, *h);
            return Image::from_rgba8(buf);
        }
    }

    let Some(path) = find_breeze_icon_for_size(name, px) else {
        return Image::default();
    };
    let Ok(raw) = std::fs::read(&path) else {
        return Image::default();
    };
    let rendered = if let Some(hex) = tint {
        let patched = tint_breeze_svg(&raw, hex);
        render_svg_rgba(&patched, px)
    } else {
        render_svg_rgba(&raw, px)
    };

    let Some((w, h, rgba)) = rendered else {
        return Image::default();
    };
    let buf = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&rgba, w, h);
    if let Ok(mut guard) = pixel_cache().lock() {
        guard.insert(key, (w, h, rgba));
    }
    Image::from_rgba8(buf)
}

/// Loads a full-color Breeze icon (e.g. `folder`, `image-x-generic`, `application-pdf`).
pub fn load_color_icon(name: &str, px: u32) -> Image {
    load_cached(name, px, None)
}

/// Loads a full-color Breeze application icon (alias for [`load_color_icon`]).
pub fn load_app_icon(name: &str, px: u32) -> Image {
    load_color_icon(name, px)
}

/// Loads a monochrome Breeze symbolic icon as pure white so Slint `Image { colorize: ... }`
/// tints it cleanly without dark-on-dark loss.
pub fn load_icon(name: &str, px: u32) -> Image {
    load_cached(name, px, Some("#ffffff"))
}

/// Loads a monochrome Breeze icon pre-tinted to a specific hex color (e.g. `"#3daee9"`).
pub fn load_icon_tinted(name: &str, px: u32, hex_color: &str) -> Image {
    load_cached(name, px, Some(hex_color))
}

/// Alias for [`load_icon_tinted`].
pub fn load_icon_colored(name: &str, px: u32, hex_color: &str) -> Image {
    load_icon_tinted(name, px, hex_color)
}

/// Pre-rasterizes an icon directly into the pure-RGBA pixel cache without touching
/// any Slint backend or GPU state. Safe to invoke single-threaded before `fork()`
/// so all child processes inherit pre-decoded icons via kernel Copy-On-Write.
pub fn preload_icon_rgba(name: &str, px: u32, tint: Option<&str>) -> bool {
    let key = (name.to_owned(), px, tint.map(str::to_owned));
    if let Ok(guard) = pixel_cache().lock() {
        if guard.contains_key(&key) {
            return true;
        }
    }
    let Some(path) = find_breeze_icon_for_size(name, px) else {
        return false;
    };
    let Ok(raw) = std::fs::read(&path) else {
        return false;
    };
    let rendered = if let Some(hex) = tint {
        let patched = tint_breeze_svg(&raw, hex);
        render_svg_rgba(&patched, px)
    } else {
        render_svg_rgba(&raw, px)
    };
    let Some((w, h, rgba)) = rendered else {
        return false;
    };
    if let Ok(mut guard) = pixel_cache().lock() {
        guard.insert(key, (w, h, rgba));
    }
    true
}

/// Preloads the most frequently used Breeze UI icons (paths + pre-rasterized RGBA
/// buffers) into shared process memory before `fork()`.
pub fn preload_common_icons() -> usize {
    const MONO_ICONS: &[(&str, &[u32])] = &[
        ("go-previous", &[18, 20, 22]),
        ("go-next", &[18, 20]),
        ("go-up", &[18, 20]),
        ("go-home", &[20, 22]),
        ("window-close", &[16, 18, 20]),
        ("application-menu", &[20, 22]),
        ("edit-find", &[16, 18, 20]),
        ("edit-delete", &[18, 20]),
        ("edit-copy", &[18, 20]),
        ("edit-undo", &[20]),
        ("edit-redo", &[20]),
        ("list-add", &[16, 20]),
        ("list-remove", &[16, 20]),
        ("view-refresh", &[18, 20]),
        ("document-open", &[20]),
        ("document-save", &[20]),
        ("document-new", &[20]),
        ("configure", &[20, 22]),
        ("dialog-warning", &[18]),
        ("dialog-information", &[18]),
        ("checkmark", &[16]),
        ("folder-new", &[20]),
        ("call-start", &[22]),
        ("call-stop", &[22]),
        ("mail-send", &[20]),
        ("media-playback-start", &[20]),
        ("media-playback-pause", &[20]),
        ("audio-volume-high", &[20]),
        ("network-wireless", &[20]),
        ("battery", &[20]),
    ];
    const COLOR_ICONS: &[(&str, u32)] = &[
        ("folder", 32),
        ("text-x-generic", 32),
        ("image-x-generic", 32),
        ("application-x-archive", 32),
        ("utilities-terminal", 24),
        ("preferences-system", 24),
    ];

    let mut count = 0usize;
    for (name, sizes) in MONO_ICONS {
        for &px in *sizes {
            if preload_icon_rgba(name, px, Some("#ffffff")) {
                count += 1;
            }
        }
    }
    for (name, px) in COLOR_ICONS {
        if preload_icon_rgba(name, *px, None) {
            count += 1;
        }
    }
    count
}
