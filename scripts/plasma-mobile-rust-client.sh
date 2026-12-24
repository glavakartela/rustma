#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
# SPDX-License-Identifier: GPL-2.0-or-later
set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd -- "$SCRIPT_DIR/.." && pwd)"

# Ensure sibling & user-installed binaries are always on PATH (e.g. under SDDM).
export PATH="$SCRIPT_DIR:$HOME/.local/bin:$PATH"

BIN_NAME="plasma_mobile"
if [[ "$(basename -- "$0")" == *-lite ]] || [[ "${PLASMA_MOBILE_LITE:-0}" == "1" ]]; then
    BIN_NAME="plasma_mobile-lite"
    export PLASMA_MOBILE_LITE=1
    export PLASMA_MOBILE_LOW_MEMORY=1
    export SLINT_BACKEND="${SLINT_BACKEND:-winit-software}"
fi

# Locate plasma_mobile (or plasma_mobile-lite): sibling install dir first,
# explicit env, local dev build, /usr/lib/rustma, then PATH (/usr/bin).
BIN=""
if [[ -x "$SCRIPT_DIR/$BIN_NAME" ]]; then
    BIN="$SCRIPT_DIR/$BIN_NAME"
elif [[ -n "${PLASMA_MOBILE_BIN:-}" && -x "${PLASMA_MOBILE_BIN}" ]]; then
    BIN="$PLASMA_MOBILE_BIN"
else
    for candidate in \
        "$HOME/.local/bin/$BIN_NAME" \
        "$ROOT/target/release/$BIN_NAME" \
        "$ROOT/target/debug/$BIN_NAME" \
        "/usr/lib/rustma/$BIN_NAME" \
        "$(command -v "$BIN_NAME" 2>/dev/null || true)"; do
        if [[ -n "$candidate" && -x "$candidate" ]]; then
            BIN="$candidate"
            break
        fi
    done
fi
if [[ -z "$BIN" || ! -x "$BIN" ]]; then
    echo "$BIN_NAME was not found. Run scripts/install-session.sh or build the project." >&2
    exit 1
fi
export PLASMA_MOBILE_BIN="$BIN"

# Standalone Wayland environment for client + launched apps.
export XDG_CURRENT_DESKTOP="${XDG_CURRENT_DESKTOP:-KDE:Rustma}"
export XDG_SESSION_TYPE="${XDG_SESSION_TYPE:-wayland}"
export QT_QPA_PLATFORM="wayland"
export GDK_BACKEND="wayland"
export MOZ_ENABLE_WAYLAND=1
export PLASMA_MOBILE_DE="${PLASMA_MOBILE_DE:-1}"
export PLASMA_MOBILE_INPUT_METHOD="${PLASMA_MOBILE_INPUT_METHOD:-1}"

# Restore user's real XDG_CONFIG_HOME (KWin keeps its isolated config dir).
if [[ -n "${RUSTMA_HOST_XDG_CONFIG_HOME:-}" ]]; then
    export XDG_CONFIG_HOME="$RUSTMA_HOST_XDG_CONFIG_HOME"
fi

# Wait up to 5s (50 x 0.1s) for KWin's Wayland socket to become ready before launching.
RUNTIME_DIR="${XDG_RUNTIME_DIR:-/run/user/$(id -u)}"
if [[ -n "${WAYLAND_DISPLAY:-}" ]]; then
    for ((i = 0; i < 50; i++)); do
        if [[ -S "$RUNTIME_DIR/$WAYLAND_DISPLAY" ]]; then
            break
        fi
        sleep 0.1
    done
fi

# Do NOT hardcode screen dimensions in native DRM mode; --fullscreen uses the
# real physical display geometry reported by KWin/Wayland.
exec "$BIN" --fullscreen "$@"
