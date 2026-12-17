#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
# SPDX-License-Identifier: GPL-2.0-or-later
set -euo pipefail
ROOT="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"

# Locate binaries cleanly across installed locations (/usr/bin via PATH,
# /usr/lib/rustma) and source checkout builds (target/{release,debug}).
find_binary() {
    local name="$1"
    local found=""
    for candidate in \
        "$ROOT/target/release/$name" \
        "$ROOT/target/debug/$name" \
        "/usr/lib/rustma/$name"; do
        if [[ -x "$candidate" ]]; then
            printf '%s\n' "$candidate"
            return 0
        fi
    done
    found="$(command -v "$name" 2>/dev/null || true)"
    if [[ -n "$found" && -x "$found" ]]; then
        printf '%s\n' "$found"
        return 0
    fi
    return 0
}

PLASMA_MOBILE_BIN="$(find_binary plasma_mobile)"
if [[ -z "$PLASMA_MOBILE_BIN" && -f "$ROOT/Cargo.toml" ]]; then
    cargo build --manifest-path "$ROOT/Cargo.toml" --release --bins
    PLASMA_MOBILE_BIN="$ROOT/target/release/plasma_mobile"
fi
if [[ -z "$PLASMA_MOBILE_BIN" || ! -x "$PLASMA_MOBILE_BIN" ]]; then
    echo "plasma_mobile binary not found in PATH, /usr/lib/rustma, or $ROOT/target." >&2
    exit 1
fi
export PLASMA_MOBILE_BIN

KB_BIN="$(find_binary plasma-mobile-keyboard)"
if [[ -z "$KB_BIN" && -f "$ROOT/Cargo.toml" ]]; then
    cargo build --manifest-path "$ROOT/Cargo.toml" --release --bin plasma-mobile-keyboard || true
    KB_BIN="$(find_binary plasma-mobile-keyboard)"
fi

CLIENT=""
for candidate in \
    "$ROOT/scripts/plasma-mobile-rust-client.sh" \
    "/usr/lib/rustma/plasma-mobile-rust-client" \
    "/usr/lib/rustma/plasma-mobile-rust-client.sh" \
    "$(command -v plasma-mobile-rust-client 2>/dev/null || true)"; do
    if [[ -n "$candidate" && -x "$candidate" ]]; then
        CLIENT="$candidate"
        break
    fi
done
if [[ -z "$CLIENT" ]]; then
    echo "plasma-mobile-rust-client was not found." >&2
    exit 1
fi

# Self-contained Wayland DE environment (works with NO KDE Plasma installed).
export XDG_CURRENT_DESKTOP="KDE:Rustma"
export XDG_SESSION_TYPE="wayland"
export QT_QPA_PLATFORM="wayland"
export GDK_BACKEND="wayland"
export MOZ_ENABLE_WAYLAND=1
export PLASMA_MOBILE_DE=1
export PLASMA_MOBILE_INPUT_METHOD=1

IM_ARGS=()
if [[ -n "$KB_BIN" && -x "$KB_BIN" ]]; then
    IM_ARGS=(--inputmethod "$KB_BIN")
fi

# Configure isolated KWin 6 animations in runtime dir for BOTH nested AND native
# DRM sessions. Symlinks real plasmamobilerc; NEVER touches user's ~/.config/kwinrc.
HOST_XDG_CONFIG_HOME="${XDG_CONFIG_HOME:-$HOME/.config}"
KWIN_CFG_DIR="${XDG_RUNTIME_DIR:-/tmp}/rustma-kwin-config"
mkdir -p "$KWIN_CFG_DIR" "$HOST_XDG_CONFIG_HOME"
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
Duration=240
InScale=0.82
OutScale=0.72

[Effect-squash]
Duration=240
EOF
cat > "$KWIN_CFG_DIR/kdeglobals" <<'EOF'
[KDE]
AnimationDurationFactor=1
EOF
ln -sf "$HOST_XDG_CONFIG_HOME/plasmamobilerc" "$KWIN_CFG_DIR/plasmamobilerc"

# Only wrap kwin_wayland in dbus-run-session when no user session D-Bus exists
# (e.g. direct TTY launch); SDDM / greetd / systemd user sessions already export
# DBUS_SESSION_BUS_ADDRESS and PipeWire/WirePlumber sockets.
DBUS_WRAP=()
if [[ -z "${DBUS_SESSION_BUS_ADDRESS:-}" ]]; then
    DBUS_WRAP=(dbus-run-session --)
fi

# Nested session when a host Wayland display is available; native DRM session
# when launched from SDDM / greetd / TTY (never hardcoding 1920x1080 in DRM!).
if [[ -n "${WAYLAND_DISPLAY:-}" && -S "${XDG_RUNTIME_DIR:-/run/user/$(id -u)}/$WAYLAND_DISPLAY" ]]; then
    WIDTH="${PLASMA_MOBILE_WIDTH:-1920}"
    HEIGHT="${PLASMA_MOBILE_HEIGHT:-1080}"
    export PLASMA_MOBILE_WIDTH="$WIDTH"
    export PLASMA_MOBILE_HEIGHT="$HEIGHT"
    exec env XDG_CONFIG_HOME="$KWIN_CFG_DIR" \
        RUSTMA_HOST_XDG_CONFIG_HOME="$HOST_XDG_CONFIG_HOME" \
        RUSTMA_KWIN_ISOLATED_CONFIG=1 \
        "${DBUS_WRAP[@]}" kwin_wayland \
        --wayland-display "$WAYLAND_DISPLAY" \
        --width "$WIDTH" \
        --height "$HEIGHT" \
        --no-lockscreen \
        --no-global-shortcuts \
        "${IM_ARGS[@]}" \
        --exit-with-session "$CLIENT"
else
    exec env XDG_CONFIG_HOME="$KWIN_CFG_DIR" \
        RUSTMA_HOST_XDG_CONFIG_HOME="$HOST_XDG_CONFIG_HOME" \
        RUSTMA_KWIN_ISOLATED_CONFIG=1 \
        "${DBUS_WRAP[@]}" kwin_wayland \
        --drm \
        --xwayland \
        "${IM_ARGS[@]}" \
        --exit-with-session "$CLIENT"
fi
