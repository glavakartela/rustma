// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2023 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::initialstart_initialstartmodule::InitialStartModule;

/// Module order used by the initial-start wizard.
pub const WIZARD_MODULE_ORDER: [&str; 6] = [
    "org.kde.plasma.mobileinitialstart.prepare",
    "org.kde.plasma.mobileinitialstart.time",
    "org.kde.plasma.mobileinitialstart.wifi",
    "org.kde.plasma.mobileinitialstart.cellular",
    "org.kde.plasma.mobileinitialstart.systemnavigation",
    "org.kde.plasma.mobileinitialstart.finished",
];

pub type ModuleItem = Rc<RefCell<InitialStartModule>>;

/// A discovered package and the module component created from it.
///
/// A `None` module represents a component that could not be created, matching
/// the original wizard's behavior of logging the failure and skipping that item.
#[derive(Clone)]
pub struct ModulePackage {
    pub plugin_id: String,
    pub module: Option<ModuleItem>,
}

impl ModulePackage {
    pub fn new(plugin_id: impl Into<String>, module: Option<ModuleItem>) -> Self {
        Self {
            plugin_id: plugin_id.into(),
            module,
        }
    }
}

type EventHandler = Box<dyn FnMut() + 'static>;

struct WizardState {
    module_packages: Vec<ModulePackage>,
    module_items: Vec<ModuleItem>,
    available_module_items: Vec<ModuleItem>,
    testing_mode: bool,
    available_items_dirty: Rc<Cell<bool>>,
    steps_changed_handlers: Vec<EventHandler>,
    testing_mode_changed_handlers: Vec<EventHandler>,
    wizard_finished_handlers: Vec<EventHandler>,
}

/// Stores wizard modules and the available-step model.
///
/// The package manager and QML engine used by the C++ implementation are not
/// part of this Rust/Slint crate. The host supplies discovered packages and
/// their already-created `InitialStartModule` objects with
/// [`Wizard::add_module_package`]. The wizard retains the source's ordering,
/// availability filtering, and change notifications.
pub struct Wizard {
    engine_available: bool,
    state: RefCell<WizardState>,
}

impl Wizard {
    /// Creates a wizard. `engine_available` corresponds to the source's
    /// optional `QQmlEngine` pointer; `load` is a no-op when it is false.
    pub fn new(engine_available: bool) -> Self {
        Self {
            engine_available,
            state: RefCell::new(WizardState {
                module_packages: Vec::new(),
                module_items: Vec::new(),
                available_module_items: Vec::new(),
                testing_mode: false,
                available_items_dirty: Rc::new(Cell::new(false)),
                steps_changed_handlers: Vec::new(),
                testing_mode_changed_handlers: Vec::new(),
                wizard_finished_handlers: Vec::new(),
            }),
        }
    }

    /// Adds a discovered package before calling [`Wizard::load`].
    pub fn add_module_package(&mut self, package: ModulePackage) {
        self.state.get_mut().module_packages.push(package);
    }

    /// Sorts the supplied package collection and builds the step lists.
    ///
    /// An unknown plugin id sorts before known ids, matching `QList::indexOf`
    /// returning `-1` in the original comparator.
    pub fn load(&mut self) {
        if !self.engine_available {
            return;
        }

        let state = self.state.get_mut();
        state.module_packages.sort_by_key(|package| {
            WIZARD_MODULE_ORDER
                .iter()
                .position(|plugin_id| *plugin_id == package.plugin_id)
                .map_or(-1_i32, |index| index as i32)
        });

        let dirty = Rc::clone(&state.available_items_dirty);
        for package in &state.module_packages {
            let Some(module) = &package.module else {
                continue;
            };
            let dirty = Rc::clone(&dirty);
            module.borrow_mut().on_available_changed(move || {
                // Defer recomputation until the next public model access: the
                // callback fires while InitialStartModule is mutably borrowed.
                dirty.set(true);
            });
            state.module_items.push(Rc::clone(module));
        }

        state.available_items_dirty.set(true);
        self.determine_available_module_items();
    }

    pub fn set_testing_mode(&mut self, testing_mode: bool) {
        let mut state = self.state.borrow_mut();
        if state.testing_mode == testing_mode {
            return;
        }
        state.testing_mode = testing_mode;
        for handler in &mut state.testing_mode_changed_handlers {
            handler();
        }
    }

    pub fn testing_mode(&self) -> bool {
        self.state.borrow().testing_mode
    }

    pub fn steps(&self) -> Vec<ModuleItem> {
        self.refresh_available_items();
        self.state.borrow().available_module_items.clone()
    }

    pub fn all_steps(&self) -> Vec<ModuleItem> {
        self.state.borrow().module_items.clone()
    }

    pub fn steps_count(&self) -> usize {
        self.steps().len()
    }

    /// Rebuilds the available-step model from the modules' current availability.
    pub fn determine_available_module_items(&self) {
        self.refresh_available_items();
    }

    /// Signals completion to the host.
    ///
    /// The source implementation also writes `Settings::setWizardFinished()` and
    /// quits the Qt application. Those application-level APIs are not available
    /// in this library module; the registered callback lets its host perform
    /// those two operations.
    pub fn wizard_finished(&mut self) {
        let mut state = self.state.borrow_mut();
        for handler in &mut state.wizard_finished_handlers {
            handler();
        }
    }

    pub fn on_steps_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.state
            .get_mut()
            .steps_changed_handlers
            .push(Box::new(handler));
    }

    pub fn on_testing_mode_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.state
            .get_mut()
            .testing_mode_changed_handlers
            .push(Box::new(handler));
    }

    pub fn on_wizard_finished<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.state
            .get_mut()
            .wizard_finished_handlers
            .push(Box::new(handler));
    }

    pub fn module_packages(&self) -> Vec<ModulePackage> {
        self.state.borrow().module_packages.clone()
    }

    fn refresh_available_items(&self) {
        let modules = {
            let state = self.state.borrow();
            if !state.available_items_dirty.replace(false) {
                return;
            }
            state.module_items.clone()
        };

        let available = modules
            .into_iter()
            .filter(|module| module.borrow().available())
            .collect();

        let mut state = self.state.borrow_mut();
        state.available_module_items = available;
        for handler in &mut state.steps_changed_handlers {
            handler();
        }
    }
}
