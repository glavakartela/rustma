// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2024 Micah Stanley <stanleymicah@proton.me>
// SPDX-FileCopyrightText: 2024-2025 Luis Büchi <luis.buechi@kdemail.net>
// SPDX-FileCopyrightText: 2026 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// Where the tasks are placed in the task switcher when it is opened, and how the list scrolls.
///
/// Tasks are placed in columns from right to left, filling each column from top to bottom.
/// Positions are in the coordinates of the task list, relative to the task centered on the screen.
pub struct TaskLayout {
    count: i32,
    window_size: (f64, f64),
    spacing: f64,
    header_height: f64,
    scroll_position: f64,
    layout_changed_handlers: Vec<Box<dyn FnMut()>>,
    scroll_position_changed_handlers: Vec<Box<dyn FnMut()>>,
    displayed_scroll_position_changed_handlers: Vec<Box<dyn FnMut()>>,
}

impl Default for TaskLayout {
    fn default() -> Self {
        Self::new()
    }
}

impl TaskLayout {
    pub fn new() -> Self {
        Self {
            count: 0,
            window_size: (0.0, 0.0),
            spacing: 0.0,
            header_height: 0.0,
            scroll_position: 0.0,
            layout_changed_handlers: Vec::new(),
            scroll_position_changed_handlers: Vec::new(),
            displayed_scroll_position_changed_handlers: Vec::new(),
        }
    }

    pub fn count(&self) -> i32 {
        self.count
    }

    pub fn set_count(&mut self, count: i32) {
        if self.count != count {
            self.count = count;
            self.emit_layout_changed();
        }
    }

    /// Returns the real window size as (width, height).
    pub fn window_size(&self) -> (f64, f64) {
        self.window_size
    }

    /// Sets the real window size as (width, height).
    pub fn set_window_size(&mut self, window_size: (f64, f64)) {
        if self.window_size != window_size {
            self.window_size = window_size;
            self.emit_layout_changed();
        }
    }

    pub fn spacing(&self) -> f64 {
        self.spacing
    }

    pub fn set_spacing(&mut self, spacing: f64) {
        if self.spacing != spacing {
            self.spacing = spacing;
            self.emit_layout_changed();
        }
    }

    pub fn header_height(&self) -> f64 {
        self.header_height
    }

    pub fn set_header_height(&mut self, header_height: f64) {
        if self.header_height != header_height {
            self.header_height = header_height;
            self.emit_layout_changed();
        }
    }

    pub fn scroll_position(&self) -> f64 {
        self.scroll_position
    }

    pub fn set_scroll_position(&mut self, scroll_position: f64) {
        if self.scroll_position != scroll_position {
            self.scroll_position = scroll_position;
            for handler in &mut self.scroll_position_changed_handlers {
                handler();
            }
        }
    }

    pub fn on_layout_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.layout_changed_handlers.push(Box::new(handler));
    }

    pub fn on_scroll_position_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.scroll_position_changed_handlers
            .push(Box::new(handler));
    }

    fn emit_layout_changed(&mut self) {
        for handler in &mut self.layout_changed_handlers {
            handler();
        }
    }
}

/// The abstract layout contract, implemented here by the source's Carousel layout.
pub trait TaskLayoutBehavior {
    fn base(&self) -> &TaskLayout;
    fn base_mut(&mut self) -> &mut TaskLayout;

    fn rows(&self) -> i32;
    fn preview_scale(&self) -> f64;
    fn over_drag_scale_range(&self) -> f64;
    fn scroll_minimum(&self) -> f64;
    fn scroll_maximum(&self) -> f64;
    fn scroll_position_for_task(&self, index: i32) -> f64;
    fn column_at(&self, scroll_position: f64) -> f64;

    fn column_count(&self) -> i32 {
        (f64::from(self.base().count()) / f64::from(self.rows())).ceil() as i32
    }

    fn task_width(&self) -> f64 {
        self.base().window_size().0 * self.preview_scale()
    }

    fn task_height(&self) -> f64 {
        self.base().window_size().1 * self.preview_scale() + self.base().header_height()
    }

    fn content_width(&self) -> f64 {
        f64::from((self.column_count() - 1).max(0)) * self.step() + self.task_width()
    }

    fn rows_overhang(&self) -> f64 {
        (f64::from(self.rows() - 1) / 2.0) * (self.task_height() + self.base().spacing())
    }

    fn step(&self) -> f64 {
        self.task_width() + self.base().spacing()
    }

    fn column_of(&self, index: i32) -> i32 {
        (f64::from(index) / f64::from(self.rows())).floor() as i32
    }

    fn row_of(&self, index: i32) -> i32 {
        index % self.rows()
    }

    fn task_x(&self, index: i32) -> f64 {
        -f64::from(self.column_of(index)) * self.step()
    }

    fn row_offset(&self, index: i32) -> f64 {
        (f64::from(self.row_of(index)) - f64::from(self.rows() - 1) / 2.0)
            * (self.task_height() + self.base().spacing())
    }

    fn task_at(&self, scroll_position: f64, current_index: i32) -> i32 {
        // JavaScript Math.round(): halfway values go towards +infinity.
        let column = (self.column_at(scroll_position) + 0.5).floor() as i32;
        let index = column * self.rows() + self.row_of(current_index);
        index.max(0).min(self.base().count() - 1)
    }

    fn clamp_scroll(&self, scroll_position: f64) -> f64 {
        scroll_position
            .max(self.scroll_minimum())
            .min(self.scroll_maximum())
    }

    fn displayed_scroll_position(&self) -> f64 {
        let scroll_position = self.base().scroll_position();
        let clamped = self.clamp_scroll(scroll_position);
        let overscroll = scroll_position - clamped;
        // rubber band: starts at about half the finger speed, never further than the limit
        let limit = self.base().window_size().0 / 4.0;
        if overscroll == 0.0 || limit <= 0.0 {
            return clamped;
        }
        let resisted = limit * (1.0 - 1.0 / (overscroll.abs() * 0.55 / limit + 1.0));
        clamped + resisted.copysign(overscroll)
    }
}

/// A single row of large tasks, the current task centered on the screen.
#[derive(Default)]
pub struct CarouselTaskLayout {
    base: TaskLayout,
}

impl CarouselTaskLayout {
    pub fn new() -> Self {
        Self {
            base: TaskLayout::new(),
        }
    }

    pub fn count(&self) -> i32 {
        self.base.count()
    }

    pub fn set_count(&mut self, count: i32) {
        self.base.set_count(count);
    }

    pub fn window_size(&self) -> (f64, f64) {
        self.base.window_size()
    }

    pub fn set_window_size(&mut self, size: (f64, f64)) {
        self.base.set_window_size(size);
    }

    pub fn spacing(&self) -> f64 {
        self.base.spacing()
    }

    pub fn set_spacing(&mut self, spacing: f64) {
        self.base.set_spacing(spacing);
    }

    pub fn header_height(&self) -> f64 {
        self.base.header_height()
    }

    pub fn set_header_height(&mut self, height: f64) {
        self.base.set_header_height(height);
    }

    pub fn scroll_position(&self) -> f64 {
        self.base.scroll_position()
    }

    pub fn set_scroll_position(&mut self, position: f64) {
        self.base.set_scroll_position(position);
    }

    pub fn on_layout_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.base.on_layout_changed(handler);
    }

    pub fn on_scroll_position_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.base.on_scroll_position_changed(handler);
    }

    pub fn rows(&self) -> i32 {
        <Self as TaskLayoutBehavior>::rows(self)
    }

    pub fn preview_scale(&self) -> f64 {
        <Self as TaskLayoutBehavior>::preview_scale(self)
    }

    pub fn over_drag_scale_range(&self) -> f64 {
        <Self as TaskLayoutBehavior>::over_drag_scale_range(self)
    }

    pub fn scroll_minimum(&self) -> f64 {
        <Self as TaskLayoutBehavior>::scroll_minimum(self)
    }

    pub fn scroll_maximum(&self) -> f64 {
        <Self as TaskLayoutBehavior>::scroll_maximum(self)
    }

    pub fn column_count(&self) -> i32 {
        <Self as TaskLayoutBehavior>::column_count(self)
    }

    pub fn task_width(&self) -> f64 {
        <Self as TaskLayoutBehavior>::task_width(self)
    }

    pub fn task_height(&self) -> f64 {
        <Self as TaskLayoutBehavior>::task_height(self)
    }

    pub fn content_width(&self) -> f64 {
        <Self as TaskLayoutBehavior>::content_width(self)
    }

    pub fn rows_overhang(&self) -> f64 {
        <Self as TaskLayoutBehavior>::rows_overhang(self)
    }

    pub fn column_of(&self, index: i32) -> i32 {
        <Self as TaskLayoutBehavior>::column_of(self, index)
    }

    pub fn row_of(&self, index: i32) -> i32 {
        <Self as TaskLayoutBehavior>::row_of(self, index)
    }

    pub fn task_x(&self, index: i32) -> f64 {
        <Self as TaskLayoutBehavior>::task_x(self, index)
    }

    pub fn row_offset(&self, index: i32) -> f64 {
        <Self as TaskLayoutBehavior>::row_offset(self, index)
    }

    pub fn task_at(&self, scroll_position: f64, current_index: i32) -> i32 {
        <Self as TaskLayoutBehavior>::task_at(self, scroll_position, current_index)
    }

    pub fn clamp_scroll(&self, scroll_position: f64) -> f64 {
        <Self as TaskLayoutBehavior>::clamp_scroll(self, scroll_position)
    }

    pub fn displayed_scroll_position(&self) -> f64 {
        <Self as TaskLayoutBehavior>::displayed_scroll_position(self)
    }

    pub fn scroll_position_for_task(&self, index: i32) -> f64 {
        <Self as TaskLayoutBehavior>::scroll_position_for_task(self, index)
    }
}

impl TaskLayoutBehavior for CarouselTaskLayout {
    fn base(&self) -> &TaskLayout {
        &self.base
    }

    fn base_mut(&mut self) -> &mut TaskLayout {
        &mut self.base
    }

    fn rows(&self) -> i32 {
        1
    }

    fn preview_scale(&self) -> f64 {
        // large enough for the task to be recognizable, while showing the adjacent tasks on the sides
        0.6
    }

    fn over_drag_scale_range(&self) -> f64 {
        // shrinks at the same rate as while opening
        1.0 / self.preview_scale() - 1.0
    }

    fn scroll_minimum(&self) -> f64 {
        if self.base.count() > 0 {
            self.task_x(self.base.count() - 1)
        } else {
            0.0
        }
    }

    fn scroll_maximum(&self) -> f64 {
        0.0
    }

    fn scroll_position_for_task(&self, index: i32) -> f64 {
        self.task_x(index)
    }

    fn column_at(&self, scroll_position: f64) -> f64 {
        -scroll_position / self.step()
    }
}

/// The place of one task in a layout, as properties that update when the layout changes.
pub struct TaskPlacement {
    layout: Option<Rc<RefCell<CarouselTaskLayout>>>,
    index: i32,
    generation: Rc<Cell<u64>>,
    placement_changed_handlers: Rc<RefCell<Vec<Box<dyn FnMut()>>>>,
    layout_changed_handlers: Vec<Box<dyn FnMut()>>,
    index_changed_handlers: Vec<Box<dyn FnMut()>>,
}

impl Default for TaskPlacement {
    fn default() -> Self {
        Self::new()
    }
}

impl TaskPlacement {
    pub fn new() -> Self {
        Self {
            layout: None,
            index: 0,
            generation: Rc::new(Cell::new(0)),
            placement_changed_handlers: Rc::new(RefCell::new(Vec::new())),
            layout_changed_handlers: Vec::new(),
            index_changed_handlers: Vec::new(),
        }
    }

    pub fn layout(&self) -> Option<Rc<RefCell<CarouselTaskLayout>>> {
        self.layout.clone()
    }

    pub fn set_layout(&mut self, layout: Option<Rc<RefCell<CarouselTaskLayout>>>) {
        if match (&self.layout, &layout) {
            (Some(current), Some(new)) => Rc::ptr_eq(current, new),
            (None, None) => true,
            _ => false,
        } {
            return;
        }

        let generation = self.generation.get().wrapping_add(1);
        self.generation.set(generation);
        self.layout = layout;

        if let Some(layout) = &self.layout {
            let expected_generation = generation;
            let active_generation = Rc::clone(&self.generation);
            let handlers = Rc::clone(&self.placement_changed_handlers);
            layout.borrow_mut().on_layout_changed(move || {
                if active_generation.get() == expected_generation {
                    for handler in handlers.borrow_mut().iter_mut() {
                        handler();
                    }
                }
            });
        }

        for handler in &mut self.layout_changed_handlers {
            handler();
        }
        self.emit_placement_changed();
    }

    pub fn index(&self) -> i32 {
        self.index
    }

    pub fn set_index(&mut self, index: i32) {
        if self.index != index {
            self.index = index;
            for handler in &mut self.index_changed_handlers {
                handler();
            }
            self.emit_placement_changed();
        }
    }

    pub fn column(&self) -> i32 {
        self.layout
            .as_ref()
            .map(|layout| layout.borrow().column_of(self.index))
            .unwrap_or(0)
    }

    pub fn row(&self) -> i32 {
        self.layout
            .as_ref()
            .map(|layout| layout.borrow().row_of(self.index))
            .unwrap_or(0)
    }

    pub fn x(&self) -> f64 {
        self.layout
            .as_ref()
            .map(|layout| layout.borrow().task_x(self.index))
            .unwrap_or(0.0)
    }

    pub fn row_offset(&self) -> f64 {
        self.layout
            .as_ref()
            .map(|layout| layout.borrow().row_offset(self.index))
            .unwrap_or(0.0)
    }

    pub fn scroll_position(&self) -> f64 {
        self.layout
            .as_ref()
            .map(|layout| layout.borrow().scroll_position_for_task(self.index))
            .unwrap_or(0.0)
    }

    pub fn on_layout_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.layout_changed_handlers.push(Box::new(handler));
    }

    pub fn on_index_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.index_changed_handlers.push(Box::new(handler));
    }

    pub fn on_placement_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.placement_changed_handlers
            .borrow_mut()
            .push(Box::new(handler));
    }

    fn emit_placement_changed(&self) {
        for handler in self.placement_changed_handlers.borrow_mut().iter_mut() {
            handler();
        }
    }
}
