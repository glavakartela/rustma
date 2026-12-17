// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2022 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::collections::HashMap;
use std::fmt;

/// Service metadata corresponding to `KService::Ptr` properties read by `Application`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ApplicationService {
    pub name: String,
    pub icon: String,
    pub storage_id: String,
    /// Optional `X-KDE-PlasmaMobileName` service property.
    pub plasma_mobile_name: String,
}

/// Integer scene rectangle corresponding to `QRect` mapped from `QQuickItem::mapRectToScene`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DelegateGeometry {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// Window abstraction corresponding to `KWayland::Client::PlasmaWindow` operations used by `Application`.
pub trait ApplicationWindow {
    fn set_minimized_geometry(&mut self, surface_id: u64, geometry: DelegateGeometry);
    fn unset_minimized_geometry(&mut self, surface_id: u64);
}

/// Object that represents an application (`containments/homescreens/halcyon/application.h`).
// NOTE(port): `containments/homescreens/halcyon/windowlistener.cpp` is not ported yet in the module map,
// so initial window selection and `WindowListener::windowChanged` updates are accepted via constructor
// arguments and `handle_window_changed`.
pub struct Application {
    name: String,
    icon: String,
    storage_id: String,
    window: Option<Box<dyn ApplicationWindow>>,
    name_changed: Vec<Box<dyn FnMut()>>,
    icon_changed: Vec<Box<dyn FnMut()>>,
    storage_id_changed: Vec<Box<dyn FnMut()>>,
    window_changed: Vec<Box<dyn FnMut()>>,
}

impl Application {
    /// Constructs an `Application` from `KService` metadata and an optional first matching window (`windows[0]`).
    pub fn new(service: ApplicationService, window: Option<Box<dyn ApplicationWindow>>) -> Self {
        let name = if !service.plasma_mobile_name.is_empty() {
            service.plasma_mobile_name
        } else {
            service.name
        };

        Self {
            name,
            icon: service.icon,
            storage_id: service.storage_id,
            window,
            name_changed: Vec::new(),
            icon_changed: Vec::new(),
            storage_id_changed: Vec::new(),
            window_changed: Vec::new(),
        }
    }

    /// Mirrors `Application::fromJson`: looks up `storageId` and returns `None` if missing or unknown.
    // NOTE(port): Uses `HashMap<String, String>` for `QJsonObject` string fields without adding external crates.
    pub fn from_json(
        obj: &HashMap<String, String>,
        service_by_storage_id: impl FnOnce(&str) -> Option<ApplicationService>,
        window: Option<Box<dyn ApplicationWindow>>,
    ) -> Option<Self> {
        let storage_id = obj.get("storageId")?;
        let service = service_by_storage_id(storage_id)?;
        Some(Self::new(service, window))
    }

    /// Mirrors `Application::toJson`, returning `{"type": "application", "storageId": ...}`.
    pub fn to_json(&self) -> HashMap<String, String> {
        HashMap::from([
            ("type".to_owned(), "application".to_owned()),
            ("storageId".to_owned(), self.storage_id.clone()),
        ])
    }

    /// Mirrors `Application::running() const` (`m_window != nullptr`).
    pub fn running(&self) -> bool {
        self.window.is_some()
    }

    /// Mirrors `Application::name() const`.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Mirrors `Application::icon() const`.
    pub fn icon(&self) -> &str {
        &self.icon
    }

    /// Mirrors `Application::storageId() const`.
    pub fn storage_id(&self) -> &str {
        &self.storage_id
    }

    /// Mirrors `Application::window() const`.
    pub fn window(&self) -> Option<&dyn ApplicationWindow> {
        self.window.as_deref()
    }

    /// Mirrors `Application::setName`.
    pub fn set_name(&mut self, name: impl Into<String>) {
        self.name = name.into();
        for handler in &mut self.name_changed {
            handler();
        }
    }

    /// Mirrors `Application::setIcon`.
    pub fn set_icon(&mut self, icon: impl Into<String>) {
        self.icon = icon.into();
        for handler in &mut self.icon_changed {
            handler();
        }
    }

    /// Mirrors `Application::setStorageId`.
    pub fn set_storage_id(&mut self, storage_id: impl Into<String>) {
        self.storage_id = storage_id.into();
        for handler in &mut self.storage_id_changed {
            handler();
        }
    }

    /// Mirrors `Application::setWindow`.
    pub fn set_window(&mut self, window: Option<Box<dyn ApplicationWindow>>) {
        self.window = window;
        for handler in &mut self.window_changed {
            handler();
        }
    }

    /// Slot handler matching the `WindowListener::windowChanged` connection in `Application::Application`.
    pub fn handle_window_changed<F>(&mut self, storage_id: &str, mut windows_from_storage_id: F)
    where
        F: FnMut(&str) -> Vec<Box<dyn ApplicationWindow>>,
    {
        if storage_id == self.storage_id {
            let mut windows = windows_from_storage_id(&self.storage_id);
            if windows.is_empty() {
                self.set_window(None);
            } else {
                self.set_window(Some(windows.swap_remove(0)));
            }
        }
    }

    /// Connects a callback to `nameChanged()`.
    pub fn on_name_changed(&mut self, handler: impl FnMut() + 'static) {
        self.name_changed.push(Box::new(handler));
    }

    /// Connects a callback to `iconChanged()`.
    pub fn on_icon_changed(&mut self, handler: impl FnMut() + 'static) {
        self.icon_changed.push(Box::new(handler));
    }

    /// Connects a callback to `storageIdChanged()`.
    pub fn on_storage_id_changed(&mut self, handler: impl FnMut() + 'static) {
        self.storage_id_changed.push(Box::new(handler));
    }

    /// Connects a callback to `windowChanged()`.
    pub fn on_window_changed(&mut self, handler: impl FnMut() + 'static) {
        self.window_changed.push(Box::new(handler));
    }

    /// Mirrors `Application::setMinimizedDelegate`.
    // NOTE(port): `surface_id` represents the resolved `KWayland::Client::Surface` for `delegate->window()`,
    // returning early when either the surface or `m_window` is absent.
    pub fn set_minimized_delegate(&mut self, surface_id: Option<u64>, geometry: DelegateGeometry) {
        let (Some(surface_id), Some(window)) = (surface_id, self.window.as_mut()) else {
            return;
        };
        window.set_minimized_geometry(surface_id, geometry);
    }

    /// Mirrors `Application::unsetMinimizedDelegate`.
    pub fn unset_minimized_delegate(&mut self, surface_id: Option<u64>) {
        let (Some(surface_id), Some(window)) = (surface_id, self.window.as_mut()) else {
            return;
        };
        window.unset_minimized_geometry(surface_id);
    }
}

impl fmt::Debug for Application {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Application")
            .field("running", &self.running())
            .field("name", &self.name)
            .field("icon", &self.icon)
            .field("storage_id", &self.storage_id)
            .field("has_window", &self.window.is_some())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[derive(Default)]
    struct MockWindowState {
        minimized: Option<(u64, DelegateGeometry)>,
        unset_calls: Vec<u64>,
    }

    struct MockWindow {
        state: Rc<RefCell<MockWindowState>>,
    }

    impl ApplicationWindow for MockWindow {
        fn set_minimized_geometry(&mut self, surface_id: u64, geometry: DelegateGeometry) {
            self.state.borrow_mut().minimized = Some((surface_id, geometry));
        }

        fn unset_minimized_geometry(&mut self, surface_id: u64) {
            self.state.borrow_mut().unset_calls.push(surface_id);
        }
    }

    #[test]
    fn prefers_plasma_mobile_name_when_present() {
        let app = Application::new(
            ApplicationService {
                name: "Default Name".to_owned(),
                icon: "app-icon".to_owned(),
                storage_id: "org.kde.app.desktop".to_owned(),
                plasma_mobile_name: "Mobile Name".to_owned(),
            },
            None,
        );

        assert_eq!(app.name(), "Mobile Name");
        assert_eq!(app.icon(), "app-icon");
        assert_eq!(app.storage_id(), "org.kde.app.desktop");
        assert!(!app.running());
        assert!(app.window().is_none());
    }

    #[test]
    fn json_roundtrip_and_missing_service() {
        let mut obj = HashMap::new();
        obj.insert("storageId".to_owned(), "missing.desktop".to_owned());
        assert!(Application::from_json(&obj, |_| None, None).is_none());

        obj.insert("storageId".to_owned(), "org.kde.konsole.desktop".to_owned());
        let app = Application::from_json(
            &obj,
            |id| {
                Some(ApplicationService {
                    name: "Konsole".to_owned(),
                    icon: "utilities-terminal".to_owned(),
                    storage_id: id.to_owned(),
                    plasma_mobile_name: String::new(),
                })
            },
            None,
        )
        .expect("service should resolve");

        assert_eq!(app.name(), "Konsole");
        let serialized = app.to_json();
        assert_eq!(
            serialized.get("type").map(String::as_str),
            Some("application")
        );
        assert_eq!(
            serialized.get("storageId").map(String::as_str),
            Some("org.kde.konsole.desktop")
        );
    }

    #[test]
    fn window_updates_and_minimized_delegate() {
        let state = Rc::new(RefCell::new(MockWindowState::default()));
        let mut app = Application::new(
            ApplicationService {
                name: "App".to_owned(),
                icon: "icon".to_owned(),
                storage_id: "app.desktop".to_owned(),
                plasma_mobile_name: String::new(),
            },
            None,
        );

        let changes = Rc::new(RefCell::new(0usize));
        let changes_clone = Rc::clone(&changes);
        app.on_window_changed(move || {
            *changes_clone.borrow_mut() += 1;
        });

        let state_clone = Rc::clone(&state);
        app.handle_window_changed("other.desktop", |_| {
            vec![Box::new(MockWindow {
                state: Rc::clone(&state_clone),
            })]
        });
        assert!(!app.running());
        assert_eq!(*changes.borrow(), 0);

        let state_clone = Rc::clone(&state);
        app.handle_window_changed("app.desktop", |_| {
            vec![Box::new(MockWindow {
                state: Rc::clone(&state_clone),
            })]
        });
        assert!(app.running());
        assert_eq!(*changes.borrow(), 1);

        let rect = DelegateGeometry {
            x: 10,
            y: 20,
            width: 64,
            height: 64,
        };
        app.set_minimized_delegate(None, rect);
        assert!(state.borrow().minimized.is_none());

        app.set_minimized_delegate(Some(7), rect);
        assert_eq!(state.borrow().minimized, Some((7, rect)));

        app.unset_minimized_delegate(Some(7));
        assert_eq!(state.borrow().unset_calls, vec![7]);

        app.handle_window_changed("app.desktop", |_| Vec::new());
        assert!(!app.running());
        assert_eq!(*changes.borrow(), 2);
    }
}
