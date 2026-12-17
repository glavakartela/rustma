// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::env;
use std::process::ExitCode;

use plasma_mobile::envmanager_settings::Settings;

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    match args.next().as_deref() {
        Some("--apply-settings") if args.next().is_none() => {
            match Settings::new(true).apply_configuration() {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("plasma-mobile-envmanager: failed to apply settings: {error}");
                    ExitCode::FAILURE
                }
            }
        }
        Some("--help") | Some("-h") | None => {
            println!("Usage: plasma-mobile-envmanager --apply-settings\n       plasma-mobile-envmanager --help\n\nApplies Plasma Mobile settings for the current environment.");
            if args.next().is_some() {
                ExitCode::from(2)
            } else {
                ExitCode::SUCCESS
            }
        }
        Some("--version") | Some("-v") if args.next().is_none() => {
            println!("plasma-mobile-envmanager {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("Usage: plasma-mobile-envmanager --apply-settings");
            ExitCode::from(2)
        }
    }
}
