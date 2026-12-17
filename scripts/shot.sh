#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
# SPDX-License-Identifier: GPL-2.0-or-later
# Headless screenshot helper (no compositor, nothing appears on screen).
#   OUT=/tmp/rustma-shots scripts/shot.sh <binary> [args...]
# Every window armed with snapshot::arm is written to $OUT/<tag>.png.
# Extra env (PLASMA_INITIAL_START_PREVIEW, PLASMA_MOBILE_DEBUG_DRAWER, ...) is passed through.
set -uo pipefail
OUT="${OUT:-/tmp/rustma-shots}"
mkdir -p "$OUT"
export RUSTMA_HEADLESS=1
export RUSTMA_SNAPSHOT_DIR="$OUT"
export RUSTMA_SNAPSHOT_QUIT=1
export RUSTMA_SNAPSHOT_DELAY_MS="${RUSTMA_SNAPSHOT_DELAY_MS:-2500}"
export PLASMA_MOBILE_WIDTH="${PLASMA_MOBILE_WIDTH:-360}" PLASMA_MOBILE_HEIGHT="${PLASMA_MOBILE_HEIGHT:-720}"
exec timeout 60 "$@"
