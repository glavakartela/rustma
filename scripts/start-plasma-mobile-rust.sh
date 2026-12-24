#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
# SPDX-License-Identifier: GPL-2.0-or-later
set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd -- "$SCRIPT_DIR/.." && pwd)"

LITE_MODE=0
if [[ "$(basename -- "$0")" == *-lite ]] || [[ "${PLASMA_MOBILE_LITE:-0}" == "1" ]]; then
    LITE_MODE=1
fi
for arg in "$@"; do
    case "$arg" in
        --lite|-lite) LITE_MODE=1 ;;
    esac
done
if [[ "$LITE_MODE" -eq 1 ]]; then
    export PLASMA_MOBILE_LITE=1
    BIN_SUFFIX="-lite"
else
    BIN_SUFFIX=""
fi

# Ensure SDDM / greetd sessions always resolve sibling & user-installed binaries.
export PATH="$SCRIPT_DIR:$HOME/.local/bin:$PATH"

# Log session startup and stderr cleanly so any DRM or compositor issue is visible.
STATE_DIR="${XDG_STATE_HOME:-$HOME/.local/state}"
mkdir -p "$STATE_DIR"
LOG_FILE="$STATE_DIR/rustma-session.log"
if [[ -t 1 || -t 2 ]]; then
    exec > >(tee -a "$LOG_FILE") 2>&1
else
    exec >>"$LOG_FILE" 2>&1
fi
printf '=== rustma session start %s (uid=%s wayland=%s) ===\n' \
    "$(date -Is 2>/dev/null || date)" "$(id -u)" "${WAYLAND_DISPLAY:-none}"

# Locate binaries cleanly across sibling install dir ($SCRIPT_DIR), source
# checkout builds (target/{release,debug}), /usr/lib/rustma, and PATH.
find_binary() {
    local name="$1"
    local found=""
    for candidate in \
        "$SCRIPT_DIR/$name" \
        "$HOME/.local/bin/$name" \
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

PLASMA_MOBILE_BIN="$(find_binary "plasma_mobile${BIN_SUFFIX}")"
if [[ -z "$PLASMA_MOBILE_BIN" && "$LITE_MODE" -eq 1 && -f "$ROOT/Cargo.toml" ]]; then
    "$ROOT/scripts/build-lite.sh" || true
    PLASMA_MOBILE_BIN="$(find_binary "plasma_mobile-lite")"
elif [[ -z "$PLASMA_MOBILE_BIN" && -f "$ROOT/Cargo.toml" ]]; then
    cargo build --manifest-path "$ROOT/Cargo.toml" --release --bins
    PLASMA_MOBILE_BIN="$ROOT/target/release/plasma_mobile"
fi
if [[ -z "$PLASMA_MOBILE_BIN" || ! -x "$PLASMA_MOBILE_BIN" ]]; then
    echo "plasma_mobile${BIN_SUFFIX} binary not found in $SCRIPT_DIR, PATH, /usr/lib/rustma, or $ROOT/target." >&2
    exit 1
fi
export PLASMA_MOBILE_BIN

KB_BIN="$(find_binary "plasma-mobile-keyboard${BIN_SUFFIX}")"
if [[ -z "$KB_BIN" && "$LITE_MODE" -eq 1 ]]; then
    KB_BIN="$(find_binary "plasma-mobile-keyboard")"
elif [[ -z "$KB_BIN" && -f "$ROOT/Cargo.toml" ]]; then
    cargo build --manifest-path "$ROOT/Cargo.toml" --release --bin plasma-mobile-keyboard || true
    KB_BIN="$(find_binary plasma-mobile-keyboard)"
fi

CLIENT=""
for candidate in \
    "$SCRIPT_DIR/plasma-mobile-rust-client${BIN_SUFFIX}" \
    "$SCRIPT_DIR/plasma-mobile-rust-client" \
    "$SCRIPT_DIR/plasma-mobile-rust-client.sh" \
    "$HOME/.local/bin/plasma-mobile-rust-client${BIN_SUFFIX}" \
    "$HOME/.local/bin/plasma-mobile-rust-client" \
    "$ROOT/scripts/plasma-mobile-rust-client.sh" \
    "/usr/lib/rustma/plasma-mobile-rust-client${BIN_SUFFIX}" \
    "/usr/lib/rustma/plasma-mobile-rust-client" \
    "/usr/lib/rustma/plasma-mobile-rust-client.sh" \
    "$(command -v "plasma-mobile-rust-client${BIN_SUFFIX}" 2>/dev/null || true)" \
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

if ! command -v kwin_wayland >/dev/null 2>&1; then
    echo "kwin_wayland not found in PATH ($PATH)." >&2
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

# Settings from plasmamobilerc [General]: Renderer=auto|gpu|software,
# LowMemory=true|false, and Language=<locale> (e.g. ru_RU.UTF-8, uk_UA.UTF-8).
read_general_raw() {
    awk -F= -v key="$1" '/^\[/{g=$0} g=="[General]" && $1==key{print $2; exit}' \
        "${XDG_CONFIG_HOME:-$HOME/.config}/plasmamobilerc" 2>/dev/null || true
}
read_general() {
    read_general_raw "$1" | tr '[:upper:]' '[:lower:]'
}
LOW_MEMORY="$(read_general LowMemory)"
if [[ "$LITE_MODE" -eq 1 ]]; then
    LOW_MEMORY="true"
fi
SESSION_LOCALE="$(read_general_raw Language)"
if [[ -z "$SESSION_LOCALE" && -f "${XDG_CONFIG_HOME:-$HOME/.config}/plasma-localerc" ]]; then
    SESSION_LOCALE="$(awk -F= '/^LANG=/{print $2; exit}' "${XDG_CONFIG_HOME:-$HOME/.config}/plasma-localerc" 2>/dev/null || true)"
fi
if [[ -n "$SESSION_LOCALE" ]]; then
    export LANG="$SESSION_LOCALE"
    export LC_MESSAGES="$SESSION_LOCALE"
    export LANGUAGE="${SESSION_LOCALE%%.*}"
fi

# Fewer glibc arenas: several MB less per multithreaded process.
export MALLOC_ARENA_MAX="${MALLOC_ARENA_MAX:-2}"

if [[ "$LOW_MEMORY" == "true" ]]; then
    export PLASMA_MOBILE_LOW_MEMORY=1
    export KWIN_COMPOSE="${KWIN_COMPOSE:-Q}"
    export SLINT_BACKEND="${SLINT_BACKEND:-winit-software}"
elif [[ -z "${SLINT_BACKEND:-}" ]]; then
    case "$(read_general Renderer)" in
        gpu) export SLINT_BACKEND=winit-femtovg ;;
        software) export SLINT_BACKEND=winit-software ;;
    esac
fi

# Configure isolated KWin 6 animations in runtime dir for BOTH nested AND native
# DRM sessions. Symlinks real plasmamobilerc; NEVER touches user's ~/.config/kwinrc.
HOST_XDG_CONFIG_HOME="${XDG_CONFIG_HOME:-$HOME/.config}"
KWIN_CFG_DIR="${XDG_RUNTIME_DIR:-/tmp}/rustma-kwin-config"
mkdir -p "$KWIN_CFG_DIR" "$HOST_XDG_CONFIG_HOME"
if [[ "$LOW_MEMORY" == "true" ]]; then
cat > "$KWIN_CFG_DIR/kwinrc" <<'EOF'
[Compositing]
AnimationSpeed=0
OpenGLIsUnsafe=true

[Plugins]
blurEnabled=false
scaleEnabled=false
squashEnabled=false
fadeEnabled=false
fadingpopupsEnabled=false
slidingpopupsEnabled=false
maximizeEnabled=false
slideEnabled=false
EOF
else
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
fi
if [[ "$LOW_MEMORY" == "true" ]]; then
cat > "$KWIN_CFG_DIR/kdeglobals" <<'EOF'
[KDE]
AnimationDurationFactor=0
EOF
else
cat > "$KWIN_CFG_DIR/kdeglobals" <<'EOF'
[KDE]
AnimationDurationFactor=1
EOF
fi
ln -sf "$HOST_XDG_CONFIG_HOME/plasmamobilerc" "$KWIN_CFG_DIR/plasmamobilerc"

# Only wrap kwin_wayland in dbus-run-session when no user session D-Bus exists
# (e.g. direct TTY launch); SDDM / greetd / systemd user sessions already export
# DBUS_SESSION_BUS_ADDRESS and PipeWire/WirePlumber sockets.
DBUS_WRAP=()
if [[ -z "${DBUS_SESSION_BUS_ADDRESS:-}" ]]; then
    DBUS_WRAP=(dbus-run-session --)
fi

printf 'Using plasma_mobile=%s client=%s keyboard=%s\n' \
    "$PLASMA_MOBILE_BIN" "$CLIENT" "${KB_BIN:-none}"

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
    XWAYLAND_ARGS=()
    if [[ "$LOW_MEMORY" != "true" ]] && command -v Xwayland >/dev/null 2>&1; then
        XWAYLAND_ARGS=(--xwayland)
    fi
    exec env XDG_CONFIG_HOME="$KWIN_CFG_DIR" \
        RUSTMA_HOST_XDG_CONFIG_HOME="$HOST_XDG_CONFIG_HOME" \
        RUSTMA_KWIN_ISOLATED_CONFIG=1 \
        "${DBUS_WRAP[@]}" kwin_wayland \
        --drm \
        --no-lockscreen \
        "${XWAYLAND_ARGS[@]}" \
        "${IM_ARGS[@]}" \
        --exit-with-session "$CLIENT"
fi
