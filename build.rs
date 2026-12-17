// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::env;
use std::path::PathBuf;

fn main() {
    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("build output dir"));
    let homescreens = manifest.join("ui/containments/homescreens");
    let initialstart = manifest.join("ui/initialstart");
    let settings = manifest.join("ui/settings");
    let keyboard = manifest.join("ui/keyboard");
    let shellui = manifest.join("ui/shellui");

    println!("cargo:rerun-if-changed={}", homescreens.display());
    println!("cargo:rerun-if-changed={}", initialstart.display());
    println!("cargo:rerun-if-changed={}", settings.display());
    println!("cargo:rerun-if-changed={}", keyboard.display());
    println!("cargo:rerun-if-changed={}", shellui.display());

    for (name, source) in [
        ("halcyon", homescreens.join("halcyon/qml/main.slint")),
        ("folio", homescreens.join("folio/qml/main.slint")),
        ("initialstart", initialstart.join("qml/Main.slint")),
        ("settings", settings.join("Main.slint")),
        ("keyboard", keyboard.join("Main.slint")),
        ("overlay", shellui.join("Overlay.slint")),
        ("navbar", shellui.join("NavBar.slint")),
    ] {
        let output = out.join(format!("{name}.rs"));
        slint_build::compile_with_output_path(
            &source,
            &output,
            slint_build::CompilerConfiguration::new(),
        )
        .unwrap_or_else(|error| panic!("failed to compile {name} Slint UI: {error}"));
    }
}
