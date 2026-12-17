// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2022 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};

pub const POT_FILE_NAME: &str = "plasma_org.kde.plasma.quicksetting.screenshot.pot";
pub const SOURCE_EXTENSIONS: [&str; 3] = ["js", "qml", "cpp"];

fn collect_source_files(dir: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let file_type = entry.file_type()?;

        if file_type.is_dir() {
            collect_source_files(&path, files)?;
        } else if file_type.is_file() || (file_type.is_symlink() && path.is_file()) {
            if let Some(ext) = path.extension().and_then(|ext| ext.to_str()) {
                if SOURCE_EXTENSIONS.contains(&ext) {
                    files.push(path);
                }
            }
        }
    }
    Ok(())
}

/// Recursively finds `.js`, `.qml`, and `.cpp` files under `root`, matching `find . -name \*.js -o -name \*.qml -o -name \*.cpp`.
pub fn find_source_files(root: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    collect_source_files(root, &mut files)?;
    files.sort();
    Ok(files)
}

/// Builds the `$XGETTEXT <files...> -o $podir/plasma_org.kde.plasma.quicksetting.screenshot.pot` command.
pub fn build_command(xgettext: &str, podir: &Path, files: &[PathBuf]) -> Command {
    let mut parts = xgettext.split_whitespace();
    let program = parts.next().unwrap_or("xgettext");
    let mut command = Command::new(program);
    command.args(parts);
    command.args(files);
    command.arg("-o");
    command.arg(podir.join(POT_FILE_NAME));
    command
}

/// Discovers source files under `root` and runs `xgettext` to produce the `.pot` file in `podir`.
pub fn run_in(root: &Path, podir: &Path, xgettext: &str) -> io::Result<ExitStatus> {
    let files = find_source_files(root)?;
    build_command(xgettext, podir, &files).status()
}

/// Runs message extraction using the `XGETTEXT` and `podir` environment variables in the current directory.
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
                std::process::exit(status.code().unwrap_or(1));
            }
        }
        Err(err) => {
            eprintln!("Messages.sh failed: {err}");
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
        let files = vec![PathBuf::from("./main.qml"), PathBuf::from("./util.cpp")];
        let cmd = build_command("xgettext --kde", Path::new("/tmp/po"), &files);
        assert_eq!(cmd.get_program(), OsStr::new("xgettext"));
        let args: Vec<&OsStr> = cmd.get_args().collect();
        assert_eq!(
            args,
            vec![
                OsStr::new("--kde"),
                OsStr::new("./main.qml"),
                OsStr::new("./util.cpp"),
                OsStr::new("-o"),
                OsStr::new("/tmp/po/plasma_org.kde.plasma.quicksetting.screenshot.pot"),
            ]
        );
    }

    #[test]
    fn finds_only_matching_source_extensions() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system time")
            .as_nanos();
        let root = env::temp_dir().join(format!("pm_screenshot_msg_{unique}"));
        let nested = root.join("contents").join("ui");
        fs::create_dir_all(&nested).expect("create test dirs");

        let qml = nested.join("main.qml");
        let js = root.join("helper.js");
        let cpp = root.join("screenshotutil.cpp");
        let ignored = root.join("CMakeLists.txt");

        fs::write(&qml, "").expect("write qml");
        fs::write(&js, "").expect("write js");
        fs::write(&cpp, "").expect("write cpp");
        fs::write(&ignored, "").expect("write ignored");

        let found = find_source_files(&root).expect("find source files");
        assert_eq!(found, vec![qml, js, cpp]);

        let _ = fs::remove_dir_all(&root);
    }
}
