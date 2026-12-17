// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

use rustma_utils_common::storage;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub fn to_slint(self) -> slint::Color {
        slint::Color::from_rgb_u8(self.0, self.1, self.2)
    }
}

#[derive(Clone, Debug)]
pub struct TerminalColorScheme {
    pub name: &'static str,
    pub bg: Rgb,
    pub fg: Rgb,
    pub cursor_bg: Rgb,
    pub cursor_fg: Rgb,
    pub normal: [Rgb; 8],
    pub bright: [Rgb; 8],
}

pub fn all_schemes() -> Vec<TerminalColorScheme> {
    vec![
        // Exact KDE Konsole Breeze.colorscheme!
        TerminalColorScheme {
            name: "Breeze",
            bg: Rgb(35, 38, 39),
            fg: Rgb(252, 252, 252),
            cursor_bg: Rgb(252, 252, 252),
            cursor_fg: Rgb(35, 38, 39),
            normal: [
                Rgb(35, 38, 39),
                Rgb(237, 21, 21),
                Rgb(17, 209, 22),
                Rgb(246, 116, 0),
                Rgb(29, 153, 243),
                Rgb(155, 89, 182),
                Rgb(26, 188, 156),
                Rgb(252, 252, 252),
            ],
            bright: [
                Rgb(127, 140, 141),
                Rgb(192, 57, 43),
                Rgb(28, 220, 154),
                Rgb(253, 188, 75),
                Rgb(61, 174, 233),
                Rgb(142, 68, 173),
                Rgb(22, 160, 133),
                Rgb(255, 255, 255),
            ],
        },
        TerminalColorScheme {
            name: "Solarized",
            bg: Rgb(0, 43, 54),
            fg: Rgb(131, 148, 150),
            cursor_bg: Rgb(147, 161, 161),
            cursor_fg: Rgb(0, 43, 54),
            normal: [
                Rgb(7, 54, 66),
                Rgb(220, 50, 47),
                Rgb(133, 153, 0),
                Rgb(181, 137, 0),
                Rgb(38, 139, 210),
                Rgb(211, 54, 130),
                Rgb(42, 161, 152),
                Rgb(238, 232, 213),
            ],
            bright: [
                Rgb(88, 110, 117),
                Rgb(203, 75, 22),
                Rgb(133, 153, 0),
                Rgb(181, 137, 0),
                Rgb(131, 148, 150),
                Rgb(108, 113, 196),
                Rgb(147, 161, 161),
                Rgb(253, 246, 227),
            ],
        },
        TerminalColorScheme {
            name: "Campbell",
            bg: Rgb(12, 12, 12),
            fg: Rgb(204, 204, 204),
            cursor_bg: Rgb(255, 255, 255),
            cursor_fg: Rgb(12, 12, 12),
            normal: [
                Rgb(12, 12, 12),
                Rgb(197, 15, 31),
                Rgb(19, 161, 14),
                Rgb(193, 156, 0),
                Rgb(0, 55, 218),
                Rgb(136, 23, 152),
                Rgb(58, 150, 221),
                Rgb(204, 204, 204),
            ],
            bright: [
                Rgb(118, 118, 118),
                Rgb(231, 72, 86),
                Rgb(22, 198, 12),
                Rgb(249, 241, 165),
                Rgb(59, 120, 255),
                Rgb(180, 0, 158),
                Rgb(97, 214, 214),
                Rgb(242, 242, 242),
            ],
        },
        TerminalColorScheme {
            name: "DarkPastels",
            bg: Rgb(44, 44, 44),
            fg: Rgb(220, 220, 204),
            cursor_bg: Rgb(220, 220, 204),
            cursor_fg: Rgb(44, 44, 44),
            normal: [
                Rgb(63, 63, 63),
                Rgb(112, 80, 80),
                Rgb(96, 180, 138),
                Rgb(223, 175, 143),
                Rgb(154, 184, 215),
                Rgb(220, 140, 195),
                Rgb(140, 208, 211),
                Rgb(220, 220, 204),
            ],
            bright: [
                Rgb(112, 144, 128),
                Rgb(220, 163, 163),
                Rgb(114, 213, 163),
                Rgb(240, 223, 175),
                Rgb(148, 191, 243),
                Rgb(236, 147, 211),
                Rgb(147, 224, 227),
                Rgb(255, 255, 255),
            ],
        },
        TerminalColorScheme {
            name: "GreenOnBlack",
            bg: Rgb(0, 0, 0),
            fg: Rgb(24, 178, 24),
            cursor_bg: Rgb(24, 255, 24),
            cursor_fg: Rgb(0, 0, 0),
            normal: [
                Rgb(0, 0, 0),
                Rgb(178, 24, 24),
                Rgb(24, 178, 24),
                Rgb(178, 104, 24),
                Rgb(24, 24, 178),
                Rgb(178, 24, 178),
                Rgb(24, 178, 178),
                Rgb(178, 178, 178),
            ],
            bright: [
                Rgb(104, 104, 104),
                Rgb(255, 84, 84),
                Rgb(84, 255, 84),
                Rgb(255, 255, 84),
                Rgb(84, 84, 255),
                Rgb(255, 84, 255),
                Rgb(84, 255, 255),
                Rgb(255, 255, 255),
            ],
        },
    ]
}

pub fn scheme_by_name(name: &str) -> TerminalColorScheme {
    all_schemes()
        .into_iter()
        .find(|s| s.name.eq_ignore_ascii_case(name))
        .unwrap_or_else(|| all_schemes().remove(0))
}

pub fn xterm_256_color(idx: u8, scheme: &TerminalColorScheme) -> Rgb {
    match idx {
        0..=7 => scheme.normal[idx as usize],
        8..=15 => scheme.bright[(idx - 8) as usize],
        16..=231 => {
            let n = idx - 16;
            let r = n / 36;
            let g = (n % 36) / 6;
            let b = n % 6;
            let level = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            Rgb(level(r), level(g), level(b))
        }
        232..=255 => {
            let gray = 8 + (idx - 232) * 10;
            Rgb(gray, gray, gray)
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TerminalSettings {
    pub color_scheme: String,
    pub font_family: String,
    pub font_size: i32,
    pub force_modifier_buttons: bool,
}

impl Default for TerminalSettings {
    fn default() -> Self {
        Self {
            color_scheme: "Breeze".to_string(),
            font_family: "Hack".to_string(),
            font_size: 12,
            force_modifier_buttons: true,
        }
    }
}

pub fn load_settings() -> TerminalSettings {
    storage::load_json("qmlkonsole-settings.json").unwrap_or_default()
}

pub fn save_settings(settings: &TerminalSettings) {
    storage::save_json("qmlkonsole-settings.json", settings);
}

pub fn load_saved_commands() -> Vec<String> {
    storage::load_json::<Vec<String>>("qmlkonsole-commands.json").unwrap_or_default()
}

pub fn save_saved_commands(cmds: &[String]) {
    storage::save_json("qmlkonsole-commands.json", &cmds);
}
