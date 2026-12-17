// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2022 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use crate::containments_homescreens_halcyon_application::{Application, ApplicationService};
use serde_json::{Map, Value};
use std::cell::RefCell;
use std::rc::Rc;

/// Resolves application storage IDs to the service metadata provided by KService.
pub trait ApplicationFolderResolver {
    fn service_by_storage_id(&self, storage_id: &str) -> Option<ApplicationService>;
}

/// Object that represents an application folder on the main page.
pub struct ApplicationFolder {
    name: String,
    applications: Rc<RefCell<ApplicationFolderModel>>,
    name_changed_handlers: Vec<Box<dyn FnMut()>>,
    save_requested_handlers: Vec<Box<dyn FnMut()>>,
    move_app_out_handlers: Vec<Box<dyn FnMut(String)>>,
    applications_changed_handlers: Vec<Box<dyn FnMut()>>,
    applications_reset_handlers: Vec<Box<dyn FnMut()>>,
}

/// List model holding the applications in a folder.
pub struct ApplicationFolderModel {
    applications: Vec<Rc<RefCell<Application>>>,
}

impl ApplicationFolder {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            applications: Rc::new(RefCell::new(ApplicationFolderModel::new())),
            name_changed_handlers: Vec::new(),
            save_requested_handlers: Vec::new(),
            move_app_out_handlers: Vec::new(),
            applications_changed_handlers: Vec::new(),
            applications_reset_handlers: Vec::new(),
        }
    }

    pub fn from_json<R: ApplicationFolderResolver>(object: &Value, resolver: &R) -> Self {
        let name = object
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let mut applications = Vec::new();
        if let Some(entries) = object.get("apps").and_then(Value::as_array) {
            for entry in entries {
                if let Some(storage_id) = entry.as_str() {
                    if let Some(service) = resolver.service_by_storage_id(storage_id) {
                        applications.push(Rc::new(RefCell::new(Application::new(service, None))));
                    }
                }
            }
        }

        let mut folder = Self::new(name);
        folder.set_applications(applications);
        folder
    }

    pub fn to_json(&self) -> Value {
        let mut object = Map::new();
        object.insert("type".to_owned(), Value::String("folder".to_owned()));
        object.insert("name".to_owned(), Value::String(self.name.clone()));
        let apps = self
            .applications
            .borrow()
            .applications
            .iter()
            .map(|application| Value::String(application.borrow().storage_id().to_owned()))
            .collect();
        object.insert("apps".to_owned(), Value::Array(apps));
        Value::Object(object)
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn set_name(&mut self, name: impl Into<String>) {
        self.name = name.into();
        for handler in &mut self.name_changed_handlers {
            handler();
        }
        for handler in &mut self.save_requested_handlers {
            handler();
        }
    }

    /// Returns the first four applications for the folder's preview icons.
    pub fn app_previews(&self) -> Vec<Rc<RefCell<Application>>> {
        self.applications
            .borrow()
            .applications
            .iter()
            .take(4)
            .cloned()
            .collect()
    }

    pub fn applications(&self) -> Rc<RefCell<ApplicationFolderModel>> {
        Rc::clone(&self.applications)
    }

    pub fn set_applications(&mut self, applications: Vec<Rc<RefCell<Application>>>) {
        self.applications = Rc::new(RefCell::new(ApplicationFolderModel { applications }));
        for handler in &mut self.applications_changed_handlers {
            handler();
        }
        for handler in &mut self.applications_reset_handlers {
            handler();
        }
        for handler in &mut self.save_requested_handlers {
            handler();
        }
    }

    pub fn move_entry(&mut self, from_row: i32, to_row: i32) {
        if self.applications.borrow_mut().move_entry(from_row, to_row) {
            self.emit_applications_changed_and_save();
        }
    }

    pub fn add_app<R: ApplicationFolderResolver>(
        &mut self,
        storage_id: &str,
        row: i32,
        resolver: &R,
    ) {
        if row < 0 || row > self.applications.borrow().row_count(false) {
            return;
        }
        if let Some(service) = resolver.service_by_storage_id(storage_id) {
            let application = Rc::new(RefCell::new(Application::new(service, None)));
            if self.applications.borrow_mut().insert_app(application, row) {
                self.emit_applications_changed_and_save();
            }
        }
    }

    pub fn remove_app(&mut self, row: i32) {
        if self.applications.borrow_mut().remove_app(row).is_some() {
            self.emit_applications_changed_and_save();
        }
    }

    /// Moves the selected application's storage ID to the main page, then removes it from this folder.
    pub fn move_app_out(&mut self, row: i32) {
        let storage_id = {
            let model = self.applications.borrow();
            if row < 0 {
                None
            } else {
                model
                    .applications
                    .get(row as usize)
                    .map(|app| app.borrow().storage_id().to_owned())
            }
        };
        if let Some(storage_id) = storage_id {
            for handler in &mut self.move_app_out_handlers {
                handler(storage_id.clone());
            }
            self.remove_app(row);
        }
    }

    pub fn on_name_changed<F: FnMut() + 'static>(&mut self, handler: F) {
        self.name_changed_handlers.push(Box::new(handler));
    }

    pub fn on_save_requested<F: FnMut() + 'static>(&mut self, handler: F) {
        self.save_requested_handlers.push(Box::new(handler));
    }

    pub fn on_move_app_out_requested<F: FnMut(String) + 'static>(&mut self, handler: F) {
        self.move_app_out_handlers.push(Box::new(handler));
    }

    pub fn on_applications_changed<F: FnMut() + 'static>(&mut self, handler: F) {
        self.applications_changed_handlers.push(Box::new(handler));
    }

    pub fn on_applications_reset<F: FnMut() + 'static>(&mut self, handler: F) {
        self.applications_reset_handlers.push(Box::new(handler));
    }

    fn emit_applications_changed_and_save(&mut self) {
        for handler in &mut self.applications_changed_handlers {
            handler();
        }
        for handler in &mut self.save_requested_handlers {
            handler();
        }
    }
}

impl ApplicationFolderModel {
    pub const APPLICATION_ROLE: i32 = 0x0101;

    pub fn new() -> Self {
        Self {
            applications: Vec::new(),
        }
    }

    pub fn row_count(&self, parent_is_valid: bool) -> i32 {
        if parent_is_valid {
            0
        } else {
            self.applications.len() as i32
        }
    }

    pub fn data(
        &self,
        row: i32,
        index_is_valid: bool,
        role: i32,
    ) -> Option<Rc<RefCell<Application>>> {
        if !index_is_valid || role != Self::APPLICATION_ROLE || row < 0 {
            return None;
        }
        self.applications.get(row as usize).cloned()
    }

    pub fn role_names(&self) -> Vec<(i32, &'static str)> {
        vec![(Self::APPLICATION_ROLE, "application")]
    }

    pub fn entries(&self) -> &[Rc<RefCell<Application>>] {
        &self.applications
    }

    pub fn move_entry(&mut self, from_row: i32, to_row: i32) -> bool {
        let len = self.applications.len() as i32;
        if from_row < 0 || to_row < 0 || from_row >= len || to_row >= len || from_row == to_row {
            return false;
        }
        let application = self.applications.remove(from_row as usize);
        self.applications.insert(to_row as usize, application);
        true
    }

    pub fn insert_app(&mut self, application: Rc<RefCell<Application>>, row: i32) -> bool {
        if row < 0 || row > self.applications.len() as i32 {
            return false;
        }
        self.applications.insert(row as usize, application);
        true
    }

    pub fn remove_app(&mut self, row: i32) -> Option<Rc<RefCell<Application>>> {
        if row < 0 || row >= self.applications.len() as i32 {
            return None;
        }
        Some(self.applications.remove(row as usize))
    }
}
