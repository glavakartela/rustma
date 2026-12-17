//! Rust translation of `containments/panel/phonepanel.cpp`.
//!
// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
//! SPDX-FileCopyrightText: 2015 Marco Martin <mart@kde.org>
//! SPDX-FileCopyrightText: 2018 Bhushan Shah <bshah@kde.org>
//! SPDX-License-Identifier: GPL-2.0-or-later

// BLOCKED(port): The Rust output has no equivalent of Plasma::Containment or
// its KPluginMetaData/QVariantList plugin-host constructor, so the upstream
// base-class initialization and plugin registration cannot be represented.

/// Phone panel containment.
pub struct PhonePanel;

impl PhonePanel {
    /// Constructs a phone panel.
    pub fn new() -> Self {
        Self
    }
}

impl Default for PhonePanel {
    fn default() -> Self {
        Self::new()
    }
}
