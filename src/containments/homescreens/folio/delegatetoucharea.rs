// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2016 The Qt Company Ltd.
// SPDX-FileCopyrightText: 2023 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Rust port of Folio's `DelegateTouchArea` press, release, hover and hit-test
//! behavior. The host event loop should call `process_pending_events` to
//! dispatch the single-shot press-and-hold timer.

use std::time::{Duration, Instant};

pub const PRESS_AND_HOLD_INTERVAL: Duration = Duration::from_millis(600);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PointF {
    pub x: f64,
    pub y: f64,
}

impl PointF {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    pub fn manhattan_length(self) -> f64 {
        self.x.abs() + self.y.abs()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RectF {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl RectF {
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn contains(self, point: PointF) -> bool {
        point.x >= self.x
            && point.y >= self.y
            && point.x <= self.x + self.width
            && point.y <= self.y + self.height
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CursorShape {
    #[default]
    Arrow,
    Other(i32),
}

/// Geometry for an optional hit target. `origin_in_area` maps the target's
/// origin into this item's coordinates. The host supplies its geometry.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HitItem {
    pub width: f64,
    pub height: f64,
    pub origin_in_area: PointF,
}

impl HitItem {
    pub const fn new(width: f64, height: f64, origin_in_area: PointF) -> Self {
        Self {
            width,
            height,
            origin_in_area,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerButton {
    Left,
    Right,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchPointState {
    Pressed,
    Updated,
    Released,
    Stationary,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TouchPoint {
    pub state: TouchPointState,
    pub position: PointF,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventDisposition {
    Accepted,
    Ignored,
    Unhandled,
}

#[derive(Default)]
struct Callbacks {
    interactive_changed: Option<Box<dyn FnMut()>>,
    clicked: Option<Box<dyn FnMut()>>,
    right_mouse_press: Option<Box<dyn FnMut()>>,
    press_and_hold: Option<Box<dyn FnMut()>>,
    press_and_hold_released: Option<Box<dyn FnMut()>>,
    pressed_changed: Option<Box<dyn FnMut(bool)>>,
    hovered_changed: Option<Box<dyn FnMut(bool)>>,
    cursor_shape_changed: Option<Box<dyn FnMut()>>,
    press_position_changed: Option<Box<dyn FnMut()>>,
    hit_item_changed: Option<Box<dyn FnMut()>>,
    hit_padding_changed: Option<Box<dyn FnMut()>>,
}

/// Toolkit-independent behavior of the source `QQuickItem`. Platform event
/// integration, focus handling, cursor installation and item coordinate
/// transforms remain the responsibility of the Slint/platform host.
pub struct DelegateTouchArea {
    interactive: bool,
    enabled: bool,
    pressed: bool,
    hovered: bool,
    press_and_held: bool,
    cursor_shape: CursorShape,
    mouse_down_position: PointF,
    hit_item: Option<HitItem>,
    hit_padding: f64,
    width: f64,
    height: f64,
    start_drag_distance: Option<f64>,
    hold_deadline: Option<Instant>,
    callbacks: Callbacks,
}

impl Default for DelegateTouchArea {
    fn default() -> Self {
        Self::new()
    }
}

impl DelegateTouchArea {
    pub fn new() -> Self {
        Self {
            interactive: true,
            enabled: true,
            pressed: false,
            hovered: false,
            press_and_held: false,
            cursor_shape: CursorShape::Arrow,
            mouse_down_position: PointF::default(),
            hit_item: None,
            hit_padding: 0.0,
            width: 0.0,
            height: 0.0,
            start_drag_distance: None,
            hold_deadline: None,
            callbacks: Callbacks::default(),
        }
    }

    pub fn on_interactive_changed<F: FnMut() + 'static>(&mut self, handler: F) {
        self.callbacks.interactive_changed = Some(Box::new(handler));
    }

    pub fn on_clicked<F: FnMut() + 'static>(&mut self, handler: F) {
        self.callbacks.clicked = Some(Box::new(handler));
    }

    pub fn on_right_mouse_press<F: FnMut() + 'static>(&mut self, handler: F) {
        self.callbacks.right_mouse_press = Some(Box::new(handler));
    }

    pub fn on_press_and_hold<F: FnMut() + 'static>(&mut self, handler: F) {
        self.callbacks.press_and_hold = Some(Box::new(handler));
    }

    pub fn on_press_and_hold_released<F: FnMut() + 'static>(&mut self, handler: F) {
        self.callbacks.press_and_hold_released = Some(Box::new(handler));
    }

    pub fn on_pressed_changed<F: FnMut(bool) + 'static>(&mut self, handler: F) {
        self.callbacks.pressed_changed = Some(Box::new(handler));
    }

    pub fn on_hovered_changed<F: FnMut(bool) + 'static>(&mut self, handler: F) {
        self.callbacks.hovered_changed = Some(Box::new(handler));
    }

    pub fn on_cursor_shape_changed<F: FnMut() + 'static>(&mut self, handler: F) {
        self.callbacks.cursor_shape_changed = Some(Box::new(handler));
    }

    pub fn on_press_position_changed<F: FnMut() + 'static>(&mut self, handler: F) {
        self.callbacks.press_position_changed = Some(Box::new(handler));
    }

    pub fn on_hit_item_changed<F: FnMut() + 'static>(&mut self, handler: F) {
        self.callbacks.hit_item_changed = Some(Box::new(handler));
    }

    pub fn on_hit_padding_changed<F: FnMut() + 'static>(&mut self, handler: F) {
        self.callbacks.hit_padding_changed = Some(Box::new(handler));
    }

    pub fn is_interactive(&self) -> bool {
        self.interactive
    }

    pub fn set_interactive(&mut self, interactive: bool) {
        if self.interactive == interactive {
            return;
        }

        self.interactive = interactive;
        if !interactive {
            self.stop_hold_timer();
            self.press_and_held = false;
            self.set_pressed(false);
            self.set_hovered(false);
        }

        if let Some(handler) = self.callbacks.interactive_changed.as_mut() {
            handler();
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Mirrors the source's `enabledChanged` handling.
    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled == enabled {
            return;
        }

        self.enabled = enabled;
        if !enabled {
            self.stop_hold_timer();
            self.press_and_held = false;
            self.set_pressed(false);
            self.set_hovered(false);
        }
    }

    pub fn pressed(&self) -> bool {
        self.pressed
    }

    pub fn hovered(&self) -> bool {
        self.hovered
    }

    pub fn cursor_shape(&self) -> CursorShape {
        self.cursor_shape
    }

    pub fn set_cursor_shape(&mut self, cursor_shape: CursorShape) {
        if self.cursor_shape == cursor_shape {
            return;
        }

        self.cursor_shape = cursor_shape;
        if let Some(handler) = self.callbacks.cursor_shape_changed.as_mut() {
            handler();
        }
    }

    pub fn unset_cursor(&mut self) {
        self.set_cursor_shape(CursorShape::Arrow);
    }

    pub fn press_position(&self) -> PointF {
        self.mouse_down_position
    }

    pub fn hit_item(&self) -> Option<HitItem> {
        self.hit_item
    }

    pub fn set_hit_item(&mut self, hit_item: Option<HitItem>) {
        if self.hit_item == hit_item {
            return;
        }

        self.hit_item = hit_item;
        if let Some(handler) = self.callbacks.hit_item_changed.as_mut() {
            handler();
        }
    }

    pub fn hit_padding(&self) -> f64 {
        self.hit_padding
    }

    pub fn set_hit_padding(&mut self, hit_padding: f64) {
        if fuzzy_compare(self.hit_padding, hit_padding) {
            return;
        }

        self.hit_padding = hit_padding;
        if let Some(handler) = self.callbacks.hit_padding_changed.as_mut() {
            handler();
        }
    }

    pub fn set_size(&mut self, width: f64, height: f64) {
        self.width = width;
        self.height = height;
    }

    /// Set the platform's equivalent of `QStyleHints::startDragDistance()`.
    /// It is platform-dependent in the source, so no default is fabricated.
    pub fn set_start_drag_distance(&mut self, distance: f64) {
        self.start_drag_distance = Some(distance);
    }

    pub fn contains(&self, point: PointF) -> bool {
        if !self.interactive || !self.enabled {
            return false;
        }

        if let Some(item) = self.hit_item {
            let mapped = PointF::new(
                point.x - item.origin_in_area.x,
                point.y - item.origin_in_area.y,
            );
            RectF::new(
                -self.hit_padding,
                -self.hit_padding,
                item.width + self.hit_padding * 2.0,
                item.height + self.hit_padding * 2.0,
            )
            .contains(mapped)
        } else {
            RectF::new(0.0, 0.0, self.width, self.height).contains(point)
        }
    }

    /// Dispatches the timer callback once the 600 ms single-shot deadline has
    /// elapsed. Call this from the host's event loop.
    pub fn process_pending_events(&mut self) {
        if self
            .hold_deadline
            .is_some_and(|deadline| Instant::now() >= deadline)
        {
            self.hold_deadline = None;
            self.start_press_and_hold();
        }
    }

    pub fn mouse_press_event(
        &mut self,
        button: PointerButton,
        position: PointF,
    ) -> EventDisposition {
        self.process_pending_events();
        if !self.interactive || !self.enabled {
            return EventDisposition::Ignored;
        }

        match button {
            PointerButton::Right => {
                if let Some(handler) = self.callbacks.right_mouse_press.as_mut() {
                    handler();
                }
                EventDisposition::Unhandled
            }
            PointerButton::Left => {
                self.handle_press_event(position);
                EventDisposition::Accepted
            }
            PointerButton::Other => EventDisposition::Unhandled,
        }
    }

    pub fn mouse_move_event(&mut self, position: PointF) -> EventDisposition {
        self.process_pending_events();
        if !self.interactive || !self.enabled {
            return EventDisposition::Ignored;
        }

        self.handle_move_event(position);
        EventDisposition::Accepted
    }

    pub fn mouse_release_event(&mut self, button: PointerButton) -> EventDisposition {
        self.process_pending_events();
        if !self.interactive || !self.enabled {
            return EventDisposition::Ignored;
        }

        if button == PointerButton::Left {
            self.handle_release_event(true);
            EventDisposition::Accepted
        } else {
            EventDisposition::Unhandled
        }
    }

    pub fn mouse_ungrab_event(&mut self) {
        if self.pressed {
            self.handle_release_event(false);
        }
    }

    pub fn touch_event(&mut self, point: TouchPoint) -> EventDisposition {
        self.process_pending_events();
        if !self.interactive || !self.enabled {
            return EventDisposition::Ignored;
        }

        match point.state {
            TouchPointState::Pressed => {
                self.handle_press_event(point.position);
                EventDisposition::Accepted
            }
            TouchPointState::Updated => {
                self.handle_move_event(point.position);
                EventDisposition::Accepted
            }
            TouchPointState::Released => {
                self.handle_release_event(true);
                EventDisposition::Accepted
            }
            TouchPointState::Stationary | TouchPointState::Unknown => EventDisposition::Unhandled,
        }
    }

    pub fn touch_ungrab_event(&mut self) {
        if self.pressed {
            self.handle_release_event(false);
        }
    }

    pub fn hover_enter_event(&mut self) -> EventDisposition {
        if !self.interactive || !self.enabled {
            self.set_hovered(false);
            return EventDisposition::Ignored;
        }

        self.set_hovered(true);
        EventDisposition::Ignored
    }

    pub fn hover_leave_event(&mut self) -> EventDisposition {
        self.set_hovered(false);
        EventDisposition::Ignored
    }

    fn set_pressed(&mut self, pressed: bool) {
        if pressed == self.pressed {
            return;
        }

        self.pressed = pressed;
        if let Some(handler) = self.callbacks.pressed_changed.as_mut() {
            handler(pressed);
        }
    }

    fn set_hovered(&mut self, hovered: bool) {
        if hovered == self.hovered {
            return;
        }

        self.hovered = hovered;
        if let Some(handler) = self.callbacks.hovered_changed.as_mut() {
            handler(hovered);
        }
    }

    fn handle_press_event(&mut self, point: PointF) {
        if self.pressed {
            return;
        }

        self.set_pressed(true);
        // The host UI owns the QQuickItem focus operation.
        self.mouse_down_position = point;
        if let Some(handler) = self.callbacks.press_position_changed.as_mut() {
            handler();
        }

        self.hold_deadline = Some(Instant::now() + PRESS_AND_HOLD_INTERVAL);
    }

    fn handle_release_event(&mut self, click: bool) {
        let was_pressed = self.pressed;
        self.set_pressed(false);

        if !self.press_and_held && click && was_pressed {
            if let Some(handler) = self.callbacks.clicked.as_mut() {
                handler();
            }
        }

        if self.press_and_held {
            if let Some(handler) = self.callbacks.press_and_hold_released.as_mut() {
                handler();
            }
        }

        self.stop_hold_timer();
        self.press_and_held = false;
    }

    fn handle_move_event(&mut self, point: PointF) {
        if let Some(start_drag_distance) = self.start_drag_distance {
            let delta = PointF::new(
                point.x - self.mouse_down_position.x,
                point.y - self.mouse_down_position.y,
            );

            if delta.manhattan_length() >= start_drag_distance {
                self.stop_hold_timer();
                self.set_pressed(false);
            }
        }
    }

    fn start_press_and_hold(&mut self) {
        self.press_and_held = true;
        if let Some(handler) = self.callbacks.press_and_hold.as_mut() {
            handler();
        }
    }

    fn stop_hold_timer(&mut self) {
        self.hold_deadline = None;
    }
}

fn fuzzy_compare(a: f64, b: f64) -> bool {
    (a - b).abs() * 1.0e12 <= a.abs().min(b.abs())
}
