// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2015 Marco Martin <mart@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later
//
// Port of `containments/taskpanel/Messages.sh`.
//
// Original shell script:
//   #! /usr/bin/env bash
//   $EXTRACTRC `find . -name \*.rc -o -name \*.ui -o -name \*.kcfg` >> rc.cpp
//   $XGETTEXT `find . -name \*.js -o -name \*.qml -o -name \*.cpp` -o $podir/plasma_applet_org.kde.plasma.mobile.taskpanel.pot
//   rm -f rc.cpp

use std::env;
use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};

/// `-o $podir/plasma_applet_org.kde.plasma.mobile.taskpanel.pot`
pub const POT_FILE_NAME: &str = "plasma_applet_org.kde.plasma.mobile.taskpanel.pot";

/// `find . -name \*.js -o -name \*.qml -o -name \*.cpp`
pub const SOURCE_EXTENSIONS: [&str; 3] = ["js", "qml", "cpp"];

/// `find . -name \*.rc -o -name \*.ui -o -name \*.kcfg`
pub const EXTRACT_RC_EXTENSIONS: [&str; 3] = ["rc", "ui", "kcfg"];

/// Temporary file that receives appended `$EXTRACTRC` output (`>> rc.cpp`).
pub const RC_CPP: &str = "rc.cpp";

/// Fallback for `$EXTRACTRC` when unset or empty.
pub const DEFAULT_EXTRACTRC: &str = "extractrc";

/// Fallback for `$XGETTEXT` when unset or empty.
pub const DEFAULT_XGETTEXT: &str = "xgettext";

/// Environment variable providing the output `.pot` directory (`$podir`).
pub const PODIR_ENV: &str = "podir";

/// Collect `*.js`, `*.qml`, and `*.cpp` paths relative to `root` (prefixed with `.`).
pub fn find_source_files(root: &Path) -> io::Result<Vec<PathBuf>> {
    find_files_with_extensions(root, &SOURCE_EXTENSIONS)
}

/// Collect `*.rc`, `*.ui`, and `*.kcfg` paths relative to `root` (prefixed with `.`).
pub fn find_extract_rc_files(root: &Path) -> io::Result<Vec<PathBuf>> {
    find_files_with_extensions(root, &EXTRACT_RC_EXTENSIONS)
}

/// Recursively walk `root` and collect entries whose filename matches `*.<ext>`.
pub fn find_files_with_extensions(root: &Path, extensions: &[&str]) -> io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    collect_files(root, Path::new(""), extensions, &mut found)?;
    found.sort();
    Ok(found)
}

fn collect_files(
    dir: &Path,
    relative_dir: &Path,
    extensions: &[&str],
    found: &mut Vec<PathBuf>,
) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let relative_path = relative_dir.join(&name);
        let file_type = entry.file_type()?;

        if file_type.is_dir() {
            collect_files(&entry.path(), &relative_path, extensions, found)?;
        } else if matches_extension(Path::new(&name), extensions) {
            found.push(Path::new(".").join(relative_path));
        }
    }
    Ok(())
}

fn matches_extension(path: &Path, extensions: &[&str]) -> bool {
    let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
        return false;
    };
    extensions.iter().any(|ext| {
        name.strip_suffix(ext)
            .is_some_and(|prefix| prefix.ends_with('.'))
    })
}

/// Build the `$EXTRACTRC <files>` command.
pub fn build_extractrc_command(extractrc: &str, files: &[PathBuf]) -> Command {
    let mut command = Command::new(extractrc);
    command.args(files);
    command
}

/// Build the `$XGETTEXT <files> -o $podir/plasma_applet_org.kde.plasma.mobile.taskpanel.pot` command.
pub fn build_command(xgettext: &str, podir: &Path, files: &[PathBuf]) -> Command {
    let mut command = Command::new(xgettext);
    command.args(files);
    command.arg("-o").arg(podir.join(POT_FILE_NAME));
    command
}

/// Run the extraction stages in `root` and remove `rc.cpp` afterwards.
pub fn run_in(
    root: &Path,
    podir: &Path,
    extractrc: &str,
    xgettext: &str,
) -> io::Result<ExitStatus> {
    let rc_cpp = root.join(RC_CPP);
    let rc_files = find_extract_rc_files(root)?;

    // `$EXTRACTRC `find . -name \*.rc -o -name \*.ui -o -name \*.kcfg` >> rc.cpp`
    match OpenOptions::new().create(true).append(true).open(&rc_cpp) {
        Ok(stdout) => {
            let mut command = build_extractrc_command(extractrc, &rc_files);
            command.current_dir(root);
            command.stdin(Stdio::null());
            command.stdout(Stdio::from(stdout));
            // Without `set -e`, a failing EXTRACTRC does not abort XGETTEXT.
            if let Err(error) = command.status() {
                eprintln!("{extractrc}: {error}");
            }
        }
        Err(error) => {
            eprintln!("{RC_CPP}: {error}");
        }
    }

    // Run `find` after EXTRACTRC so newly created `rc.cpp` is picked up as `*.cpp`.
    let xgettext_result = find_source_files(root).and_then(|source_files| {
        let mut command = build_command(xgettext, podir, &source_files);
        command.current_dir(root);
        command.status()
    });

    // `rm -f rc.cpp` always runs, ignoring missing file.
    let remove_result = match fs::remove_file(&rc_cpp) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    };

    let status = xgettext_result?;
    remove_result?;
    Ok(status)
}

/// Read `$podir` from the environment.
pub fn podir_from_env() -> io::Result<PathBuf> {
    match env::var_os(PODIR_ENV) {
        Some(value) if !value.is_empty() => Ok(PathBuf::from(value)),
        _ => Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("environment variable `{PODIR_ENV}` is not set"),
        )),
    }
}

fn env_or(name: &str, default: &str) -> String {
    match env::var(name) {
        Ok(value) if !value.is_empty() => value,
        _ => default.to_string(),
    }
}

/// Run extraction in the current working directory using `$EXTRACTRC`, `$XGETTEXT`, and `$podir`.
pub fn run() -> io::Result<ExitStatus> {
    let root = env::current_dir()?;
    let podir = podir_from_env()?;
    let extractrc = env_or("EXTRACTRC", DEFAULT_EXTRACTRC);
    let xgettext = env_or("XGETTEXT", DEFAULT_XGETTEXT);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(path: &Path) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, b"").unwrap();
    }

    #[test]
    fn finds_matching_source_and_rc_files() {
        let root = env::temp_dir().join("plasma-mobile-taskpanel-messages-find");
        let _ = fs::remove_dir_all(&root);
        touch(&root.join("contents/ui/main.qml"));
        touch(&root.join("code/helper.js"));
        touch(&root.join("taskpanel.cpp"));
        touch(&root.join("taskpanel.h"));
        touch(&root.join("contents/config/main.kcfg"));
        touch(&root.join("contents/ui/dialog.ui"));
        touch(&root.join("contents/ui/taskpanel.rc"));

        let sources = find_source_files(&root).unwrap();
        assert_eq!(
            sources,
            vec![
                PathBuf::from("./code/helper.js"),
                PathBuf::from("./contents/ui/main.qml"),
                PathBuf::from("./taskpanel.cpp"),
            ]
        );

        let rc_files = find_extract_rc_files(&root).unwrap();
        assert_eq!(
            rc_files,
            vec![
                PathBuf::from("./contents/config/main.kcfg"),
                PathBuf::from("./contents/ui/dialog.ui"),
                PathBuf::from("./contents/ui/taskpanel.rc"),
            ]
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn builds_expected_commands() {
        let files = vec![PathBuf::from("./a.cpp"), PathBuf::from("./b.qml")];
        let xgettext_cmd = build_command("xgettext", Path::new("po"), &files);
        let xgettext_args: Vec<_> = xgettext_cmd
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(xgettext_cmd.get_program(), "xgettext");
        assert_eq!(
            xgettext_args,
            vec![
                "./a.cpp".to_string(),
                "./b.qml".to_string(),
                "-o".to_string(),
                "po/plasma_applet_org.kde.plasma.mobile.taskpanel.pot".to_string(),
            ]
        );

        let rc_files = vec![PathBuf::from("./a.kcfg"), PathBuf::from("./b.ui")];
        let extractrc_cmd = build_extractrc_command("extractrc", &rc_files);
        let extractrc_args: Vec<_> = extractrc_cmd
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(extractrc_cmd.get_program(), "extractrc");
        assert_eq!(
            extractrc_args,
            vec!["./a.kcfg".to_string(), "./b.ui".to_string()]
        );
    }

    #[test]
    fn constants_match_original_script() {
        assert_eq!(
            POT_FILE_NAME,
            "plasma_applet_org.kde.plasma.mobile.taskpanel.pot"
        );
        assert_eq!(SOURCE_EXTENSIONS, ["js", "qml", "cpp"]);
        assert_eq!(EXTRACT_RC_EXTENSIONS, ["rc", "ui", "kcfg"]);
        assert_eq!(RC_CPP, "rc.cpp");
    }
}
