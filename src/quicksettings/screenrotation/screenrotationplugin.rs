// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2022-2023 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Port of `quicksettings/screenrotation/screenrotationplugin.{h,cpp}`.

use std::any::Any;
use std::sync::Arc;

/// Qt QML extension interface identifier from `Q_PLUGIN_METADATA`.
pub const PLUGIN_IID: &str = "org.qt-project.Qt.QQmlExtensionInterface";

/// QML module URI registered by `ScreenRotationPlugin`.
pub const PLUGIN_URI: &str = "org.kde.plasma.quicksetting.screenrotation";

/// QML singleton type name registered by `ScreenRotationPlugin`.
pub const SINGLETON_NAME: &str = "ScreenRotationUtil";

/// Major version registered for `ScreenRotationUtil`.
pub const VERSION_MAJOR: u32 = 1;

/// Minor version registered for `ScreenRotationUtil`.
pub const VERSION_MINOR: u32 = 0;

/// Type-erased singleton factory matching Qt's `qmlRegisterSingletonType` callback.
pub type SingletonFactory = Arc<dyn Fn() -> Box<dyn Any> + Send + Sync>;

/// Registration record produced when registering `ScreenRotationUtil`.
pub struct RegisteredSingleton {
    uri: String,
    version_major: u32,
    version_minor: u32,
    qml_name: String,
    factory: Option<SingletonFactory>,
    instance: Option<Box<dyn Any>>,
}

impl RegisteredSingleton {
    /// Creates a new singleton registration record.
    pub fn new(
        uri: impl Into<String>,
        version_major: u32,
        version_minor: u32,
        qml_name: impl Into<String>,
        factory: Option<SingletonFactory>,
    ) -> Self {
        Self {
            uri: uri.into(),
            version_major,
            version_minor,
            qml_name: qml_name.into(),
            factory,
            instance: None,
        }
    }

    /// Returns the registered module URI.
    pub fn uri(&self) -> &str {
        &self.uri
    }

    /// Returns the registered major version.
    pub fn version_major(&self) -> u32 {
        self.version_major
    }

    /// Returns the registered minor version.
    pub fn version_minor(&self) -> u32 {
        self.version_minor
    }

    /// Returns the registered QML singleton name.
    pub fn qml_name(&self) -> &str {
        &self.qml_name
    }

    /// Returns whether a singleton factory is attached to this registration.
    pub fn has_factory(&self) -> bool {
        self.factory.is_some()
    }

    /// Returns the cached singleton instance, creating it on first access if a factory is set.
    pub fn get_or_create(&mut self) -> Option<&mut dyn Any> {
        if self.instance.is_none() {
            if let Some(factory) = &self.factory {
                self.instance = Some(factory());
            }
        }
        self.instance.as_deref_mut()
    }
}

/// Rust counterpart of `ScreenRotationPlugin` (`QQmlExtensionPlugin`).
#[derive(Default)]
pub struct ScreenRotationPlugin {
    factory: Option<SingletonFactory>,
    registered_singletons: Vec<RegisteredSingleton>,
}

impl ScreenRotationPlugin {
    /// Creates a new `ScreenRotationPlugin` without a preconfigured `ScreenRotationUtil` factory.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a `ScreenRotationPlugin` using the supplied factory to instantiate `ScreenRotationUtil`.
    pub fn with_factory<T, F>(factory: F) -> Self
    where
        T: Any + 'static,
        F: Fn() -> T + Send + Sync + 'static,
    {
        Self {
            factory: Some(Arc::new(move || Box::new(factory()) as Box<dyn Any>)),
            registered_singletons: Vec::new(),
        }
    }

    /// Registers the `org.kde.plasma.quicksetting.screenrotation` singleton type.
    ///
    /// Panics if `uri` does not equal [`PLUGIN_URI`], matching `Q_ASSERT` in the C++ source.
    pub fn register_types(&mut self, uri: &str) {
        assert_eq!(uri, PLUGIN_URI);

        // NOTE(port): Qt's QQmlExtensionPlugin / qmlRegisterSingletonType<ScreenRotationUtil>
        // is represented with registration metadata and an optional factory because Qt/QML
        // is excluded and crate::quicksettings_screenrotation_screenrotationutil is not ported yet.
        self.registered_singletons.push(RegisteredSingleton::new(
            uri,
            VERSION_MAJOR,
            VERSION_MINOR,
            SINGLETON_NAME,
            self.factory.clone(),
        ));
    }

    /// Registers `ScreenRotationUtil` for `uri` using the provided singleton factory.
    ///
    /// Panics if `uri` does not equal [`PLUGIN_URI`], matching `Q_ASSERT` in the C++ source.
    pub fn register_types_with<T, F>(&mut self, uri: &str, factory: F)
    where
        T: Any + 'static,
        F: Fn() -> T + Send + Sync + 'static,
    {
        assert_eq!(uri, PLUGIN_URI);

        let wrapped: SingletonFactory = Arc::new(move || Box::new(factory()) as Box<dyn Any>);
        self.registered_singletons.push(RegisteredSingleton::new(
            uri,
            VERSION_MAJOR,
            VERSION_MINOR,
            SINGLETON_NAME,
            Some(wrapped),
        ));
    }

    /// Returns all singleton registrations recorded by this plugin.
    pub fn registered_singletons(&self) -> &[RegisteredSingleton] {
        &self.registered_singletons
    }

    /// Returns mutable access to all singleton registrations recorded by this plugin.
    pub fn registered_singletons_mut(&mut self) -> &mut [RegisteredSingleton] {
        &mut self.registered_singletons
    }

    /// Resolves and downcasts the registered `ScreenRotationUtil` singleton instance.
    pub fn singleton<T: Any + 'static>(&mut self) -> Option<&mut T> {
        let entry = self
            .registered_singletons
            .iter_mut()
            .find(|s| s.qml_name == SINGLETON_NAME)?;
        entry.get_or_create()?.downcast_mut::<T>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registers_expected_singleton_metadata() {
        let mut plugin = ScreenRotationPlugin::new();
        plugin.register_types(PLUGIN_URI);

        assert_eq!(plugin.registered_singletons().len(), 1);
        let entry = &plugin.registered_singletons()[0];
        assert_eq!(entry.uri(), PLUGIN_URI);
        assert_eq!(entry.version_major(), 1);
        assert_eq!(entry.version_minor(), 0);
        assert_eq!(entry.qml_name(), "ScreenRotationUtil");
        assert!(!entry.has_factory());
    }

    #[test]
    fn creates_and_caches_singleton_from_factory() {
        #[derive(Debug, PartialEq, Eq)]
        struct DummyUtil {
            calls: u32,
        }

        let mut plugin = ScreenRotationPlugin::new();
        plugin.register_types_with(PLUGIN_URI, || DummyUtil { calls: 1 });

        {
            let util = plugin.singleton::<DummyUtil>().expect("singleton exists");
            assert_eq!(util.calls, 1);
            util.calls = 42;
        }

        let util_again = plugin.singleton::<DummyUtil>().expect("singleton cached");
        assert_eq!(util_again.calls, 42);
    }

    #[test]
    #[should_panic]
    fn panics_on_unexpected_uri() {
        let mut plugin = ScreenRotationPlugin::new();
        plugin.register_types("org.kde.plasma.quicksetting.other");
    }
}
