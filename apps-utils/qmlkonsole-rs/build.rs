// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

fn main() {
    println!("cargo:rerun-if-changed=ui/Main.slint");
    println!("cargo:rerun-if-changed=ui/keyboard/VirtualKeyboard.slint");
    slint_build::compile("ui/Main.slint").expect("failed to compile qmlkonsole-rs Slint UI");
}
