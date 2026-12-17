// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2022 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{self, Command, ExitStatus};

pub const POT_FILE_NAME: &str = "plasma_org.kde.plasma.quicksetting.powermenu.pot";
pub const SOURCE_EXTENSIONS: [&str; 3] = ["js", "qml", "cpp"];

fn collect_source_files(dir: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let path = entry.path();
        if file_type.is_dir() {
            collect_source_files(&path, files)?;
        } else if file_type.is_file() {
            let is_match = path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| SOURCE_EXTENSIONS.contains(&ext));
            if is_match {
                files.push(path);
            }
        }
    }
    Ok(())
}

/// Recursively finds `.js`, `.qml`, and `.cpp` source files under `root`.
pub fn find_source_files(root: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    collect_source_files(root, &mut files)?;
    files.sort();
    Ok(files)
}

/// Builds the `xgettext` command targeting `$podir/plasma_org.kde.plasma.quicksetting.powermenu.pot`.
pub fn build_command(xgettext: &str, podir: &Path, files: &[PathBuf]) -> Command {
    let mut cmd = Command::new(xgettext);
    cmd.args(files);
    cmd.arg("-o");
    cmd.arg(podir.join(POT_FILE_NAME));
    cmd
}

/// Discovers source files in `root` and executes `xgettext` writing into `podir`.
pub fn run_in(root: &Path, podir: &Path, xgettext: &str) -> io::Result<ExitStatus> {
    let files = find_source_files(root)?;
    build_command(xgettext, podir, &files).status()
}

/// Runs message extraction using the `XGETTEXT` and `podir` environment variables in `.`.
pub fn run() -> io::Result<ExitStatus> {
    let xgettext = env::var("XGETTEXT").map_err(|err| {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!("XGETTEXT environment variable is not set: {err}"),
        )
    })?;
    if xgettext.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "XGETTEXT environment variable is empty",
        ));
    }

    let podir = env::var_os("podir").ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "podir environment variable is not set",
        )
    })?;
    if podir.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "podir environment variable is empty",
        ));
    }

    run_in(Path::new("."), Path::new(&podir), &xgettext)
}

/// Entry point mirroring `Messages.sh` execution and exit status propagation.
pub fn main() {
    match run() {
        Ok(status) => {
            if !status.success() {
                process::exit(status.code().unwrap_or(1));
            }
        }
        Err(err) => {
            eprintln!("{err}");
            process::exit(1);
        }
    }
}
