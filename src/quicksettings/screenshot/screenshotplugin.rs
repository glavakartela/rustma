// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2022 by Devin Lin <devin@kde.org>
//
// SPDX-License-Identifier: GPL-2.0-or-later

use std::any::Any;
use std::fmt;
use std::sync::Arc;

/// QML module URI expected by `ScreenShotPlugin::register_types`.
pub const PLUGIN_URI: &str = "org.kde.plasma.quicksetting.screenshot";

/// Qt plugin metadata IID from `Q_PLUGIN_METADATA` in `screenshotplugin.h`.
pub const PLUGIN_IID: &str = "org.qt-project.Qt.QQmlExtensionInterface";

/// Registered singleton name for `ScreenShotUtil`.
pub const SINGLETON_NAME: &str = "ScreenShotUtil";

/// Major version passed to `qmlRegisterSingletonType`.
pub const VERSION_MAJOR: u32 = 1;

/// Minor version passed to `qmlRegisterSingletonType`.
pub const VERSION_MINOR: u32 = 0;

/// Type-erased factory closure producing a singleton instance.
pub type SingletonFactory = Arc<dyn Fn() -> Box<dyn Any + Send + Sync> + Send + Sync>;

/// Metadata describing a registered singleton type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SingletonRegistration {
    pub uri: String,
    pub version_major: u32,
    pub version_minor: u32,
    pub qml_name: String,
}

/// Port of `ScreenShotPlugin` (`QQmlExtensionPlugin`).
///
/// NOTE(port): Slint/Rust does not use `QQmlEngine` or `QQmlExtensionPlugin`;
/// type registration records the singleton metadata and optional factory for
/// Rust/Slint wiring.
#[derive(Clone, Default)]
pub struct ScreenShotPlugin {
    registrations: Vec<SingletonRegistration>,
    singleton_factory: Option<SingletonFactory>,
}

impl fmt::Debug for ScreenShotPlugin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ScreenShotPlugin")
            .field("registrations", &self.registrations)
            .field("has_singleton_factory", &self.singleton_factory.is_some())
            .finish()
    }
}

impl ScreenShotPlugin {
    pub fn new() -> Self {
        Self::default()
    }

    /// Equivalent of `ScreenShotPlugin::registerTypes(const char *uri)`.
    ///
    /// NOTE(port): `quicksettings/screenshot/screenshotutil.cpp` is not ported
    /// yet, so this method validates `uri` and records the `"ScreenShotUtil"`
    /// `(1, 0)` registration without importing the unported module. Use
    /// `register_types_with_factory` when wiring the concrete `ScreenShotUtil`.
    pub fn register_types(&mut self, uri: &str) {
        debug_assert_eq!(uri, PLUGIN_URI);
        self.record_registration(uri);
    }

    /// Registers `"ScreenShotUtil"` for `uri` along with a constructor closure
    /// corresponding to the C++ lambda `[](QQmlEngine *, QJSEngine *) { return new ScreenShotUtil; }`.
    pub fn register_types_with_factory<T, F>(&mut self, uri: &str, factory: F)
    where
        T: Any + Send + Sync + 'static,
        F: Fn() -> T + Send + Sync + 'static,
    {
        debug_assert_eq!(uri, PLUGIN_URI);
        self.record_registration(uri);
        self.singleton_factory = Some(Arc::new(move || Box::new(factory())));
    }

    /// Returns all singleton registrations recorded by this plugin.
    pub fn registrations(&self) -> &[SingletonRegistration] {
        &self.registrations
    }

    /// Instantiates the registered singleton if a factory was supplied.
    pub fn create_singleton(&self) -> Option<Box<dyn Any + Send + Sync>> {
        self.singleton_factory.as_ref().map(|factory| factory())
    }

    fn record_registration(&mut self, uri: &str) {
        let entry = SingletonRegistration {
            uri: uri.to_owned(),
            version_major: VERSION_MAJOR,
            version_minor: VERSION_MINOR,
            qml_name: SINGLETON_NAME.to_owned(),
        };
        if !self.registrations.contains(&entry) {
            self.registrations.push(entry);
        }
    }
}
