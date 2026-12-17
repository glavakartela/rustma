// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

fn main() {
    println!("cargo:rerun-if-changed=../../../ui/keyboard/VirtualKeyboard.slint");
    println!("cargo:rerun-if-changed=../../../ui/kit/Theme.slint");
    println!("cargo:rerun-if-changed=../../../ui/kit/Kirigami.slint");
    let config = slint_build::CompilerConfiguration::new()
        .with_include_paths(vec!["../../../ui/kit".into(), "../../../ui/keyboard".into()]);
    slint_build::compile_with_config("ui/Main.slint", config).unwrap();
}
