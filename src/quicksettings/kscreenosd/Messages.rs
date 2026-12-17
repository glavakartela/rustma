// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2025 Sebastian Kügler <sebas@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};

/// Output translation template filename produced by `xgettext`.
pub const POT_FILE_NAME: &str = "plasma_org.kde.plasma.quicksetting.kscreenosd.pot";

/// Source file extensions scanned by `find . -name \*.js -o -name \*.qml -o -name \*.cpp`.
pub const SOURCE_EXTENSIONS: [&str; 3] = ["js", "qml", "cpp"];

/// Recursively collects `.js`, `.qml`, and `.cpp` files under `root`.
pub fn find_source_files(root: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    collect_source_files(root, &mut files)?;
    files.sort();
    Ok(files)
}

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

/// Builds the `$XGETTEXT <files> -o $podir/plasma_org.kde.plasma.quicksetting.kscreenosd.pot` command.
pub fn build_command(xgettext: &str, podir: &Path, files: &[PathBuf]) -> Command {
    // Unquoted `$XGETTEXT` in bash performs word-splitting when flags are included.
    let mut parts = xgettext.split_whitespace();
    let program = parts.next().unwrap_or(xgettext);
    let mut cmd = Command::new(program);
    cmd.args(parts);
    cmd.args(files);
    cmd.arg("-o");
    cmd.arg(podir.join(POT_FILE_NAME));
    cmd
}

/// Runs message extraction under `root`, writing the `.pot` file into `podir`.
pub fn run_in(root: &Path, podir: &Path, xgettext: &str) -> io::Result<ExitStatus> {
    let files = find_source_files(root)?;
    let mut cmd = build_command(xgettext, podir, &files);
    cmd.status()
}

/// Runs message extraction in the current directory using `XGETTEXT` and `podir` environment variables.
pub fn run() -> io::Result<ExitStatus> {
    let xgettext = env::var("XGETTEXT")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "xgettext".to_string());

    let podir = env::var_os("podir")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "podir environment variable is not set",
            )
        })?;

    run_in(Path::new("."), &podir, &xgettext)
}

/// CLI entry point mirroring execution of `Messages.sh`.
pub fn main() {
    match run() {
        Ok(status) => {
            if !status.success() {
                std::process::exit(status.code().unwrap_or(1));
            }
        }
        Err(err) => {
            eprintln!("Failed to extract messages: {err}");
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock before unix epoch")
            .as_nanos();
        let dir = env::temp_dir().join(format!(
            "kscreenosd_messages_{name}_{}_{}",
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn finds_only_js_qml_and_cpp_files_recursively() {
        let root = unique_temp_dir("find");
        let nested = root.join("nested");
        fs::create_dir_all(&nested).expect("create nested dir");

        let js = root.join("helper.js");
        let qml = nested.join("main.qml");
        let cpp = nested.join("plugin.cpp");
        let ignored = nested.join("CMakeLists.txt");

        fs::write(&js, "").expect("write js");
        fs::write(&qml, "").expect("write qml");
        fs::write(&cpp, "").expect("write cpp");
        fs::write(&ignored, "").expect("write ignored");

        let found = find_source_files(&root).expect("find source files");
        let mut expected = vec![js, cpp, qml];
        expected.sort();

        assert_eq!(found, expected);

        fs::remove_dir_all(&root).expect("cleanup temp dir");
    }

    #[test]
    fn builds_expected_xgettext_command() {
        let podir = Path::new("/tmp/po");
        let files = vec![
            PathBuf::from("./kscreenosd.qml"),
            PathBuf::from("./kscreenosdutil.cpp"),
        ];
        let cmd = build_command("xgettext --from-code=UTF-8", podir, &files);

        assert_eq!(cmd.get_program(), "xgettext");
        let args: Vec<&std::ffi::OsStr> = cmd.get_args().collect();
        assert_eq!(
            args,
            vec![
                std::ffi::OsStr::new("--from-code=UTF-8"),
                std::ffi::OsStr::new("./kscreenosd.qml"),
                std::ffi::OsStr::new("./kscreenosdutil.cpp"),
                std::ffi::OsStr::new("-o"),
                std::ffi::OsStr::new("/tmp/po/plasma_org.kde.plasma.quicksetting.kscreenosd.pot"),
            ]
        );
    }
}
