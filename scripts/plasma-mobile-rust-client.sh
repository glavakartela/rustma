#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
# SPDX-License-Identifier: GPL-2.0-or-later
set -euo pipefail
ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"

# Locate plasma_mobile: explicit env, local dev build, /usr/lib/rustma, then PATH (/usr/bin).
BIN="${PLASMA_MOBILE_BIN:-}"
if [[ -z "$BIN" || ! -x "$BIN" ]]; then
    for candidate in \
        "$ROOT/target/release/plasma_mobile" \
        "$ROOT/target/debug/plasma_mobile" \
        "/usr/lib/rustma/plasma_mobile" \
        "$(command -v plasma_mobile 2>/dev/null || true)"; do
        if [[ -n "$candidate" && -x "$candidate" ]]; then
            BIN="$candidate"
            break
        fi
    done
fi
if [[ -z "$BIN" || ! -x "$BIN" ]]; then
    echo "plasma_mobile was not found. Run scripts/install-session.sh or build the project." >&2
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

# Do NOT hardcode screen dimensions in native DRM mode; --fullscreen uses the
# real physical display geometry reported by KWin/Wayland.
exec "$BIN" --fullscreen "$@"
