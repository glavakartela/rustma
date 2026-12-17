// DEPS: slint = "1"
// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2023 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: LGPL-2.0-or-later

use std::cell::RefCell;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{self, TryRecvError};
use std::time::Duration;

use slint::ComponentHandle;

use crate::initialstart_system as system;

const APPLICATION_DOMAIN: &str = "plasma_org.kde.plasma.mobileinitialstart";
#[cfg(test)]
const CONFIG_FILE: &str = "plasmamobilerc";
const INITIAL_START_CONFIG_GROUP: &str = "InitialStart";
const WINDOW_ICON_NAME: &str = "start-here-symbolic";

const WIZARD_MODULE_ORDER: [&str; 6] = [
    "org.kde.plasma.mobileinitialstart.prepare",
    "org.kde.plasma.mobileinitialstart.time",
    "org.kde.plasma.mobileinitialstart.wifi",
    "org.kde.plasma.mobileinitialstart.cellular",
    "org.kde.plasma.mobileinitialstart.systemnavigation",
    "org.kde.plasma.mobileinitialstart.finished",
];

mod initialstart_ui {
    include!(concat!(env!("OUT_DIR"), "/initialstart.rs"));
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Author {
    pub name: String,
    pub task: String,
    pub email: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum License {
    Gpl,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AboutData {
    pub component_name: String,
    pub display_name: String,
    pub version: String,
    pub short_description: String,
    pub license: License,
    pub copyright_statement: String,
    pub authors: Vec<Author>,
}

impl AboutData {
    pub fn new(
        component_name: impl Into<String>,
        display_name: impl Into<String>,
        version: impl Into<String>,
        short_description: impl Into<String>,
        license: License,
        copyright_statement: impl Into<String>,
    ) -> Self {
        Self {
            component_name: component_name.into(),
            display_name: display_name.into(),
            version: version.into(),
            short_description: short_description.into(),
            license,
            copyright_statement: copyright_statement.into(),
            authors: Vec::new(),
        }
    }

    pub fn add_author(
        &mut self,
        name: impl Into<String>,
        task: impl Into<String>,
        email: impl Into<String>,
    ) {
        self.authors.push(Author {
            name: name.into(),
            task: task.into(),
            email: email.into(),
        });
    }

    pub fn setup_command_line(&self, parser: &mut CommandLineParser) {
        parser.add_option(CommandLineOption {
            name: "help".to_string(),
            description: "Displays help on commandline options.".to_string(),
        });
        parser.add_option(CommandLineOption {
            name: "version".to_string(),
            description: "Displays version information.".to_string(),
        });
    }

    pub fn process_command_line(&self, parser: &CommandLineParser) -> Option<i32> {
        if parser.is_set("help") {
            println!("{} {}", self.component_name, self.version);
            for opt in &parser.options {
                println!("  --{:<18} {}", opt.name, opt.description);
            }
            return Some(0);
        }
        if parser.is_set("version") {
            println!("{} {}", self.display_name, self.version);
            return Some(0);
        }
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandLineOption {
    pub name: String,
    pub description: String,
}

#[derive(Debug, Default, Clone)]
pub struct CommandLineParser {
    options: Vec<CommandLineOption>,
    set_options: Vec<String>,
}

impl CommandLineParser {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_option(&mut self, option: CommandLineOption) {
        self.options.push(option);
    }

    pub fn process<I, S>(&mut self, args: I)
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        self.set_options.clear();
        for arg in args.into_iter().skip(1) {
            let s = arg.as_ref();
            if let Some(name) = s.strip_prefix("--") {
                if self.options.iter().any(|o| o.name == name)
                    && !self.set_options.iter().any(|existing| existing == name)
                {
                    self.set_options.push(name.to_string());
                }
            } else if s == "-h" && self.options.iter().any(|o| o.name == "help") {
                self.set_options.push("help".to_string());
            } else if s == "-v" && self.options.iter().any(|o| o.name == "version") {
                self.set_options.push("version".to_string());
            }
        }
    }

    pub fn is_set(&self, name: &str) -> bool {
        self.set_options.iter().any(|opt| opt == name)
    }
}

pub fn create_parser() -> Box<CommandLineParser> {
    let mut parser = Box::new(CommandLineParser::new());
    parser.add_option(CommandLineOption {
        name: "test-wizard".to_string(),
        description: "Opens the initial start wizard without modifying configuration".to_string(),
    });
    parser.add_option(CommandLineOption {
        name: "fullscreen".to_string(),
        description: "Show the wizard as a full-screen surface".to_string(),
    });
    parser
}

// NOTE(port): Local mirror of initialstart/settings.cpp because crate::initialstart_settings is not ported yet.
struct Settings {
    config_path: PathBuf,
}

impl Settings {
    fn new() -> Self {
        let config_dir = env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
            .unwrap_or_else(|| PathBuf::from("."));

        // Keep the Slint port's first-run marker separate from the system
        // Plasma Mobile configuration. Otherwise a machine that already used
        // Plasma Mobile reports the wizard as completed and the port skips it.
        Self {
            config_path: config_dir
                .join("plasma-mobile-rust")
                .join("initialstart.conf"),
        }
    }

    fn should_start_wizard(&self) -> bool {
        // This standalone Slint port does not require PLASMA_PLATFORM=phone to show its wizard.
        !self.read_wizard_run()
    }

    fn read_wizard_run(&self) -> bool {
        let Ok(contents) = fs::read_to_string(&self.config_path) else {
            return false;
        };
        let mut in_group = false;
        for raw_line in contents.lines() {
            let line = raw_line.trim();
            if line.starts_with('[') && line.ends_with(']') {
                in_group = &line[1..line.len() - 1] == INITIAL_START_CONFIG_GROUP;
                continue;
            }
            if in_group {
                if let Some((key, val)) = line.split_once('=') {
                    if key.trim() == "wizardRun" {
                        return val.trim().eq_ignore_ascii_case("true");
                    }
                }
            }
        }
        false
    }

    fn set_wizard_finished(&self) {
        if let Some(parent) = self.config_path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let existing = fs::read_to_string(&self.config_path).unwrap_or_default();
        let updated = upsert_ini_entry(&existing, INITIAL_START_CONFIG_GROUP, "wizardRun", "true");
        let _ = fs::write(&self.config_path, updated);
    }
}

fn upsert_ini_entry(contents: &str, group: &str, key: &str, value: &str) -> String {
    let mut out = Vec::new();
    let mut in_target = false;
    let mut found_group = false;
    let mut wrote_key = false;

    for raw_line in contents.lines() {
        let trimmed = raw_line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if in_target && !wrote_key {
                out.push(format!("{key}={value}"));
                wrote_key = true;
            }
            in_target = &trimmed[1..trimmed.len() - 1] == group;
            if in_target {
                found_group = true;
            }
            out.push(raw_line.to_string());
            continue;
        }
        if in_target {
            if let Some((existing_key, _)) = trimmed.split_once('=') {
                if existing_key.trim() == key {
                    out.push(format!("{key}={value}"));
                    wrote_key = true;
                    continue;
                }
            }
        }
        out.push(raw_line.to_string());
    }

    if in_target && !wrote_key {
        out.push(format!("{key}={value}"));
        wrote_key = true;
    }

    if !found_group {
        if !out.is_empty() && !out.last().is_some_and(String::is_empty) {
            out.push(String::new());
        }
        out.push(format!("[{group}]"));
        out.push(format!("{key}={value}"));
    } else if !wrote_key {
        out.push(format!("{key}={value}"));
    }

    let mut result = out.join("\n");
    result.push('\n');
    result
}

#[derive(Debug, Clone)]
struct WizardStep {
    plugin_id: String,
    title: String,
}

// NOTE(port): Local mirror of initialstart/wizard.cpp because crate::initialstart_wizard is not ported yet.
struct Wizard {
    testing_mode: bool,
    steps: Vec<WizardStep>,
    settings: Settings,
}

impl Wizard {
    fn new(settings: Settings) -> Self {
        Self {
            testing_mode: false,
            steps: Vec::new(),
            settings,
        }
    }

    fn set_testing_mode(&mut self, testing_mode: bool) {
        self.testing_mode = testing_mode;
    }

    fn load(&mut self) {
        let mut loaded: Vec<WizardStep> = discover_initialstart_packages();
        if loaded.is_empty() {
            loaded = WIZARD_MODULE_ORDER
                .iter()
                .map(|id| WizardStep {
                    plugin_id: (*id).to_string(),
                    title: default_step_title(id).to_string(),
                })
                .collect();
        }
        loaded.sort_by_key(|step| {
            WIZARD_MODULE_ORDER
                .iter()
                .position(|id| *id == step.plugin_id)
                .unwrap_or(usize::MAX)
        });
        // The cellular module only makes sense when ModemManager actually
        // reports a modem, which is also what the original module's
        // `available` property does.
        let force_cellular = env::var_os("PLASMA_MOBILE_DEBUG_CELLULAR").is_some();
        loaded.retain(|step| {
            step.plugin_id != "org.kde.plasma.mobileinitialstart.cellular"
                || force_cellular
                || system::cellular_info().is_some()
        });
        self.steps = loaded;
    }

    fn wizard_finished(&self) {
        if !self.testing_mode {
            self.settings.set_wizard_finished();
        }
        let _ = slint::quit_event_loop();
    }
}

fn default_step_title(plugin_id: &str) -> &'static str {
    match plugin_id {
        "org.kde.plasma.mobileinitialstart.prepare" => "Before we get started…",
        "org.kde.plasma.mobileinitialstart.time" => "Time and Date",
        "org.kde.plasma.mobileinitialstart.wifi" => "Network",
        "org.kde.plasma.mobileinitialstart.cellular" => "Cellular",
        "org.kde.plasma.mobileinitialstart.systemnavigation" => "System Navigation",
        "org.kde.plasma.mobileinitialstart.finished" => "Complete!",
        _ => "Initial Start",
    }
}

fn default_step_description(plugin_id: &str) -> &'static str {
    match plugin_id {
        "org.kde.plasma.mobileinitialstart.prepare" => {
            "Getting your device ready. This will only take a moment."
        }
        "org.kde.plasma.mobileinitialstart.time" => {
            "Set the time zone and date so your clock and calendar are correct."
        }
        "org.kde.plasma.mobileinitialstart.wifi" => "Connect to a wireless network to get online.",
        "org.kde.plasma.mobileinitialstart.cellular" => {
            "Configure mobile data and network options."
        }
        "org.kde.plasma.mobileinitialstart.systemnavigation" => {
            "Choose how you navigate between apps and the home screen."
        }
        "org.kde.plasma.mobileinitialstart.finished" => {
            "All set! Your Plasma Mobile device is ready to use."
        }
        _ => "Configure this part of your device.",
    }
}

fn generic_data_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(data_home) = env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        dirs.push(PathBuf::from(data_home));
    } else if let Some(home) = env::var_os("HOME") {
        dirs.push(PathBuf::from(home).join(".local/share"));
    }
    let data_dirs = env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".to_string());
    for entry in data_dirs.split(':').filter(|s| !s.is_empty()) {
        dirs.push(PathBuf::from(entry));
    }
    dirs
}

fn discover_initialstart_packages() -> Vec<WizardStep> {
    let mut steps = Vec::new();
    for base in generic_data_dirs() {
        let pkg_dir = base.join("plasma/mobileinitialstart");
        let Ok(entries) = fs::read_dir(&pkg_dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let Some(plugin_id) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if steps.iter().any(|s: &WizardStep| s.plugin_id == plugin_id) {
                continue;
            }
            steps.push(WizardStep {
                plugin_id: plugin_id.to_string(),
                title: default_step_title(plugin_id).to_string(),
            });
        }
    }
    steps
}

fn locate_wallpaper(dark_theme: bool, is_landscape: bool) -> Option<PathBuf> {
    let img_file = if is_landscape {
        "5120x2880.png"
    } else {
        "1440x2960.png"
    };
    let dark_rel = Path::new("wallpapers/Next/contents/images_dark").join(img_file);
    let light_rel = Path::new("wallpapers/Next/contents/images").join(img_file);

    for base in generic_data_dirs() {
        if dark_theme {
            let candidate = base.join(&dark_rel);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        let candidate = base.join(&light_rel);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn read_distro_name() -> String {
    let Ok(os_release) = fs::read_to_string("/etc/os-release") else {
        return String::new();
    };
    let mut pretty = None;
    for line in os_release.lines() {
        if let Some(value) = line.strip_prefix("NAME=") {
            let name = value.trim_matches('"').trim();
            if !name.is_empty() {
                return name.to_string();
            }
        } else if let Some(value) = line.strip_prefix("PRETTY_NAME=") {
            pretty = Some(value.trim_matches('"').trim().to_string());
        }
    }
    pretty.unwrap_or_default()
}

fn read_distro_id() -> String {
    let Ok(os_release) = fs::read_to_string("/etc/os-release") else {
        return String::new();
    };
    for line in os_release.lines() {
        if let Some(value) = line.strip_prefix("ID=") {
            return value.trim_matches('"').to_lowercase();
        }
    }
    String::new()
}

fn distro_color() -> slint::Color {
    let (r, g, b) = match read_distro_id().as_str() {
        "arch" | "archarm" | "artix" => (0x17, 0x93, 0xd1),
        "endeavouros" => (0x7b, 0x3f, 0x9e),
        "fedora" => (0x51, 0xa2, 0xda),
        "ubuntu" => (0xe9, 0x54, 0x20),
        "debian" => (0xd7, 0x0a, 0x53),
        "opensuse" | "opensuse-tumbleweed" | "opensuse-leap" | "suse" => (0x73, 0xba, 0x25),
        "manjaro" | "manjaro-arm" => (0x35, 0xbf, 0xa4),
        "linuxmint" | "mint" => (0x87, 0xcf, 0x3e),
        "kde" | "neon" | "kde-neon" => (0x1d, 0x99, 0xf3),
        "pop" => (0x48, 0xb9, 0xc7),
        "gentoo" => (0x54, 0x48, 0x7e),
        "void" => (0x47, 0x8c, 0x61),
        "nixos" => (0x52, 0x7c, 0xbd),
        _ => (0xff, 0xff, 0xff),
    };
    slint::Color::from_rgb_u8(r, g, b)
}

pub fn run_with_args<I, S>(args: I) -> i32
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let _domain = APPLICATION_DOMAIN;
    let _icon_name = WINDOW_ICON_NAME;

    let mut about_data = AboutData::new(
        "plasma-mobile-initial-start",
        "Initial Start",
        env!("CARGO_PKG_VERSION"),
        "",
        License::Gpl,
        "© 2026 KDE Community",
    );
    about_data.add_author("Devin Lin", "", "devin@kde.org");

    let mut parser = create_parser();
    about_data.setup_command_line(&mut parser);
    parser.process(args);
    if let Some(exit_code) = about_data.process_command_line(&parser) {
        return exit_code;
    }

    let settings = Settings::new();
    let test_wizard = parser.is_set("test-wizard");
    let fullscreen = parser.is_set("fullscreen")
        || env::var("PLASMA_MOBILE_DE")
            .map(|v| v == "1")
            .unwrap_or(false);
    if !test_wizard && !settings.should_start_wizard() {
        eprintln!("Initial Start has already been completed; skipping the wizard.");
        return 0;
    }

    let wizard = Rc::new(RefCell::new(Wizard::new(settings)));
    wizard.borrow_mut().set_testing_mode(test_wizard);
    wizard.borrow_mut().load();

    let ui_steps: Vec<initialstart_ui::WizardStep> = wizard
        .borrow()
        .steps
        .iter()
        .enumerate()
        .map(|(index, step)| initialstart_ui::WizardStep {
            id: step.plugin_id.clone().into(),
            name: step.title.clone().into(),
            description: default_step_description(&step.plugin_id).into(),
            active_index: index as i32,
        })
        .collect();

    let window = match initialstart_ui::Main::new() {
        Ok(win) => win,
        Err(err) => {
            eprintln!("Failed to create Initial Start window: {err}");
            return 1;
        }
    };

    let all_time_zones = system::available_time_zones();
    let time_zone_model: Rc<slint::VecModel<slint::SharedString>> = Rc::new(slint::VecModel::from(
        all_time_zones
            .iter()
            .map(|zone| slint::SharedString::from(zone.as_str()))
            .collect::<Vec<_>>(),
    ));

    window.set_distro_name(read_distro_name().into());
    window.set_distro_color(distro_color());
    window.set_steps(slint::ModelRc::new(slint::VecModel::from(ui_steps)));
    window.set_current_index(0);
    window.set_showing_landing(true);
    window.window().set_fullscreen(fullscreen);

    // Development aid: render a specific step directly, without clicking
    // through the wizard. Handy for screenshots and visual checks.
    if let Ok(preview) = env::var("PLASMA_INITIAL_START_PREVIEW") {
        if let Ok(step) = preview.parse::<i32>() {
            window.set_current_index(step);
            window.set_showing_landing(false);
        }
    }

    let initial_dark_mode = if env::var_os("PLASMA_MOBILE_DEBUG_LIGHT").is_some() {
        false
    } else {
        system::is_dark_mode()
    };
    window.set_dark_mode(initial_dark_mode);
    match system::brightness() {
        Some((current, maximum)) => {
            window.set_brightness_available(true);
            window.set_brightness((current / maximum * 100.0).clamp(1.0, 100.0));
        }
        None => window.set_brightness_available(false),
    }

    // Display scaling options matching PrepareUtil::scalingOptions
    let scaling_labels: Vec<slint::SharedString> = system::SCALING_OPTIONS
        .iter()
        .map(|pct| slint::SharedString::from(format!("{pct}%")))
        .collect();
    window.set_scaling_options(slint::ModelRc::new(slint::VecModel::from(scaling_labels)));
    let current_scale = system::display_scaling();
    let scaling_idx = system::SCALING_OPTIONS
        .iter()
        .enumerate()
        .min_by_key(|(_, opt)| (**opt - current_scale).abs())
        .map(|(i, _)| i as i32)
        .unwrap_or(2);
    window.set_current_scaling_index(scaling_idx);
    if env::var_os("PLASMA_MOBILE_DEBUG_SCALING_DIALOG").is_some() {
        window.set_scaling_dialog_open(true);
    }

    window.set_is_24_hour_time(system::is_24_hour_time());
    window.set_time_zones(slint::ModelRc::new(time_zone_model.clone()));
    window.set_current_time_zone(system::current_time_zone().into());

    if env::var_os("PLASMA_MOBILE_DEBUG_WIFI_SAMPLE").is_some() {
        window.set_wifi_available(true);
        window.set_wireless_enabled(true);
        let sample_saved = vec![initialstart_ui::WifiNetwork {
            ssid: "KB_36_5G".into(),
            signal: 88,
            secure: true,
            connected: true,
            saved: true,
        }];
        let sample_available = vec![
            initialstart_ui::WifiNetwork {
                ssid: "KB_36_EXT".into(),
                signal: 78,
                secure: true,
                connected: false,
                saved: false,
            },
            initialstart_ui::WifiNetwork {
                ssid: "KB_36".into(),
                signal: 65,
                secure: true,
                connected: false,
                saved: false,
            },
            initialstart_ui::WifiNetwork {
                ssid: "Cafe_Free_WiFi".into(),
                signal: 52,
                secure: false,
                connected: false,
                saved: false,
            },
            initialstart_ui::WifiNetwork {
                ssid: "RENCH".into(),
                signal: 38,
                secure: true,
                connected: false,
                saved: false,
            },
            initialstart_ui::WifiNetwork {
                ssid: "Simona_5G".into(),
                signal: 18,
                secure: true,
                connected: false,
                saved: false,
            },
        ];
        window.set_wifi_saved_networks(slint::ModelRc::new(slint::VecModel::from(sample_saved)));
        window.set_wifi_networks(slint::ModelRc::new(slint::VecModel::from(sample_available)));
    } else {
        window.set_wifi_available(system::wifi_available());
        window.set_wireless_enabled(system::wifi_enabled());
        let saved_ssids = system::saved_wifi_ssids();
        let (saved_nets, avail_nets) = split_ui_wifi_networks(system::wifi_networks(false), &saved_ssids);
        window.set_wifi_saved_networks(slint::ModelRc::new(slint::VecModel::from(saved_nets)));
        window.set_wifi_networks(slint::ModelRc::new(slint::VecModel::from(avail_nets)));
    }
    if env::var_os("PLASMA_MOBILE_DEBUG_WIFI_DIALOG").is_some() {
        window.set_wifi_dialog_ssid("KB_36_5G".into());
        window.set_wifi_dialog_password("".into());
        window.set_wifi_dialog_open(true);
    }

    window.set_navigation_panel_enabled(system::navigation_panel_enabled());

    refresh_status(&window);
    let status_timer = slint::Timer::default();
    {
        let weak = window.as_weak();
        status_timer.start(
            slint::TimerMode::Repeated,
            Duration::from_secs(10),
            move || {
                if let Some(ui) = weak.upgrade() {
                    refresh_status(&ui);
                }
            },
        );
    }

    let cellular_modem = Rc::new(RefCell::new(None::<String>));
    if env::var_os("PLASMA_MOBILE_DEBUG_CELLULAR").is_some() {
        window.set_cellular_available(true);
        window.set_cellular_sim_empty(false);
        window.set_cellular_needs_apn(false);
        window.set_cellular_data_supported(true);
        window.set_cellular_carrier("Kyivstar".into());
        window.set_cellular_enabled(true);
        let sample_profiles = vec![
            initialstart_ui::CellularProfile {
                uni: "sample-1".into(),
                name: "Kyivstar Internet".into(),
                apn: "internet".into(),
                username: "".into(),
                password: "".into(),
                network_type: "4G/3G/2G".into(),
                active: true,
            },
            initialstart_ui::CellularProfile {
                uni: "sample-2".into(),
                name: "Kyivstar MMS".into(),
                apn: "mms.kyivstar.net".into(),
                username: "".into(),
                password: "".into(),
                network_type: "4G/3G/2G".into(),
                active: false,
            },
        ];
        window.set_cellular_profiles(slint::ModelRc::new(slint::VecModel::from(sample_profiles)));
    } else if let Some(info) = system::cellular_info() {
        let profiles = to_ui_cellular_profiles(system::cellular_profiles());
        window.set_cellular_available(true);
        window.set_cellular_sim_empty(false);
        window.set_cellular_needs_apn(profiles.is_empty());
        window.set_cellular_data_supported(!profiles.is_empty());
        window.set_cellular_carrier(info.carrier.clone().into());
        window.set_cellular_enabled(info.enabled);
        window.set_cellular_profiles(slint::ModelRc::new(slint::VecModel::from(profiles)));
        *cellular_modem.borrow_mut() = Some(info.modem_id);
    }

    let is_landscape = env::var("PLASMA_MOBILE_WIDTH")
        .ok()
        .and_then(|v| v.parse::<f32>().ok())
        .zip(
            env::var("PLASMA_MOBILE_HEIGHT")
                .ok()
                .and_then(|v| v.parse::<f32>().ok()),
        )
        .is_some_and(|(w, h)| w >= h);

    if let Some(wallpaper_path) = locate_wallpaper(initial_dark_mode, is_landscape) {
        if let Ok(image) = slint::Image::load_from_path(&wallpaper_path) {
            window.set_wallpaper(image);
        }
    }

    // -- Prepare ---------------------------------------------------------
    {
        let weak = window.as_weak();
        window.on_dark_mode_changed(move |dark| {
            system::set_dark_mode(dark);
            if let Some(ui) = weak.upgrade() {
                if let Some(wallpaper_path) = locate_wallpaper(dark, is_landscape) {
                    if let Ok(image) = slint::Image::load_from_path(&wallpaper_path) {
                        ui.set_wallpaper(image);
                    }
                }
            }
        });
    }

    window.on_scaling_changed(move |idx| {
        if let Some(&percent) = system::SCALING_OPTIONS.get(idx as usize) {
            std::thread::spawn(move || {
                let _ = system::set_display_scaling(percent);
            });
        }
    });

    // -- Time ------------------------------------------------------------
    {
        let weak = window.as_weak();
        window.on_toggle_24_hour_time(move |enabled| {
            system::set_24_hour_time(enabled);
            if let Some(ui) = weak.upgrade() {
                ui.set_clock_text(system::clock_text().into());
            }
        });
    }

    {
        let all_time_zones = all_time_zones.clone();
        let time_zone_model = time_zone_model.clone();
        window.on_time_zone_filter_changed(move |filter| {
            let needle = filter.to_lowercase();
            let filtered: Vec<slint::SharedString> = all_time_zones
                .iter()
                .filter(|zone| needle.is_empty() || zone.to_lowercase().contains(&needle))
                .map(|zone| slint::SharedString::from(zone.as_str()))
                .collect();
            time_zone_model.set_vec(filtered);
        });
    }

    {
        let weak = window.as_weak();
        window.on_time_zone_selected(move |time_zone| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            match system::set_time_zone(time_zone.as_str()) {
                Ok(()) => {
                    ui.set_current_time_zone(time_zone.clone());
                    ui.set_time_zone_status("Time zone updated".into());
                    ui.set_time_zone_status_error(false);
                    ui.set_clock_text(system::clock_text().into());
                }
                Err(error) => {
                    ui.set_time_zone_status(
                        format!("Could not change the time zone: {error}").into(),
                    );
                    ui.set_time_zone_status_error(true);
                }
            }
        });
    }

    // -- Network ---------------------------------------------------------
    {
        let weak = window.as_weak();
        window.on_wifi_scan(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            ui.set_wifi_status("Scanning for networks…".into());
            ui.set_wifi_status_error(false);
            let networks = system::wifi_networks(true);
            let count = networks.len();
            ui.set_wireless_enabled(system::wifi_enabled());
            let saved_ssids = system::saved_wifi_ssids();
            let (saved_nets, avail_nets) = split_ui_wifi_networks(networks, &saved_ssids);
            ui.set_wifi_saved_networks(slint::ModelRc::new(slint::VecModel::from(saved_nets)));
            ui.set_wifi_networks(slint::ModelRc::new(slint::VecModel::from(avail_nets)));
            if count == 0 {
                ui.set_wifi_status("No networks found".into());
            } else {
                ui.set_wifi_status(format!("{count} networks found").into());
            }
        });
    }

    let pending_connection: Rc<RefCell<Option<mpsc::Receiver<Result<(), String>>>>> =
        Rc::new(RefCell::new(None));

    {
        let weak = window.as_weak();
        let pending_connection = pending_connection.clone();
        window.on_wifi_connect(move |ssid, password| {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            if ui.get_wifi_connecting() {
                return;
            }
            ui.set_wifi_connecting(true);
            ui.set_wifi_status(format!("Connecting to {ssid}…").into());
            ui.set_wifi_status_error(false);

            let (sender, receiver) = mpsc::channel();
            *pending_connection.borrow_mut() = Some(receiver);
            let ssid = ssid.to_string();
            let password = password.to_string();
            std::thread::spawn(move || {
                let _ = sender.send(system::connect_wifi(&ssid, &password));
            });
        });
    }

    let pending_brightness = Rc::new(RefCell::new(None::<mpsc::Receiver<()>>));
    {
        let pending_brightness = pending_brightness.clone();
        window.on_brightness_changed(move |percent| {
            let (sender, receiver) = mpsc::channel();
            *pending_brightness.borrow_mut() = Some(receiver);
            std::thread::spawn(move || {
                system::set_brightness_percent(percent);
                let _ = sender.send(());
            });
        });
    }

    let poll_timer = slint::Timer::default();
    {
        let weak = window.as_weak();
        let pending_connection = pending_connection.clone();
        let pending_brightness = pending_brightness.clone();
        poll_timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(200),
            move || {
                let result = {
                    let mut slot = pending_connection.borrow_mut();
                    match slot.as_ref() {
                        Some(receiver) => match receiver.try_recv() {
                            Ok(result) => {
                                *slot = None;
                                Some(result)
                            }
                            Err(TryRecvError::Empty) => None,
                            Err(TryRecvError::Disconnected) => {
                                *slot = None;
                                Some(Err("The connection attempt stopped".to_string()))
                            }
                        },
                        None => None,
                    }
                };
                let brightness_done = {
                    let mut slot = pending_brightness.borrow_mut();
                    match slot.as_ref() {
                        Some(receiver) => match receiver.try_recv() {
                            Ok(()) | Err(TryRecvError::Disconnected) => {
                                *slot = None;
                                true
                            }
                            Err(TryRecvError::Empty) => false,
                        },
                        None => false,
                    }
                };
                if result.is_none() && !brightness_done {
                    return;
                }
                let Some(ui) = weak.upgrade() else {
                    return;
                };
                if let Some(result) = result {
                    ui.set_wifi_connecting(false);
                    match result {
                        Ok(()) => {
                            ui.set_wifi_status("Connected".into());
                            ui.set_wifi_status_error(false);
                            let saved_ssids = system::saved_wifi_ssids();
                            let (saved_nets, avail_nets) =
                                split_ui_wifi_networks(system::wifi_networks(false), &saved_ssids);
                            ui.set_wifi_saved_networks(slint::ModelRc::new(slint::VecModel::from(
                                saved_nets,
                            )));
                            ui.set_wifi_networks(slint::ModelRc::new(slint::VecModel::from(
                                avail_nets,
                            )));
                        }
                        Err(error) => {
                            ui.set_wifi_status(format!("Could not connect: {error}").into());
                            ui.set_wifi_status_error(true);
                        }
                    }
                }
            },
        );
    }

    // -- Cellular --------------------------------------------------------
    {
        let cellular_modem = cellular_modem.clone();
        window.on_cellular_toggled(move |enabled| {
            if let Some(modem_id) = cellular_modem.borrow().as_deref() {
                system::set_cellular_enabled(modem_id, enabled);
            }
        });
    }

    {
        let weak = window.as_weak();
        window.on_cellular_profile_activated(move |uni| {
            system::activate_cellular_profile(uni.as_str());
            if let Some(ui) = weak.upgrade() {
                let profiles = to_ui_cellular_profiles(system::cellular_profiles());
                ui.set_cellular_profiles(slint::ModelRc::new(slint::VecModel::from(profiles)));
            }
        });
    }

    {
        let weak = window.as_weak();
        window.on_cellular_profile_saved(move |edit_uni, name, apn, user, password, _net_type| {
            system::save_cellular_profile(
                edit_uni.as_str(),
                name.as_str(),
                apn.as_str(),
                user.as_str(),
                password.as_str(),
            );
            if let Some(ui) = weak.upgrade() {
                let profiles = to_ui_cellular_profiles(system::cellular_profiles());
                ui.set_cellular_needs_apn(profiles.is_empty());
                ui.set_cellular_data_supported(!profiles.is_empty());
                ui.set_cellular_profiles(slint::ModelRc::new(slint::VecModel::from(profiles)));
            }
        });
    }

    {
        let weak = window.as_weak();
        window.on_cellular_profile_removed(move |uni| {
            system::remove_cellular_profile(uni.as_str());
            if let Some(ui) = weak.upgrade() {
                let profiles = to_ui_cellular_profiles(system::cellular_profiles());
                ui.set_cellular_needs_apn(profiles.is_empty());
                ui.set_cellular_data_supported(!profiles.is_empty());
                ui.set_cellular_profiles(slint::ModelRc::new(slint::VecModel::from(profiles)));
            }
        });
    }

    // -- System navigation ----------------------------------------------
    window.on_navigation_panel_changed(system::set_navigation_panel_enabled);

    let wizard_finished = Rc::clone(&wizard);
    window.on_wizard_finished(move || {
        wizard_finished.borrow().wizard_finished();
    });

    // Embedded virtual keyboard typing into wizard text inputs:
    // 1 = Timezone search, 2 = Wi-Fi password, 3..=6 = Cellular APN dialog fields.
    {
        let weak = window.as_weak();
        window.on_kb_key_pressed(move |target, key| {
            let Some(w) = weak.upgrade() else { return };
            if key.as_str() == "enter" {
                w.set_kb_visible(false);
                w.set_kb_target(0);
                return;
            }
            let apply = |mut s: String, key: &str| -> String {
                match key {
                    "lang" => s,
                    "backspace" => {
                        s.pop();
                        s
                    }
                    "space" => {
                        s.push(' ');
                        s
                    }
                    other => {
                        s.push_str(other);
                        s
                    }
                }
            };
            match target {
                1 => {
                    let next = apply(w.get_time_zone_filter().to_string(), key.as_str());
                    w.set_time_zone_filter(next.clone().into());
                    w.invoke_time_zone_filter_changed(next.into());
                }
                2 => {
                    let next = apply(w.get_wifi_dialog_password().to_string(), key.as_str());
                    w.set_wifi_dialog_password(next.into());
                }
                3 => {
                    let next = apply(w.get_apn_edit_name().to_string(), key.as_str());
                    w.set_apn_edit_name(next.into());
                }
                4 => {
                    let next = apply(w.get_apn_edit_apn().to_string(), key.as_str());
                    w.set_apn_edit_apn(next.into());
                }
                5 => {
                    let next = apply(w.get_apn_edit_username().to_string(), key.as_str());
                    w.set_apn_edit_username(next.into());
                }
                6 => {
                    let next = apply(w.get_apn_edit_password().to_string(), key.as_str());
                    w.set_apn_edit_password(next.into());
                }
                _ => {}
            }
        });
    }

    let _debug_kb_timer = if env::var_os("PLASMA_MOBILE_DEBUG_KB").is_some() {
        let timer = slint::Timer::default();
        let weak = window.as_weak();
        timer.start(
            slint::TimerMode::SingleShot,
            Duration::from_millis(150),
            move || {
                if let Some(ui) = weak.upgrade() {
                    let target = if ui.get_wifi_dialog_open() { 2 } else { 1 };
                    ui.set_kb_target(target);
                    ui.set_kb_visible(true);
                }
            },
        );
        Some(timer)
    } else {
        None
    };

    // Automation hook used by the integration test: behave as if the user
    // pressed "Finish" shortly after the wizard appears.
    let _auto_finish_timer = if env::var_os("PLASMA_INITIAL_START_AUTO_FINISH").is_some() {
        let timer = slint::Timer::default();
        let weak = window.as_weak();
        timer.start(
            slint::TimerMode::SingleShot,
            Duration::from_millis(300),
            move || {
                if let Some(ui) = weak.upgrade() {
                    ui.invoke_wizard_finished();
                }
            },
        );
        Some(timer)
    } else {
        None
    };

    crate::snapshot::arm(&window, &format!(
        "initialstart-{}",
        env::var("PLASMA_INITIAL_START_PREVIEW").unwrap_or_else(|_| "landing".into())
    ));
    match window.run() {
        Ok(()) => 0,
        Err(err) => {
            eprintln!("Initial Start event loop failed: {err}");
            1
        }
    }
}

fn refresh_status(window: &initialstart_ui::Main) {
    window.set_clock_text(system::clock_text().into());
    let (level, charging) = system::battery_status();
    window.set_battery_level(level);
    window.set_battery_charging(charging);
    window.set_wifi_enabled(system::wifi_enabled());
    window.set_bluetooth_enabled(system::bluetooth_enabled());
    window.set_mobile_data_enabled(system::mobile_data_enabled());
    window.set_wifi_present(system::wifi_available());
    window.set_bluetooth_present(system::bluetooth_available());
    window.set_mobile_present(system::cellular_info().is_some());
}

fn split_ui_wifi_networks(
    networks: Vec<system::WifiNetwork>,
    saved_ssids: &[String],
) -> (
    Vec<initialstart_ui::WifiNetwork>,
    Vec<initialstart_ui::WifiNetwork>,
) {
    let mut saved = Vec::new();
    let mut available = Vec::new();
    for network in networks {
        let is_saved = saved_ssids.iter().any(|s| s == &network.ssid);
        let item = initialstart_ui::WifiNetwork {
            ssid: network.ssid.into(),
            signal: network.signal,
            secure: network.secure,
            connected: network.connected,
            saved: is_saved,
        };
        if item.connected || item.saved {
            saved.push(item);
        } else {
            available.push(item);
        }
    }
    (saved, available)
}

fn to_ui_cellular_profiles(
    profiles: Vec<system::CellularProfileInfo>,
) -> Vec<initialstart_ui::CellularProfile> {
    profiles
        .into_iter()
        .map(|p| initialstart_ui::CellularProfile {
            uni: p.uni.into(),
            name: p.name.into(),
            apn: p.apn.into(),
            username: p.username.into(),
            password: p.password.into(),
            network_type: p.network_type.into(),
            active: p.active,
        })
        .collect()
}

pub fn main() -> i32 {
    run_with_args(env::args())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wizard_finish_writes_initial_start_group() {
        let directory = std::env::temp_dir().join(format!(
            "plasma-mobile-initial-start-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).unwrap();
        let settings = Settings {
            config_path: directory.join(CONFIG_FILE),
        };

        fs::write(&settings.config_path, "[General]\nfoo=bar\n").unwrap();
        settings.set_wizard_finished();

        assert!(settings.read_wizard_run());
        let contents = fs::read_to_string(&settings.config_path).unwrap();
        assert!(contents.contains("foo=bar"));
        assert!(contents.contains("[InitialStart]"));
        assert!(contents.contains("wizardRun=true"));

        let _ = fs::remove_dir_all(&directory);
    }
}
