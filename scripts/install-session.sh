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
SHELL_ONLY=0
NO_BUILD=0
for arg in "$@"; do
    case "$arg" in
        --shell-only) SHELL_ONLY=1 ;;
        --no-build) NO_BUILD=1 ;;
        --debug) PROFILE=debug ;;
        --release) PROFILE=release ;;
        -h|--help)
            echo "Usage: $0 [--shell-only] [--no-build] [--release|--debug]"
            exit 0
            ;;
    esac
done

SHELL_BINS=(
    plasma_mobile
    plasma-mobile-keyboard
    plasma-mobile-initial-start
    plasma-mobile-envmanager
)

APP_BINS=(
    plasma-settings
    rustma-kcalc
    rustma-dialer
    rustma-phonebook
    rustma-spacebar
    rustma-kclock
    rustma-kweather
    rustma-qmlkonsole
    rustma-ark
    rustma-dolphin
    rustma-files
    rustma-koko
    rustma-krecorder
    rustma-marknote
    rustma-sysmon
    rustma-editor
    rustma-kdeconnect
    rustma-partitionmanager
    rustma-kwrite
    rustma-spectacle
    rustma-haruna
)

if [[ "$SHELL_ONLY" -eq 1 ]]; then
    BINS=("${SHELL_BINS[@]}")
    SCOPE_FLAGS=()
else
    BINS=("${SHELL_BINS[@]}" "${APP_BINS[@]}")
    SCOPE_FLAGS=(--workspace)
fi

BIN_FLAGS=()
for binary in "${BINS[@]}"; do
    BIN_FLAGS+=(--bin "$binary")
done

case "$PROFILE" in
    release)
        if [[ "$NO_BUILD" -eq 0 ]]; then
            cargo build --manifest-path "$ROOT/Cargo.toml" --release "${SCOPE_FLAGS[@]}" "${BIN_FLAGS[@]}"
        fi
        BUILD_DIR="$ROOT/target/release"
        ;;
    debug)
        if [[ "$NO_BUILD" -eq 0 ]]; then
            cargo build --manifest-path "$ROOT/Cargo.toml" "${SCOPE_FLAGS[@]}" "${BIN_FLAGS[@]}"
        fi
        BUILD_DIR="$ROOT/target/debug"
        ;;
    *)
        echo "Unknown PLASMA_MOBILE_PROFILE=$PROFILE (use release or debug)" >&2
        exit 2
        ;;
esac

mkdir -p "$BIN_DIR" "$SESSION_DIR" "$APP_DIR" "$ICON_DIR"

for binary in "${BINS[@]}"; do
    if [[ -f "$BUILD_DIR/$binary" ]]; then
        install -m 0755 "$BUILD_DIR/$binary" "$BIN_DIR/$binary"
    fi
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

write_app_desktop() {
    local id="$1"
    local name="$2"
    local generic="$3"
    local icon="$4"
    local bin="$5"
    local args="$6"
    local cats="$7"
    local mime="${8:-}"
    local exec_line="$BIN_DIR/$bin"
    if [[ -n "$args" ]]; then
        exec_line="$exec_line $args"
    fi
    cat > "$APP_DIR/$id.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=$name
GenericName=$generic
Icon=$icon
Exec=$exec_line
TryExec=$BIN_DIR/$bin
Categories=$cats
Terminal=false
StartupNotify=false
DESKTOP
    if [[ -n "$mime" ]]; then
        printf 'MimeType=%s\n' "$mime" >> "$APP_DIR/$id.desktop"
    fi
}

# Write clean desktop entries pointing to $BIN_DIR for all Rustma apps.
write_app_desktop org.rustma.settings         "Rustma Settings" "System Settings"        "preferences-system"     "plasma-settings"         ""   "Settings;System;"
write_app_desktop org.rustma.qmlkonsole       "Rustsole"        "Terminal"               "utilities-terminal"     "rustma-qmlkonsole"       ""   "System;TerminalEmulator;"
write_app_desktop org.rustma.dolphin          "Rustphin"        "File Manager"           "system-file-manager"    "rustma-dolphin"          "%u" "System;FileManager;" "inode/directory;"
write_app_desktop org.rustma.files            "RustFiles"       "Mobile Files"           "folder"                 "rustma-files"            ""   "System;FileManager;"
write_app_desktop org.rustma.ark              "RustArk"         "Archive Manager"        "utilities-file-archiver" "rustma-ark"             "%u" "Utility;Archiving;" "application/zip;application/x-tar;application/gzip;"
write_app_desktop org.rustma.kcalc            "RustCalc"        "Scientific Calculator"  "accessories-calculator" "rustma-kcalc"            ""   "Utility;Calculator;"
write_app_desktop org.rustma.kclock           "RustClock"       "Clock & Alarms"         "preferences-system-time" "rustma-kclock"          ""   "Utility;Clock;"
write_app_desktop org.rustma.kweather         "RustWeather"     "Weather Forecast"       "weather-clear"          "rustma-kweather"         ""   "Utility;"
write_app_desktop org.rustma.koko             "RustGallery"     "Image Gallery"          "gwenview"               "rustma-koko"             ""   "Graphics;Viewer;"
write_app_desktop org.rustma.krecorder        "RustRecorder"    "Audio Recorder"         "audio-input-microphone" "rustma-krecorder"        ""   "AudioVideo;Recorder;"
write_app_desktop org.rustma.marknote         "RustNote"        "Markdown Notes"         "knotes"                 "rustma-marknote"         ""   "Office;Utility;"
write_app_desktop org.rustma.sysmon           "RustMon"         "System Monitor"         "utilities-system-monitor" "rustma-sysmon"         ""   "System;Monitor;"
write_app_desktop org.rustma.dialer           "RustPhone"       "Phone Dialer"           "plasma-mobile-phone"    "rustma-dialer"           ""   "Network;Telephony;"
write_app_desktop org.rustma.phonebook        "RustContacts"    "Address Book"           "kaddressbook"           "rustma-phonebook"        ""   "Office;ContactManagement;"
write_app_desktop org.rustma.spacebar         "RustSMS"         "SMS Messages"           "kmail"                  "rustma-spacebar"         ""   "Network;InstantMessaging;"
write_app_desktop org.rustma.editor           "Rustma Editor"   "Desktop Customization"  "preferences-desktop-theme" "rustma-editor"        ""   "Settings;DesktopSettings;"
write_app_desktop org.rustma.kdeconnect       "RustConnect"     "Device Sync"            "kdeconnect"             "rustma-kdeconnect"       ""   "Network;Utility;"
write_app_desktop org.rustma.partitionmanager "RustDisks"       "Partition Manager"      "partitionmanager"       "rustma-partitionmanager" ""   "System;Filesystem;"
write_app_desktop org.rustma.kwrite           "RustWrite"       "Text Editor"            "kwrite"                 "rustma-kwrite"           "%U" "Utility;TextEditor;" "text/plain;"
write_app_desktop org.rustma.spectacle        "RustShot"        "Screenshot Utility"     "spectacle"              "rustma-spectacle"        ""   "Graphics;Utility;"
write_app_desktop org.rustma.haruna           "RustPlay"        "Media Player"           "haruna"                 "rustma-haruna"           "%U" "AudioVideo;Player;" "video/mp4;audio/mpeg;"

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$APP_DIR" >/dev/null 2>&1 || true
fi

printf 'Installed binaries (%d) to %s\n' "${#BINS[@]}" "$BIN_DIR"
printf 'Installed session to %s\n' "$SESSION_DIR/plasma-mobile-rust.desktop"
printf 'Installed Rustma application entries to %s\n' "$APP_DIR"
