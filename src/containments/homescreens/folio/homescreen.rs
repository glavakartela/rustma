// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2015 Marco Martin <mart@kde.org>
// SPDX-FileCopyrightText: 2022-2023 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::sync::{Arc, Mutex};

use crate::containments_homescreens_folio_foliosettings::FolioSettings;
pub use crate::containments_homescreens_folio_homescreenstate::HomeScreenState;

/// Plugin metadata file referenced by `K_PLUGIN_CLASS_WITH_JSON(HomeScreen, "metadata.json")`.
pub const PLUGIN_METADATA_FILE: &str = "metadata.json";

/// Metadata passed when instantiating a containment plugin.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KPluginMetaData {
    pub plugin_id: String,
    pub name: String,
}

/// 2D floating-point rectangle corresponding to `QRectF` geometry hints.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RectF {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Generic argument value corresponding to `QVariant` entries in `QVariantList`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Variant {
    #[default]
    Null,
    Bool(bool),
    Int(i64),
    String(String),
}

// NOTE(port): `Plasma::Applet`, `Plasma::Containment`, and the sibling folio types below are
// defined locally because those sibling modules (`foliosettings`, `homescreenstate`,
// `widgetsmanager`, `favouritesmodel`, `pagelistmodel`) are not yet ported in the crate.

/// Represents a `Plasma::Applet` managed by the containment and `WidgetsManager`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlasmaApplet {
    pub id: u64,
    pub plugin_name: String,
    pub title: String,
}

/// Base containment state corresponding to `Plasma::Containment`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Containment {
    pub plugin_data: KPluginMetaData,
    pub args: Vec<Variant>,
    pub has_configuration_interface: bool,
    pub config_changed_count: usize,
}

impl Containment {
    /// Creates a new containment instance with plugin metadata and launch arguments.
    pub fn new(data: KPluginMetaData, args: Vec<Variant>) -> Self {
        Self {
            plugin_data: data,
            args,
            has_configuration_interface: false,
            config_changed_count: 0,
        }
    }

    /// Sets whether this containment exposes a configuration interface.
    pub fn set_has_configuration_interface(&mut self, has_interface: bool) {
        self.has_configuration_interface = has_interface;
    }

    /// Returns whether this containment exposes a configuration interface.
    pub fn has_configuration_interface(&self) -> bool {
        self.has_configuration_interface
    }

    /// Handles containment configuration changes (`Plasma::Containment::configChanged`).
    pub fn config_changed(&mut self) {
        self.config_changed_count += 1;
    }
}

/// Manages Plasma widgets/applets placed on the Folio homescreen (`WidgetsManager`).
#[derive(Debug, Clone, Default)]
pub struct WidgetsManager {
    widgets: Vec<PlasmaApplet>,
}

impl WidgetsManager {
    /// Creates a new `WidgetsManager` instance.
    pub fn new() -> Self {
        Self {
            widgets: Vec::new(),
        }
    }

    /// Adds a widget corresponding to a `Plasma::Applet`.
    pub fn add_widget(&mut self, applet: PlasmaApplet) {
        self.widgets.push(applet);
    }

    /// Removes the widget matching the given `Plasma::Applet`.
    pub fn remove_widget(&mut self, applet: &PlasmaApplet) {
        self.widgets.retain(|existing| existing.id != applet.id);
    }

    /// Returns the currently tracked widgets.
    pub fn widgets(&self) -> &[PlasmaApplet] {
        &self.widgets
    }
}

/// Model of installed applications (`ApplicationListModel`).
#[derive(Debug, Clone, Default)]
pub struct ApplicationListModel;

impl ApplicationListModel {
    /// Creates a new `ApplicationListModel` instance.
    pub fn new() -> Self {
        Self
    }
}

/// Filter/search proxy over `ApplicationListModel` (`ApplicationListSearchModel`).
#[derive(Debug, Clone, Default)]
pub struct ApplicationListSearchModel {
    source_model: Option<Arc<Mutex<ApplicationListModel>>>,
}

impl ApplicationListSearchModel {
    /// Creates a new `ApplicationListSearchModel` instance.
    pub fn new() -> Self {
        Self { source_model: None }
    }

    /// Binds the underlying source `ApplicationListModel`.
    pub fn set_source_model(&mut self, source_model: Arc<Mutex<ApplicationListModel>>) {
        self.source_model = Some(source_model);
    }

    /// Returns the bound source `ApplicationListModel`, if set.
    pub fn source_model(&self) -> Option<&Arc<Mutex<ApplicationListModel>>> {
        self.source_model.as_ref()
    }
}

/// Model of favourite applications (`FavouritesModel`).
#[derive(Debug, Clone, Default)]
pub struct FavouritesModel;

impl FavouritesModel {
    /// Creates a new `FavouritesModel` instance.
    pub fn new() -> Self {
        Self
    }
}

/// Model of homescreen pages (`PageListModel`).
#[derive(Debug, Clone, Default)]
pub struct PageListModel;

impl PageListModel {
    /// Creates a new `PageListModel` instance.
    pub fn new() -> Self {
        Self
    }
}

type ShowingDesktopHandler = Box<dyn FnMut(bool) + Send>;

/// Folio homescreen Plasma containment (`HomeScreen`).
pub struct HomeScreen {
    containment: Containment,
    folio_settings: Arc<Mutex<FolioSettings>>,
    home_screen_state: Arc<Mutex<HomeScreenState>>,
    widgets_manager: WidgetsManager,
    application_list_model: Arc<Mutex<ApplicationListModel>>,
    application_list_search_model: ApplicationListSearchModel,
    favourites_model: FavouritesModel,
    page_list_model: PageListModel,
    showing_desktop_changed_handlers: Vec<ShowingDesktopHandler>,
}

impl HomeScreen {
    /// Constructs a `HomeScreen` containment and initializes its child models and connections.
    pub fn new(data: KPluginMetaData, args: Vec<Variant>) -> Self {
        let mut containment = Containment::new(data, args);
        let folio_settings = Arc::new(Mutex::new(FolioSettings::new(None)));
        let mut home_screen_state = HomeScreenState::new();
        let widgets_manager = WidgetsManager::new();
        let application_list_model = Arc::new(Mutex::new(ApplicationListModel::new()));
        let mut application_list_search_model = ApplicationListSearchModel::new();
        let favourites_model = FavouritesModel::new();
        let page_list_model = PageListModel::new();

        application_list_search_model.set_source_model(Arc::clone(&application_list_model));

        // HomeScreenState init() has dependencies on other objects
        home_screen_state.init();
        let home_screen_state = Arc::new(Mutex::new(home_screen_state));

        containment.set_has_configuration_interface(true);

        Self {
            containment,
            folio_settings,
            home_screen_state,
            widgets_manager,
            application_list_model,
            application_list_search_model,
            favourites_model,
            page_list_model,
            showing_desktop_changed_handlers: Vec::new(),
        }
    }

    /// Forwards configuration change notifications to the base `Plasma::Containment`.
    pub fn config_changed(&mut self) {
        self.containment.config_changed();
    }

    /// Returns the base containment state.
    pub fn containment(&self) -> &Containment {
        &self.containment
    }

    /// Returns whether this containment has a configuration interface.
    pub fn has_configuration_interface(&self) -> bool {
        self.containment.has_configuration_interface()
    }

    /// Returns the shared `FolioSettings`.
    pub fn folio_settings(&self) -> Arc<Mutex<FolioSettings>> {
        Arc::clone(&self.folio_settings)
    }

    /// Returns the shared `HomeScreenState`.
    pub fn home_screen_state(&self) -> Arc<Mutex<HomeScreenState>> {
        Arc::clone(&self.home_screen_state)
    }

    /// Returns a reference to `WidgetsManager`.
    pub fn widgets_manager(&self) -> &WidgetsManager {
        &self.widgets_manager
    }

    /// Returns a mutable reference to `WidgetsManager`.
    pub fn widgets_manager_mut(&mut self) -> &mut WidgetsManager {
        &mut self.widgets_manager
    }

    /// Returns the shared `ApplicationListModel`.
    pub fn application_list_model(&self) -> &Arc<Mutex<ApplicationListModel>> {
        &self.application_list_model
    }

    /// Returns a reference to `ApplicationListSearchModel`.
    pub fn application_list_search_model(&self) -> &ApplicationListSearchModel {
        &self.application_list_search_model
    }

    /// Returns a mutable reference to `ApplicationListSearchModel`.
    pub fn application_list_search_model_mut(&mut self) -> &mut ApplicationListSearchModel {
        &mut self.application_list_search_model
    }

    /// Returns a reference to `FavouritesModel`.
    pub fn favourites_model(&self) -> &FavouritesModel {
        &self.favourites_model
    }

    /// Returns a mutable reference to `FavouritesModel`.
    pub fn favourites_model_mut(&mut self) -> &mut FavouritesModel {
        &mut self.favourites_model
    }

    /// Returns a reference to `PageListModel`.
    pub fn page_list_model(&self) -> &PageListModel {
        &self.page_list_model
    }

    /// Returns a mutable reference to `PageListModel`.
    pub fn page_list_model_mut(&mut self) -> &mut PageListModel {
        &mut self.page_list_model
    }

    /// Registers a listener for the `showingDesktopChanged(bool)` signal.
    pub fn on_showing_desktop_changed<F>(&mut self, handler: F)
    where
        F: FnMut(bool) + Send + 'static,
    {
        self.showing_desktop_changed_handlers
            .push(Box::new(handler));
    }

    /// Relays `KWindowSystem::showingDesktopChanged` to `HomeScreen::showingDesktopChanged`.
    pub fn notify_showing_desktop_changed(&mut self, showing_desktop: bool) {
        for handler in &mut self.showing_desktop_changed_handlers {
            handler(showing_desktop);
        }
    }

    /// Slot invoked when `Plasma::Containment::appletAdded` fires.
    pub fn on_applet_added(&mut self, applet: PlasmaApplet, _geometry_hint: RectF) {
        self.widgets_manager.add_widget(applet);
    }

    /// Slot invoked when `Plasma::Containment::appletAboutToBeRemoved` fires.
    pub fn on_applet_about_to_be_removed(&mut self, applet: &PlasmaApplet) {
        self.widgets_manager.remove_widget(applet);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[test]
    fn initializes_models_state_and_configuration_interface() {
        let hs = HomeScreen::new(
            KPluginMetaData {
                plugin_id: "org.kde.plasma.mobile.homescreen.folio".to_string(),
                name: "Folio".to_string(),
            },
            Vec::new(),
        );

        assert!(hs.has_configuration_interface());
        assert!(hs.home_screen_state().lock().unwrap().is_initialized());
        let search_src = hs
            .application_list_search_model()
            .source_model()
            .expect("source model must be wired");
        assert!(Arc::ptr_eq(search_src, hs.application_list_model()));
    }

    #[test]
    fn handles_applet_add_and_remove_and_signals() {
        let mut hs = HomeScreen::new(KPluginMetaData::default(), Vec::new());
        let observed = Arc::new(AtomicBool::new(false));
        let observed_clone = Arc::clone(&observed);
        hs.on_showing_desktop_changed(move |showing| {
            observed_clone.store(showing, Ordering::SeqCst);
        });

        hs.notify_showing_desktop_changed(true);
        assert!(observed.load(Ordering::SeqCst));

        let applet = PlasmaApplet {
            id: 42,
            plugin_name: "org.kde.plasma.analogclock".to_string(),
            title: "Clock".to_string(),
        };
        hs.on_applet_added(applet.clone(), RectF::default());
        assert_eq!(hs.widgets_manager().widgets().len(), 1);

        hs.on_applet_about_to_be_removed(&applet);
        assert!(hs.widgets_manager().widgets().is_empty());

        hs.config_changed();
        assert_eq!(hs.containment().config_changed_count, 1);
    }
}
