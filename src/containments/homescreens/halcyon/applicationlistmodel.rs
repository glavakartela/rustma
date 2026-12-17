// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2014 Antonis Tsiapaliokas <antonis.tsiapaliokas@kde.org>
// SPDX-FileCopyrightText: 2022 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Equivalent to `Qt::UserRole`.
pub const USER_ROLE: i32 = 0x0100;

/// Equivalent to `ApplicationListModel::Roles::ApplicationRole`.
pub const APPLICATION_ROLE: i32 = USER_ROLE + 1;

/// Model roles exposed by [`ApplicationListModel`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum Roles {
    ApplicationRole = 257,
}

impl Roles {
    /// Returns the raw integer role value.
    pub const fn as_i32(self) -> i32 {
        self as i32
    }
}

/// Index into a list model, mirroring `QModelIndex`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ModelIndex {
    row: i32,
    column: i32,
    valid: bool,
}

impl ModelIndex {
    /// Returns an invalid model index (`QModelIndex()`).
    pub const fn invalid() -> Self {
        Self {
            row: -1,
            column: -1,
            valid: false,
        }
    }

    /// Creates a model index for the given row and column.
    pub const fn new(row: i32, column: i32) -> Self {
        Self {
            row,
            column,
            valid: row >= 0 && column >= 0,
        }
    }

    /// Returns `true` if this index refers to a valid row and column.
    pub const fn is_valid(&self) -> bool {
        self.valid
    }

    /// Returns the zero-based row index.
    pub const fn row(&self) -> i32 {
        self.row
    }

    /// Returns the zero-based column index.
    pub const fn column(&self) -> i32 {
        self.column
    }
}

/// Service metadata corresponding to `KService::Ptr`.
// NOTE(port): Defined locally because `containments/homescreens/halcyon/application.cpp`
// is not ported yet; fields map directly to KService properties read during filtering/sorting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceEntry {
    pub desktop_entry_name: String,
    pub name: String,
    pub icon: String,
    pub exec: String,
    pub storage_id: String,
    pub no_display: bool,
    pub show_on_current_platform: bool,
}

impl ServiceEntry {
    /// Creates a new [`ServiceEntry`] with sensible defaults for display flags.
    pub fn new(
        desktop_entry_name: impl Into<String>,
        name: impl Into<String>,
        icon: impl Into<String>,
        exec: impl Into<String>,
    ) -> Self {
        let desktop_entry_name = desktop_entry_name.into();
        let storage_id = format!("{desktop_entry_name}.desktop");
        Self {
            desktop_entry_name,
            name: name.into(),
            icon: icon.into(),
            exec: exec.into(),
            storage_id,
            no_display: false,
            show_on_current_platform: true,
        }
    }

    /// Returns `true` if the application should be hidden from menus (`NoDisplay=true`).
    pub fn no_display(&self) -> bool {
        self.no_display
    }

    /// Returns `true` if the service is enabled on the current desktop platform.
    pub fn show_on_current_platform(&self) -> bool {
        self.show_on_current_platform
    }

    /// Returns the desktop entry base name (e.g. `"org.kde.konsole"`).
    pub fn desktop_entry_name(&self) -> &str {
        &self.desktop_entry_name
    }
}

/// Application wrapper corresponding to halcyon's `Application` QObject.
// NOTE(port): Local representation until `crate::containments_homescreens_halcyon_application` is ported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Application {
    service: ServiceEntry,
}

impl Application {
    /// Constructs an [`Application`] from a [`ServiceEntry`].
    pub fn new(service: ServiceEntry) -> Self {
        Self { service }
    }

    /// Returns the display name of the application.
    pub fn name(&self) -> &str {
        &self.service.name
    }

    /// Returns the icon name or path of the application.
    pub fn icon(&self) -> &str {
        &self.service.icon
    }

    /// Returns the command line (`Exec`) of the application.
    pub fn exec(&self) -> &str {
        &self.service.exec
    }

    /// Returns the desktop storage identifier (e.g. `"org.kde.konsole.desktop"`).
    pub fn storage_id(&self) -> &str {
        &self.service.storage_id
    }

    /// Returns the desktop entry base name.
    pub fn desktop_entry_name(&self) -> &str {
        &self.service.desktop_entry_name
    }

    /// Returns the underlying [`ServiceEntry`].
    pub fn service(&self) -> &ServiceEntry {
        &self.service
    }
}

/// Value returned by [`ApplicationListModel::data`], mirroring `QVariant`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelValue {
    Invalid,
    Application(Application),
}

/// Model lifecycle notifications mirroring `beginResetModel` / `endResetModel`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelEvent {
    ModelAboutToBeReset,
    ModelReset,
}

/// Abstraction over `KSharedConfig` blacklist reading and `KApplicationTrader::query`.
pub trait ApplicationTraderBackend: Send + Sync {
    /// Reads blacklisted desktop entry names from `applications-blacklistrc` (`[Applications]/blacklist`).
    fn read_blacklist(&self) -> HashSet<String>;

    /// Returns discovered application services before filtering and sorting.
    fn query_services(&self) -> Vec<ServiceEntry>;
}

/// Default Linux/XDG backend mirroring `KSharedConfig` + `KApplicationTrader`.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemApplicationTraderBackend;

impl ApplicationTraderBackend for SystemApplicationTraderBackend {
    fn read_blacklist(&self) -> HashSet<String> {
        let mut blacklist = HashSet::new();
        for dir in xdg_config_dirs() {
            let path = dir.join("applications-blacklistrc");
            if let Ok(content) = fs::read_to_string(&path) {
                blacklist.extend(parse_blacklist_rc(&content));
            }
        }
        blacklist
    }

    fn query_services(&self) -> Vec<ServiceEntry> {
        let current_desktops = current_desktop_names();
        let mut seen_ids = HashSet::new();
        let mut services = Vec::new();

        for dir in xdg_application_dirs() {
            collect_desktop_entries(&dir, &current_desktops, &mut seen_ids, &mut services);
        }

        services
    }
}

fn xdg_config_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(config_home) = env::var("XDG_CONFIG_HOME") {
        if !config_home.is_empty() {
            dirs.push(PathBuf::from(config_home));
        }
    } else if let Ok(home) = env::var("HOME") {
        if !home.is_empty() {
            dirs.push(PathBuf::from(home).join(".config"));
        }
    }

    let config_dirs = env::var("XDG_CONFIG_DIRS").unwrap_or_else(|_| "/etc/xdg".to_string());
    for entry in config_dirs.split(':').filter(|s| !s.is_empty()) {
        dirs.push(PathBuf::from(entry));
    }
    dirs
}

fn xdg_application_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(data_home) = env::var("XDG_DATA_HOME") {
        if !data_home.is_empty() {
            dirs.push(PathBuf::from(data_home).join("applications"));
        }
    } else if let Ok(home) = env::var("HOME") {
        if !home.is_empty() {
            dirs.push(PathBuf::from(home).join(".local/share/applications"));
        }
    }

    let data_dirs =
        env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".to_string());
    for entry in data_dirs.split(':').filter(|s| !s.is_empty()) {
        dirs.push(PathBuf::from(entry).join("applications"));
    }
    dirs
}

fn current_desktop_names() -> Vec<String> {
    env::var("XDG_CURRENT_DESKTOP")
        .unwrap_or_default()
        .split(':')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .collect()
}

fn parse_blacklist_rc(content: &str) -> HashSet<String> {
    let mut in_applications_group = false;
    let mut result = HashSet::new();

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            let group = &line[1..line.len() - 1];
            in_applications_group = group.trim() == "Applications";
            continue;
        }
        if !in_applications_group {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            if key.trim() == "blacklist" {
                for item in value.split(',') {
                    let trimmed = item.trim();
                    if !trimmed.is_empty() {
                        result.insert(trimmed.to_string());
                    }
                }
            }
        }
    }

    result
}

fn collect_desktop_entries(
    dir: &Path,
    current_desktops: &[String],
    seen_ids: &mut HashSet<String>,
    services: &mut Vec<ServiceEntry>,
) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_desktop_entries(&path, current_desktops, seen_ids, services);
            continue;
        }
        if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
            continue;
        }
        let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !seen_ids.insert(file_name.to_string()) {
            continue;
        }
        if let Ok(content) = fs::read_to_string(&path) {
            if let Some(service) = parse_desktop_file(&path, &content, current_desktops) {
                services.push(service);
            }
        }
    }
}

fn parse_desktop_file(
    path: &Path,
    content: &str,
    current_desktops: &[String],
) -> Option<ServiceEntry> {
    let mut in_desktop_entry = false;
    let mut entry_type = String::new();
    let mut name = String::new();
    let mut icon = String::new();
    let mut exec = String::new();
    let mut no_display = false;
    let mut hidden = false;
    let mut only_show_in: Vec<String> = Vec::new();
    let mut not_show_in: Vec<String> = Vec::new();

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_desktop_entry = &line[1..line.len() - 1] == "Desktop Entry";
            continue;
        }
        if !in_desktop_entry {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        match key {
            "Type" => entry_type = value.to_string(),
            "Name" if name.is_empty() => name = value.to_string(),
            "Icon" if icon.is_empty() => icon = value.to_string(),
            "Exec" if exec.is_empty() => exec = value.to_string(),
            "NoDisplay" => no_display = value.eq_ignore_ascii_case("true"),
            "Hidden" => hidden = value.eq_ignore_ascii_case("true"),
            "OnlyShowIn" => {
                only_show_in = value
                    .split(';')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
                    .collect();
            }
            "NotShowIn" => {
                not_show_in = value
                    .split(';')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
                    .collect();
            }
            _ => {}
        }
    }

    if entry_type != "Application" || hidden {
        return None;
    }

    let desktop_entry_name = path.file_stem()?.to_string_lossy().into_owned();
    let storage_id = path.file_name()?.to_string_lossy().into_owned();
    if name.is_empty() {
        name = desktop_entry_name.clone();
    }

    let show_on_current_platform = if !only_show_in.is_empty() {
        current_desktops
            .iter()
            .any(|d| only_show_in.iter().any(|allowed| allowed == d))
    } else if !not_show_in.is_empty() {
        !current_desktops
            .iter()
            .any(|d| not_show_in.iter().any(|disallowed| disallowed == d))
    } else {
        true
    };

    Some(ServiceEntry {
        desktop_entry_name,
        name,
        icon,
        exec,
        storage_id,
        no_display,
        show_on_current_platform,
    })
}

fn compare_case_insensitive(a: &str, b: &str) -> Ordering {
    let mut a_chars = a.chars().flat_map(char::to_lowercase);
    let mut b_chars = b.chars().flat_map(char::to_lowercase);

    loop {
        match (a_chars.next(), b_chars.next()) {
            (Some(ca), Some(cb)) => match ca.cmp(&cb) {
                Ordering::Equal => continue,
                non_eq => return non_eq,
            },
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (None, None) => return Ordering::Equal,
        }
    }
}

/// The base application list, used directly by the full app list page.
pub struct ApplicationListModel {
    application_list: Vec<Application>,
    reload_interval: Duration,
    reload_timer_deadline: Option<Instant>,
    pending_events: Vec<ModelEvent>,
    backend: Box<dyn ApplicationTraderBackend>,
}

impl Default for ApplicationListModel {
    fn default() -> Self {
        Self::new()
    }
}

impl ApplicationListModel {
    /// Creates a new [`ApplicationListModel`] configured with the 100ms single-shot reload timer.
    pub fn new() -> Self {
        Self::with_backend(SystemApplicationTraderBackend)
    }

    /// Creates a new [`ApplicationListModel`] with a custom [`ApplicationTraderBackend`].
    pub fn with_backend<B: ApplicationTraderBackend + 'static>(backend: B) -> Self {
        Self {
            application_list: Vec::new(),
            reload_interval: Duration::from_millis(100),
            reload_timer_deadline: None,
            pending_events: Vec::new(),
            backend: Box::new(backend),
        }
    }

    /// Returns the process-wide singleton instance, matching `ApplicationListModel::self()`.
    pub fn self_instance() -> &'static Mutex<ApplicationListModel> {
        static INSTANCE: OnceLock<Mutex<ApplicationListModel>> = OnceLock::new();
        INSTANCE.get_or_init(|| Mutex::new(ApplicationListModel::new()))
    }

    /// Alias for [`ApplicationListModel::self_instance`].
    pub fn instance() -> &'static Mutex<ApplicationListModel> {
        Self::self_instance()
    }

    /// Returns the mapping of model role IDs to role names (`{ApplicationRole: "application"}`).
    pub fn role_names(&self) -> HashMap<i32, String> {
        let mut roles = HashMap::new();
        roles.insert(APPLICATION_ROLE, "application".to_string());
        roles
    }

    /// Slot invoked when the KSycoca database changes (reloads the application list).
    pub fn sycoca_db_changed(&mut self) {
        self.load_applications();
    }

    /// Handles a `KSycoca::databaseChanged` notification by starting/restarting the 100ms single-shot timer.
    pub fn on_sycoca_database_changed(&mut self) {
        self.reload_timer_deadline = Some(Instant::now() + self.reload_interval);
    }

    /// Processes pending single-shot reload timer expiration.
    pub fn process_pending_events(&mut self) {
        if let Some(deadline) = self.reload_timer_deadline {
            if Instant::now() >= deadline {
                self.reload_timer_deadline = None;
                self.sycoca_db_changed();
            }
        }
    }

    /// Returns `true` if a debounced reload timer is currently armed.
    pub fn is_reload_pending(&self) -> bool {
        self.reload_timer_deadline.is_some()
    }

    /// Returns the debounce interval (`100ms`) used for sycoca database reload notifications.
    pub fn reload_interval(&self) -> Duration {
        self.reload_interval
    }

    /// Reloads, filters, and sorts applications case-insensitively by name.
    pub fn load_applications(&mut self) {
        let blacklist = self.backend.read_blacklist();

        let filter = |service: &ServiceEntry| -> bool {
            if service.no_display() {
                return false;
            }

            if !service.show_on_current_platform() {
                return false;
            }

            if blacklist.contains(service.desktop_entry_name()) {
                return false;
            }

            true
        };

        self.pending_events.push(ModelEvent::ModelAboutToBeReset);

        self.application_list.clear();

        let apps = self.backend.query_services();
        let mut unordered_list: Vec<Application> = apps
            .into_iter()
            .filter(filter)
            .map(Application::new)
            .collect();

        unordered_list.sort_by(|a1, a2| compare_case_insensitive(a1.name(), a2.name()));

        self.application_list.extend(unordered_list);

        self.pending_events.push(ModelEvent::ModelReset);
    }

    /// Returns the data for the given [`ModelIndex`] and role.
    pub fn data(&self, index: ModelIndex, _role: i32) -> ModelValue {
        if !index.is_valid() {
            return ModelValue::Invalid;
        }

        let Ok(row) = usize::try_from(index.row()) else {
            return ModelValue::Invalid;
        };

        match self.application_list.get(row) {
            Some(app) => ModelValue::Application(app.clone()),
            None => ModelValue::Invalid,
        }
    }

    /// Returns the number of rows under `parent` (0 for valid parent indexes).
    pub fn row_count(&self, parent: ModelIndex) -> i32 {
        if parent.is_valid() {
            return 0;
        }

        self.application_list.len() as i32
    }

    /// Returns a slice of the loaded applications.
    pub fn applications(&self) -> &[Application] {
        &self.application_list
    }

    /// Drains and returns queued model reset events.
    pub fn take_events(&mut self) -> Vec<ModelEvent> {
        std::mem::take(&mut self.pending_events)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    struct MockBackend {
        blacklist: HashSet<String>,
        services: Vec<ServiceEntry>,
    }

    impl ApplicationTraderBackend for MockBackend {
        fn read_blacklist(&self) -> HashSet<String> {
            self.blacklist.clone()
        }

        fn query_services(&self) -> Vec<ServiceEntry> {
            self.services.clone()
        }
    }

    #[test]
    fn role_names_matches_qt_role() {
        let model = ApplicationListModel::with_backend(MockBackend {
            blacklist: HashSet::new(),
            services: Vec::new(),
        });
        let roles = model.role_names();
        assert_eq!(
            roles.get(&APPLICATION_ROLE).map(String::as_str),
            Some("application")
        );
        assert_eq!(APPLICATION_ROLE, 257);
    }

    #[test]
    fn load_applications_filters_and_sorts_case_insensitively() {
        let mut hidden = ServiceEntry::new("hidden.app", "Alpha Hidden", "icon", "alpha");
        hidden.no_display = true;

        let mut wrong_platform = ServiceEntry::new("wrong.platform", "Beta Wrong", "icon", "beta");
        wrong_platform.show_on_current_platform = false;

        let blacklisted =
            ServiceEntry::new("blacklisted.app", "Gamma Blacklisted", "icon", "gamma");
        let zed = ServiceEntry::new("zed.app", "zeta", "icon-z", "zeta");
        let alpha = ServiceEntry::new("alpha.app", "Alpha", "icon-a", "alpha");
        let beta = ServiceEntry::new("beta.app", "beta", "icon-b", "beta");

        let mut blacklist = HashSet::new();
        blacklist.insert("blacklisted.app".to_string());

        let mut model = ApplicationListModel::with_backend(MockBackend {
            blacklist,
            services: vec![hidden, wrong_platform, blacklisted, zed, alpha, beta],
        });

        model.load_applications();

        assert_eq!(
            model.take_events(),
            vec![ModelEvent::ModelAboutToBeReset, ModelEvent::ModelReset]
        );
        assert_eq!(model.row_count(ModelIndex::invalid()), 3);
        assert_eq!(model.row_count(ModelIndex::new(0, 0)), 0);

        let names: Vec<&str> = model.applications().iter().map(Application::name).collect();
        assert_eq!(names, vec!["Alpha", "beta", "zeta"]);

        assert_eq!(
            model.data(ModelIndex::invalid(), APPLICATION_ROLE),
            ModelValue::Invalid
        );
        assert_eq!(
            model.data(ModelIndex::new(99, 0), APPLICATION_ROLE),
            ModelValue::Invalid
        );
        match model.data(ModelIndex::new(1, 0), APPLICATION_ROLE) {
            ModelValue::Application(app) => assert_eq!(app.name(), "beta"),
            ModelValue::Invalid => panic!("expected valid application at row 1"),
        }
    }

    #[test]
    fn sycoca_debounce_timer_triggers_reload() {
        let mut model = ApplicationListModel::with_backend(MockBackend {
            blacklist: HashSet::new(),
            services: vec![ServiceEntry::new("app.one", "App One", "icon", "app1")],
        });
        assert_eq!(model.reload_interval(), Duration::from_millis(100));

        model.on_sycoca_database_changed();
        assert!(model.is_reload_pending());
        assert_eq!(model.row_count(ModelIndex::invalid()), 0);

        thread::sleep(Duration::from_millis(115));
        model.process_pending_events();

        assert!(!model.is_reload_pending());
        assert_eq!(model.row_count(ModelIndex::invalid()), 1);
    }

    #[test]
    fn parses_blacklist_and_desktop_entries() {
        let rc = "[General]\nfoo=bar\n[Applications]\nblacklist=org.kde.kwrite, com.example.App\n";
        let bl = parse_blacklist_rc(rc);
        assert!(bl.contains("org.kde.kwrite"));
        assert!(bl.contains("com.example.App"));
        assert!(!bl.contains("bar"));

        let desktop = "[Desktop Entry]\nType=Application\nName=KWrite\nIcon=kwrite\nExec=kwrite %F\nOnlyShowIn=KDE;\n";
        let entry = parse_desktop_file(
            Path::new("/usr/share/applications/org.kde.kwrite.desktop"),
            desktop,
            &["KDE".to_string()],
        )
        .expect("valid desktop entry");
        assert_eq!(entry.desktop_entry_name(), "org.kde.kwrite");
        assert_eq!(entry.name, "KWrite");
        assert!(!entry.no_display());
        assert!(entry.show_on_current_platform());
    }
}
