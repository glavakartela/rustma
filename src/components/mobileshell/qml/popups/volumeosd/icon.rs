// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

/// Selects the volume icon name for the given volume and mute state.
pub fn name(volume: f64, muted: bool, prefix: Option<&str>) -> String {
    let prefix = prefix
        .filter(|value| !value.is_empty())
        .unwrap_or("audio-volume");
    let percent = volume / 100.0;

    let suffix = if percent <= 0.0 || muted {
        "-muted"
    } else if percent <= 0.25 {
        "-low"
    } else if percent <= 0.75 {
        "-medium"
    } else {
        "-high"
    };

    format!("{prefix}{suffix}")
}
