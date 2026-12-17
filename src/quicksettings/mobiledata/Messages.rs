// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2022 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{self, Command, ExitStatus};

/// Output translation template filename produced for the mobile data quick setting.
pub const POT_FILE_NAME: &str = "plasma_org.kde.plasma.quicksetting.mobiledata.pot";

/// Source file extensions scanned for translatable strings (`*.js`, `*.qml`, `*.cpp`).
pub const SOURCE_EXTENSIONS: [&str; 3] = ["js", "qml", "cpp"];

fn collect_source_files(dir: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    let mut entries = fs::read_dir(dir)?.collect::<io::Result<Vec<_>>>()?;
    entries.sort_by_key(|entry| entry.path());

    for entry in entries {
        let path = entry.path();
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            collect_source_files(&path, out)?;
        } else if file_type.is_file() || (file_type.is_symlink() && path.is_file()) {
            if let Some(ext) = path.extension().and_then(|ext| ext.to_str()) {
                if SOURCE_EXTENSIONS.contains(&ext) {
                    out.push(path);
                }
            }
        }
    }
    Ok(())
}

/// Recursively collects `.js`, `.qml`, and `.cpp` files under `root`.
pub fn find_source_files(root: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    collect_source_files(root, &mut files)?;
    Ok(files)
}

/// Builds the `$XGETTEXT <files...> -o $podir/plasma_org.kde.plasma.quicksetting.mobiledata.pot` command.
pub fn build_command(xgettext: &str, podir: &Path, files: &[PathBuf]) -> Command {
    let mut cmd = Command::new(xgettext);
    cmd.args(files);
    cmd.arg("-o").arg(podir.join(POT_FILE_NAME));
    cmd
}

/// Finds translatable source files under `root` and executes `xgettext` writing into `podir`.
pub fn run_in(root: &Path, podir: &Path, xgettext: &str) -> io::Result<ExitStatus> {
    let files = find_source_files(root)?;
    let mut cmd = build_command(xgettext, podir, &files);
    cmd.status()
}

/// Runs message extraction in the current directory using `XGETTEXT` and `podir` environment variables.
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
                io::ErrorKind::InvalidInput,
                "podir environment variable is not set",
            )
        })?;
    run_in(Path::new("."), &podir, &xgettext)
}

/// Entry point mirroring `Messages.sh` execution and exit status propagation.
pub fn main() {
    match run() {
        Ok(status) if status.success() => {}
        Ok(status) => {
            process::exit(status.code().unwrap_or(1));
        }
        Err(err) => {
            eprintln!("Messages failed: {err}");
            process::exit(1);
        }
    }
}
