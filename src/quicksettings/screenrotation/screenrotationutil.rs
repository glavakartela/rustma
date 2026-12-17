// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2022-2023 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use crate::components_rotationplugin_sensorproxy::SensorProxy;

type SignalHandlers = Rc<RefCell<Vec<Box<dyn FnMut()>>>>;

fn emit_signal(handlers: &SignalHandlers) {
    let mut current = std::mem::take(&mut *handlers.borrow_mut());
    for handler in &mut current {
        handler();
    }
    let mut guard = handlers.borrow_mut();
    current.append(&mut *guard);
    *guard = current;
}

/// Auto-rotate policy matching `KScreen::Output::AutoRotatePolicy`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum AutoRotatePolicy {
    #[default]
    Never = 0,
    InTabletMode = 1,
    Always = 2,
}

/// Output entry matching `KScreen::Output` fields used by `ScreenRotationUtil`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    id: u64,
    auto_rotate_policy: AutoRotatePolicy,
}

impl Output {
    /// Creates an output with the given identifier and auto-rotate policy.
    pub fn new(id: u64, auto_rotate_policy: AutoRotatePolicy) -> Self {
        Self {
            id,
            auto_rotate_policy,
        }
    }

    /// Returns the output identifier.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Returns the output's auto-rotate policy.
    pub fn auto_rotate_policy(&self) -> AutoRotatePolicy {
        self.auto_rotate_policy
    }

    /// Updates the output's auto-rotate policy.
    pub fn set_auto_rotate_policy(&mut self, policy: AutoRotatePolicy) {
        self.auto_rotate_policy = policy;
    }
}

/// Screen configuration matching `KScreen::Config`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Config {
    outputs: Vec<Output>,
}

impl Config {
    /// Creates a configuration containing the given outputs.
    pub fn new(outputs: Vec<Output>) -> Self {
        Self { outputs }
    }

    /// Returns all outputs in this configuration.
    pub fn outputs(&self) -> &[Output] {
        &self.outputs
    }

    /// Returns a mutable slice of all outputs in this configuration.
    pub fn outputs_mut(&mut self) -> &mut [Output] {
        &mut self.outputs
    }

    /// Adds an output to this configuration.
    pub fn add_output(&mut self, output: Output) {
        self.outputs.push(output);
    }
}

/// Backend interface abstracting `KScreen::{GetConfigOperation, SetConfigOperation, ConfigMonitor}`.
pub trait KScreenBackend {
    /// Requests the current `KScreen::Config`, returning `None` if unavailable.
    fn get_config(&mut self) -> Option<Config>;

    /// Registers a retrieved configuration with `KScreen::ConfigMonitor`.
    fn add_config_to_monitor(&mut self, _config: &Config) {}

    /// Applies an updated configuration via `KScreen::SetConfigOperation`.
    /// Returns `true` if the operation completed synchronously.
    fn set_config(&mut self, _config: &Config) -> bool {
        true
    }
}

/// Default `KScreenBackend` used when no platform KScreen service is attached.
#[derive(Debug, Default)]
pub struct DefaultKScreenBackend;

impl DefaultKScreenBackend {
    /// Creates a new default KScreen backend.
    pub fn new() -> Self {
        Self
    }
}

impl KScreenBackend for DefaultKScreenBackend {
    fn get_config(&mut self) -> Option<Config> {
        // NOTE(port): KDE KScreen's async D-Bus GetConfigOperation is not wired directly in pure Rust;
        // callers with a live KScreen integration should inject a KScreenBackend or call `config_retrieved`.
        None
    }
}

/// Utility for querying and toggling auto-screen-rotation across KScreen outputs.
pub struct ScreenRotationUtil {
    config: Option<Config>,
    sensor_proxy: SensorProxy,
    backend: Box<dyn KScreenBackend>,
    pending_set_requests: VecDeque<bool>,
    auto_screen_rotation_enabled_changed_handlers: SignalHandlers,
    available_changed_handlers: SignalHandlers,
}

impl ScreenRotationUtil {
    /// Creates a `ScreenRotationUtil` using `DefaultKScreenBackend`.
    pub fn new() -> Self {
        Self::with_backend(DefaultKScreenBackend::new())
    }

    /// Creates a `ScreenRotationUtil` backed by the given `KScreenBackend`.
    pub fn with_backend<B: KScreenBackend + 'static>(mut backend: B) -> Self {
        let auto_screen_rotation_enabled_changed_handlers = Rc::new(RefCell::new(Vec::new()));
        let available_changed_handlers = Rc::new(RefCell::new(Vec::new()));

        let mut sensor_proxy = SensorProxy::new();
        let available_handlers_clone = Rc::clone(&available_changed_handlers);
        sensor_proxy.on_available_changed(move || {
            emit_signal(&available_handlers_clone);
        });

        let initial_config = backend.get_config();

        let mut util = Self {
            config: None,
            sensor_proxy,
            backend: Box::new(backend),
            pending_set_requests: VecDeque::new(),
            auto_screen_rotation_enabled_changed_handlers,
            available_changed_handlers,
        };
        util.config_retrieved(initial_config);
        util
    }

    /// Returns `true` when a KScreen configuration is loaded and no output has `AutoRotatePolicy::Never`.
    pub fn auto_screen_rotation_enabled(&self) -> bool {
        let Some(config) = &self.config else {
            return false;
        };

        for output in config.outputs() {
            if output.auto_rotate_policy() == AutoRotatePolicy::Never {
                return false;
            }
        }

        true
    }

    /// Schedules updating auto-screen-rotation for all outputs.
    pub fn set_auto_screen_rotation_enabled(&mut self, value: bool) {
        // Don't execute immediately, in case the screen rotation
        // deletes the caller mid-function call, causing a crash.
        self.pending_set_requests.push_back(value);
    }

    /// Returns whether an orientation sensor is available via `SensorProxy`.
    pub fn is_available(&self) -> bool {
        self.sensor_proxy.available()
    }

    /// Connects a handler to the `autoScreenRotationEnabledChanged` signal.
    pub fn on_auto_screen_rotation_enabled_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.auto_screen_rotation_enabled_changed_handlers
            .borrow_mut()
            .push(Box::new(handler));
    }

    /// Connects a handler to the `availableChanged` signal.
    pub fn on_available_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.available_changed_handlers
            .borrow_mut()
            .push(Box::new(handler));
    }

    /// Handles completion of `KScreen::GetConfigOperation`.
    pub fn config_retrieved(&mut self, config: Option<Config>) {
        let Some(config) = config else {
            eprintln!("screenrotationutil: Unable to obtain kscreen config");
            self.config = None;
            return;
        };

        self.backend.add_config_to_monitor(&config);
        self.config = Some(config);

        // trigger update
        emit_signal(&self.auto_screen_rotation_enabled_changed_handlers);
    }

    /// Handles `KScreen::ConfigMonitor::configurationChanged`.
    pub fn configuration_changed(&mut self) {
        emit_signal(&self.auto_screen_rotation_enabled_changed_handlers);
    }

    /// Handles `KScreen::Config::outputAdded`.
    pub fn output_added(&mut self, output: Option<Output>) {
        if let (Some(config), Some(output)) = (self.config.as_mut(), output) {
            if let Some(existing) = config.outputs.iter_mut().find(|o| o.id == output.id) {
                *existing = output;
            } else {
                config.outputs.push(output);
            }
            emit_signal(&self.auto_screen_rotation_enabled_changed_handlers);
        }
    }

    /// Handles `KScreen::Config::outputRemoved`.
    pub fn output_removed(&mut self, output_id: u64) {
        if let Some(config) = self.config.as_mut() {
            let before = config.outputs.len();
            config.outputs.retain(|o| o.id != output_id);
            if config.outputs.len() != before {
                emit_signal(&self.auto_screen_rotation_enabled_changed_handlers);
            }
        }
    }

    /// Handles `KScreen::Output::autoRotatePolicyChanged`.
    pub fn output_auto_rotate_policy_changed(&mut self, output_id: u64, policy: AutoRotatePolicy) {
        if let Some(config) = self.config.as_mut() {
            if let Some(output) = config.outputs.iter_mut().find(|o| o.id == output_id) {
                output.set_auto_rotate_policy(policy);
            }
        }
        emit_signal(&self.auto_screen_rotation_enabled_changed_handlers);
    }

    /// Handles completion of `KScreen::SetConfigOperation`.
    pub fn config_set_finished(&mut self) {
        emit_signal(&self.auto_screen_rotation_enabled_changed_handlers);
    }

    /// Processes pending sensor events and deferred `set_auto_screen_rotation_enabled` requests.
    pub fn process_pending_events(&mut self) {
        self.sensor_proxy.process_pending_events();

        while let Some(value) = self.pending_set_requests.pop_front() {
            self.actually_set_auto_screen_rotation_enabled(value);
        }
    }

    /// Returns a shared reference to the underlying `SensorProxy`.
    pub fn sensor_proxy(&self) -> &SensorProxy {
        &self.sensor_proxy
    }

    /// Returns a mutable reference to the underlying `SensorProxy`.
    pub fn sensor_proxy_mut(&mut self) -> &mut SensorProxy {
        &mut self.sensor_proxy
    }

    /// Returns a shared reference to the KScreen backend.
    pub fn backend(&self) -> &dyn KScreenBackend {
        &*self.backend
    }

    /// Returns a mutable reference to the KScreen backend.
    pub fn backend_mut(&mut self) -> &mut dyn KScreenBackend {
        &mut *self.backend
    }

    fn actually_set_auto_screen_rotation_enabled(&mut self, value: bool) {
        let Some(config) = self.config.as_mut() else {
            return;
        };

        let policy = if value {
            AutoRotatePolicy::Always
        } else {
            AutoRotatePolicy::Never
        };

        for output in config.outputs_mut() {
            if output.auto_rotate_policy() != policy {
                output.set_auto_rotate_policy(policy);
            }
        }

        let updated_config = config.clone();
        if self.backend.set_config(&updated_config) {
            self.config_set_finished();
        }
    }
}

impl Default for ScreenRotationUtil {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    struct MockKScreenBackend {
        initial: Option<Config>,
        monitored: Rc<RefCell<Vec<Config>>>,
        applied: Rc<RefCell<Vec<Config>>>,
        sync_finish: bool,
    }

    impl MockKScreenBackend {
        fn new(initial: Option<Config>) -> Self {
            Self {
                initial,
                monitored: Rc::new(RefCell::new(Vec::new())),
                applied: Rc::new(RefCell::new(Vec::new())),
                sync_finish: true,
            }
        }
    }

    impl KScreenBackend for MockKScreenBackend {
        fn get_config(&mut self) -> Option<Config> {
            self.initial.take()
        }

        fn add_config_to_monitor(&mut self, config: &Config) {
            self.monitored.borrow_mut().push(config.clone());
        }

        fn set_config(&mut self, config: &Config) -> bool {
            self.applied.borrow_mut().push(config.clone());
            self.sync_finish
        }
    }

    #[test]
    fn disabled_when_no_config() {
        let util = ScreenRotationUtil::with_backend(MockKScreenBackend::new(None));
        assert!(!util.auto_screen_rotation_enabled());
    }

    #[test]
    fn enabled_only_when_no_output_has_never_policy() {
        let cfg = Config::new(vec![
            Output::new(1, AutoRotatePolicy::Always),
            Output::new(2, AutoRotatePolicy::Never),
        ]);
        let mut util = ScreenRotationUtil::with_backend(MockKScreenBackend::new(Some(cfg)));
        assert!(!util.auto_screen_rotation_enabled());

        util.output_auto_rotate_policy_changed(2, AutoRotatePolicy::InTabletMode);
        assert!(util.auto_screen_rotation_enabled());
    }

    #[test]
    fn set_auto_screen_rotation_defers_until_process_pending_events() {
        let cfg = Config::new(vec![
            Output::new(1, AutoRotatePolicy::Never),
            Output::new(2, AutoRotatePolicy::Always),
        ]);
        let backend = MockKScreenBackend::new(Some(cfg));
        let applied = Rc::clone(&backend.applied);
        let monitored = Rc::clone(&backend.monitored);
        let mut util = ScreenRotationUtil::with_backend(backend);

        assert_eq!(monitored.borrow().len(), 1);

        let changes = Rc::new(Cell::new(0));
        let changes_clone = Rc::clone(&changes);
        util.on_auto_screen_rotation_enabled_changed(move || {
            changes_clone.set(changes_clone.get() + 1);
        });

        util.set_auto_screen_rotation_enabled(true);
        assert!(!util.auto_screen_rotation_enabled());
        assert!(applied.borrow().is_empty());
        assert_eq!(changes.get(), 0);

        util.process_pending_events();
        assert!(util.auto_screen_rotation_enabled());
        assert_eq!(applied.borrow().len(), 1);
        assert_eq!(changes.get(), 1);

        util.set_auto_screen_rotation_enabled(false);
        util.process_pending_events();
        assert!(!util.auto_screen_rotation_enabled());
        assert_eq!(applied.borrow().len(), 2);
        assert_eq!(changes.get(), 2);
    }

    #[test]
    fn output_added_triggers_change() {
        let cfg = Config::new(vec![Output::new(1, AutoRotatePolicy::Always)]);
        let mut util = ScreenRotationUtil::with_backend(MockKScreenBackend::new(Some(cfg)));

        let changes = Rc::new(Cell::new(0));
        let changes_clone = Rc::clone(&changes);
        util.on_auto_screen_rotation_enabled_changed(move || {
            changes_clone.set(changes_clone.get() + 1);
        });

        util.output_added(Some(Output::new(2, AutoRotatePolicy::Never)));
        assert!(!util.auto_screen_rotation_enabled());
        assert_eq!(changes.get(), 1);
    }
}
