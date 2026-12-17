// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2022 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};

/// Output POT file name for the airplane mode quick setting translation catalog.
pub const POT_FILE_NAME: &str = "plasma_org.kde.plasma.quicksetting.airplanemode.pot";

/// File extensions matched by `find . -name \*.js -o -name \*.qml -o -name \*.cpp`.
pub const SOURCE_EXTENSIONS: [&str; 3] = ["js", "qml", "cpp"];

fn has_source_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map_or(false, |ext| SOURCE_EXTENSIONS.contains(&ext))
}

fn collect_source_files(dir: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            collect_source_files(&path, out)?;
        } else if has_source_extension(&path) {
            out.push(path);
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

/// Builds the `$XGETTEXT <files...> -o $podir/plasma_org.kde.plasma.quicksetting.airplanemode.pot` command.
pub fn build_command(xgettext: &str, podir: &Path, files: &[PathBuf]) -> Command {
    let mut parts = xgettext.split_whitespace();
    let program = parts.next().unwrap_or("xgettext");
    let mut cmd = Command::new(program);
    cmd.args(parts);
    cmd.args(files);
    cmd.arg("-o");
    cmd.arg(podir.join(POT_FILE_NAME));
    cmd
}

/// Finds source files in `root` and executes `xgettext` writing the POT file into `podir`.
pub fn run_in(root: &Path, podir: &Path, xgettext: &str) -> io::Result<ExitStatus> {
    let files = find_source_files(root)?;
    let mut cmd = build_command(xgettext, podir, &files);
    cmd.status()
}

/// Runs message extraction using the `XGETTEXT` and `podir` environment variables in `.`.
pub fn run() -> io::Result<ExitStatus> {
    let xgettext = env::var("XGETTEXT").map_err(|_| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "XGETTEXT environment variable is not set",
        )
    })?;
    if xgettext.trim().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "XGETTEXT environment variable is empty",
        ));
    }

    let podir = env::var_os("podir").ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "podir environment variable is not set",
        )
    })?;
    if podir.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "podir environment variable is empty",
        ));
    }

    run_in(Path::new("."), Path::new(&podir), &xgettext)
}

/// Entry point mirroring `Messages.sh` execution and exit behavior.
pub fn main() {
    match run() {
        Ok(status) if status.success() => {}
        Ok(status) => std::process::exit(status.code().unwrap_or(1)),
        Err(err) => {
            eprintln!("{err}");
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn build_command_matches_messages_sh_args() {
        let files = vec![PathBuf::from("./package/contents/ui/main.qml")];
        let podir = Path::new("/tmp/po");
        let cmd = build_command("xgettext --from-code=UTF-8", podir, &files);

        assert_eq!(cmd.get_program(), OsStr::new("xgettext"));
        let args: Vec<&OsStr> = cmd.get_args().collect();
        assert_eq!(
            args,
            vec![
                OsStr::new("--from-code=UTF-8"),
                OsStr::new("./package/contents/ui/main.qml"),
                OsStr::new("-o"),
                OsStr::new("/tmp/po/plasma_org.kde.plasma.quicksetting.airplanemode.pot"),
            ]
        );
    }

    #[test]
    fn find_source_files_filters_extensions() {
        let base =
            env::temp_dir().join(format!("airplanemode_messages_test_{}", std::process::id()));
        let nested = base.join("sub");
        fs::create_dir_all(&nested).unwrap();

        let qml = nested.join("main.qml");
        let js = base.join("helper.js");
        let cpp = nested.join("plugin.cpp");
        let txt = base.join("README.txt");

        fs::write(&qml, "").unwrap();
        fs::write(&js, "").unwrap();
        fs::write(&cpp, "").unwrap();
        fs::write(&txt, "").unwrap();

        let found = find_source_files(&base).unwrap();
        let mut expected = vec![js, cpp, qml];
        expected.sort();
        assert_eq!(found, expected);

        let _ = fs::remove_dir_all(&base);
    }
}
