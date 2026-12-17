# Rustma

Standalone Rust + Slint mobile shell and application suite running on `kwin_wayland` (`x86_64` and `aarch64`), without requiring `plasma-workspace` or `plasma-mobile`.

Copyright (C) 2026 Kulesha Evgeniy <voovdop@gmail.com>  
Licensed under GPL-2.0-or-later.

## Components

- `src/`, `ui/` - Wayland shell (`plasma_mobile`), Folio and Halcyon homescreens, quick settings, volume OSD, task switcher, initial setup (`plasma-mobile-initial-start`), and Wayland input-method keyboard (`plasma-mobile-keyboard`).
- `plasma-settings-rs/` - System settings (`plasma-settings`) with standalone module catalog, themes/color-scheme import, audio/network/bluetooth/display/power/keyboard configuration, and system info.
- `apps-comm/` - `rustma-kcalc`, `rustma-dialer`, `rustma-phonebook`, `rustma-spacebar`.
- `apps-utils/` - `rustma-kclock`, `rustma-kweather`, `rustma-qmlkonsole`.
- `apps-extra/` - `rustma-ark`, `rustma-dolphin`, `rustma-files`, `rustma-koko`, `rustma-krecorder`, `rustma-marknote`, `rustma-sysmon`.
- `assets/icons/` - SVG application icons (`org.rustma.*.svg`).
- `packaging/arch/` - Arch Linux / Arch Linux ARM PKGBUILDs (`rustma` and split `rustma-split`).

## Building

```bash
cargo build --release --bins
cargo build --release --manifest-path plasma-settings-rs/Cargo.toml --bins
cargo build --release --manifest-path apps-comm/Cargo.toml --bins
cargo build --release --manifest-path apps-utils/Cargo.toml --bins
cargo build --release --manifest-path apps-extra/Cargo.toml --bins
```

## Running

Native Wayland session (SDDM, greetd, or TTY):

```bash
start-plasma-mobile-rust
```

Nested inside an existing Wayland session:

```bash
PLASMA_MOBILE_WIDTH=360 PLASMA_MOBILE_HEIGHT=720 ./scripts/start-plasma-mobile-rust.sh
```
