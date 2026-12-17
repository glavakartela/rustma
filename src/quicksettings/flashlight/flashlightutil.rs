// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

// NOTE(port): KAuth and libudev replaced with pure-Rust sysfs (/sys/class/leds) and a pluggable FlashlightBackend trait;
// org.kde.plasma.mobileshell.flashlighthelper is not ported yet, so SysfsFlashlightBackend writes directly to <sysPath>/brightness.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

pub const TORCH_SUBSYSTEM: &str = "leds";
pub const KAUTH_ACTION_ID: &str = "org.kde.plasma.mobileshell.flashlighthelper.setbrightness";
pub const KAUTH_HELPER_ID: &str = "org.kde.plasma.mobileshell.flashlighthelper";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlashlightError {
    pub code: i32,
    pub message: String,
}

impl FlashlightError {
    pub fn new(code: i32, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl fmt::Display for FlashlightError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "code {}: {}", self.code, self.message)
    }
}

impl std::error::Error for FlashlightError {}

pub trait FlashlightBackend: Send {
    fn enumerate_torch_devices(&self) -> Vec<String>;
    fn read_sysattr(&self, sys_path: &str, attr: &str) -> Option<String>;
    fn set_brightness(&mut self, sys_path: &str, brightness: &str) -> Result<(), FlashlightError>;
}

#[derive(Debug, Clone)]
pub struct SysfsFlashlightBackend {
    leds_dir: PathBuf,
}

impl SysfsFlashlightBackend {
    pub fn new() -> Self {
        Self {
            leds_dir: PathBuf::from("/sys/class").join(TORCH_SUBSYSTEM),
        }
    }

    pub fn with_leds_dir(leds_dir: impl Into<PathBuf>) -> Self {
        Self {
            leds_dir: leds_dir.into(),
        }
    }
}

impl Default for SysfsFlashlightBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl FlashlightBackend for SysfsFlashlightBackend {
    fn enumerate_torch_devices(&self) -> Vec<String> {
        let Ok(entries) = fs::read_dir(&self.leds_dir) else {
            return Vec::new();
        };

        let mut paths = Vec::new();
        for entry in entries.flatten() {
            let file_name = entry.file_name();
            let name = file_name.to_string_lossy();
            if !(name.ends_with(":torch") || name.ends_with(":flash")) {
                continue;
            }
            let entry_path = entry.path();
            let resolved = fs::canonicalize(&entry_path).unwrap_or(entry_path);
            paths.push(resolved.to_string_lossy().into_owned());
        }
        paths.sort();
        paths
    }

    fn read_sysattr(&self, sys_path: &str, attr: &str) -> Option<String> {
        let content = fs::read_to_string(Path::new(sys_path).join(attr)).ok()?;
        Some(content.trim_end_matches(&['\n', '\r'][..]).to_string())
    }

    fn set_brightness(&mut self, sys_path: &str, brightness: &str) -> Result<(), FlashlightError> {
        let brightness_path = Path::new(sys_path).join("brightness");
        fs::write(&brightness_path, brightness).map_err(|err| {
            FlashlightError::new(
                err.raw_os_error().unwrap_or(1),
                format!("Failed to write {}: {}", brightness_path.display(), err),
            )
        })
    }
}

type TorchChangedHandler = Box<dyn FnMut(bool) + Send + 'static>;

pub struct FlashlightUtil {
    backend: Box<dyn FlashlightBackend>,
    device_sys_path: Option<String>,
    max_brightness: Option<String>,
    is_available: bool,
    torch_enabled: bool,
    torch_changed_handlers: Vec<TorchChangedHandler>,
}

impl FlashlightUtil {
    pub fn new() -> Self {
        Self::with_backend(Box::new(SysfsFlashlightBackend::new()))
    }

    pub fn with_backend(backend: Box<dyn FlashlightBackend>) -> Self {
        let mut util = Self {
            backend,
            device_sys_path: None,
            max_brightness: None,
            is_available: false,
            torch_enabled: false,
            torch_changed_handlers: Vec::new(),
        };
        util.find_torch_device();
        util
    }

    pub fn instance() -> &'static Mutex<FlashlightUtil> {
        static INSTANCE: OnceLock<Mutex<FlashlightUtil>> = OnceLock::new();
        INSTANCE.get_or_init(|| Mutex::new(FlashlightUtil::new()))
    }

    pub fn toggle_torch(&mut self) {
        if !self.is_available() {
            eprintln!("Flashlight not available");
            return;
        }

        let (Some(sys_path), Some(max_brightness)) = (
            self.device_sys_path.as_deref(),
            self.max_brightness.as_deref(),
        ) else {
            eprintln!("Flashlight not available");
            return;
        };

        let brightness = if self.torch_enabled {
            "0"
        } else {
            max_brightness
        };

        if let Err(err) = self.backend.set_brightness(sys_path, brightness) {
            eprintln!(
                "Flashlight can't be toggled: kauth returned an error code: {}  message:  {}",
                err.code, err.message
            );
            return;
        }

        self.torch_enabled = !self.torch_enabled;
        for handler in &mut self.torch_changed_handlers {
            handler(self.torch_enabled);
        }
    }

    pub fn torch_enabled(&self) -> bool {
        self.torch_enabled
    }

    pub fn is_available(&self) -> bool {
        self.is_available
    }

    pub fn on_torch_changed<F>(&mut self, handler: F)
    where
        F: FnMut(bool) + Send + 'static,
    {
        self.torch_changed_handlers.push(Box::new(handler));
    }

    fn find_torch_device(&mut self) {
        self.device_sys_path = None;
        self.max_brightness = None;
        self.is_available = false;

        let devices = self.backend.enumerate_torch_devices();
        let mut selected_device: Option<String> = None;

        for path in devices {
            eprintln!("Found flashlight device :  {}", path);
            selected_device = Some(path.clone());

            let Some(color) = self.backend.read_sysattr(&path, "color") else {
                continue;
            };

            eprintln!("Flash color :  {}", color);

            if color == "white" {
                break;
            }
        }

        let Some(device) = selected_device else {
            eprintln!("No flashlight device found");
            return;
        };

        let Some(max_brightness) = self.backend.read_sysattr(&device, "max_brightness") else {
            eprintln!("Failed to read max_brightness from udev device");
            return;
        };

        eprintln!("Flash maxBrightness :  {}", max_brightness);

        let Some(brightness) = self.backend.read_sysattr(&device, "brightness") else {
            eprintln!("Failed to read brightness from udev device");
            return;
        };

        eprintln!("Flash brightness :  {}", brightness);

        self.max_brightness = Some(max_brightness);
        self.device_sys_path = Some(device);
        self.is_available = true;
        self.torch_enabled = brightness != "0";
    }
}

impl Default for FlashlightUtil {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex as StdMutex};

    struct MockBackend {
        devices: Vec<String>,
        attrs: HashMap<(String, String), String>,
        writes: Arc<StdMutex<Vec<(String, String)>>>,
        fail_write: bool,
    }

    impl FlashlightBackend for MockBackend {
        fn enumerate_torch_devices(&self) -> Vec<String> {
            self.devices.clone()
        }

        fn read_sysattr(&self, sys_path: &str, attr: &str) -> Option<String> {
            self.attrs
                .get(&(sys_path.to_string(), attr.to_string()))
                .cloned()
        }

        fn set_brightness(
            &mut self,
            sys_path: &str,
            brightness: &str,
        ) -> Result<(), FlashlightError> {
            if self.fail_write {
                return Err(FlashlightError::new(13, "permission denied"));
            }
            self.writes
                .lock()
                .unwrap()
                .push((sys_path.to_string(), brightness.to_string()));
            Ok(())
        }
    }

    #[test]
    fn selects_white_torch_and_toggles() {
        let writes = Arc::new(StdMutex::new(Vec::new()));
        let mut attrs = HashMap::new();
        attrs.insert(
            ("/sys/devices/led:flash".into(), "color".into()),
            "amber".into(),
        );
        attrs.insert(
            ("/sys/devices/led:torch".into(), "color".into()),
            "white".into(),
        );
        attrs.insert(
            ("/sys/devices/led:torch".into(), "max_brightness".into()),
            "255".into(),
        );
        attrs.insert(
            ("/sys/devices/led:torch".into(), "brightness".into()),
            "0".into(),
        );

        let backend = MockBackend {
            devices: vec![
                "/sys/devices/led:flash".into(),
                "/sys/devices/led:torch".into(),
            ],
            attrs,
            writes: Arc::clone(&writes),
            fail_write: false,
        };

        let mut util = FlashlightUtil::with_backend(Box::new(backend));
        assert!(util.is_available());
        assert!(!util.torch_enabled());

        let events = Arc::new(StdMutex::new(Vec::new()));
        let events_clone = Arc::clone(&events);
        util.on_torch_changed(move |state| events_clone.lock().unwrap().push(state));

        util.toggle_torch();
        assert!(util.torch_enabled());
        util.toggle_torch();
        assert!(!util.torch_enabled());

        assert_eq!(
            *writes.lock().unwrap(),
            vec![
                ("/sys/devices/led:torch".into(), "255".into()),
                ("/sys/devices/led:torch".into(), "0".into()),
            ]
        );
        assert_eq!(*events.lock().unwrap(), vec![true, false]);
    }

    #[test]
    fn unavailable_when_no_devices_or_missing_attrs() {
        let backend = MockBackend {
            devices: Vec::new(),
            attrs: HashMap::new(),
            writes: Arc::new(StdMutex::new(Vec::new())),
            fail_write: false,
        };
        let mut util = FlashlightUtil::with_backend(Box::new(backend));
        assert!(!util.is_available());
        assert!(!util.torch_enabled());
        util.toggle_torch();
        assert!(!util.torch_enabled());
    }

    #[test]
    fn toggle_does_not_flip_state_on_error() {
        let mut attrs = HashMap::new();
        attrs.insert(
            ("/sys/devices/led:torch".into(), "color".into()),
            "white".into(),
        );
        attrs.insert(
            ("/sys/devices/led:torch".into(), "max_brightness".into()),
            "100".into(),
        );
        attrs.insert(
            ("/sys/devices/led:torch".into(), "brightness".into()),
            "100".into(),
        );

        let backend = MockBackend {
            devices: vec!["/sys/devices/led:torch".into()],
            attrs,
            writes: Arc::new(StdMutex::new(Vec::new())),
            fail_write: true,
        };
        let mut util = FlashlightUtil::with_backend(Box::new(backend));
        assert!(util.is_available());
        assert!(util.torch_enabled());
        util.toggle_torch();
        assert!(util.torch_enabled());
    }
}
