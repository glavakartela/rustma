// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2023 by Devin Lin &lt;devin@kde.org&gt;
// SPDX-License-Identifier: GPL-2.0-or-later

/// Rust counterpart of the source WiFiUtil QObject.
///
/// The original constructor performs no additional initialization or work.
#[derive(Debug, Default)]
pub struct WiFiUtil;

impl WiFiUtil {
    /// Creates a WiFiUtil instance.
    pub fn new() -> Self {
        Self
    }
}
