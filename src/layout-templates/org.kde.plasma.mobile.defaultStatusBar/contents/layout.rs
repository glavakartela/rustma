// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PanelLayout {
    pub plugin_id: &'static str,
    pub location: &'static str,
}

/// Creates the default status-bar panel layout.
///
/// This preserves the source layout's `Panel` plugin identifier and its top
/// placement.
pub const fn default_status_bar_panel() -> PanelLayout {
    PanelLayout {
        plugin_id: "org.kde.plasma.mobile.panel",
        location: "top",
    }
}
