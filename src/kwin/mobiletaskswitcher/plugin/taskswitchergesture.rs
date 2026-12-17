// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2024 Micah Stanley <stanleymicah@proton.me>
// SPDX-FileCopyrightText: 2024-2025 Luis Büchi <luis.buechi@kdemail.net>
// SPDX-FileCopyrightText: 2026 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::time::Instant;

/// Squared velocity (px/ms) above which the movement is treated as a flick.
const FLICK_VELOCITY_THRESHOLD: f64 = 0.5 * 0.5;

/// Time constant of the velocity filter (s).
const VELOCITY_FILTER_TIME_CONSTANT: f64 = 0.03;

/// Ratio between the y and x velocity that separates vertical and horizontal flicks.
/// With 1.7, swipes up to ~60 degrees from horizontal are counted as horizontal.
const FLICK_DIRECTION_RATIO: f64 = 1.7;

/// Scrub mode requires the movement to be almost completely horizontal.
const SCRUB_DIRECTION_RATIO: f64 = 3.0;

/// Scrub mode does not start for a fast flick (px/ms).
const SCRUB_MAX_VELOCITY: f64 = 2.5;

/// What the gesture would do if it ended now.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Intent {
    Undecided,       // Undo the gesture
    HorizontalSwipe, // Quick switch to an adjacent task
    TaskSwitcher,    // Open the task drawer
    Home,            // Go to the home screen
}

/// Where the task drawer should move to; the actual offsets are defined by the view.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DrawerPosition {
    Opened,        // Tasks shown in the drawer
    Peek,          // Drawer peeking in, when invoked from the home screen
    OffscreenHome, // Drawer out of view, when invoked from the home screen
    OffscreenTask, // Drawer out of view, when invoked from an app
}

/// What to do now that the gesture has ended.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EndAction {
    Close,                 // Close the switcher, going to the home screen
    ReturnToApp,           // Go back to the app the gesture started in
    ReturnToSwitcher,      // Stay in the opened task drawer
    OpenSwitcher,          // Open the task drawer
    QuickSwitch,           // Switch to an adjacent task
    OpenSwitcherFromScrub, // Leave scrub mode into the opened task drawer
    LaunchScrubbedTask,    // Open the task selected in scrub mode
}

type NoArgHandler = Box<dyn FnMut()>;
type OpacityHandler = Box<dyn FnMut(f64)>;
type DrawerPositionHandler = Box<dyn FnMut(DrawerPosition, bool)>;

/// Interprets a swipe from the bottom screen edge for the task switcher.
///
/// It keeps track of what the gesture currently means (the intent), and requests
/// how the task switcher should react while it is in progress. When the gesture
/// ends, [`end_action`](Self::end_action) tells what should happen.
pub struct TaskSwitcherGesture {
    intent: Intent,
    scrubbing: bool,
    reached_home_threshold: bool,

    // Haptic feedback is only given once per gesture.
    has_vibrated: bool,

    touch_x: f64,
    touch_y: f64,
    x_velocity: f64,
    y_velocity: f64,
    // The first touch event has no velocity yet; it is measured from the second one.
    velocity_known: bool,
    // The touch position the velocity was last measured at, and the time since.
    sample_x: f64,
    sample_y: f64,
    touch_timer: Option<Instant>,

    started_in_app: bool,
    task_drawer_opened: bool,
    tasks_count: i32,

    undo_threshold: f64,
    opened_distance: f64,
    home_threshold: f64,
    home_threshold_hysteresis: f64,
    scrub_distance: f64,
    scrub_max_edge_distance: f64,

    intent_changed_handlers: Vec<NoArgHandler>,
    scrubbing_changed_handlers: Vec<NoArgHandler>,
    touch_changed_handlers: Vec<NoArgHandler>,
    context_changed_handlers: Vec<NoArgHandler>,
    background_opacity_requested_handlers: Vec<OpacityHandler>,
    vibration_requested_handlers: Vec<NoArgHandler>,
    drawer_position_requested_handlers: Vec<DrawerPositionHandler>,
}

impl Default for TaskSwitcherGesture {
    fn default() -> Self {
        Self::new()
    }
}

impl TaskSwitcherGesture {
    pub fn new() -> Self {
        Self {
            intent: Intent::Undecided,
            scrubbing: false,
            reached_home_threshold: false,
            has_vibrated: false,
            touch_x: 0.0,
            touch_y: 0.0,
            x_velocity: 0.0,
            y_velocity: 0.0,
            velocity_known: false,
            sample_x: 0.0,
            sample_y: 0.0,
            touch_timer: None,
            started_in_app: false,
            task_drawer_opened: false,
            tasks_count: 0,
            undo_threshold: 0.0,
            opened_distance: 0.0,
            home_threshold: 0.0,
            home_threshold_hysteresis: 0.0,
            scrub_distance: 0.0,
            scrub_max_edge_distance: 0.0,
            intent_changed_handlers: Vec::new(),
            scrubbing_changed_handlers: Vec::new(),
            touch_changed_handlers: Vec::new(),
            context_changed_handlers: Vec::new(),
            background_opacity_requested_handlers: Vec::new(),
            vibration_requested_handlers: Vec::new(),
            drawer_position_requested_handlers: Vec::new(),
        }
    }

    pub fn intent(&self) -> Intent {
        self.intent
    }

    pub fn set_intent(&mut self, intent: Intent) {
        if self.intent != intent {
            self.intent = intent;
            for handler in &mut self.intent_changed_handlers {
                handler();
            }
        }
    }

    pub fn scrubbing(&self) -> bool {
        self.scrubbing
    }

    pub fn touch_x(&self) -> f64 {
        self.touch_x
    }

    pub fn touch_y(&self) -> f64 {
        self.touch_y
    }

    pub fn x_velocity(&self) -> f64 {
        self.x_velocity
    }

    pub fn y_velocity(&self) -> f64 {
        self.y_velocity
    }

    pub fn started_in_app(&self) -> bool {
        self.started_in_app
    }

    pub fn set_started_in_app(&mut self, value: bool) {
        if self.started_in_app != value {
            self.started_in_app = value;
            self.emit_context_changed();
        }
    }

    pub fn task_drawer_opened(&self) -> bool {
        self.task_drawer_opened
    }

    pub fn set_task_drawer_opened(&mut self, value: bool) {
        if self.task_drawer_opened != value {
            self.task_drawer_opened = value;
            self.emit_context_changed();
        }
    }

    pub fn tasks_count(&self) -> i32 {
        self.tasks_count
    }

    pub fn set_tasks_count(&mut self, value: i32) {
        if self.tasks_count != value {
            self.tasks_count = value;
            self.emit_context_changed();
        }
    }

    pub fn undo_threshold(&self) -> f64 {
        self.undo_threshold
    }

    pub fn set_undo_threshold(&mut self, value: f64) {
        if self.undo_threshold != value {
            self.undo_threshold = value;
            self.emit_context_changed();
        }
    }

    pub fn opened_distance(&self) -> f64 {
        self.opened_distance
    }

    pub fn set_opened_distance(&mut self, value: f64) {
        if self.opened_distance != value {
            self.opened_distance = value;
            self.emit_context_changed();
        }
    }

    pub fn home_threshold(&self) -> f64 {
        self.home_threshold
    }

    pub fn set_home_threshold(&mut self, value: f64) {
        if self.home_threshold != value {
            self.home_threshold = value;
            self.emit_context_changed();
        }
    }

    pub fn home_threshold_hysteresis(&self) -> f64 {
        self.home_threshold_hysteresis
    }

    pub fn set_home_threshold_hysteresis(&mut self, value: f64) {
        if self.home_threshold_hysteresis != value {
            self.home_threshold_hysteresis = value;
            self.emit_context_changed();
        }
    }

    pub fn scrub_distance(&self) -> f64 {
        self.scrub_distance
    }

    pub fn set_scrub_distance(&mut self, value: f64) {
        if self.scrub_distance != value {
            self.scrub_distance = value;
            self.emit_context_changed();
        }
    }

    pub fn scrub_max_edge_distance(&self) -> f64 {
        self.scrub_max_edge_distance
    }

    pub fn set_scrub_max_edge_distance(&mut self, value: f64) {
        if self.scrub_max_edge_distance != value {
            self.scrub_max_edge_distance = value;
            self.emit_context_changed();
        }
    }

    pub fn on_intent_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.intent_changed_handlers.push(Box::new(handler));
    }

    pub fn on_scrubbing_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.scrubbing_changed_handlers.push(Box::new(handler));
    }

    pub fn on_touch_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.touch_changed_handlers.push(Box::new(handler));
    }

    pub fn on_context_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.context_changed_handlers.push(Box::new(handler));
    }

    pub fn on_background_opacity_requested<F>(&mut self, handler: F)
    where
        F: FnMut(f64) + 'static,
    {
        self.background_opacity_requested_handlers
            .push(Box::new(handler));
    }

    pub fn on_vibration_requested<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.vibration_requested_handlers.push(Box::new(handler));
    }

    pub fn on_drawer_position_requested<F>(&mut self, handler: F)
    where
        F: FnMut(DrawerPosition, bool) + 'static,
    {
        self.drawer_position_requested_handlers
            .push(Box::new(handler));
    }

    fn emit_context_changed(&mut self) {
        for handler in &mut self.context_changed_handlers {
            handler();
        }
    }

    fn emit_background_opacity_requested(&mut self, opacity: f64) {
        for handler in &mut self.background_opacity_requested_handlers {
            handler(opacity);
        }
    }

    fn emit_vibration_requested(&mut self) {
        for handler in &mut self.vibration_requested_handlers {
            handler();
        }
    }

    fn emit_drawer_position_requested(&mut self, position: DrawerPosition, immediate: bool) {
        for handler in &mut self.drawer_position_requested_handlers {
            handler(position, immediate);
        }
    }

    /// Reset all gesture state, called when the task switcher is (re)started.
    pub fn reset(&mut self) {
        self.set_intent(Intent::Undecided);
        self.leave_scrub();
        self.reached_home_threshold = false;
        self.has_vibrated = false;
    }

    /// A new touch starts: forget the position and velocity of the last one.
    pub fn reset_touch(&mut self) {
        self.touch_timer = None;
        self.touch_x = 0.0;
        self.touch_y = 0.0;
        self.x_velocity = 0.0;
        self.y_velocity = 0.0;
        self.velocity_known = false;
        for handler in &mut self.touch_changed_handlers {
            handler();
        }
    }

    /// The touch moved, relative to where it started: x along the screen edge, y away from it.
    pub fn move_touch(&mut self, x: f64, y: f64) {
        self.update_velocity(x, y);
        self.touch_x = x;
        self.touch_y = y;
        for handler in &mut self.touch_changed_handlers {
            handler();
        }
    }

    fn update_velocity(&mut self, x: f64, y: f64) {
        let Some(timer) = self.touch_timer else {
            self.sample_x = x;
            self.sample_y = y;
            self.touch_timer = Some(Instant::now());
            return;
        };

        let frame_time = timer.elapsed().as_millis() as i64;
        self.touch_timer = Some(Instant::now());
        if frame_time == 0 {
            // Skip because otherwise we get NaN later on. Not sure why this triggers as often as it does.
            return;
        }

        // Implements an exponentially weighted moving average (EWMA) filter (= exponential smoothing).
        // Smoothing factor is approximated each event to achieve a chosen filter time constant.
        let frame_time_f = frame_time as f64;
        let smoothing_factor = (frame_time_f / (1000.0 * VELOCITY_FILTER_TIME_CONSTANT)).min(0.8);
        self.x_velocity +=
            smoothing_factor * ((x - self.sample_x) / frame_time_f - self.x_velocity);
        self.y_velocity +=
            smoothing_factor * ((y - self.sample_y) / frame_time_f - self.y_velocity);
        self.sample_x = x;
        self.sample_y = y;
        self.velocity_known = true;
    }

    /// Whether the switcher was invoked from an app, or the drawer is opened.
    fn not_home_screen(&self) -> bool {
        self.started_in_app || self.task_drawer_opened
    }

    /// Change the intent from a gesture, with haptic feedback when it first decides to open the task drawer.
    fn change_intent(&mut self, intent: Intent) {
        if self.intent != Intent::TaskSwitcher
            && intent == Intent::TaskSwitcher
            && !self.has_vibrated
        {
            self.has_vibrated = true;
            self.emit_vibration_requested();
        }
        self.set_intent(intent);
    }

    /// Whether this movement should be handled as scrub mode. Once scrubbing, it stays that way.
    pub fn should_scrub(&self) -> bool {
        if self.scrubbing {
            // Once in scrub mode, don't allow leaving it; that can result in inconsistent UX.
            return true;
        }
        self.x_velocity.abs() > self.y_velocity.abs() * SCRUB_DIRECTION_RATIO
            && self.x_velocity.abs() < SCRUB_MAX_VELOCITY
            && self.touch_x.abs() > self.scrub_distance * 0.95 // moved far enough sideways
            && self.touch_y.abs() < self.scrub_max_edge_distance // close to the screen edge
            && self.tasks_count > 0
            && !self.task_drawer_opened
    }

    /// Enter scrub mode, requesting haptic feedback the first time.
    pub fn enter_scrub(&mut self) {
        if self.scrubbing {
            return;
        }
        if !self.has_vibrated {
            self.has_vibrated = true;
            self.emit_vibration_requested();
        }
        self.scrubbing = true;
        for handler in &mut self.scrubbing_changed_handlers {
            handler();
        }
    }

    pub fn leave_scrub(&mut self) {
        if self.scrubbing {
            self.scrubbing = false;
            for handler in &mut self.scrubbing_changed_handlers {
                handler();
            }
        }
    }

    /// Update the intent from the touch, emitting the requests for how the switcher should react.
    pub fn update(&mut self) {
        let distance = self.touch_y.abs();
        let not_home = self.not_home_screen();
        let x_velocity = self.x_velocity;
        let y_velocity = self.y_velocity;
        let squared_velocity = x_velocity * x_velocity + y_velocity * y_velocity;

        if distance > self.home_threshold {
            self.reached_home_threshold = true;
            self.emit_background_opacity_requested(if not_home { 0.0 } else { 1.0 });
        } else if distance > self.undo_threshold {
            self.emit_background_opacity_requested(1.0);
        } else {
            self.emit_background_opacity_requested(if not_home { 1.0 } else { 0.0 });
        }

        if squared_velocity > FLICK_VELOCITY_THRESHOLD {
            if y_velocity > x_velocity.abs() * FLICK_DIRECTION_RATIO {
                // Downwards flick.
                self.change_intent(Intent::Undecided);
                if distance < self.undo_threshold {
                    self.emit_drawer_position_requested(
                        if not_home {
                            DrawerPosition::Opened
                        } else {
                            DrawerPosition::OffscreenHome
                        },
                        false,
                    );
                }
            } else if -y_velocity > x_velocity.abs() * FLICK_DIRECTION_RATIO
                || (self.reached_home_threshold && not_home)
            {
                // Upwards flick, or above the home threshold.
                if not_home {
                    // In an app or the task switcher: go home.
                    self.change_intent(Intent::Home);
                    if self.reached_home_threshold {
                        self.emit_drawer_position_requested(DrawerPosition::OffscreenTask, false);
                    }
                } else if distance > self.undo_threshold {
                    // From the home screen: keep the task switcher in view.
                    self.change_intent(Intent::TaskSwitcher);
                    self.emit_drawer_position_requested(DrawerPosition::Peek, false);
                }
            } else if !self.reached_home_threshold && !self.scrubbing {
                // Sideways flick.
                if not_home {
                    self.emit_drawer_position_requested(
                        DrawerPosition::Opened,
                        distance < self.opened_distance,
                    );
                }
                self.change_intent(Intent::HorizontalSwipe);
            }
            return;
        }

        if distance > self.undo_threshold {
            // Just moved out of the undo threshold.
            if self.intent < Intent::TaskSwitcher {
                self.change_intent(Intent::Home);
            }

            if distance > self.home_threshold {
                // No haptic feedback anymore once the home threshold was passed.
                self.has_vibrated = true;
                if not_home {
                    // Move the task switcher out of view, going home.
                    self.change_intent(Intent::Home);
                    self.emit_drawer_position_requested(DrawerPosition::OffscreenTask, false);
                } else {
                    // From the home screen: keep the task switcher in view.
                    self.change_intent(Intent::TaskSwitcher);
                    self.emit_drawer_position_requested(DrawerPosition::Peek, false);
                }
            } else if distance < self.home_threshold - self.home_threshold_hysteresis
                || !self.reached_home_threshold
            {
                // Only leave the home threshold some distance below it, to prevent flickering.
                self.reached_home_threshold = false;
                // (Before the velocity is known, it is 0, which doesn't mean the movement is slow.)
                if squared_velocity < FLICK_VELOCITY_THRESHOLD && self.velocity_known {
                    // Slow enough, move the task switcher into view.
                    self.change_intent(Intent::TaskSwitcher);
                    self.emit_drawer_position_requested(
                        if not_home {
                            DrawerPosition::Opened
                        } else {
                            DrawerPosition::Peek
                        },
                        false,
                    );
                }
            }
        } else {
            // Below the undo threshold: go back to the task drawer if it is open, otherwise undo.
            self.reached_home_threshold = false;
            if self.task_drawer_opened {
                self.change_intent(Intent::TaskSwitcher);
                self.emit_drawer_position_requested(DrawerPosition::Opened, false);
            } else {
                self.change_intent(Intent::Undecided);
                self.emit_drawer_position_requested(
                    if not_home {
                        DrawerPosition::Opened
                    } else {
                        DrawerPosition::OffscreenHome
                    },
                    false,
                );
            }
        }
    }

    /// What to do now that the gesture has ended.
    pub fn end_action(&self) -> EndAction {
        if self.tasks_count == 0 {
            return EndAction::Close;
        }

        if self.scrubbing {
            if self.task_drawer_opened || self.touch_y.abs() > self.undo_threshold {
                return EndAction::OpenSwitcherFromScrub;
            }
            return EndAction::LaunchScrubbedTask;
        }

        match self.intent {
            Intent::Undecided => {
                if self.task_drawer_opened {
                    EndAction::ReturnToSwitcher
                } else if self.started_in_app {
                    EndAction::ReturnToApp
                } else {
                    EndAction::Close
                }
            }
            Intent::HorizontalSwipe => EndAction::QuickSwitch,
            Intent::TaskSwitcher => EndAction::OpenSwitcher,
            Intent::Home => EndAction::Close,
        }
    }
}
