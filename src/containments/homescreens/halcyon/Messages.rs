// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2022 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later
//
// Rust port of containments/homescreens/halcyon/Messages.sh:
//
//   $EXTRACTRC `find . -name \*.rc -o -name \*.ui -o -name \*.kcfg` >> rc.cpp
//   $XGETTEXT `find . -name \*.js -o -name \*.qml -o -name \*.cpp` -o $podir/plasma_applet_org.kde.plasma.mobile.homescreen.halcyon.pot
//   rm -f rc.cpp

use std::env;
use std::ffi::OsStr;
use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};

/// Name of the translation catalogue produced by this script.
pub const POT_FILE_NAME: &str = "plasma_applet_org.kde.plasma.mobile.homescreen.halcyon.pot";

/// Extensions collected by the `$XGETTEXT` `find` invocation.
pub const SOURCE_EXTENSIONS: [&str; 3] = ["js", "qml", "cpp"];

/// Extensions collected by the `$EXTRACTRC` `find` invocation.
pub const RESOURCE_EXTENSIONS: [&str; 3] = ["rc", "ui", "kcfg"];

/// File that `$EXTRACTRC` output is appended to (and removed at the end).
pub const RESOURCE_OUTPUT: &str = "rc.cpp";

/// Recursively collect files below `root` whose extension is in `extensions`.
///
/// Paths are returned the way `find .` prints them, i.e. prefixed with `./`,
/// so the arguments handed to the external tools match the shell script.
fn find_files(root: &Path, extensions: &[&str]) -> io::Result<Vec<PathBuf>> {
    fn visit(
        directory: &Path,
        base: &Path,
        extensions: &[&str],
        files: &mut Vec<PathBuf>,
    ) -> io::Result<()> {
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            let path = entry.path();
            let file_type = entry.file_type()?;

            if file_type.is_dir() {
                visit(&path, base, extensions, files)?;
            } else if path
                .extension()
                .and_then(OsStr::to_str)
                .is_some_and(|extension| extensions.contains(&extension))
            {
                let relative = path
                    .strip_prefix(base)
                    .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;
                files.push(Path::new(".").join(relative));
            }
        }
        Ok(())
    }

    let mut files = Vec::new();
    visit(root, root, extensions, &mut files)?;
    Ok(files)
}

/// `find . -name \*.js -o -name \*.qml -o -name \*.cpp`
pub fn find_source_files(root: &Path) -> io::Result<Vec<PathBuf>> {
    find_files(root, &SOURCE_EXTENSIONS)
}

/// `find . -name \*.rc -o -name \*.ui -o -name \*.kcfg`
pub fn find_resource_files(root: &Path) -> io::Result<Vec<PathBuf>> {
    find_files(root, &RESOURCE_EXTENSIONS)
}

/// Build the `$EXTRACTRC <files>` invocation.
pub fn build_extractrc_command(extractrc: &str, files: &[PathBuf]) -> Command {
    let mut command = Command::new(extractrc);
    command.args(files);
    command
}

/// Build the `$XGETTEXT <files> -o $podir/<pot>` invocation.
pub fn build_command(xgettext: &str, podir: &Path, files: &[PathBuf]) -> Command {
    let mut command = Command::new(xgettext);
    command.args(files).arg("-o").arg(podir.join(POT_FILE_NAME));
    command
}

/// Run `$EXTRACTRC ... >> rc.cpp` inside `root`.
///
/// The shell script does not quote `$EXTRACTRC`; when the variable is unset the
/// shell would try to execute the first found file. That is not a meaningful
/// behaviour to reproduce, so an unset/empty value simply skips the step.
fn extract_resources(root: &Path, extractrc: &str) -> io::Result<()> {
    if extractrc.is_empty() {
        return Ok(());
    }

    let files = find_resource_files(root)?;
    let output = OpenOptions::new()
        .create(true)
        .append(true)
        .open(root.join(RESOURCE_OUTPUT))?;

    build_extractrc_command(extractrc, &files)
        .current_dir(root)
        .stdout(Stdio::from(output))
        .status()?;

    Ok(())
}

/// Run the Halcyon translation extraction from `root`.
///
/// `rc.cpp` is written before the `.cpp` scan, exactly like the shell script's
/// command-substitution order, so it is picked up by `$XGETTEXT`.
pub fn run_in(
    root: &Path,
    podir: &Path,
    extractrc: &str,
    xgettext: &str,
) -> io::Result<ExitStatus> {
    extract_resources(root, extractrc)?;

    let files = find_source_files(root)?;
    if !xgettext.is_empty() {
        build_command(xgettext, podir, &files)
            .current_dir(root)
            .status()?;
    }

    // Messages.sh ends with `rm -f rc.cpp`, so the script's exit status is that
    // of the cleanup command rather than of xgettext.
    Command::new("rm")
        .arg("-f")
        .arg(RESOURCE_OUTPUT)
        .current_dir(root)
        .status()
}

/// Run the extraction in the current directory using `$EXTRACTRC`, `$XGETTEXT`
/// and `$podir`, mirroring how the script is invoked by the build system.
pub fn run() -> io::Result<ExitStatus> {
    let podir = env::var_os("podir").map(PathBuf::from).unwrap_or_default();
    let extractrc = env::var("EXTRACTRC").unwrap_or_default();
    let xgettext = env::var("XGETTEXT").unwrap_or_default();
    run_in(Path::new("."), &podir, &extractrc, &xgettext)
}

pub fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
    }
}
