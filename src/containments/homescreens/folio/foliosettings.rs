// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2023 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::collections::BTreeMap;
use std::fs;

/// The config group all of the settings are under.
pub const CFG_GROUP_FOLIO: &str = "Folio";

pub const CFG_KEY_FAVORITES: &str = "favorites";
pub const CFG_KEY_PAGES: &str = "pages";

pub const CFG_KEY_HOMESCREEN_ROWS: &str = "homeScreenRows";
pub const CFG_KEY_HOMESCREEN_COLS: &str = "homeScreenColumns";
pub const CFG_KEY_SHOW_PAGES_APPLABELS: &str = "showPagesAppLabels";
pub const CFG_KEY_SHOW_FAVORITES_APPLABELS: &str = "showFavoritesAppLabels";
pub const CFG_KEY_LOCK_LAYOUT: &str = "lockLayout";
pub const CFG_KEY_DELEGATE_ICON_SIZE: &str = "delegateIconSize";
pub const CFG_KEY_SHOW_FAVORITES_BAR_BACKGROUND: &str = "showFavoritesBarBackground";
pub const CFG_KEY_PAGE_TRANSITION_EFFECT: &str = "pageTransitionEffect";
pub const CFG_KEY_SHOW_WALLPAPER_BLUR: &str = "wallpaperBlurEffect";
pub const CFG_KEY_DOUBLE_TAP_TO_LOCK: &str = "doubleTapToLock";

/// Page transition effect between homescreen pages.
///
/// Ensure that existing enum values are the same when modifying, since this value is saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(i32)]
pub enum PageTransitionEffect {
    #[default]
    SlideTransition = 0,
    CubeTransition = 1,
    FadeTransition = 2,
    StackTransition = 3,
    RotationTransition = 4,
}

impl PageTransitionEffect {
    pub fn to_raw(self) -> i32 {
        self as i32
    }

    pub fn from_raw(value: i32) -> Self {
        match value {
            0 => Self::SlideTransition,
            1 => Self::CubeTransition,
            2 => Self::FadeTransition,
            3 => Self::StackTransition,
            4 => Self::RotationTransition,
            _ => Self::SlideTransition,
        }
    }
}

/// Wallpaper blur effect mode on the homescreen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(i32)]
pub enum WallpaperBlurEffect {
    None = 0,
    Simple = 1,
    #[default]
    Full = 2,
}

impl WallpaperBlurEffect {
    pub fn to_raw(self) -> i32 {
        self as i32
    }

    pub fn from_raw(value: i32) -> Self {
        match value {
            0 => Self::None,
            1 => Self::Simple,
            2 => Self::Full,
            _ => Self::Full,
        }
    }
}

/// Typed value stored in a `ConfigGroup` entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigValue {
    String(String),
    Int(i32),
    Bool(bool),
}

impl ConfigValue {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn as_i32(&self) -> Option<i32> {
        match self {
            Self::Int(v) => Some(*v),
            Self::String(s) => s.trim().parse::<i32>().ok(),
            Self::Bool(b) => Some(i32::from(*b)),
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            Self::Int(v) => Some(*v != 0),
            Self::String(s) => match s.trim().to_ascii_lowercase().as_str() {
                "true" | "1" | "yes" => Some(true),
                "false" | "0" | "no" => Some(false),
                _ => None,
            },
        }
    }
}

/// Minimal `KConfigGroup` equivalent storing typed entries and nested sub-groups.
// NOTE(port): `KConfigGroup` from KDE KConfig is represented as an in-memory hierarchical config
// group until wired to the real config persistence layer in `homescreen`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConfigGroup {
    pub entries: BTreeMap<String, ConfigValue>,
    pub groups: BTreeMap<String, ConfigGroup>,
    sync_count: usize,
}

impl ConfigGroup {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn group(&self, name: &str) -> Option<&ConfigGroup> {
        self.groups.get(name)
    }

    pub fn group_mut(&mut self, name: &str) -> &mut ConfigGroup {
        self.groups.entry(name.to_string()).or_default()
    }

    pub fn has_key(&self, key: &str) -> bool {
        self.entries.contains_key(key)
    }

    pub fn read_string(&self, key: &str, default: &str) -> String {
        self.entries
            .get(key)
            .and_then(ConfigValue::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| default.to_string())
    }

    pub fn read_i32(&self, key: &str, default: i32) -> i32 {
        self.entries
            .get(key)
            .and_then(ConfigValue::as_i32)
            .unwrap_or(default)
    }

    pub fn read_bool(&self, key: &str, default: bool) -> bool {
        self.entries
            .get(key)
            .and_then(ConfigValue::as_bool)
            .unwrap_or(default)
    }

    pub fn read_with_default(&self, key: &str, default: &ConfigValue) -> ConfigValue {
        match default {
            ConfigValue::String(d) => ConfigValue::String(self.read_string(key, d)),
            ConfigValue::Int(d) => ConfigValue::Int(self.read_i32(key, *d)),
            ConfigValue::Bool(d) => ConfigValue::Bool(self.read_bool(key, *d)),
        }
    }

    pub fn write_entry(&mut self, key: &str, value: ConfigValue) {
        self.entries.insert(key.to_string(), value);
    }

    pub fn delete_entry(&mut self, key: &str) {
        self.entries.remove(key);
    }

    pub fn sync(&mut self) {
        self.sync_count += 1;
    }

    pub fn sync_count(&self) -> usize {
        self.sync_count
    }
}

/// Bridge trait representing the `HomeScreen` parent and its `FavouritesModel` / `PageListModel`.
// NOTE(port): `favouritesmodel` and `pagelistmodel` are not ported yet and `homescreen`'s full
// Rust API is outside this unit, so `FolioSettings` delegates config and model JSON operations
// through `FolioHomeScreen`.
pub trait FolioHomeScreen {
    fn config(&self) -> &ConfigGroup;
    fn config_mut(&mut self) -> &mut ConfigGroup;
    fn config_needs_saving(&mut self);

    fn favourites_export_to_json(&self) -> String;
    fn favourites_load_from_json(&mut self, json_array: &str);
    fn favourites_save(&mut self);

    fn pages_export_to_json(&self) -> String;
    fn pages_load_from_json(&mut self, json_array: &str);
    fn pages_save(&mut self);
}

type SignalHandlers = Vec<Box<dyn FnMut()>>;

/// Settings controller for the Folio homescreen containment.
pub struct FolioSettings {
    home_screen: Option<Box<dyn FolioHomeScreen>>,

    home_screen_rows: i32,
    home_screen_columns: i32,
    show_pages_app_labels: bool,
    show_favourites_app_labels: bool,
    lock_layout: bool,
    delegate_icon_size: i32,
    show_favourites_bar_background: bool,
    page_transition_effect: PageTransitionEffect,
    wallpaper_blur_effect: WallpaperBlurEffect,
    double_tap_to_lock: bool,

    home_screen_rows_changed_handlers: SignalHandlers,
    home_screen_columns_changed_handlers: SignalHandlers,
    show_pages_app_labels_changed_handlers: SignalHandlers,
    show_favourites_app_labels_changed_handlers: SignalHandlers,
    lock_layout_changed_handlers: SignalHandlers,
    delegate_icon_size_changed_handlers: SignalHandlers,
    show_favourites_bar_background_changed_handlers: SignalHandlers,
    page_transition_effect_changed_handlers: SignalHandlers,
    wallpaper_blur_effect_changed_handlers: SignalHandlers,
    double_tap_to_lock_changed_handlers: SignalHandlers,
}

impl Default for FolioSettings {
    fn default() -> Self {
        Self::new(None)
    }
}

impl FolioSettings {
    pub fn new(home_screen: Option<Box<dyn FolioHomeScreen>>) -> Self {
        Self {
            home_screen,
            home_screen_rows: 5,
            home_screen_columns: 4,
            show_pages_app_labels: false,
            show_favourites_app_labels: false,
            lock_layout: false,
            delegate_icon_size: 48,
            show_favourites_bar_background: false,
            page_transition_effect: PageTransitionEffect::SlideTransition,
            wallpaper_blur_effect: WallpaperBlurEffect::Full,
            double_tap_to_lock: false,
            home_screen_rows_changed_handlers: Vec::new(),
            home_screen_columns_changed_handlers: Vec::new(),
            show_pages_app_labels_changed_handlers: Vec::new(),
            show_favourites_app_labels_changed_handlers: Vec::new(),
            lock_layout_changed_handlers: Vec::new(),
            delegate_icon_size_changed_handlers: Vec::new(),
            show_favourites_bar_background_changed_handlers: Vec::new(),
            page_transition_effect_changed_handlers: Vec::new(),
            wallpaper_blur_effect_changed_handlers: Vec::new(),
            double_tap_to_lock_changed_handlers: Vec::new(),
        }
    }

    pub fn home_screen(&self) -> Option<&dyn FolioHomeScreen> {
        self.home_screen.as_deref()
    }

    pub fn home_screen_mut(&mut self) -> Option<&mut (dyn FolioHomeScreen + 'static)> {
        match self.home_screen.as_deref_mut() {
            Some(hs) => Some(hs),
            None => None,
        }
    }

    /// JSON object representing favourites.
    pub fn favorites(&self) -> String {
        self.general_config_group()
            .map(|group| group.read_string(CFG_KEY_FAVORITES, "{}"))
            .unwrap_or_else(|| "{}".to_string())
    }

    pub fn set_favorites(&mut self, favorites_json: &str) {
        // Saved separately from other options, since it's changed from the homescreen (not settings window)
        if let Some(home_screen) = self.home_screen.as_mut() {
            home_screen
                .config_mut()
                .group_mut(CFG_GROUP_FOLIO)
                .write_entry(
                    CFG_KEY_FAVORITES,
                    ConfigValue::String(favorites_json.to_string()),
                );
            home_screen.config_needs_saving();
        }
    }

    /// JSON object representing pages.
    pub fn pages(&self) -> String {
        self.general_config_group()
            .map(|group| group.read_string(CFG_KEY_PAGES, "{}"))
            .unwrap_or_else(|| "{}".to_string())
    }

    pub fn set_pages(&mut self, pages_json: &str) {
        // Saved separately from other options, since it's changed from the homescreen (not settings window)
        if let Some(home_screen) = self.home_screen.as_mut() {
            home_screen
                .config_mut()
                .group_mut(CFG_GROUP_FOLIO)
                .write_entry(CFG_KEY_PAGES, ConfigValue::String(pages_json.to_string()));
            home_screen.config_needs_saving();
        }
    }

    /// Number of rows in the config for the homescreen.
    /// NOTE: use `HomeScreenState.pageRows()` instead in UI logic since we may have the rows and
    /// columns swapped (in landscape layouts).
    pub fn home_screen_rows(&self) -> i32 {
        // ensure that this is fetched fast and cached (it is called extremely often)
        self.home_screen_rows
    }

    pub fn set_home_screen_rows(&mut self, home_screen_rows: i32) {
        if self.home_screen_rows != home_screen_rows {
            self.home_screen_rows = home_screen_rows;
            emit_handlers(&mut self.home_screen_rows_changed_handlers);
            self.save();
        }
    }

    /// Number of columns in the config for the homescreen.
    pub fn home_screen_columns(&self) -> i32 {
        self.home_screen_columns
    }

    pub fn set_home_screen_columns(&mut self, home_screen_columns: i32) {
        if self.home_screen_columns != home_screen_columns {
            self.home_screen_columns = home_screen_columns;
            emit_handlers(&mut self.home_screen_columns_changed_handlers);
            self.save();
        }
    }

    pub fn show_pages_app_labels(&self) -> bool {
        self.show_pages_app_labels
    }

    pub fn set_show_pages_app_labels(&mut self, show_pages_app_labels: bool) {
        if self.show_pages_app_labels != show_pages_app_labels {
            self.show_pages_app_labels = show_pages_app_labels;
            emit_handlers(&mut self.show_pages_app_labels_changed_handlers);
            self.save();
        }
    }

    pub fn show_favourites_app_labels(&self) -> bool {
        self.show_favourites_app_labels
    }

    pub fn set_show_favourites_app_labels(&mut self, show_favourites_app_labels: bool) {
        if self.show_favourites_app_labels != show_favourites_app_labels {
            self.show_favourites_app_labels = show_favourites_app_labels;
            emit_handlers(&mut self.show_favourites_app_labels_changed_handlers);
            self.save();
        }
    }

    pub fn lock_layout(&self) -> bool {
        self.lock_layout
    }

    pub fn set_lock_layout(&mut self, lock_layout: bool) {
        if self.lock_layout != lock_layout {
            self.lock_layout = lock_layout;
            emit_handlers(&mut self.lock_layout_changed_handlers);
            self.save();
        }
    }

    pub fn delegate_icon_size(&self) -> i32 {
        self.delegate_icon_size
    }

    pub fn set_delegate_icon_size(&mut self, delegate_icon_size: i32) {
        if self.delegate_icon_size != delegate_icon_size {
            self.delegate_icon_size = delegate_icon_size;
            emit_handlers(&mut self.delegate_icon_size_changed_handlers);
            self.save();
        }
    }

    pub fn show_favourites_bar_background(&self) -> bool {
        self.show_favourites_bar_background
    }

    pub fn set_show_favourites_bar_background(&mut self, show_favourites_bar_background: bool) {
        if self.show_favourites_bar_background != show_favourites_bar_background {
            self.show_favourites_bar_background = show_favourites_bar_background;
            emit_handlers(&mut self.show_favourites_bar_background_changed_handlers);
            self.save();
        }
    }

    pub fn page_transition_effect(&self) -> PageTransitionEffect {
        self.page_transition_effect
    }

    pub fn set_page_transition_effect(&mut self, page_transition_effect: PageTransitionEffect) {
        if self.page_transition_effect != page_transition_effect {
            self.page_transition_effect = page_transition_effect;
            emit_handlers(&mut self.page_transition_effect_changed_handlers);
            self.save();
        }
    }

    pub fn wallpaper_blur_effect(&self) -> WallpaperBlurEffect {
        self.wallpaper_blur_effect
    }

    pub fn set_wallpaper_blur_effect(&mut self, wallpaper_blur_effect: WallpaperBlurEffect) {
        if self.wallpaper_blur_effect != wallpaper_blur_effect {
            self.wallpaper_blur_effect = wallpaper_blur_effect;
            emit_handlers(&mut self.wallpaper_blur_effect_changed_handlers);
            self.save();
        }
    }

    pub fn double_tap_to_lock(&self) -> bool {
        self.double_tap_to_lock
    }

    pub fn set_double_tap_to_lock(&mut self, double_tap_to_lock: bool) {
        if self.double_tap_to_lock != double_tap_to_lock {
            self.double_tap_to_lock = double_tap_to_lock;
            emit_handlers(&mut self.double_tap_to_lock_changed_handlers);
            self.save();
        }
    }

    pub fn on_home_screen_rows_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.home_screen_rows_changed_handlers
            .push(Box::new(handler));
    }

    pub fn on_home_screen_columns_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.home_screen_columns_changed_handlers
            .push(Box::new(handler));
    }

    pub fn on_show_pages_app_labels_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.show_pages_app_labels_changed_handlers
            .push(Box::new(handler));
    }

    pub fn on_show_favourites_app_labels_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.show_favourites_app_labels_changed_handlers
            .push(Box::new(handler));
    }

    pub fn on_lock_layout_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.lock_layout_changed_handlers.push(Box::new(handler));
    }

    pub fn on_delegate_icon_size_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.delegate_icon_size_changed_handlers
            .push(Box::new(handler));
    }

    pub fn on_show_favourites_bar_background_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.show_favourites_bar_background_changed_handlers
            .push(Box::new(handler));
    }

    pub fn on_page_transition_effect_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.page_transition_effect_changed_handlers
            .push(Box::new(handler));
    }

    pub fn on_wallpaper_blur_effect_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.wallpaper_blur_effect_changed_handlers
            .push(Box::new(handler));
    }

    pub fn on_double_tap_to_lock_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.double_tap_to_lock_changed_handlers
            .push(Box::new(handler));
    }

    fn save(&mut self) {
        let Some(home_screen) = self.home_screen.as_mut() else {
            return;
        };

        {
            let general_group = home_screen.config_mut().group_mut(CFG_GROUP_FOLIO);
            general_group.write_entry(
                CFG_KEY_HOMESCREEN_ROWS,
                ConfigValue::Int(self.home_screen_rows),
            );
            general_group.write_entry(
                CFG_KEY_HOMESCREEN_COLS,
                ConfigValue::Int(self.home_screen_columns),
            );
            general_group.write_entry(
                CFG_KEY_SHOW_PAGES_APPLABELS,
                ConfigValue::Bool(self.show_pages_app_labels),
            );
            general_group.write_entry(
                CFG_KEY_SHOW_FAVORITES_APPLABELS,
                ConfigValue::Bool(self.show_favourites_app_labels),
            );
            general_group.write_entry(CFG_KEY_LOCK_LAYOUT, ConfigValue::Bool(self.lock_layout));
            general_group.write_entry(
                CFG_KEY_DELEGATE_ICON_SIZE,
                ConfigValue::Int(self.delegate_icon_size),
            );
            general_group.write_entry(
                CFG_KEY_SHOW_FAVORITES_BAR_BACKGROUND,
                ConfigValue::Bool(self.show_favourites_bar_background),
            );
            general_group.write_entry(
                CFG_KEY_PAGE_TRANSITION_EFFECT,
                ConfigValue::Int(self.page_transition_effect.to_raw()),
            );
            general_group.write_entry(
                CFG_KEY_SHOW_WALLPAPER_BLUR,
                ConfigValue::Int(self.wallpaper_blur_effect.to_raw()),
            );
            general_group.write_entry(
                CFG_KEY_DOUBLE_TAP_TO_LOCK,
                ConfigValue::Bool(self.double_tap_to_lock),
            );
        }

        home_screen.config_needs_saving();
    }

    pub fn load(&mut self) {
        if self.home_screen.is_none() {
            return;
        }

        self.migrate_config_from_plasma_6_4();

        let general_values = self.general_config_group().map(|general_group| {
            (
                general_group.read_i32(CFG_KEY_HOMESCREEN_ROWS, 5),
                general_group.read_i32(CFG_KEY_HOMESCREEN_COLS, 4),
                general_group.read_bool(CFG_KEY_SHOW_PAGES_APPLABELS, true),
                general_group.read_bool(CFG_KEY_SHOW_FAVORITES_APPLABELS, false),
                general_group.read_bool(CFG_KEY_LOCK_LAYOUT, false),
                general_group.read_i32(CFG_KEY_DELEGATE_ICON_SIZE, 48),
                general_group.read_bool(CFG_KEY_SHOW_FAVORITES_BAR_BACKGROUND, true),
                general_group.read_i32(
                    CFG_KEY_PAGE_TRANSITION_EFFECT,
                    PageTransitionEffect::SlideTransition.to_raw(),
                ),
                general_group.read_i32(
                    CFG_KEY_SHOW_WALLPAPER_BLUR,
                    WallpaperBlurEffect::Full.to_raw(),
                ),
                general_group.read_bool(CFG_KEY_DOUBLE_TAP_TO_LOCK, false),
            )
        });

        if let Some((
            home_screen_rows,
            home_screen_columns,
            show_pages_app_labels,
            show_favourites_app_labels,
            lock_layout,
            delegate_icon_size,
            show_favourites_bar_background,
            page_transition_effect,
            wallpaper_blur_effect,
            double_tap_to_lock,
        )) = general_values
        {
            self.home_screen_rows = home_screen_rows;
            self.home_screen_columns = home_screen_columns;
            self.show_pages_app_labels = show_pages_app_labels;
            self.show_favourites_app_labels = show_favourites_app_labels;
            self.lock_layout = lock_layout;
            self.delegate_icon_size = delegate_icon_size;
            self.show_favourites_bar_background = show_favourites_bar_background;
            self.page_transition_effect = PageTransitionEffect::from_raw(page_transition_effect);
            self.wallpaper_blur_effect = WallpaperBlurEffect::from_raw(wallpaper_blur_effect);
            self.double_tap_to_lock = double_tap_to_lock;
        } else {
            self.home_screen_rows = 5;
            self.home_screen_columns = 4;
            self.show_pages_app_labels = true;
            self.show_favourites_app_labels = false;
            self.lock_layout = false;
            self.delegate_icon_size = 48;
            self.show_favourites_bar_background = true;
            self.page_transition_effect = PageTransitionEffect::SlideTransition;
            self.wallpaper_blur_effect = WallpaperBlurEffect::Full;
            self.double_tap_to_lock = false;
        }

        emit_handlers(&mut self.home_screen_rows_changed_handlers);
        emit_handlers(&mut self.home_screen_columns_changed_handlers);
        // NOTE(port): Original C++ wrote `Q_EMIT showPagesAppLabels()` instead of `showPagesAppLabelsChanged()`.
        emit_handlers(&mut self.show_pages_app_labels_changed_handlers);
        emit_handlers(&mut self.show_favourites_app_labels_changed_handlers);
        emit_handlers(&mut self.lock_layout_changed_handlers);
        emit_handlers(&mut self.delegate_icon_size_changed_handlers);
        emit_handlers(&mut self.show_favourites_bar_background_changed_handlers);
        emit_handlers(&mut self.page_transition_effect_changed_handlers);
        emit_handlers(&mut self.wallpaper_blur_effect_changed_handlers);
        emit_handlers(&mut self.double_tap_to_lock_changed_handlers);
    }

    pub fn save_layout_to_file(&self, path: impl Into<String>) -> bool {
        let Some(home_screen) = self.home_screen.as_ref() else {
            return false;
        };

        let mut path = path.into();
        if path.starts_with("file://") {
            path = path.replace("file://", "");
        }

        let favourites_raw = home_screen.favourites_export_to_json();
        let pages_raw = home_screen.pages_export_to_json();

        let favourites_val = match JsonValue::parse(&favourites_raw) {
            Some(v @ JsonValue::Array(_)) => v,
            _ => JsonValue::Array(Vec::new()),
        };
        let pages_val = match JsonValue::parse(&pages_raw) {
            Some(v @ JsonValue::Array(_)) => v,
            _ => JsonValue::Array(Vec::new()),
        };

        let mut obj = BTreeMap::new();
        obj.insert("Favorites".to_string(), favourites_val);
        obj.insert("Pages".to_string(), pages_val);

        let data = JsonValue::Object(obj).to_compact_json();

        if let Err(err) = fs::write(&path, data.as_bytes()) {
            eprintln!("failed to write to file: {err}");
            return false;
        }

        true
    }

    pub fn load_layout_from_file(&mut self, path: impl Into<String>) -> bool {
        let Some(home_screen) = self.home_screen.as_mut() else {
            return false;
        };

        let mut path = path.into();
        if path.starts_with("file://") {
            path = path.replace("file://", "");
        }

        let contents = match fs::read_to_string(&path) {
            Ok(c) => c,
            Err(err) => {
                eprintln!("failed to open file: {err}");
                return false;
            }
        };

        // Parse JSON
        // NOTE(port): Preserves upstream lack of strict schema error checking:
        // non-object JSON or missing arrays default to empty JSON arrays ("[]").
        let obj = match JsonValue::parse(&contents) {
            Some(JsonValue::Object(map)) => map,
            _ => BTreeMap::new(),
        };

        let favourites_json = if let Some(val) = obj.get("Favorites") {
            val.as_array_compact_json()
        } else if let Some(val) = obj.get("Favourites") {
            // For legacy purposes, the key used to have a different spelling
            val.as_array_compact_json()
        } else {
            "[]".to_string()
        };
        home_screen.favourites_load_from_json(&favourites_json);

        let pages_json = obj
            .get("Pages")
            .map(JsonValue::as_array_compact_json)
            .unwrap_or_else(|| "[]".to_string());
        home_screen.pages_load_from_json(&pages_json);

        home_screen.favourites_save();
        home_screen.pages_save();

        true
    }

    fn general_config_group(&self) -> Option<&ConfigGroup> {
        let home_screen = self.home_screen.as_ref()?;
        home_screen.config().group(CFG_GROUP_FOLIO)
    }

    fn migrate_config_from_plasma_6_4(&mut self) {
        // Migrate config options (from before Plasma 6.5) from the root config group to [Folio]
        // When adding new config options, do not update this function!
        let Some(home_screen) = self.home_screen.as_mut() else {
            return;
        };

        let root = home_screen.config_mut();
        let (root_entries, root_groups) = (&mut root.entries, &mut root.groups);
        let general_group = root_groups.entry(CFG_GROUP_FOLIO.to_string()).or_default();

        let mut migrate = |new_key: &str, old_key: &str, old_default_value: ConfigValue| {
            if !root_entries.contains_key(old_key) || general_group.has_key(new_key) {
                return;
            }
            let migrated = match root_entries.get(old_key) {
                Some(existing) => match &old_default_value {
                    ConfigValue::String(d) => {
                        ConfigValue::String(existing.as_str().unwrap_or(d).to_string())
                    }
                    ConfigValue::Int(d) => ConfigValue::Int(existing.as_i32().unwrap_or(*d)),
                    ConfigValue::Bool(d) => ConfigValue::Bool(existing.as_bool().unwrap_or(*d)),
                },
                None => old_default_value,
            };
            general_group.write_entry(new_key, migrated);
            root_entries.remove(old_key);
        };

        migrate(
            CFG_KEY_FAVORITES,
            "Favourites",
            ConfigValue::String("{}".to_string()),
        );
        migrate(
            CFG_KEY_PAGES,
            "Pages",
            ConfigValue::String("[[]]".to_string()),
        );
        migrate(
            CFG_KEY_HOMESCREEN_ROWS,
            "homeScreenRows",
            ConfigValue::Int(5),
        );
        migrate(
            CFG_KEY_HOMESCREEN_COLS,
            "homeScreenColumns",
            ConfigValue::Int(4),
        );
        migrate(
            CFG_KEY_SHOW_PAGES_APPLABELS,
            "showPagesAppLabels",
            ConfigValue::Bool(true),
        );
        migrate(
            CFG_KEY_SHOW_FAVORITES_APPLABELS,
            "showFavoritesAppLabels",
            ConfigValue::Bool(false),
        );
        migrate(CFG_KEY_LOCK_LAYOUT, "lockLayout", ConfigValue::Bool(false));
        migrate(
            CFG_KEY_DELEGATE_ICON_SIZE,
            "delegateIconSize",
            ConfigValue::Int(48),
        );
        migrate(
            CFG_KEY_SHOW_FAVORITES_BAR_BACKGROUND,
            "showFavoritesBarBackground",
            ConfigValue::Bool(true),
        );
        migrate(
            CFG_KEY_PAGE_TRANSITION_EFFECT,
            "pageTransitionEffect",
            ConfigValue::Int(PageTransitionEffect::SlideTransition.to_raw()),
        );
        migrate(
            CFG_KEY_SHOW_WALLPAPER_BLUR,
            "wallpaperBlurEffect",
            ConfigValue::Int(WallpaperBlurEffect::Full.to_raw()),
        );

        root.sync();
    }
}

fn emit_handlers(handlers: &mut [Box<dyn FnMut()>]) {
    for handler in handlers.iter_mut() {
        handler();
    }
}

#[derive(Debug, Clone, PartialEq)]
enum JsonValue {
    Null,
    Bool(bool),
    Number(String),
    String(String),
    Array(Vec<JsonValue>),
    Object(BTreeMap<String, JsonValue>),
}

impl JsonValue {
    fn parse(input: &str) -> Option<Self> {
        let chars: Vec<char> = input.chars().collect();
        let mut parser = JsonParser {
            chars: &chars,
            pos: 0,
        };
        parser.skip_whitespace();
        let val = parser.parse_value()?;
        parser.skip_whitespace();
        if parser.pos == parser.chars.len() {
            Some(val)
        } else {
            None
        }
    }

    fn as_array_compact_json(&self) -> String {
        match self {
            Self::Array(_) => self.to_compact_json(),
            _ => "[]".to_string(),
        }
    }

    fn to_compact_json(&self) -> String {
        let mut out = String::new();
        self.write_compact_json(&mut out);
        out
    }

    fn write_compact_json(&self, out: &mut String) {
        match self {
            Self::Null => out.push_str("null"),
            Self::Bool(true) => out.push_str("true"),
            Self::Bool(false) => out.push_str("false"),
            Self::Number(n) => out.push_str(n),
            Self::String(s) => write_escaped_json_string(s, out),
            Self::Array(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    item.write_compact_json(out);
                }
                out.push(']');
            }
            Self::Object(map) => {
                out.push('{');
                for (i, (k, v)) in map.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    write_escaped_json_string(k, out);
                    out.push(':');
                    v.write_compact_json(out);
                }
                out.push('}');
            }
        }
    }
}

fn write_escaped_json_string(s: &str, out: &mut String) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                use std::fmt::Write;
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

struct JsonParser<'a> {
    chars: &'a [char],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn next(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.pos += 1;
        Some(ch)
    }

    fn skip_whitespace(&mut self) {
        while let Some(ch) = self.peek() {
            if ch.is_ascii_whitespace() {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn parse_value(&mut self) -> Option<JsonValue> {
        self.skip_whitespace();
        match self.peek()? {
            '{' => self.parse_object(),
            '[' => self.parse_array(),
            '"' => self.parse_string().map(JsonValue::String),
            't' => self
                .consume_literal("true")
                .then_some(JsonValue::Bool(true)),
            'f' => self
                .consume_literal("false")
                .then_some(JsonValue::Bool(false)),
            'n' => self.consume_literal("null").then_some(JsonValue::Null),
            '-' | '0'..='9' => self.parse_number().map(JsonValue::Number),
            _ => None,
        }
    }

    fn consume_literal(&mut self, lit: &str) -> bool {
        let mut idx = self.pos;
        for expected in lit.chars() {
            if self.chars.get(idx).copied() != Some(expected) {
                return false;
            }
            idx += 1;
        }
        self.pos = idx;
        true
    }

    fn parse_string(&mut self) -> Option<String> {
        if self.next()? != '"' {
            return None;
        }
        let mut out = String::new();
        while let Some(ch) = self.next() {
            match ch {
                '"' => return Some(out),
                '\\' => {
                    let esc = self.next()?;
                    match esc {
                        '"' => out.push('"'),
                        '\\' => out.push('\\'),
                        '/' => out.push('/'),
                        'b' => out.push('\u{08}'),
                        'f' => out.push('\u{0C}'),
                        'n' => out.push('\n'),
                        'r' => out.push('\r'),
                        't' => out.push('\t'),
                        'u' => {
                            let code = self.parse_hex4()?;
                            if (0xD800..=0xDBFF).contains(&code) {
                                if self.peek() == Some('\\')
                                    && self.chars.get(self.pos + 1) == Some(&'u')
                                {
                                    self.pos += 2;
                                    let low = self.parse_hex4()?;
                                    if (0xDC00..=0xDFFF).contains(&low) {
                                        let combined =
                                            0x10000 + (((code - 0xD800) << 10) | (low - 0xDC00));
                                        out.push(char::from_u32(combined)?);
                                    } else {
                                        return None;
                                    }
                                } else {
                                    return None;
                                }
                            } else {
                                out.push(char::from_u32(code)?);
                            }
                        }
                        _ => return None,
                    }
                }
                c if (c as u32) < 0x20 => return None,
                c => out.push(c),
            }
        }
        None
    }

    fn parse_hex4(&mut self) -> Option<u32> {
        let mut val = 0u32;
        for _ in 0..4 {
            let d = self.next()?.to_digit(16)?;
            val = (val << 4) | d;
        }
        Some(val)
    }

    fn parse_number(&mut self) -> Option<String> {
        let start = self.pos;
        if self.peek() == Some('-') {
            self.pos += 1;
        }
        match self.peek()? {
            '0' => self.pos += 1,
            '1'..='9' => {
                while matches!(self.peek(), Some('0'..='9')) {
                    self.pos += 1;
                }
            }
            _ => return None,
        }
        if self.peek() == Some('.') {
            self.pos += 1;
            if !matches!(self.peek(), Some('0'..='9')) {
                return None;
            }
            while matches!(self.peek(), Some('0'..='9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some('e' | 'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some('+' | '-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some('0'..='9')) {
                return None;
            }
            while matches!(self.peek(), Some('0'..='9')) {
                self.pos += 1;
            }
        }
        Some(self.chars[start..self.pos].iter().collect())
    }

    fn parse_array(&mut self) -> Option<JsonValue> {
        if self.next()? != '[' {
            return None;
        }
        let mut items = Vec::new();
        self.skip_whitespace();
        if self.peek() == Some(']') {
            self.pos += 1;
            return Some(JsonValue::Array(items));
        }
        loop {
            items.push(self.parse_value()?);
            self.skip_whitespace();
            match self.next()? {
                ',' => continue,
                ']' => return Some(JsonValue::Array(items)),
                _ => return None,
            }
        }
    }

    fn parse_object(&mut self) -> Option<JsonValue> {
        if self.next()? != '{' {
            return None;
        }
        let mut map = BTreeMap::new();
        self.skip_whitespace();
        if self.peek() == Some('}') {
            self.pos += 1;
            return Some(JsonValue::Object(map));
        }
        loop {
            self.skip_whitespace();
            let key = self.parse_string()?;
            self.skip_whitespace();
            if self.next()? != ':' {
                return None;
            }
            let val = self.parse_value()?;
            map.insert(key, val);
            self.skip_whitespace();
            match self.next()? {
                ',' => continue,
                '}' => return Some(JsonValue::Object(map)),
                _ => return None,
            }
        }
    }
}
