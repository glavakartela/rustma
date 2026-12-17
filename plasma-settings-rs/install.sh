#!/bin/sh
# SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
# SPDX-License-Identifier: GPL-2.0-or-later
# Installs plasma-settings (release build) for the current user, or system-wide with PREFIX=/usr.
set -e
PREFIX="${PREFIX:-$HOME/.local}"
cd "$(dirname "$0")"
cargo build --release
install -Dm755 target/release/plasma-settings "$PREFIX/bin/plasma-settings"
install -Dm644 org.kde.mobile.plasmasettings.desktop "$PREFIX/share/applications/org.kde.mobile.plasmasettings.desktop"
install -Dm644 data/org.kde.mobile.plasmasettings.svg "$PREFIX/share/icons/hicolor/scalable/apps/org.kde.mobile.plasmasettings.svg"
echo "Installed to $PREFIX"
