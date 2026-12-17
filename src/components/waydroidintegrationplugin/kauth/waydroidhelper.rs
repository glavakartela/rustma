// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2025 Florian RICHER &lt;florian.richer@protonmail.com&gt;
// SPDX-License-Identifier: GPL-2.0-or-later
//
// Rust port of components/waydroidintegrationplugin/kauth/waydroidhelper.cpp.
// KAuth transport is represented by ActionReply and the progress callback;
// privileged execution is supplied by the caller's helper process context.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;

pub const WAYDROID_COMMAND: &str = "waydroid";
pub const WAYDROID_FOLDER: &str = "/var/lib/waydroid";
pub const WAYDROID_USER_FOLDER: &str = "/.local/share/waydroid/";

/// Heterogeneous values accepted by the source helper's QVariantMap argument.
#[derive(Clone, Debug, PartialEq)]
pub enum HelperValue {
    String(String),
    Bool(bool),
}

pub type HelperArgs = BTreeMap<String, HelperValue>;

impl HelperValue {
    fn to_string_value(&self) -> String {
        match self {
            Self::String(value) => value.clone(),
            Self::Bool(value) => value.to_string(),
        }
    }

    fn to_bool(&self) -> bool {
        match self {
            Self::Bool(value) => *value,
            Self::String(value) => value == "true" || value == "1",
        }
    }
}

/// Result returned by one helper action. `data` mirrors KAuth reply data, while
/// `error_description` is populated for initialize failures where the source
/// explicitly attaches the child process' standard error.
#[derive(Clone, Debug, PartialEq)]
pub struct ActionReply {
    pub success: bool,
    pub data: BTreeMap<String, String>,
    pub error_description: Option<String>,
}

impl ActionReply {
    fn success() -> Self {
        Self {
            success: true,
            data: BTreeMap::new(),
            error_description: None,
        }
    }

    fn helper_error() -> Self {
        Self {
            success: false,
            data: BTreeMap::new(),
            error_description: None,
        }
    }
}

/// Authorization helper operations corresponding to the three KAuth slots.
#[derive(Debug, Default)]
pub struct WaydroidHelper;

impl WaydroidHelper {
    pub fn new() -> Self {
        Self
    }

    /// Run `waydroid init`, forwarding each processed output segment to
    /// `progress_step` as the source helper does with KAuth progressStep.
    pub fn initialize<F>(&self, args: &HelperArgs, mut progress_step: F) -> ActionReply
    where
        F: FnMut(BTreeMap<String, ProgressValue>),
    {
        let system_type = args
            .get("systemType")
            .map(HelperValue::to_string_value)
            .unwrap_or_default();
        let rom_type = args
            .get("romType")
            .map(HelperValue::to_string_value)
            .unwrap_or_default();
        let forced = args.get("forced").is_some_and(HelperValue::to_bool);

        let mut command = Command::new(WAYDROID_COMMAND);
        command.args(["init", "-s", &system_type, "-r", &rom_type]);
        if forced {
            command.arg("-f");
        }

        let output = match command.output() {
            Ok(output) => output,
            Err(error) => {
                let error_string = error.to_string();
                eprintln!("Failed to initialize Waydroid: {error_string}");
                return ActionReply {
                    success: false,
                    data: BTreeMap::new(),
                    error_description: Some(error_string),
                };
            }
        };

        let stdout = String::from_utf8_lossy(&output.stdout);
        for last_line in stdout.split('\r') {
            progress_step(progress_information(last_line));
        }

        if output.status.success() {
            ActionReply::success()
        } else {
            let error_string = String::from_utf8_lossy(&output.stderr).into_owned();
            eprintln!("Failed to initialize Waydroid: {error_string}");
            ActionReply {
                success: false,
                data: BTreeMap::new(),
                error_description: Some(error_string),
            }
        }
    }

    /// Fetch the Android ID from Waydroid's Google Services database.
    pub fn getandroidid(&self, _args: &HelperArgs) -> ActionReply {
        let output = Command::new(WAYDROID_COMMAND)
            .args([
                "shell",
                "sqlite3",
                "/data/data/com.google.android.gsf/databases/gservices.db",
                "select value from main where name = \"android_id\"",
            ])
            .output();

        match output {
            Ok(output) if output.status.success() => {
                let android_id = String::from_utf8_lossy(&output.stdout).trim().to_owned();
                let mut reply = ActionReply::success();
                reply.data.insert("android_id".to_owned(), android_id);
                reply
            }
            Ok(output) => {
                eprintln!(
                    "Failed to get Android ID: {}",
                    String::from_utf8_lossy(&output.stderr)
                );
                ActionReply::helper_error()
            }
            Err(error) => {
                eprintln!("Failed to get Android ID: {error}");
                ActionReply::helper_error()
            }
        }
    }

    /// Remove the system Waydroid directory followed by the user's Waydroid
    /// directory, stopping and returning an error at the first failed removal.
    pub fn reset(&self, args: &HelperArgs) -> ActionReply {
        let home_dir = args
            .get("homeDir")
            .map(HelperValue::to_string_value)
            .unwrap_or_default();

        if !Self::remove_dir(Path::new(WAYDROID_FOLDER)) {
            eprintln!("Failed to remove Waydroid directory");
            return ActionReply::helper_error();
        }

        let user_path = format!("{home_dir}{WAYDROID_USER_FOLDER}");
        if !Self::remove_dir(Path::new(&user_path)) {
            eprintln!("Failed to remove user Waydroid directory");
            return ActionReply::helper_error();
        }

        ActionReply::success()
    }

    fn remove_dir(dir_path: &Path) -> bool {
        eprintln!("Removing {}", dir_path.display());
        if !dir_path.exists() {
            return true;
        }

        fs::remove_dir_all(dir_path).is_ok()
    }
}

/// Values that can be included in the helper's progress information map.
#[derive(Clone, Debug, PartialEq)]
pub enum ProgressValue {
    String(String),
    Float(f32),
}

fn progress_information(last_line: &str) -> BTreeMap<String, ProgressValue> {
    let mut information = BTreeMap::new();
    information.insert(
        "log".to_owned(),
        ProgressValue::String(last_line.to_owned()),
    );

    if let Some((downloaded, total, speed)) = downloading_status(last_line) {
        information.insert("downloaded".to_owned(), ProgressValue::Float(downloaded));
        information.insert("total".to_owned(), ProgressValue::Float(total));
        information.insert("speed".to_owned(), ProgressValue::Float(speed));
    }

    information
}

/// Parse the three decimal captures from the source's downloading-status
/// expression, which requires a decimal point and digits on both sides.
fn downloading_status(line: &str) -> Option<(f32, f32, f32)> {
    let marker = line.find("[Downloading]")?;
    let mut cursor = marker + "[Downloading]".len();
    let bytes = line.as_bytes();

    skip_ascii_whitespace(bytes, &mut cursor);
    let (downloaded, next) = parse_decimal_at(bytes, cursor)?;
    cursor = next;
    skip_ascii_whitespace(bytes, &mut cursor);
    cursor = consume_literal(bytes, cursor, b"MB/")?;

    let (total, next) = parse_decimal_at(bytes, cursor)?;
    cursor = next;
    skip_ascii_whitespace(bytes, &mut cursor);
    cursor = consume_literal(bytes, cursor, b"MB")?;
    skip_ascii_whitespace(bytes, &mut cursor);

    let (speed, next) = parse_decimal_at(bytes, cursor)?;
    cursor = next;
    skip_ascii_whitespace(bytes, &mut cursor);
    consume_literal(bytes, cursor, b"kbps(approx.)")?;

    Some((downloaded, total, speed))
}

fn skip_ascii_whitespace(bytes: &[u8], cursor: &mut usize) {
    while bytes.get(*cursor).is_some_and(u8::is_ascii_whitespace) {
        *cursor += 1;
    }
}

fn parse_decimal_at(bytes: &[u8], start: usize) -> Option<(f32, usize)> {
    let mut cursor = start;
    while bytes.get(cursor).is_some_and(u8::is_ascii_digit) {
        cursor += 1;
    }
    if cursor == start || bytes.get(cursor) != Some(&b'.') {
        return None;
    }
    cursor += 1;
    let fraction_start = cursor;
    while bytes.get(cursor).is_some_and(u8::is_ascii_digit) {
        cursor += 1;
    }
    if cursor == fraction_start {
        return None;
    }

    let value = std::str::from_utf8(&bytes[start..cursor])
        .ok()?
        .parse()
        .ok()?;
    Some((value, cursor))
}

fn consume_literal(bytes: &[u8], start: usize, literal: &[u8]) -> Option<usize> {
    let end = start.checked_add(literal.len())?;
    (bytes.get(start..end)? == literal).then_some(end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downloading_progress_includes_numeric_fields() {
        let values =
            progress_information("[Downloading]   62.19 MB/1197.24 MB    96740.75 kbps(approx.)");

        assert_eq!(
            values.get("log"),
            Some(&ProgressValue::String(
                "[Downloading]   62.19 MB/1197.24 MB    96740.75 kbps(approx.)".to_owned()
            ))
        );
        assert_eq!(values.get("downloaded"), Some(&ProgressValue::Float(62.19)));
        assert_eq!(values.get("total"), Some(&ProgressValue::Float(1197.24)));
        assert_eq!(values.get("speed"), Some(&ProgressValue::Float(96740.75)));
    }

    #[test]
    fn downloading_progress_accepts_optional_whitespace_from_source_expression() {
        assert_eq!(
            downloading_status("[Downloading]1.2MB/3.4MB 5.6kbps(approx.)"),
            Some((1.2, 3.4, 5.6))
        );
    }

    #[test]
    fn non_matching_progress_contains_only_log() {
        let values = progress_information("Waydroid is already initialized");
        assert_eq!(values.len(), 1);
        assert_eq!(
            values.get("log"),
            Some(&ProgressValue::String(
                "Waydroid is already initialized".to_owned()
            ))
        );
    }
}
