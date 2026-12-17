// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2023 by Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Port of `initialstart/modules/prepare/prepareutil.cpp`.
//!
//! The source class retrieves the KScreen configuration asynchronously, reads
//! the scale of the primary output from it, and writes a new scale back through
//! a `KScreen::SetConfigOperation`. KScreen is a C++/Qt integration without a
//! Rust binding in this crate, so the configuration operations are reached
//! through [`PrepareBackend`]; the output selection, the scaling conversion and
//! the signal notification stay in this module.

/// KScreen output data used to determine the current scaling.
#[derive(Clone, Debug, PartialEq)]
pub struct Output {
    pub id: i32,
    pub priority: u32,
    pub scale: f64,
}

/// KScreen configuration as far as this utility needs it.
///
/// `None` entries preserve the null-output cases that the original loop skips.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Config {
    pub outputs: Vec<Option<Output>>,
}

/// Adapter for the KScreen operations used by [`PrepareUtil`].
pub trait PrepareBackend {
    /// Starts the source-equivalent `KScreen::GetConfigOperation`.
    ///
    /// The result of the asynchronous operation is delivered to
    /// [`PrepareUtil::config_retrieved`].
    fn request_config(&mut self);

    /// Adds the retrieved configuration to the source-equivalent
    /// `KScreen::ConfigMonitor`.
    fn add_config_monitor(&mut self);

    /// Applies the configuration, equivalent to the blocking
    /// `KScreen::SetConfigOperation::exec()` in `setScalingInternal`.
    fn apply_config(&mut self, config: &Config);
}

/// Port of the source `PrepareUtil` QObject.
pub struct PrepareUtil {
    backend: Box<dyn PrepareBackend>,
    /// `m_scaling`
    scaling: i32,
    /// `m_output`
    output: i32,
    /// `m_config`
    config: Option<Config>,
    /// Scaling requested while the configuration was not available yet.
    pending_scaling: Option<i32>,
    scaling_changed_handlers: Vec<Box<dyn FnMut()>>,
    using_dark_theme_changed_handlers: Vec<Box<dyn FnMut()>>,
}

impl PrepareUtil {
    /// Equivalent to the source constructor: stores the backend and starts the
    /// first `KScreen::GetConfigOperation`.
    ///
    /// The C++ constructor leaves `m_scaling` unset until the asynchronous
    /// configuration arrives; it is initialized to the neutral `100` the source
    /// falls back to when no output is found so the property stays readable.
    pub fn new<B: PrepareBackend + 'static>(backend: B) -> Self {
        let mut util = Self {
            backend: Box::new(backend),
            scaling: 100,
            output: 0,
            config: None,
            pending_scaling: None,
            scaling_changed_handlers: Vec::new(),
            using_dark_theme_changed_handlers: Vec::new(),
        };
        util.init_kscreen();
        util
    }

    /// Port of `PrepareUtil::scaling`.
    pub fn scaling(&self) -> i32 {
        self.scaling
    }

    /// Port of `PrepareUtil::setScaling`.
    ///
    /// When no configuration has been retrieved yet the request is kept and
    /// applied from [`Self::config_retrieved`], which is the Rust counterpart of
    /// the lambda the source passes to `initKScreen`.
    pub fn set_scaling(&mut self, scaling: i32) {
        if self.config.is_none() {
            self.pending_scaling = Some(scaling);
            self.init_kscreen();
            return;
        }

        self.set_scaling_internal(scaling);
    }

    /// Port of `PrepareUtil::scalingOptions` (a constant `QStringList`).
    pub fn scaling_options(&self) -> Vec<String> {
        [
            "50%", "75%", "100%", "125%", "150%", "175%", "200%", "225%", "250%", "275%", "300%",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect()
    }

    /// Registers a handler corresponding to the `scalingChanged` signal.
    pub fn on_scaling_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.scaling_changed_handlers.push(Box::new(handler));
    }

    /// Registers a handler corresponding to the `usingDarkThemeChanged` signal.
    ///
    /// The original class declares this signal but never emits it, so handlers
    /// registered here stay dormant, exactly as in the source.
    pub fn on_using_dark_theme_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.using_dark_theme_changed_handlers
            .push(Box::new(handler));
    }

    /// Delivers the result of the asynchronous `KScreen::GetConfigOperation`.
    ///
    /// A missing configuration logs the source message and starts another
    /// request. A successful reply is registered with the config monitor, the
    /// output with the lowest priority value determines the current scaling and
    /// the tracked output, and a scaling requested while the operation was in
    /// flight is applied afterwards (the source callback).
    pub fn config_retrieved(&mut self, config: Option<Config>) {
        let Some(config) = config else {
            eprintln!("PrepareUtil: Failed to get kscreen config, attempting again");
            self.init_kscreen();
            return;
        };

        self.backend.add_config_monitor();

        let mut scaling = 100;

        // To determine the scaling value:
        // Try to take the primary display's scaling, otherwise use the scaling
        // of any of the displays.
        let mut lowest_priority = u32::MAX;
        for output in config.outputs.iter().flatten() {
            if output.priority <= lowest_priority {
                lowest_priority = output.priority;
                scaling = (output.scale * 100.0) as i32;
                self.output = output.id;
            }
        }

        self.config = Some(config);
        self.scaling = scaling;
        self.emit_scaling_changed();

        if let Some(pending_scaling) = self.pending_scaling.take() {
            self.set_scaling_internal(pending_scaling);
        }
    }

    /// Port of `PrepareUtil::initKScreen`.
    ///
    /// The asynchronous request is started here; its completion arrives through
    /// [`Self::config_retrieved`].
    fn init_kscreen(&mut self) {
        self.backend.request_config();
    }

    /// Port of `PrepareUtil::setScalingInternal`.
    fn set_scaling_internal(&mut self, scaling: i32) {
        let Some(config) = self.config.as_mut() else {
            return;
        };

        let scaling_num = f64::from(scaling) / 100.0;

        for output in config.outputs.iter_mut().flatten() {
            if output.id == self.output {
                output.scale = scaling_num;
            }
        }

        self.backend.apply_config(config);

        self.scaling = scaling;
        self.emit_scaling_changed();
    }

    fn emit_scaling_changed(&mut self) {
        for handler in &mut self.scaling_changed_handlers {
            handler();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    #[derive(Default)]
    struct MockState {
        requests: usize,
        monitor_adds: usize,
        applied: Vec<Config>,
    }

    struct MockBackend {
        state: Rc<RefCell<MockState>>,
    }

    impl PrepareBackend for MockBackend {
        fn request_config(&mut self) {
            self.state.borrow_mut().requests += 1;
        }

        fn add_config_monitor(&mut self) {
            self.state.borrow_mut().monitor_adds += 1;
        }

        fn apply_config(&mut self, config: &Config) {
            self.state.borrow_mut().applied.push(config.clone());
        }
    }

    fn util() -> (PrepareUtil, Rc<RefCell<MockState>>) {
        let state = Rc::new(RefCell::new(MockState::default()));
        let util = PrepareUtil::new(MockBackend {
            state: Rc::clone(&state),
        });
        (util, state)
    }

    fn config(outputs: Vec<Option<Output>>) -> Config {
        Config { outputs }
    }

    fn output(id: i32, priority: u32, scale: f64) -> Option<Output> {
        Some(Output {
            id,
            priority,
            scale,
        })
    }

    #[test]
    fn requests_configuration_on_construction() {
        let (util, state) = util();

        assert_eq!(state.borrow().requests, 1);
        assert_eq!(state.borrow().monitor_adds, 0);
        assert!(state.borrow().applied.is_empty());
        assert_eq!(util.scaling(), 100);
    }

    #[test]
    fn scaling_options_match_source_list() {
        let (util, _state) = util();

        assert_eq!(
            util.scaling_options(),
            vec![
                "50%", "75%", "100%", "125%", "150%", "175%", "200%", "225%", "250%", "275%",
                "300%"
            ]
        );
    }

    #[test]
    fn lowest_priority_output_determines_scaling() {
        let (mut util, state) = util();
        let changed = Rc::new(Cell::new(0));
        let counter = Rc::clone(&changed);
        util.on_scaling_changed(move || counter.set(counter.get() + 1));

        util.config_retrieved(Some(config(vec![
            output(7, 1, 1.0),
            None,
            output(9, 2, 1.5),
        ])));

        assert_eq!(state.borrow().monitor_adds, 1);
        assert_eq!(util.scaling(), 100);
        assert_eq!(changed.get(), 1);
    }

    #[test]
    fn later_output_wins_on_equal_priority() {
        let (mut util, _state) = util();

        util.config_retrieved(Some(config(vec![output(1, 0, 1.25), output(2, 0, 1.5)])));

        assert_eq!(util.scaling(), 150);
    }

    #[test]
    fn set_scaling_updates_the_tracked_output() {
        let (mut util, state) = util();
        util.config_retrieved(Some(config(vec![output(7, 1, 1.0), output(9, 2, 1.0)])));

        util.set_scaling(150);

        assert_eq!(util.scaling(), 150);
        let applied = &state.borrow().applied;
        assert_eq!(applied.len(), 1);
        let outputs: Vec<Output> = applied[0].outputs.iter().flatten().cloned().collect();
        assert_eq!(outputs[0].id, 7);
        assert_eq!(outputs[0].scale, 1.5);
        assert_eq!(outputs[1].id, 9);
        assert_eq!(outputs[1].scale, 1.0);
    }

    #[test]
    fn missing_configuration_triggers_another_request() {
        let (mut util, state) = util();

        util.config_retrieved(None);

        assert_eq!(state.borrow().requests, 2);
        assert_eq!(state.borrow().monitor_adds, 0);
        assert!(state.borrow().applied.is_empty());
        assert_eq!(util.scaling(), 100);
    }

    #[test]
    fn scaling_requested_before_configuration_is_applied_afterwards() {
        let (mut util, state) = util();

        util.set_scaling(125);
        assert_eq!(state.borrow().requests, 2);
        assert!(state.borrow().applied.is_empty());

        util.config_retrieved(Some(config(vec![output(3, 0, 1.0)])));

        assert_eq!(util.scaling(), 125);
        let applied = &state.borrow().applied;
        assert_eq!(applied.len(), 1);
        assert_eq!(applied[0].outputs[0].as_ref().unwrap().scale, 1.25);
    }
}
