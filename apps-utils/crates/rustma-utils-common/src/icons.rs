// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use std::fs;
use std::path::Path;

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

/// Rasterize SVG bytes at 2x supersampling into a crisp `slint::Image`.
/// If `monochrome_tint` is `Some("#ffffff")`, replaces Breeze CSS color tokens so symbolic icons
/// render crisply and can be recolored with Slint's `colorize`.
pub fn render_svg_bytes(bytes: &[u8], px: u32, monochrome_tint: Option<&str>) -> Option<Image> {
    let px = px.max(12);
    let owned;
    let data: &[u8] = if let Some(tint) = monochrome_tint {
        let s = String::from_utf8_lossy(bytes)
            .replace("color: #fcfcfc", &format!("color: {tint}"))
            .replace("color:#fcfcfc", &format!("color:{tint}"))
            .replace("color: #eff0f1", &format!("color: {tint}"))
            .replace("color:#eff0f1", &format!("color:{tint}"))
            .replace("color: #232629", &format!("color: {tint}"))
            .replace("color:#232629", &format!("color:{tint}"))
            .replace("fill:currentColor", &format!("fill:{tint}"))
            .replace("fill: currentColor", &format!("fill: {tint}"))
            .replace("stroke:currentColor", &format!("stroke:{tint}"))
            .replace("stroke: currentColor", &format!("stroke: {tint}"));
        owned = s.into_bytes();
        &owned
    } else {
        bytes
    };

    let tree = resvg::usvg::Tree::from_data(data, &resvg::usvg::Options::default()).ok()?;
    let size = tree.size();
    let longest = size.width().max(size.height());
    if longest <= 0.0 {
        return None;
    }

    let dst_scale = px as f32 / longest;
    let dw = (size.width() * dst_scale).round().max(1.0) as u32;
    let dh = (size.height() * dst_scale).round().max(1.0) as u32;

    let ss: u32 = if dw.max(dh) <= 256 { 2 } else { 1 };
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
    let buffer = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&straight, dw, dh);
    Some(Image::from_rgba8(buffer))
}

fn bundled_breeze_svg(name: &str) -> Option<&'static [u8]> {
    match name {
        "application-menu" => Some(include_bytes!("../assets/icons/application-menu.svg")),
        "chronometer" => Some(include_bytes!("../assets/icons/chronometer.svg")),
        "chronometer-lap" => Some(include_bytes!("../assets/icons/chronometer-lap.svg")),
        "chronometer-pause" => Some(include_bytes!("../assets/icons/chronometer-pause.svg")),
        "chronometer-reset" => Some(include_bytes!("../assets/icons/chronometer-reset.svg")),
        "chronometer-start" => Some(include_bytes!("../assets/icons/chronometer-start.svg")),
        "clock" => Some(include_bytes!("../assets/icons/clock.svg")),
        "dialog-scripts" => Some(include_bytes!("../assets/icons/dialog-scripts.svg")),
        "edit-copy" => Some(include_bytes!("../assets/icons/edit-copy.svg")),
        "edit-delete" => Some(include_bytes!("../assets/icons/edit-delete.svg")),
        "edit-entry" => Some(include_bytes!("../assets/icons/edit-entry.svg")),
        "edit-paste" => Some(include_bytes!("../assets/icons/edit-paste.svg")),
        "find-location" => Some(include_bytes!("../assets/icons/find-location.svg")),
        "globe" => Some(include_bytes!("../assets/icons/globe.svg")),
        "go-down" => Some(include_bytes!("../assets/icons/go-down.svg")),
        "go-previous" => Some(include_bytes!("../assets/icons/go-previous.svg")),
        "input-keyboard-virtual-hide" => {
            Some(include_bytes!("../assets/icons/input-keyboard-virtual-hide.svg"))
        }
        "input-keyboard-virtual-show" => {
            Some(include_bytes!("../assets/icons/input-keyboard-virtual-show.svg"))
        }
        "list-add" => Some(include_bytes!("../assets/icons/list-add.svg")),
        "media-playback-pause" => Some(include_bytes!("../assets/icons/media-playback-pause.svg")),
        "media-playback-start" => Some(include_bytes!("../assets/icons/media-playback-start.svg")),
        "notifications" => Some(include_bytes!("../assets/icons/notifications.svg")),
        "overflow-menu" => Some(include_bytes!("../assets/icons/overflow-menu.svg")),
        "player-time" => Some(include_bytes!("../assets/icons/player-time.svg")),
        "settings-configure" => Some(include_bytes!("../assets/icons/settings-configure.svg")),
        "tab-close" => Some(include_bytes!("../assets/icons/tab-close.svg")),
        "tab-new" => Some(include_bytes!("../assets/icons/tab-new.svg")),
        "view-refresh" => Some(include_bytes!("../assets/icons/view-refresh.svg")),
        "window-close" => Some(include_bytes!("../assets/icons/window-close.svg")),
        _ => None,
    }
}

/// Loads a Breeze Dark symbolic icon as pure white so Slint `Image { colorize: ... }` tints it cleanly.
pub fn breeze_icon(name: &str, px: u32) -> Image {
    if let Some(bytes) = bundled_breeze_svg(name) {
        if let Some(img) = render_svg_bytes(bytes, px, Some("#ffffff")) {
            return img;
        }
    }
    for dir in [
        "/usr/share/icons/breeze-dark/actions/22",
        "/usr/share/icons/breeze-dark/status/22",
        "/usr/share/icons/breeze-dark/actions/24",
    ] {
        let p = Path::new(dir).join(format!("{name}.svg"));
        if let Ok(bytes) = fs::read(&p) {
            if let Some(img) = render_svg_bytes(&bytes, px, Some("#ffffff")) {
                return img;
            }
        }
    }
    Image::default()
}
