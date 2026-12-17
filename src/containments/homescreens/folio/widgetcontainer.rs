// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2019 Marco Martin <mart@kde.org>
// SPDX-FileCopyrightText: 2023 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: LGPL-2.0-or-later

use std::time::{Duration, Instant};

/// Values corresponding to the active platform's GUI style hints.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StyleHints {
    pub mouse_press_and_hold_interval: Duration,
    pub start_drag_distance: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseEventSource {
    Native,
    SynthesizedByQt,
    SynthesizedBySystem,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseEventType {
    Press,
    Move,
    Release,
    Ungrab,
    Other,
}

/// Event data used to dispatch the source `childMouseEventFilter` behavior.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MouseEvent {
    pub kind: MouseEventType,
    pub source: MouseEventSource,
    /// Equivalent to `QMouseEvent::buttons() & Qt::LeftButton`.
    pub left_button_down: bool,
    pub scene_x: f64,
    pub scene_y: f64,
}

impl MouseEvent {
    pub const fn new(
        kind: MouseEventType,
        source: MouseEventSource,
        left_button_down: bool,
        scene_x: f64,
        scene_y: f64,
    ) -> Self {
        Self {
            kind,
            source,
            left_button_down,
            scene_x,
            scene_y,
        }
    }
}

/// Toolkit-independent state and event logic for the Folio widget container.
/// The GUI host supplies native style hints and calls `process_timer` when its
/// event loop wakes for the single-shot press-and-hold timer.
pub struct WidgetContainer {
    edit_mode: bool,
    pressed: bool,
    hold_interval: Duration,
    start_drag_distance: f64,
    hold_started_at: Option<Instant>,
    mouse_down_position: (f64, f64),
    z: f64,
    edit_mode_changed: Vec<Box<dyn FnMut()>>,
    press_released: Vec<Box<dyn FnMut()>>,
    start_edit_mode: Vec<Box<dyn FnMut(f64, f64)>>,
}

impl WidgetContainer {
    pub fn new(style_hints: StyleHints) -> Self {
        Self {
            edit_mode: false,
            pressed: false,
            hold_interval: style_hints.mouse_press_and_hold_interval,
            start_drag_distance: style_hints.start_drag_distance,
            hold_started_at: None,
            mouse_down_position: (0.0, 0.0),
            z: 0.0,
            edit_mode_changed: Vec::new(),
            press_released: Vec::new(),
            start_edit_mode: Vec::new(),
        }
    }

    pub fn edit_mode(&self) -> bool {
        self.edit_mode
    }

    pub fn z(&self) -> f64 {
        self.z
    }

    pub fn is_pressed(&self) -> bool {
        self.pressed
    }

    pub fn mouse_down_position(&self) -> (f64, f64) {
        self.mouse_down_position
    }

    pub fn on_edit_mode_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.edit_mode_changed.push(Box::new(handler));
    }

    pub fn on_press_released<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.press_released.push(Box::new(handler));
    }

    pub fn on_start_edit_mode<F>(&mut self, handler: F)
    where
        F: FnMut(f64, f64) + 'static,
    {
        self.start_edit_mode.push(Box::new(handler));
    }

    pub fn set_edit_mode(&mut self, edit_mode: bool) {
        if self.edit_mode == edit_mode {
            return;
        }

        self.edit_mode = edit_mode;
        self.z = if edit_mode { 1.0 } else { 0.0 };

        if edit_mode && self.pressed {
            // The C++ implementation sends a synthetic press to this item when
            // edit mode begins while the pointer is still down.
            self.mouse_press_at(self.mouse_down_position);
        }

        for handler in &mut self.edit_mode_changed {
            handler();
        }
    }

    /// Process a child event. `base_filter_result` is the result that the
    /// `QQuickItem` base implementation returns for a valid, unconsumed event.
    /// A synthesized release in edit mode is handled here and consumed.
    pub fn child_mouse_event_filter(
        &mut self,
        event: &MouseEvent,
        base_filter_result: bool,
    ) -> bool {
        match event.kind {
            MouseEventType::Press => {
                if !self.valid_mouse_event(event) {
                    return true;
                }
                if event.left_button_down {
                    self.mouse_press_at((event.scene_x, event.scene_y));
                }
            }
            MouseEventType::Move => {
                if !self.valid_mouse_event(event) {
                    return true;
                }
                self.mouse_move_at((event.scene_x, event.scene_y));
            }
            MouseEventType::Release => {
                if !self.valid_mouse_event(event) {
                    return true;
                }
                self.mouse_release();
            }
            MouseEventType::Ungrab => self.mouse_ungrab(),
            MouseEventType::Other => {}
        }

        base_filter_result
    }

    pub fn mouse_press_at(&mut self, scene_position: (f64, f64)) {
        self.pressed = true;
        self.hold_started_at = Some(Instant::now());
        self.mouse_down_position = scene_position;
    }

    pub fn mouse_move_at(&mut self, scene_position: (f64, f64)) {
        if !self.edit_mode {
            let dx = scene_position.0 - self.mouse_down_position.0;
            let dy = scene_position.1 - self.mouse_down_position.1;
            if (dx.abs() + dy.abs()) >= self.start_drag_distance {
                self.hold_started_at = None;
            }
        }
    }

    pub fn mouse_release(&mut self) {
        for handler in &mut self.press_released {
            handler();
        }
        self.hold_started_at = None;
        self.pressed = false;
    }

    pub fn mouse_ungrab(&mut self) {
        self.hold_started_at = None;
        self.pressed = false;
    }

    /// Dispatch the single-shot timeout when the host timer becomes due.
    pub fn process_timer(&mut self, now: Instant) {
        let Some(started_at) = self.hold_started_at else {
            return;
        };
        if now
            .checked_duration_since(started_at)
            .is_some_and(|elapsed| elapsed >= self.hold_interval)
        {
            self.hold_started_at = None;
            self.set_edit_mode(true);
            for handler in &mut self.start_edit_mode {
                handler(self.mouse_down_position.0, self.mouse_down_position.1);
            }
        }
    }

    pub fn on_active_focus_changed(&mut self, active_focus: bool) {
        if !active_focus {
            self.set_edit_mode(false);
        }
    }

    fn valid_mouse_event(&mut self, event: &MouseEvent) -> bool {
        let synthesized = matches!(
            event.source,
            MouseEventSource::SynthesizedByQt | MouseEventSource::SynthesizedBySystem
        );

        // Don't need to block propagated events.
        if !synthesized || event.kind != MouseEventType::Release {
            return true;
        }

        // If edit mode is not enabled, let the event propagate.
        if !self.edit_mode {
            true
        } else {
            // In edit mode, handle synthesized release only on this container.
            self.mouse_release();
            false
        }
    }
}
