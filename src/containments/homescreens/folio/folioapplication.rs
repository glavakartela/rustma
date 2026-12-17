// DEPS: serde_json = "1"
// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2022 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, RwLock};

use serde_json::{Map, Value};

use crate::components_mobileshellstate_startupfeedbackmodel::PlasmaWindow;
use crate::containments_homescreens_folio_windowlistener::WindowListener;

/// KService fields used by FolioApplication.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ApplicationService {
    pub name: String,
    pub icon: String,
    pub storage_id: String,
    pub plasma_mobile_name: String,
}

impl ApplicationService {
    pub fn new(
        name: impl Into<String>,
        icon: impl Into<String>,
        storage_id: impl Into<String>,
        plasma_mobile_name: impl Into<String>,
    ) -> Self {
        Self {
            name: name.into(),
            icon: icon.into(),
            storage_id: storage_id.into(),
            plasma_mobile_name: plasma_mobile_name.into(),
        }
    }
}

/// Integer scene geometry for a minimized-window delegate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DelegateGeometry {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// Delegate window and surface state used by minimized-geometry operations.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MinimizedDelegate {
    pub window_available: bool,
    pub surface_id: Option<u64>,
    pub scene_geometry: DelegateGeometry,
}

/// Host integration for KDE icon-theme lookup and KWayland surface operations.
///
/// BLOCKED(port): this crate has no Rust KIconLoader/QIcon theme query or
/// KWayland::Client::Surface API. The host must provide those operations here.
pub trait FolioApplicationBackend {
    fn has_theme_icon(&self, icon_name: &str) -> bool;

    fn set_minimized_geometry(
        &mut self,
        window: &PlasmaWindow,
        surface_id: u64,
        geometry: DelegateGeometry,
    );

    fn unset_minimized_geometry(&mut self, window: &PlasmaWindow, surface_id: u64);
}

type Handler = Box<dyn FnMut() + Send + 'static>;

struct FolioApplicationInner {
    name: String,
    icon: String,
    storage_id: String,
    categories: Vec<String>,
    window: Option<PlasmaWindow>,
    service: Option<ApplicationService>,
    name_changed: Vec<Handler>,
    icon_changed: Vec<Handler>,
    storage_id_changed: Vec<Handler>,
    window_changed: Vec<Handler>,
    categories_changed: Vec<Handler>,
}

impl FolioApplicationInner {
    fn emit(handlers: &mut [Handler]) {
        for handler in handlers {
            handler();
        }
    }
}

/// Represents an application on the Folio homescreen.
#[derive(Clone)]
pub struct FolioApplication {
    inner: Arc<Mutex<FolioApplicationInner>>,
}

impl FolioApplication {
    /// Create an application, matching the original null-service default.
    ///
    /// Use `new_with_backend` when icon-theme lookup is available from the host.
    pub fn new(service: Option<ApplicationService>, categories: Vec<String>) -> Self {
        Self::construct(service, categories, |_| false)
    }

    pub fn new_with_backend<B: FolioApplicationBackend>(
        service: Option<ApplicationService>,
        categories: Vec<String>,
        backend: &B,
    ) -> Self {
        Self::construct(service, categories, |name| backend.has_theme_icon(name))
    }

    fn construct(
        service: Option<ApplicationService>,
        categories: Vec<String>,
        has_theme_icon: impl FnOnce(&str) -> bool,
    ) -> Self {
        let name = service.as_ref().map_or_else(String::new, |service| {
            if service.plasma_mobile_name.is_empty() {
                service.name.clone()
            } else {
                service.plasma_mobile_name.clone()
            }
        });
        let requested_icon = service.as_ref().map_or("", |service| service.icon.as_str());
        let icon = if is_icon_valid(requested_icon, has_theme_icon) {
            requested_icon.to_owned()
        } else {
            "unknown".to_owned()
        };
        let storage_id = service
            .as_ref()
            .map_or_else(String::new, |service| service.storage_id.clone());

        let window = WindowListener::instance().lock().ok().and_then(|listener| {
            listener
                .windows_from_storage_id(&storage_id)
                .into_iter()
                .next()
        });

        let application = Self {
            inner: Arc::new(Mutex::new(FolioApplicationInner {
                name,
                icon,
                storage_id: storage_id.clone(),
                categories,
                window,
                service,
                name_changed: Vec::new(),
                icon_changed: Vec::new(),
                storage_id_changed: Vec::new(),
                window_changed: Vec::new(),
                categories_changed: Vec::new(),
            })),
        };

        let weak_inner = Arc::downgrade(&application.inner);
        if let Ok(mut listener) = WindowListener::instance().lock() {
            listener.on_window_changed(move |changed_storage_id| {
                if changed_storage_id != storage_id {
                    return;
                }
                let window = WindowListener::instance().lock().ok().and_then(|listener| {
                    listener
                        .windows_from_storage_id(&changed_storage_id)
                        .into_iter()
                        .next()
                });
                if let Some(inner) = weak_inner.upgrade() {
                    let mut state = lock_inner(&inner);
                    state.window = window;
                    FolioApplicationInner::emit(&mut state.window_changed);
                }
            });
        }

        application
    }

    /// Register a service supplied by the host's KService-equivalent catalog.
    pub fn register_service(service: ApplicationService) {
        service_registry()
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(service.storage_id.clone(), service);
    }

    /// Restore an application from its `storageId`, returning `None` if service
    /// lookup fails, as `KService::serviceByStorageId` does.
    pub fn from_json(object: &Map<String, Value>) -> Option<Self> {
        let storage_id = object.get("storageId")?.as_str()?;
        let service = service_registry()
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(storage_id)
            .cloned()?;
        Some(Self::new(Some(service), Vec::new()))
    }

    pub fn to_json(&self) -> Map<String, Value> {
        let state = self.lock();
        Map::from_iter([
            ("type".to_owned(), Value::String("application".to_owned())),
            (
                "storageId".to_owned(),
                Value::String(state.storage_id.clone()),
            ),
        ])
    }

    pub fn running(&self) -> bool {
        self.lock().window.is_some()
    }

    pub fn name(&self) -> String {
        self.lock().name.clone()
    }

    pub fn icon(&self) -> String {
        self.lock().icon.clone()
    }

    pub fn storage_id(&self) -> String {
        self.lock().storage_id.clone()
    }

    pub fn categories(&self) -> Vec<String> {
        self.lock().categories.clone()
    }

    pub fn window(&self) -> Option<PlasmaWindow> {
        self.lock().window.clone()
    }

    pub fn service(&self) -> Option<ApplicationService> {
        self.lock().service.clone()
    }

    pub fn set_name(&self, name: impl Into<String>) {
        let mut state = self.lock();
        state.name = name.into();
        FolioApplicationInner::emit(&mut state.name_changed);
    }

    pub fn set_icon(&self, icon: impl Into<String>) {
        let mut state = self.lock();
        state.icon = icon.into();
        FolioApplicationInner::emit(&mut state.icon_changed);
    }

    pub fn set_storage_id(&self, storage_id: impl Into<String>) {
        let mut state = self.lock();
        state.storage_id = storage_id.into();
        FolioApplicationInner::emit(&mut state.storage_id_changed);
    }

    pub fn set_window(&self, window: Option<PlasmaWindow>) {
        let mut state = self.lock();
        state.window = window;
        FolioApplicationInner::emit(&mut state.window_changed);
    }

    pub fn set_categories(&self, categories: Vec<String>) {
        let mut state = self.lock();
        if state.categories != categories {
            state.categories = categories;
            FolioApplicationInner::emit(&mut state.categories_changed);
        }
    }

    pub fn on_name_changed(&self, handler: impl FnMut() + Send + 'static) {
        self.lock().name_changed.push(Box::new(handler));
    }

    pub fn on_icon_changed(&self, handler: impl FnMut() + Send + 'static) {
        self.lock().icon_changed.push(Box::new(handler));
    }

    pub fn on_storage_id_changed(&self, handler: impl FnMut() + Send + 'static) {
        self.lock().storage_id_changed.push(Box::new(handler));
    }

    pub fn on_window_changed(&self, handler: impl FnMut() + Send + 'static) {
        self.lock().window_changed.push(Box::new(handler));
    }

    pub fn on_categories_changed(&self, handler: impl FnMut() + Send + 'static) {
        self.lock().categories_changed.push(Box::new(handler));
    }

    /// Set the minimized geometry if delegate window, surface, and app window
    /// are all present, matching the source's early-return behavior.
    pub fn set_minimized_delegate<B: FolioApplicationBackend>(
        &self,
        delegate: Option<MinimizedDelegate>,
        backend: &mut B,
    ) {
        let Some(delegate) = delegate else {
            return;
        };
        if !delegate.window_available {
            return;
        }
        let Some(surface_id) = delegate.surface_id else {
            return;
        };
        let Some(window) = self.window() else {
            return;
        };
        backend.set_minimized_geometry(&window, surface_id, delegate.scene_geometry);
    }

    pub fn unset_minimized_delegate<B: FolioApplicationBackend>(
        &self,
        delegate: Option<MinimizedDelegate>,
        backend: &mut B,
    ) {
        let Some(delegate) = delegate else {
            return;
        };
        if !delegate.window_available {
            return;
        }
        let Some(surface_id) = delegate.surface_id else {
            return;
        };
        let Some(window) = self.window() else {
            return;
        };
        backend.unset_minimized_geometry(&window, surface_id);
    }

    fn lock(&self) -> MutexGuard<'_, FolioApplicationInner> {
        lock_inner(&self.inner)
    }
}

impl std::fmt::Debug for FolioApplication {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let state = self.lock();
        formatter
            .debug_struct("FolioApplication")
            .field("running", &state.window.is_some())
            .field("name", &state.name)
            .field("icon", &state.icon)
            .field("storage_id", &state.storage_id)
            .field("categories", &state.categories)
            .finish()
    }
}

fn service_registry() -> &'static RwLock<HashMap<String, ApplicationService>> {
    static SERVICES: OnceLock<RwLock<HashMap<String, ApplicationService>>> = OnceLock::new();
    SERVICES.get_or_init(|| RwLock::new(HashMap::new()))
}

fn lock_inner(inner: &Mutex<FolioApplicationInner>) -> MutexGuard<'_, FolioApplicationInner> {
    inner
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn is_icon_valid(icon_name_or_path: &str, has_theme_icon: impl FnOnce(&str) -> bool) -> bool {
    if icon_name_or_path.is_empty() {
        return false;
    }
    if let Some(file_path) = icon_name_or_path.strip_prefix("file://") {
        return file_url_path(file_path).is_some_and(|path| path.exists());
    }
    if icon_name_or_path.starts_with('/') {
        return Path::new(icon_name_or_path).exists();
    }
    has_theme_icon(icon_name_or_path)
}

fn file_url_path(url_path: &str) -> Option<PathBuf> {
    let local_path = if url_path.starts_with('/') {
        url_path
    } else {
        url_path.get(url_path.find('/')?..)?
    };
    Some(PathBuf::from(percent_decode(local_path)?))
}

fn percent_decode(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let high = *bytes.get(index + 1)?;
            let low = *bytes.get(index + 2)?;
            decoded.push((hex_value(high)? << 4) | hex_value(low)?);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded).ok()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}
