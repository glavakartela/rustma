// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Shared Linux system utilities for Rust Plasma Mobile and its apps.
//!
//! - [`timefmt`]: Timezone-aware local time conversion & formatting (`tzset` + `localtime_r`).
//! - [`inotify`]: Zero-CPU event-driven Linux file/directory watcher with burst debouncing.
//! - [`nm_dbus`]: Secure NetworkManager D-Bus Wi-Fi helpers (never leaks PSKs in process argv).

pub mod inotify;
pub mod nm_dbus;
pub mod timefmt;
