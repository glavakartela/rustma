// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2023 Devin Lin &lt;devin@kde.org&gt;
// SPDX-License-Identifier: GPL-2.0-or-later

use crate::containments_homescreens_folio_pagemodel::{
    FolioPageDelegateLike, HomeScreenLike, PageModel,
};
use serde_json::{Map, Value};
use std::sync::{Arc, Mutex, Weak};

/// The model role exposing each page as a delegate.
pub const PAGE_ROLE: i32 = 257;

/// Row and reset events emitted by the page-list model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelEvent {
    RowsAboutToBeInserted { first: i32, last: i32 },
    RowsInserted { first: i32, last: i32 },
    RowsAboutToBeRemoved { first: i32, last: i32 },
    RowsRemoved { first: i32, last: i32 },
    ModelReset,
    LengthChanged,
}

/// HomeScreen settings access needed by the page list.
///
/// `home_screen` supplies the existing page-delegate parser and is also passed into
/// every `PageModel`, matching the C++ model's parent containment relationship.
pub trait PageListBackend: Send + Sync + 'static {
    fn home_screen(&self) -> Arc<dyn HomeScreenLike>;
    fn pages_json(&self) -> String;
    fn set_pages_json(&self, pages_json: String);
}

#[derive(Default)]
struct PageListInner {
    pages: Vec<PageModel>,
    events: Vec<ModelEvent>,
}

/// Ordered homescreen pages, persisted through the containing Folio homescreen settings.
pub struct PageListModel {
    inner: Arc<Mutex<PageListInner>>,
    backend: Option<Arc<dyn PageListBackend>>,
}

impl Default for PageListModel {
    fn default() -> Self {
        Self::new()
    }
}

impl PageListModel {
    /// Creates an unattached, empty page list.
    ///
    /// Use `with_backend` when settings persistence and delegate restoration are available.
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(PageListInner::default())),
            backend: None,
        }
    }

    /// Creates a page list connected to a homescreen and its settings.
    pub fn with_backend(backend: Arc<dyn PageListBackend>) -> Self {
        Self {
            inner: Arc::new(Mutex::new(PageListInner::default())),
            backend: Some(backend),
        }
    }

    /// Drains queued model notifications.
    pub fn take_events(&self) -> Vec<ModelEvent> {
        let mut inner = self.inner.lock().unwrap_or_else(|error| error.into_inner());
        std::mem::take(&mut inner.events)
    }

    /// Returns the number of pages.
    pub fn row_count(&self) -> i32 {
        self.inner
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .pages
            .len() as i32
    }

    /// Returns the page count exposed by the `length` property.
    pub fn length(&self) -> i32 {
        self.row_count()
    }

    /// Returns a cloned page at `index`, or `None` for an invalid index.
    pub fn get_page(&self, index: i32) -> Option<PageModel> {
        let index = usize::try_from(index).ok()?;
        self.inner
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .pages
            .get(index)
            .cloned()
    }

    /// Removes a page at `index`; invalid indexes are ignored.
    pub fn remove_page(&mut self, index: i32) -> bool {
        let Ok(index) = usize::try_from(index) else {
            return false;
        };

        {
            let mut inner = self.inner.lock().unwrap_or_else(|error| error.into_inner());
            if index >= inner.pages.len() {
                return false;
            }

            inner.events.push(ModelEvent::RowsAboutToBeRemoved {
                first: index as i32,
                last: index as i32,
            });
            inner.pages.remove(index);
            inner.events.push(ModelEvent::RowsRemoved {
                first: index as i32,
                last: index as i32,
            });
            inner.events.push(ModelEvent::LengthChanged);
        }

        self.save();
        true
    }

    /// Appends an empty page and persists the changed page list.
    pub fn add_page_at_end(&mut self) {
        let page = self.new_page(Vec::new());
        {
            let mut inner = self.inner.lock().unwrap_or_else(|error| error.into_inner());
            let row = inner.pages.len() as i32;
            inner.events.push(ModelEvent::RowsAboutToBeInserted {
                first: row,
                last: row,
            });
            inner.pages.push(page.clone());
            inner.events.push(ModelEvent::RowsInserted {
                first: row,
                last: row,
            });
            inner.events.push(ModelEvent::LengthChanged);
        }
        self.connect_page_save(&page);
        self.save();
    }

    /// Returns whether the last page is empty. An empty page list is considered empty.
    pub fn is_last_page_empty(&self) -> bool {
        self.inner
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .pages
            .last()
            .map_or(true, PageModel::is_page_empty)
    }

    /// Removes empty pages at the end while retaining at least one page.
    pub fn delete_empty_pages_at_end(&mut self) {
        while self.row_count() > 1 && self.is_last_page_empty() {
            self.remove_page(self.row_count() - 1);
        }
    }

    /// Exports the ordered pages as the source's JSON array-of-arrays representation.
    pub fn export_to_json(&self) -> Value {
        let inner = self.inner.lock().unwrap_or_else(|error| error.into_inner());
        Value::Array(inner.pages.iter().map(PageModel::to_json).collect())
    }

    /// Saves the current page array to homescreen settings.
    pub fn save(&self) {
        let Some(backend) = self.backend.as_ref() else {
            return;
        };
        let json = self.export_to_json().to_string();
        backend.set_pages_json(json);
    }

    /// Loads the page array from homescreen settings.
    pub fn load(&mut self) {
        let Some(backend) = self.backend.as_ref() else {
            return;
        };
        let pages_json = backend.pages_json();
        let pages = serde_json::from_str::<Value>(&pages_json).unwrap_or(Value::Null);
        self.load_from_json(pages);
    }

    /// Replaces the page list from its JSON array and ensures that it is never left empty.
    pub fn load_from_json(&mut self, value: Value) {
        let mut pages = Vec::new();
        if let Some(page_values) = value.as_array() {
            for page_value in page_values {
                let mut delegates: Vec<Arc<dyn FolioPageDelegateLike>> = Vec::new();
                if let (Some(backend), Some(delegate_values)) =
                    (self.backend.as_ref(), page_value.as_array())
                {
                    let home_screen = backend.home_screen();
                    for delegate_value in delegate_values {
                        let object = delegate_value.as_object().cloned().unwrap_or_else(Map::new);
                        if let Some(delegate) = home_screen.page_delegate_from_json(&object) {
                            delegates.push(delegate);
                        }
                    }
                }
                pages.push(self.new_page(delegates));
            }
        }

        {
            let mut inner = self.inner.lock().unwrap_or_else(|error| error.into_inner());
            inner.events.push(ModelEvent::ModelReset);
            inner.pages.clear();
            inner.pages.extend(pages.iter().cloned());
            inner.events.push(ModelEvent::LengthChanged);
        }

        for page in &pages {
            self.connect_page_save(page);
        }

        if self.row_count() == 0 {
            self.add_page_at_end();
        }
    }

    fn new_page(&self, delegates: Vec<Arc<dyn FolioPageDelegateLike>>) -> PageModel {
        let home_screen = self.backend.as_ref().map(|backend| backend.home_screen());
        PageModel::new(delegates, home_screen)
    }

    fn connect_page_save(&self, page: &PageModel) {
        let Some(backend) = self.backend.as_ref().map(Arc::clone) else {
            return;
        };
        let weak_inner: Weak<Mutex<PageListInner>> = Arc::downgrade(&self.inner);
        let mut page = page.clone();
        page.on_save_requested(move || {
            let Some(inner) = weak_inner.upgrade() else {
                return;
            };
            let json = {
                let inner = inner.lock().unwrap_or_else(|error| error.into_inner());
                Value::Array(inner.pages.iter().map(PageModel::to_json).collect()).to_string()
            };
            backend.set_pages_json(json);
        });
    }
}
