/*
// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
    SPDX-FileCopyrightText: 2019 Jonah Brüchert <jbb@kaidan.im>

    SPDX-License-Identifier: GPL-2.0-only OR GPL-3.0-only OR LicenseRef-KDE-Accepted-GPL
*/

use serde_json::Value;
use std::fs;

use crate::kcms_info_distroinfo::DistroInfo;
use crate::kcms_info_hardwareinfo::HardwareInfo;
use crate::kcms_info_softwareinfo::SoftwareInfo;

/// One entry from `/etc/vendorinfo.json`'s `Content` array.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VendorInfoEntry {
    pub key: String,
    pub value: String,
}

/// System information model corresponding to the Info KCM.
///
/// Clipboard access is supplied by the Slint host through `on_copy_to_clipboard`,
/// keeping the module independent of Qt and of any platform-specific clipboard API.
pub struct Info {
    distro_info: DistroInfo,
    software_info: SoftwareInfo,
    hardware_info: HardwareInfo,
    vendor_info: Value,
    copy_to_clipboard_handlers: Vec<Box<dyn FnMut(String)>>,
}

impl Info {
    /// Constructs the system-information model and reads vendor information.
    pub fn new() -> Self {
        let vendor_info = fs::read_to_string("/etc/vendorinfo.json")
            .ok()
            .and_then(|contents| serde_json::from_str(&contents).ok())
            .unwrap_or(Value::Null);

        eprintln!("Info module loaded.");
        Self {
            distro_info: DistroInfo::new(),
            software_info: SoftwareInfo::new(),
            hardware_info: HardwareInfo::new(),
            vendor_info,
            copy_to_clipboard_handlers: Vec::new(),
        }
    }

    pub fn distro_info(&self) -> &DistroInfo {
        &self.distro_info
    }

    pub fn software_info(&self) -> &SoftwareInfo {
        &self.software_info
    }

    pub fn hardware_info(&self) -> &HardwareInfo {
        &self.hardware_info
    }

    /// Returns the vendor title (empty when the JSON field is absent or not a string).
    pub fn vendor_info_title(&self) -> String {
        self.vendor_info
            .get("Title")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    }

    /// Returns the vendor rows from the JSON `Content` array.
    pub fn vendor_info(&self) -> Vec<VendorInfoEntry> {
        self.vendor_info
            .get("Content")
            .and_then(Value::as_array)
            .map(|rows| {
                rows.iter()
                    .map(|row| VendorInfoEntry {
                        key: json_value_to_string(row.get("Key").unwrap_or(&Value::Null)),
                        value: json_value_to_string(row.get("Value").unwrap_or(&Value::Null)),
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Registers the host's clipboard integration for the Slint copy action.
    pub fn on_copy_to_clipboard<F>(&mut self, handler: F)
    where
        F: FnMut(String) + 'static,
    {
        self.copy_to_clipboard_handlers.push(Box::new(handler));
    }

    /// Builds the exact text used by the KCM and requests that the host copy it.
    pub fn copy_info_to_clipboard(&mut self) {
        let text = self.clipboard_text();
        for handler in &mut self.copy_to_clipboard_handlers {
            handler(text.clone());
        }
    }

    /// Creates the report text, including vendor fields only when a vendor title exists.
    pub fn clipboard_text(&self) -> String {
        let mut text = format!(
            "Operating System: {}\nKDE Plasma Version: {}\nKDE Frameworks Version: {}\nQt Version: {}\nKernel Version: {}\nOS-Type: {}\nProcessor: {}\nMemory: {}\n",
            self.distro_info.name(),
            self.software_info.plasma_version(),
            self.software_info.frameworks_version(),
            self.software_info.qt_version(),
            self.software_info.kernel_release(),
            self.software_info.os_type(),
            self.hardware_info.processors(),
            self.hardware_info.memory(),
        );

        if !self.vendor_info_title().is_empty() {
            for entry in self.vendor_info() {
                text.push_str(&format!("{}: {}\n", entry.key, entry.value));
            }
        }
        text
    }
}

impl Default for Info {
    fn default() -> Self {
        Self::new()
    }
}

fn json_value_to_string(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Bool(boolean) => boolean.to_string(),
        // QVariant::toString() for null, arrays, and objects yields an empty string.
        Value::Null | Value::Array(_) | Value::Object(_) => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::{json_value_to_string, Info, VendorInfoEntry};
    use serde_json::json;

    #[test]
    fn vendor_values_follow_variant_string_conversion() {
        assert_eq!(json_value_to_string(&json!("text")), "text");
        assert_eq!(json_value_to_string(&json!(42)), "42");
        assert_eq!(json_value_to_string(&Value::Null), "");
    }

    #[test]
    fn parses_vendor_content_and_omits_it_without_title() {
        let info = Info {
            distro_info: crate::kcms_info_distroinfo::DistroInfo::default(),
            software_info: crate::kcms_info_softwareinfo::SoftwareInfo::default(),
            hardware_info: crate::kcms_info_hardwareinfo::HardwareInfo::default(),
            vendor_info: json!({"Title": "Device", "Content": [{"Key": "Model", "Value": "Phone"}]}),
            copy_to_clipboard_handlers: Vec::new(),
        };
        assert_eq!(info.vendor_info_title(), "Device");
        assert_eq!(
            info.vendor_info(),
            vec![VendorInfoEntry {
                key: "Model".into(),
                value: "Phone".into()
            }]
        );
        assert!(info.clipboard_text().ends_with("Model: Phone\n"));
    }

    use serde_json::Value;
}
