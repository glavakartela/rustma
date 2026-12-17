// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2021 Devin Lin &lt;devin@kde.org&gt;
// SPDX-License-Identifier: GPL-2.0-or-later

/// A panel participating in the Plasma 5.24 configuration update.
#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    pub panel_type: String,
    pub height: f64,
}

impl Panel {
    pub fn new(panel_type: impl Into<String>, height: f64) -> Self {
        Self {
            panel_type: panel_type.into(),
            height,
        }
    }
}

/// Applies the panel-height changes from the Plasma 5.24 update script.
///
/// `panels` and `grid_unit` represent the values provided by the original
/// shell update environment (`panels()` and `gridUnit`).
pub fn apply_5_24_update(panels: &mut [Panel], grid_unit: f64) {
    println!("Applying shell updates for 5.24...");
    for panel in panels {
        println!("Found panel of type: {}", panel.panel_type);
        if panel.panel_type == "org.kde.phone.panel" {
            panel.height = 1.25 * grid_unit;
        } else if panel.panel_type == "org.kde.phone.taskpanel" {
            panel.height = 2.0 * grid_unit;
        }
    }
}
