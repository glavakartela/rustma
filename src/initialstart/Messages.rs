// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2023 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};

pub const POT_FILE_NAME: &str = "plasma_org.kde.plasma.mobileinitialstart.pot";
pub const SOURCE_EXTENSIONS: [&str; 3] = ["js", "qml", "cpp"];

pub fn find_source_files(root: &Path) -> io::Result<Vec<PathBuf>> {
    fn visit(directory: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
        for entry in std::fs::read_dir(directory)? {
            let entry = entry?;
            let path = entry.path();
            let name = entry.file_name();
            let name = name.to_string_lossy();

            // `find -name` matches directory names too, so add a match before
            // recursing into directories.
            if SOURCE_EXTENSIONS
                .iter()
                .any(|extension| name.ends_with(&format!(".{extension}")))
            {
                files.push(path.clone());
            }

            // Like find's default behavior, do not follow symlinked directories.
            if entry.file_type()?.is_dir() {
                visit(&path, files)?;
            }
        }

        Ok(())
    }

    let mut files = Vec::new();
    visit(root, &mut files)?;
    Ok(files)
}

pub fn build_command(xgettext: &str, podir: &Path, files: &[PathBuf]) -> Command {
    let mut command = Command::new(xgettext);
    command.args(files);
    command.arg("-o").arg(podir.join(POT_FILE_NAME));
    command
}

pub fn run_in(root: &Path, podir: &Path, xgettext: &str) -> io::Result<ExitStatus> {
    let root = root.canonicalize()?;
    let files = find_source_files(&root)?;

    build_command(xgettext, podir, &files)
        .current_dir(root)
        .status()
}

pub fn run() -> io::Result<ExitStatus> {
    let xgettext = std::env::var("XGETTEXT").map_err(|error| {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!("XGETTEXT environment variable is unavailable: {error}"),
        )
    })?;
    let podir = std::env::var_os("podir")
        .map(PathBuf::from)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "podir environment variable is unavailable",
            )
        })?;

    run_in(Path::new("."), &podir, &xgettext)
}

pub fn main() {
    match run() {
        Ok(status) => std::process::exit(status.code().unwrap_or(1)),
        Err(error) => {
            eprintln!("initialstart Messages.sh: {error}");
            std::process::exit(1);
        }
    }
}
