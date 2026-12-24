// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2022-2023 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: LGPL-2.0-or-later

use slint::{ComponentHandle, ModelRc, VecModel};
use std::cell::RefCell;
use std::env;
use std::fs;
use std::process::Command;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::{
    apply_halcyon_kb_theme, apply_navbar_editor_config, apply_shell_editor_config,
    apply_shell_theme, attach_overlay_shell, backdrop_image, debug_open_drawer, find_desktop_file,
    launch_desktop_entry, load_icon_px, load_wallpaper_pair, make_home_size,
    watch_config_and_themes, watch_wallpaper_size, KeyboardPanel, NavBar,
};
use crate::{halcyon_ui, overlay_ui, recents, shellbackend};

fn apply_halcyon_theme(window: &halcyon_ui::Main) {
    let active = plasma_mobile::theme::active_theme();
    let pal = active.to_palette();
    let th = window.global::<halcyon_ui::Theme>();
    th.set_dark(!pal.is_light);
    th.set_window_bg(pal.window_bg);
    th.set_card_bg(pal.card_bg);
    th.set_field_bg(pal.field_bg);
    th.set_header_bg(pal.header_bg);
    th.set_border(pal.border);
    th.set_divider(pal.divider);
    th.set_text(pal.text);
    th.set_secondary_text(pal.secondary_text);
    th.set_accent(pal.accent);
    th.set_accent_pressed(pal.accent_pressed);
    th.set_on_accent(pal.on_accent);
    th.set_positive(pal.positive);
    th.set_warning(pal.warning);
    th.set_negative(pal.negative);
    apply_halcyon_kb_theme(window, &pal);
}


/// One installed application as Halcyon shows it (icon loaded once).
struct HalcyonApp {
    name: String,
    icon: String,
    image: slint::Image,
    storage_id: String,
    comment: String,
}

/// One row on Halcyon's favourites page: either an application or a folder.
#[derive(Clone, Debug)]
enum HalcyonPinnedEntry {
    App(String),
    Folder { name: String, apps: Vec<String> },
}

/// Halcyon's user state: pinned applications and folders (persisted as JSON in
/// `pinned=` under `[Halcyon]` in plasmamobilerc, matching Plasma Mobile's
/// `PinnedModel`, with fallback migration from legacy `PinnedApps=`) plus
/// active folder and KRunner search query.
struct HalcyonState {
    apps: Vec<HalcyonApp>,
    pinned: Vec<HalcyonPinnedEntry>,
    active_folder: Option<usize>,
    query: String,
    persist: bool,
}

impl HalcyonState {
    const GROUP: &'static str = "Halcyon";
    const PINNED_JSON_KEY: &'static str = "pinned";
    const LEGACY_PINNED_KEY: &'static str = "PinnedApps";

    fn load(apps: Vec<HalcyonApp>) -> Self {
        let has_app = |id: &str| apps.iter().any(|app| app.storage_id == id);
        let pinned = if let Some(json_text) =
            plasma_mobile::appconfig::read_value(Self::GROUP, Self::PINNED_JSON_KEY)
        {
            Self::parse_json(&json_text, &has_app)
        } else if let Some(legacy) =
            plasma_mobile::appconfig::read_value(Self::GROUP, Self::LEGACY_PINNED_KEY)
        {
            legacy
                .split(';')
                .map(str::trim)
                .filter(|id| !id.is_empty() && has_app(id))
                .map(|id| HalcyonPinnedEntry::App(id.to_owned()))
                .collect()
        } else {
            // First start: seed favourites with the first installed applications.
            apps.iter()
                .take(8)
                .map(|app| HalcyonPinnedEntry::App(app.storage_id.clone()))
                .collect()
        };
        let state = Self {
            apps,
            pinned,
            active_folder: None,
            query: String::new(),
            persist: true,
        };
        state.save();
        state
    }

    fn parse_json<F: Fn(&str) -> bool>(text: &str, has_app: &F) -> Vec<HalcyonPinnedEntry> {
        let Ok(entries) = serde_json::from_str::<Vec<serde_json::Value>>(text) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for entry in entries {
            match entry.get("type").and_then(serde_json::Value::as_str) {
                Some("application") => {
                    if let Some(id) = entry.get("storageId").and_then(serde_json::Value::as_str) {
                        if has_app(id) {
                            out.push(HalcyonPinnedEntry::App(id.to_owned()));
                        }
                    }
                }
                Some("folder") => {
                    let name = entry
                        .get("name")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("Folder")
                        .to_owned();
                    let folder_apps: Vec<String> = entry
                        .get("apps")
                        .and_then(serde_json::Value::as_array)
                        .map(|arr| {
                            arr.iter()
                                .filter_map(serde_json::Value::as_str)
                                .filter(|id| has_app(id))
                                .map(str::to_owned)
                                .collect()
                        })
                        .unwrap_or_default();
                    if !folder_apps.is_empty() {
                        out.push(HalcyonPinnedEntry::Folder {
                            name,
                            apps: folder_apps,
                        });
                    }
                }
                _ => {}
            }
        }
        out
    }

    fn save(&self) {
        if !self.persist {
            return;
        }
        let values: Vec<serde_json::Value> = self
            .pinned
            .iter()
            .map(|entry| match entry {
                HalcyonPinnedEntry::App(id) => serde_json::json!({
                    "type": "application",
                    "storageId": id,
                }),
                HalcyonPinnedEntry::Folder { name, apps } => serde_json::json!({
                    "type": "folder",
                    "name": name,
                    "apps": apps,
                }),
            })
            .collect();
        if let Ok(json) = serde_json::to_string(&values) {
            std::thread::spawn(move || {
                plasma_mobile::appconfig::write_value(Self::GROUP, Self::PINNED_JSON_KEY, &json);
            });
        }
    }

    fn is_pinned(&self, storage_id: &str) -> bool {
        self.pinned.iter().any(|entry| match entry {
            HalcyonPinnedEntry::App(id) => id == storage_id,
            HalcyonPinnedEntry::Folder { apps, .. } => apps.iter().any(|id| id == storage_id),
        })
    }

    fn toggle_pinned(&mut self, storage_id: &str) {
        if let Some(index) = self.pinned.iter().position(|entry| {
            matches!(entry, HalcyonPinnedEntry::App(id) if id == storage_id)
        }) {
            self.pinned.remove(index);
        } else if self.apps.iter().any(|app| app.storage_id == storage_id) {
            self.pinned
                .insert(0, HalcyonPinnedEntry::App(storage_id.to_owned()));
        }
        self.save();
    }

    fn remove_favorite(&mut self, index: usize) {
        if index < self.pinned.len() {
            self.pinned.remove(index);
            if self.active_folder == Some(index) {
                self.active_folder = None;
            }
            self.save();
        }
    }

    fn open_folder(&mut self, index: usize) {
        if matches!(self.pinned.get(index), Some(HalcyonPinnedEntry::Folder { .. })) {
            self.active_folder = Some(index);
        }
    }

    fn rename_active_folder(&mut self, name: String) {
        if let Some(idx) = self.active_folder {
            if let Some(HalcyonPinnedEntry::Folder { name: folder_name, .. }) =
                self.pinned.get_mut(idx)
            {
                *folder_name = name;
                self.save();
            }
        }
    }

    fn remove_from_active_folder(&mut self, app_index: usize) -> bool {
        let Some(idx) = self.active_folder else {
            return false;
        };
        let became_empty = if let Some(HalcyonPinnedEntry::Folder { apps, .. }) =
            self.pinned.get_mut(idx)
        {
            if app_index < apps.len() {
                apps.remove(app_index);
            }
            apps.is_empty()
        } else {
            false
        };
        if became_empty {
            self.pinned.remove(idx);
            self.active_folder = None;
        }
        self.save();
        became_empty
    }

    fn move_out_of_active_folder(&mut self, app_index: usize) -> bool {
        let Some(idx) = self.active_folder else {
            return false;
        };
        let moved_id = if let Some(HalcyonPinnedEntry::Folder { apps, .. }) =
            self.pinned.get_mut(idx)
        {
            if app_index < apps.len() {
                Some(apps.remove(app_index))
            } else {
                None
            }
        } else {
            None
        };
        let mut closed = false;
        if let Some(storage_id) = moved_id {
            let empty = matches!(
                self.pinned.get(idx),
                Some(HalcyonPinnedEntry::Folder { apps, .. }) if apps.is_empty()
            );
            if empty {
                self.pinned.remove(idx);
                self.active_folder = None;
                closed = true;
            } else if let Some(af) = self.active_folder.as_mut() {
                // Inserting at 0 shifts the folder index by +1.
                *af += 1;
            }
            self.pinned.insert(0, HalcyonPinnedEntry::App(storage_id));
            self.save();
        }
        closed
    }

    fn move_within_active_folder(&mut self, from: usize, to: usize) {
        let Some(idx) = self.active_folder else {
            return;
        };
        if let Some(HalcyonPinnedEntry::Folder { apps, .. }) = self.pinned.get_mut(idx) {
            if from < apps.len() && to < apps.len() && from != to {
                let app = apps.remove(from);
                apps.insert(to, app);
                self.save();
            }
        }
    }

    fn ensure_preview_folder(&mut self) -> usize {
        if let Some(idx) = self
            .pinned
            .iter()
            .position(|entry| matches!(entry, HalcyonPinnedEntry::Folder { .. }))
        {
            return idx;
        }
        let folder_apps: Vec<String> = self
            .apps
            .iter()
            .take(4)
            .map(|app| app.storage_id.clone())
            .collect();
        self.pinned.insert(
            0,
            HalcyonPinnedEntry::Folder {
                name: "Utilities".to_owned(),
                apps: folder_apps,
            },
        );
        0
    }

    fn find_app(&self, storage_id: &str) -> Option<&HalcyonApp> {
        self.apps.iter().find(|app| app.storage_id == storage_id)
    }

    fn push(&self, window: &halcyon_ui::Main) {
        let applications: Vec<halcyon_ui::HalcyonApplication> = self
            .apps
            .iter()
            .map(|app| halcyon_ui::HalcyonApplication {
                name: app.name.clone().into(),
                icon: app.icon.clone().into(),
                icon_source: app.image.clone(),
                storage_id: app.storage_id.clone().into(),
                pinned: self.is_pinned(&app.storage_id),
            })
            .collect();

        let favorites: Vec<halcyon_ui::FavoriteItem> = self
            .pinned
            .iter()
            .enumerate()
            .filter_map(|(idx, entry)| match entry {
                HalcyonPinnedEntry::App(id) => self.find_app(id).map(|app| halcyon_ui::FavoriteItem {
                    is_folder: false,
                    folder: halcyon_ui::FolderData::default(),
                    application: halcyon_ui::ApplicationData {
                        name: app.name.clone().into(),
                        icon: app.image.clone(),
                        storage_id: app.storage_id.clone().into(),
                    },
                    visible: true,
                }),
                HalcyonPinnedEntry::Folder { name, apps } => {
                    let previews: Vec<slint::Image> = apps
                        .iter()
                        .take(4)
                        .filter_map(|id| self.find_app(id))
                        .map(|app| app.image.clone())
                        .collect();
                    Some(halcyon_ui::FavoriteItem {
                        is_folder: true,
                        folder: halcyon_ui::FolderData {
                            id: format!("folder-{idx}").into(),
                            name: name.clone().into(),
                            previews: ModelRc::new(VecModel::from(previews)),
                        },
                        application: halcyon_ui::ApplicationData::default(),
                        visible: true,
                    })
                }
            })
            .collect();

        // Active folder model for FolderGrid
        if let Some(HalcyonPinnedEntry::Folder { name, apps }) =
            self.active_folder.and_then(|idx| self.pinned.get(idx))
        {
            let entries: Vec<halcyon_ui::FolderAppEntry> = apps
                .iter()
                .filter_map(|id| self.find_app(id))
                .map(|app| halcyon_ui::FolderAppEntry {
                    name: app.name.clone().into(),
                    icon: app.image.clone(),
                    storage_id: app.storage_id.clone().into(),
                })
                .collect();
            window.set_active_folder_name(name.clone().into());
            window.set_active_folder_apps(ModelRc::new(VecModel::from(entries)));
        } else {
            window.set_active_folder_apps(ModelRc::new(VecModel::from(Vec::new())));
        }

        // KRunner search results (shown when query is non-empty)
        let query = self.query.trim().to_lowercase();
        let results: Vec<halcyon_ui::SearchResultItem> = if query.is_empty() {
            Vec::new()
        } else {
            self.apps
                .iter()
                .filter(|app| {
                    app.name.to_lowercase().contains(&query)
                        || app.comment.to_lowercase().contains(&query)
                        || app.storage_id.to_lowercase().contains(&query)
                })
                .take(20)
                .map(|app| halcyon_ui::SearchResultItem {
                    name: app.name.clone().into(),
                    subtext: app.comment.clone().into(),
                    icon: app.image.clone(),
                    storage_id: app.storage_id.clone().into(),
                })
                .collect()
        };

        window.set_applications(ModelRc::new(VecModel::from(applications)));
        window.set_favorites(ModelRc::new(VecModel::from(favorites)));
        window.set_search_results(ModelRc::new(VecModel::from(results)));
    }
}

fn desktop_comment(storage_id: &str) -> String {
    let Some(path) = find_desktop_file(storage_id) else {
        return String::new();
    };
    let Ok(text) = fs::read_to_string(path) else {
        return String::new();
    };
    let mut in_entry = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
        } else if in_entry {
            if let Some(comment) = line.strip_prefix("Comment=") {
                return comment.trim().to_owned();
            }
        }
    }
    String::new()
}

pub fn run_halcyon(fullscreen: bool) -> Result<(), Box<dyn std::error::Error>> {
    let mut model = plasma_mobile::containments_homescreens_halcyon_applicationlistmodel::ApplicationListModel::new();
    model.load_applications();

    let halcyon_px = (64.0 * plasma_mobile::appconfig::display_scale()).ceil().max(48.0) as u32;
    let apps: Vec<HalcyonApp> = model
        .applications()
        .iter()
        .map(|app| HalcyonApp {
            name: app.name().to_owned(),
            icon: app.icon().to_owned(),
            image: load_icon_px(app.icon(), halcyon_px),
            storage_id: app.storage_id().to_owned(),
            comment: desktop_comment(app.storage_id()),
        })
        .collect();
    let state = Rc::new(RefCell::new(HalcyonState::load(apps)));

    let window = halcyon_ui::Main::new()?;
    apply_halcyon_theme(&window);
    state.borrow().push(&window);
    window.window().set_fullscreen(fullscreen);

    // Homescreen settings ([Halcyon] in plasmamobilerc; defaults follow Plasma).
    window.set_wallpaper_blur_effect(
        plasma_mobile::appconfig::read_value("Halcyon", "wallpaperBlurEffect")
            .and_then(|value| value.trim().parse::<i32>().ok())
            .unwrap_or(2),
    );
    window.set_double_tap_to_lock(plasma_mobile::appconfig::read_bool("Halcyon", "doubleTapToLock", true));
    window.on_wallpaper_blur_effect_changed(|value| {
        std::thread::spawn(move || {
            plasma_mobile::appconfig::write_value("Halcyon", "wallpaperBlurEffect", &value.to_string());
        });
    });
    window.on_double_tap_to_lock_changed(|checked| {
        std::thread::spawn(move || {
            plasma_mobile::appconfig::write_bool("Halcyon", "doubleTapToLock", checked);
        });
    });

    {
        let state = state.clone();
        let weak = window.as_weak();
        window.on_toggle_pinned(move |storage_id| {
            state.borrow_mut().toggle_pinned(storage_id.as_str());
            if let Some(window) = weak.upgrade() {
                state.borrow().push(&window);
            }
        });
    }
    {
        let state = state.clone();
        let weak = window.as_weak();
        window.on_remove_favorite(move |index| {
            if index >= 0 {
                state.borrow_mut().remove_favorite(index as usize);
            }
            if let Some(window) = weak.upgrade() {
                state.borrow().push(&window);
            }
        });
    }
    {
        let state = state.clone();
        let weak = window.as_weak();
        window.on_request_open_folder(move |index| {
            if index >= 0 {
                state.borrow_mut().open_folder(index as usize);
            }
            if let Some(window) = weak.upgrade() {
                state.borrow().push(&window);
            }
        });
    }
    {
        let state = state.clone();
        let weak = window.as_weak();
        window.on_folder_name_changed(move |name| {
            state.borrow_mut().rename_active_folder(name.to_string());
            if let Some(window) = weak.upgrade() {
                state.borrow().push(&window);
            }
        });
    }
    {
        let state = state.clone();
        let weak = window.as_weak();
        window.on_folder_remove_app(move |app_index| {
            let closed = if app_index >= 0 {
                state.borrow_mut().remove_from_active_folder(app_index as usize)
            } else {
                false
            };
            if let Some(window) = weak.upgrade() {
                if closed {
                    window.set_folder_shown(false);
                }
                state.borrow().push(&window);
            }
        });
    }
    {
        let state = state.clone();
        let weak = window.as_weak();
        window.on_folder_move_app_out(move |app_index| {
            let closed = if app_index >= 0 {
                state.borrow_mut().move_out_of_active_folder(app_index as usize)
            } else {
                false
            };
            if let Some(window) = weak.upgrade() {
                if closed {
                    window.set_folder_shown(false);
                }
                state.borrow().push(&window);
            }
        });
    }
    {
        let state = state.clone();
        let weak = window.as_weak();
        window.on_folder_move_entry(move |from, to| {
            if from >= 0 && to >= 0 {
                state.borrow_mut().move_within_active_folder(from as usize, to as usize);
            }
            if let Some(window) = weak.upgrade() {
                state.borrow().push(&window);
            }
        });
    }
    {
        let state = state.clone();
        let weak = window.as_weak();
        window.on_search_changed(move |text| {
            state.borrow_mut().query = text.to_string();
            if let Some(window) = weak.upgrade() {
                state.borrow().push(&window);
            }
        });
    }
    window.on_show_app_info(|storage_id| {
        let storage_id = storage_id.to_string();
        std::thread::spawn(move || {
            if let Some(desktop_file) = find_desktop_file(&storage_id) {
                if let Err(error) = plasma_mobile::standalone::launch_desktop_file(&desktop_file) {
                    eprintln!("Could not launch {storage_id}: {error}");
                }
            }
        });
    });
    window.on_trigger_device_lock(|| {
        std::thread::spawn(|| {
            if let Err(error) = Command::new("loginctl").arg("lock-session").status() {
                eprintln!("Could not lock the session: {error}");
            }
        });
    });
    window.on_trigger_wallpaper_selector(|| {
        std::thread::spawn(|| shellbackend::open_settings("native:themes"));
    });

    {
        let (sharp, blurred) = load_wallpaper_pair();
        window.set_wallpaper_image(sharp.clone());
        window.set_wallpaper_graphics(sharp);
        window.set_wallpaper_blur_image(blurred);
    }
    let _wallpaper_watch = watch_wallpaper_size(&window, |w, image| {
        w.set_wallpaper_image(image.clone());
        w.set_wallpaper_graphics(image);
    });

    // Embedded virtual keyboard wiring for Halcyon (target 1 = search, 2 = folder rename).
    {
        let weak = window.as_weak();
        let state = state.clone();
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
            if target == 1 {
                let next = apply(w.get_search_query().to_string(), key.as_str());
                w.set_search_query(next.clone().into());
                state.borrow_mut().query = next;
                state.borrow().push(&w);
            } else if target == 2 {
                let next = apply(w.get_active_folder_name().to_string(), key.as_str());
                w.set_active_folder_name(next.clone().into());
                state.borrow_mut().rename_active_folder(next);
                state.borrow().push(&w);
            }
        });
    }

    let home_size = make_home_size(window.as_weak());
    let kb_panel = KeyboardPanel::new(home_size.clone());
    let overlay = overlay_ui::Main::new()?;
    let _shell = attach_overlay_shell(&overlay, backdrop_image(), home_size.clone(), kb_panel.clone());
    overlay.show()?;
    debug_open_drawer(overlay.as_weak());
    let managed_nav = if recents::manage_windows() {
        Some(NavBar::new(home_size.clone(), kb_panel.clone()))
    } else {
        None
    };
    // Event-driven theme & [Editor] watch via Linux inotify (replaces polling timers).
    {
        let weak = window.as_weak();
        let overlay_weak = overlay.as_weak();
        let nav_hooks = managed_nav
            .as_ref()
            .map(|n| (n.window.as_weak(), n.shown.clone(), n.height_px.clone()));
        let last_stamp = Arc::new(Mutex::new((
            plasma_mobile::theme::theme_content_stamp(),
            plasma_mobile::appconfig::editor_config(),
        )));
        watch_config_and_themes(move || {
            plasma_mobile::zygote::sync_daemon_with_config();
            let now_theme = plasma_mobile::theme::theme_content_stamp();
            let now_editor = plasma_mobile::appconfig::editor_config();
            let diff = last_stamp
                .lock()
                .map(|mut prev| {
                    let theme_changed = prev.0 != now_theme;
                    let editor_changed = prev.1 != now_editor;
                    let prev_editor = prev.1;
                    if theme_changed || editor_changed {
                        *prev = (now_theme, now_editor);
                    }
                    (theme_changed, editor_changed, prev_editor)
                })
                .unwrap_or((true, true, plasma_mobile::appconfig::EditorConfig::default()));
            let (theme_changed, editor_changed, prev_editor) = diff;
            if theme_changed || editor_changed {
                let weak = weak.clone();
                let overlay_weak = overlay_weak.clone();
                let nav_hooks = nav_hooks.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if theme_changed {
                        let pal = plasma_mobile::theme::active_theme().to_palette();
                        if let Some(w) = weak.upgrade() {
                            apply_halcyon_theme(&w);
                        }
                        if let Some(ov) = overlay_weak.upgrade() {
                            apply_shell_theme(&ov, &pal);
                        }
                    }
                    if editor_changed {
                        if let Some(ov) = overlay_weak.upgrade() {
                            apply_shell_editor_config(&ov, &now_editor);
                        }
                        if let Some((nav_weak, nav_shown, nav_height_px)) = nav_hooks {
                            nav_height_px.store(now_editor.navbar_height, Ordering::Relaxed);
                            if let Some(nv) = nav_weak.upgrade() {
                                apply_navbar_editor_config(
                                    &nv,
                                    &now_editor,
                                    nav_shown.load(Ordering::Acquire),
                                );
                            }
                        }
                        if prev_editor.kwin_effects_differ(&now_editor) {
                            recents::apply_editor_kwin_effects(now_editor);
                        }
                        if prev_editor.navbar_height != now_editor.navbar_height
                            && recents::manage_windows()
                        {
                            recents::reload_policy();
                        }
                    }
                });
            }
        });
    }
    thread_local! {
        static HALCYON_RECENTS_HANDLER: RefCell<Option<Box<dyn FnMut()>>> = RefCell::new(None);
    }
    struct HalcyonRecentsGuard;
    impl Drop for HalcyonRecentsGuard {
        fn drop(&mut self) {
            HALCYON_RECENTS_HANDLER.with(|slot| {
                *slot.borrow_mut() = None;
            });
        }
    }
    let _halcyon_recents_guard = if let Some(nav) = managed_nav {
        let wake_pending = Arc::new(AtomicBool::new(false));
        let wake_flag = wake_pending.clone();
        let recents_backend = recents::start_with_wake(Arc::new(move || {
            if !wake_flag.swap(true, Ordering::AcqRel) {
                let flag = wake_flag.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    flag.store(false, Ordering::Release);
                    HALCYON_RECENTS_HANDLER.with(|slot| {
                        if let Some(handler) = slot.borrow_mut().as_mut() {
                            handler();
                        }
                    });
                });
            }
        }));
        {
            let weak = window.as_weak();
            nav.window.on_go_home(move || {
                recents::go_home();
                if let Some(w) = weak.upgrade() {
                    w.invoke_trigger_home_settle();
                }
            });
        }
        let nav_size = home_size.clone();
        let weak = window.as_weak();
        let mut last_list: Vec<recents::WindowInfo> = Vec::new();
        let mut had_visible_window = false;
        let mut handle_recents = move || {
            while let Ok(list) = recents_backend.updates.try_recv() {
                last_list = list;
            }
            let any_visible = last_list.iter().any(|w| !w.minimized);
            nav.update(nav_size.as_ref(), any_visible);

            if had_visible_window && !any_visible {
                if let Some(win) = weak.upgrade() {
                    win.invoke_trigger_home_settle();
                }
            }
            had_visible_window = any_visible;
        };
        handle_recents();
        HALCYON_RECENTS_HANDLER.with(|slot| {
            *slot.borrow_mut() = Some(Box::new(handle_recents));
        });
        Some(HalcyonRecentsGuard)
    } else {
        None
    };
    window.window().on_close_requested(|| {
        let _ = slint::quit_event_loop();
        slint::CloseRequestResponse::HideWindow
    });

    update_clock(&window);
    let clock_window = window.as_weak();
    let clock_timer = slint::Timer::default();
    clock_timer.start(
        slint::TimerMode::Repeated,
        Duration::from_secs(1),
        move || {
            if let Some(window) = clock_window.upgrade() {
                update_clock(&window);
            }
        },
    );

    if env::var_os("RUSTMA_HEADLESS").is_none() {
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(200));
            plasma_mobile::zygote::sync_daemon_with_config();
            if plasma_mobile::zygote::warm_at_boot_enabled() {
                std::thread::sleep(Duration::from_millis(1000));
                let _ = plasma_mobile::zygote::warm_configured_apps();
            }
        });
    }

    window.on_launch_app(move |storage_id| {
        launch_desktop_entry(storage_id.as_str());
    });

    // Optional debug preview hook for headless visual verification:
    // PLASMA_MOBILE_DEBUG_HALCYON=apps|folder|folder-icon|search|search-results|settings|config
    if let Ok(mode) = env::var("PLASMA_MOBILE_DEBUG_HALCYON") {
        let mode = mode.trim().to_ascii_lowercase();
        let weak = window.as_weak();
        let state = state.clone();
        slint::Timer::single_shot(Duration::from_millis(120), move || {
            let Some(window) = weak.upgrade() else { return };
            match mode.as_str() {
                "apps" => {
                    window.set_halcyon_page(1);
                }
                "folder" => {
                    let mut st = state.borrow_mut();
                    st.persist = false;
                    let idx = st.ensure_preview_folder();
                    st.open_folder(idx);
                    st.push(&window);
                    window.set_folder_shown(true);
                }
                "folder-icon" => {
                    let mut st = state.borrow_mut();
                    st.persist = false;
                    st.ensure_preview_folder();
                    st.push(&window);
                }
                "search" => {
                    window.set_search_is_open(true);
                }
                "search-kb" => {
                    window.set_search_is_open(true);
                    window.set_kb_target(1);
                    window.set_kb_visible(true);
                }
                "search-results" => {
                    let mut st = state.borrow_mut();
                    st.query = "a".to_owned();
                    st.push(&window);
                    window.set_search_query("a".into());
                    window.set_search_is_open(true);
                }
                "settings" => {
                    window.set_settings_open(true);
                }
                "config" => {
                    window.set_config_open(true);
                }
                _ => {}
            }
        });
    }

    plasma_mobile::snapshot::arm(&window, "halcyon");
    plasma_mobile::snapshot::arm(&overlay, "halcyon-overlay");
    window.run()?;
    Ok(())
}


fn update_clock(window: &halcyon_ui::Main) {
    let (time, date) = current_clock();
    window.set_clock_time(time.into());
    window.set_clock_date(date.into());
}

fn current_clock() -> (String, String) {
    let secs = rustma_kit::timefmt::now_unix_secs();
    (
        rustma_kit::timefmt::format_hm(secs, true),
        rustma_kit::timefmt::format_date_long(secs),
    )
}

