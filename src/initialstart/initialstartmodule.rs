// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2024 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: LGPL-2.0-or-later

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

/// Reference-counted handle for a child object held in `InitialStartModule::children`.
pub type ChildObject = Rc<RefCell<dyn Any>>;

/// Reference-counted handle for the UI item assigned to `InitialStartModule::content_item`.
pub type ContentItem = Rc<RefCell<dyn Any>>;

/// Rust port of `InitialStartModule`, representing an initial-start wizard module.
///
/// `children` backs the original constant `QQmlListProperty<QObject>` default property.
pub struct InitialStartModule {
    name: String,
    available: bool,
    content_item: Option<ContentItem>,
    children: Vec<ChildObject>,
    name_changed_handlers: Vec<Box<dyn FnMut()>>,
    available_changed_handlers: Vec<Box<dyn FnMut()>>,
    content_item_changed_handlers: Vec<Box<dyn FnMut()>>,
}

impl InitialStartModule {
    /// Creates a new `InitialStartModule` with `available` initialized to `true`.
    pub fn new() -> Self {
        Self {
            name: String::new(),
            available: true,
            content_item: None,
            children: Vec::new(),
            name_changed_handlers: Vec::new(),
            available_changed_handlers: Vec::new(),
            content_item_changed_handlers: Vec::new(),
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn set_name(&mut self, name: impl Into<String>) {
        let name = name.into();
        if self.name == name {
            return;
        }
        self.name = name;
        for handler in &mut self.name_changed_handlers {
            handler();
        }
    }

    pub fn available(&self) -> bool {
        self.available
    }

    pub fn set_available(&mut self, available: bool) {
        if self.available == available {
            return;
        }
        self.available = available;
        for handler in &mut self.available_changed_handlers {
            handler();
        }
    }

    pub fn content_item(&self) -> Option<&ContentItem> {
        self.content_item.as_ref()
    }

    pub fn set_content_item(&mut self, content_item: Option<ContentItem>) {
        let unchanged = match (&self.content_item, &content_item) {
            (None, None) => true,
            (Some(current), Some(next)) => Rc::ptr_eq(current, next),
            _ => false,
        };
        if unchanged {
            return;
        }
        self.content_item = content_item;
        for handler in &mut self.content_item_changed_handlers {
            handler();
        }
    }

    pub fn children(&self) -> &[ChildObject] {
        &self.children
    }

    pub fn children_mut(&mut self) -> &mut Vec<ChildObject> {
        &mut self.children
    }

    pub fn append_child(&mut self, child: ChildObject) {
        self.children.push(child);
    }

    pub fn child_count(&self) -> usize {
        self.children.len()
    }

    pub fn child_at(&self, index: usize) -> Option<&ChildObject> {
        self.children.get(index)
    }

    pub fn clear_children(&mut self) {
        self.children.clear();
    }

    pub fn on_name_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.name_changed_handlers.push(Box::new(handler));
    }

    pub fn on_available_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.available_changed_handlers.push(Box::new(handler));
    }

    pub fn on_content_item_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.content_item_changed_handlers.push(Box::new(handler));
    }
}

impl Default for InitialStartModule {
    fn default() -> Self {
        Self::new()
    }
}
