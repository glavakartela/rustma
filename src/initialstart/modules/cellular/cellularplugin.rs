// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2023 by Devin Lin &lt;devin@kde.org&gt;
// SPDX-License-Identifier: GPL-2.0-or-later

/// Plugin IID declared by `Q_PLUGIN_METADATA` in cellularplugin.h.
pub const PLUGIN_IID: &str = "org.qt-project.Qt.QQmlExtensionInterface";
/// QML module URI declared in `initialstart/modules/cellular/qmldir`.
pub const MODULE_URI: &str = "org.kde.plasma.mobileinitialstart.cellular";

/// Rust representation of the original `CellularPlugin`.
#[derive(Debug, Default, Clone, Copy)]
pub struct CellularPlugin;

impl CellularPlugin {
    /// Port of `CellularPlugin::registerTypes`.
    ///
    /// The original implementation only asserts that the requested URI is the
    /// module URI; it does not register any types.
    pub fn register_types(&self, uri: &str) {
        debug_assert_eq!(uri, MODULE_URI);
    }
}
