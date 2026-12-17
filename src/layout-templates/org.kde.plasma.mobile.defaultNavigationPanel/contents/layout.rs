// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2024 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: LGPL-2.0-or-later

//! Default navigation panel layout template (`org.kde.plasma.mobile.defaultNavigationPanel`).

/// Represents a Plasma panel created by a layout template script.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Panel {
    pub plugin: String,
    pub location: String,
}

impl Panel {
    /// Creates a new panel with the given containment plugin identifier.
    pub fn new(plugin: impl Into<String>) -> Self {
        Self {
            plugin: plugin.into(),
            location: String::new(),
        }
    }

    /// Sets the panel location (e.g. `"bottom"`).
    pub fn set_location(&mut self, location: impl Into<String>) {
        self.location = location.into();
    }
}

/// Instantiates and configures the default mobile bottom navigation panel.
pub fn layout() -> Panel {
    let mut bottom_panel = Panel::new("org.kde.plasma.mobile.taskpanel");
    bottom_panel.location = String::from("bottom");
    bottom_panel
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_bottom_taskpanel() {
        let bottom_panel = layout();
        assert_eq!(bottom_panel.plugin, "org.kde.plasma.mobile.taskpanel");
        assert_eq!(bottom_panel.location, "bottom");
    }
}
