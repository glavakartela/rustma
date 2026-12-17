// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2022 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Applications and folders pinned on the Halcyon home screen.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use serde_json::{Map, Value};

use crate::containments_homescreens_halcyon_application::{Application, ApplicationService};
use crate::containments_homescreens_halcyon_applicationfolder::{
    ApplicationFolder, ApplicationFolderResolver,
};
use crate::containments_homescreens_halcyon_applicationlistmodel::{
    ApplicationTraderBackend, ServiceEntry, SystemApplicationTraderBackend,
};
use crate::containments_homescreens_halcyon_halcyonsettings::HalcyonSettings;

/// Qt's `Qt::UserRole` value.
pub const USER_ROLE: i32 = 0x0100;
pub const IS_FOLDER_ROLE: i32 = USER_ROLE + 1;
pub const APPLICATION_ROLE: i32 = USER_ROLE + 2;
pub const FOLDER_ROLE: i32 = USER_ROLE + 3;

/// Changes corresponding to the source model's list-model notifications.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PinnedModelEvent {
    ModelReset,
    RowsInserted { first: usize, last: usize },
    RowsRemoved { first: usize, last: usize },
    RowsMoved { from: usize, to: usize },
    DataChanged { row: usize, roles: Vec<i32> },
}

/// Value returned by the model's role-based data accessor.
pub enum PinnedModelValue<'a> {
    Invalid,
    IsFolder(bool),
    Application(Option<&'a Application>),
    Folder(Option<&'a ApplicationFolder>),
}

/// Default service lookup using the application's installed desktop-entry catalog.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemPinnedModelResolver;

impl ApplicationFolderResolver for SystemPinnedModelResolver {
    fn service_by_storage_id(&self, storage_id: &str) -> Option<ApplicationService> {
        SystemApplicationTraderBackend
            .query_services()
            .into_iter()
            .find(|service| service.storage_id == storage_id)
            .map(application_service)
    }
}

fn application_service(service: ServiceEntry) -> ApplicationService {
    ApplicationService {
        name: service.name,
        icon: service.icon,
        storage_id: service.storage_id,
        plasma_mobile_name: String::new(),
    }
}

struct ResolverRef<'a>(&'a dyn ApplicationFolderResolver);

impl ApplicationFolderResolver for ResolverRef<'_> {
    fn service_by_storage_id(&self, storage_id: &str) -> Option<ApplicationService> {
        self.0.service_by_storage_id(storage_id)
    }
}

/// Ordered applications and folders on the main page.
pub struct PinnedModel {
    applications: Vec<Option<Application>>,
    folders: Vec<Option<ApplicationFolder>>,
    settings: Option<HalcyonSettings>,
    resolver: Box<dyn ApplicationFolderResolver>,
    save_requested: Rc<Cell<bool>>,
    events: Vec<PinnedModelEvent>,
}

impl Default for PinnedModel {
    fn default() -> Self {
        Self::new(None)
    }
}

impl PinnedModel {
    /// Creates the model with default XDG service lookup and optional settings.
    pub fn new(settings: Option<HalcyonSettings>) -> Self {
        Self::with_resolver(settings, SystemPinnedModelResolver)
    }

    /// Creates the model with a caller-provided service lookup.
    pub fn with_resolver<R: ApplicationFolderResolver + 'static>(
        settings: Option<HalcyonSettings>,
        resolver: R,
    ) -> Self {
        Self {
            applications: Vec::new(),
            folders: Vec::new(),
            settings,
            resolver: Box::new(resolver),
            save_requested: Rc::new(Cell::new(false)),
            events: Vec::new(),
        }
    }

    /// Number of root rows. The source model ignores its parent index.
    pub fn row_count(&self) -> usize {
        self.applications.len()
    }

    /// Role identifiers and their QML-facing names.
    pub fn role_names() -> HashMap<i32, &'static str> {
        HashMap::from([
            (IS_FOLDER_ROLE, "isFolder"),
            (APPLICATION_ROLE, "application"),
            (FOLDER_ROLE, "folder"),
        ])
    }

    /// Returns the data for a row and role, or `Invalid` for an invalid index/role.
    pub fn data(&self, row: i32, index_is_valid: bool, role: i32) -> PinnedModelValue<'_> {
        if !index_is_valid || row < 0 || row as usize >= self.row_count() {
            return PinnedModelValue::Invalid;
        }
        let row = row as usize;
        match role {
            IS_FOLDER_ROLE => PinnedModelValue::IsFolder(self.folders[row].is_some()),
            APPLICATION_ROLE => PinnedModelValue::Application(self.applications[row].as_ref()),
            FOLDER_ROLE => PinnedModelValue::Folder(self.folders[row].as_ref()),
            _ => PinnedModelValue::Invalid,
        }
    }

    pub fn is_folder(&self, row: usize) -> Option<bool> {
        self.folders.get(row).map(Option::is_some)
    }

    pub fn application(&self, row: usize) -> Option<&Application> {
        self.applications.get(row).and_then(Option::as_ref)
    }

    pub fn folder(&self, row: usize) -> Option<&ApplicationFolder> {
        self.folders.get(row).and_then(Option::as_ref)
    }

    /// Retrieves and clears model notification events.
    pub fn take_events(&mut self) -> Vec<PinnedModelEvent> {
        std::mem::take(&mut self.events)
    }

    /// Inserts an application at `row`, if it resolves to an installed service.
    pub fn add_app(&mut self, storage_id: &str, row: i32) {
        if row < 0 || row as usize > self.applications.len() {
            return;
        }
        let Some(service) = self.resolver.service_by_storage_id(storage_id) else {
            return;
        };
        let row = row as usize;
        self.applications
            .insert(row, Some(Application::new(service, None)));
        self.folders.insert(row, None);
        self.events.push(PinnedModelEvent::RowsInserted {
            first: row,
            last: row,
        });
        self.save();
    }

    /// Inserts an empty application folder at `row`.
    pub fn add_folder(&mut self, name: impl Into<String>, row: i32) {
        if row < 0 || row as usize > self.applications.len() {
            return;
        }
        let row = row as usize;
        let mut folder = ApplicationFolder::new(name);
        self.connect_folder_save(&mut folder);
        self.applications.insert(row, None);
        self.folders.insert(row, Some(folder));
        self.events.push(PinnedModelEvent::RowsInserted {
            first: row,
            last: row,
        });
        self.save();
    }

    /// Removes a row and persists the resulting ordering.
    pub fn remove_entry(&mut self, row: i32) {
        if row < 0 || row as usize >= self.applications.len() {
            return;
        }
        let row = row as usize;
        self.applications.remove(row);
        self.folders.remove(row);
        self.events.push(PinnedModelEvent::RowsRemoved {
            first: row,
            last: row,
        });
        self.save();
    }

    /// Moves a row to another row, retaining the source model's bounds semantics.
    pub fn move_entry(&mut self, from_row: i32, to_row: i32) {
        let count = self.applications.len() as i32;
        if from_row < 0 || to_row < 0 || from_row >= count || to_row >= count || from_row == to_row
        {
            return;
        }
        let from = from_row as usize;
        let to = to_row as usize;
        let application = self.applications.remove(from);
        let folder = self.folders.remove(from);
        self.applications.insert(to, application);
        self.folders.insert(to, folder);
        self.events.push(PinnedModelEvent::RowsMoved { from, to });
        self.save();
    }

    /// Replaces the source application with a folder containing it and the dragged application.
    pub fn create_folder_from_apps(&mut self, source_app_row: i32, dragged_app_row: i32) {
        let count = self.applications.len() as i32;
        if source_app_row < 0
            || dragged_app_row < 0
            || source_app_row >= count
            || dragged_app_row >= count
            || source_app_row == dragged_app_row
        {
            return;
        }
        let source = source_app_row as usize;
        let dragged = dragged_app_row as usize;
        let (Some(source_app), Some(dragged_app)) = (
            self.applications[source].as_ref(),
            self.applications[dragged].as_ref(),
        ) else {
            return;
        };
        let source_id = source_app.storage_id().to_owned();
        let dragged_id = dragged_app.storage_id().to_owned();

        let mut folder = ApplicationFolder::new("Folder");
        self.connect_folder_save(&mut folder);
        let resolver = ResolverRef(self.resolver.as_ref());
        folder.add_app(&source_id, 0, &resolver);
        folder.add_app(&dragged_id, 0, &resolver);
        self.applications[source] = None;
        self.folders[source] = Some(folder);
        self.events.push(PinnedModelEvent::DataChanged {
            row: source,
            roles: vec![IS_FOLDER_ROLE, APPLICATION_ROLE, FOLDER_ROLE],
        });
        self.save();
        self.remove_entry(dragged_app_row);
    }

    /// Adds a root application to a folder, then removes its root row.
    pub fn add_app_to_folder(&mut self, app_row: i32, folder_row: i32) {
        let count = self.applications.len() as i32;
        if app_row < 0 || folder_row < 0 || app_row >= count || folder_row >= count {
            return;
        }
        let app_index = app_row as usize;
        let folder_index = folder_row as usize;
        let Some(app) = self.applications[app_index].as_ref() else {
            return;
        };
        if self.folders[folder_index].is_none() {
            return;
        }
        let storage_id = app.storage_id().to_owned();
        let resolver = ResolverRef(self.resolver.as_ref());
        let folder = self.folders[folder_index]
            .as_mut()
            .expect("folder row validated");
        let insertion_row = folder.applications().borrow().row_count(false);
        folder.add_app(&storage_id, insertion_row, &resolver);
        self.remove_entry(app_row);
    }

    /// Loads the pinned JSON array from settings and replaces the current rows.
    pub fn load(&mut self) {
        let pinned = self
            .settings
            .as_ref()
            .map(HalcyonSettings::pinned)
            .unwrap_or_else(|| "{}".to_owned());
        let entries = serde_json::from_str::<Vec<Value>>(&pinned).unwrap_or_default();
        self.applications.clear();
        self.folders.clear();
        for entry in entries {
            match entry.get("type").and_then(Value::as_str) {
                Some("application") => {
                    let Some(storage_id) = entry.get("storageId").and_then(Value::as_str) else {
                        continue;
                    };
                    if let Some(service) = self.resolver.service_by_storage_id(storage_id) {
                        self.applications
                            .push(Some(Application::new(service, None)));
                        self.folders.push(None);
                    }
                }
                Some("folder") => {
                    let resolver = ResolverRef(self.resolver.as_ref());
                    let mut folder = ApplicationFolder::from_json(&entry, &resolver);
                    self.connect_folder_save(&mut folder);
                    self.applications.push(None);
                    self.folders.push(Some(folder));
                }
                _ => {}
            }
        }
        self.events.push(PinnedModelEvent::ModelReset);
    }

    /// Serializes the aligned application/folder lists and stores compact JSON.
    pub fn save(&mut self) {
        let mut entries = Vec::with_capacity(self.applications.len().min(self.folders.len()));
        for (application, folder) in self.applications.iter().zip(&self.folders) {
            if let Some(application) = application {
                entries.push(string_map_to_value(application.to_json()));
            } else if let Some(folder) = folder {
                entries.push(folder.to_json());
            }
        }
        if let Some(settings) = self.settings.as_mut() {
            settings
                .set_pinned(serde_json::to_string(&entries).unwrap_or_else(|_| "[]".to_owned()));
        }
        self.save_requested.set(false);
    }

    /// Processes folder `saveRequested` callbacks and persists any pending change.
    pub fn process_pending_events(&mut self) {
        if self.save_requested.replace(false) {
            self.save();
        }
    }

    /// Moves an application requested by a folder to root row zero.
    pub fn add_app_from_folder(&mut self, storage_id: &str) {
        self.add_app(storage_id, 0);
    }

    fn connect_folder_save(&self, folder: &mut ApplicationFolder) {
        let pending = Rc::clone(&self.save_requested);
        folder.on_save_requested(move || pending.set(true));
    }
}

fn string_map_to_value(object: HashMap<String, String>) -> Value {
    let mut value = Map::new();
    for (key, item) in object {
        value.insert(key, Value::String(item));
    }
    Value::Object(value)
}
