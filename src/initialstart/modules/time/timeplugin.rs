// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2023 by Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::fmt;

use crate::initialstart_modules_time_timeutil::TimeUtil;

/// QML module URI expected by `TimePlugin::register_types`.
pub const TIME_PLUGIN_URI: &str = "org.kde.plasma.mobileinitialstart.time";

/// Qt plugin interface IID from `Q_PLUGIN_METADATA`.
pub const QML_EXTENSION_INTERFACE_IID: &str = "org.qt-project.Qt.QQmlExtensionInterface";

/// Singleton type name registered by `TimePlugin`.
pub const TIME_UTIL_QML_NAME: &str = "TimeUtil";

/// Major version of the `TimeUtil` QML singleton registration.
pub const TIME_UTIL_VERSION_MAJOR: i32 = 1;

/// Minor version of the `TimeUtil` QML singleton registration.
pub const TIME_UTIL_VERSION_MINOR: i32 = 0;

/// NOTE(port): Slint does not provide a `QQmlExtensionPlugin` / QML singleton
/// registry. This descriptor preserves the module URI, version, type name,
/// and `TimeUtil::new` singleton factory from `qmlRegisterSingletonType<TimeUtil>`.
#[derive(Clone)]
pub struct SingletonRegistration {
    pub uri: String,
    pub version_major: i32,
    pub version_minor: i32,
    pub type_name: &'static str,
    factory: fn() -> TimeUtil,
}

impl SingletonRegistration {
    /// Creates a new `TimeUtil` instance using the registered singleton factory.
    pub fn create(&self) -> TimeUtil {
        (self.factory)()
    }
}

impl fmt::Debug for SingletonRegistration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SingletonRegistration")
            .field("uri", &self.uri)
            .field("version_major", &self.version_major)
            .field("version_minor", &self.version_minor)
            .field("type_name", &self.type_name)
            .finish()
    }
}

impl PartialEq for SingletonRegistration {
    fn eq(&self, other: &Self) -> bool {
        self.uri == other.uri
            && self.version_major == other.version_major
            && self.version_minor == other.version_minor
            && self.type_name == other.type_name
    }
}

impl Eq for SingletonRegistration {}

/// Rust port of `TimePlugin` (`QQmlExtensionPlugin`).
#[derive(Debug, Default)]
pub struct TimePlugin {
    registered_singletons: Vec<SingletonRegistration>,
    time_util_instance: Option<TimeUtil>,
}

impl TimePlugin {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn plugin_iid() -> &'static str {
        QML_EXTENSION_INTERFACE_IID
    }

    /// Mirrors `TimePlugin::registerTypes(const char *uri)`.
    ///
    /// Panics if `uri` is not `"org.kde.plasma.mobileinitialstart.time"`,
    /// matching `Q_ASSERT(QLatin1String(uri) == QLatin1String("org.kde.plasma.mobileinitialstart.time"))`.
    pub fn register_types(&mut self, uri: &str) {
        assert_eq!(uri, TIME_PLUGIN_URI);

        let registration = SingletonRegistration {
            uri: uri.to_string(),
            version_major: TIME_UTIL_VERSION_MAJOR,
            version_minor: TIME_UTIL_VERSION_MINOR,
            type_name: TIME_UTIL_QML_NAME,
            factory: TimeUtil::new,
        };

        if let Some(existing) = self.registered_singletons.iter_mut().find(|entry| {
            entry.uri == registration.uri && entry.type_name == registration.type_name
        }) {
            *existing = registration;
        } else {
            self.registered_singletons.push(registration);
        }
    }

    pub fn registered_singletons(&self) -> &[SingletonRegistration] {
        &self.registered_singletons
    }

    /// Lazily instantiates and returns the registered `TimeUtil` singleton,
    /// mirroring QML's singleton factory callback `[](QQmlEngine *, QJSEngine *) { return new TimeUtil; }`.
    pub fn time_util(&mut self) -> Option<&mut TimeUtil> {
        let registration = self
            .registered_singletons
            .iter()
            .find(|entry| entry.type_name == TIME_UTIL_QML_NAME)?;

        if self.time_util_instance.is_none() {
            self.time_util_instance = Some(registration.create());
        }
        self.time_util_instance.as_mut()
    }

    /// Constructs a fresh `TimeUtil` via the registered factory if `register_types` was called.
    pub fn create_time_util(&self) -> Option<TimeUtil> {
        self.registered_singletons
            .iter()
            .find(|entry| entry.type_name == TIME_UTIL_QML_NAME)
            .map(SingletonRegistration::create)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn register_types_registers_time_util_singleton() {
        let mut plugin = TimePlugin::new();
        assert!(plugin.time_util().is_none());

        plugin.register_types(TIME_PLUGIN_URI);
        assert_eq!(plugin.registered_singletons().len(), 1);
        let reg = &plugin.registered_singletons()[0];
        assert_eq!(reg.uri, TIME_PLUGIN_URI);
        assert_eq!(reg.version_major, 1);
        assert_eq!(reg.version_minor, 0);
        assert_eq!(reg.type_name, "TimeUtil");

        assert!(plugin.create_time_util().is_some());
        assert!(plugin.time_util().is_some());
    }

    #[test]
    #[should_panic]
    fn register_types_rejects_unexpected_uri() {
        let mut plugin = TimePlugin::new();
        plugin.register_types("org.kde.plasma.mobileinitialstart.wrong");
    }
}
