// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Asynchronous image thumbnail decoder for `rustma-dolphin` using the `image` crate.

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use std::path::{Path, PathBuf};

/// Decodes an image file on a worker thread and scales it to fit `max_px x max_px` RGBA8.
pub fn decode_thumbnail_rgba(path: &Path, max_px: u32) -> Option<(u32, u32, Vec<u8>)> {
    let img = image::open(path).ok()?;
    let thumb = img.thumbnail(max_px, max_px).to_rgba8();
    let (w, h) = thumb.dimensions();
    Some((w, h, thumb.into_raw()))
}

pub fn rgba_to_slint_image(w: u32, h: u32, rgba: Vec<u8>) -> Image {
    let buf = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&rgba, w, h);
    Image::from_rgba8(buf)
}

/// Spawns a background thread to decode thumbnails for a list of `(pane_idx, path)` jobs
/// and delivers each decoded `(pane_idx, path, w, h, rgba)` back via `on_ready`.
pub fn spawn_thumb_batch<F>(paths: Vec<(usize, PathBuf)>, max_px: u32, on_ready: F)
where
    F: Fn(usize, PathBuf, u32, u32, Vec<u8>) + Send + 'static,
{
    if paths.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        for (pane_idx, path) in paths {
            if let Some((w, h, rgba)) = decode_thumbnail_rgba(&path, max_px) {
                on_ready(pane_idx, path, w, h, rgba);
            }
        }
    });
}
