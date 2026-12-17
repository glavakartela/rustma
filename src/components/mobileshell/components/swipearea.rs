// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2023 Devin Lin <espidev@gmail.com>
// SPDX-FileCopyrightText: 2020 The Qt Company Ltd.
// SPDX-License-Identifier: GPL-2.0-or-later

//! Port of `components/mobileshell/components/swipearea.h` / `swipearea.cpp`.
//!
//! A component that provides access to swipes over its children, similar to
//! Flickable. It does not perform Flickable positioning, so it can be used to
//! build custom components with specialized swiping needs.
//!
//! NOTE(port): The source is a `QQuickItem` subclass that intercepts Qt Quick
//! pointer and wheel events. Slint does not expose the same Qt event hooks;
//! these Rust event types and entry points preserve the original state machine
//! without adding a Qt runtime.

use std::ops::Sub;

const SWIPE_REGISTER_THRESHOLD: f64 = 10.0;

/// A point in item-local coordinates (`QPointF`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PointF {
    pub x: f64,
    pub y: f64,
}

impl PointF {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    pub fn is_null(self) -> bool {
        self.x == 0.0 && self.y == 0.0
    }

    pub fn manhattan_length(self) -> f64 {
        self.x.abs() + self.y.abs()
    }
}

impl Sub for PointF {
    type Output = PointF;

    fn sub(self, other: PointF) -> PointF {
        Self::new(self.x - other.x, self.y - other.y)
    }
}

/// `SwipeArea::Mode`.
#[repr(i32)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Mode {
    #[default]
    BothAxis = 0,
    VerticalOnly = 1,
    HorizontalOnly = 2,
}

impl Mode {
    pub fn to_raw(self) -> i32 {
        self as i32
    }

    pub fn from_raw(value: i32) -> Self {
        match value {
            1 => Self::VerticalOnly,
            2 => Self::HorizontalOnly,
            _ => Self::BothAxis,
        }
    }
}

impl From<Mode> for i32 {
    fn from(value: Mode) -> Self {
        value.to_raw()
    }
}

impl From<i32> for Mode {
    fn from(value: i32) -> Self {
        Self::from_raw(value)
    }
}

pub type ItemId = u64;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PointState {
    Pressed,
    Updated,
    Released,
    Stationary,
    #[default]
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PointerPoint {
    pub position: PointF,
    pub scene_position: PointF,
    pub state: PointState,
}

impl PointerPoint {
    pub fn new(position: PointF, scene_position: PointF, state: PointState) -> Self {
        Self {
            position,
            scene_position,
            state,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PointerEventKind {
    #[default]
    Mouse,
    Tablet,
    Touch,
}

/// The event data used by the source `QPointerEvent` handlers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PointerEvent {
    pub kind: PointerEventKind,
    pub points: Vec<PointerPoint>,
    pub exclusive_grabber: Option<ItemId>,
    pub ungrab_mouse: bool,
    pub accepted: bool,
}

impl PointerEvent {
    pub fn new(kind: PointerEventKind, points: Vec<PointerPoint>) -> Self {
        Self {
            kind,
            points,
            exclusive_grabber: None,
            ungrab_mouse: false,
            accepted: false,
        }
    }

    pub fn point_count(&self) -> usize {
        self.points.len()
    }

    pub fn set_exclusive_grabber(&mut self, _point: PointerPoint, item: ItemId) {
        self.exclusive_grabber = Some(item);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScrollPhase {
    #[default]
    NoScrollPhase,
    ScrollBegin,
    ScrollEnd,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WheelEvent {
    pub pixel_delta: PointF,
    pub angle_delta: PointF,
    pub phase: ScrollPhase,
    pub points: Vec<PointerPoint>,
    pub passive_grabbers: Vec<ItemId>,
    pub accepted: bool,
}

impl WheelEvent {
    pub fn new(pixel_delta: PointF, angle_delta: PointF, phase: ScrollPhase) -> Self {
        Self {
            pixel_delta,
            angle_delta,
            phase,
            points: Vec::new(),
            passive_grabbers: Vec::new(),
            accepted: false,
        }
    }

    pub fn add_passive_grabber(&mut self, _point: PointerPoint, item: ItemId) {
        self.passive_grabbers.push(item);
    }
}

/// The child item consulted by `filter_pointer_event`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Receiver {
    pub id: ItemId,
    pub enabled: bool,
    pub keep_mouse_grab: bool,
    pub keep_touch_grab: bool,
}

impl Receiver {
    pub fn new(id: ItemId) -> Self {
        Self {
            id,
            enabled: true,
            keep_mouse_grab: false,
            keep_touch_grab: false,
        }
    }
}

/// Port of `SwipeArea`.
pub struct SwipeArea {
    item_id: ItemId,
    visible: bool,
    enabled: bool,
    width: f64,
    height: f64,
    scene_position: PointF,
    mode: Mode,
    interactive: bool,
    pressed: bool,
    touchpad_scrolling: bool,
    moving: bool,
    steal_mouse: bool,
    press_pos: PointF,
    start_pos: PointF,
    last_pos: PointF,
    // The C++ member is not initialized in the original constructor; false is
    // chosen here because it is the default reset state and threshold behavior.
    skip_swipe_threshold: bool,
    total_scroll_delta: PointF,

    mode_changed_handlers: Vec<Box<dyn FnMut()>>,
    interactive_changed_handlers: Vec<Box<dyn FnMut()>>,
    moving_changed_handlers: Vec<Box<dyn FnMut()>>,
    pressed_changed_handlers: Vec<Box<dyn FnMut()>>,
    swipe_ended_handlers: Vec<Box<dyn FnMut()>>,
    swipe_started_handlers: Vec<Box<dyn FnMut(PointF, PointF)>>,
    swipe_move_handlers: Vec<Box<dyn FnMut(f64, f64, f64, f64)>>,
    touchpad_scroll_started_handlers: Vec<Box<dyn FnMut(PointF)>>,
    touchpad_scroll_ended_handlers: Vec<Box<dyn FnMut()>>,
    touchpad_scroll_move_handlers: Vec<Box<dyn FnMut(f64, f64, f64, f64)>>,
    wheel_scrolled_handlers: Vec<Box<dyn FnMut(f64, f64)>>,
}

impl Default for SwipeArea {
    fn default() -> Self {
        Self::new()
    }
}

impl SwipeArea {
    pub fn new() -> Self {
        Self {
            item_id: 0,
            visible: true,
            enabled: true,
            width: 0.0,
            height: 0.0,
            scene_position: PointF::default(),
            mode: Mode::BothAxis,
            interactive: true,
            pressed: false,
            touchpad_scrolling: false,
            moving: false,
            steal_mouse: false,
            press_pos: PointF::default(),
            start_pos: PointF::default(),
            last_pos: PointF::default(),
            skip_swipe_threshold: false,
            total_scroll_delta: PointF::default(),
            mode_changed_handlers: Vec::new(),
            interactive_changed_handlers: Vec::new(),
            moving_changed_handlers: Vec::new(),
            pressed_changed_handlers: Vec::new(),
            swipe_ended_handlers: Vec::new(),
            swipe_started_handlers: Vec::new(),
            swipe_move_handlers: Vec::new(),
            touchpad_scroll_started_handlers: Vec::new(),
            touchpad_scroll_ended_handlers: Vec::new(),
            touchpad_scroll_move_handlers: Vec::new(),
            wheel_scrolled_handlers: Vec::new(),
        }
    }

    pub fn item_id(&self) -> ItemId {
        self.item_id
    }

    pub fn set_item_id(&mut self, item_id: ItemId) {
        self.item_id = item_id;
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn set_visible(&mut self, visible: bool) {
        self.visible = visible;
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    pub fn size(&self) -> (f64, f64) {
        (self.width, self.height)
    }

    pub fn set_size(&mut self, width: f64, height: f64) {
        self.width = width;
        self.height = height;
    }

    pub fn scene_position(&self) -> PointF {
        self.scene_position
    }

    pub fn set_scene_position(&mut self, position: PointF) {
        self.scene_position = position;
    }

    pub fn map_from_scene(&self, point: PointF) -> PointF {
        point - self.scene_position
    }

    pub fn contains(&self, point: PointF) -> bool {
        point.x >= 0.0 && point.x < self.width && point.y >= 0.0 && point.y < self.height
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
        for handler in &mut self.mode_changed_handlers {
            handler();
        }
    }

    pub fn interactive(&self) -> bool {
        self.interactive
    }

    pub fn set_interactive(&mut self, interactive: bool) {
        self.interactive = interactive;
        for handler in &mut self.interactive_changed_handlers {
            handler();
        }
    }

    pub fn moving(&self) -> bool {
        self.moving
    }

    pub fn pressed(&self) -> bool {
        self.pressed
    }

    pub fn set_skip_swipe_threshold(&mut self, value: bool) {
        self.skip_swipe_threshold = value;
    }

    pub fn on_mode_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.mode_changed_handlers.push(Box::new(handler));
    }

    pub fn on_interactive_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.interactive_changed_handlers.push(Box::new(handler));
    }

    pub fn on_moving_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.moving_changed_handlers.push(Box::new(handler));
    }

    pub fn on_pressed_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.pressed_changed_handlers.push(Box::new(handler));
    }

    pub fn on_swipe_ended<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.swipe_ended_handlers.push(Box::new(handler));
    }

    pub fn on_swipe_started<F>(&mut self, handler: F)
    where
        F: FnMut(PointF, PointF) + 'static,
    {
        self.swipe_started_handlers.push(Box::new(handler));
    }

    pub fn on_swipe_move<F>(&mut self, handler: F)
    where
        F: FnMut(f64, f64, f64, f64) + 'static,
    {
        self.swipe_move_handlers.push(Box::new(handler));
    }

    pub fn on_touchpad_scroll_started<F>(&mut self, handler: F)
    where
        F: FnMut(PointF) + 'static,
    {
        self.touchpad_scroll_started_handlers
            .push(Box::new(handler));
    }

    pub fn on_touchpad_scroll_ended<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.touchpad_scroll_ended_handlers.push(Box::new(handler));
    }

    pub fn on_touchpad_scroll_move<F>(&mut self, handler: F)
    where
        F: FnMut(f64, f64, f64, f64) + 'static,
    {
        self.touchpad_scroll_move_handlers.push(Box::new(handler));
    }

    pub fn on_wheel_scrolled<F>(&mut self, handler: F)
    where
        F: FnMut(f64, f64) + 'static,
    {
        self.wheel_scrolled_handlers.push(Box::new(handler));
    }

    /// Port of `childMouseEventFilter`.
    pub fn child_mouse_event_filter(
        &mut self,
        receiver: Option<Receiver>,
        event: &mut PointerEvent,
    ) -> bool {
        if !self.visible || !self.enabled || !self.interactive {
            self.reset_swipe();
            return false;
        }
        if event.ungrab_mouse {
            return false;
        }
        self.filter_pointer_event(receiver, event)
    }

    /// Port of `filterPointerEvent`; returns whether the event was filtered.
    pub fn filter_pointer_event(
        &mut self,
        receiver: Option<Receiver>,
        event: &mut PointerEvent,
    ) -> bool {
        let Some(first_point) = event.points.first().copied() else {
            return false;
        };

        if event.point_count() == 1 && event.exclusive_grabber == Some(self.item_id) {
            event.accepted = true;
            return true;
        }

        let local_pos = self.map_from_scene(first_point.scene_position);
        let receiver_disabled = receiver.is_some_and(|item| !item.enabled);
        let receiver_keeps_grab =
            receiver.is_some_and(|item| item.keep_mouse_grab || item.keep_touch_grab);

        if (self.steal_mouse || self.contains(local_pos))
            && (receiver.is_none() || !receiver_keeps_grab || receiver_disabled)
        {
            let mut localized_event = event.clone();
            localized_event.accepted = false;
            match first_point.state {
                PointState::Updated => self.handle_move_event(&mut localized_event, local_pos),
                PointState::Pressed => self.handle_press_event(&mut localized_event, local_pos),
                PointState::Released => self.handle_release_event(&mut localized_event, local_pos),
                PointState::Stationary | PointState::Unknown => {}
            }

            if (receiver.is_some()
                && self.steal_mouse
                && !receiver_keeps_grab
                && receiver.is_some_and(|item| item.id != self.item_id))
                || receiver_disabled
            {
                event.set_exclusive_grabber(first_point, self.item_id);
            }

            let filtered = self.steal_mouse || receiver_disabled;
            if filtered {
                event.accepted = true;
            }
            return filtered;
        }

        if first_point.state == PointState::Released || (receiver_keeps_grab && !receiver_disabled)
        {
            self.reset_swipe();
        }
        false
    }

    pub fn mouse_move_event(&mut self, event: &mut PointerEvent) {
        if self.interactive {
            if let Some(point) = event.points.first().copied() {
                self.handle_move_event(event, point.position);
            }
            event.accepted = true;
        }
    }

    pub fn mouse_press_event(&mut self, event: &mut PointerEvent) {
        if self.interactive {
            if let Some(point) = event.points.first().copied() {
                self.handle_press_event(event, point.position);
            }
            event.accepted = true;
        }
    }

    pub fn mouse_release_event(&mut self, event: &mut PointerEvent) {
        if self.interactive {
            if let Some(point) = event.points.first().copied() {
                self.handle_release_event(event, point.position);
            }
            event.accepted = true;
        }
    }

    /// Port of `touchEvent`.
    pub fn touch_event(&mut self, event: &mut PointerEvent) {
        let Some(point) = event.points.first().copied() else {
            return;
        };
        if !self.interactive {
            return;
        }

        match point.state {
            PointState::Pressed => self.handle_press_event(event, point.position),
            PointState::Updated => self.handle_move_event(event, point.position),
            PointState::Released => self.handle_release_event(event, point.position),
            PointState::Stationary | PointState::Unknown => return,
        }
        event.accepted = true;
    }

    /// Port of `wheelEvent`.
    pub fn wheel_event(&mut self, event: &mut WheelEvent) {
        if !self.interactive {
            return;
        }

        event.accepted = false;
        let (mut delta_x, mut delta_y) = if !event.pixel_delta.is_null() {
            (event.pixel_delta.x, event.pixel_delta.y)
        } else if !event.angle_delta.is_null() {
            (
                (event.angle_delta.x / 120.0) * 40.0,
                (event.angle_delta.y / 120.0) * 40.0,
            )
        } else {
            (0.0, 0.0)
        };

        if self.mode == Mode::HorizontalOnly {
            delta_y = 0.0;
        } else if self.mode == Mode::VerticalOnly {
            delta_x = 0.0;
        }

        match event.phase {
            ScrollPhase::ScrollBegin if !self.touchpad_scrolling => {
                self.touchpad_scrolling = true;
                self.total_scroll_delta = PointF::default();
                let point = event
                    .points
                    .first()
                    .map_or(PointF::default(), |point| point.position);
                for handler in &mut self.touchpad_scroll_started_handlers {
                    handler(point);
                }
                event.accepted = true;
            }
            ScrollPhase::ScrollEnd if self.touchpad_scrolling => {
                self.touchpad_scrolling = false;
                self.total_scroll_delta = PointF::default();
                for handler in &mut self.touchpad_scroll_ended_handlers {
                    handler();
                }
                event.accepted = true;
            }
            _ => {}
        }

        if self.touchpad_scrolling {
            let points = event.points.clone();
            for point in points {
                event.add_passive_grabber(point, self.item_id);
            }
            self.total_scroll_delta = PointF::new(
                self.total_scroll_delta.x + delta_x,
                self.total_scroll_delta.y + delta_y,
            );
            for handler in &mut self.touchpad_scroll_move_handlers {
                handler(
                    self.total_scroll_delta.x,
                    self.total_scroll_delta.y,
                    delta_x,
                    delta_y,
                );
            }
            event.accepted = true;
            return;
        }

        if delta_x != 0.0 || delta_y != 0.0 {
            for handler in &mut self.wheel_scrolled_handlers {
                handler(delta_x, delta_y);
            }
            event.accepted = true;
        }
    }

    fn set_moving(&mut self, moving: bool) {
        self.moving = moving;
        for handler in &mut self.moving_changed_handlers {
            handler();
        }
    }

    fn set_pressed(&mut self, pressed: bool) {
        self.pressed = pressed;
        for handler in &mut self.pressed_changed_handlers {
            handler();
        }
    }

    /// Port of `resetSwipe`.
    pub fn reset_swipe(&mut self) {
        self.skip_swipe_threshold = false;
        self.steal_mouse = false;
        if self.pressed {
            self.set_pressed(false);
        }
        if self.moving {
            self.set_moving(false);
        }
    }

    fn handle_press_event(&mut self, _event: &mut PointerEvent, point: PointF) {
        // ignore more touch events
        if self.pressed {
            return;
        }

        self.set_pressed(true);
        self.steal_mouse = false;
        self.press_pos = point;
        self.last_pos = self.press_pos;
    }

    fn handle_release_event(&mut self, _event: &mut PointerEvent, _point: PointF) {
        if self.moving {
            for handler in &mut self.swipe_ended_handlers {
                handler();
            }
        }
        self.reset_swipe();
    }

    fn handle_move_event(&mut self, _event: &mut PointerEvent, point: PointF) {
        if !self.steal_mouse {
            if !self.skip_swipe_threshold {
                if self.mode == Mode::VerticalOnly
                    && (point.y - self.press_pos.y).abs() < SWIPE_REGISTER_THRESHOLD
                {
                    return;
                } else if self.mode == Mode::HorizontalOnly
                    && (point.x - self.press_pos.x).abs() < SWIPE_REGISTER_THRESHOLD
                {
                    return;
                } else if self.mode == Mode::BothAxis
                    && (point.manhattan_length() - self.press_pos.manhattan_length()).abs()
                        < SWIPE_REGISTER_THRESHOLD
                {
                    return;
                }
            }

            self.skip_swipe_threshold = false;

            // We now start the swipe, stealing it from children.
            self.start_pos = point;
            self.last_pos = point;
            self.steal_mouse = true;
            self.set_moving(true);
            for handler in &mut self.swipe_started_handlers {
                handler(self.start_pos, self.press_pos);
            }
        }

        let total_delta = point - self.start_pos;
        let delta = point - self.last_pos;
        self.last_pos = point;

        // Ensure this is called AFTER swipeStarted().
        for handler in &mut self.swipe_move_handlers {
            handler(total_delta.x, total_delta.y, delta.x, delta.y);
        }
    }
}
