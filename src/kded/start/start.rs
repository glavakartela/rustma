// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2023 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Rust port of `kded/start/start.cpp`.
//!
//! NOTE(port): The source KDED module uses KIO notification delegates for job
//! errors. The Rust port launches the same commands with the existing detached
//! process helper, which has no notification-delegate API.

use crate::components_mobileshell_shellutil::ShellUtil;

/// The start module launches environment setup and the initial-start wizard.
pub struct Start;

impl Start {
    /// Construct the module and start its jobs in source order.
    pub fn new() -> Self {
        ShellUtil::execute_command("plasma-mobile-envmanager --apply-settings");
        ShellUtil::execute_command("plasma-mobile-initial-start");
        Self
    }
}

impl Default for Start {
    fn default() -> Self {
        Self::new()
    }
}
