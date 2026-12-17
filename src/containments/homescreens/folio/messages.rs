// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2015 Marco Martin <mart@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later
//
// Port of containments/homescreens/folio/Messages.sh
//
// Original shell script:
//   #! /usr/bin/env bash
//
//   # SPDX-FileCopyrightText: 2015 Marco Martin <mart@kde.org>
//   # SPDX-License-Identifier: GPL-2.0-or-later
//
//   $EXTRACTRC `find . -name \*.rc -o -name \*.ui -o -name \*.kcfg` >> rc.cpp
//   $XGETTEXT `find . -name \*.js -o -name \*.qml -o -name \*.cpp` -o $podir/plasma_applet_org.kde.plasma.mobile.homescreen.folio.pot
//   rm -f rc.cpp
//
// The script first extracts the translatable strings of the KConfigXT / UI
// files (*.rc, *.ui, *.kcfg) with `extractrc` and appends the result to
// `rc.cpp` in the current directory. Afterwards every *.js, *.qml and *.cpp
// file below the current directory (which now includes the freshly written
// `rc.cpp`) is handed to `xgettext`, writing the template to
// $podir/plasma_applet_org.kde.plasma.mobile.homescreen.folio.pot. Finally the
// temporary `rc.cpp` is removed again.

use std::env;
use std::ffi::OsStr;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};

/// Name of the generated gettext template, as used by the original script.
pub const POT_FILE_NAME: &str = "plasma_applet_org.kde.plasma.mobile.homescreen.folio.pot";

/// File extensions picked up by `find . -name \*.js -o -name \*.qml -o -name \*.cpp`.
pub const SOURCE_EXTENSIONS: [&str; 3] = ["js", "qml", "cpp"];

/// File extensions picked up by `find . -name \*.rc -o -name \*.ui -o -name \*.kcfg`.
pub const UI_EXTENSIONS: [&str; 3] = ["rc", "ui", "kcfg"];

/// Temporary file the `extractrc` output is appended to (`>> rc.cpp`).
pub const RC_FILE_NAME: &str = "rc.cpp";

/// Environment variable holding the extractrc executable (defaults to `extractrc`).
const EXTRACTRC_ENV: &str = "EXTRACTRC";

/// Environment variable holding the xgettext executable (defaults to `xgettext`).
const XGETTEXT_ENV: &str = "XGETTEXT";

/// Environment variable holding the directory the template is written to.
const PODIR_ENV: &str = "podir";

fn has_extension(path: &Path, extensions: &[&str]) -> bool {
    match path.extension().and_then(OsStr::to_str) {
        Some(extension) => extensions.iter().any(|candidate| *candidate == extension),
        None => false,
    }
}

fn collect_files(
    dir: &Path,
    relative: &Path,
    extensions: &[&str],
    files: &mut Vec<PathBuf>,
) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let file_type = entry.file_type()?;
        let relative_path = relative.join(entry.file_name());

        if file_type.is_dir() {
            collect_files(&path, &relative_path, extensions, files)?;
        } else if file_type.is_file() && has_extension(&path, extensions) {
            files.push(relative_path);
        }
    }

    Ok(())
}

fn find_files(root: &Path, extensions: &[&str]) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    // `find .` reports paths relative to the search root, prefixed with "./".
    collect_files(root, Path::new("."), extensions, &mut files)?;
    files.sort();
    Ok(files)
}

/// Recursively collect every `*.js`, `*.qml` and `*.cpp` file below `root`.
///
/// Mirrors `find . -name \*.js -o -name \*.qml -o -name \*.cpp`.
pub fn find_source_files(root: &Path) -> io::Result<Vec<PathBuf>> {
    find_files(root, &SOURCE_EXTENSIONS)
}

/// Recursively collect every `*.rc`, `*.ui` and `*.kcfg` file below `root`.
///
/// Mirrors `find . -name \*.rc -o -name \*.ui -o -name \*.kcfg`.
pub fn find_ui_files(root: &Path) -> io::Result<Vec<PathBuf>> {
    find_files(root, &UI_EXTENSIONS)
}

/// Build the `extractrc` invocation for the given UI files.
///
/// Mirrors `$EXTRACTRC <files>`.
pub fn build_extractrc_command(extractrc: &str, files: &[PathBuf]) -> Command {
    let mut command = Command::new(extractrc);

    for file in files {
        command.arg(file);
    }

    command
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

/// Run `extractrc` with `root` as the working directory and append its output
/// to `rc.cpp` inside `root`.
///
/// Mirrors `$EXTRACTRC \`find ...\` >> rc.cpp`. The shell creates the
/// redirection target before executing the command, so `rc.cpp` is created even
/// when `extractrc` cannot be started; a failing `extractrc` does not abort the
/// script either.
pub fn run_extractrc_in(root: &Path, extractrc: &str) -> io::Result<()> {
    let files = find_ui_files(root)?;
    // Shell output redirection opens/creates rc.cpp before starting extractrc.
    let mut rc_file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(root.join(RC_FILE_NAME))?;

    let mut command = build_extractrc_command(extractrc, &files);
    command.current_dir(root);

    match command.output() {
        Ok(output) => {
            rc_file.write_all(&output.stdout)?;
            io::stderr().write_all(&output.stderr)?;
        }
        Err(error) => {
            writeln!(io::stderr(), "{extractrc}: {error}")?;
        }
    }

    Ok(())
}

/// Run the extraction with `root` as the working directory.
///
/// Mirrors the three commands of the script: `extractrc` into `rc.cpp`,
/// `xgettext` over all sources (including the generated `rc.cpp`) and the final
/// `rm -f rc.cpp`.
pub fn run_in(
    root: &Path,
    podir: &Path,
    extractrc: &str,
    xgettext: &str,
) -> io::Result<ExitStatus> {
    run_extractrc_in(root, extractrc)?;

    let files = find_source_files(root)?;
    let mut command = build_command(xgettext, podir, &files);
    command.current_dir(root);
    let status = command.status();

    // `rm -f rc.cpp` runs unconditionally in the script.
    let _ = fs::remove_file(root.join(RC_FILE_NAME));

    status
}

/// Run the extraction for the current directory, honouring `$EXTRACTRC`,
/// `$XGETTEXT` and `$podir`.
pub fn run() -> io::Result<ExitStatus> {
    let root = env::current_dir()?;
    let extractrc = env::var(EXTRACTRC_ENV).unwrap_or_else(|_| String::from("extractrc"));
    let xgettext = env::var(XGETTEXT_ENV).unwrap_or_else(|_| String::from("xgettext"));
    let podir = match env::var_os(PODIR_ENV) {
        Some(value) => PathBuf::from(value),
        None => PathBuf::from("."),
    };

    run_in(&root, &podir, &extractrc, &xgettext)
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