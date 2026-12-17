// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2022 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{self, Command, ExitStatus};

/// Output translation template filename produced by `xgettext`.
pub const POT_FILE_NAME: &str = "plasma_org.kde.plasma.quicksetting.wifi.pot";

/// Source file extensions scanned by the original `find` expression.
pub const SOURCE_EXTENSIONS: [&str; 3] = ["js", "qml", "cpp"];

fn has_source_extension(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    SOURCE_EXTENSIONS.contains(&ext)
}

fn collect_source_files(dir: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let file_type = entry.file_type()?;

        if file_type.is_dir() {
            collect_source_files(&path, out)?;
        } else if file_type.is_file() && has_source_extension(&path) {
            out.push(path);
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

/// Builds the `xgettext` command targeting `<podir>/plasma_org.kde.plasma.quicksetting.wifi.pot`.
pub fn build_command(xgettext: &str, podir: &Path, files: &[PathBuf]) -> Command {
    let mut cmd = Command::new(xgettext);
    cmd.args(files);
    cmd.arg("-o").arg(podir.join(POT_FILE_NAME));
    cmd
}

/// Extracts translatable messages from `root` into `podir` using `xgettext`.
pub fn run_in(root: &Path, podir: &Path, xgettext: &str) -> io::Result<ExitStatus> {
    let found = find_source_files(root)?;
    let relative_files: Vec<PathBuf> = found
        .into_iter()
        .map(|path| match path.strip_prefix(root) {
            Ok(rel) => Path::new(".").join(rel),
            Err(_) => path,
        })
        .collect();

    let resolved_podir = if podir.is_relative() {
        env::current_dir()?.join(podir)
    } else {
        podir.to_path_buf()
    };

    let mut cmd = build_command(xgettext, &resolved_podir, &relative_files);
    cmd.current_dir(root);
    cmd.status()
}

/// Runs message extraction in the current working directory using `XGETTEXT` and `podir`.
pub fn run() -> io::Result<ExitStatus> {
    let xgettext = env::var("XGETTEXT")
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "xgettext".to_string());

    // NOTE(port): Require an explicit non-empty `podir` instead of expanding an unset variable to `/`.
    let podir = env::var_os("podir")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "podir environment variable is not set",
            )
        })?;

    run_in(Path::new("."), &podir, &xgettext)
}

/// Entry point mirroring `Messages.sh` execution.
pub fn main() {
    match run() {
        Ok(status) => {
            if !status.success() {
                process::exit(status.code().unwrap_or(1));
            }
        }
        Err(err) => {
            eprintln!("Messages extraction failed: {err}");
            process::exit(1);
        }
    }
}
