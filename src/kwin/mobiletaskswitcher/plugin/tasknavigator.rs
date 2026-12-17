// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2024 Micah Stanley &lt;stanleymicah@proton.me&gt;
// SPDX-FileCopyrightText: 2024-2025 Luis Büchi &lt;luis.buechi@kdemail.net&gt;
// SPDX-FileCopyrightText: 2026 Devin Lin &lt;devin@kde.org&gt;
// SPDX-License-Identifier: GPL-2.0-or-later

use crate::kwin_mobiletaskswitcher_plugin_tasklayout::CarouselTaskLayout;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

// how much the task list resists shrinking when dragged further up than the opened position,
// 1 would match the y position one to one
const OVER_DRAG_SCALE_RESISTANCE: f64 = 0.5;

// how far up from the opened position (relative to it) the task list follows the finger directly,
// before it starts resisting
const OVER_DRAG_DIRECT_TRACKING: f64 = 0.2;

/// Where the task switcher visually is:
/// Its scroll and open position, the scale the task list is shown at, and which task is current.
pub struct TaskNavigator {
    layout: Option<Rc<RefCell<CarouselTaskLayout>>>,
    tracking: bool,
    task_drawer_opened: bool,
    opened_y_position: f64,
    closing_scale: f64,
    started_in_app: bool,
    x_position: f64,
    y_position: f64,
    current_task_index: i32,
    initial_task_index: i32,
    displayed_task_index: i32,
    layout_changed_handlers: Vec<Box<dyn FnMut()>>,
    tracking_changed_handlers: Vec<Box<dyn FnMut()>>,
    origin_changed_handlers: Vec<Box<dyn FnMut()>>,
    x_position_changed_handlers: Vec<Box<dyn FnMut()>>,
    y_position_changed_handlers: Vec<Box<dyn FnMut()>>,
    current_task_index_changed_handlers: Vec<Box<dyn FnMut()>>,
    initial_task_index_changed_handlers: Vec<Box<dyn FnMut()>>,
    displayed_task_index_changed_handlers: Vec<Box<dyn FnMut()>>,
    scale_changed_handlers: Rc<RefCell<Vec<Box<dyn FnMut()>>>>,
    layout_generation: Rc<Cell<u64>>,
}

impl Default for TaskNavigator {
    fn default() -> Self {
        Self::new()
    }
}

impl TaskNavigator {
    pub fn new() -> Self {
        Self {
            layout: None,
            tracking: true,
            task_drawer_opened: false,
            opened_y_position: 0.0,
            closing_scale: 1.0,
            started_in_app: false,
            x_position: 0.0,
            y_position: 0.0,
            current_task_index: 0,
            initial_task_index: 0,
            displayed_task_index: 0,
            layout_changed_handlers: Vec::new(),
            tracking_changed_handlers: Vec::new(),
            origin_changed_handlers: Vec::new(),
            x_position_changed_handlers: Vec::new(),
            y_position_changed_handlers: Vec::new(),
            current_task_index_changed_handlers: Vec::new(),
            initial_task_index_changed_handlers: Vec::new(),
            displayed_task_index_changed_handlers: Vec::new(),
            scale_changed_handlers: Rc::new(RefCell::new(Vec::new())),
            layout_generation: Rc::new(Cell::new(0)),
        }
    }

    pub fn on_layout_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.layout_changed_handlers.push(Box::new(handler));
    }

    pub fn on_tracking_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.tracking_changed_handlers.push(Box::new(handler));
    }

    pub fn on_origin_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.origin_changed_handlers.push(Box::new(handler));
    }

    pub fn on_x_position_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.x_position_changed_handlers.push(Box::new(handler));
    }

    pub fn on_y_position_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.y_position_changed_handlers.push(Box::new(handler));
    }

    pub fn on_current_task_index_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.current_task_index_changed_handlers
            .push(Box::new(handler));
    }

    pub fn on_initial_task_index_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.initial_task_index_changed_handlers
            .push(Box::new(handler));
    }

    pub fn on_displayed_task_index_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.displayed_task_index_changed_handlers
            .push(Box::new(handler));
    }

    pub fn on_scale_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.scale_changed_handlers
            .borrow_mut()
            .push(Box::new(handler));
    }

    pub fn layout(&self) -> Option<Rc<RefCell<CarouselTaskLayout>>> {
        self.layout.clone()
    }

    pub fn set_layout(&mut self, layout: Option<Rc<RefCell<CarouselTaskLayout>>>) {
        let unchanged = match (&self.layout, &layout) {
            (Some(current), Some(new)) => Rc::ptr_eq(current, new),
            (None, None) => true,
            _ => false,
        };
        if unchanged {
            return;
        }

        let generation = self.layout_generation.get().wrapping_add(1);
        self.layout_generation.set(generation);
        self.layout = layout;

        if let Some(layout) = &self.layout {
            let active_generation = Rc::clone(&self.layout_generation);
            let expected_generation = generation;
            let handlers = Rc::clone(&self.scale_changed_handlers);
            layout.borrow_mut().on_layout_changed(move || {
                if active_generation.get() == expected_generation {
                    for handler in handlers.borrow_mut().iter_mut() {
                        handler();
                    }
                }
            });
            layout.borrow_mut().set_scroll_position(self.x_position);
        }

        Self::emit(&mut self.layout_changed_handlers);
        self.emit_scale_changed();
    }

    pub fn tracking(&self) -> bool {
        self.tracking
    }

    pub fn set_tracking(&mut self, tracking: bool) {
        if self.tracking != tracking {
            self.tracking = tracking;
            Self::emit(&mut self.tracking_changed_handlers);
        }
    }

    pub fn task_drawer_opened(&self) -> bool {
        self.task_drawer_opened
    }

    pub fn set_task_drawer_opened(&mut self, task_drawer_opened: bool) {
        if self.task_drawer_opened != task_drawer_opened {
            self.task_drawer_opened = task_drawer_opened;
            Self::emit(&mut self.origin_changed_handlers);
            self.emit_scale_changed();
        }
    }

    pub fn opened_y_position(&self) -> f64 {
        self.opened_y_position
    }

    pub fn set_opened_y_position(&mut self, opened_y_position: f64) {
        if self.opened_y_position != opened_y_position {
            self.opened_y_position = opened_y_position;
            self.emit_scale_changed();
        }
    }

    pub fn closing_scale(&self) -> f64 {
        self.closing_scale
    }

    pub fn set_closing_scale(&mut self, closing_scale: f64) {
        if self.closing_scale != closing_scale {
            self.closing_scale = closing_scale;
            self.emit_scale_changed();
        }
    }

    pub fn started_in_app(&self) -> bool {
        self.started_in_app
    }

    pub fn set_started_in_app(&mut self, started_in_app: bool) {
        if self.started_in_app != started_in_app {
            self.started_in_app = started_in_app;
            Self::emit(&mut self.origin_changed_handlers);
            self.emit_scale_changed();
        }
    }

    pub fn on_home_screen(&self) -> bool {
        !self.started_in_app && !self.task_drawer_opened
    }

    pub fn x_position(&self) -> f64 {
        self.x_position
    }

    pub fn set_x_position(&mut self, x_position: f64) {
        if self.x_position != x_position {
            self.x_position = x_position;
            if let Some(layout) = &self.layout {
                layout.borrow_mut().set_scroll_position(x_position);
            }
            Self::emit(&mut self.x_position_changed_handlers);
            self.update_current_task();
        }
    }

    pub fn y_position(&self) -> f64 {
        self.y_position
    }

    pub fn set_y_position(&mut self, y_position: f64) {
        if self.y_position != y_position {
            self.y_position = y_position;
            Self::emit(&mut self.y_position_changed_handlers);
            self.emit_scale_changed();
        }
    }

    pub fn current_task_index(&self) -> i32 {
        self.current_task_index
    }

    pub fn set_current_task_index(&mut self, index: i32) {
        if self.current_task_index != index {
            self.current_task_index = index;
            Self::emit(&mut self.current_task_index_changed_handlers);
        }
    }

    pub fn initial_task_index(&self) -> i32 {
        self.initial_task_index
    }

    fn set_initial_task_index(&mut self, index: i32) {
        if self.initial_task_index != index {
            self.initial_task_index = index;
            Self::emit(&mut self.initial_task_index_changed_handlers);
        }
    }

    pub fn displayed_task_index(&self) -> i32 {
        self.displayed_task_index
    }

    fn set_displayed_task_index(&mut self, index: i32) {
        if self.displayed_task_index != index {
            self.displayed_task_index = index;
            Self::emit(&mut self.displayed_task_index_changed_handlers);
        }
    }

    fn count(&self) -> i32 {
        self.layout
            .as_ref()
            .map(|layout| layout.borrow().count())
            .unwrap_or(0)
    }

    fn scroll_position_for_task(&self, index: i32) -> f64 {
        self.layout
            .as_ref()
            .map(|layout| layout.borrow().scroll_position_for_task(index))
            .unwrap_or(0.0)
    }

    fn clamp_index(&self, index: i32) -> i32 {
        0.max((self.count() - 1).min(index))
    }

    pub fn start(&mut self, index: i32) {
        self.set_initial_task_index(index);
        self.set_current_task_index(index);
        self.set_displayed_task_index(index);
        self.go_to_task(index);
    }

    pub fn begin_gesture(&mut self) {
        self.set_displayed_task_index(self.current_task_index);
    }

    pub fn go_to_task(&mut self, index: i32) {
        self.set_x_position(self.scroll_position_for_task(index));
    }

    pub fn follow_touch(&mut self, touch_x: f64, touch_y: f64) {
        // from an app the task fills the screen at the start, otherwise the task drawer is already opened
        self.set_y_position(
            touch_y.abs()
                + if self.task_drawer_opened || !self.started_in_app {
                    self.opened_y_position
                } else {
                    0.0
                },
        );

        // the tasks follow the finger sideways (at the scale they are shown at, which follows the y position),
        // except on the home screen, where the task drawer moves instead
        let mut x = self.scroll_position_for_task(self.initial_task_index);
        let scale = self.scale();
        if !self.on_home_screen() && scale > 0.0 {
            x -= touch_x / scale;
        }
        self.set_x_position(x);
    }

    pub fn over_dragged(&self) -> bool {
        self.y_position > self.opened_y_position
    }

    pub fn over_drag_offset(&self) -> f64 {
        if !self.over_dragged() {
            return 0.0;
        }
        // follow the finger directly at first
        let direct_tracking = self.opened_y_position * OVER_DRAG_DIRECT_TRACKING;
        if self.y_position < self.opened_y_position + direct_tracking {
            return self.y_position - self.opened_y_position;
        }
        // but more reluctantly the further up it goes: 1-2.3^(-progress) asymptotically approaches 1
        let progress =
            (self.y_position - direct_tracking - self.opened_y_position) / self.opened_y_position;
        (1.0 - 2.3_f64.powf(-progress)) * self.opened_y_position + direct_tracking
    }

    pub fn scale(&self) -> f64 {
        // closing overrides the scale, for a smoother closing animation
        if self.closing_scale < 1.0 && (self.started_in_app || self.task_drawer_opened) {
            return self.closing_scale;
        }
        let Some(layout) = &self.layout else {
            return 1.0;
        };
        let layout = layout.borrow();
        let preview_scale = layout.preview_scale();
        if preview_scale <= 0.0 {
            return 1.0;
        }

        // the scale at which a task fills the screen
        let max_scale = 1.0 / preview_scale;
        if self.opened_y_position <= 0.0 {
            return max_scale;
        }
        // shrinks while opening, and further (by the layout's range) when dragged further up than the opened position
        let subtract = (max_scale - 1.0)
            * (self.y_position.min(self.opened_y_position) / self.opened_y_position)
            + layout.over_drag_scale_range() * self.over_drag_offset() * OVER_DRAG_SCALE_RESISTANCE
                / self.opened_y_position;
        max_scale.min(max_scale - subtract)
    }

    pub fn update_current_task(&mut self) {
        if self.tracking {
            if let Some(layout) = &self.layout {
                let index = layout
                    .borrow()
                    .task_at(self.x_position, self.current_task_index);
                self.set_current_task_index(index);
            }
        }
    }

    pub fn remove_tasks(&mut self, first: i32, last: i32, count: i32) -> bool {
        let mut index = self.current_task_index;
        if last < index {
            index -= last - first + 1;
        } else if first <= index {
            index = first;
        }
        index = 0.max(index.min(count - 1));

        if index == self.current_task_index {
            return false;
        }
        self.set_current_task_index(index);
        true
    }

    pub fn nearest_task(&self) -> i32 {
        if self.layout.is_none()
            || self.x_position > self.scroll_position_for_task(self.current_task_index)
        {
            return self.current_task_index;
        }
        let index = self
            .layout
            .as_ref()
            .map(|layout| {
                layout
                    .borrow()
                    .task_at(self.x_position, self.current_task_index)
            })
            .unwrap_or(self.current_task_index);
        (self.count() - 1).min(index)
    }

    pub fn snap_target(&self, moving_right: bool) -> i32 {
        // the next column in the direction the list was moving, or back to the current task
        let rows = self
            .layout
            .as_ref()
            .map(|layout| layout.borrow().rows())
            .unwrap_or(1);
        let towards_newer =
            self.x_position > self.scroll_position_for_task(self.current_task_index);
        if towards_newer {
            if moving_right {
                self.current_task_index
            } else {
                0.max(self.current_task_index - rows)
            }
        } else if moving_right {
            (self.count() - 1).min(self.current_task_index + rows)
        } else {
            self.current_task_index
        }
    }

    pub fn scrub_target(&self, touch_x: f64, scrub_distance: f64) -> i32 {
        if scrub_distance <= 0.0 {
            return self.current_task_index;
        }
        // from the home screen, the first step goes to the most recent task
        let steps = (touch_x / scrub_distance).floor() as i32;
        self.clamp_index(self.initial_task_index + steps - if self.started_in_app { 0 } else { 1 })
    }

    pub fn quick_switch_target(&self, direction: i32) -> i32 {
        // flicking to the right goes to the app on the left (the next one), and the other way around.
        // On the home screen, the current task is the most recent one, which isn't shown yet
        let index = if self.on_home_screen() {
            self.current_task_index
        } else {
            self.current_task_index + direction
        };
        if direction == 0 || index < 0 || index >= self.count() {
            return -1;
        }
        index
    }

    fn emit_scale_changed(&self) {
        for handler in self.scale_changed_handlers.borrow_mut().iter_mut() {
            handler();
        }
    }

    fn emit(handlers: &mut [Box<dyn FnMut()>]) {
        for handler in handlers {
            handler();
        }
    }
}
