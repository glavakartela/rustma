// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2022 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{self, Command, ExitStatus};

/// Output `.pot` file name for the screenrotation quicksetting translation catalog.
pub const POT_FILE_NAME: &str = "plasma_org.kde.plasma.quicksetting.screenrotation.pot";

/// Source file extensions matched by `find`.
pub const SOURCE_EXTENSIONS: [&str; 3] = ["js", "qml", "cpp"];

fn matches_source_extension(path: &Path) -> bool {
    let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    SOURCE_EXTENSIONS.iter().any(|ext| {
        file_name
            .strip_suffix(ext)
            .is_some_and(|prefix| prefix.ends_with('.'))
    })
}

fn collect_source_files(dir: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            collect_source_files(&path, files)?;
        } else if matches_source_extension(&path) {
            files.push(path);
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

/// Builds the `xgettext` command targeting `$podir/plasma_org.kde.plasma.quicksetting.screenrotation.pot`.
pub fn build_command(xgettext: &str, podir: &Path, files: &[PathBuf]) -> Command {
    let mut parts = xgettext.split_whitespace();
    let program = parts.next().filter(|s| !s.is_empty()).unwrap_or("xgettext");
    let mut cmd = Command::new(program);
    cmd.args(parts);
    cmd.args(files);
    cmd.arg("-o");
    cmd.arg(podir.join(POT_FILE_NAME));
    cmd
}

/// Finds source files under `root` and runs `xgettext` outputting into `podir`.
pub fn run_in(root: &Path, podir: &Path, xgettext: &str) -> io::Result<ExitStatus> {
    let files = find_source_files(root)?;
    let mut cmd = build_command(xgettext, podir, &files);
    cmd.status()
}

/// Runs message extraction in `.` using the `XGETTEXT` and `podir` environment variables.
pub fn run() -> io::Result<ExitStatus> {
    let xgettext = env::var("XGETTEXT")
        .ok()
        .filter(|value| !value.trim().is_empty())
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

/// Entry point mirroring `Messages.sh` process exit behavior.
pub fn main() {
    match run() {
        Ok(status) => {
            if !status.success() {
                process::exit(status.code().unwrap_or(1));
            }
        }
        Err(err) => {
            eprintln!("Messages.sh error: {err}");
            process::exit(1);
        }
    }
}
