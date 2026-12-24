// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2022-2023 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: LGPL-2.0-or-later

use plasma_mobile::calc::{eval_simple_math, format_math_result};
use plasma_mobile::folio_layout::{load_layout, save_layout, FolioLayout, PlacedEntry};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::cell::RefCell;
use std::collections::HashMap;
use std::env;
use std::fs;
use std::process::Command;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn format_memory_summary() -> String {
    let Ok(text) = fs::read_to_string("/proc/meminfo") else {
        return String::new();
    };
    let mut total_kb = 0u64;
    let mut avail_kb = 0u64;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            total_kb = rest
                .split_whitespace()
                .next()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
        } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
            avail_kb = rest
                .split_whitespace()
                .next()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
        }
    }
    if total_kb == 0 {
        return String::new();
    }
    let total_gb = total_kb as f64 / 1_048_576.0;
    let avail_gb = avail_kb as f64 / 1_048_576.0;
    let lang = plasma_mobile::appconfig::read_value("General", "Language")
        .filter(|v| !v.trim().is_empty())
        .or_else(|| {
            ["LC_ALL", "LC_MESSAGES", "LANG"]
                .iter()
                .find_map(|k| env::var(k).ok().filter(|v| !v.trim().is_empty()))
        })
        .unwrap_or_default()
        .to_ascii_lowercase();
    if lang.starts_with("ru") {
        format!("Доступно {avail_gb:.1} ГБ из {total_gb:.1} ГБ")
    } else if lang.starts_with("uk") {
        format!("Доступно {avail_gb:.1} ГБ із {total_gb:.1} ГБ")
    } else if lang.starts_with("de") {
        format!("{avail_gb:.1} GB von {total_gb:.1} GB verfügbar")
    } else if lang.starts_with("fr") {
        format!("{avail_gb:.1} Go disponibles sur {total_gb:.1} Go")
    } else if lang.starts_with("es") {
        format!("{avail_gb:.1} GB disponibles de {total_gb:.1} GB")
    } else if lang.starts_with("pl") {
        format!("Dostępne {avail_gb:.1} GB z {total_gb:.1} GB")
    } else if lang.starts_with("zh") {
        format!("可用 {avail_gb:.1} GB / 共 {total_gb:.1} GB")
    } else if lang.starts_with("ja") {
        format!("{total_gb:.1} GB 中 {avail_gb:.1} GB 使用可能")
    } else {
        format!("{avail_gb:.1} GB of {total_gb:.1} GB available")
    }
}

use super::{
    apply_folio_kb_theme, apply_navbar_editor_config, apply_shell_editor_config, apply_shell_theme,
    attach_overlay_shell, backdrop_image, debug_open_drawer, desktop_meta_for,
    launch_desktop_entry, load_icon, load_icon_px, load_wallpaper_pair, low_memory_mode,
    make_home_size, prewarm_desktop_entry, release_free_heap, shrink_rgba, wallpaper_path,
    watch_config_and_themes, watch_wallpaper_size, DesktopMeta, KeyboardPanel, NavBar,
};
use crate::{folio_ui, overlay_ui, recents, shellbackend, svgicon};

fn apply_folio_theme_def(window: &folio_ui::Main, active: &plasma_mobile::theme::ThemeDef) {
    let pal = active.to_palette();
    let th = window.global::<folio_ui::Theme>();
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
    apply_folio_kb_theme(window, &pal);

    let options: Vec<folio_ui::ThemeOption> = plasma_mobile::theme::all_themes()
        .into_iter()
        .map(|t| {
            let p = t.to_palette();
            folio_ui::ThemeOption {
                id: t.id.into(),
                name: t.name.into(),
                is_light: t.is_light,
                window_bg: p.window_bg,
                card_bg: p.card_bg,
                accent: p.accent,
                text: p.text,
            }
        })
        .collect();
    window.set_themes(ModelRc::new(VecModel::from(options)));
    window.set_active_theme_id(active.id.clone().into());
}

fn apply_folio_theme(window: &folio_ui::Main) {
    let active = plasma_mobile::theme::active_theme();
    apply_folio_theme_def(window, &active);
}

fn apply_folio_editor_config(
    window: &folio_ui::Main,
    cfg: &plasma_mobile::appconfig::EditorConfig,
) {
    window.set_dock_radius(cfg.dock_radius as f32);
    window.set_dock_margin_x(cfg.dock_margin_x as f32);
    window.set_dock_bottom_offset(cfg.dock_bottom_offset as f32);
    window.set_dock_opacity((cfg.dock_opacity as f32 / 100.0).clamp(0.0, 1.0));
    window.set_pill_width(cfg.pill_width as f32);
    window.set_pill_height(cfg.pill_height as f32);
    window.set_recents_card_radius(cfg.recents_card_radius as f32);
}

struct FolioState {
    layout: FolioLayout,
    apps: Vec<folio_ui::FolioApp>,
    placed_model: Rc<VecModel<folio_ui::PlacedItem>>,
    favourites_model: Rc<VecModel<folio_ui::FolioApp>>,
    models_bound: std::cell::Cell<bool>,
}

impl FolioState {
    fn app(&self, storage_id: &str) -> Option<&folio_ui::FolioApp> {
        self.apps
            .iter()
            .find(|app| app.storage_id.as_str() == storage_id)
    }

    /// Drops entries for applications that are no longer installed so that
    /// model indices stay aligned between Rust and the Slint UI.
    fn prune(&mut self) {
        let known: Vec<String> = self
            .apps
            .iter()
            .map(|app| app.storage_id.to_string())
            .collect();
        self.layout
            .favourites
            .retain(|id| known.iter().any(|known_id| known_id == id));
        for entry in self.layout.placed.iter_mut() {
            if entry.is_folder {
                entry.apps.retain(|id| known.iter().any(|known_id| known_id == id));
            }
        }
        self.layout.placed.retain(|entry| {
            if entry.is_folder {
                !entry.apps.is_empty()
            } else {
                known.iter().any(|known_id| *known_id == entry.storage_id)
            }
        });
    }

    fn page_count(&self) -> i32 {
        self.layout
            .placed
            .iter()
            .map(|entry| entry.page + 1)
            .max()
            .unwrap_or(1)
            .max(1)
    }

    fn push_to(&self, window: &folio_ui::Main) {
        if !self.models_bound.get() {
            window.set_placed(ModelRc::from(self.placed_model.clone()));
            window.set_favorite_apps(ModelRc::from(self.favourites_model.clone()));
            self.models_bound.set(true);
        }

        let mut placed: Vec<folio_ui::PlacedItem> = Vec::with_capacity(self.layout.placed.len());
        for (idx, entry) in self.layout.placed.iter().enumerate() {
            if entry.is_folder {
                let apps: Vec<folio_ui::FolioApp> = entry
                    .apps
                    .iter()
                    .filter_map(|id| self.app(id).cloned())
                    .collect();
                // Reuse existing folder_apps ModelRc when the app list is unchanged so
                // Slint keeps inner FolderIcon slot delegates alive for smooth resize animations.
                let folder_apps = self
                    .placed_model
                    .row_data(idx)
                    .filter(|old| {
                        old.is_folder
                            && old.folder_apps.row_count() == apps.len()
                            && (0..apps.len()).all(|j| {
                                old.folder_apps
                                    .row_data(j)
                                    .is_some_and(|a| a.storage_id == apps[j].storage_id)
                            })
                    })
                    .map(|old| old.folder_apps)
                    .unwrap_or_else(|| ModelRc::new(VecModel::from(apps)));
                placed.push(folio_ui::PlacedItem {
                    is_folder: true,
                    folder_name: entry.name.clone().into(),
                    folder_apps,
                    page: entry.page,
                    row: entry.row,
                    column: entry.column,
                    span_cols: entry.eff_span_cols(),
                    span_rows: entry.eff_span_rows(),
                    ..Default::default()
                });
            } else if let Some(app) = self.app(&entry.storage_id) {
                placed.push(folio_ui::PlacedItem {
                    app: app.clone(),
                    page: entry.page,
                    row: entry.row,
                    column: entry.column,
                    span_cols: 1,
                    span_rows: 1,
                    ..Default::default()
                });
            }
        }

        // Update VecModel in place so Slint animates moved/resized delegates instead of recreating them.
        let old_len = self.placed_model.row_count();
        let new_len = placed.len();
        for (i, item) in placed.into_iter().enumerate() {
            if i < old_len {
                self.placed_model.set_row_data(i, item);
            } else {
                self.placed_model.push(item);
            }
        }
        while self.placed_model.row_count() > new_len {
            self.placed_model.remove(self.placed_model.row_count() - 1);
        }

        let favourites: Vec<folio_ui::FolioApp> = self
            .layout
            .favourites
            .iter()
            .filter_map(|id| self.app(id).cloned())
            .collect();
        let old_fav = self.favourites_model.row_count();
        let new_fav = favourites.len();
        for (i, fav) in favourites.into_iter().enumerate() {
            if i < old_fav {
                self.favourites_model.set_row_data(i, fav);
            } else {
                self.favourites_model.push(fav);
            }
        }
        while self.favourites_model.row_count() > new_fav {
            self.favourites_model
                .remove(self.favourites_model.row_count() - 1);
        }

        window.set_page_count(self.page_count());
    }

    fn commit(&self, window: &folio_ui::Main) {
        let layout = self.layout.clone();
        std::thread::spawn(move || save_layout(&layout));
        self.push_to(window);
    }

    fn remove_source(&mut self, src_kind: i32, src_index: i32) {
        if src_index < 0 {
            return;
        }
        let index = src_index as usize;
        match src_kind {
            1 if index < self.layout.placed.len() => {
                self.layout.placed.remove(index);
            }
            2 if index < self.layout.favourites.len() => {
                self.layout.favourites.remove(index);
            }
            4 => {
                // Pulling an app out of a folder (index = folder * 100 + app).
                let (folder, inner) = (index / 100, index % 100);
                if let Some(entry) = self.layout.placed.get_mut(folder) {
                    if entry.is_folder && inner < entry.apps.len() {
                        entry.apps.remove(inner);
                        if entry.apps.len() == 1 {
                            entry.storage_id = entry.apps.remove(0);
                            entry.is_folder = false;
                            entry.span_cols = 1;
                            entry.span_rows = 1;
                            entry.name.clear();
                        } else if entry.apps.is_empty() {
                            self.layout.placed.remove(folder);
                        }
                    }
                }
            }
            _ => {}
        }
    }
}


pub fn run_folio(fullscreen: bool) -> Result<(), Box<dyn std::error::Error>> {
    let mut model = plasma_mobile::containments_homescreens_halcyon_applicationlistmodel::ApplicationListModel::new();
    model.load_applications();

    let low_mem = low_memory_mode();
    let mini_px = (20.0 * plasma_mobile::appconfig::display_scale()).ceil().max(16.0) as u32;
    let mut apps_with_meta: Vec<(folio_ui::FolioApp, DesktopMeta)> = model
        .applications()
        .iter()
        .map(|app| {
            let meta = desktop_meta_for(app.storage_id());
            let primary_cat = meta.categories.first().copied().unwrap_or("Lost & Found");
            let icon = if low_mem {
                load_icon_px(app.icon(), 36)
            } else {
                load_icon(app.icon())
            };
            let mini_icon = if low_mem {
                icon.clone()
            } else {
                load_icon_px(app.icon(), mini_px)
            };
            let ui_app = folio_ui::FolioApp {
                name: app.name().to_owned().into(),
                icon,
                mini_icon,
                storage_id: app.storage_id().to_owned().into(),
                running: false,
                category: primary_cat.into(),
                generic_name: meta.generic_name.clone().into(),
                comment: meta.comment.clone().into(),
            };
            (ui_app, meta)
        })
        .collect();
    // Ensure deterministic case-insensitive alphabetical order (matching ApplicationListSearchModel).
    apps_with_meta.sort_by(|(a, _), (b, _)| {
        a.name
            .as_str()
            .to_lowercase()
            .cmp(&b.name.as_str().to_lowercase())
            .then_with(|| a.name.as_str().cmp(b.name.as_str()))
    });
    let applications: Vec<folio_ui::FolioApp> =
        apps_with_meta.iter().map(|(app, _)| app.clone()).collect();

    // Folio's pages and favourites are user-arranged; they are restored from
    // the saved layout and edited by dragging icons out of the drawer.
    // On a fresh/empty layout, seed the homescreen & dock with installed Rustma apps.
    let mut loaded_layout = load_layout();
    let grid_cfg_init = plasma_mobile::appconfig::folio_grid_config();
    if loaded_layout.placed.is_empty() && loaded_layout.favourites.is_empty() {
        let available_ids: Vec<String> = applications
            .iter()
            .map(|a| a.storage_id.to_string())
            .collect();
        loaded_layout = FolioLayout::default_rustma_layout(
            &available_ids,
            grid_cfg_init.columns,
            grid_cfg_init.rows,
        );
    }
    let mut state = FolioState {
        layout: loaded_layout,
        apps: applications.clone(),
        placed_model: Rc::new(VecModel::default()),
        favourites_model: Rc::new(VecModel::default()),
        models_bound: std::cell::Cell::new(false),
    };
    state.prune();
    let state = Rc::new(RefCell::new(state));

    let window = folio_ui::Main::new()?;
    apply_folio_theme(&window);
    let initial_editor = plasma_mobile::appconfig::editor_config();
    apply_folio_editor_config(&window, &initial_editor);
    // Keep the home screen content below the (configurable) status bar.
    window.set_top_margin(plasma_mobile::appconfig::statusbar_height());

    // Populate "About this System" summary in Folio's Settings dialog.
    {
        let info = plasma_mobile::sysinfo::SystemInfo::collect();
        if let Some(logo_path) = info.os_logo_path.as_deref() {
            let img = svgicon::png_for(logo_path, 72)
                .and_then(|png| slint::Image::load_from_path(&png).ok())
                .or_else(|| slint::Image::load_from_path(logo_path).ok());
            if let Some(img) = img {
                window.set_sys_distro_logo(img);
                window.set_sys_has_distro_logo(true);
            }
        }
        window.set_sys_os_name(info.os_name.clone().into());
        let os_ver = if !info.os_version.is_empty() && !info.os_name.contains(&info.os_version) {
            info.os_version.clone()
        } else {
            String::new()
        };
        window.set_sys_os_version(os_ver.into());
        window.set_sys_window_system(info.window_system.clone().into());
        window.set_sys_kernel(format!("{} ({})", info.kernel_release, info.kernel_arch).into());
        window.set_sys_hostname(info.hostname.clone().into());
        window.set_sys_uptime(info.uptime.clone().into());
        window.set_sys_cpu_model(info.cpu_model.clone().into());
        window.set_sys_cpu_cores(info.cpu_cores_summary.clone().into());
        window.set_sys_memory(info.memory_total.clone().into());
        window.set_sys_memory_detail(info.memory_detail.clone().into());
        window.set_sys_gpu(info.gpu_summary().into());
        window.set_sys_storage(info.storage.clone().into());
        window.set_sys_storage_pct(info.storage_percent);
        window.set_sys_cameras(info.cameras_summary().into());
    }
    window.on_open_about_system(|| {
        std::thread::spawn(|| shellbackend::open_settings("native:system"));
    });

    // Embedded virtual keyboard is ALWAYS enabled in Folio so tapping any search
    // field or folder title slides up the Breeze Dark keyboard with both mouse and touch.
    window.set_use_embedded_kb(true);
    window.on_text_input_requested(|target| {
        if target == 0 {
            recents::set_virtual_keyboard_active(false);
        }
    });
    {
        let weak = window.as_weak();
        window.on_kb_key_pressed(move |target, key| {
            let Some(w) = weak.upgrade() else { return };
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
                    "enter" => s,
                    other => {
                        s.push_str(other);
                        s
                    }
                }
            };
            if target == 1 {
                if key.as_str() == "enter" {
                    w.set_kb_visible(false);
                    w.set_kb_target(0);
                    return;
                }
                let next = apply(w.get_krunner_query().to_string(), key.as_str());
                w.set_krunner_query(next.clone().into());
                w.invoke_krunner_query_changed(next.into());
            } else if target == 2 {
                if key.as_str() == "enter" {
                    w.set_kb_visible(false);
                    w.set_kb_target(0);
                    return;
                }
                let next = apply(w.get_drawer_search_text().to_string(), key.as_str());
                w.set_drawer_search_text(next.clone().into());
                w.invoke_search_changed(next.into());
            } else if target == 3 {
                if key.as_str() == "enter" {
                    w.set_kb_visible(false);
                    w.set_kb_target(0);
                    return;
                }
                let next = apply(w.get_active_folder_name().to_string(), key.as_str());
                w.set_active_folder_name(next.clone().into());
                let folder_idx = w.get_active_folder_index();
                if folder_idx >= 0 {
                    w.invoke_rename_folder(folder_idx, next.into());
                }
            }
        });
    }

    // Load persisted Folio settings from [Folio] in plasmamobilerc (4x6 default).
    let read_i32 = |key: &str, default: i32| {
        plasma_mobile::appconfig::read_value("Folio", key)
            .and_then(|v| v.trim().parse::<i32>().ok())
            .unwrap_or(default)
    };
    let grid_cfg = plasma_mobile::appconfig::folio_grid_config();
    window.set_columns(grid_cfg.columns);
    window.set_rows(grid_cfg.rows);
    window.set_icon_size_px(read_i32("delegateIconSize", 48).clamp(24, 128));
    window.set_show_pages_labels(plasma_mobile::appconfig::read_bool("Folio", "showPagesAppLabels", true));
    window.set_show_favourites_labels(plasma_mobile::appconfig::read_bool("Folio", "showFavoritesAppLabels", false));
    window.set_show_favourites_background(plasma_mobile::appconfig::read_bool("Folio", "showFavoritesBarBackground", true));
    window.set_lock_layout(plasma_mobile::appconfig::read_bool("Folio", "lockLayout", false));
    window.set_page_transition_effect(read_i32("pageTransitionEffect", 0));
    if cfg!(feature = "lite") {
        window.set_wallpaper_blur_effect(0);
    } else {
        window.set_wallpaper_blur_effect(read_i32("wallpaperBlurEffect", 0).clamp(0, 2));
    }
    window.set_double_tap_to_lock(plasma_mobile::appconfig::read_bool("Folio", "doubleTapToLock", false));

    let shared_sync_stamp = Arc::new(Mutex::new((
        plasma_mobile::theme::theme_content_stamp(),
        grid_cfg,
        initial_editor,
    )));

    {
        let weak = window.as_weak();
        let state = state.clone();
        let sync_stamp = shared_sync_stamp.clone();
        window.on_setting_changed(move || {
            let Some(w) = weak.upgrade() else { return };
            let cols = w.get_columns().clamp(
                plasma_mobile::appconfig::FOLIO_MIN_COLUMNS,
                plasma_mobile::appconfig::FOLIO_MAX_COLUMNS,
            );
            let rows = w.get_rows().clamp(
                plasma_mobile::appconfig::FOLIO_MIN_ROWS,
                plasma_mobile::appconfig::FOLIO_MAX_ROWS,
            );
            let icon_size = w.get_icon_size_px().to_string();
            let show_pages = w.get_show_pages_labels();
            let show_favs = w.get_show_favourites_labels();
            let show_fav_bg = w.get_show_favourites_background();
            let lock_layout = w.get_lock_layout();
            let page_fx = w.get_page_transition_effect().to_string();
            let blur_fx = w.get_wallpaper_blur_effect().to_string();
            let dt_lock = w.get_double_tap_to_lock();
            if let Ok(mut stamp) = sync_stamp.lock() {
                stamp.1 = plasma_mobile::appconfig::FolioGridConfig {
                    columns: cols,
                    rows,
                };
            }
            std::thread::spawn(move || {
                plasma_mobile::appconfig::write_folio_grid_config(cols, rows);
                plasma_mobile::appconfig::write_value("Folio", "delegateIconSize", &icon_size);
                plasma_mobile::appconfig::write_bool("Folio", "showPagesAppLabels", show_pages);
                plasma_mobile::appconfig::write_bool("Folio", "showFavoritesAppLabels", show_favs);
                plasma_mobile::appconfig::write_bool("Folio", "showFavoritesBarBackground", show_fav_bg);
                plasma_mobile::appconfig::write_bool("Folio", "lockLayout", lock_layout);
                plasma_mobile::appconfig::write_value("Folio", "pageTransitionEffect", &page_fx);
                plasma_mobile::appconfig::write_value("Folio", "wallpaperBlurEffect", &blur_fx);
                plasma_mobile::appconfig::write_bool("Folio", "doubleTapToLock", dt_lock);
            });
            let mut st = state.borrow_mut();
            st.layout.reflow_for_grid(cols, rows);
            st.commit(&w);
        });
    }
    window.on_trigger_device_lock(|| {
        std::thread::spawn(|| {
            if let Err(error) = Command::new("loginctl").arg("lock-session").status() {
                eprintln!("Could not lock the session: {error}");
            }
        });
    });
    window.on_open_wallpaper_selector(|| {
        std::thread::spawn(|| shellbackend::open_settings("native:themes"));
    });

    let categories_vec = build_categories(&apps_with_meta);
    window.set_drawer_apps(ModelRc::new(VecModel::from(applications.clone())));
    window.set_categories(ModelRc::new(VecModel::from(categories_vec.clone())));
    window.window().set_fullscreen(fullscreen);
    state.borrow().push_to(&window);
    let folio_home_size = make_home_size(window.as_weak());
    let kb_panel = KeyboardPanel::new(folio_home_size.clone());
    let nav_size = folio_home_size.clone();
    let nav = NavBar::new(nav_size.clone(), kb_panel.clone());
    let overlay = overlay_ui::Main::new()?;
    let _shell = attach_overlay_shell(&overlay, backdrop_image(), folio_home_size.clone(), kb_panel.clone());
    overlay.show()?;
    debug_open_drawer(overlay.as_weak());

    // Theme selection inside Folio's SettingsDialog immediately updates Folio, Overlay & KeyboardPanel.
    {
        let weak = window.as_weak();
        let overlay_weak = overlay.as_weak();
        let kb_ref = kb_panel.clone();
        let sync_stamp = shared_sync_stamp.clone();
        window.on_theme_selected(move |id| {
            let id_str = id.to_string();
            let resolved = plasma_mobile::theme::resolve_theme_with_dir(
                &id_str,
                &plasma_mobile::theme::custom_themes_dir(),
            );
            let pal = resolved.to_palette();
            if let Ok(mut stamp) = sync_stamp.lock() {
                stamp.0 .0 = resolved.id.clone();
            }
            if let Some(w) = weak.upgrade() {
                apply_folio_theme_def(&w, &resolved);
                if wallpaper_path().is_none() {
                    let (sharp, blurred) = load_wallpaper_pair();
                    w.set_wallpaper_image(sharp);
                    w.set_wallpaper_blur_image(blurred);
                }
            }
            if let Some(ov) = overlay_weak.upgrade() {
                apply_shell_theme(&ov, &pal);
            }
            kb_ref.apply_theme(&pal);
            std::thread::spawn(move || {
                plasma_mobile::theme::set_active_theme(&id_str);
            });
        });
    }

    // Event-driven inotify watcher over plasmamobilerc & custom themes dir so
    // theme/grid changes made in plasma-settings-rs propagate LIVE with 0% idle CPU.
    thread_local! {
        static FOLIO_LIVE_SYNC_HANDLER: RefCell<Option<Box<dyn FnMut()>>> = RefCell::new(None);
        static FOLIO_RECENTS_HANDLER: RefCell<Option<Box<dyn FnMut()>>> = RefCell::new(None);
    }
    struct FolioHandlersGuard;
    impl Drop for FolioHandlersGuard {
        fn drop(&mut self) {
            FOLIO_LIVE_SYNC_HANDLER.with(|slot| {
                *slot.borrow_mut() = None;
            });
            FOLIO_RECENTS_HANDLER.with(|slot| {
                *slot.borrow_mut() = None;
            });
        }
    }
    let _folio_handlers_guard = FolioHandlersGuard;
    {
        let weak = window.as_weak();
        let overlay_weak = overlay.as_weak();
        let kb_ref = kb_panel.clone();
        let nav_weak = nav.window.as_weak();
        let nav_shown = nav.shown.clone();
        let nav_height_px = nav.height_px.clone();
        let state = state.clone();
        let last_ui_theme = RefCell::new(plasma_mobile::theme::theme_content_stamp());
        let last_ui_grid = RefCell::new(grid_cfg);
        let last_ui_editor = RefCell::new(initial_editor);
        FOLIO_LIVE_SYNC_HANDLER.with(|slot| {
            *slot.borrow_mut() = Some(Box::new(move || {
                let now_stamp = plasma_mobile::theme::theme_content_stamp();
                if *last_ui_theme.borrow() != now_stamp {
                    *last_ui_theme.borrow_mut() = now_stamp;
                    let pal = plasma_mobile::theme::active_theme().to_palette();
                    if let Some(w) = weak.upgrade() {
                        apply_folio_theme(&w);
                    }
                    if let Some(ov) = overlay_weak.upgrade() {
                        apply_shell_theme(&ov, &pal);
                    }
                    kb_ref.apply_theme(&pal);
                }
                let now_grid = plasma_mobile::appconfig::folio_grid_config();
                if *last_ui_grid.borrow() != now_grid {
                    *last_ui_grid.borrow_mut() = now_grid;
                    if let Some(w) = weak.upgrade() {
                        w.set_columns(now_grid.columns);
                        w.set_rows(now_grid.rows);
                        let mut st = state.borrow_mut();
                        st.layout.reflow_for_grid(now_grid.columns, now_grid.rows);
                        st.push_to(&w);
                    }
                }
                let now_editor = plasma_mobile::appconfig::editor_config();
                if *last_ui_editor.borrow() != now_editor {
                    let prev_editor = *last_ui_editor.borrow();
                    *last_ui_editor.borrow_mut() = now_editor;
                    if let Some(w) = weak.upgrade() {
                        apply_folio_editor_config(&w, &now_editor);
                    }
                    if let Some(ov) = overlay_weak.upgrade() {
                        apply_shell_editor_config(&ov, &now_editor);
                    }
                    nav_height_px.store(now_editor.navbar_height, Ordering::Relaxed);
                    if let Some(nv) = nav_weak.upgrade() {
                        apply_navbar_editor_config(&nv, &now_editor, nav_shown.load(Ordering::Acquire));
                    }
                    if prev_editor.kwin_effects_differ(&now_editor) {
                        recents::apply_editor_kwin_effects(now_editor);
                    }
                    if prev_editor.navbar_height != now_editor.navbar_height && recents::manage_windows() {
                        recents::reload_policy();
                    }
                }
            }));
        });
        let sync_pending = Arc::new(AtomicBool::new(false));
        let sync_flag = sync_pending.clone();
        let sync_stamp = shared_sync_stamp.clone();
        watch_config_and_themes(move || {
            plasma_mobile::zygote::sync_daemon_with_config();
            let now = (
                plasma_mobile::theme::theme_content_stamp(),
                plasma_mobile::appconfig::folio_grid_config(),
                plasma_mobile::appconfig::editor_config(),
            );
            let changed = sync_stamp
                .lock()
                .map(|mut prev| {
                    if *prev != now {
                        *prev = now;
                        true
                    } else {
                        false
                    }
                })
                .unwrap_or(true);
            if !changed {
                return;
            }
            if !sync_flag.swap(true, Ordering::AcqRel) {
                let flag = sync_flag.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    flag.store(false, Ordering::Release);
                    FOLIO_LIVE_SYNC_HANDLER.with(|slot| {
                        if let Some(handler) = slot.borrow_mut().as_mut() {
                            handler();
                        }
                    });
                });
            }
        });
    }
    window.window().on_close_requested(|| {
        let _ = slint::quit_event_loop();
        slint::CloseRequestResponse::HideWindow
    });

    {
        let (sharp, blurred) = load_wallpaper_pair();
        window.set_wallpaper_image(sharp);
        window.set_wallpaper_blur_image(blurred);
    }
    let _wallpaper_watch = watch_wallpaper_size(&window, |w, image| w.set_wallpaper_image(image));

    // Recent apps: event-driven open windows reported by KWin + active foreground
    // app tracking for true iOS / HyperOS reverse app close & minimize morphs.
    let recents_wake_pending = Arc::new(AtomicBool::new(false));
    let recents_wake_flag = recents_wake_pending.clone();
    let recents_backend = recents::start_with_wake(Arc::new(move || {
        if !recents_wake_flag.swap(true, Ordering::AcqRel) {
            let flag = recents_wake_flag.clone();
            let _ = slint::invoke_from_event_loop(move || {
                flag.store(false, Ordering::Release);
                FOLIO_RECENTS_HANDLER.with(|slot| {
                    if let Some(handler) = slot.borrow_mut().as_mut() {
                        handler();
                    }
                });
            });
        }
    }));
    let recents_apps: Vec<(folio_ui::FolioApp, String, String)> = apps_with_meta
        .iter()
        .map(|(app, meta)| {
            (
                app.clone(),
                meta.exec_bin.clone(),
                meta.startup_wm_class.clone(),
            )
        })
        .collect();
    let recents_weak = window.as_weak();
    let mut recents_order: Vec<String> = Vec::new();
    let recents_groups: Rc<RefCell<HashMap<String, Vec<String>>>> =
        Rc::new(RefCell::new(HashMap::new()));
    let recents_groups_handler = recents_groups.clone();
    let recents_model = Rc::new(VecModel::<folio_ui::RecentWindow>::default());
    window.set_recent_windows(ModelRc::from(recents_model.clone()));
    window.set_recents_memory_info(format_memory_summary().into());
    let recents_model = recents_model.clone();
    {
        let weak = window.as_weak();
        nav.window.on_go_home(move || {
            recents::go_home();
            if let Some(w) = weak.upgrade() {
                w.invoke_trigger_home_settle();
            }
        });
    }
    {
        let weak = window.as_weak();
        window.on_home_gesture_triggered(move || {
            if let Some(w) = weak.upgrade() {
                w.invoke_trigger_home_settle();
            }
        });
    }
    {
        let weak = window.as_weak();
        nav.window.on_open_recents(move || {
            recents::go_home();
            let weak = weak.clone();
            slint::Timer::single_shot(Duration::from_millis(280), move || {
                if let Some(window) = weak.upgrade() {
                    window.set_recents_memory_info(format_memory_summary().into());
                    window.invoke_open_recents();
                }
            });
        });
    }
    let mut last_list: Vec<recents::WindowInfo> = Vec::new();
    let mut last_version = 0u64;
    let mut had_visible_window = false;
    let mut handle_recents = move || {
        let mut changed = false;
        while let Ok(list) = recents_backend.updates.try_recv() {
            last_list = list;
            changed = true;
        }
        let version = recents::THUMB_VERSION.load(std::sync::atomic::Ordering::Relaxed);
        if version != last_version {
            last_version = version;
            changed = true;
        }
        let any_visible = last_list.iter().any(|w| !w.minimized);
        nav.update(nav_size.as_ref(), any_visible);

        // When all external apps close or minimize (animated natively by KWin 6),
        // run only the subtle homescreen settle on Folio itself.
        if had_visible_window && !any_visible {
            if let Some(win) = recents_weak.upgrade() {
                win.invoke_trigger_home_settle();
            }
        }
        had_visible_window = any_visible;

        let (true, Some(window_ref)) = (changed, recents_weak.upgrade()) else {
            return;
        };
        window_ref.set_recents_memory_info(format_memory_summary().into());
        let list = last_list.clone();

        // Most recently used first: the active window leads, newcomers follow.
        recents_order.retain(|id| list.iter().any(|w| &w.id == id));
        for w in &list {
            if !recents_order.contains(&w.id) {
                recents_order.insert(0, w.id.clone());
            }
        }
        if let Some(active) = list.iter().find(|w| w.active) {
            recents_order.retain(|id| id != &active.id);
            recents_order.insert(0, active.id.clone());
        }

        // Deduplicate by application so opening the same app multiple times never
        // produces duplicate cards in Recents. Keep the most recent window as the
        // representative card, and record all KWin IDs in that group so swiping up
        // closes every window belonging to the app.
        let mut grouped: Vec<(String, Vec<&recents::WindowInfo>, Option<&folio_ui::FolioApp>)> =
            Vec::new();
        for id in &recents_order {
            let Some(w) = list.iter().find(|win| &win.id == id) else {
                continue;
            };
            let found = recents_apps
                .iter()
                .find(|(app, exec_bin, wm_class)| {
                    recents::window_matches_app(w, app.storage_id.as_str(), exec_bin, wm_class)
                })
                .map(|(app, _, _)| app);
            let app_key = if let Some(app) = found {
                app.storage_id.as_str().to_ascii_lowercase()
            } else {
                let raw = if !w.app.is_empty() {
                    w.app.as_str()
                } else if !w.resource_class.is_empty() {
                    w.resource_class.as_str()
                } else {
                    w.title.as_str()
                };
                let norm = recents::normalize_app_token(raw);
                if norm.is_empty() {
                    w.id.clone()
                } else {
                    norm
                }
            };
            if let Some(entry) = grouped.iter_mut().find(|(k, _, _)| k == &app_key) {
                entry.1.push(w);
            } else {
                grouped.push((app_key, vec![w], found));
            }
        }

        let mut group_map: HashMap<String, Vec<String>> = HashMap::new();
        // Reverse order: oldest at index 0 (stacked behind/left), newest at count-1 (front/center).
        let items: Vec<folio_ui::RecentWindow> = grouped
            .into_iter()
            .rev()
            .map(|(_, wins, found)| {
                let primary = wins[0];
                let all_ids: Vec<String> = wins.iter().map(|w| w.id.clone()).collect();
                group_map.insert(primary.id.clone(), all_ids);

                let icon = match found {
                    Some(app) => app.icon.clone(),
                    None => {
                        let raw = if primary.app.is_empty() {
                            primary.resource_class.as_str()
                        } else {
                            primary.app.as_str()
                        };
                        let lower = raw.to_ascii_lowercase();
                        if lower.contains("settings") {
                            load_icon("preferences-system")
                        } else {
                            load_icon(raw)
                        }
                    }
                };
                let thumb = wins.iter().find_map(|w| recents::thumbnail(&w.id)).map(
                    |(width, height, rgba)| {
                        let cap = plasma_mobile::appconfig::AssetArea::Recents.px();
                        let (width, height, rgba) = shrink_rgba(width, height, rgba, cap);
                        slint::Image::from_rgba8(
                            slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
                                &rgba, width, height,
                            ),
                        )
                    },
                );
                folio_ui::RecentWindow {
                    has_thumbnail: thumb.is_some(),
                    thumbnail: thumb.unwrap_or_default(),
                    id: primary.id.clone().into(),
                    title: primary.title.clone().into(),
                    name: found
                        .map(|app| app.name.clone())
                        .unwrap_or_else(|| {
                            if !primary.title.is_empty() {
                                primary.title.clone().into()
                            } else {
                                primary.resource_class.clone().into()
                            }
                        }),
                    icon,
                }
            })
            .collect();
        *recents_groups_handler.borrow_mut() = group_map;
        // Update in place: replacing the whole model every few seconds destroyed the
        // cards (and any gesture or close animation running on them).
        let mut i = 0;
        for item in items {
            let mut handled = false;
            while i < recents_model.row_count() {
                let existing = recents_model.row_data(i).map(|row| row.id);
                if existing.as_ref() == Some(&item.id) {
                    recents_model.set_row_data(i, item.clone());
                    handled = true;
                    break;
                }
                // The row at `i` is gone unless the new window shows up further down.
                let later = (i + 1..recents_model.row_count())
                    .any(|j| recents_model.row_data(j).map(|row| row.id) == Some(item.id.clone()));
                if later {
                    recents_model.remove(i);
                } else {
                    break;
                }
            }
            if !handled {
                recents_model.insert(i, item);
            }
            i += 1;
        }
        while recents_model.row_count() > i {
            recents_model.remove(recents_model.row_count() - 1);
        }
    };
    handle_recents();
    FOLIO_RECENTS_HANDLER.with(|slot| {
        *slot.borrow_mut() = Some(Box::new(handle_recents));
    });
    let calc_icon;
    {
        let mut ic = shellbackend::IconCache::default();
        window.set_recents_icon_close(ic.load_px(&["window-close", "dialog-close"], true, 16));
        window.set_recents_icon_clear(ic.load_px(&["edit-clear-history", "edit-clear-all", "edit-clear"], true, 22));
        window.set_recents_icon_none(ic.load_px(&["edit-none", "dialog-cancel", "window-close"], true, 64));
        window.set_icon_search(ic.load_px(&["search", "edit-find"], true, 16));
        window.set_icon_clear(ic.load_px(&["edit-clear-locationbar-rtl", "edit-clear", "window-close"], true, 16));
        window.set_icon_arrow_up(ic.load_px(&["arrow-up", "go-up"], true, 16));
        window.set_icon_remove(ic.load_px(&["edit-delete-remove", "edit-delete", "emblem-favorite"], true, 16));
        window.set_icon_info(ic.load_px(&["documentinfo", "dialog-information", "help-about"], true, 16));
        window.set_icon_wallpaper(ic.load_px(&["edit-image", "preferences-desktop-wallpaper"], true, 22));
        window.set_icon_settings(ic.load_px(&["settings-configure", "configure"], true, 22));
        window.set_icon_widgets(ic.load_px(&["widget-alternatives", "list-add"], true, 22));
        window.set_icon_close(ic.load_px(&["window-close", "dialog-close"], true, 16));
        window.set_icon_back(ic.load_px(&["go-previous", "arrow-left"], true, 16));
        calc_icon = load_icon("accessories-calculator");
    }
    window.on_recent_activate(|id| recents::activate(id.as_str()));
    {
        let groups = recents_groups.clone();
        window.on_recent_close(move |id| {
            let ids = groups
                .borrow()
                .get(id.as_str())
                .cloned()
                .unwrap_or_else(|| vec![id.to_string()]);
            recents::close_many(&ids);
        });
    }
    window.on_recent_close_all(recents::close_all);

    let searchable = Rc::new(apps_with_meta);
    {
        let searchable = searchable.clone();
        let weak = window.as_weak();
        window.on_search_changed(move |query| {
            if let Some(window) = weak.upgrade() {
                let needle = query.trim().to_lowercase();
                let filtered: Vec<folio_ui::FolioApp> = if needle.is_empty() {
                    searchable.iter().map(|(app, _)| app.clone()).collect()
                } else {
                    searchable
                        .iter()
                        .filter(|(app, meta)| {
                            app.name.as_str().to_lowercase().contains(needle.as_str())
                                || meta.generic_name.to_lowercase().contains(needle.as_str())
                                || meta.keywords.to_lowercase().contains(needle.as_str())
                        })
                        .map(|(app, _)| app.clone())
                        .collect()
                };
                window.set_drawer_apps(ModelRc::new(VecModel::from(filtered)));
            }
        });
    }

    {
        let searchable = searchable.clone();
        let weak = window.as_weak();
        window.on_krunner_query_changed(move |query| {
            let Some(window) = weak.upgrade() else { return };
            let needle = query.trim().to_lowercase();
            if needle.is_empty() {
                window.set_search_results(ModelRc::new(VecModel::from(Vec::new())));
                return;
            }
            let mut results: Vec<folio_ui::SearchResult> = Vec::new();
            if let Some(val) = eval_simple_math(query.as_str()) {
                let formatted = format_math_result(val);
                results.push(folio_ui::SearchResult {
                    title: formatted.into(),
                    subtitle: format!("{} = ", query.trim()).into(),
                    icon: calc_icon.clone(),
                    storage_id: "".into(),
                    section: "Calculator".into(),
                });
            }
            let mut prefix_matches = Vec::new();
            let mut other_matches = Vec::new();
            for (app, meta) in searchable.iter() {
                let name_lc = app.name.as_str().to_lowercase();
                let gen_lc = meta.generic_name.to_lowercase();
                let comment_lc = meta.comment.to_lowercase();
                let kw_lc = meta.keywords.to_lowercase();
                if name_lc.starts_with(needle.as_str()) {
                    prefix_matches.push((app, meta));
                } else if name_lc.contains(needle.as_str())
                    || gen_lc.contains(needle.as_str())
                    || comment_lc.contains(needle.as_str())
                    || kw_lc.contains(needle.as_str())
                {
                    other_matches.push((app, meta));
                }
            }
            for (app, meta) in prefix_matches.into_iter().chain(other_matches).take(12) {
                let subtitle = if !meta.comment.is_empty() {
                    meta.comment.as_str()
                } else if !meta.generic_name.is_empty() {
                    meta.generic_name.as_str()
                } else {
                    app.category.as_str()
                };
                results.push(folio_ui::SearchResult {
                    title: app.name.clone(),
                    subtitle: subtitle.into(),
                    icon: app.icon.clone(),
                    storage_id: app.storage_id.clone(),
                    section: "Applications".into(),
                });
            }
            window.set_search_results(ModelRc::new(VecModel::from(results)));
        });
    }

    // Optional in-memory debug layout for screenshot verification of 4x6 grid + resizable folders.
    // ONLY active when PLASMA_MOBILE_DEBUG_LARGE_FOLDERS is explicitly set; NEVER saved to disk!
    if let Ok(dbg_folders) = env::var("PLASMA_MOBILE_DEBUG_LARGE_FOLDERS") {
        let mut st = state.borrow_mut();
        let ids: Vec<String> = st
            .apps
            .iter()
            .take(24)
            .map(|a| a.storage_id.to_string())
            .collect();
        if ids.len() >= 10 && dbg_folders == "4x2" {
            st.layout.favourites = ids.iter().take(4).cloned().collect();
            st.layout.placed.clear();
            // 4x2 half-screen folder across rows 0..2, cols 0..4 with 2 apps (matches user reference)
            st.layout.placed.push(PlacedEntry {
                is_folder: true,
                name: "Games".into(),
                apps: ids[0..2.min(ids.len())].to_vec(),
                page: 0,
                row: 0,
                column: 0,
                span_cols: 4,
                span_rows: 2,
                ..Default::default()
            });
            // 1x1 folder below at (row 2, col 0) with 2 apps
            st.layout.placed.push(PlacedEntry {
                is_folder: true,
                name: "Tools".into(),
                apps: ids[2..4.min(ids.len())].to_vec(),
                page: 0,
                row: 2,
                column: 0,
                span_cols: 1,
                span_rows: 1,
                ..Default::default()
            });
            // 3x2 folder at (row 3..5, col 0..3) with 9 apps (shows 5 direct + 2x2 overflow)
            st.layout.placed.push(PlacedEntry {
                is_folder: true,
                name: "Media".into(),
                apps: ids[0..9.min(ids.len())].to_vec(),
                page: 0,
                row: 3,
                column: 0,
                span_cols: 3,
                span_rows: 2,
                ..Default::default()
            });
            st.push_to(&window);
        } else if ids.len() >= 10 && dbg_folders == "1" {
            st.layout.favourites = ids.iter().take(4).cloned().collect();
            st.layout.placed.clear();
            // 2x2 Large Folder at (row 0..2, col 0..2) with 6 apps (shows 3 large + 2x2 overflow cluster)
            st.layout.placed.push(PlacedEntry {
                is_folder: true,
                name: "Essentials".into(),
                apps: ids[0..6.min(ids.len())].to_vec(),
                page: 0,
                row: 0,
                column: 0,
                span_cols: 2,
                span_rows: 2,
                ..Default::default()
            });
            // 2x1 Wide HyperOS Pill Folder at (row 0, col 2..4) with 5 apps (3 direct + mini overflow)
            let wide_end = 11.min(ids.len());
            st.layout.placed.push(PlacedEntry {
                is_folder: true,
                name: "Media".into(),
                apps: ids[6.min(ids.len())..wide_end].to_vec(),
                page: 0,
                row: 0,
                column: 2,
                span_cols: 2,
                span_rows: 1,
                ..Default::default()
            });
            // Normal 1x1 apps in row 1 col 2 & 3
            if ids.len() > 11 {
                st.layout.placed.push(PlacedEntry {
                    storage_id: ids[11].clone(),
                    page: 0,
                    row: 1,
                    column: 2,
                    ..Default::default()
                });
            }
            if ids.len() > 12 {
                st.layout.placed.push(PlacedEntry {
                    storage_id: ids[12].clone(),
                    page: 0,
                    row: 1,
                    column: 3,
                    ..Default::default()
                });
            }
            // Classic 1x1 Folder at (row 2, col 0)
            st.layout.placed.push(PlacedEntry {
                is_folder: true,
                name: "Tools".into(),
                apps: ids[0..4.min(ids.len())].to_vec(),
                page: 0,
                row: 2,
                column: 0,
                span_cols: 1,
                span_rows: 1,
                ..Default::default()
            });
            // Tall 1x2 Folder at (row 2..4, col 3) with 5 apps
            st.layout.placed.push(PlacedEntry {
                is_folder: true,
                name: "Work".into(),
                apps: ids[4.min(ids.len())..9.min(ids.len())].to_vec(),
                page: 0,
                row: 2,
                column: 3,
                span_cols: 1,
                span_rows: 2,
                ..Default::default()
            });
            // Fill remaining rows 2..5 with crisp normal app icons to showcase the full 4x6 grid
            let mut cursor = 13usize;
            for &(r, c) in &[
                (2, 1), (2, 2),
                (3, 0), (3, 1), (3, 2),
                (4, 0), (4, 1), (4, 2), (4, 3),
                (5, 0), (5, 1), (5, 2), (5, 3),
            ] {
                let id = ids[cursor % ids.len()].clone();
                cursor += 1;
                st.layout.placed.push(PlacedEntry {
                    storage_id: id,
                    page: 0,
                    row: r,
                    column: c,
                    ..Default::default()
                });
            }
            st.push_to(&window);
        }
    }

    // Development / headless visual test hook:
    // PLASMA_MOBILE_DEBUG_FOLIO=drawer|categories|expanded|folder|search|search-query|homescreen|settings|settings-dialog|launch-anim
    if let Ok(debug_mode) = env::var("PLASMA_MOBILE_DEBUG_FOLIO") {
        let mode = debug_mode.trim().to_ascii_lowercase();
        let weak = window.as_weak();
        let state_dbg = state.clone();
        let cats_dbg = categories_vec.clone();
        let apps_dbg = searchable.clone();
        slint::Timer::single_shot(Duration::from_millis(250), move || {
            let Some(w) = weak.upgrade() else { return };
            match mode.as_str() {
                "drawer" => w.invoke_debug_open_drawer(0),
                "categories" => w.invoke_debug_open_drawer(1),
                "expanded" => {
                    let idx = cats_dbg
                        .iter()
                        .position(|c| c.apps.row_count() > 4)
                        .unwrap_or(0) as i32;
                    w.invoke_debug_open_expanded_category(idx);
                }
                "folder" => {
                    let mut st = state_dbg.borrow_mut();
                    let folder_idx = match st.layout.placed.iter().position(|e| e.is_folder) {
                        Some(idx) => idx,
                        None => {
                            let sample: Vec<String> = st
                                .apps
                                .iter()
                                .take(5)
                                .map(|a| a.storage_id.to_string())
                                .collect();
                            st.layout.placed.push(PlacedEntry {
                                is_folder: true,
                                name: "Folder".to_owned(),
                                apps: sample,
                                page: 0,
                                row: 0,
                                column: 0,
                                ..Default::default()
                            });
                            st.push_to(&w);
                            st.layout.placed.len() - 1
                        }
                    };
                    drop(st);
                    w.invoke_debug_open_folder(folder_idx as i32);
                }
                "launch-anim" => {
                    let mut st = state_dbg.borrow_mut();
                    if st.layout.placed.is_empty() {
                        let ids: Vec<String> = st
                            .apps
                            .iter()
                            .take(12)
                            .map(|a| a.storage_id.to_string())
                            .collect();
                        st.layout.favourites = ids.iter().take(4).cloned().collect();
                        for (i, id) in ids.iter().take(8).enumerate() {
                            st.layout.placed.push(PlacedEntry {
                                storage_id: id.clone(),
                                page: 0,
                                row: (i / 4) as i32,
                                column: (i % 4) as i32,
                                ..Default::default()
                            });
                        }
                        st.push_to(&w);
                    }
                    drop(st);
                    w.invoke_debug_preview_launch_anim();
                }
                "homescreen" => {
                    let mut st = state_dbg.borrow_mut();
                    if st.layout.placed.is_empty() && st.layout.favourites.is_empty() {
                        let ids: Vec<String> = st
                            .apps
                            .iter()
                            .take(12)
                            .map(|a| a.storage_id.to_string())
                            .collect();
                        for (i, id) in ids.iter().take(4).enumerate() {
                            st.layout.favourites.push(id.clone());
                            st.layout.placed.push(PlacedEntry {
                                storage_id: id.clone(),
                                page: 0,
                                row: 0,
                                column: i as i32,
                                ..Default::default()
                            });
                        }
                        if ids.len() >= 7 {
                            st.layout.placed.push(PlacedEntry {
                                is_folder: true,
                                name: "Folder".to_owned(),
                                apps: ids[4..7].to_vec(),
                                page: 0,
                                row: 1,
                                column: 0,
                                ..Default::default()
                            });
                        }
                        if ids.len() >= 9 {
                            st.layout.placed.push(PlacedEntry {
                                storage_id: ids[7].clone(),
                                page: 0,
                                row: 1,
                                column: 1,
                                ..Default::default()
                            });
                            st.layout.placed.push(PlacedEntry {
                                storage_id: ids[8].clone(),
                                page: 1,
                                row: 0,
                                column: 0,
                                ..Default::default()
                            });
                        }
                        st.push_to(&w);
                    }
                }
                "search" => w.invoke_debug_open_search("".into()),
                "search-kb" => w.invoke_debug_open_search_kb("".into()),
                "search-query" => w.invoke_debug_open_search("fi".into()),
                "search-calc" => w.invoke_debug_open_search("24 * 7".into()),
                "settings" => w.invoke_debug_open_settings(),
                "settings-dialog" => w.invoke_debug_open_settings_dialog(),
                "recents" => {
                    let mock_win = |id: &str, title: &str, cls: &str, bg: [u8; 3], accent: [u8; 3]| {
                        let fake = recents::WindowInfo {
                            id: id.into(),
                            title: title.into(),
                            app: String::new(),
                            resource_class: cls.into(),
                            active: false,
                            minimized: false,
                        };
                        let found = apps_dbg
                            .iter()
                            .find(|(app, meta)| {
                                recents::window_matches_app(
                                    &fake,
                                    app.storage_id.as_str(),
                                    &meta.exec_bin,
                                    &meta.startup_wm_class,
                                )
                            })
                            .map(|(app, _)| app);
                        let (tw, th) = if w.window().size().width > w.window().size().height {
                            (640u32, 360u32)
                        } else {
                            (360u32, 740u32)
                        };
                        let mut rgba = vec![0u8; (tw * th * 4) as usize];
                        for y in 0..th {
                            for x in 0..tw {
                                let i = ((y * tw + x) * 4) as usize;
                                let is_header = y < 38;
                                let is_side = tw > th && x < 170;
                                let c = if is_header {
                                    accent
                                } else if is_side {
                                    [
                                        bg[0].saturating_add(12),
                                        bg[1].saturating_add(12),
                                        bg[2].saturating_add(14),
                                    ]
                                } else {
                                    bg
                                };
                                rgba[i] = c[0];
                                rgba[i + 1] = c[1];
                                rgba[i + 2] = c[2];
                                rgba[i + 3] = 255;
                            }
                        }
                        let thumb = slint::Image::from_rgba8(
                            slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
                                &rgba, tw, th,
                            ),
                        );
                        folio_ui::RecentWindow {
                            id: id.into(),
                            title: title.into(),
                            name: found
                                .map(|a| a.name.clone())
                                .unwrap_or_else(|| title.into()),
                            icon: found
                                .map(|a| a.icon.clone())
                                .unwrap_or_else(|| load_icon("preferences-system")),
                            thumbnail: thumb,
                            has_thumbnail: true,
                        }
                    };
                    let mock = Rc::new(VecModel::from(vec![
                        mock_win("mock-3", "RustDisks", "rustma-partitionmanager", [26, 30, 36], [41, 128, 185]),
                        mock_win("mock-2", "Rustsole", "rustma-qmlkonsole", [18, 20, 24], [38, 44, 52]),
                        mock_win("mock-1", "Rustma Settings", "plasma-settings", [28, 31, 36], [48, 56, 68]),
                    ]));
                    w.set_recents_memory_info(format_memory_summary().into());
                    w.set_recent_windows(ModelRc::from(mock));
                    w.invoke_open_recents();
                }
                _ => {}
            }
        });
    }

    // Debug env trigger: PLASMA_MOBILE_DEBUG_ABOUT=1 opens SettingsDialog directly on About System tab.
    if env::var("PLASMA_MOBILE_DEBUG_ABOUT").ok().as_deref() == Some("1") {
        let weak = window.as_weak();
        slint::Timer::single_shot(Duration::from_millis(250), move || {
            if let Some(w) = weak.upgrade() {
                w.invoke_debug_open_about_dialog();
            }
        });
    }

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
    window.on_prewarm_app(move |storage_id| {
        prewarm_desktop_entry(storage_id.as_str());
    });
    {
        let weak = window.as_weak();
        window.on_launch_app(move |storage_id| {
            launch_desktop_entry(storage_id.as_str());
            // Once the app is up the drawer should not still be open behind it.
            let weak = weak.clone();
            slint::Timer::single_shot(Duration::from_millis(900), move || {
                if let Some(window) = weak.upgrade() {
                    window.invoke_close_transients();
                }
            });
        });
    }

    {
        let state = state.clone();
        window.on_cell_occupied(move |page, row, column| {
            state
                .borrow()
                .layout
                .cell_occupied(page, row, column)
                .map(|index| index as i32)
                .unwrap_or(-1)
        });
    }

    {
        let state = state.clone();
        let weak = window.as_weak();
        window.on_place_app(move |storage_id, page, row, column, src_kind, src_index| {
            let Some(window) = weak.upgrade() else {
                return;
            };
            let cols = window.get_eff_columns().max(2);
            let rows = window.get_eff_rows().max(2);
            let mut state = state.borrow_mut();
            let moved = if src_kind == 1 && src_index >= 0 && (src_index as usize) < state.layout.placed.len() {
                // Moving an existing app or folder keeps its contents and span.
                Some(state.layout.placed.remove(src_index as usize))
            } else {
                state.remove_source(src_kind, src_index);
                None
            };
            let mut entry = moved.unwrap_or_else(|| PlacedEntry {
                storage_id: storage_id.to_string(),
                ..Default::default()
            });
            let sc = entry.eff_span_cols().min(cols);
            let sr = entry.eff_span_rows().min(rows);
            entry.page = page.max(0);
            entry.row = row.clamp(0, (rows - sr).max(0));
            entry.column = column.clamp(0, (cols - sc).max(0));
            state.layout.placed.push(entry);
            let new_idx = state.layout.placed.len() - 1;
            if state.layout.placed[new_idx].is_folder && (sc > 1 || sr > 1) {
                state.layout.resize_folder(new_idx, sc, sr, cols, rows);
            } else {
                state.layout.reflow_for_grid(cols, rows);
            }
            state.commit(&window);
        });
    }

    {
        let state = state.clone();
        let weak = window.as_weak();
        window.on_fav_app(move |storage_id, index, src_kind, src_index| {
            let Some(window) = weak.upgrade() else {
                return;
            };
            let mut state = state.borrow_mut();
            state.remove_source(src_kind, src_index);
            let at = (index.max(0) as usize).min(state.layout.favourites.len());
            state.layout.favourites.insert(at, storage_id.to_string());
            state.commit(&window);
        });
    }

    {
        let state = state.clone();
        let weak = window.as_weak();
        window.on_merge_app(move |storage_id, page, row, column, src_kind, src_index| {
            let Some(window) = weak.upgrade() else {
                return;
            };
            let mut state = state.borrow_mut();
            let id = storage_id.to_string();
            state.remove_source(src_kind, src_index);
            if let Some(target) = state
                .layout
                .placed
                .iter_mut()
                .find(|e| e.covers(page, row, column))
            {
                if target.is_folder {
                    if !target.apps.contains(&id) {
                        target.apps.push(id);
                    }
                } else if target.storage_id != id {
                    let existing = std::mem::take(&mut target.storage_id);
                    target.is_folder = true;
                    target.span_cols = 1;
                    target.span_rows = 1;
                    target.name = "Folder".to_owned();
                    target.apps = vec![existing, id];
                }
            } else {
                state.layout.placed.push(PlacedEntry {
                    storage_id: id,
                    page,
                    row,
                    column,
                    ..Default::default()
                });
            }
            state.commit(&window);
        });
    }

    {
        let state = state.clone();
        window.on_rename_folder(move |index, name| {
            let mut state = state.borrow_mut();
            if let Some(entry) = state.layout.placed.get_mut(index.max(0) as usize) {
                if entry.is_folder {
                    entry.name = name.to_string();
                }
            }
            let layout = state.layout.clone();
            std::thread::spawn(move || save_layout(&layout));
        });
    }

    {
        let state = state.clone();
        let weak = window.as_weak();
        window.on_resize_folder(move |index, span_cols, span_rows| {
            let Some(window) = weak.upgrade() else {
                return;
            };
            let cols = window.get_eff_columns().max(2);
            let rows = window.get_eff_rows().max(2);
            let mut state = state.borrow_mut();
            if index >= 0
                && state
                    .layout
                    .resize_folder(index as usize, span_cols, span_rows, cols, rows)
            {
                state.commit(&window);
            }
        });
    }

    {
        let state = state.clone();
        let weak = window.as_weak();
        window.on_folder_closed(move || {
            if let Some(window) = weak.upgrade() {
                state.borrow().push_to(&window);
            }
        });
    }

    {
        let state = state.clone();
        let weak = window.as_weak();
        window.on_remove_delegate(move |kind, index| {
            let Some(window) = weak.upgrade() else {
                return;
            };
            let mut state = state.borrow_mut();
            state.remove_source(kind, index);
            state.commit(&window);
        });
    }

    plasma_mobile::snapshot::arm(&window, "folio");
    plasma_mobile::snapshot::arm(&overlay, "folio-overlay");
    release_free_heap();
    window.run()?;
    Ok(())
}

fn build_categories(
    applications: &[(folio_ui::FolioApp, DesktopMeta)],
) -> Vec<folio_ui::FolioCategory> {
    // Matches KDE's /etc/xdg/menus/plasma-applications.menu order.
    let order = [
        "Development",
        "Science & Math",
        "Education",
        "Games",
        "Graphics",
        "Internet",
        "Multimedia",
        "Office",
        "System",
        "Utilities",
        "Help",
        "Lost & Found",
    ];
    order
        .iter()
        .filter_map(|name| {
            let apps: Vec<folio_ui::FolioApp> = applications
                .iter()
                .filter(|(_, meta)| meta.categories.iter().any(|c| c == name))
                .map(|(app, _)| app.clone())
                .collect();
            if apps.is_empty() {
                None
            } else {
                Some(folio_ui::FolioCategory {
                    name: (*name).into(),
                    apps: ModelRc::new(VecModel::from(apps)),
                })
            }
        })
        .collect()
}

