// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2025 Micah Stanley <stanleymicah@proton.me>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Port of `components/rotationplugin/rotationutil.cpp`.
//!
//! KScreen and SensorProxy are C++/Qt integrations in the source project and
//! have no Rust implementations in this crate. The backend traits below expose
//! their operations and signal notifications to the utility without adding Qt.

use std::collections::HashSet;

use crate::components_dpmsplugin_dpmsutil::{DpmsMode, ScreenId};

/// Rotation exposed by the original `RotationUtil` QML properties.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Rotation {
    Portrait = 0,
    LandscapeLeft = 1,
    UpsideDown = 2,
    LandscapeRight = 3,
}

/// Orientation values reported by `iio-sensor-proxy`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SensorOrientation {
    Undefined,
    TopUp,
    TopDown,
    LeftUp,
    RightUp,
}

/// KScreen output rotation values used by the utility.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputRotation {
    None,
    Inverted,
    Left,
    Right,
    Other(i32),
}

/// The auto-rotation policy is relevant here only when it is `Never`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutoRotatePolicy {
    Never,
    Other(i32),
}

/// State of a KScreen output relevant to rotation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Output {
    pub id: u64,
    pub rotation: OutputRotation,
    pub auto_rotate_policy: AutoRotatePolicy,
}

/// Interface to the KScreen configuration and output operations.
pub trait KScreenBackend {
    /// Starts the source-equivalent asynchronous `GetConfigOperation`.
    fn request_config(&mut self);

    /// Sets the output rotation before the configuration is applied.
    fn set_output_rotation(&mut self, output_id: u64, rotation: OutputRotation);

    /// Starts the source-equivalent asynchronous `SetConfigOperation`.
    fn apply_config(&mut self);
}

/// Interface to the source `SensorProxy`.
pub trait SensorProxyBackend {
    fn available(&self) -> bool;
    fn orientation(&self) -> SensorOrientation;
    fn claimed(&self) -> bool;
    fn claim_accelerometer(&mut self);
    fn release_accelerometer(&mut self);
}

/// Rotation utility state and signal handlers.
pub struct RotationUtil {
    kscreen: Box<dyn KScreenBackend>,
    sensor_proxy: Box<dyn SensorProxyBackend>,
    config: Option<Vec<Option<Output>>>,
    screens: HashSet<ScreenId>,
    screens_off: HashSet<ScreenId>,
    show_rotation_button: bool,
    rotate_to: OutputRotation,
    device_rotation: Rotation,
    current_rotation: Rotation,
    rotation_changed_handlers: Vec<Box<dyn FnMut()>>,
}

impl RotationUtil {
    /// Constructs the utility and requests the KScreen configuration.
    ///
    /// The source constructor starts a `GetConfigOperation`; its completion is
    /// delivered to [`Self::config_retrieved`] by the backend integration.
    pub fn new<K, S>(kscreen: K, sensor_proxy: S) -> Self
    where
        K: KScreenBackend + 'static,
        S: SensorProxyBackend + 'static,
    {
        let mut utility = Self {
            kscreen: Box::new(kscreen),
            sensor_proxy: Box::new(sensor_proxy),
            config: None,
            screens: HashSet::new(),
            screens_off: HashSet::new(),
            show_rotation_button: false,
            rotate_to: OutputRotation::None,
            device_rotation: Rotation::Portrait,
            current_rotation: Rotation::Portrait,
            rotation_changed_handlers: Vec::new(),
        };
        utility.kscreen.request_config();
        utility
    }

    /// Registers a handler corresponding to the original `rotationChanged` signal.
    pub fn on_rotation_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.rotation_changed_handlers.push(Box::new(handler));
    }

    /// Whether the UI should show the rotate-to-suggested-rotation button.
    pub fn show_rotation_button(&self) -> bool {
        self.show_rotation_button
    }

    /// Orientation reported by the accelerometer mapped to the public rotation.
    pub fn device_rotation(&self) -> Rotation {
        self.device_rotation
    }

    /// Current rotation of the first output whose policy is `Never`.
    pub fn current_rotation(&self) -> Rotation {
        self.current_rotation
    }

    /// Port of `RotationUtil::rotateToSuggestedRotation()`.
    pub fn rotate_to_suggested_rotation(&mut self) {
        if self.config.is_none() || !self.show_rotation_button {
            return;
        }

        let Some(outputs) = self.config.as_mut() else {
            return;
        };
        if outputs.is_empty() {
            return;
        }

        // HACK: Assume the output we care about is the first device.
        for output in outputs.iter_mut().flatten() {
            output.rotation = self.rotate_to;
            self.kscreen.set_output_rotation(output.id, self.rotate_to);
        }

        self.kscreen.apply_config();
    }

    /// Completes the asynchronous KScreen configuration request.
    ///
    /// A failed request triggers another request, matching the source retry
    /// behavior. `None` output entries preserve the null-output cases handled
    /// by the original implementation.
    pub fn config_retrieved(&mut self, config: Option<Vec<Option<Output>>>) {
        let Some(config) = config else {
            self.kscreen.request_config();
            return;
        };

        self.config = Some(config);
        self.update_sensor_claim();
    }

    /// Notifies the utility that the asynchronous configuration apply finished.
    pub fn config_apply_finished(&mut self) {
        self.update_show_rotation_button();
    }

    /// Adds an output to the active configuration and updates the sensor claim.
    pub fn output_added(&mut self, output: Option<Output>) {
        if let Some(config) = self.config.as_mut() {
            config.push(output);
            self.update_sensor_claim();
        }
    }

    /// Removes an output from the active configuration and updates the sensor claim.
    pub fn output_removed(&mut self, output_id: u64) {
        if let Some(config) = self.config.as_mut() {
            config.retain(|output| output.is_none_or(|item| item.id != output_id));
            self.update_sensor_claim();
        }
    }

    /// Updates an output's auto-rotation policy and reevaluates sensor ownership.
    pub fn output_auto_rotate_policy_changed(&mut self, output_id: u64, policy: AutoRotatePolicy) {
        if let Some(config) = self.config.as_mut() {
            for output in config.iter_mut().flatten() {
                if output.id == output_id {
                    output.auto_rotate_policy = policy;
                }
            }
            self.update_sensor_claim();
        }
    }

    /// Notifies the utility that the sensor orientation or availability changed.
    pub fn sensor_changed(&mut self) {
        self.update_show_rotation_button();
    }

    /// Adds a screen, matching `QGuiApplication::screenAdded`.
    pub fn screen_added(&mut self, screen: ScreenId) {
        self.screens.insert(screen);
        self.update_sensor_claim();
    }

    /// Removes a screen, matching `QGuiApplication::screenRemoved`.
    pub fn screen_removed(&mut self, screen: ScreenId) {
        self.screens.remove(&screen);
        self.screens_off.remove(&screen);
        self.update_sensor_claim();
    }

    /// Updates a screen's DPMS state, matching `KScreen::Dpms::modeChanged`.
    pub fn dpms_mode_changed(&mut self, mode: DpmsMode, screen: ScreenId) {
        if mode == DpmsMode::On {
            self.screens_off.remove(&screen);
        } else {
            self.screens_off.insert(screen);
        }
        self.update_sensor_claim();
    }

    fn any_display_on(&self) -> bool {
        self.screens
            .iter()
            .any(|screen| !self.screens_off.contains(screen))
    }

    fn sensor_needed(&self) -> bool {
        if self.config.is_none() || !self.any_display_on() {
            return false;
        }

        // same outputs as in update_show_rotation_button()
        self.config
            .as_ref()
            .into_iter()
            .flatten()
            .flatten()
            .any(|output| output.auto_rotate_policy == AutoRotatePolicy::Never)
    }

    /// Keeping the accelerometer claimed makes iio-sensor-proxy stream it,
    /// also while suspended.
    fn update_sensor_claim(&mut self) {
        if self.sensor_needed() {
            self.sensor_proxy.claim_accelerometer();
        } else {
            self.sensor_proxy.release_accelerometer();
        }
        self.update_show_rotation_button();
    }

    fn update_show_rotation_button(&mut self) {
        if self.config.is_none() {
            return;
        }

        if !self.sensor_proxy.claimed() {
            self.show_rotation_button = false;
            self.emit_rotation_changed();
            return;
        }

        let orientation = self.sensor_proxy.orientation();
        if !self.sensor_proxy.available() || orientation == SensorOrientation::Undefined {
            return;
        }

        self.rotate_to = map_reading_orientation(orientation);
        self.device_rotation = map_rotation(self.rotate_to);

        let Some(outputs) = self.config.as_ref() else {
            return;
        };
        if outputs.is_empty() {
            self.show_rotation_button = false;
            self.emit_rotation_changed();
            return;
        }

        // HACK: Assume the output we care about is the first device.
        for output in outputs.iter().flatten() {
            if output.auto_rotate_policy != AutoRotatePolicy::Never {
                // only check displays that have autorotate on
                continue;
            }
            self.current_rotation = map_rotation(output.rotation);
            self.show_rotation_button = output.rotation != self.rotate_to;
            self.emit_rotation_changed();
            return;
        }

        self.show_rotation_button = false;
        self.emit_rotation_changed();
    }

    fn emit_rotation_changed(&mut self) {
        for handler in &mut self.rotation_changed_handlers {
            handler();
        }
    }
}

fn map_reading_orientation(orientation: SensorOrientation) -> OutputRotation {
    match orientation {
        SensorOrientation::TopUp | SensorOrientation::Undefined => OutputRotation::None,
        SensorOrientation::TopDown => OutputRotation::Inverted,
        SensorOrientation::LeftUp => OutputRotation::Left,
        SensorOrientation::RightUp => OutputRotation::Right,
    }
}

fn map_rotation(rotation: OutputRotation) -> Rotation {
    match rotation {
        OutputRotation::Left => Rotation::LandscapeLeft,
        OutputRotation::Inverted => Rotation::UpsideDown,
        OutputRotation::Right => Rotation::LandscapeRight,
        OutputRotation::None | OutputRotation::Other(_) => Rotation::Portrait,
    }
}
