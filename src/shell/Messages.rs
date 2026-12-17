// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2019 Bhushan Shah <bshah@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{self, Command, ExitStatus};

pub const POT_FILE_NAME: &str = "plasma_shell_org.kde.plasma.phone.pot";
pub const SOURCE_EXTENSIONS: [&str; 1] = ["qml"];

fn collect_source_files(dir: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let path = entry.path();
        if file_type.is_dir() {
            collect_source_files(&path, out)?;
        } else if file_type.is_file()
            && path
                .extension()
                .and_then(|ext| ext.to_str())
                .map_or(false, |ext| SOURCE_EXTENSIONS.contains(&ext))
        {
            out.push(path);
        }
    }
    Ok(())
}

pub fn find_source_files(root: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    collect_source_files(root, &mut files)?;
    files.sort();
    Ok(files)
}

pub fn build_command(xgettext: &str, podir: &Path, files: &[PathBuf]) -> Command {
    let mut cmd = Command::new(xgettext);
    cmd.args(files)
        .arg("-L")
        .arg("Java")
        .arg("-o")
        .arg(podir.join(POT_FILE_NAME));
    cmd
}

pub fn run_in(root: &Path, podir: &Path, xgettext: &str) -> io::Result<ExitStatus> {
    let files = find_source_files(root)?;
    let relative_files: Vec<PathBuf> = files
        .iter()
        .map(|path| match path.strip_prefix(root) {
            Ok(rel) => Path::new(".").join(rel),
            Err(_) => path.clone(),
        })
        .collect();

    let resolved_podir = if podir.is_relative() {
        env::current_dir()?.join(podir)
    } else {
        podir.to_path_buf()
    };

    let mut cmd = build_command(xgettext, &resolved_podir, &relative_files);
    cmd.current_dir(root);
    let status = cmd.status()?;

    if let Err(err) = fs::remove_file(root.join("rc.cpp")) {
        if err.kind() != io::ErrorKind::NotFound {
            return Err(err);
        }
    }

    Ok(status)
}

pub fn run() -> io::Result<ExitStatus> {
    let xgettext = env::var("XGETTEXT").unwrap_or_else(|_| String::from("xgettext"));
    let podir = env::var_os("podir")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "podir is not set"))?;
    let root = env::current_dir()?;
    run_in(&root, &podir, &xgettext)
}

pub fn main() {
    match run() {
        Ok(status) if status.success() => {}
        Ok(status) => process::exit(status.code().unwrap_or(1)),
        Err(err) => {
            eprintln!("{err}");
            process::exit(1);
        }
    }
}
