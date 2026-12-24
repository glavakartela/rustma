// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2022-2023 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: LGPL-2.0-or-later

use std::env;
use std::path::Path;
use std::process::Command;

pub(crate) mod halcyon_ui {
    include!(concat!(env!("OUT_DIR"), "/halcyon.rs"));
}

pub(crate) mod folio_ui {
    include!(concat!(env!("OUT_DIR"), "/folio.rs"));
}

pub(crate) mod navbar_ui {
    include!(concat!(env!("OUT_DIR"), "/navbar.rs"));
}

pub(crate) mod overlay_ui {
    include!(concat!(env!("OUT_DIR"), "/overlay.rs"));
}

pub(crate) mod keyboard_ui {
    include!(concat!(env!("OUT_DIR"), "/keyboard.rs"));
}

mod icontheme;
mod recents;
mod shell_runner;
mod shellbackend;
mod svgicon;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(feature = "lite")]
    if env::var_os("SLINT_BACKEND").is_none() {
        env::set_var("SLINT_BACKEND", "winit-software");
    }
    plasma_mobile::snapshot::install_headless_if_requested();
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "--version" || arg == "-V") {
        if cfg!(feature = "lite") {
            println!("plasma_mobile-lite {} (software renderer, zero-blur lite build)", env!("CARGO_PKG_VERSION"));
        } else {
            println!("plasma_mobile {}", env!("CARGO_PKG_VERSION"));
        }
        return Ok(());
    }
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        let bin = if cfg!(feature = "lite") { "plasma_mobile-lite" } else { "plasma_mobile" };
        println!("Usage: {bin} [folio|halcyon] [--fullscreen] [--skip-initial-start]\n\nRuns the Slint homescreen client. Without an argument the homescreen is taken from DefaultHomescreen=Folio|Halcyon in the [General] group of ~/.config/plasmamobilerc (Folio if unset). The first launch opens the initial-start wizard before the desktop. --fullscreen requests a full-screen Wayland surface.");
        return Ok(());
    }

    // Homescreen choice: an explicit command line argument wins, otherwise
    // `DefaultHomescreen=Folio|Halcyon` from the [General] group of plasmamobilerc.
    let shell = args
        .iter()
        .find(|arg| !arg.starts_with('-'))
        .map(|arg| arg.to_ascii_lowercase())
        .unwrap_or_else(configured_homescreen);
    let shell = shell.as_str();
    let fullscreen = args.iter().any(|arg| arg == "--fullscreen");
    let skip_initial_start = args.iter().any(|arg| arg == "--skip-initial-start");

    plasma_mobile::appconfig::ensure_asset_quality_defaults();

    if !skip_initial_start {
        // Start KWin mobile window policy BEFORE Initial Start in DE mode so
        // KWin immediately strips titlebars/borders and maximizes it edge-to-edge.
        if recents::manage_windows() {
            let _ = recents::start();
        }
        run_initial_start(fullscreen || recents::manage_windows())?;
    }

    match shell {
        "halcyon" => shell_runner::halcyon::run_halcyon(fullscreen)?,
        "folio" => shell_runner::folio::run_folio(fullscreen)?,
        other => {
            eprintln!("unknown homescreen '{other}'; choose 'halcyon' or 'folio'");
            std::process::exit(2);
        }
    }

    Ok(())
}

/// Reads `DefaultHomescreen` (Folio or Halcyon) from `[General]` in plasmamobilerc.
/// A missing or unknown value falls back to Folio, and a missing key is written
/// out so the setting is visible and editable in the file.
fn configured_homescreen() -> String {
    const GROUP: &str = "General";
    const KEY: &str = "DefaultHomescreen";
    match plasma_mobile::appconfig::read_value(GROUP, KEY)
        .map(|value| value.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("halcyon") => "halcyon".to_string(),
        Some("folio") => "folio".to_string(),
        Some(other) => {
            eprintln!("unknown DefaultHomescreen '{other}' in plasmamobilerc; using Folio");
            "folio".to_string()
        }
        None => {
            plasma_mobile::appconfig::write_value(GROUP, KEY, "Folio");
            "folio".to_string()
        }
    }
}

fn run_initial_start(fullscreen: bool) -> Result<(), Box<dyn std::error::Error>> {
    // Run the wizard in its own process so it owns a fresh Slint event loop.
    // Reusing the event loop after the wizard quits is not reliable on winit.
    let executable = env::current_exe()?;
    let sibling = executable
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("plasma-mobile-initial-start");
    let mut command = if sibling.is_file() {
        Command::new(sibling)
    } else {
        Command::new("plasma-mobile-initial-start")
    };
    if fullscreen {
        command.arg("--fullscreen");
    }

    match command.status() {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => {
            eprintln!("initial-start wizard exited with {status}; continuing to the home screen");
            Ok(())
        }
        Err(error) => {
            eprintln!("Could not start the Initial Start wizard: {error}");
            Ok(())
        }
    }
}
