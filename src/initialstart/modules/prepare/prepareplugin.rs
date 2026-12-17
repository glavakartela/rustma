// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2023 by Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

/// Qt plugin interface IID from `prepareplugin.h`.
pub const QML_EXTENSION_INTERFACE_IID: &str = "org.qt-project.Qt.QQmlExtensionInterface";
/// Module URI expected by `PreparePlugin::registerTypes`.
pub const PREPARE_PLUGIN_URI: &str = "org.kde.plasma.mobileinitialstart.prepare";
/// Singleton name registered by the original plugin.
pub const PREPARE_UTIL_SINGLETON_NAME: &str = "PrepareUtil";
/// Major version of the original singleton registration.
pub const PREPARE_UTIL_VERSION_MAJOR: i32 = 1;
/// Minor version of the original singleton registration.
pub const PREPARE_UTIL_VERSION_MINOR: i32 = 0;

/// Registration metadata corresponding to `qmlRegisterSingletonType<PrepareUtil>`.
///
/// `PrepareUtil` is ported in
/// [`crate::initialstart_modules_prepare_prepareutil::PrepareUtil`]; this crate
/// has no QML engine, so the registration is kept as metadata instead of calling
/// `qmlRegisterSingletonType`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SingletonRegistration {
    pub uri: String,
    pub version_major: i32,
    pub version_minor: i32,
    pub type_name: &'static str,
}

/// Rust representation of the original `PreparePlugin`.
#[derive(Debug, Default)]
pub struct PreparePlugin {
    registered_singletons: Vec<SingletonRegistration>,
}

impl PreparePlugin {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn plugin_iid() -> &'static str {
        QML_EXTENSION_INTERFACE_IID
    }

    /// Port of `PreparePlugin::registerTypes`.
    ///
    /// The original implementation asserts the expected URI and registers
    /// `PrepareUtil` at version 1.0 under that module.
    pub fn register_types(&mut self, uri: &str) {
        assert_eq!(uri, PREPARE_PLUGIN_URI);

        let registration = SingletonRegistration {
            uri: uri.to_string(),
            version_major: PREPARE_UTIL_VERSION_MAJOR,
            version_minor: PREPARE_UTIL_VERSION_MINOR,
            type_name: PREPARE_UTIL_SINGLETON_NAME,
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registers_prepare_util_singleton_metadata() {
        let mut plugin = PreparePlugin::new();
        plugin.register_types(PREPARE_PLUGIN_URI);

        assert_eq!(plugin.registered_singletons().len(), 1);
        let registration = &plugin.registered_singletons()[0];
        assert_eq!(registration.uri, PREPARE_PLUGIN_URI);
        assert_eq!(registration.version_major, 1);
        assert_eq!(registration.version_minor, 0);
        assert_eq!(registration.type_name, "PrepareUtil");
        assert_eq!(PreparePlugin::plugin_iid(), QML_EXTENSION_INTERFACE_IID);
    }

    #[test]
    #[should_panic]
    fn rejects_unexpected_module_uri() {
        PreparePlugin::new().register_types("org.kde.plasma.mobileinitialstart.wrong");
    }
}
