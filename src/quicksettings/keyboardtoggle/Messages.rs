// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2022 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};

pub const POT_FILE_NAME: &str = "plasma_org.kde.plasma.quicksetting.keyboardtoggle.pot";
pub const SOURCE_EXTENSIONS: [&str; 3] = [".js", ".qml", ".cpp"];

fn collect_source_files(dir: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            collect_source_files(&path, files)?;
        } else if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            if SOURCE_EXTENSIONS.iter().any(|ext| name.ends_with(ext)) {
                files.push(path);
            }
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
    let mut parts = xgettext.split_whitespace();
    let program = parts.next().unwrap_or("xgettext");
    let mut command = Command::new(program);
    command.args(parts);
    command.args(files);
    command.arg("-o");
    command.arg(podir.join(POT_FILE_NAME));
    command
}

pub fn run_in(root: &Path, podir: &Path, xgettext: &str) -> io::Result<ExitStatus> {
    let files = find_source_files(root)?;
    let rel_files: Vec<PathBuf> = files
        .iter()
        .map(|path| {
            let rel = path.strip_prefix(root).unwrap_or(path);
            Path::new(".").join(rel)
        })
        .collect();
    let abs_podir = if podir.is_relative() {
        env::current_dir()?.join(podir)
    } else {
        podir.to_path_buf()
    };
    let mut command = build_command(xgettext, &abs_podir, &rel_files);
    command.current_dir(root);
    command.status()
}

pub fn run() -> io::Result<ExitStatus> {
    let xgettext = env::var("XGETTEXT")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| "xgettext".to_string());
    let podir = env::var_os("podir")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    run_in(Path::new("."), &podir, &xgettext)
}

pub fn main() {
    match run() {
        Ok(status) if status.success() => {}
        Ok(status) => {
            std::process::exit(status.code().unwrap_or(1));
        }
        Err(err) => {
            eprintln!("Failed to run xgettext: {err}");
            std::process::exit(1);
        }
    }
}
