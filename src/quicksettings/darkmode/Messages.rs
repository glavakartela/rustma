// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2026 Florian RICHER <florian.richer@protonmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::env;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};

pub const POT_FILE_NAME: &str = "plasma_org.kde.plasma.quicksetting.darkmode.pot";
pub const SOURCE_EXTENSIONS: [&str; 3] = ["js", "qml", "cpp"];

pub fn find_source_files(root: &Path) -> io::Result<Vec<PathBuf>> {
    fn visit(directory: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            let path = entry.path();
            let file_type = entry.file_type()?;

            if has_source_extension(&entry.file_name()) {
                files.push(path.clone());
            }

            if file_type.is_dir() {
                visit(&path, files)?;
            }
        }

        Ok(())
    }

    fn has_source_extension(name: &OsStr) -> bool {
        let name = name.to_string_lossy();
        SOURCE_EXTENSIONS
            .iter()
            .any(|extension| name.ends_with(&format!(".{extension}")))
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
    let files = find_source_files(root)?;
    build_command(xgettext, podir, &files)
        .current_dir(root)
        .status()
}

pub fn run() -> io::Result<ExitStatus> {
    let xgettext = env::var("XGETTEXT").unwrap_or_default();
    let podir = PathBuf::from(env::var_os("podir").unwrap_or_default());
    run_in(Path::new("."), &podir, &xgettext)
}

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
