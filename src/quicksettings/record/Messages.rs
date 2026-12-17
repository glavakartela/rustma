// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2022 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};

/// Output translation template filename produced by `xgettext`.
pub const POT_FILE_NAME: &str = "plasma_org.kde.plasma.quicksetting.record.pot";

/// Source file suffixes scanned by the original `find . -name \*.js -o -name \*.qml -o -name \*.cpp` invocation.
pub const SOURCE_EXTENSIONS: [&str; 3] = [".js", ".qml", ".cpp"];

fn has_matching_extension(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .map_or(false, |name| {
            SOURCE_EXTENSIONS.iter().any(|ext| name.ends_with(ext))
        })
}

fn collect_source_files(dir: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            collect_source_files(&path, files)?;
        } else if has_matching_extension(&path) {
            files.push(path);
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

/// Builds the `xgettext` command writing the `.pot` file into `podir`.
pub fn build_command(xgettext: &str, podir: &Path, files: &[PathBuf]) -> Command {
    let mut command = Command::new(xgettext);
    command.args(files);
    command.arg("-o");
    command.arg(podir.join(POT_FILE_NAME));
    command
}

/// Scans `root` for translatable sources and executes `xgettext` targeting `podir`.
pub fn run_in(root: &Path, podir: &Path, xgettext: &str) -> io::Result<ExitStatus> {
    let files = find_source_files(root)?;
    build_command(xgettext, podir, &files).status()
}

/// Runs message extraction in the current working directory using `XGETTEXT` and `podir`.
pub fn run() -> io::Result<ExitStatus> {
    let xgettext = env::var("XGETTEXT")
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| String::from("xgettext"));
    let podir = env::var_os("podir")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    run_in(Path::new("."), &podir, &xgettext)
}

/// Entry point mirroring standalone execution of `Messages.sh`.
pub fn main() {
    match run() {
        Ok(status) if status.success() => {}
        Ok(status) => std::process::exit(status.code().unwrap_or(1)),
        Err(err) => {
            eprintln!("Failed to extract messages: {err}");
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn builds_expected_xgettext_command() {
        let podir = Path::new("/tmp/po");
        let files = vec![
            PathBuf::from("./contents/ui/main.qml"),
            PathBuf::from("./recordutil.cpp"),
        ];
        let cmd = build_command("xgettext", podir, &files);
        assert_eq!(cmd.get_program(), OsStr::new("xgettext"));
        let args: Vec<_> = cmd.get_args().collect();
        assert_eq!(
            args,
            vec![
                OsStr::new("./contents/ui/main.qml"),
                OsStr::new("./recordutil.cpp"),
                OsStr::new("-o"),
                OsStr::new("/tmp/po/plasma_org.kde.plasma.quicksetting.record.pot"),
            ]
        );
    }

    #[test]
    fn finds_only_js_qml_and_cpp_files() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock before UNIX epoch")
            .as_nanos();
        let temp_root = env::temp_dir().join(format!("record_messages_test_{unique}"));
        let nested = temp_root.join("package/contents/ui");
        fs::create_dir_all(&nested).expect("create temp test dirs");

        let qml_file = nested.join("main.qml");
        let js_file = temp_root.join("helper.js");
        let cpp_file = temp_root.join("recordutil.cpp");
        let ignored_file = temp_root.join("CMakeLists.txt");

        fs::write(&qml_file, "").expect("write qml");
        fs::write(&js_file, "").expect("write js");
        fs::write(&cpp_file, "").expect("write cpp");
        fs::write(&ignored_file, "").expect("write txt");

        let found = find_source_files(&temp_root).expect("find source files");
        let _ = fs::remove_dir_all(&temp_root);

        assert_eq!(found, vec![js_file, qml_file, cpp_file]);
    }
}
