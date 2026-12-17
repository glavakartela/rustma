// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2022 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{self, Command, ExitStatus};

pub const POT_FILE_NAME: &str = "plasma_org.kde.plasma.quicksetting.audio.pot";
pub const SOURCE_EXTENSIONS: [&str; 3] = ["js", "qml", "cpp"];

fn has_source_extension(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|ext| ext.to_str()),
        Some(ext) if SOURCE_EXTENSIONS.contains(&ext)
    )
}

fn collect_source_files(dir: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            collect_source_files(&path, files)?;
        } else if has_source_extension(&path) {
            files.push(path);
        }
    }
    Ok(())
}

/// Recursively finds `.js`, `.qml`, and `.cpp` files under `root`.
pub fn find_source_files(root: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    collect_source_files(root, &mut files)?;
    files.sort();
    Ok(files)
}

/// Builds the xgettext command for the audio quick setting translation catalog.
pub fn build_command(xgettext: &str, podir: &Path, files: &[PathBuf]) -> Command {
    let mut parts = xgettext.split_whitespace();
    let program = parts.next().unwrap_or("xgettext");
    let mut command = Command::new(program);
    command.args(parts);
    command.args(files);
    command.arg("-o").arg(podir.join(POT_FILE_NAME));
    command
}

/// Finds source files in `root` and runs xgettext with that directory as its working directory.
pub fn run_in(root: &Path, podir: &Path, xgettext: &str) -> io::Result<ExitStatus> {
    let files = find_source_files(root)?;
    let mut command = build_command(xgettext, podir, &files);
    command.current_dir(root);
    command.status()
}

/// Runs message extraction in the current directory using `XGETTEXT` and `podir`.
pub fn run() -> io::Result<ExitStatus> {
    let xgettext = env::var("XGETTEXT")
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "xgettext".to_string());
    let podir = env::var_os("podir")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "podir environment variable is not set",
            )
        })?;

    run_in(Path::new("."), &podir, &xgettext)
}

/// Entry point mirroring `Messages.sh` exit-status propagation.
pub fn main() {
    match run() {
        Ok(status) if status.success() => {}
        Ok(status) => process::exit(status.code().unwrap_or(1)),
        Err(error) => {
            eprintln!("{error}");
            process::exit(1);
        }
    }
}
