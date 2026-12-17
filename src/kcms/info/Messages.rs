// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2019 Jonah Brüchert <jbb@kaidan.im>
// SPDX-License-Identifier: GPL-2.0-only OR GPL-3.0-only OR LicenseRef-KDE-Accepted-GPL
//
// Port of kcms/info/Messages.sh

use std::env;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};

/// Output gettext template filename (`$podir/kcm_mobile_info.pot`).
pub const POT_FILE_NAME: &str = "kcm_mobile_info.pot";

/// File extensions matched by `find . -name \*.cpp -o -name \*.h -o -name \*.qml`.
pub const SOURCE_EXTENSIONS: [&str; 3] = ["cpp", "h", "qml"];

const XGETTEXT_ENV: &str = "XGETTEXT";
const PODIR_ENV: &str = "podir";
const DEFAULT_XGETTEXT: &str = "xgettext";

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

        // Match `find`'s default behavior of not descending into symlinked directories.
        if file_type.is_dir() {
            collect_source_files(&path, files)?;
        } else if has_source_extension(&path) {
            files.push(path);
        }
    }

    Ok(())
}

/// Recursively collects all `*.cpp`, `*.h`, and `*.qml` files under `root`.
pub fn find_source_files(root: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    collect_source_files(root, &mut files)?;
    files.sort();
    Ok(files)
}

/// Builds the `$XGETTEXT <files> -o $podir/kcm_mobile_info.pot` command.
pub fn build_command(xgettext: &str, podir: &Path, files: &[PathBuf]) -> Command {
    let mut command = Command::new(xgettext);
    command.args(files);
    command.arg("-o").arg(podir.join(POT_FILE_NAME));
    command
}

fn to_root_relative(files: &[PathBuf], root: &Path) -> Vec<PathBuf> {
    files
        .iter()
        .map(|file| match file.strip_prefix(root) {
            Ok(rel) => Path::new(".").join(rel),
            Err(_) => file.clone(),
        })
        .collect()
}

/// Runs message extraction in `root`, writing `<podir>/kcm_mobile_info.pot`.
pub fn run_in(root: &Path, podir: &Path, xgettext: &str) -> io::Result<ExitStatus> {
    let files = find_source_files(root)?;
    let relative_files = to_root_relative(&files, root);
    let mut command = build_command(xgettext, podir, &relative_files);
    command.current_dir(root);
    command.status()
}

/// Runs message extraction in the current working directory using `$XGETTEXT` and `$podir`.
pub fn run() -> io::Result<ExitStatus> {
    let root = env::current_dir()?;
    let xgettext = match env::var(XGETTEXT_ENV) {
        Ok(value) if !value.is_empty() => value,
        _ => String::from(DEFAULT_XGETTEXT),
    };
    let podir = match env::var_os(PODIR_ENV) {
        Some(value) if !value.is_empty() => PathBuf::from(value),
        _ => PathBuf::from("."),
    };

    run_in(&root, &podir, &xgettext)
}

/// Entry point equivalent to executing `kcms/info/Messages.sh`.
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        env::temp_dir().join(format!("{label}-{}-{nanos}", std::process::id()))
    }

    fn touch(path: &Path) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, b"").unwrap();
    }

    #[test]
    fn finds_cpp_h_and_qml_files_only() {
        let root = unique_temp_dir("kcm-mobile-info-messages");
        touch(&root.join("info.cpp"));
        touch(&root.join("info.h"));
        touch(&root.join("ui/main.qml"));
        touch(&root.join("ui/helper.js"));
        touch(&root.join("CMakeLists.txt"));

        let files = find_source_files(&root).unwrap();
        let rel = to_root_relative(&files, &root);
        assert_eq!(
            rel,
            vec![
                PathBuf::from("./info.cpp"),
                PathBuf::from("./info.h"),
                PathBuf::from("./ui/main.qml"),
            ]
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn builds_expected_xgettext_command() {
        let files = vec![PathBuf::from("./info.cpp"), PathBuf::from("./ui/main.qml")];
        let command = build_command("xgettext", Path::new("po"), &files);
        let args: Vec<String> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();

        assert_eq!(command.get_program(), "xgettext");
        assert_eq!(
            args,
            vec![
                "./info.cpp",
                "./ui/main.qml",
                "-o",
                "po/kcm_mobile_info.pot",
            ]
        );
    }
}
