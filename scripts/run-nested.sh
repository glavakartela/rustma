#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
# SPDX-License-Identifier: GPL-2.0-or-later
set -euo pipefail

ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
BIN="${PLASMA_MOBILE_BIN:-$ROOT/target/debug/plasma_mobile}"
KB_BIN="${PLASMA_MOBILE_KEYBOARD_BIN:-$ROOT/target/debug/plasma-mobile-keyboard}"
WIDTH="${PLASMA_MOBILE_WIDTH:-360}"
HEIGHT="${PLASMA_MOBILE_HEIGHT:-720}"
export PLASMA_MOBILE_WIDTH="$WIDTH"
export PLASMA_MOBILE_HEIGHT="$HEIGHT"

if [[ -z "${WAYLAND_DISPLAY:-}" ]]; then
    echo "run-nested.sh needs an existing Wayland session (WAYLAND_DISPLAY is unset)." >&2
    exit 1
fi
if ! command -v kwin_wayland >/dev/null 2>&1 || ! command -v dbus-run-session >/dev/null 2>&1; then
    echo "Please install kwin_wayland and dbus-run-session." >&2
    exit 1
fi
if [[ ! -x "$BIN" ]]; then
    cargo build --manifest-path "$ROOT/Cargo.toml" --bins
fi

# Run KWin as a nested, windowed Wayland compositor. The existing desktop
# remains the host; the Plasma Mobile Slint client and on-screen keyboard are
# confined to this isolated nested session (host ~/.config/kwinrc is NEVER touched).
export QT_QPA_PLATFORM=wayland
# Tell the shell it owns this KWin session: apps are made frameless/fullscreen and
# a bottom-edge swipe goes home.
export PLASMA_MOBILE_DE=1

HOST_XDG_CONFIG_HOME="${XDG_CONFIG_HOME:-$HOME/.config}"
KWIN_CFG_DIR="${XDG_RUNTIME_DIR:-/tmp}/rustma-nested-kwin-config"
mkdir -p "$KWIN_CFG_DIR"
cat > "$KWIN_CFG_DIR/kwinrc" <<'EOF'
[Compositing]
AnimationSpeed=3

[Plugins]
scaleEnabled=true
squashEnabled=true
fadeEnabled=true
fadingpopupsEnabled=true
slidingpopupsEnabled=true
maximizeEnabled=true
slideEnabled=true

[Effect-scale]
Duration=220
InScale=0.82
OutScale=0.82

[Effect-squash]
Duration=220
EOF
cat > "$KWIN_CFG_DIR/kdeglobals" <<'EOF'
[KDE]
AnimationDurationFactor=1
EOF
# Symlink plasmamobilerc so kwin_wayland's --inputmethod keyboard reads live theme/settings
# while keeping host ~/.config/kwinrc completely untouched.
mkdir -p "$HOST_XDG_CONFIG_HOME"
ln -sf "$HOST_XDG_CONFIG_HOME/plasmamobilerc" "$KWIN_CFG_DIR/plasmamobilerc"

IM_ARGS=()
if [[ -x "$KB_BIN" ]]; then
    export PLASMA_MOBILE_INPUT_METHOD=1
    IM_ARGS=(--inputmethod "$KB_BIN")
fi

exec env XDG_CONFIG_HOME="$KWIN_CFG_DIR" RUSTMA_KWIN_ISOLATED_CONFIG=1 \
    dbus-run-session -- kwin_wayland \
    --wayland-display "$WAYLAND_DISPLAY" \
    --width "$WIDTH" \
    --height "$HEIGHT" \
    --no-lockscreen \
    --no-global-shortcuts \
    "${IM_ARGS[@]}" \
    env XDG_CONFIG_HOME="$HOST_XDG_CONFIG_HOME" "$BIN" "$@"
