// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");

    let output = Command::new("pkg-config")
        .args(["--libs", "webkit2gtk-4.1"])
        .output();

    let mut linked_any = false;

    if let Ok(out) = output {
        if out.status.success() {
            let stdout = String::from_utf8_lossy(&out.stdout);
            for token in stdout.split_whitespace() {
                if let Some(lib) = token.strip_prefix("-l") {
                    if !lib.is_empty() {
                        println!("cargo:rustc-link-lib={lib}");
                        linked_any = true;
                    }
                } else if let Some(dir) = token.strip_prefix("-L") {
                    if !dir.is_empty() {
                        println!("cargo:rustc-link-search=native={dir}");
                    }
                }
            }
        }
    }

    if !linked_any {
        for lib in [
            "webkit2gtk-4.1",
            "gtk-3",
            "gdk-3",
            "gdk_pixbuf-2.0",
            "cairo",
            "gobject-2.0",
            "glib-2.0",
            "gio-2.0",
        ] {
            println!("cargo:rustc-link-lib={lib}");
        }
    }
}
