// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

fn main() {
    let config = slint_build::CompilerConfiguration::new()
        .with_include_paths(vec!["../../ui-common".into()]);
    slint_build::compile_with_config("ui/Main.slint", config).unwrap();
}
