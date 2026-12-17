// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2021 Vlad Zahorodnii <vlad.zahorodnii@kde.org>
// SPDX-FileCopyrightText: 2023 Devin Lin <devin@kde.org>
// SPDX-FileCopyrightText: 2024 Luis Büchi <luis.buechi@kdemail.net>
// SPDX-License-Identifier: GPL-2.0-or-later

use crate::kwin_mobiletaskswitcher_plugin_effecttouchborder::{
    EffectId, EffectTouchBorder, EffectTouchBorderBackend, EffectTouchBorderState, ElectricBorder,
};
use crate::kwin_mobiletaskswitcher_plugin_taskmodel::{TaskModel, Workspace};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Compositor operations required by the upstream KWin effect.
pub trait MobileTaskSwitcherBackend: EffectTouchBorderBackend + 'static {
    fn effect_id(&self) -> EffectId;
    fn is_running(&self) -> bool;
    fn set_running(&mut self, running: bool);
    fn is_screen_locked(&self) -> bool;
    fn animation_time(&self, requested: Duration) -> Duration;
    fn hide_animation(&mut self);
    fn electric_bottom(&self) -> ElectricBorder;
}

/// The phase values exposed by the original MobileTaskSwitcherState.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Phase {
    Hidden,
    Visible,
    ClosingToHome,
    LaunchingTask,
}

/// Window properties used by the original `isAppWindow` predicate.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WindowState {
    pub desktop: bool,
    pub shown: bool,
}

/// Rust counterpart of KWin's MobileTaskSwitcherState.
///
/// Call `process_pending_events` from the host event loop to deliver gesture
/// notifications and to advance the single-shot close timer.
pub struct MobileTaskSwitcherState<B: MobileTaskSwitcherBackend> {
    gesture_enabled: bool,
    effect_state: Rc<RefCell<EffectTouchBorderState>>,
    border: EffectTouchBorder<B>,
    backend: Rc<RefCell<B>>,
    task_model: Arc<Mutex<TaskModel>>,
    phase: Phase,
    task_drawer_opened: bool,
    toggle_started: Option<Instant>,
    double_click_interval: Duration,
    shutdown_deadline: Option<Instant>,
    gesture_changed_sender: Sender<()>,
    gesture_changed_receiver: Receiver<()>,
    touch_moved_handlers: Rc<RefCell<Vec<Box<dyn FnMut(f64, f64)>>>>,
    gesture_enabled_changed_handlers: Vec<Box<dyn FnMut()>>,
    activated_handlers: Vec<Box<dyn FnMut()>>,
    gesture_in_progress_changed_handlers: Vec<Box<dyn FnMut()>>,
    phase_changed_handlers: Vec<Box<dyn FnMut()>>,
    task_drawer_opened_changed_handlers: Vec<Box<dyn FnMut()>>,
}

impl<B: MobileTaskSwitcherBackend> MobileTaskSwitcherState<B> {
    pub fn new(backend: B, workspace: Arc<Workspace>) -> Self {
        let backend = Rc::new(RefCell::new(backend));
        let effect_id = backend.borrow().effect_id();
        let effect_state = Rc::new(RefCell::new(EffectTouchBorderState::new(effect_id)));
        let (gesture_changed_sender, gesture_changed_receiver) = mpsc::channel();
        let notification_sender = gesture_changed_sender.clone();
        effect_state.borrow_mut().on_in_progress_changed(move || {
            let _ = notification_sender.send(());
        });

        let touch_moved_handlers = Rc::new(RefCell::new(Vec::<Box<dyn FnMut(f64, f64)>>::new()));
        let mut border = EffectTouchBorder::new(Rc::clone(&effect_state), Rc::clone(&backend));
        let touch_handlers = Rc::clone(&touch_moved_handlers);
        border.on_touch_position_changed(move |primary, orthogonal| {
            for handler in touch_handlers.borrow_mut().iter_mut() {
                handler(orthogonal, primary);
            }
        });

        let mut state = Self {
            gesture_enabled: false,
            effect_state,
            border,
            backend,
            task_model: TaskModel::new_shared(workspace),
            phase: Phase::Hidden,
            task_drawer_opened: false,
            toggle_started: None,
            double_click_interval: Duration::from_millis(400),
            shutdown_deadline: None,
            gesture_changed_sender,
            gesture_changed_receiver,
            touch_moved_handlers,
            gesture_enabled_changed_handlers: Vec::new(),
            activated_handlers: Vec::new(),
            gesture_in_progress_changed_handlers: Vec::new(),
            phase_changed_handlers: Vec::new(),
            task_drawer_opened_changed_handlers: Vec::new(),
        };
        state.refresh_borders();
        state
    }

    pub fn gesture_enabled(&self) -> bool {
        self.gesture_enabled
    }

    pub fn set_gesture_enabled(&mut self, gesture_enabled: bool) {
        self.gesture_enabled = gesture_enabled;
        for handler in &mut self.gesture_enabled_changed_handlers {
            handler();
        }
        self.refresh_borders();
    }

    pub fn on_gesture_enabled_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.gesture_enabled_changed_handlers
            .push(Box::new(handler));
    }

    pub fn on_activated<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.activated_handlers.push(Box::new(handler));
    }

    pub fn on_gesture_in_progress_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.gesture_in_progress_changed_handlers
            .push(Box::new(handler));
    }

    pub fn on_phase_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.phase_changed_handlers.push(Box::new(handler));
    }

    pub fn on_task_drawer_opened_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.task_drawer_opened_changed_handlers
            .push(Box::new(handler));
    }

    pub fn on_touch_moved<F>(&mut self, handler: F)
    where
        F: FnMut(f64, f64) + 'static,
    {
        self.touch_moved_handlers
            .borrow_mut()
            .push(Box::new(handler));
    }

    pub fn gesture_in_progress(&self) -> bool {
        self.effect_state.borrow().in_progress()
    }

    pub fn is_app_window(window: Option<WindowState>) -> bool {
        window.is_some_and(|window| !window.desktop && window.shown)
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    fn set_phase(&mut self, phase: Phase) {
        if self.phase != phase {
            self.phase = phase;
            for handler in &mut self.phase_changed_handlers {
                handler();
            }
        }
    }

    pub fn task_drawer_opened(&self) -> bool {
        self.task_drawer_opened
    }

    fn set_task_drawer_opened(&mut self, opened: bool) {
        if self.task_drawer_opened != opened {
            self.task_drawer_opened = opened;
            for handler in &mut self.task_drawer_opened_changed_handlers {
                handler();
            }
        }
    }

    pub fn is_closing(&self) -> bool {
        matches!(self.phase, Phase::ClosingToHome | Phase::LaunchingTask)
    }

    pub fn is_closing_to_home(&self) -> bool {
        self.phase == Phase::ClosingToHome
    }

    pub fn is_launching_task(&self) -> bool {
        self.phase == Phase::LaunchingTask
    }

    pub fn is_double_toggle(&self) -> bool {
        self.toggle_started
            .is_some_and(|started| started.elapsed() < self.double_click_interval)
    }

    pub fn set_double_click_interval(&mut self, interval: Duration) {
        self.double_click_interval = interval;
    }

    pub fn opening_finished(&mut self) {
        if self.phase == Phase::Visible {
            self.set_task_drawer_opened(true);
        }
    }

    pub fn begin_closing(&mut self, target: Phase) {
        if self.phase == Phase::Hidden
            || !matches!(target, Phase::ClosingToHome | Phase::LaunchingTask)
        {
            return;
        }
        self.set_phase(target);
    }

    pub fn cancel_closing(&mut self) {
        if self.is_closing() {
            self.set_phase(Phase::Visible);
        }
    }

    pub fn closing_finished(&mut self) {
        self.set_task_drawer_opened(false);
        self.deactivate(true);
    }

    pub fn restart_from_closing(&mut self) {
        self.set_task_drawer_opened(false);
        self.set_phase(Phase::Visible);
    }

    pub fn task_model(&self) -> &Arc<Mutex<TaskModel>> {
        &self.task_model
    }

    fn refresh_borders(&mut self) {
        if self.gesture_enabled {
            let bottom = self.backend.borrow().electric_bottom();
            self.border.set_borders(&[bottom]);
        } else {
            self.border.set_borders(&[]);
        }
    }

    /// Sets the gesture state; KWin adapters can also drive this through the
    /// touch-border backend and then call `process_pending_events`.
    pub fn set_gesture_in_progress(&mut self, in_progress: bool) {
        {
            let backend = self.backend.borrow();
            self.effect_state
                .borrow_mut()
                .set_in_progress(in_progress, &*backend);
        }
        self.process_gesture_notifications();
    }

    fn process_gesture_notifications(&mut self) {
        while self.gesture_changed_receiver.try_recv().is_ok() {
            for handler in &mut self.gesture_in_progress_changed_handlers {
                handler();
            }
            if self.gesture_in_progress() {
                self.invoke_effect();
            }
        }
    }

    pub fn effect_activated(&mut self) {
        for handler in &mut self.activated_handlers {
            handler();
        }
    }

    pub fn screen_about_to_lock(&mut self) {
        self.real_deactivate();
    }

    pub fn toggle(&mut self) {
        if !self.backend.borrow().is_running() {
            self.toggle_started = Some(Instant::now());
            self.activate();
        } else {
            self.deactivate(false);
        }
    }

    pub fn activate(&mut self) {
        if self.backend.borrow().is_screen_locked() {
            return;
        }
        self.set_gesture_in_progress(false);
        self.invoke_effect();
    }

    pub fn deactivate(&mut self, deactivate_instantly: bool) {
        self.backend.borrow_mut().hide_animation();
        let requested = if deactivate_instantly {
            Duration::ZERO
        } else {
            Duration::from_millis(200)
        };
        let delay = self.backend.borrow().animation_time(requested);
        self.shutdown_deadline = Some(Instant::now() + delay);
    }

    pub fn real_deactivate(&mut self) {
        self.set_gesture_in_progress(false);
        self.set_task_drawer_opened(false);
        self.backend.borrow_mut().set_running(false);
        self.set_phase(Phase::Hidden);
        self.set_dbus_state(false);
        self.shutdown_deadline = None;
    }

    pub fn set_dbus_state(&self, active: bool) {
        // The source uses a non-blocking QDBusConnection::send.
        std::thread::spawn(move || {
            if let Ok(connection) = zbus::blocking::Connection::session() {
                let _ = connection.call_method(
                    Some("org.kde.plasmashell"),
                    "/Mobile",
                    Some("org.kde.plasmashell"),
                    "setIsTaskSwitcherVisible",
                    &(active,),
                );
            }
        });
    }

    pub fn invoke_effect(&mut self) {
        self.shutdown_deadline = None;
        if self.phase == Phase::Hidden {
            self.set_phase(Phase::Visible);
        }
        self.backend.borrow_mut().set_running(true);
        self.set_dbus_state(true);
    }

    /// Delivers queued gesture changes and the timer's single-shot timeout.
    pub fn process_pending_events(&mut self) {
        self.process_gesture_notifications();
        if self
            .shutdown_deadline
            .is_some_and(|deadline| Instant::now() >= deadline)
        {
            self.real_deactivate();
        }
    }

    pub fn backend(&self) -> &Rc<RefCell<B>> {
        &self.backend
    }

    pub fn notify_gesture_state_changed(&self) {
        let _ = self.gesture_changed_sender.send(());
    }
}
