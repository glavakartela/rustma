// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2023 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later
//
// Port of lookandfeel/Messages.sh
//
// Original shell script:
//   #! /usr/bin/env bash
//   $XGETTEXT `find . -name \*.js -o -name \*.qml -o -name \*.cpp` -o $podir/plasma_lookandfeel_org.kde.breeze.mobile.pot

use std::env;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};

/// Name of the generated gettext template, as used by the original script.
pub const POT_FILE_NAME: &str = "plasma_lookandfeel_org.kde.breeze.mobile.pot";

/// File extensions picked up by `find . -name \*.js -o -name \*.qml -o -name \*.cpp`.
pub const SOURCE_EXTENSIONS: [&str; 3] = ["js", "qml", "cpp"];

/// Environment variable holding the xgettext executable (defaults to `xgettext`).
const XGETTEXT_ENV: &str = "XGETTEXT";

/// Environment variable holding the directory the template is written to.
const PODIR_ENV: &str = "podir";

fn has_source_extension(path: &Path) -> bool {
    match path.extension().and_then(OsStr::to_str) {
        Some(extension) => SOURCE_EXTENSIONS.contains(&extension),
        None => false,
    }
}

fn collect_source_files(dir: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let file_type = entry.file_type()?;

        if file_type.is_dir() {
            collect_source_files(&path, files)?;
        }

        if has_source_extension(&path) {
            files.push(path);
        }
    }

    Ok(())
}

/// Recursively collect every `*.js`, `*.qml` and `*.cpp` path below `root`.
///
/// Mirrors `find . -name \*.js -o -name \*.qml -o -name \*.cpp`.
pub fn find_source_files(root: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    collect_source_files(root, &mut files)?;
    files.sort();
    Ok(files)
}

/// Build the xgettext invocation for the given source paths.
///
/// Mirrors `$XGETTEXT <files> -o $podir/<POT_FILE_NAME>`.
pub fn build_command(xgettext: &str, podir: &Path, files: &[PathBuf]) -> Command {
    let mut words = xgettext.split_whitespace();
    let mut command = Command::new(words.next().unwrap_or(xgettext));
    command.args(words);

    for file in files {
        command.arg(file);
    }

    command.arg("-o").arg(podir.join(POT_FILE_NAME));
    command
}

/// Run the extraction with `root` as the working directory.
pub fn run_in(root: &Path, podir: &Path, xgettext: &str) -> io::Result<ExitStatus> {
    let files = find_source_files(root)?;
    let relative_files: Vec<PathBuf> = files
        .iter()
        .map(|file| file.strip_prefix(root).unwrap_or(file).to_path_buf())
        .collect();
    let mut command = build_command(xgettext, podir, &relative_files);
    command.current_dir(root);
    command.status()
}

/// Run the extraction for the current directory, honouring `$XGETTEXT` and `$podir`.
pub fn run() -> io::Result<ExitStatus> {
    let root = env::current_dir()?;
    let xgettext = env::var(XGETTEXT_ENV)
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| String::from("xgettext"));
    let podir = match env::var_os(PODIR_ENV) {
        Some(value) if !value.is_empty() => PathBuf::from(value),
        _ => PathBuf::from("."),
    };

    run_in(&root, &podir, &xgettext)
}

/// Entry point equivalent to executing `lookandfeel/Messages.sh`.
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
