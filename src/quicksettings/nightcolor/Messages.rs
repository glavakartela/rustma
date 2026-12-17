// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2022 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::env;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{self, Command, ExitStatus};

/// Output translation template filename produced by `xgettext`.
pub const POT_FILE_NAME: &str = "plasma_org.kde.plasma.quicksetting.nightcolor.pot";

/// Source file extensions scanned for translatable strings.
pub const SOURCE_EXTENSIONS: [&str; 3] = ["js", "qml", "cpp"];

fn collect_source_files(dir: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let file_type = entry.file_type()?;

        if file_type.is_dir() {
            collect_source_files(&path, out)?;
        } else if path.is_file() {
            if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
                if SOURCE_EXTENSIONS.contains(&ext) {
                    out.push(path);
                }
            }
        }
    }
    Ok(())
}

/// Recursively finds all `.js`, `.qml`, and `.cpp` files under `root`.
pub fn find_source_files(root: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    collect_source_files(root, &mut files)?;
    files.sort();
    Ok(files)
}

/// Builds the `xgettext` command targeting `podir/POT_FILE_NAME` for `files`.
pub fn build_command(xgettext: &str, podir: &Path, files: &[PathBuf]) -> Command {
    let mut cmd = Command::new(xgettext);
    cmd.args(files);
    cmd.arg("-o");
    cmd.arg(podir.join(POT_FILE_NAME));
    cmd
}

/// Extracts translatable messages from `root` into `podir/POT_FILE_NAME` using `xgettext`.
pub fn run_in(root: &Path, podir: &Path, xgettext: &str) -> io::Result<ExitStatus> {
    let files = find_source_files(root)?;
    let mut cmd = build_command(xgettext, podir, &files);
    cmd.status()
}

/// Runs message extraction in the current directory using `XGETTEXT` and `podir`.
pub fn run() -> io::Result<ExitStatus> {
    let xgettext = env::var("XGETTEXT")
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| String::from("xgettext"));
    let podir = env::var_os("podir")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(OsString::from(".")));

    run_in(Path::new("."), &podir, &xgettext)
}

/// CLI entry point mirroring `Messages.sh`.
pub fn main() {
    match run() {
        Ok(status) if status.success() => {}
        Ok(status) => process::exit(status.code().unwrap_or(1)),
        Err(err) => {
            eprintln!("Failed to extract messages: {err}");
            process::exit(1);
        }
    }
}
