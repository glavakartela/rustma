// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};

pub const POT_FILE_NAME: &str = "plasma_org.kde.plasma.quicksetting.autohidepanels.pot";
pub const SOURCE_EXTENSIONS: [&str; 3] = ["js", "qml", "cpp"];

/// Recursively collect the same source-file extensions as the original `find`.
pub fn find_source_files(root: &Path) -> io::Result<Vec<PathBuf>> {
    fn visit(root: &Path, directory: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
        for entry in std::fs::read_dir(directory)? {
            let entry = entry?;
            let path = entry.path();
            let file_type = entry.file_type()?;

            if file_type.is_dir() {
                visit(root, &path, files)?;
            } else if file_type.is_file()
                && path
                    .extension()
                    .and_then(OsStr::to_str)
                    .is_some_and(|extension| SOURCE_EXTENSIONS.contains(&extension))
            {
                let relative = path.strip_prefix(root).unwrap_or(path.as_path());
                files.push(PathBuf::from(".").join(relative));
            }
        }
        Ok(())
    }

    let mut files = Vec::new();
    visit(root, root, &mut files)?;
    Ok(files)
}

/// Build the `xgettext` command used by the shell module.
pub fn build_command(xgettext: &str, podir: &Path, files: &[PathBuf]) -> Command {
    let mut command = Command::new(xgettext);
    command.arg("-o").arg(podir.join(POT_FILE_NAME));
    command.args(files);
    command
}

/// Run extraction with `root` as the script's working directory.
pub fn run_in(root: &Path, podir: &Path, xgettext: &str) -> io::Result<ExitStatus> {
    let files = find_source_files(root)?;
    build_command(xgettext, podir, &files)
        .current_dir(root)
        .status()
}

/// Run using the `XGETTEXT` and `podir` environment variables.
pub fn run() -> io::Result<ExitStatus> {
    let root = std::env::current_dir()?;
    let xgettext = std::env::var("XGETTEXT").map_err(|error| {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!("XGETTEXT is not set: {error}"),
        )
    })?;
    let podir = std::env::var_os("podir")
        .map(PathBuf::from)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "podir is not set"))?;
    run_in(&root, &podir, &xgettext)
}

pub fn main() {
    match run() {
        Ok(status) => {
            if !status.success() {
                std::process::exit(status.code().unwrap_or(1));
            }
        }
        Err(error) => {
            eprintln!("Messages.sh: {error}");
            std::process::exit(1);
        }
    }
}
