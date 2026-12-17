// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::env;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};

pub const POT_FILE_NAME: &str = "plasma_org.kde.plasma.quicksetting.donotdisturb.pot";
pub const SOURCE_EXTENSIONS: [&str; 3] = ["js", "qml", "cpp"];

fn matches_source_name(name: &OsStr) -> bool {
    let Some(name) = name.to_str() else {
        return false;
    };

    SOURCE_EXTENSIONS.iter().any(|extension| {
        name.strip_suffix(extension)
            .is_some_and(|prefix| prefix.ends_with('.'))
    })
}

fn collect_source_files(
    root: &Path,
    relative_directory: &Path,
    files: &mut Vec<PathBuf>,
) -> io::Result<()> {
    for entry in fs::read_dir(root.join(relative_directory))? {
        let entry = entry?;
        let name = entry.file_name();
        let relative_path = relative_directory.join(&name);

        if matches_source_name(&name) {
            files.push(Path::new(".").join(&relative_path));
        }

        if entry.file_type()?.is_dir() {
            collect_source_files(root, &relative_path, files)?;
        }
    }

    Ok(())
}

/// Finds JavaScript, QML, and C++ files matching the source script's `find` command.
pub fn find_source_files(root: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    collect_source_files(root, Path::new(""), &mut files)?;
    Ok(files)
}

/// Builds the `xgettext` command for the Do Not Disturb quick setting.
pub fn build_command(xgettext: &str, podir: &Path, files: &[PathBuf]) -> Command {
    let mut command = Command::new(xgettext);
    command.args(files);
    command.arg("-o").arg(podir.join(POT_FILE_NAME));
    command
}

/// Runs translation extraction in `root`, writing the POT file into `podir`.
pub fn run_in(root: &Path, podir: &Path, xgettext: &str) -> io::Result<ExitStatus> {
    let files = find_source_files(root)?;
    build_command(xgettext, podir, &files)
        .current_dir(root)
        .status()
}

/// Runs extraction using the `podir` and `XGETTEXT` environment variables.
pub fn run() -> io::Result<ExitStatus> {
    let podir = env::var_os("podir").map(PathBuf::from).unwrap_or_default();
    let xgettext = env::var("XGETTEXT").map_err(|error| {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!("XGETTEXT environment variable is unavailable: {error}"),
        )
    })?;
    let root = env::current_dir()?;
    run_in(&root, &podir, &xgettext)
}

/// Entry-point wrapper matching the original `Messages.sh` exit behavior.
pub fn main() {
    match run() {
        Ok(status) => {
            if !status.success() {
                std::process::exit(status.code().unwrap_or(1));
            }
        }
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    }
}
