// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2023 Devin Lin &lt;devin@kde.org&gt;
// SPDX-License-Identifier: GPL-2.0-or-later

//! Folio homescreen state and swipe handling.
//!
//! `advance_animations` is intended to be called by the host event loop; the
//! source uses 400 ms Qt property animations with the easing curves below.

pub const APP_DRAWER_OPEN_DIST: f64 = 300.0;
pub const SEARCH_WIDGET_OPEN_DIST: f64 = 300.0;
pub const DETERMINE_SWIPE_THRESHOLD: f64 = 10.0;
pub const VERTICAL_FAVOURITES_BAR_THRESHOLD: f64 = 400.0;
const ANIMATION_DURATION_MS: f64 = 400.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(i32)]
pub enum SwipeState {
    #[default]
    None,
    DeterminingSwipeType,
    SwipingPages,
    SwipingOpenAppDrawer,
    SwipingCloseAppDrawer,
    SwipingAppDrawerGrid,
    SwipingAppDrawerPage,
    SwipingOpenSearchWidget,
    SwipingCloseSearchWidget,
    SwipingFolderPages,
    AwaitingDraggingDelegate,
    DraggingDelegate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(i32)]
pub enum ViewState {
    SearchWidgetView,
    #[default]
    PageView,
    AppDrawerView,
    FolderView,
    SettingsView,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(i32)]
pub enum FavouritesBarLocation {
    #[default]
    Bottom,
    Left,
    Right,
}

// `FolioWidget` owns the canonical page-orientation enum; re-export it here so
// `HomeScreenState` and its consumers share one type instead of two look-alikes.
pub use crate::containments_homescreens_folio_foliowidget::PageOrientation;

#[derive(Debug, Clone, PartialEq)]
pub enum StateEvent {
    SwipeStateChanged,
    ViewStateChanged,
    ViewWidthChanged,
    ViewHeightChanged,
    ViewTopPaddingChanged,
    ViewBottomPaddingChanged,
    ViewLeftPaddingChanged,
    ViewRightPaddingChanged,
    PageOrientationChanged,
    FavouritesBarLocationChanged,
    PageRowsChanged,
    PageColumnsChanged,
    PageViewXChanged,
    PageWidthChanged,
    PageHeightChanged,
    PageContentWidthChanged,
    PageContentHeightChanged,
    FavouritesBarWidthChanged,
    FavouritesBarHeightChanged,
    FavouritesBarDistanceFromEdgeChanged,
    PageCellWidthChanged,
    PageCellHeightChanged,
    PageDelegateLabelHeightChanged,
    PageDelegateLabelSpacingChanged,
    FolderViewXChanged,
    FolderPageWidthChanged,
    FolderPageHeightChanged,
    FolderPageContentWidthChanged,
    FolderPageContentHeightChanged,
    FolderOpenProgressChanged,
    FolderGridLengthChanged,
    CurrentFolderChanged,
    SettingsOpenProgressChanged,
    AppDrawerOpenProgressChanged,
    AppDrawerYChanged,
    AppDrawerPageXChanged,
    AppDrawerPageWidthChanged,
    AppDrawerPageCountChanged,
    AppDrawerClosed,
    AppDrawerOpened,
    SearchWidgetOpenProgressChanged,
    SearchWidgetYChanged,
    DelegateDragXChanged,
    DelegateDragYChanged,
    DelegateDragStarted,
    DelegateDragDropped,
    DelegateDragCancelled,
    DelegateDragFromPageStarted(i32, i32, i32),
    DelegateDragFromFavouritesStarted(i32),
    DelegateDragFromAppDrawerStarted(String),
    DelegateDragFromFolderStarted(usize),
    DelegateDragFromWidgetListStarted(String),
    PageNumChanged,
    FolderPageNumChanged,
    AppDrawerPageNumChanged,
    IsDraggingDelegateChanged,
    LeftCurrentFolder,
    FolderAboutToOpen(f64, f64),
    AppDrawerGridYChanged(f64),
    AppDrawerGridFlickRequested,
}

#[derive(Debug, Clone, Copy)]
enum Curve {
    OutCubic,
    OutExpo,
    InOutExpo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Property {
    AppDrawerY,
    SearchWidgetY,
    PageViewX,
    AppDrawerPageX,
    FolderOpenProgress,
    FolderViewX,
    SettingsOpenProgress,
}

#[derive(Debug, Clone, Copy)]
struct Animation {
    property: Property,
    from: f64,
    to: f64,
    elapsed_ms: f64,
    duration_ms: f64,
    curve: Curve,
}

impl Animation {
    fn value(self) -> f64 {
        let t = (self.elapsed_ms / self.duration_ms).clamp(0.0, 1.0);
        let eased = match self.curve {
            Curve::OutCubic => 1.0 - (1.0 - t).powi(3),
            Curve::OutExpo => {
                if t >= 1.0 {
                    1.0
                } else {
                    1.0 - 2.0_f64.powf(-10.0 * t)
                }
            }
            Curve::InOutExpo => {
                if t <= 0.0 {
                    0.0
                } else if t >= 1.0 {
                    1.0
                } else if t < 0.5 {
                    2.0_f64.powf(20.0 * t - 10.0) / 2.0
                } else {
                    (2.0 - 2.0_f64.powf(-20.0 * t + 10.0)) / 2.0
                }
            }
        };
        self.from + (self.to - self.from) * eased
    }

    fn finished(self) -> bool {
        self.elapsed_ms >= self.duration_ms
    }
}

/// Folio's homescreen state machine. The page and folder counts can be updated
/// by the corresponding model owners as their models change.
pub struct HomeScreenState {
    initialized: bool,
    swipe_state: SwipeState,
    view_state: ViewState,
    view_width: f64,
    view_height: f64,
    view_top_padding: f64,
    view_bottom_padding: f64,
    view_left_padding: f64,
    view_right_padding: f64,
    page_orientation: PageOrientation,
    page_rows: i32,
    page_columns: i32,
    page_count: i32,
    page_view_x: f64,
    page_width: f64,
    page_height: f64,
    page_content_width: f64,
    page_content_height: f64,
    favourites_bar_width: f64,
    favourites_bar_height: f64,
    favourites_bar_distance_from_edge: f64,
    page_cell_width: f64,
    page_cell_height: f64,
    page_delegate_label_height: f64,
    page_delegate_label_spacing: f64,
    folder_view_x: f64,
    folder_page_width: f64,
    folder_page_height: f64,
    folder_page_content_width: f64,
    folder_page_content_height: f64,
    folder_page_count: i32,
    folder_open_progress: f64,
    folder_grid_length: i32,
    settings_open_progress: f64,
    app_drawer_open_progress: f64,
    app_drawer_y: f64,
    app_drawer_page_x: f64,
    app_drawer_page_width: f64,
    app_drawer_page_count: i32,
    search_widget_open_progress: f64,
    search_widget_y: f64,
    delegate_drag_x: f64,
    delegate_drag_y: f64,
    delegate_drag_pointer_offset_x: f64,
    delegate_drag_pointer_offset_y: f64,
    drag_drop_active: bool,
    page_num: i32,
    folder_page_num: i32,
    app_drawer_page_num: i32,
    moving_up: bool,
    moving_right: bool,
    animations: Vec<Animation>,
    events: Vec<StateEvent>,
    page_orientation_changed_handlers: Vec<Box<dyn FnMut()>>,
}

impl Default for HomeScreenState {
    fn default() -> Self {
        Self::new()
    }
}

impl HomeScreenState {
    pub fn new() -> Self {
        Self {
            initialized: false,
            swipe_state: SwipeState::None,
            view_state: ViewState::PageView,
            view_width: 0.0,
            view_height: 0.0,
            view_top_padding: 0.0,
            view_bottom_padding: 0.0,
            view_left_padding: 0.0,
            view_right_padding: 0.0,
            page_orientation: PageOrientation::RegularPosition,
            page_rows: 0,
            page_columns: 0,
            page_count: 0,
            page_view_x: 0.0,
            page_width: 0.0,
            page_height: 0.0,
            page_content_width: 0.0,
            page_content_height: 0.0,
            favourites_bar_width: 0.0,
            favourites_bar_height: 0.0,
            favourites_bar_distance_from_edge: 0.0,
            page_cell_width: 0.0,
            page_cell_height: 0.0,
            page_delegate_label_height: 0.0,
            page_delegate_label_spacing: 0.0,
            folder_view_x: 0.0,
            folder_page_width: 0.0,
            folder_page_height: 0.0,
            folder_page_content_width: 0.0,
            folder_page_content_height: 0.0,
            folder_page_count: 0,
            folder_open_progress: 0.0,
            folder_grid_length: 0,
            settings_open_progress: 0.0,
            app_drawer_open_progress: 0.0,
            app_drawer_y: APP_DRAWER_OPEN_DIST,
            app_drawer_page_x: 0.0,
            app_drawer_page_width: 0.0,
            app_drawer_page_count: 1,
            search_widget_open_progress: 0.0,
            search_widget_y: SEARCH_WIDGET_OPEN_DIST,
            delegate_drag_x: 0.0,
            delegate_drag_y: 0.0,
            delegate_drag_pointer_offset_x: 0.0,
            delegate_drag_pointer_offset_y: 0.0,
            drag_drop_active: false,
            page_num: 0,
            folder_page_num: 0,
            app_drawer_page_num: 0,
            moving_up: false,
            moving_right: false,
            animations: Vec::new(),
            events: Vec::new(),
            page_orientation_changed_handlers: Vec::new(),
        }
    }

    /// Registers a listener for the `pageOrientationChanged` signal.
    pub fn on_page_orientation_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.page_orientation_changed_handlers
            .push(Box::new(handler));
    }

    pub fn init(&mut self) {
        self.initialized = true;
    }
    pub fn is_initialized(&self) -> bool {
        self.initialized
    }
    pub fn take_events(&mut self) -> Vec<StateEvent> {
        std::mem::take(&mut self.events)
    }
    fn emit(&mut self, event: StateEvent) {
        self.events.push(event);
    }
    fn set_view_state(&mut self, value: ViewState) {
        if value != self.view_state {
            self.view_state = value;
            self.emit(StateEvent::ViewStateChanged);
        }
    }
    fn set_swipe_state(&mut self, value: SwipeState) {
        if value != self.swipe_state {
            self.swipe_state = value;
            self.emit(StateEvent::SwipeStateChanged);
            self.emit(StateEvent::IsDraggingDelegateChanged);
        }
    }

    pub fn swipe_state(&self) -> SwipeState {
        self.swipe_state
    }
    pub fn view_state(&self) -> ViewState {
        self.view_state
    }
    pub fn page_orientation(&self) -> PageOrientation {
        self.page_orientation
    }
    pub fn page_rows(&self) -> i32 {
        self.page_rows
    }
    pub fn page_columns(&self) -> i32 {
        self.page_columns
    }
    pub fn page_view_x(&self) -> f64 {
        self.page_view_x
    }
    pub fn page_width(&self) -> f64 {
        self.page_width
    }
    pub fn page_height(&self) -> f64 {
        self.page_height
    }
    pub fn page_content_width(&self) -> f64 {
        self.page_content_width
    }
    pub fn page_content_height(&self) -> f64 {
        self.page_content_height
    }
    pub fn page_cell_width(&self) -> f64 {
        self.page_cell_width
    }
    pub fn page_cell_height(&self) -> f64 {
        self.page_cell_height
    }
    pub fn folder_view_x(&self) -> f64 {
        self.folder_view_x
    }
    pub fn folder_page_width(&self) -> f64 {
        self.folder_page_width
    }
    pub fn folder_page_height(&self) -> f64 {
        self.folder_page_height
    }
    pub fn folder_page_content_width(&self) -> f64 {
        self.folder_page_content_width
    }
    pub fn folder_page_content_height(&self) -> f64 {
        self.folder_page_content_height
    }
    pub fn folder_open_progress(&self) -> f64 {
        self.folder_open_progress
    }
    pub fn folder_grid_length(&self) -> i32 {
        self.folder_grid_length
    }
    pub fn settings_open_progress(&self) -> f64 {
        self.settings_open_progress
    }
    pub fn app_drawer_open_progress(&self) -> f64 {
        self.app_drawer_open_progress
    }
    pub fn app_drawer_y(&self) -> f64 {
        self.app_drawer_y
    }
    pub fn app_drawer_page_x(&self) -> f64 {
        self.app_drawer_page_x
    }
    pub fn app_drawer_page_width(&self) -> f64 {
        self.app_drawer_page_width
    }
    pub fn app_drawer_page_count(&self) -> i32 {
        self.app_drawer_page_count
    }
    pub fn search_widget_open_progress(&self) -> f64 {
        self.search_widget_open_progress
    }
    pub fn search_widget_y(&self) -> f64 {
        self.search_widget_y
    }
    pub fn current_page(&self) -> i32 {
        self.page_num
    }
    pub fn current_folder_page(&self) -> i32 {
        self.folder_page_num
    }
    pub fn current_app_drawer_page(&self) -> i32 {
        self.app_drawer_page_num
    }
    pub fn delegate_drag_x(&self) -> f64 {
        self.delegate_drag_x
    }
    pub fn delegate_drag_y(&self) -> f64 {
        self.delegate_drag_y
    }
    pub fn is_dragging_delegate(&self) -> bool {
        self.drag_drop_active || self.swipe_state == SwipeState::DraggingDelegate
    }

    pub fn set_page_model_metrics(&mut self, rows: i32, columns: i32, page_count: i32) {
        self.page_rows = rows;
        self.page_columns = columns;
        self.page_count = page_count.max(0);
        self.calculate_page_cell_width();
        self.calculate_page_cell_height();
    }
    pub fn set_folder_page_count(&mut self, count: i32) {
        self.folder_page_count = count.max(0);
    }
    pub fn set_app_drawer_page_count(&mut self, count: i32) {
        if self.app_drawer_page_count != count {
            self.app_drawer_page_count = count;
            self.emit(StateEvent::AppDrawerPageCountChanged);
        }
    }

    pub fn set_view_width(&mut self, v: f64) {
        if self.view_width != v {
            self.view_width = v;
            self.emit(StateEvent::ViewWidthChanged);
            self.update_orientation();
            self.emit(StateEvent::FavouritesBarLocationChanged);
            self.calculate_folder_grid_length();
        }
    }
    pub fn set_view_height(&mut self, v: f64) {
        if self.view_height != v {
            self.view_height = v;
            self.emit(StateEvent::ViewHeightChanged);
            self.update_orientation();
            self.emit(StateEvent::FavouritesBarLocationChanged);
            self.calculate_folder_grid_length();
        }
    }
    fn update_orientation(&mut self) {
        let orientation = if self.view_width > self.view_height {
            PageOrientation::RotateCounterClockwise
        } else {
            PageOrientation::RegularPosition
        };
        if self.page_orientation != orientation {
            self.page_orientation = orientation;
            self.emit(StateEvent::PageOrientationChanged);
            self.emit(StateEvent::PageRowsChanged);
            self.emit(StateEvent::PageColumnsChanged);
            for handler in &mut self.page_orientation_changed_handlers {
                handler();
            }
        }
    }
    pub fn favourites_bar_location(&self) -> FavouritesBarLocation {
        if self.view_height < VERTICAL_FAVOURITES_BAR_THRESHOLD
            && self.view_width > self.view_height
        {
            FavouritesBarLocation::Right
        } else {
            FavouritesBarLocation::Bottom
        }
    }
    pub fn set_view_top_padding(&mut self, v: f64) {
        if self.view_top_padding != v {
            self.view_top_padding = v;
            self.emit(StateEvent::ViewTopPaddingChanged);
        }
    }
    pub fn set_view_bottom_padding(&mut self, v: f64) {
        if self.view_bottom_padding != v {
            self.view_bottom_padding = v;
            self.emit(StateEvent::ViewBottomPaddingChanged);
        }
    }
    pub fn set_view_left_padding(&mut self, v: f64) {
        if self.view_left_padding != v {
            self.view_left_padding = v;
            self.emit(StateEvent::ViewLeftPaddingChanged);
        }
    }
    pub fn set_view_right_padding(&mut self, v: f64) {
        if self.view_right_padding != v {
            self.view_right_padding = v;
            self.emit(StateEvent::ViewRightPaddingChanged);
        }
    }
    pub fn set_page_orientation(&mut self, v: PageOrientation) {
        if self.page_orientation != v {
            self.page_orientation = v;
            self.emit(StateEvent::PageOrientationChanged);
            self.emit(StateEvent::PageRowsChanged);
            self.emit(StateEvent::PageColumnsChanged);
            for handler in &mut self.page_orientation_changed_handlers {
                handler();
            }
        }
    }
    pub fn set_page_width(&mut self, v: f64) {
        if self.page_width != v {
            self.page_width = v;
            self.emit(StateEvent::PageWidthChanged);
            self.calculate_page_content_width();
            self.calculate_folder_grid_length();
            self.go_to_page(self.page_num, true);
            self.go_to_folder_page(self.folder_page_num, true);
        }
    }
    pub fn set_page_height(&mut self, v: f64) {
        if self.page_height != v {
            self.page_height = v;
            self.emit(StateEvent::PageHeightChanged);
            self.calculate_page_content_height();
            self.calculate_folder_grid_length();
        }
    }
    pub fn calculate_page_content_width(&mut self) {
        let v = (self.page_width * 0.95).round();
        if self.page_content_width != v {
            self.page_content_width = v;
            self.emit(StateEvent::PageContentWidthChanged);
            self.calculate_page_cell_width();
        }
    }
    pub fn calculate_page_content_height(&mut self) {
        let v = (self.page_height * 0.95).round();
        if self.page_content_height != v {
            self.page_content_height = v;
            self.emit(StateEvent::PageContentHeightChanged);
            self.calculate_page_cell_height();
        }
    }
    pub fn calculate_page_cell_width(&mut self) {
        let v = if self.page_columns == 0 {
            0.0
        } else {
            (self.page_content_width / f64::from(self.page_columns))
                .round()
                .max(0.0)
        };
        if self.page_cell_width != v {
            self.page_cell_width = v;
            self.emit(StateEvent::PageCellWidthChanged);
        }
    }
    pub fn calculate_page_cell_height(&mut self) {
        let v = if self.page_rows == 0 {
            0.0
        } else {
            (self.page_content_height / f64::from(self.page_rows)).round()
        };
        if self.page_cell_height != v {
            self.page_cell_height = v;
            self.emit(StateEvent::PageCellHeightChanged);
        }
    }
    pub fn set_favourites_bar_width(&mut self, v: f64) {
        if self.favourites_bar_width != v {
            self.favourites_bar_width = v;
            self.emit(StateEvent::FavouritesBarWidthChanged);
        }
    }
    pub fn set_favourites_bar_height(&mut self, v: f64) {
        if self.favourites_bar_height != v {
            self.favourites_bar_height = v;
            self.emit(StateEvent::FavouritesBarHeightChanged);
        }
    }
    pub fn set_favourites_bar_distance_from_edge(&mut self, v: f64) {
        if self.favourites_bar_distance_from_edge != v {
            self.favourites_bar_distance_from_edge = v;
            self.emit(StateEvent::FavouritesBarDistanceFromEdgeChanged);
        }
    }
    pub fn set_page_delegate_label_height(&mut self, v: f64) {
        if self.page_delegate_label_height != v {
            self.page_delegate_label_height = v;
            self.emit(StateEvent::PageDelegateLabelHeightChanged);
        }
    }
    pub fn set_page_delegate_label_spacing(&mut self, v: f64) {
        if self.page_delegate_label_spacing != v {
            self.page_delegate_label_spacing = v;
            self.emit(StateEvent::PageDelegateLabelSpacingChanged);
        }
    }
    pub fn set_folder_page_width(&mut self, v: f64) {
        if self.folder_page_width != v {
            self.folder_page_width = v;
            self.emit(StateEvent::FolderPageWidthChanged);
        }
    }
    pub fn set_folder_page_height(&mut self, v: f64) {
        if self.folder_page_height != v {
            self.folder_page_height = v;
            self.emit(StateEvent::FolderPageHeightChanged);
        }
    }
    pub fn set_folder_page_content_width(&mut self, v: f64) {
        if self.folder_page_content_width != v {
            self.folder_page_content_width = v;
            self.emit(StateEvent::FolderPageContentWidthChanged);
        }
    }
    pub fn set_folder_page_content_height(&mut self, v: f64) {
        if self.folder_page_content_height != v {
            self.folder_page_content_height = v;
            self.emit(StateEvent::FolderPageContentHeightChanged);
        }
    }

    fn set_page_view_x(&mut self, v: f64) {
        if self.page_view_x != v {
            self.page_view_x = v;
            self.emit(StateEvent::PageViewXChanged);
        }
    }
    fn set_folder_view_x(&mut self, v: f64) {
        if self.folder_view_x != v {
            self.folder_view_x = v;
            self.emit(StateEvent::FolderViewXChanged);
        }
    }
    fn set_app_drawer_page_x(&mut self, v: f64) {
        if self.app_drawer_page_x != v {
            self.app_drawer_page_x = v;
            self.emit(StateEvent::AppDrawerPageXChanged);
        }
    }
    fn set_delegate_drag_x(&mut self, v: f64) {
        self.delegate_drag_x = v;
        self.emit(StateEvent::DelegateDragXChanged);
    }
    fn set_delegate_drag_y(&mut self, v: f64) {
        self.delegate_drag_y = v;
        self.emit(StateEvent::DelegateDragYChanged);
    }
    fn set_app_drawer_y(&mut self, v: f64) {
        if self.app_drawer_y != v {
            self.app_drawer_y = v;
            self.emit(StateEvent::AppDrawerYChanged);
        }
        let p = 1.0 - v.clamp(0.0, APP_DRAWER_OPEN_DIST) / APP_DRAWER_OPEN_DIST;
        if self.app_drawer_open_progress != p {
            self.app_drawer_open_progress = p;
            self.emit(StateEvent::AppDrawerOpenProgressChanged);
        }
    }
    fn set_search_widget_y(&mut self, v: f64) {
        if self.search_widget_y != v {
            self.search_widget_y = v;
            self.emit(StateEvent::SearchWidgetYChanged);
        }
        let p = 1.0 - v.clamp(0.0, SEARCH_WIDGET_OPEN_DIST) / SEARCH_WIDGET_OPEN_DIST;
        if self.search_widget_open_progress != p {
            self.search_widget_open_progress = p;
            self.emit(StateEvent::SearchWidgetOpenProgressChanged);
        }
    }
    fn animate(&mut self, property: Property, from: f64, to: f64, curve: Curve) {
        self.animations.retain(|a| a.property != property);
        self.animations.push(Animation {
            property,
            from,
            to,
            elapsed_ms: 0.0,
            duration_ms: ANIMATION_DURATION_MS,
            curve,
        });
    }
    fn stop(&mut self, p: Property) {
        self.animations.retain(|a| a.property != p);
    }
    fn stop_app_drawer_animations(&mut self) {
        self.stop(Property::AppDrawerY);
    }
    fn stop_search_animations(&mut self) {
        self.stop(Property::SearchWidgetY);
    }

    pub fn advance_animations(&mut self, elapsed: std::time::Duration) {
        let delta = elapsed.as_secs_f64() * 1000.0;
        for a in &mut self.animations {
            a.elapsed_ms = (a.elapsed_ms + delta).min(a.duration_ms);
        }
        let updates: Vec<_> = self
            .animations
            .iter()
            .map(|a| (a.property, a.value(), a.finished()))
            .collect();
        for (p, v, _) in &updates {
            match p {
                Property::AppDrawerY => self.set_app_drawer_y(*v),
                Property::SearchWidgetY => self.set_search_widget_y(*v),
                Property::PageViewX => self.set_page_view_x(*v),
                Property::AppDrawerPageX => self.set_app_drawer_page_x(*v),
                Property::FolderOpenProgress => {
                    if self.folder_open_progress != *v {
                        self.folder_open_progress = *v;
                        self.emit(StateEvent::FolderOpenProgressChanged);
                    }
                }
                Property::FolderViewX => self.set_folder_view_x(*v),
                Property::SettingsOpenProgress => {
                    if self.settings_open_progress != *v {
                        self.settings_open_progress = *v;
                        self.emit(StateEvent::SettingsOpenProgressChanged);
                    }
                }
            }
        }
        for (p, _, finished) in updates {
            if !finished {
                continue;
            }
            self.animations.retain(|a| a.property != p);
            match p {
                Property::AppDrawerY if self.app_drawer_open_progress > 0.9 => {
                    self.set_view_state(ViewState::AppDrawerView);
                    self.emit(StateEvent::AppDrawerOpened);
                }
                Property::AppDrawerY if self.app_drawer_open_progress < 0.1 => {
                    if self.view_state == ViewState::AppDrawerView {
                        self.set_view_state(ViewState::PageView);
                    }
                    self.emit(StateEvent::AppDrawerClosed);
                }
                Property::SearchWidgetY if self.search_widget_y == 0.0 => {
                    self.set_view_state(ViewState::SearchWidgetView)
                }
                Property::SearchWidgetY if self.search_widget_y == SEARCH_WIDGET_OPEN_DIST => {
                    if self.view_state == ViewState::SearchWidgetView {
                        self.set_view_state(ViewState::PageView);
                    }
                }
                Property::FolderOpenProgress if self.folder_open_progress == 1.0 => {
                    self.set_view_state(ViewState::FolderView)
                }
                Property::FolderOpenProgress if self.folder_open_progress == 0.0 => {
                    if self.view_state == ViewState::FolderView {
                        self.set_view_state(ViewState::PageView);
                    }
                    self.set_folder_view_x(0.0);
                    self.folder_page_num = 0;
                    self.emit(StateEvent::FolderPageNumChanged);
                    self.emit(StateEvent::LeftCurrentFolder);
                }
                Property::SettingsOpenProgress if self.settings_open_progress == 1.0 => {
                    self.set_view_state(ViewState::SettingsView)
                }
                Property::SettingsOpenProgress if self.settings_open_progress == 0.0 => {
                    if self.view_state == ViewState::SettingsView {
                        self.set_view_state(ViewState::PageView);
                    }
                }
                _ => {}
            }
        }
    }

    pub fn open_app_drawer(&mut self) {
        self.close_search_widget();
        self.stop_app_drawer_animations();
        self.animate(
            Property::AppDrawerY,
            self.app_drawer_y,
            0.0,
            Curve::OutCubic,
        );
    }
    pub fn close_app_drawer(&mut self) {
        self.stop_app_drawer_animations();
        self.animate(
            Property::AppDrawerY,
            self.app_drawer_y,
            APP_DRAWER_OPEN_DIST,
            Curve::OutCubic,
        );
    }
    pub fn open_search_widget(&mut self) {
        self.close_app_drawer();
        self.stop_search_animations();
        self.animate(
            Property::SearchWidgetY,
            self.search_widget_y,
            0.0,
            Curve::OutExpo,
        );
    }
    pub fn close_search_widget(&mut self) {
        self.stop_search_animations();
        self.animate(
            Property::SearchWidgetY,
            self.search_widget_y,
            SEARCH_WIDGET_OPEN_DIST,
            Curve::OutExpo,
        );
    }
    pub fn open_settings_view(&mut self) {
        self.stop(Property::SettingsOpenProgress);
        self.animate(
            Property::SettingsOpenProgress,
            self.settings_open_progress,
            1.0,
            Curve::OutExpo,
        );
    }
    pub fn close_settings_view(&mut self) {
        self.stop(Property::SettingsOpenProgress);
        self.animate(
            Property::SettingsOpenProgress,
            self.settings_open_progress,
            0.0,
            Curve::InOutExpo,
        );
    }

    pub fn go_to_page(&mut self, mut page: i32, snap: bool) {
        page = page.max(0);
        if page >= self.page_count {
            page = (self.page_count - 1).max(0);
        }
        if self.page_num != page {
            self.page_num = page;
            self.emit(StateEvent::PageNumChanged);
        }
        let from = if snap {
            -f64::from(page) * self.page_width
        } else {
            self.page_view_x
        };
        self.animate(
            Property::PageViewX,
            from,
            -f64::from(page) * self.page_width,
            Curve::OutExpo,
        );
    }
    pub fn go_to_folder_page(&mut self, mut page: i32, snap: bool) {
        if self.folder_page_count < 0 {
            return;
        }
        page = page.max(0);
        if page >= self.folder_page_count {
            page = (self.folder_page_count - 1).max(0);
        }
        self.folder_page_num = page;
        self.emit(StateEvent::FolderPageNumChanged);
        let from = if snap {
            -f64::from(page) * self.folder_page_width
        } else {
            self.folder_view_x
        };
        self.animate(
            Property::FolderViewX,
            from,
            -f64::from(page) * self.folder_page_width,
            Curve::OutExpo,
        );
    }
    pub fn go_to_app_drawer_page(&mut self, mut page: i32, snap: bool) {
        page = page.max(0);
        if page >= self.app_drawer_page_count && self.app_drawer_page_count > 0 {
            page = (self.app_drawer_page_count - 1).max(0);
        }
        if page != self.app_drawer_page_num {
            self.app_drawer_page_num = page;
            self.emit(StateEvent::AppDrawerPageNumChanged);
        }
        let from = if snap {
            -f64::from(page) * self.app_drawer_page_width
        } else {
            self.app_drawer_page_x
        };
        self.animate(
            Property::AppDrawerPageX,
            from,
            -f64::from(page) * self.app_drawer_page_width,
            Curve::OutExpo,
        );
    }
    pub fn open_folder(&mut self, x: f64, y: f64) {
        self.stop(Property::FolderOpenProgress);
        self.animate(
            Property::FolderOpenProgress,
            self.folder_open_progress,
            1.0,
            Curve::OutExpo,
        );
        self.emit(StateEvent::FolderAboutToOpen(x, y));
    }
    pub fn close_folder(&mut self) {
        self.stop(Property::FolderOpenProgress);
        self.animate(
            Property::FolderOpenProgress,
            self.folder_open_progress,
            0.0,
            Curve::OutExpo,
        );
    }

    pub fn start_delegate_drag(&mut self, x: f64, y: f64, offset_x: f64, offset_y: f64) {
        self.set_delegate_drag_x(x);
        self.set_delegate_drag_y(y);
        self.delegate_drag_pointer_offset_x = offset_x;
        self.delegate_drag_pointer_offset_y = offset_y;
        self.swipe_ended();
        self.set_swipe_state(SwipeState::AwaitingDraggingDelegate);
    }
    pub fn start_delegate_page_drag(
        &mut self,
        x: f64,
        y: f64,
        ox: f64,
        oy: f64,
        page: i32,
        row: i32,
        column: i32,
    ) {
        self.start_delegate_drag(x, y, ox, oy);
        self.emit(StateEvent::DelegateDragFromPageStarted(page, row, column));
    }
    pub fn start_delegate_favourites_drag(
        &mut self,
        x: f64,
        y: f64,
        ox: f64,
        oy: f64,
        position: i32,
    ) {
        self.start_delegate_drag(x, y, ox, oy);
        self.emit(StateEvent::DelegateDragFromFavouritesStarted(position));
    }
    pub fn start_delegate_app_drawer_drag(
        &mut self,
        x: f64,
        y: f64,
        ox: f64,
        oy: f64,
        id: impl Into<String>,
    ) {
        self.start_delegate_drag(x, y, ox, oy);
        self.emit(StateEvent::DelegateDragFromAppDrawerStarted(id.into()));
        self.set_swipe_state(SwipeState::DraggingDelegate);
        self.emit(StateEvent::DelegateDragStarted);
    }
    pub fn start_delegate_folder_drag(
        &mut self,
        x: f64,
        y: f64,
        ox: f64,
        oy: f64,
        folder_id: usize,
        position: i32,
    ) {
        self.start_delegate_drag(x, y, ox, oy);
        self.emit(StateEvent::DelegateDragFromFolderStarted(folder_id));
        let _ = position;
    }
    pub fn start_delegate_widget_list_drag(
        &mut self,
        x: f64,
        y: f64,
        ox: f64,
        oy: f64,
        id: impl Into<String>,
    ) {
        self.start_delegate_drag(x, y, ox, oy);
        self.emit(StateEvent::DelegateDragFromWidgetListStarted(id.into()));
    }
    pub fn cancel_delegate_drag(&mut self) {
        self.swipe_ended();
    }

    pub fn swipe_started(&mut self, dx: f64, dy: f64) {
        if self.swipe_state != SwipeState::None {
            return;
        }
        self.set_swipe_state(SwipeState::DeterminingSwipeType);
        self.swipe_moved(dx, dy, dx, dy);
    }
    pub fn swipe_cancelled(&mut self) {
        self.set_swipe_state(SwipeState::None);
    }
    pub fn swipe_ended(&mut self) {
        match self.swipe_state {
            SwipeState::SwipingOpenAppDrawer | SwipeState::SwipingCloseAppDrawer => {
                if self.moving_up {
                    self.close_app_drawer()
                } else {
                    self.open_app_drawer()
                }
            }
            SwipeState::SwipingAppDrawerGrid => self.emit(StateEvent::AppDrawerGridFlickRequested),
            SwipeState::SwipingOpenSearchWidget | SwipeState::SwipingCloseSearchWidget => {
                if self.moving_up {
                    self.open_search_widget()
                } else {
                    self.close_search_widget()
                }
            }
            SwipeState::SwipingPages => {
                let page = if self.page_width == 0.0 {
                    0
                } else {
                    ((-self.page_view_x).max(0.0) / self.page_width) as i32
                };
                self.go_to_page(
                    if self.moving_right || self.page_view_x > 0.0 {
                        page
                    } else {
                        page + 1
                    },
                    false,
                );
            }
            SwipeState::SwipingFolderPages => {
                let page = if self.folder_page_width == 0.0 {
                    0
                } else {
                    ((-self.folder_view_x).max(0.0) / self.folder_page_width) as i32
                };
                self.go_to_folder_page(
                    if self.moving_right || self.folder_view_x > 0.0 {
                        page
                    } else {
                        page + 1
                    },
                    false,
                );
            }
            SwipeState::SwipingAppDrawerPage => {
                let page = if self.app_drawer_page_width == 0.0 {
                    0
                } else {
                    ((-self.app_drawer_page_x).max(0.0) / self.app_drawer_page_width) as i32
                };
                self.go_to_app_drawer_page(
                    if self.moving_right || self.app_drawer_page_x > 0.0 {
                        page
                    } else {
                        page + 1
                    },
                    false,
                );
            }
            SwipeState::DraggingDelegate => self.emit(StateEvent::DelegateDragDropped),
            _ => {}
        }
        self.set_swipe_state(SwipeState::None);
    }
    pub fn drag_start(&mut self) {
        self.swipe_ended();
        self.drag_drop_active = true;
        self.emit(StateEvent::DelegateDragStarted);
        self.emit(StateEvent::IsDraggingDelegateChanged);
    }
    pub fn drag_move(&mut self, dx: f64, dy: f64) {
        if self.drag_drop_active {
            self.set_delegate_drag_x(self.delegate_drag_x + dx);
            self.set_delegate_drag_y(self.delegate_drag_y + dy);
        }
    }
    pub fn drag_drop(&mut self) {
        if self.drag_drop_active {
            self.drag_drop_active = false;
            self.emit(StateEvent::DelegateDragDropped);
            self.emit(StateEvent::IsDraggingDelegateChanged);
        }
    }
    pub fn drag_cancel(&mut self) {
        if self.drag_drop_active {
            self.drag_drop_active = false;
            self.emit(StateEvent::DelegateDragCancelled);
            self.emit(StateEvent::IsDraggingDelegateChanged);
        }
    }

    pub fn swipe_moved(&mut self, total_dx: f64, total_dy: f64, dx: f64, dy: f64) {
        self.moving_up = dy > 0.0;
        match self.swipe_state {
            SwipeState::DeterminingSwipeType => self.determine_swipe_type(total_dx, total_dy),
            SwipeState::SwipingOpenSearchWidget | SwipeState::SwipingCloseSearchWidget => {
                self.set_search_widget_y(self.search_widget_y - dy)
            }
            SwipeState::SwipingOpenAppDrawer | SwipeState::SwipingCloseAppDrawer => {
                self.set_app_drawer_y(self.app_drawer_y + dy)
            }
            SwipeState::SwipingAppDrawerGrid => self.emit(StateEvent::AppDrawerGridYChanged(dy)),
            SwipeState::SwipingAppDrawerPage => {
                self.moving_right = dx > 0.0;
                self.set_app_drawer_page_x(self.app_drawer_page_x + dx);
            }
            SwipeState::SwipingPages => {
                self.moving_right = dx > 0.0;
                self.set_page_view_x(self.page_view_x + dx);
            }
            SwipeState::SwipingFolderPages => {
                self.moving_right = dx > 0.0;
                self.set_folder_view_x(self.folder_view_x + dx);
            }
            SwipeState::AwaitingDraggingDelegate => {
                self.set_delegate_drag_x(self.delegate_drag_x + total_dx);
                self.set_delegate_drag_y(self.delegate_drag_y + total_dy);
                self.set_swipe_state(SwipeState::DraggingDelegate);
                self.emit(StateEvent::DelegateDragStarted);
            }
            SwipeState::DraggingDelegate => {
                self.set_delegate_drag_x(self.delegate_drag_x + dx);
                self.set_delegate_drag_y(self.delegate_drag_y + dy);
            }
            _ => {}
        }
    }
    fn determine_swipe_type(&mut self, dx: f64, dy: f64) {
        if dx.abs() >= DETERMINE_SWIPE_THRESHOLD {
            match self.view_state {
                ViewState::PageView | ViewState::SettingsView => {
                    self.set_swipe_state(SwipeState::SwipingPages);
                    self.stop(Property::PageViewX);
                }
                ViewState::FolderView => {
                    self.set_swipe_state(SwipeState::SwipingFolderPages);
                    self.stop(Property::FolderViewX);
                }
                ViewState::AppDrawerView => {
                    self.set_swipe_state(SwipeState::SwipingAppDrawerPage);
                    self.stop(Property::AppDrawerPageX);
                }
                _ => {}
            }
        } else if dy.abs() >= DETERMINE_SWIPE_THRESHOLD {
            if self.moving_up {
                match self.view_state {
                    ViewState::PageView => {
                        self.set_swipe_state(SwipeState::SwipingOpenSearchWidget);
                        self.stop_search_animations();
                    }
                    ViewState::AppDrawerView => {
                        self.set_swipe_state(SwipeState::SwipingCloseAppDrawer);
                        self.stop_app_drawer_animations();
                    }
                    ViewState::SearchWidgetView => {
                        self.set_swipe_state(SwipeState::SwipingCloseSearchWidget);
                        self.stop_search_animations();
                    }
                    _ => {}
                }
            } else {
                match self.view_state {
                    ViewState::PageView => {
                        self.set_swipe_state(SwipeState::SwipingOpenAppDrawer);
                        self.stop_app_drawer_animations();
                    }
                    ViewState::SearchWidgetView => {
                        self.set_swipe_state(SwipeState::SwipingCloseSearchWidget);
                        self.stop_search_animations();
                    }
                    ViewState::AppDrawerView => {
                        self.set_swipe_state(SwipeState::SwipingAppDrawerGrid)
                    }
                    _ => {}
                }
            }
        }
    }
    fn calculate_folder_grid_length(&mut self) {
        // Icon-size-dependent recalculation is supplied by FolioSettings through set_folder_grid_length.
        let value = 2.max(self.folder_grid_length);
        if self.folder_grid_length != value {
            self.folder_grid_length = value;
            self.emit(StateEvent::FolderGridLengthChanged);
        }
    }
    pub fn set_folder_grid_length(&mut self, value: i32) {
        if self.folder_grid_length != value {
            self.folder_grid_length = value;
            self.emit(StateEvent::FolderGridLengthChanged);
        }
    }
}
