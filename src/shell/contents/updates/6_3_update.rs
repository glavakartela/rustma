// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2024 Micah <stanleymicah@proton.me>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Configuration updates for Plasma 6.3.
//! Mobile popup notifications were added, so remove the old notification widgets.

/// Plugin identifier of a mobile panel.
pub const MOBILE_PANEL_TYPE: &str = "org.kde.plasma.mobile.panel";

/// Plugin identifier of the old notification widget.
pub const NOTIFICATIONS_WIDGET_TYPE: &str = "org.kde.plasma.notifications";

/// Access to a panel exposed by the Plasma layout-update environment.
///
/// The update snapshots a panel's widget IDs before removing widgets, matching
/// the JavaScript source's `widgetIds` iteration.
pub trait UpdatePanel {
    type WidgetId: Clone;

    fn panel_type(&self) -> &str;
    fn widget_ids(&self) -> Vec<Self::WidgetId>;
    fn widget_type(&self, widget_id: &Self::WidgetId) -> &str;
    fn remove_widget(&mut self, widget_id: &Self::WidgetId);
}

/// Access to the panels provided by the Plasma layout-update environment.
pub trait UpdateHost {
    type Panel: UpdatePanel;

    fn panels(&mut self) -> &mut [Self::Panel];
}

/// Applies the Plasma 6.3 update, removing legacy notification widgets from
/// mobile panels.
pub fn apply_update<H: UpdateHost>(host: &mut H) {
    let panels = host.panels();

    for panel_index in 0..panels.len() {
        if panels[panel_index].panel_type() == MOBILE_PANEL_TYPE {
            let widget_ids = panels[panel_index].widget_ids();

            for widget_id in widget_ids {
                let is_notifications =
                    panels[panel_index].widget_type(&widget_id) == NOTIFICATIONS_WIDGET_TYPE;
                if is_notifications {
                    panels[panel_index].remove_widget(&widget_id);
                }
            }
        }
    }
}
