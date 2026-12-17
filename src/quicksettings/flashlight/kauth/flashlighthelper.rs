// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2025 Florian RICHER <florian.richer@protonmail.com>
//
// SPDX-License-Identifier: GPL-2.0-or-later

use std::collections::BTreeMap;
use std::fmt;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;

/// KAuth helper identifier from `KAUTH_HELPER_MAIN`.
pub const HELPER_ID: &str = "org.kde.plasma.mobileshell.flashlighthelper";

/// Value stored in `HelperArgs` (analogous to `QVariant`).
#[derive(Debug, Clone, PartialEq)]
pub enum HelperValue {
    String(String),
    Int(i64),
    UInt(u64),
    Float(f64),
    Bool(bool),
    Bytes(Vec<u8>),
}

impl HelperValue {
    /// Converts this value to a UTF-8 string, matching `QVariant::toString().toUtf8()`.
    pub fn to_string_value(&self) -> String {
        match self {
            Self::String(value) => value.clone(),
            Self::Int(value) => value.to_string(),
            Self::UInt(value) => value.to_string(),
            Self::Float(value) => value.to_string(),
            Self::Bool(value) => value.to_string(),
            Self::Bytes(value) => String::from_utf8_lossy(value).into_owned(),
        }
    }
}

impl fmt::Display for HelperValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_string_value())
    }
}

impl From<String> for HelperValue {
    fn from(value: String) -> Self {
        Self::String(value)
    }
}

impl From<&str> for HelperValue {
    fn from(value: &str) -> Self {
        Self::String(value.to_string())
    }
}

impl From<i32> for HelperValue {
    fn from(value: i32) -> Self {
        Self::Int(i64::from(value))
    }
}

impl From<i64> for HelperValue {
    fn from(value: i64) -> Self {
        Self::Int(value)
    }
}

impl From<u64> for HelperValue {
    fn from(value: u64) -> Self {
        Self::UInt(value)
    }
}

impl From<f64> for HelperValue {
    fn from(value: f64) -> Self {
        Self::Float(value)
    }
}

impl From<bool> for HelperValue {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl From<Vec<u8>> for HelperValue {
    fn from(value: Vec<u8>) -> Self {
        Self::Bytes(value)
    }
}

/// Argument map passed to helper actions (analogous to `QVariantMap`).
pub type HelperArgs = BTreeMap<String, HelperValue>;

/// Reply returned by KAuth helper slots (analogous to `KAuth::ActionReply`).
#[derive(Debug, Clone, PartialEq)]
pub struct ActionReply {
    succeeded: bool,
    error_code: i32,
    error_description: String,
    data: BTreeMap<String, HelperValue>,
}

impl ActionReply {
    /// Equivalent to `KAuth::ActionReply::SuccessReply()`.
    pub fn success_reply() -> Self {
        Self {
            succeeded: true,
            error_code: 0,
            error_description: String::new(),
            data: BTreeMap::new(),
        }
    }

    /// Equivalent to `KAuth::ActionReply::HelperErrorReply()`.
    pub fn helper_error_reply() -> Self {
        Self {
            succeeded: false,
            error_code: -1,
            error_description: String::new(),
            data: BTreeMap::new(),
        }
    }

    /// Equivalent to `KAuth::ActionReply::HelperErrorReply(int errorCode)`.
    pub fn helper_error_reply_with_code(error_code: i32) -> Self {
        Self {
            succeeded: false,
            error_code,
            error_description: String::new(),
            data: BTreeMap::new(),
        }
    }

    pub fn succeeded(&self) -> bool {
        self.succeeded
    }

    pub fn failed(&self) -> bool {
        !self.succeeded
    }

    pub fn error_code(&self) -> i32 {
        self.error_code
    }

    pub fn set_error_code(&mut self, error_code: i32) {
        self.error_code = error_code;
    }

    pub fn error_description(&self) -> &str {
        &self.error_description
    }

    pub fn set_error_description(&mut self, description: impl Into<String>) {
        self.error_description = description.into();
    }

    pub fn data(&self) -> &BTreeMap<String, HelperValue> {
        &self.data
    }

    pub fn set_data(&mut self, data: BTreeMap<String, HelperValue>) {
        self.data = data;
    }

    pub fn add_data(&mut self, key: impl Into<String>, value: HelperValue) {
        self.data.insert(key.into(), value);
    }
}

/// KAuth helper that updates flashlight LED sysfs brightness attributes.
#[derive(Debug, Default, Clone, Copy)]
pub struct FlashlightHelper;

/// Alias preserving the exact C++ class name `Flashlighthelper`.
pub type Flashlighthelper = FlashlightHelper;

impl FlashlightHelper {
    pub fn new() -> Self {
        Self
    }

    /// Sets the `"brightness"` sysfs attribute on the device identified by `args["sysPath"]`.
    pub fn setbrightness(&self, args: &HelperArgs) -> ActionReply {
        let sys_path = args
            .get("sysPath")
            .map(HelperValue::to_string_value)
            .unwrap_or_default();
        let brightness = args
            .get("brightness")
            .map(HelperValue::to_string_value)
            .unwrap_or_default();

        if sys_path.is_empty() {
            return ActionReply::helper_error_reply();
        }

        // NOTE(port): `libudev`'s `udev_device_new_from_syspath` + `udev_device_set_sysattr_value`
        // resolves the sysfs device directory and writes directly to `<sysPath>/brightness`
        // without creating new files; `std::fs::OpenOptions` preserves that exact behavior
        // without requiring a `libudev` C FFI dependency.
        let device_dir = Path::new(&sys_path);
        if !device_dir.is_dir() {
            return ActionReply::helper_error_reply();
        }

        let brightness_attr = device_dir.join("brightness");
        let write_result = OpenOptions::new()
            .write(true)
            .open(&brightness_attr)
            .and_then(|mut file| file.write_all(brightness.as_bytes()));

        match write_result {
            Ok(()) => ActionReply::success_reply(),
            Err(err) => {
                eprintln!("FLASHLIGHTHELPER: Failed to set udev system attribute: {err}");
                ActionReply::helper_error_reply()
            }
        }
    }
}

/// Dispatches helper action requests, mirroring `KAUTH_HELPER_MAIN`.
pub fn kauth_helper_main(action: &str, args: &HelperArgs) -> ActionReply {
    let helper = FlashlightHelper::new();
    match action {
        "setbrightness" => helper.setbrightness(args),
        _ => ActionReply::helper_error_reply(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(name: &str) -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "flashlighthelper_{name}_{}_{}",
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn missing_sys_path_returns_error() {
        let helper = FlashlightHelper::new();
        let args = HelperArgs::new();
        let reply = helper.setbrightness(&args);
        assert!(reply.failed());
    }

    #[test]
    fn nonexistent_sys_path_returns_error() {
        let helper = FlashlightHelper::new();
        let mut args = HelperArgs::new();
        args.insert(
            "sysPath".to_string(),
            HelperValue::from("/nonexistent/flashlight/device/path"),
        );
        args.insert("brightness".to_string(), HelperValue::from("1"));
        let reply = helper.setbrightness(&args);
        assert!(reply.failed());
    }

    #[test]
    fn missing_brightness_attr_file_returns_error_without_creating_file() {
        let dir = unique_temp_dir("no_attr");
        let helper = FlashlightHelper::new();
        let mut args = HelperArgs::new();
        args.insert(
            "sysPath".to_string(),
            HelperValue::from(dir.to_string_lossy().into_owned()),
        );
        args.insert("brightness".to_string(), HelperValue::from("255"));

        let reply = helper.setbrightness(&args);
        assert!(reply.failed());
        assert!(!dir.join("brightness").exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn writes_brightness_to_existing_sysattr_and_succeeds() {
        let dir = unique_temp_dir("write_ok");
        let attr_path = dir.join("brightness");
        fs::write(&attr_path, "0").expect("seed brightness attr");

        let helper = FlashlightHelper::new();
        let mut args = HelperArgs::new();
        args.insert(
            "sysPath".to_string(),
            HelperValue::from(dir.to_string_lossy().into_owned()),
        );
        args.insert("brightness".to_string(), HelperValue::from(128));

        let reply = helper.setbrightness(&args);
        assert!(reply.succeeded());
        assert_eq!(fs::read_to_string(&attr_path).unwrap(), "128");

        let _ = fs::remove_dir_all(&dir);
    }
}
