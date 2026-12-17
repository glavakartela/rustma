#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
# SPDX-License-Identifier: GPL-2.0-or-later
set -euo pipefail
SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd -- "$SCRIPT_DIR/.." && pwd)"
export PATH="$SCRIPT_DIR:$HOME/.local/bin:$PATH"

BIN_DIR="${XDG_BIN_HOME:-$HOME/.local/bin}"
DATA_DIR="${XDG_DATA_HOME:-$HOME/.local/share}"
SESSION_DIR="$DATA_DIR/wayland-sessions"
APP_DIR="$DATA_DIR/applications"
ICON_DIR="$DATA_DIR/icons/hicolor/256x256/apps"

PROFILE="${PLASMA_MOBILE_PROFILE:-release}"
BINS=(
    plasma_mobile
    plasma-mobile-keyboard
    plasma-mobile-initial-start
    plasma-mobile-envmanager
)
BIN_FLAGS=()
for binary in "${BINS[@]}"; do
    BIN_FLAGS+=(--bin "$binary")
done

case "$PROFILE" in
    release)
        cargo build --manifest-path "$ROOT/Cargo.toml" --release "${BIN_FLAGS[@]}"
        BUILD_DIR="$ROOT/target/release"
        ;;
    debug)
        cargo build --manifest-path "$ROOT/Cargo.toml" "${BIN_FLAGS[@]}"
        BUILD_DIR="$ROOT/target/debug"
        ;;
    *)
        echo "Unknown PLASMA_MOBILE_PROFILE=$PROFILE (use release or debug)" >&2
        exit 2
        ;;
esac

mkdir -p "$BIN_DIR" "$SESSION_DIR" "$APP_DIR" "$ICON_DIR"

for binary in "${BINS[@]}"; do
    install -m 0755 "$BUILD_DIR/$binary" "$BIN_DIR/$binary"
done

# The Rust logo is only used for session/About branding, never for the KDE or
# Plasma logos in the shell UI.
install -m 0644 "$ROOT/ui/assets/plasma-mobile-rust-logo-256.png" \
    "$ICON_DIR/plasma-mobile-rust.png"

# Keep the helper launch scripts next to the installed binaries. They fall
# back to PATH and /usr/lib/rustma when no source checkout is present.
install -m 0755 "$ROOT/scripts/start-plasma-mobile-rust.sh" \
    "$BIN_DIR/start-plasma-mobile-rust"
ln -sf "start-plasma-mobile-rust" "$BIN_DIR/plasma-mobile-rust-session"
install -m 0755 "$ROOT/scripts/plasma-mobile-rust-client.sh" \
    "$BIN_DIR/plasma-mobile-rust-client"

# Session entry, launched by the display manager (SDDM, greetd, etc.).
cat > "$SESSION_DIR/plasma-mobile-rust.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Plasma Mobile (Rust)
Comment=Standalone Slint-based Rustma Plasma Mobile Wayland session
Exec=$BIN_DIR/start-plasma-mobile-rust
TryExec=$BIN_DIR/start-plasma-mobile-rust
Icon=plasma-mobile-rust
DesktopNames=KDE;Rustma
X-KDE-StartupNotify=false
DESKTOP

cat > "$APP_DIR/org.plasmamobile.rust.keyboard.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=On-Screen Keyboard
Comment=Plasma Mobile virtual keyboard
Exec=$BIN_DIR/plasma-mobile-keyboard
TryExec=$BIN_DIR/plasma-mobile-keyboard
Icon=input-keyboard
Terminal=false
Categories=Utility;
NoDisplay=true
DesktopNames=KDE;Rustma
X-KDE-StartupNotify=false
DESKTOP

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$APP_DIR" >/dev/null 2>&1 || true
fi

printf 'Installed binaries (%s) to %s\n' "${BINS[*]}" "$BIN_DIR"
printf 'Installed session to %s\n' "$SESSION_DIR/plasma-mobile-rust.desktop"
printf 'Installed application entries to %s\n' "$APP_DIR"
