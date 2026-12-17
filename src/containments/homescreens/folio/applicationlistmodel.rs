// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2014 Antonis Tsiapaliokas &lt;antonis.tsiapaliokas@kde.org&gt;
// SPDX-FileCopyrightText: 2022-2024 Devin Lin &lt;devin@kde.org&gt;
// SPDX-License-Identifier: GPL-2.0-or-later

//! Application-list models used by the Folio home screen.
//!
//! `KService`/`KSycoca` are KDE runtime services and are not available in this
//! Rust crate. `ApplicationCatalogBackend` is the integration boundary for
//! that service lookup; the menu traversal, blacklist handling, model updates,
//! category ordering, and search behavior below follow the original model.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Map, Value};

pub const DISPLAY_ROLE: i32 = 0;
pub const DELEGATE_ROLE: i32 = 257;
pub const NAME_ROLE: i32 = 258;
pub const CATEGORY_ROLE: i32 = 259;
pub const RELOAD_INTERVAL: Duration = Duration::from_millis(100);
pub const ALL_CATEGORY: &str = "All";

/// The service information consumed by Folio from a KDE application entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesktopService {
    pub storage_id: String,
    pub desktop_entry_name: String,
    pub name: String,
    pub show_on_current_platform: bool,
}

impl DesktopService {
    pub fn new(
        storage_id: impl Into<String>,
        desktop_entry_name: impl Into<String>,
        name: impl Into<String>,
        show_on_current_platform: bool,
    ) -> Self {
        Self {
            storage_id: storage_id.into(),
            desktop_entry_name: desktop_entry_name.into(),
            name: name.into(),
            show_on_current_platform,
        }
    }
}

/// One item from the KDE service menu tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuEntry {
    Service(DesktopService),
    Group(MenuGroup),
}

/// A menu group whose caption supplies the application category.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MenuGroup {
    pub caption: String,
    pub entries: Vec<MenuEntry>,
}

impl MenuGroup {
    pub fn new(caption: impl Into<String>, entries: Vec<MenuEntry>) -> Self {
        Self {
            caption: caption.into(),
            entries,
        }
    }
}

/// KDE menu/service lookup supplied by the host integration.
///
/// `root_menu` returns the same recursively traversable service tree used by
/// `KServiceGroup::root()->entries(true, true)`.
pub trait ApplicationCatalogBackend: Send + 'static {
    fn wayland_connected(&self) -> bool;
    fn application_blacklist(&self) -> Vec<String>;
    fn root_menu(&self) -> Option<MenuGroup>;
}

/// An application entry stored by a Folio delegate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolioApplication {
    storage_id: String,
    name: String,
    categories: Vec<String>,
}

impl FolioApplication {
    pub fn new(
        storage_id: impl Into<String>,
        name: impl Into<String>,
        categories: Vec<String>,
    ) -> Self {
        Self {
            storage_id: storage_id.into(),
            name: name.into(),
            categories,
        }
    }

    pub fn storage_id(&self) -> &str {
        &self.storage_id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn categories(&self) -> &[String] {
        &self.categories
    }

    pub fn set_categories(&mut self, categories: Vec<String>) {
        self.categories = categories;
    }

    /// Port of `FolioApplication::fromJson`.
    ///
    /// The C++ version looks the storage id up in the KDE service database. That
    /// database is supplied through [`ApplicationCatalogBackend`] elsewhere; a
    /// deserialized delegate only carries the id, so without the lookup we keep
    /// it as both storage id and display name rather than dropping the entry.
    pub fn from_json(obj: &Map<String, Value>) -> Option<Arc<Mutex<Self>>> {
        let storage_id = obj.get("storageId").and_then(Value::as_str)?;
        let application = Self::new(storage_id, storage_id, Vec::new());
        Some(Arc::new(Mutex::new(application)))
    }

    /// Port of `FolioApplication::toJson`.
    pub fn to_json(&self) -> Map<String, Value> {
        let mut obj = Map::new();
        obj.insert("type".to_owned(), Value::String("application".to_owned()));
        obj.insert(
            "storageId".to_owned(),
            Value::String(self.storage_id.clone()),
        );
        obj
    }
}

/// A delegate object wrapping a Folio application.
#[derive(Clone, Debug)]
pub struct FolioDelegate {
    application: Arc<Mutex<FolioApplication>>,
}

impl FolioDelegate {
    pub fn new(application: FolioApplication) -> Self {
        Self {
            application: Arc::new(Mutex::new(application)),
        }
    }

    pub fn application(&self) -> Arc<Mutex<FolioApplication>> {
        Arc::clone(&self.application)
    }
}

/// Model index equivalent to the valid/row/column portion used by Qt models.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModelIndex {
    row: i32,
    column: i32,
    valid: bool,
}

impl ModelIndex {
    pub const fn invalid() -> Self {
        Self {
            row: -1,
            column: -1,
            valid: false,
        }
    }

    pub const fn new(row: i32, column: i32) -> Self {
        Self {
            row,
            column,
            valid: row >= 0 && column >= 0,
        }
    }

    pub const fn is_valid(self) -> bool {
        self.valid
    }

    pub const fn row(self) -> i32 {
        self.row
    }

    pub const fn column(self) -> i32 {
        self.column
    }
}

/// Values returned from the model's role-based data interface.
#[derive(Clone, Debug)]
pub enum ModelValue {
    Invalid,
    Delegate(FolioDelegate),
    String(String),
    StringList(Vec<String>),
}

/// Observable model changes corresponding to Qt model notifications/signals.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelEvent {
    RowsAboutToBeInserted { first: usize, last: usize },
    RowsInserted { first: usize, last: usize },
    RowsAboutToBeRemoved { first: usize, last: usize },
    RowsRemoved { first: usize, last: usize },
    DataChanged { row: usize, roles: Vec<i32> },
    ApplicationRemoved(String),
    CategoriesChanged,
    SearchCountChanged,
    CategoryFilterChanged,
    SearchStringChanged,
}

/// The base application list, used directly by the app drawer.
pub struct ApplicationListModel {
    backend: Box<dyn ApplicationCatalogBackend>,
    delegates: Vec<FolioDelegate>,
    categories: Vec<String>,
    events: Vec<ModelEvent>,
    reload_deadline: Option<Instant>,
}

impl ApplicationListModel {
    /// Creates the model and loads the menu when a Wayland connection exists.
    pub fn new<B: ApplicationCatalogBackend>(backend: B) -> Self {
        let mut model = Self {
            backend: Box::new(backend),
            delegates: Vec::new(),
            categories: Vec::new(),
            events: Vec::new(),
            reload_deadline: None,
        };

        if model.backend.wayland_connected() {
            model.load();
        }
        model
    }

    pub fn row_count(&self, parent: ModelIndex) -> i32 {
        if parent.is_valid() {
            return 0;
        }
        i32::try_from(self.delegates.len()).unwrap_or(i32::MAX)
    }

    pub fn data(&self, index: ModelIndex, role: i32) -> ModelValue {
        if !index.is_valid() || index.row() < 0 {
            return ModelValue::Invalid;
        }

        let Some(delegate) = self.delegates.get(index.row() as usize) else {
            return ModelValue::Invalid;
        };
        let application = delegate.application();
        let Ok(application) = application.lock() else {
            return ModelValue::Invalid;
        };

        match role {
            DISPLAY_ROLE | DELEGATE_ROLE => ModelValue::Delegate(delegate.clone()),
            NAME_ROLE => ModelValue::String(application.name().to_owned()),
            CATEGORY_ROLE => ModelValue::StringList(application.categories().to_vec()),
            _ => ModelValue::Invalid,
        }
    }

    pub fn role_names(&self) -> HashMap<i32, String> {
        HashMap::from([
            (DELEGATE_ROLE, "delegate".to_owned()),
            (NAME_ROLE, "name".to_owned()),
            (CATEGORY_ROLE, "category".to_owned()),
        ])
    }

    pub fn categories(&self) -> Vec<String> {
        self.categories.clone()
    }

    pub fn delegates(&self) -> &[FolioDelegate] {
        &self.delegates
    }

    pub fn take_events(&mut self) -> Vec<ModelEvent> {
        std::mem::take(&mut self.events)
    }

    /// Reloads service entries and reconciles them with the existing delegate
    /// list, preserving existing rows where their storage IDs still exist.
    pub fn load(&mut self) {
        eprintln!("Reloading folio app list...");

        let blacklist = self.backend.application_blacklist();
        let mut new_applications = BTreeMap::new();
        let mut ordered_categories = Vec::new();

        if let Some(root) = self.backend.root_menu() {
            Self::fetch_apps_from_menu(
                &root,
                "",
                &blacklist,
                &mut new_applications,
                &mut ordered_categories,
            );
        }

        let mut existing_by_storage_id = BTreeMap::new();
        for (index, delegate) in self.delegates.iter().enumerate() {
            if let Ok(application) = delegate.application().lock() {
                existing_by_storage_id.insert(application.storage_id().to_owned(), index);
            }
        }

        let mut to_insert = Vec::new();
        let mut categories_updated = false;

        for (storage_id, (service, categories)) in &new_applications {
            if let Some(delegate_index) = existing_by_storage_id.remove(storage_id) {
                let delegate = &self.delegates[delegate_index];
                if let Ok(mut application) = delegate.application().lock() {
                    if application.categories() != categories {
                        application.set_categories(categories.clone());
                        categories_updated = true;
                        self.events.push(ModelEvent::DataChanged {
                            row: delegate_index,
                            roles: vec![CATEGORY_ROLE],
                        });
                    }
                }
            } else {
                to_insert.push((service.clone(), categories.clone()));
            }
        }

        let mut to_remove: Vec<usize> = existing_by_storage_id.into_values().collect();
        to_remove.sort_unstable();

        for index in to_remove.iter().rev().copied() {
            let storage_id = self.delegates[index]
                .application()
                .lock()
                .map(|application| application.storage_id().to_owned())
                .unwrap_or_default();

            self.events.push(ModelEvent::RowsAboutToBeRemoved {
                first: index,
                last: index,
            });
            self.delegates.remove(index);
            self.events.push(ModelEvent::RowsRemoved {
                first: index,
                last: index,
            });
            self.events.push(ModelEvent::ApplicationRemoved(storage_id));
        }

        let inserted_any = !to_insert.is_empty();
        if inserted_any {
            let first = self.delegates.len();
            let last = first + to_insert.len() - 1;
            self.events
                .push(ModelEvent::RowsAboutToBeInserted { first, last });

            for (service, categories) in to_insert {
                self.delegates
                    .push(FolioDelegate::new(FolioApplication::new(
                        service.storage_id,
                        service.name,
                        categories,
                    )));
            }

            self.events.push(ModelEvent::RowsInserted { first, last });
        }

        if !to_remove.is_empty()
            || !new_applications.is_empty() && inserted_any
            || categories_updated
        {
            let mut new_categories = vec![ALL_CATEGORY.to_owned()];
            for category in ordered_categories {
                if !category.is_empty() && !new_categories.contains(&category) {
                    new_categories.push(category);
                }
            }

            if self.categories != new_categories {
                self.categories = new_categories;
                self.events.push(ModelEvent::CategoriesChanged);
            }
        }
    }

    /// Schedules the source's 100 ms single-shot reload after a Sycoca change.
    pub fn sycoca_db_changed(&mut self) {
        self.reload_deadline = Some(Instant::now() + RELOAD_INTERVAL);
    }

    /// Completes a pending Sycoca reload once the original debounce interval
    /// has elapsed.
    pub fn process_pending_events(&mut self) {
        if self
            .reload_deadline
            .is_some_and(|deadline| Instant::now() >= deadline)
        {
            self.reload_deadline = None;
            self.load();
        }
    }

    fn fetch_apps_from_menu(
        group: &MenuGroup,
        category_name: &str,
        blacklist: &[String],
        applications: &mut BTreeMap<String, (DesktopService, Vec<String>)>,
        ordered_categories: &mut Vec<String>,
    ) {
        for entry in &group.entries {
            match entry {
                MenuEntry::Service(service) => {
                    if !service.show_on_current_platform
                        || blacklist.contains(&service.desktop_entry_name)
                    {
                        continue;
                    }

                    if !category_name.is_empty()
                        && !ordered_categories
                            .iter()
                            .any(|category| category == category_name)
                    {
                        ordered_categories.push(category_name.to_owned());
                    }

                    match applications.get_mut(&service.storage_id) {
                        Some((_, categories)) => {
                            if !categories.iter().any(|category| category == category_name) {
                                categories.push(category_name.to_owned());
                            }
                        }
                        None => {
                            applications.insert(
                                service.storage_id.clone(),
                                (service.clone(), vec![category_name.to_owned()]),
                            );
                        }
                    }
                }
                MenuEntry::Group(subgroup) => {
                    let current_category = if category_name.is_empty() {
                        subgroup.caption.as_str()
                    } else {
                        category_name
                    };
                    Self::fetch_apps_from_menu(
                        subgroup,
                        current_category,
                        blacklist,
                        applications,
                        ordered_categories,
                    );
                }
            }
        }
    }
}

/// Case-insensitive searchable/sortable view over `ApplicationListModel`.
pub struct ApplicationListSearchModel {
    category_filter: String,
    search_string: String,
    events: Vec<ModelEvent>,
}

impl Default for ApplicationListSearchModel {
    fn default() -> Self {
        Self::new()
    }
}

impl ApplicationListSearchModel {
    pub fn new() -> Self {
        Self {
            category_filter: String::new(),
            search_string: String::new(),
            events: Vec::new(),
        }
    }

    pub fn category_filter(&self) -> &str {
        &self.category_filter
    }

    pub fn set_category_filter(&mut self, category: impl Into<String>) {
        let category = category.into();
        if self.category_filter != category {
            self.category_filter = category;
            self.events.push(ModelEvent::CategoryFilterChanged);
            self.events.push(ModelEvent::SearchCountChanged);
        }
    }

    pub fn search_string(&self) -> &str {
        &self.search_string
    }

    pub fn set_search_string(&mut self, search: impl Into<String>) {
        let search = search.into();
        if self.search_string != search {
            self.search_string = search;
            self.events.push(ModelEvent::SearchStringChanged);
            self.events.push(ModelEvent::SearchCountChanged);
        }
    }

    pub fn take_events(&mut self) -> Vec<ModelEvent> {
        std::mem::take(&mut self.events)
    }

    pub fn filtered_rows(&self, source: &ApplicationListModel) -> Vec<usize> {
        let search = self.search_string.to_lowercase();
        let mut rows: Vec<(usize, String)> = source
            .delegates
            .iter()
            .enumerate()
            .filter_map(|(index, delegate)| {
                let application = delegate.application();
                let application = application.lock().ok()?;

                let matches_category = self.category_filter.is_empty()
                    || self.category_filter == ALL_CATEGORY
                    || application
                        .categories()
                        .iter()
                        .any(|category| category == &self.category_filter);
                let matches_search =
                    search.is_empty() || application.name().to_lowercase().contains(&search);

                (matches_category && matches_search).then(|| (index, application.name().to_owned()))
            })
            .collect();

        // The source sets case-insensitive, locale-aware sorting on the Name
        // role. Rust's standard library has no locale collation API, so this
        // preserves case-insensitive ordering without adding an unrelated
        // localization dependency.
        rows.sort_by(|left, right| {
            left.1
                .to_lowercase()
                .cmp(&right.1.to_lowercase())
                .then_with(|| left.1.cmp(&right.1))
        });
        rows.into_iter().map(|(index, _)| index).collect()
    }

    pub fn count(&self, source: &ApplicationListModel) -> usize {
        self.filtered_rows(source).len()
    }

    pub fn get(&self, source: &ApplicationListModel, row: i32, role_name: &str) -> ModelValue {
        if row < 0 {
            return ModelValue::Invalid;
        }

        let Some(role) = source
            .role_names()
            .into_iter()
            .find_map(|(role, name)| (name == role_name).then_some(role))
        else {
            return ModelValue::Invalid;
        };

        let Some(source_row) = self.filtered_rows(source).get(row as usize).copied() else {
            return ModelValue::Invalid;
        };

        source.data(ModelIndex::new(source_row as i32, 0), role)
    }
}
