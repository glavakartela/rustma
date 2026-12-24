#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
# SPDX-License-Identifier: GPL-2.0-or-later
#
# Builds the zero-GL, zero-blur Lite edition of the Rustma shell with `-lite`
# suffixed binaries (`plasma_mobile-lite`, `plasma-mobile-keyboard-lite`,
# `plasma-mobile-initial-start-lite`, `plasma-mobile-envmanager-lite`).
set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd -- "$SCRIPT_DIR/.." && pwd)"

PROFILE="release"
DO_INSTALL=0
EXTRA_CARGO_ARGS=()

for arg in "$@"; do
    case "$arg" in
        --debug) PROFILE="debug" ;;
        --release) PROFILE="release" ;;
        --install) DO_INSTALL=1 ;;
        --offline) EXTRA_CARGO_ARGS+=(--offline) ;;
        -h|--help)
            echo "Usage: $0 [--release|--debug] [--install] [--offline]"
            exit 0
            ;;
        *) EXTRA_CARGO_ARGS+=("$arg") ;;
    esac
done

LITE_TARGET_DIR="$ROOT/target-lite"
LITE_BINS=(
    plasma_mobile
    plasma-mobile-keyboard
    plasma-mobile-initial-start
    plasma-mobile-envmanager
)

BIN_FLAGS=()
for binary in "${LITE_BINS[@]}"; do
    BIN_FLAGS+=(--bin "$binary")
done

PROFILE_FLAGS=()
if [[ "$PROFILE" == "release" ]]; then
    PROFILE_FLAGS=(--release)
fi

cargo build \
    --manifest-path "$ROOT/Cargo.toml" \
    --target-dir "$LITE_TARGET_DIR" \
    "${PROFILE_FLAGS[@]}" \
    --no-default-features \
    --features lite \
    -p plasma_mobile \
    "${BIN_FLAGS[@]}" \
    "${EXTRA_CARGO_ARGS[@]}"

OUT_DIR="$ROOT/target/$PROFILE"
mkdir -p "$OUT_DIR"
for binary in "${LITE_BINS[@]}"; do
    install -m 0755 "$LITE_TARGET_DIR/$PROFILE/$binary" "$OUT_DIR/${binary}-lite"
done

printf 'Built Lite binaries in %s:\n' "$OUT_DIR"
ls -lh "$OUT_DIR/plasma_mobile-lite" \
       "$OUT_DIR/plasma-mobile-keyboard-lite" \
       "$OUT_DIR/plasma-mobile-initial-start-lite" \
       "$OUT_DIR/plasma-mobile-envmanager-lite"

if [[ "$DO_INSTALL" -eq 1 ]]; then
    "$SCRIPT_DIR/install-session.sh" --lite --no-build "--$PROFILE"
fi
