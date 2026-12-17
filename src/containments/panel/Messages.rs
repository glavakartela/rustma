// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

// DEPS: (none — standard library only)
//! Port of `containments/panel/Messages.sh`.
//!
//! The original shell script is the message-extraction helper of the panel
//! containment:
//!
//! ```sh
//! $EXTRACTRC `find . -name \*.rc -o -name \*.ui -o -name \*.kcfg` >> rc.cpp
//! $XGETTEXT `find . -name \*.js -o -name \*.qml -o -name \*.cpp` -o $podir/plasma_applet_org.kde.plasma.mobile.panel.pot
//! rm -f rc.cpp
//! ```
//!
//! Every step is preserved: the two `find` invocations, the extraction of
//! `.rc`/`.ui`/`.kcfg` files appended to a temporary `rc.cpp` (which the second
//! `find` then picks up as a `.cpp` file, exactly as the shell command
//! substitution does), the `xgettext` invocation with `-o $podir/<pot>` and the
//! unconditional `rm -f rc.cpp`.

use std::env;
use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};

/// `-o $podir/plasma_applet_org.kde.plasma.mobile.panel.pot`
pub const POT_FILE_NAME: &str = "plasma_applet_org.kde.plasma.mobile.panel.pot";

/// `find . -name \*.js -o -name \*.qml -o -name \*.cpp`
pub const SOURCE_EXTENSIONS: [&str; 3] = ["js", "qml", "cpp"];

/// `find . -name \*.rc -o -name \*.ui -o -name \*.kcfg`
pub const EXTRACT_RC_EXTENSIONS: [&str; 3] = ["rc", "ui", "kcfg"];

/// The temporary file the `EXTRACTRC` output is appended to (`>> rc.cpp`).
pub const RC_CPP: &str = "rc.cpp";

/// Fallback for `$XGETTEXT` when the environment variable is not exported.
pub const DEFAULT_XGETTEXT: &str = "xgettext";

/// Fallback for `$EXTRACTRC` when the environment variable is not exported.
pub const DEFAULT_EXTRACTRC: &str = "extractrc";

/// Environment variable used by the build system for the translation template
/// directory (`$podir`).
pub const PODIR_ENV: &str = "podir";

/// `find . -name \*.js -o -name \*.qml -o -name \*.cpp`
///
/// Files are returned with the same shape `find` prints them (prefixed with
/// `root`), in directory iteration order.
pub fn find_source_files(root: &Path) -> io::Result<Vec<PathBuf>> {
    find_files_with_extensions(root, &SOURCE_EXTENSIONS)
}

/// `find . -name \*.rc -o -name \*.ui -o -name \*.kcfg`
pub fn find_extract_rc_files(root: &Path) -> io::Result<Vec<PathBuf>> {
    find_files_with_extensions(root, &EXTRACT_RC_EXTENSIONS)
}

/// Recursive `find` equivalent: walks `root` and collects every non-directory
/// entry whose extension is one of `extensions`.
pub fn find_files_with_extensions(root: &Path, extensions: &[&str]) -> io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    collect_files(root, extensions, &mut found)?;
    Ok(found)
}

fn collect_files(dir: &Path, extensions: &[&str], found: &mut Vec<PathBuf>) -> io::Result<()> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(dir)? {
        entries.push(entry?.path());
    }

    for path in entries {
        let metadata = fs::symlink_metadata(&path)?;
        if metadata.is_dir() {
            collect_files(&path, extensions, found)?;
        } else if matches_extension(&path, extensions) {
            found.push(path);
        }
    }

    Ok(())
}

fn matches_extension(path: &Path, extensions: &[&str]) -> bool {
    match path.extension().and_then(|extension| extension.to_str()) {
        Some(extension) => extensions.contains(&extension),
        None => false,
    }
}

/// `$XGETTEXT <files> -o $podir/plasma_applet_org.kde.plasma.mobile.panel.pot`
pub fn build_command(xgettext: &str, podir: &Path, files: &[PathBuf]) -> Command {
    let mut command = Command::new(xgettext);
    command.args(files);
    command.arg("-o");
    command.arg(podir.join(POT_FILE_NAME));
    command
}

/// `$EXTRACTRC <files>`
pub fn build_extractrc_command(extractrc: &str, files: &[PathBuf]) -> Command {
    let mut command = Command::new(extractrc);
    command.args(files);
    command
}

/// Runs the whole extraction inside `root`.
///
/// `$EXTRACTRC ... >> rc.cpp` is emulated by appending the child's stdout to
/// `root/rc.cpp`; the file is removed again afterwards (`rm -f rc.cpp`).
pub fn run_in(
    root: &Path,
    podir: &Path,
    xgettext: &str,
    extractrc: &str,
) -> io::Result<ExitStatus> {
    let rc_cpp = root.join(RC_CPP);

    // `$EXTRACTRC `find . -name ...` >> rc.cpp`
    let rc_files = find_extract_rc_files(root)?;
    match OpenOptions::new().create(true).append(true).open(&rc_cpp) {
        Ok(stdout) => {
            let mut command = build_extractrc_command(extractrc, &rc_files);
            command.current_dir(root);
            command.stdin(Stdio::null());
            command.stdout(Stdio::from(stdout));
            // Like the shell script (no `set -e`) a failing EXTRACTRC does not
            // abort the extraction.
            if let Err(error) = command.status() {
                eprintln!("{extractrc}: {error}");
            }
        }
        Err(error) => {
            eprintln!("{RC_CPP}: {error}");
        }
    }

    // `$XGETTEXT `find . -name ...` -o $podir/<pot>`
    let files = find_source_files(root)?;
    let mut command = build_command(xgettext, podir, &to_root_relative(&files, root));
    command.current_dir(root);
    let status = command.status();

    // `rm -f rc.cpp`
    let _ = fs::remove_file(&rc_cpp);

    status
}

/// `find` prints paths relative to `root`; strip the prefix so the command can
/// run with `current_dir(root)` without doubling the path.
fn to_root_relative(files: &[PathBuf], root: &Path) -> Vec<PathBuf> {
    files
        .iter()
        .map(|file| file.strip_prefix(root).unwrap_or(file).to_path_buf())
        .collect()
}

/// `$podir` of the script; the build system always exports it.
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

/// Entry point of the script: run the extraction in the current directory with
/// the tool names coming from the environment.
pub fn run() -> io::Result<ExitStatus> {
    let root = env::current_dir()?;
    let podir = podir_from_env()?;
    run_in(
        &root,
        &podir,
        &env_or("XGETTEXT", DEFAULT_XGETTEXT),
        &env_or("EXTRACTRC", DEFAULT_EXTRACTRC),
    )
}

/// Equivalent of executing `Messages.sh`: the exit code of `xgettext` (or 1 when
/// the script itself could not be run) becomes the process exit code.
pub fn main() {
    match run() {
        Ok(status) => match status.code() {
            Some(code) => std::process::exit(code),
            None => std::process::exit(1),
        },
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
    fn finds_matching_files_in_directory_order() {
        let root = env::temp_dir().join("plasma-mobile-panel-messages-find");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("code")).unwrap();
        touch(&root.join("code/main.cpp"));
        touch(&root.join("code/main.qml"));
        touch(&root.join("code/script.js"));
        touch(&root.join("code/settings.kcfg"));
        touch(&root.join("code/main.h"));

        let sources = find_source_files(&root).unwrap();
        assert_eq!(sources.len(), 3);
        assert!(sources.iter().any(|p| p.ends_with("main.cpp")));
        assert!(sources.iter().any(|p| p.ends_with("main.qml")));
        assert!(sources.iter().any(|p| p.ends_with("script.js")));

        let rc_files = find_extract_rc_files(&root).unwrap();
        assert_eq!(rc_files.len(), 1);
        assert!(rc_files[0].ends_with("settings.kcfg"));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn command_matches_script_invocation() {
        let files = vec![PathBuf::from("./a.cpp"), PathBuf::from("./b.js")];
        let command = build_command("xgettext", Path::new("po"), &files);
        let args: Vec<_> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            args,
            vec![
                "./a.cpp".to_string(),
                "./b.js".to_string(),
                "-o".to_string(),
                "po/plasma_applet_org.kde.plasma.mobile.panel.pot".to_string(),
            ]
        );
        assert_eq!(command.get_program(), "xgettext");

        let command = build_extractrc_command("extractrc", &files);
        let args: Vec<_> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args, vec!["./a.cpp".to_string(), "./b.js".to_string()]);
    }

    #[test]
    fn pot_name_is_preserved() {
        assert_eq!(
            POT_FILE_NAME,
            "plasma_applet_org.kde.plasma.mobile.panel.pot"
        );
        assert_eq!(SOURCE_EXTENSIONS, ["js", "qml", "cpp"]);
        assert_eq!(EXTRACT_RC_EXTENSIONS, ["rc", "ui", "kcfg"]);
        assert_eq!(RC_CPP, "rc.cpp");
    }
}
