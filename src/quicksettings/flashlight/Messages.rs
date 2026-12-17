// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::env;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};

pub const POT_FILE_NAME: &str = "plasma_org.kde.plasma.quicksetting.flashlight.pot";
pub const SOURCE_EXTENSIONS: [&str; 3] = ["js", "qml", "cpp"];

fn collect_source_files(directory: &Path, root: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in std::fs::read_dir(directory)? {
        let entry = entry?;
        let path = entry.path();
        let file_name = entry.file_name();

        // `find -name` matches directory and symbolic-link names too.
        if file_name
            .to_string_lossy()
            .rsplit_once('.')
            .is_some_and(|(_, extension)| SOURCE_EXTENSIONS.contains(&extension))
        {
            let relative = path
                .strip_prefix(root)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
            files.push(Path::new(".").join(relative));
        }

        if entry.file_type()?.is_dir() {
            collect_source_files(&path, root, files)?;
        }
    }
    Ok(())
}

/// Collects files whose names match the source script's `find . -name` patterns.
pub fn find_source_files(root: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    collect_source_files(root, root, &mut files)?;
    Ok(files)
}

/// Builds the xgettext command used by quicksettings/flashlight/Messages.sh.
pub fn build_command(xgettext: &str, podir: &Path, files: &[PathBuf]) -> Command {
    let mut words = xgettext.split_whitespace();
    let program = words.next().unwrap_or(xgettext);
    let mut command = Command::new(program);
    command.args(words);
    command.args(files);
    command.arg("-o").arg(podir.join(POT_FILE_NAME));
    command
}

/// Runs translation extraction with `root` as the working directory.
pub fn run_in(root: &Path, podir: &Path, xgettext: &str) -> io::Result<ExitStatus> {
    let files = find_source_files(root)?;
    build_command(xgettext, podir, &files)
        .current_dir(root)
        .status()
}

/// Runs extraction using the XGETTEXT and podir environment variables.
pub fn run() -> io::Result<ExitStatus> {
    let xgettext = env::var("XGETTEXT").map_err(|error| {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!("XGETTEXT is not set: {error}"),
        )
    })?;
    let podir = env::var_os("podir")
        .map(PathBuf::from)
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "podir is not set"))?;
    run_in(Path::new("."), &podir, &xgettext)
}

/// Entry-point-compatible wrapper for the source script.
pub fn main() {
    match run() {
        Ok(status) if status.success() => {}
        Ok(status) => std::process::exit(status.code().unwrap_or(1)),
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    }
}
