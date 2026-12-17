// DEPS: serde_json = "1"
// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2023 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Port of `containments/homescreens/folio/foliowidget.cpp` / `foliowidget.h`.
//!
//! `FolioWidget` is the object that represents a widget on the homescreen. It holds the stored
//! (unrotated) grid size of the widget, resolves the current (rotated) grid size from the
//! `HomeScreenState::PageOrientation`, exposes grid geometry helpers used by the page model and
//! wraps the corresponding `Plasma::Applet` / `PlasmaQuick::AppletQuickItem`.
//!
//! NOTE(port): the neighbouring folio modules (`homescreen`, `homescreenstate`, `widgetsmanager`)
//! and the Plasma platform libraries are not available in this crate yet. The few platform types
//! that this file needs are therefore modelled locally, keeping the C++ semantics exactly:
//! `HomeScreenState::PageOrientation` -> [`PageOrientation`], `Plasma::Applet` -> [`Applet`],
//! `PlasmaQuick::AppletQuickItem` -> [`AppletQuickItem`] and the single `WidgetsManager::getWidget()`
//! query used by the constructor -> [`WidgetsManagerLookup`].
//!
//! NOTE(port): `std::enable_shared_from_this<FolioWidget>` is not needed in Rust; ownership is
//! shared by the caller (`Arc<Mutex<FolioWidget>>` / `Rc<RefCell<FolioWidget>>`) like the other
//! ported folio models do.
//!
//! NOTE(port): the three `connect()` calls made by `FolioWidget::init()` are represented by the
//! entry points that the `HomeScreen` wiring calls into: [`FolioWidget::set_page_orientation`]
//! (`HomeScreenState::pageOrientationChanged`), [`FolioWidget::widget_added`] and
//! [`FolioWidget::widget_removed`] (`WidgetsManager::widgetAdded` / `widgetRemoved`).
//!
//! NOTE(port): `Q_SIGNALS` are represented by `on_*` handler registration methods, matching the
//! convention already used by the ported modules of this crate.

use std::sync::Arc;

use serde_json::{Map, Value};

/// Port of `struct GridPosition` (`Q_GADGET`) from `foliowidget.h`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct GridPosition {
    pub row: i32,
    pub column: i32,
}

impl GridPosition {
    pub const fn new(row: i32, column: i32) -> Self {
        Self { row, column }
    }
}

/// Port of `HomeScreenState::PageOrientation` (`homescreenstate.h`).
///
/// NOTE(port): `homescreenstate.rs` is not ported yet, so the enum is mirrored here; the values and
/// their order are identical to the C++ enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageOrientation {
    /// rows and columns are read as normal
    RegularPosition,
    /// swap the rows and columns
    RotateClockwise,
    /// swap the rows and columns, and then flip the rows
    RotateCounterClockwise,
    /// flip the rows and flip the columns
    RotateUpsideDown,
}

impl Default for PageOrientation {
    fn default() -> Self {
        Self::RegularPosition
    }
}

impl PageOrientation {
    pub fn to_raw(self) -> i32 {
        match self {
            Self::RegularPosition => 0,
            Self::RotateClockwise => 1,
            Self::RotateCounterClockwise => 2,
            Self::RotateUpsideDown => 3,
        }
    }

    pub fn from_raw(value: i32) -> Self {
        match value {
            1 => Self::RotateClockwise,
            2 => Self::RotateCounterClockwise,
            3 => Self::RotateUpsideDown,
            _ => Self::RegularPosition,
        }
    }
}

/// Port of the parts of `Plasma::Applet` that `FolioWidget` uses.
pub trait Applet {
    fn id(&self) -> i32;
    fn destroy(&self);
}

/// Port of `PlasmaQuick::AppletQuickItem`.
///
/// NOTE(port): `AppletQuickItem` is a Qt Quick item owned by the applet; the homescreen only observes
/// its identity (it re-emits `visualAppletChanged` when it changes), so the port keeps the id of the
/// applet the visual item was created for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppletQuickItem {
    applet_id: i32,
}

impl AppletQuickItem {
    pub const fn new(applet_id: i32) -> Self {
        Self { applet_id }
    }

    pub const fn applet_id(&self) -> i32 {
        self.applet_id
    }

    /// Port of the static `PlasmaQuick::AppletQuickItem::itemForApplet(applet)`.
    pub fn item_for_applet<A: Applet + ?Sized>(applet: &A) -> Option<Self> {
        Some(Self::new(applet.id()))
    }
}

/// Port of the single `WidgetsManager` query used by `FolioWidget`'s constructor
/// (`homeScreen->widgetsManager()->getWidget(id)`).
pub trait WidgetsManagerLookup {
    fn get_widget(&self, id: i32) -> Option<Arc<dyn Applet>>;
}

type VoidHandler = Box<dyn FnMut()>;
type OffsetHandler = Box<dyn FnMut(i32, i32)>;

/// Reads an integer out of a `QJsonObject`, mirroring `QJsonValue::toInt()` (which yields `0` for
/// missing or non-numeric values).
fn json_int(obj: &Value, key: &str) -> i32 {
    match obj.get(key) {
        Some(Value::Number(number)) => number
            .as_i64()
            .map(|value| value as i32)
            .or_else(|| number.as_f64().map(|value| value as i32))
            .unwrap_or(0),
        _ => 0,
    }
}

/// @short Object that represents a widget on the homescreen.
pub struct FolioWidget {
    // NOTE(port): `m_homeScreen` is not stored; the only value taken from it is the page
    // orientation, which is pushed in through `set_page_orientation()` (the port of the
    // `HomeScreenState::pageOrientationChanged` connection).
    page_orientation: PageOrientation,

    id: i32,
    real_grid_width: i32,
    real_grid_height: i32,

    applet: Option<Arc<dyn Applet>>,
    quick_applet: Option<AppletQuickItem>,

    id_changed_handlers: Vec<VoidHandler>,
    applet_changed_handlers: Vec<VoidHandler>,
    visual_applet_changed_handlers: Vec<VoidHandler>,
    grid_width_changed_handlers: Vec<VoidHandler>,
    grid_height_changed_handlers: Vec<VoidHandler>,
    save_requested_handlers: Vec<VoidHandler>,
    real_top_left_position_changed_handlers: Vec<OffsetHandler>,
}

impl FolioWidget {
    /// `FolioWidget(HomeScreen *homeScreen, int id, int gridWidth, int gridHeight, QObject *parent)`
    ///
    /// Looks up the applet of `id` through the widgets manager (`getWidget(id)`) and adopts it.
    pub fn from_id(
        widgets_manager: Option<&dyn WidgetsManagerLookup>,
        id: i32,
        real_grid_width: i32,
        real_grid_height: i32,
    ) -> Self {
        let mut widget = Self {
            page_orientation: PageOrientation::RegularPosition,
            id,
            real_grid_width,
            real_grid_height,
            applet: None,
            quick_applet: None,
            id_changed_handlers: Vec::new(),
            applet_changed_handlers: Vec::new(),
            visual_applet_changed_handlers: Vec::new(),
            grid_width_changed_handlers: Vec::new(),
            grid_height_changed_handlers: Vec::new(),
            save_requested_handlers: Vec::new(),
            real_top_left_position_changed_handlers: Vec::new(),
        };

        let applet = widgets_manager.and_then(|manager| manager.get_widget(id));
        if let Some(applet) = applet {
            widget.set_applet(Some(applet));
        }
        widget
    }

    /// `FolioWidget(HomeScreen *homeScreen, Plasma::Applet *applet, int gridWidth, int gridHeight, QObject *parent)`
    pub fn from_applet(
        applet: Option<Arc<dyn Applet>>,
        real_grid_width: i32,
        real_grid_height: i32,
    ) -> Self {
        let mut widget = Self {
            page_orientation: PageOrientation::RegularPosition,
            id: applet.as_ref().map(|applet| applet.id()).unwrap_or(-1),
            real_grid_width,
            real_grid_height,
            applet: None,
            quick_applet: None,
            id_changed_handlers: Vec::new(),
            applet_changed_handlers: Vec::new(),
            visual_applet_changed_handlers: Vec::new(),
            grid_width_changed_handlers: Vec::new(),
            grid_height_changed_handlers: Vec::new(),
            save_requested_handlers: Vec::new(),
            real_top_left_position_changed_handlers: Vec::new(),
        };

        widget.set_applet(applet);
        widget
    }

    /// `static FolioWidget::Ptr FolioWidget::fromJson(QJsonObject &obj, HomeScreen *homeScreen)`
    pub fn from_json(obj: &Value, widgets_manager: Option<&dyn WidgetsManagerLookup>) -> Self {
        let id = json_int(obj, "id");
        let grid_width = json_int(obj, "gridWidth");
        let grid_height = json_int(obj, "gridHeight");
        Self::from_id(widgets_manager, id, grid_width, grid_height)
    }

    /// `QJsonObject FolioWidget::toJson() const`
    pub fn to_json(&self) -> Value {
        let mut obj = Map::new();
        obj.insert("type".to_string(), Value::String("widget".to_string()));
        obj.insert("id".to_string(), Value::from(self.id));
        obj.insert("gridWidth".to_string(), Value::from(self.real_grid_width));
        obj.insert("gridHeight".to_string(), Value::from(self.real_grid_height));
        Value::Object(obj)
    }

    pub fn id(&self) -> i32 {
        self.id
    }

    /// The current page orientation used to resolve [`Self::grid_width`] /
    /// [`Self::grid_height`].
    pub fn page_orientation(&self) -> PageOrientation {
        self.page_orientation
    }

    /// Port of the `HomeScreenState::pageOrientationChanged` connection made in
    /// `FolioWidget::init()`.
    pub fn set_page_orientation(&mut self, page_orientation: PageOrientation) {
        self.page_orientation = page_orientation;
        self.emit_grid_width_changed();
        self.emit_grid_height_changed();
    }

    /// Port of the `WidgetsManager::widgetAdded` connection made in `FolioWidget::init()`.
    pub fn widget_added(&mut self, applet: &Arc<dyn Applet>) {
        if applet.id() == self.id {
            self.set_applet(Some(Arc::clone(applet)));
        }
    }

    /// Port of the `WidgetsManager::widgetRemoved` connection made in `FolioWidget::init()`.
    pub fn widget_removed(&mut self, applet: &Arc<dyn Applet>) {
        if applet.id() == self.id {
            self.set_applet(None);
        }
    }

    pub fn grid_width(&self) -> i32 {
        match self.page_orientation {
            PageOrientation::RegularPosition => self.real_grid_width,
            PageOrientation::RotateClockwise => self.real_grid_height,
            PageOrientation::RotateCounterClockwise => self.real_grid_height,
            PageOrientation::RotateUpsideDown => self.real_grid_width,
        }
    }

    pub fn set_grid_width(&mut self, grid_width: i32) {
        match self.page_orientation {
            PageOrientation::RegularPosition => {
                self.set_real_grid_width(grid_width);
            }
            PageOrientation::RotateClockwise => {
                let old_grid_height = self.real_grid_height;
                self.set_real_grid_height(grid_width);
                self.emit_real_top_left_position_changed(old_grid_height - grid_width, 0);
            }
            PageOrientation::RotateCounterClockwise => {
                self.set_real_grid_height(grid_width);
            }
            PageOrientation::RotateUpsideDown => {
                let old_grid_width = self.real_grid_width;
                self.set_real_grid_width(grid_width);
                self.emit_real_top_left_position_changed(0, old_grid_width - grid_width);
            }
        }
    }

    pub fn grid_height(&self) -> i32 {
        match self.page_orientation {
            PageOrientation::RegularPosition => self.real_grid_height,
            PageOrientation::RotateClockwise => self.real_grid_width,
            PageOrientation::RotateCounterClockwise => self.real_grid_width,
            PageOrientation::RotateUpsideDown => self.real_grid_height,
        }
    }

    pub fn set_grid_height(&mut self, grid_height: i32) {
        match self.page_orientation {
            PageOrientation::RegularPosition => {
                self.set_real_grid_height(grid_height);
            }
            PageOrientation::RotateClockwise => {
                self.set_real_grid_width(grid_height);
            }
            PageOrientation::RotateCounterClockwise => {
                let old_grid_width = self.real_grid_width;
                self.set_real_grid_width(grid_height);
                self.emit_real_top_left_position_changed(0, old_grid_width - grid_height);
            }
            PageOrientation::RotateUpsideDown => {
                let old_grid_height = self.real_grid_height;
                self.set_real_grid_height(grid_height);
                self.emit_real_top_left_position_changed(old_grid_height - grid_height, 0);
            }
        }
    }

    pub fn real_grid_width(&self) -> i32 {
        self.real_grid_width
    }

    pub fn set_real_grid_width(&mut self, grid_width: i32) {
        if self.real_grid_width != grid_width {
            self.real_grid_width = grid_width;

            // emit both because realGridWidth could be either gridWidth or gridHeight
            self.emit_grid_width_changed();
            self.emit_grid_height_changed();

            self.emit_save_requested();
        }
    }

    pub fn real_grid_height(&self) -> i32 {
        self.real_grid_height
    }

    pub fn set_real_grid_height(&mut self, grid_height: i32) {
        if self.real_grid_height != grid_height {
            self.real_grid_height = grid_height;

            // emit both because realGridHeight could be either gridWidth or gridHeight
            self.emit_grid_width_changed();
            self.emit_grid_height_changed();

            self.emit_save_requested();
        }
    }

    /// Takes in the stored position of the widget (top left when in portrait orientation) and
    /// returns the position of the widget corner on a page grid, factoring in the current page
    /// orientation.
    pub fn top_left_corner(&self, row: i32, column: i32) -> GridPosition {
        match self.page_orientation {
            PageOrientation::RegularPosition => GridPosition::new(row, column),
            PageOrientation::RotateClockwise => {
                GridPosition::new(row, column - self.grid_width() + 1)
            }
            PageOrientation::RotateCounterClockwise => {
                GridPosition::new(row - self.grid_height() + 1, column)
            }
            PageOrientation::RotateUpsideDown => {
                GridPosition::new(row - self.grid_height() + 1, column - self.grid_width() + 1)
            }
        }
    }

    /// Query whether `(row, column)` is inside this widget, if it was at position
    /// `(widget_row, widget_column)`.
    pub fn is_in_bounds(&self, widget_row: i32, widget_column: i32, row: i32, column: i32) -> bool {
        (row >= widget_row)
            && (row <= widget_row + self.grid_height() - 1)
            && (column >= widget_column)
            && (column <= widget_column + self.grid_width() - 1)
    }

    pub fn overlaps_widget(
        &self,
        widget_row: i32,
        widget_column: i32,
        other_widget: Option<&FolioWidget>,
        other_widget_row: i32,
        other_widget_column: i32,
    ) -> bool {
        let other_widget = match other_widget {
            Some(other_widget) => other_widget,
            None => return false,
        };

        // property: if they overlap, then at least one corner of one widget is in the other widget
        let widget_max_row = widget_row + self.grid_height() - 1;
        let widget_max_column = widget_column + self.grid_width() - 1;
        let other_widget_max_row = other_widget_row + other_widget.grid_height() - 1;
        let other_widget_max_column = other_widget_column + other_widget.grid_width() - 1;

        self.is_in_bounds(
            widget_row,
            widget_column,
            other_widget_row,
            other_widget_column,
        ) || self.is_in_bounds(
            widget_row,
            widget_column,
            other_widget_max_row,
            other_widget_column,
        ) || self.is_in_bounds(
            widget_row,
            widget_column,
            other_widget_row,
            other_widget_max_column,
        ) || self.is_in_bounds(
            widget_row,
            widget_column,
            other_widget_max_row,
            other_widget_max_column,
        ) || other_widget.is_in_bounds(
            other_widget_row,
            other_widget_column,
            widget_row,
            widget_column,
        ) || other_widget.is_in_bounds(
            other_widget_row,
            other_widget_column,
            widget_max_row,
            widget_column,
        ) || other_widget.is_in_bounds(
            other_widget_row,
            other_widget_column,
            widget_row,
            widget_max_column,
        ) || other_widget.is_in_bounds(
            other_widget_row,
            other_widget_column,
            widget_max_row,
            widget_max_column,
        )
    }

    pub fn applet(&self) -> Option<&Arc<dyn Applet>> {
        self.applet.as_ref()
    }

    pub fn set_applet(&mut self, applet: Option<Arc<dyn Applet>>) {
        let id = applet.as_ref().map(|applet| applet.id()).unwrap_or(-1);
        let quick_applet = applet
            .as_ref()
            .and_then(|applet| AppletQuickItem::item_for_applet(applet.as_ref()));

        self.applet = applet;
        self.emit_applet_changed();

        if self.id != id {
            self.id = id;
            self.emit_id_changed();

            // ensure the id is saved
            self.emit_save_requested();
        }

        self.set_visual_applet(quick_applet);
    }

    pub fn visual_applet(&self) -> Option<AppletQuickItem> {
        self.quick_applet
    }

    /// `Q_INVOKABLE void destroyApplet()`
    pub fn destroy_applet(&self) {
        if let Some(applet) = &self.applet {
            applet.destroy();
        }
    }

    fn set_visual_applet(&mut self, quick_applet: Option<AppletQuickItem>) {
        self.quick_applet = quick_applet;
        self.emit_visual_applet_changed();
    }

    // --- signal (handler) registration -------------------------------------------------------

    pub fn on_id_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.id_changed_handlers.push(Box::new(handler));
    }

    pub fn on_applet_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.applet_changed_handlers.push(Box::new(handler));
    }

    pub fn on_visual_applet_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.visual_applet_changed_handlers.push(Box::new(handler));
    }

    pub fn on_grid_width_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.grid_width_changed_handlers.push(Box::new(handler));
    }

    pub fn on_grid_height_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.grid_height_changed_handlers.push(Box::new(handler));
    }

    pub fn on_save_requested<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.save_requested_handlers.push(Box::new(handler));
    }

    /// When we resize while the screen is rotated, the stored top left position changes, so we need
    /// to notify the model (`offsetRows`, `offsetColumns`).
    pub fn on_real_top_left_position_changed<F>(&mut self, handler: F)
    where
        F: FnMut(i32, i32) + 'static,
    {
        self.real_top_left_position_changed_handlers
            .push(Box::new(handler));
    }

    // --- signal emission --------------------------------------------------------------------

    fn emit_id_changed(&mut self) {
        for handler in &mut self.id_changed_handlers {
            handler();
        }
    }

    fn emit_applet_changed(&mut self) {
        for handler in &mut self.applet_changed_handlers {
            handler();
        }
    }

    fn emit_visual_applet_changed(&mut self) {
        for handler in &mut self.visual_applet_changed_handlers {
            handler();
        }
    }

    fn emit_grid_width_changed(&mut self) {
        for handler in &mut self.grid_width_changed_handlers {
            handler();
        }
    }

    fn emit_grid_height_changed(&mut self) {
        for handler in &mut self.grid_height_changed_handlers {
            handler();
        }
    }

    fn emit_save_requested(&mut self) {
        for handler in &mut self.save_requested_handlers {
            handler();
        }
    }

    fn emit_real_top_left_position_changed(&mut self, offset_rows: i32, offset_columns: i32) {
        for handler in &mut self.real_top_left_position_changed_handlers {
            handler(offset_rows, offset_columns);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct TestApplet {
        id: i32,
        destroyed: Arc<Mutex<bool>>,
    }

    impl Applet for TestApplet {
        fn id(&self) -> i32 {
            self.id
        }

        fn destroy(&self) {
            *self.destroyed.lock().unwrap() = true;
        }
    }

    struct TestWidgetsManager {
        applets: Vec<Arc<dyn Applet>>,
    }

    impl WidgetsManagerLookup for TestWidgetsManager {
        fn get_widget(&self, id: i32) -> Option<Arc<dyn Applet>> {
            self.applets
                .iter()
                .find(|applet| applet.id() == id)
                .map(Arc::clone)
        }
    }

    fn applet(id: i32) -> Arc<dyn Applet> {
        Arc::new(TestApplet {
            id,
            destroyed: Arc::new(Mutex::new(false)),
        })
    }

    #[test]
    fn grid_size_follows_page_orientation() {
        let mut widget = FolioWidget::from_applet(Some(applet(7)), 3, 2);
        assert_eq!(widget.id(), 7);
        assert_eq!(widget.real_grid_width(), 3);
        assert_eq!(widget.real_grid_height(), 2);

        assert_eq!(widget.grid_width(), 3);
        assert_eq!(widget.grid_height(), 2);

        widget.set_page_orientation(PageOrientation::RotateClockwise);
        assert_eq!(widget.grid_width(), 2);
        assert_eq!(widget.grid_height(), 3);

        widget.set_page_orientation(PageOrientation::RotateCounterClockwise);
        assert_eq!(widget.grid_width(), 2);
        assert_eq!(widget.grid_height(), 3);

        widget.set_page_orientation(PageOrientation::RotateUpsideDown);
        assert_eq!(widget.grid_width(), 3);
        assert_eq!(widget.grid_height(), 2);
    }

    #[test]
    fn set_grid_width_emits_offset_when_rotated_clockwise() {
        let mut widget = FolioWidget::from_applet(Some(applet(1)), 2, 3);
        widget.set_page_orientation(PageOrientation::RotateClockwise);

        let offsets = Arc::new(Mutex::new(Vec::new()));
        let offsets_clone = Arc::clone(&offsets);
        widget.on_real_top_left_position_changed(move |rows, columns| {
            offsets_clone.lock().unwrap().push((rows, columns));
        });

        widget.set_grid_width(5);

        assert_eq!(widget.real_grid_height(), 5);
        assert_eq!(widget.real_grid_width(), 2);
        assert_eq!(*offsets.lock().unwrap(), vec![(3 - 5, 0)]);
    }

    #[test]
    fn set_real_grid_size_emits_both_grid_signals_and_save_requested() {
        let mut widget = FolioWidget::from_applet(Some(applet(1)), 1, 1);

        let counter = Arc::new(Mutex::new(0));
        let width_counter = Arc::clone(&counter);
        widget.on_grid_width_changed(move || *width_counter.lock().unwrap() += 1);
        let height_counter = Arc::clone(&counter);
        widget.on_grid_height_changed(move || *height_counter.lock().unwrap() += 1);
        let save_counter = Arc::clone(&counter);
        widget.on_save_requested(move || *save_counter.lock().unwrap() += 1);

        widget.set_real_grid_width(2);
        assert_eq!(*counter.lock().unwrap(), 3);

        // unchanged values do not emit anything
        widget.set_real_grid_width(2);
        assert_eq!(*counter.lock().unwrap(), 3);

        widget.set_real_grid_height(2);
        assert_eq!(*counter.lock().unwrap(), 6);
    }

    #[test]
    fn top_left_corner_is_rotated() {
        let mut widget = FolioWidget::from_applet(Some(applet(1)), 2, 3);

        assert_eq!(widget.top_left_corner(4, 5), GridPosition::new(4, 5));

        widget.set_page_orientation(PageOrientation::RotateClockwise);
        assert_eq!(
            widget.top_left_corner(4, 5),
            GridPosition::new(4, 5 - 3 + 1)
        );

        widget.set_page_orientation(PageOrientation::RotateCounterClockwise);
        assert_eq!(
            widget.top_left_corner(4, 5),
            GridPosition::new(4 - 2 + 1, 5)
        );

        widget.set_page_orientation(PageOrientation::RotateUpsideDown);
        assert_eq!(
            widget.top_left_corner(4, 5),
            GridPosition::new(4 - 3 + 1, 5 - 2 + 1)
        );
    }

    #[test]
    fn bounds_and_overlap() {
        let widget = FolioWidget::from_applet(Some(applet(1)), 2, 3);

        assert!(widget.is_in_bounds(0, 0, 0, 0));
        assert!(widget.is_in_bounds(0, 0, 2, 1));
        assert!(!widget.is_in_bounds(0, 0, 3, 0));
        assert!(!widget.is_in_bounds(0, 0, 0, 2));

        let other = FolioWidget::from_applet(Some(applet(2)), 2, 3);
        // same cell
        assert!(widget.overlaps_widget(0, 0, Some(&other), 0, 0));
        // diagonally adjacent
        assert!(!widget.overlaps_widget(0, 0, Some(&other), 3, 2));
        // one cell of overlap
        assert!(widget.overlaps_widget(0, 0, Some(&other), 2, 1));
        // no other widget
        assert!(!widget.overlaps_widget(0, 0, None, 0, 0));
    }

    #[test]
    fn json_round_trip() {
        let widget = FolioWidget::from_applet(Some(applet(42)), 4, 2);
        let json = widget.to_json();

        assert_eq!(json["type"], Value::String("widget".to_string()));
        assert_eq!(json["id"], Value::from(42));
        assert_eq!(json["gridWidth"], Value::from(4));
        assert_eq!(json["gridHeight"], Value::from(2));

        let manager = TestWidgetsManager {
            applets: vec![applet(42)],
        };
        let restored = FolioWidget::from_json(&json, Some(&manager));
        assert_eq!(restored.id(), 42);
        assert_eq!(restored.real_grid_width(), 4);
        assert_eq!(restored.real_grid_height(), 2);
        assert!(restored.applet().is_some());

        // missing keys fall back to 0 like QJsonValue::toInt()
        let empty = FolioWidget::from_json(&Value::Object(Map::new()), None);
        assert_eq!(empty.id(), 0);
        assert_eq!(empty.real_grid_width(), 0);
        assert_eq!(empty.real_grid_height(), 0);
    }

    #[test]
    fn widget_added_and_removed_update_the_applet() {
        let mut widget = FolioWidget::from_id(None, 5, 1, 1);
        assert!(widget.applet().is_none());

        let added = applet(5);
        widget.widget_added(&added);
        assert_eq!(widget.id(), 5);
        assert_eq!(widget.applet().map(|applet| applet.id()), Some(5));
        assert_eq!(widget.visual_applet().map(|item| item.applet_id()), Some(5));

        // a different widget id is ignored
        widget.widget_added(&applet(6));
        assert_eq!(widget.id(), 5);

        widget.widget_removed(&added);
        assert!(widget.applet().is_none());
        assert_eq!(widget.visual_applet(), None);
        assert_eq!(widget.id(), -1);
    }

    #[test]
    fn destroy_applet_forwarded() {
        let destroyed = Arc::new(Mutex::new(false));
        let test_applet = Arc::new(TestApplet {
            id: 9,
            destroyed: Arc::clone(&destroyed),
        });
        let widget = FolioWidget::from_applet(Some(test_applet), 1, 1);
        widget.destroy_applet();
        assert!(*destroyed.lock().unwrap());
    }
}
