// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Thin wrapper over [`rustma_kit::icons`] with bundled offline Breeze SVGs for utils apps.

use slint::Image;

pub use rustma_kit::icons::{
    find_breeze_icon, find_breeze_icon_for_size, load_app_icon, load_color_icon, load_icon,
    load_icon_colored, load_icon_tinted, load_svg_bytes, load_svg_file, load_svg_path,
    render_svg_rgba,
};

/// Rasterize SVG bytes into a crisp `slint::Image`, optionally recoloring Breeze monochrome
/// tokens to `monochrome_tint` (e.g. `Some("#ffffff")`).
pub fn render_svg_bytes(bytes: &[u8], px: u32, monochrome_tint: Option<&str>) -> Option<Image> {
    rustma_kit::icons::render_svg_bytes_tinted(bytes, px, monochrome_tint)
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

/// Loads a Breeze symbolic icon as pure white so Slint `Image { colorize: ... }` tints it cleanly.
/// Prefers bundled offline SVGs and falls back to [`rustma_kit::icons::load_icon`].
pub fn breeze_icon(name: &str, px: u32) -> Image {
    if let Some(bytes) = bundled_breeze_svg(name) {
        if let Some(img) = render_svg_bytes(bytes, px, Some("#ffffff")) {
            return img;
        }
    }
    rustma_kit::icons::load_icon(name, px)
}
