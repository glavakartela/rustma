// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2022 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later
//
// Port of quicksettings/caffeine/Messages.sh
//
// Original shell script:
//   #! /usr/bin/env bash
//   $XGETTEXT `find . -name \*.js -o -name \*.qml -o -name \*.cpp` \
//       -o $podir/plasma_org.kde.plasma.quicksetting.caffeine.pot

use std::env;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};

/// Name of the generated gettext template, as used by the original script.
pub const POT_FILE_NAME: &str = "plasma_org.kde.plasma.quicksetting.caffeine.pot";

/// File extensions picked up by `find . -name \*.js -o -name \*.qml -o -name \*.cpp`.
pub const SOURCE_EXTENSIONS: [&str; 3] = ["js", "qml", "cpp"];

const XGETTEXT_ENV: &str = "XGETTEXT";
const PODIR_ENV: &str = "podir";

fn has_source_extension(path: &Path) -> bool {
    match path.extension().and_then(OsStr::to_str) {
        Some(extension) => SOURCE_EXTENSIONS
            .iter()
            .any(|candidate| candidate.eq_ignore_ascii_case(extension)),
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
        } else if file_type.is_file() && has_source_extension(&path) {
            files.push(path);
        }
    }

    Ok(())
}

/// Recursively collect every `*.js`, `*.qml` and `*.cpp` file below `root`.
///
/// Mirrors `find . -name \*.js -o -name \*.qml -o -name \*.cpp`.
pub fn find_source_files(root: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    collect_source_files(root, &mut files)?;
    files.sort();
    Ok(files)
}

/// Build the xgettext invocation for the given source files.
///
/// Mirrors `$XGETTEXT <files> -o $podir/<POT_FILE_NAME>`.
pub fn build_command(xgettext: &str, podir: &Path, files: &[PathBuf]) -> Command {
    let mut command = Command::new(xgettext);

    for file in files {
        command.arg(file);
    }

    command.arg("-o").arg(podir.join(POT_FILE_NAME));
    command
}

/// Run the extraction with `root` as the working directory.
pub fn run_in(root: &Path, podir: &Path, xgettext: &str) -> io::Result<ExitStatus> {
    let files = find_source_files(root)?;
    let mut command = build_command(xgettext, podir, &files);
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
    let podir = env::var_os(PODIR_ENV)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));

    run_in(&root, &podir, &xgettext)
}

/// Entry point equivalent to executing `Messages.sh`.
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
