// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("out dir"));

    let kb_dir = manifest.join("../ui/keyboard");
    println!("cargo:rerun-if-changed={}", kb_dir.display());
    let config = slint_build::CompilerConfiguration::new().with_include_paths(vec![kb_dir]);
    slint_build::compile_with_config("ui/main.slint", config)
        .expect("failed to compile the Slint UI");

    // Embed the category definitions so the binary is self-contained.
    let dir = manifest.join("data/categories");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut names: Vec<_> = fs::read_dir(&dir)
        .expect("data/categories")
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().map(|e| e == "desktop").unwrap_or(false))
        .collect();
    names.sort();
    let mut code = String::from("pub static CATEGORY_FILES: &[(&str, &str)] = &[\n");
    for path in names {
        let stem = path.file_name().unwrap().to_string_lossy().into_owned();
        code.push_str(&format!("    ({stem:?}, include_str!({:?})),\n", path.display().to_string()));
    }
    code.push_str("];\n");
    fs::write(out.join("categories.rs"), code).expect("write categories.rs");
}
