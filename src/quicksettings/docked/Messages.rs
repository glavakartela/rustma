// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2023 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{self, Command, ExitStatus};

pub const POT_FILE_NAME: &str = "plasma_org.kde.plasma.quicksetting.docked.pot";
pub const SOURCE_EXTENSIONS: [&str; 3] = ["js", "qml", "cpp"];

fn collect_source_files(dir: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let file_type = entry.file_type()?;

        if file_type.is_dir() {
            collect_source_files(&path, files)?;
        } else if file_type.is_file() || (file_type.is_symlink() && path.is_file()) {
            let matches_ext = path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| SOURCE_EXTENSIONS.contains(&ext));
            if matches_ext {
                files.push(path);
            }
        }
    }
    Ok(())
}

pub fn find_source_files(root: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    collect_source_files(root, &mut files)?;
    files.sort();
    Ok(files)
}

pub fn build_command(xgettext: &str, podir: &Path, files: &[PathBuf]) -> Command {
    let mut cmd = Command::new(xgettext);
    cmd.args(files);
    cmd.arg("-o");
    cmd.arg(podir.join(POT_FILE_NAME));
    cmd
}

pub fn run_in(root: &Path, podir: &Path, xgettext: &str) -> io::Result<ExitStatus> {
    let files = find_source_files(root)?;
    let mut cmd = build_command(xgettext, podir, &files);
    cmd.status()
}

pub fn run() -> io::Result<ExitStatus> {
    let xgettext = env::var("XGETTEXT")
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "xgettext".to_string());

    let podir = env::var_os("podir")
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "environment variable 'podir' is not set",
            )
        })?;

    run_in(Path::new("."), Path::new(&podir), &xgettext)
}

pub fn main() {
    match run() {
        Ok(status) => {
            if !status.success() {
                process::exit(status.code().unwrap_or(1));
            }
        }
        Err(err) => {
            eprintln!("Failed to extract messages: {err}");
            process::exit(1);
        }
    }
}
