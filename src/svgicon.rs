// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! High-quality SVG & PNG icon rasteriser and downscaler.
//!
//! Slint's FemtoVG and software renderers do not generate mipmaps, so handing
//! them a 192px/512px texture for a 48px (or 18px) icon causes severe aliasing.
//! Here:
//!   * SVGs are rendered at 2x supersampling with `resvg` and area-averaged
//!     (premultiplied RGBA) down to exact `px` so thin lines stay crisp and
//!     smooth without muddy blur.
//!   * Oversized PNGs (longest side > `px`) are decoded and area-averaged down
//!     to `px` using premultiplied alpha so transparent edges never halo.
//!   * Results are cached on disk under `$XDG_CACHE_HOME/plasma-mobile-rust/icons`.

use std::collections::hash_map::DefaultHasher;
use std::env;
use std::fs;
use std::hash::{Hash, Hasher};
use std::io::BufWriter;
use std::path::{Path, PathBuf};

const CACHE_VERSION: &str = "v4-crisp";

fn cache_dir() -> Option<PathBuf> {
    let base = env::var_os("XDG_CACHE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))?;
    let dir = base.join("plasma-mobile-rust").join("icons");
    fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

fn cache_path(path: &Path, px: u32, soft: f32) -> Option<PathBuf> {
    let modified = fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let mut hasher = DefaultHasher::new();
    CACHE_VERSION.hash(&mut hasher);
    path.hash(&mut hasher);
    modified.hash(&mut hasher);
    px.hash(&mut hasher);
    ((soft * 100.0).round() as u32).hash(&mut hasher);
    let name = path.file_stem()?.to_string_lossy().into_owned();
    Some(cache_dir()?.join(format!("{name}-{:016x}.png", hasher.finish())))
}

/// Area-averaging downscaler on premultiplied RGBA8 pixels (exact fractional
/// pixel coverage, producing mipmap-quality anti-aliasing for any shrink ratio).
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

fn straight_to_premul(rgba: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; rgba.len()];
    for i in (0..rgba.len()).step_by(4) {
        let a = rgba[i + 3];
        out[i + 3] = a;
        if a == 255 {
            out[i] = rgba[i];
            out[i + 1] = rgba[i + 1];
            out[i + 2] = rgba[i + 2];
        } else if a > 0 {
            let af = a as f32 / 255.0;
            out[i] = (rgba[i] as f32 * af).round().clamp(0.0, 255.0) as u8;
            out[i + 1] = (rgba[i + 1] as f32 * af).round().clamp(0.0, 255.0) as u8;
            out[i + 2] = (rgba[i + 2] as f32 * af).round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

fn save_rgba_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Option<()> {
    let file = fs::File::create(path).ok()?;
    let mut encoder = png::Encoder::new(BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().ok()?;
    writer.write_image_data(rgba).ok()?;
    Some(())
}

/// Decodes a PNG file into straight RGBA8 pixels.
fn decode_png_rgba(path: &Path) -> Option<(u32, u32, Vec<u8>)> {
    let file = fs::File::open(path).ok()?;
    let mut decoder = png::Decoder::new(std::io::BufReader::new(file));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let bytes = &buf[..info.buffer_size()];
    let (w, h) = (info.width, info.height);
    let rgba = match info.color_type {
        png::ColorType::Rgba => bytes.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((w * h * 4) as usize);
            for c in bytes.chunks_exact(3) {
                out.extend_from_slice(&[c[0], c[1], c[2], 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity((w * h * 4) as usize);
            for c in bytes.chunks_exact(2) {
                out.extend_from_slice(&[c[0], c[0], c[0], c[1]]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity((w * h * 4) as usize);
            for &g in bytes {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        png::ColorType::Indexed => return None,
    };
    Some((w, h, rgba))
}

/// Returns a crisp PNG for `path` sized to `px` (longest edge).
/// SVGs are rasterised with 2x supersampling and downscaled cleanly; oversized
/// PNGs (> `px`) are area-averaged down to `px` so unmipmapped renderers do not
/// alias them.
pub fn png_for(path: &Path, px: u32) -> Option<PathBuf> {
    let px = px.max(12);
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();

    let is_svg = ext == "svg" || ext == "svgz";
    let is_png = ext == "png";
    if !is_svg && !is_png {
        return Some(path.to_path_buf());
    }

    let soft = if is_svg && px <= 96 {
        plasma_mobile::appconfig::softness()
    } else {
        0.0
    };
    let out = cache_path(path, px, soft)?;
    if out.is_file() {
        return Some(out);
    }

    if is_png {
        let Some((w, h, rgba)) = decode_png_rgba(path) else {
            return Some(path.to_path_buf());
        };
        let longest = w.max(h);
        if longest <= px || longest == 0 {
            return Some(path.to_path_buf());
        }
        let scale = px as f32 / longest as f32;
        let dw = (w as f32 * scale).round().max(1.0) as u32;
        let dh = (h as f32 * scale).round().max(1.0) as u32;
        let premul = straight_to_premul(&rgba);
        let shrunk = downscale_premul(&premul, w, h, dw, dh);
        let straight = premul_to_straight(&shrunk);
        save_rgba_png(&out, dw, dh, &straight)?;
        return Some(out);
    }

    // SVG: render 1:1 when the intrinsic size already matches `px` (Breeze 16/22/32px
    // monochrome icons are hand-aligned to integer pixel coordinates; 2x supersampling
    // softens and dims 1px strokes). Otherwise supersample 2x in resvg and area-average
    // down to exact target size.
    let data = fs::read(path).ok()?;
    let tree = resvg::usvg::Tree::from_data(&data, &resvg::usvg::Options::default()).ok()?;
    let size = tree.size();
    let longest = size.width().max(size.height());
    if longest <= 0.0 {
        return None;
    }
    let dst_scale = px as f32 / longest;
    let dw = (size.width() * dst_scale).round().max(1.0) as u32;
    let dh = (size.height() * dst_scale).round().max(1.0) as u32;

    let native_match = (longest - px as f32).abs() <= 1.0;
    let ss: u32 = if native_match || dw.max(dh) > 512 { 1 } else { 2 };
    let sw = dw * ss;
    let sh = dh * ss;
    let render_scale = dst_scale * ss as f32;

    let mut pixmap = resvg::tiny_skia::Pixmap::new(sw, sh)?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(render_scale, render_scale),
        &mut pixmap.as_mut(),
    );

    let mut premul = if ss > 1 {
        downscale_premul(pixmap.data(), sw, sh, dw, dh)
    } else {
        pixmap.data().to_vec()
    };

    if soft > 0.0 {
        soften(&mut premul, dw as usize, dh as usize, soft);
    }
    let straight = premul_to_straight(&premul);
    save_rgba_png(&out, dw, dh, &straight)?;
    Some(out)
}

/// Separable [w, 1-2w, w] blur on premultiplied RGBA8 pixels; `softness` 1.0 gives w = 0.25.
fn soften(data: &mut [u8], width: usize, height: usize, softness: f32) {
    let w = (softness.clamp(0.0, 1.0) * 0.25).min(0.25);
    let mut tmp = vec![0f32; data.len()];
    for y in 0..height {
        for x in 0..width {
            for c in 0..4 {
                let at = |xx: usize| data[(y * width + xx) * 4 + c] as f32;
                let left = at(x.saturating_sub(1));
                let right = at((x + 1).min(width - 1));
                tmp[(y * width + x) * 4 + c] = w * left + (1.0 - 2.0 * w) * at(x) + w * right;
            }
        }
    }
    for y in 0..height {
        for x in 0..width {
            for c in 0..4 {
                let at = |yy: usize| tmp[(yy * width + x) * 4 + c];
                let up = at(y.saturating_sub(1));
                let down = at((y + 1).min(height - 1));
                let v = w * up + (1.0 - 2.0 * w) * at(y) + w * down;
                data[(y * width + x) * 4 + c] = v.round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}
