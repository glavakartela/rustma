// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2022 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Port of `quicksettings/settingsapp/Messages.sh`.

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};

/// Output translation template filename produced by `xgettext`.
pub const POT_FILE_NAME: &str = "plasma_org.kde.plasma.quicksetting.settingsapp.pot";

/// Source file extensions matched by the original `find` invocation (`*.js`, `*.qml`, `*.cpp`).
pub const SOURCE_EXTENSIONS: [&str; 3] = ["js", "qml", "cpp"];

/// Recursively collects all source files under `root` matching [`SOURCE_EXTENSIONS`],
/// preserving `find . -name \*.js -o -name \*.qml -o -name \*.cpp`.
pub fn find_source_files(root: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    collect_source_files(root, &mut files)?;
    files.sort();
    Ok(files)
}

fn collect_source_files(dir: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            collect_source_files(&path, out)?;
        } else if matches_source_extension(&path) {
            out.push(path);
        }
    }
    Ok(())
}

fn matches_source_extension(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.rsplit_once('.'))
        .map_or(false, |(_, ext)| SOURCE_EXTENSIONS.contains(&ext))
}

/// Builds the `$XGETTEXT <files...> -o $podir/plasma_org.kde.plasma.quicksetting.settingsapp.pot` command.
pub fn build_command(xgettext: &str, podir: &Path, files: &[PathBuf]) -> Command {
    let mut cmd = Command::new(xgettext);
    cmd.args(files);
    cmd.arg("-o");
    cmd.arg(podir.join(POT_FILE_NAME));
    cmd
}

/// Finds matching source files under `root` and runs `xgettext` writing to `podir`.
pub fn run_in(root: &Path, podir: &Path, xgettext: &str) -> io::Result<ExitStatus> {
    let files = find_source_files(root)?;
    build_command(xgettext, podir, &files).status()
}

/// Runs message extraction in `.` using the `XGETTEXT` and `podir` environment variables.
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
                "environment variable `podir` is not set",
            )
        })?;
    run_in(Path::new("."), &podir, &xgettext)
}

/// Entry point mirroring `quicksettings/settingsapp/Messages.sh`.
pub fn main() {
    match run() {
        Ok(status) => {
            if !status.success() {
                std::process::exit(status.code().unwrap_or(1));
            }
        }
        Err(err) => {
            eprintln!("Messages extraction failed: {err}");
            std::process::exit(1);
        }
    }
}
