// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

fn main() {
    plasma_mobile::snapshot::install_headless_if_requested();
    std::process::exit(plasma_mobile::initialstart_main::run_with_args(
        std::env::args(),
    ));
}
