/**
// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
 * SPDX-FileCopyrightText: 2025 Florian RICHER <florian.richer@protonmail.com>
 * SPDX-License-Identifier: GPL-2.0-or-later
 */

// The source module has no custom actions: its only constructor behavior is
// to call setButtons({}). Its unused, default-null KSharedConfig pointer has no
// observable behavior and is therefore not represented as fabricated config.
#[derive(Debug, Default)]
pub struct KCMWaydroidIntegration {
    buttons: Vec<()>,
}

impl KCMWaydroidIntegration {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn buttons(&self) -> &[()] {
        &self.buttons
    }
}
