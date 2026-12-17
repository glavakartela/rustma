// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2023 by Devin Lin &lt;devin@kde.org&gt;
// SPDX-License-Identifier: GPL-2.0-or-later

//! Wi-Fi module registration.
//!
//! BLOCKED(port): The C++ implementation registers `WiFiUtil` as a QQmlEngine
//! singleton. This crate uses Slint and has no QML engine or equivalent
//! registration API. A Slint-facing replacement requires the actual Rust
//! `WiFiUtil` API and a consumer registration point; neither can be inspected
//! in the available tool session.
