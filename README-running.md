# Running the Rust/Slint port

This crate now has separate executable targets rather than treating helper programs as the shell entry point:

- `plasma_mobile [folio|halcyon] [--fullscreen]` — desktop client; default is Folio. On first launch it opens Initial Start, then opens the homescreen.
- `plasma-mobile-envmanager --apply-settings` — settings helper.
- `plasma-mobile-initial-start [--test-wizard] [--fullscreen]` — first-run wizard.

Build and run a homescreen as a Wayland client in the current session:

```sh
cargo build --bins
cargo run --bin plasma_mobile -- halcyon --fullscreen
# or
cargo run --bin plasma_mobile -- folio --fullscreen
```

For an isolated, nested KWin window (does not replace the current desktop):

```sh
./scripts/run-nested.sh halcyon
# or
./scripts/run-nested.sh folio
```

The nested runner needs an existing Wayland desktop, `kwin_wayland`, and `dbus-run-session`. Set `PLASMA_MOBILE_WIDTH` / `PLASMA_MOBILE_HEIGHT` to change its window size (defaults: 360x720). Add `--skip-initial-start` to bypass the wizard. `cargo run --bin plasma_mobile -- --help` shows the options.

## What works now

- Initial Start uses the real wallpaper, a zoom/fade landing screen, and a sliding
  step sheet (Back/Next/Finish). Finishing writes `wizardRun=true` to
  `plasmamobilerc`.
- The wizard steps are wired to the system:
  - **Prepare** — dark/light colour scheme and screen brightness.
  - **Time and Date** — 24-hour switch, searchable time-zone list, and
    `timedatectl set-timezone`.
  - **Wi-Fi** — live NetworkManager scan, signal strength, lock/connected state,
    and a password dialog that connects with `nmcli`.
  - **Cellular** — shown only when ModemManager reports a modem; carrier name and
    a mobile-data switch.
  - **System Navigation** — gesture/button choice, written to
    `plasmamobilerc`.
  - **Complete!** — the Konqi artwork from the original package.
- Halcyon shows the wallpaper, clock/date, favourites, and an "All apps" drawer
  with a blurred wallpaper behind it.
- Clicking an application in either list launches it through `gio launch`.

For visual checks, the wizard can render a single step without clicking:

```sh
PLASMA_INITIAL_START_PREVIEW=1 ./target/debug/plasma-mobile-initial-start --test-wizard
# 0 = Prepare, 1 = Time, 2 = Wi-Fi, 3 = System Navigation, 4 = Complete!
```

`PLASMA_INITIAL_START_AUTO_FINISH=1` makes the wizard finish itself shortly after
it opens, which is useful for testing the wizard → homescreen hand-off.

## Current integration boundary

This is a runnable Slint homescreen-window prototype, **not yet a complete Plasma Mobile shell**. The original Plasma containment QML depends on Plasma Shell's `ContainmentItem`, plugin loading, models, and KWin integration. The translated Slint files provide the UI layer, but the remaining Rust backend wiring and Plasma services are not all connected. KWin supplies a Wayland compositor; it does not itself load Plasma's containment plugins into this standalone Rust application.
