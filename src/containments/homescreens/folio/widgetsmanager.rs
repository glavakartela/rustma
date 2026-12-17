// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2023 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::fmt;
use std::sync::Arc;

/// Representation of a `Plasma::Applet` instance loaded into the containment.
///
/// NOTE(port): Replaces `Plasma::Applet *` with a reference-counted handle so
/// `WidgetsManager` can preserve pointer-identity containment checks via
/// `Arc::ptr_eq` and numeric widget lookup via `id()`.
#[derive(Debug, Clone)]
pub struct PlasmaApplet {
    id: u32,
}

impl PlasmaApplet {
    /// Creates a new applet handle with the given numeric applet ID.
    pub fn new(id: u32) -> Self {
        Self { id }
    }

    /// Returns the numeric identifier of this applet (`Plasma::Applet::id()`).
    pub fn id(&self) -> u32 {
        self.id
    }
}

type WidgetCallback = Box<dyn FnMut(Arc<PlasmaApplet>)>;

/// Keeps a list of all instances of `PlasmaApplet` loaded into the containment,
/// allowing `FolioWidget`s to look up their corresponding applet by ID.
pub struct WidgetsManager {
    widgets: Vec<Arc<PlasmaApplet>>,
    widget_added_handlers: Vec<WidgetCallback>,
    widget_removed_handlers: Vec<WidgetCallback>,
}

impl Default for WidgetsManager {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for WidgetsManager {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WidgetsManager")
            .field("widgets", &self.widgets)
            .field("widget_added_handlers", &self.widget_added_handlers.len())
            .field(
                "widget_removed_handlers",
                &self.widget_removed_handlers.len(),
            )
            .finish()
    }
}

impl WidgetsManager {
    /// Creates an empty `WidgetsManager`.
    pub fn new() -> Self {
        Self {
            widgets: Vec::new(),
            widget_added_handlers: Vec::new(),
            widget_removed_handlers: Vec::new(),
        }
    }

    /// Returns the widget whose `id()` matches `id` when cast to `i32`, if present.
    pub fn get_widget(&self, id: i32) -> Option<Arc<PlasmaApplet>> {
        self.widgets
            .iter()
            .find(|widget| (widget.id() as i32) == id)
            .cloned()
    }

    /// Registers `applet` if it is not already tracked (by pointer identity) and
    /// notifies `widget_added` listeners.
    pub fn add_widget(&mut self, applet: Arc<PlasmaApplet>) {
        if !self.widgets.iter().any(|w| Arc::ptr_eq(w, &applet)) {
            self.widgets.push(Arc::clone(&applet));
            for handler in &mut self.widget_added_handlers {
                handler(Arc::clone(&applet));
            }
        }
    }

    /// Unregisters `applet` if present (by pointer identity) and notifies
    /// `widget_removed` listeners.
    pub fn remove_widget(&mut self, applet: &Arc<PlasmaApplet>) {
        if let Some(index) = self.widgets.iter().position(|w| Arc::ptr_eq(w, applet)) {
            let removed = self.widgets.remove(index);
            for handler in &mut self.widget_removed_handlers {
                handler(Arc::clone(&removed));
            }
        }
    }

    /// Connects a callback for the `widgetAdded` signal.
    pub fn on_widget_added<F>(&mut self, handler: F)
    where
        F: FnMut(Arc<PlasmaApplet>) + 'static,
    {
        self.widget_added_handlers.push(Box::new(handler));
    }

    /// Connects a callback for the `widgetRemoved` signal.
    pub fn on_widget_removed<F>(&mut self, handler: F)
    where
        F: FnMut(Arc<PlasmaApplet>) + 'static,
    {
        self.widget_removed_handlers.push(Box::new(handler));
    }

    /// Returns a slice of all currently managed widgets.
    pub fn widgets(&self) -> &[Arc<PlasmaApplet>] {
        &self.widgets
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn add_get_and_remove_widget() {
        let mut manager = WidgetsManager::new();
        let added_ids = Rc::new(RefCell::new(Vec::new()));
        let removed_ids = Rc::new(RefCell::new(Vec::new()));

        {
            let added_ids = Rc::clone(&added_ids);
            manager.on_widget_added(move |applet| {
                added_ids.borrow_mut().push(applet.id());
            });
        }
        {
            let removed_ids = Rc::clone(&removed_ids);
            manager.on_widget_removed(move |applet| {
                removed_ids.borrow_mut().push(applet.id());
            });
        }

        let w1 = Arc::new(PlasmaApplet::new(42));
        let w2 = Arc::new(PlasmaApplet::new(7));

        manager.add_widget(Arc::clone(&w1));
        manager.add_widget(Arc::clone(&w1)); // duplicate pointer ignored
        manager.add_widget(Arc::clone(&w2));

        assert_eq!(*added_ids.borrow(), vec![42, 7]);
        assert!(Arc::ptr_eq(&manager.get_widget(42).unwrap(), &w1));
        assert!(Arc::ptr_eq(&manager.get_widget(7).unwrap(), &w2));
        assert!(manager.get_widget(99).is_none());

        manager.remove_widget(&w1);
        manager.remove_widget(&w1); // already removed
        assert_eq!(*removed_ids.borrow(), vec![42]);
        assert!(manager.get_widget(42).is_none());
        assert_eq!(manager.widgets().len(), 1);
    }
}
