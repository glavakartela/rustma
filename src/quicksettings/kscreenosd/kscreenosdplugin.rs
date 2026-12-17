// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2025 Sebastian Kügler <sebas@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::any::Any;
use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

/// D-Bus / QML module URI expected by [`KScreenOSDPlugin::register_types`].
pub const PLUGIN_URI: &str = "org.kde.plasma.quicksetting.kscreenosd";

/// Original Qt plugin interface metadata identifier (`Q_PLUGIN_METADATA`).
pub const PLUGIN_IID: &str = "org.qt-project.Qt.QQmlExtensionInterface";

/// Registered singleton type name for the KScreen OSD utility.
pub const SINGLETON_TYPE_NAME: &str = "KScreenOSDUtil";

/// Major version passed to `qmlRegisterSingletonType`.
pub const SINGLETON_MAJOR_VERSION: u32 = 1;

/// Minor version passed to `qmlRegisterSingletonType`.
pub const SINGLETON_MINOR_VERSION: u32 = 0;

/// Engine context placeholder corresponding to `QQmlEngine*` / `QJSEngine*`
/// arguments passed to the QML singleton factory callback.
// NOTE(port): Qt/QML runtime engines are not used in the Slint port; this
// context preserves the two-engine callback signature of `qmlRegisterSingletonType`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct EngineContext;

/// Factory closure producing a type-erased singleton instance.
pub type SingletonFactory =
    Arc<dyn Fn(&mut EngineContext, &mut EngineContext) -> Arc<dyn Any + Send + Sync> + Send + Sync>;

/// Fallback singleton value used when `KScreenOSDPlugin::new()` is invoked
/// before `crate::quicksettings_kscreenosd_kscreenosdutil::KScreenOSDUtil` is wired.
// NOTE(port): `quicksettings/kscreenosd/kscreenosdutil.cpp` is not yet ported in
// the crate module list; supply the real `KScreenOSDUtil` via `with_factory` or
// `set_singleton_factory` once ported.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct DefaultKScreenOSDSingleton;

/// Metadata and lazy singleton cache for a registered type.
#[derive(Clone)]
pub struct SingletonRegistration {
    pub uri: String,
    pub version_major: u32,
    pub version_minor: u32,
    pub type_name: String,
    factory: SingletonFactory,
    instance: Option<Arc<dyn Any + Send + Sync>>,
}

impl SingletonRegistration {
    /// Returns the cached singleton instance, invoking the factory on first access.
    pub fn get_or_create(
        &mut self,
        qml_engine: &mut EngineContext,
        js_engine: &mut EngineContext,
    ) -> Arc<dyn Any + Send + Sync> {
        if let Some(existing) = &self.instance {
            return Arc::clone(existing);
        }
        let created = (self.factory)(qml_engine, js_engine);
        self.instance = Some(Arc::clone(&created));
        created
    }

    /// Returns the already-instantiated singleton, if created.
    pub fn instance(&self) -> Option<&Arc<dyn Any + Send + Sync>> {
        self.instance.as_ref()
    }
}

impl fmt::Debug for SingletonRegistration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SingletonRegistration")
            .field("uri", &self.uri)
            .field("version_major", &self.version_major)
            .field("version_minor", &self.version_minor)
            .field("type_name", &self.type_name)
            .field("instantiated", &self.instance.is_some())
            .finish()
    }
}

/// Trait mirroring `QQmlExtensionPlugin::registerTypes(const char *uri)`.
pub trait QmlExtensionPlugin {
    fn register_types(&mut self, uri: &str);
}

/// Port of C++ `KScreenOSDPlugin` (`QQmlExtensionPlugin`).
#[derive(Clone)]
pub struct KScreenOSDPlugin {
    registrations: HashMap<(String, String), SingletonRegistration>,
    factory: SingletonFactory,
    qml_engine: EngineContext,
    js_engine: EngineContext,
}

impl KScreenOSDPlugin {
    /// Creates a new `KScreenOSDPlugin` with a default singleton factory.
    pub fn new() -> Self {
        Self::with_factory(|_, _| DefaultKScreenOSDSingleton)
    }

    /// Creates a new `KScreenOSDPlugin` using a custom singleton factory
    /// (for example, `|_, _| KScreenOSDUtil::new()`).
    pub fn with_factory<F, T>(factory: F) -> Self
    where
        F: Fn(&mut EngineContext, &mut EngineContext) -> T + Send + Sync + 'static,
        T: Any + Send + Sync + 'static,
    {
        let wrapped: SingletonFactory = Arc::new(move |qml, js| Arc::new(factory(qml, js)));
        Self {
            registrations: HashMap::new(),
            factory: wrapped,
            qml_engine: EngineContext,
            js_engine: EngineContext,
        }
    }

    /// Replaces the singleton factory used for subsequent `register_types` calls.
    pub fn set_singleton_factory<F, T>(&mut self, factory: F)
    where
        F: Fn(&mut EngineContext, &mut EngineContext) -> T + Send + Sync + 'static,
        T: Any + Send + Sync + 'static,
    {
        self.factory = Arc::new(move |qml, js| Arc::new(factory(qml, js)));
    }

    /// Port of `KScreenOSDPlugin::registerTypes(const char *uri)`.
    ///
    /// Panics if `uri` does not equal [`PLUGIN_URI`], matching the original `Q_ASSERT`.
    pub fn register_types(&mut self, uri: &str) {
        assert_eq!(uri, PLUGIN_URI);

        let key = (uri.to_string(), SINGLETON_TYPE_NAME.to_string());
        self.registrations.insert(
            key,
            SingletonRegistration {
                uri: uri.to_string(),
                version_major: SINGLETON_MAJOR_VERSION,
                version_minor: SINGLETON_MINOR_VERSION,
                type_name: SINGLETON_TYPE_NAME.to_string(),
                factory: Arc::clone(&self.factory),
                instance: None,
            },
        );
    }

    /// Returns the registered metadata for `(uri, type_name)`.
    pub fn registration(&self, uri: &str, type_name: &str) -> Option<&SingletonRegistration> {
        self.registrations
            .get(&(uri.to_string(), type_name.to_string()))
    }

    /// Returns all registered singleton entries.
    pub fn registrations(&self) -> &HashMap<(String, String), SingletonRegistration> {
        &self.registrations
    }

    /// Resolves or lazily creates the singleton registered for `(uri, type_name)`.
    pub fn singleton(&mut self, uri: &str, type_name: &str) -> Option<Arc<dyn Any + Send + Sync>> {
        let reg = self
            .registrations
            .get_mut(&(uri.to_string(), type_name.to_string()))?;
        Some(reg.get_or_create(&mut self.qml_engine, &mut self.js_engine))
    }
}

impl Default for KScreenOSDPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl QmlExtensionPlugin for KScreenOSDPlugin {
    fn register_types(&mut self, uri: &str) {
        KScreenOSDPlugin::register_types(self, uri);
    }
}

impl fmt::Debug for KScreenOSDPlugin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KScreenOSDPlugin")
            .field("registrations", &self.registrations)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registers_kscreen_osd_util_singleton() {
        let mut plugin = KScreenOSDPlugin::with_factory(|_, _| 42_u32);
        plugin.register_types(PLUGIN_URI);

        let reg = plugin
            .registration(PLUGIN_URI, SINGLETON_TYPE_NAME)
            .expect("singleton registration should exist");
        assert_eq!(reg.uri, PLUGIN_URI);
        assert_eq!(reg.version_major, 1);
        assert_eq!(reg.version_minor, 0);
        assert_eq!(reg.type_name, "KScreenOSDUtil");

        let first = plugin
            .singleton(PLUGIN_URI, SINGLETON_TYPE_NAME)
            .expect("singleton should be instantiated");
        let second = plugin
            .singleton(PLUGIN_URI, SINGLETON_TYPE_NAME)
            .expect("singleton should stay cached");
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(Arc::downcast::<u32>(first).ok().as_deref(), Some(&42));
    }

    #[test]
    #[should_panic]
    fn panics_on_unexpected_uri() {
        let mut plugin = KScreenOSDPlugin::new();
        plugin.register_types("org.kde.plasma.other");
    }
}
