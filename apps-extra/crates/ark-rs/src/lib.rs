// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

mod archive;

use archive::{
    add_to_archive, build_virtual_breadcrumbs, create_archive, discover_archives, extract_archive,
    list_virtual_dir, open_archive, test_archive_integrity, ArchiveFormat, ArchiveSummary,
    CompressionLevel, DisplayEntry,
};
use rustma_extra_common::icons::{load_color_icon, load_icon};
use rustma_extra_common::snapshot;
use rustma_extra_common::theme;
use rustma_extra_common::util::{apply_virtual_key, format_bytes, home_dir};
use slint::{ComponentHandle, Image, ModelRc, SharedString, VecModel};
use std::cell::Cell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

fn lock_or_recover<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

slint::include_modules!();

struct AppState {
    archive: Option<ArchiveSummary>,
    current_vdir: String,
    filter: String,
    visible_entries: Vec<DisplayEntry>,
    selected_paths: HashSet<String>,
}

fn expand_tilde(raw: &str) -> PathBuf {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("~/") {
        home_dir().join(rest)
    } else if trimmed == "~" {
        home_dir()
    } else {
        PathBuf::from(trimmed)
    }
}

fn color_or_sym(name: &str, px: u32) -> Image {
    let img = load_color_icon(name, px);
    if img.size().width > 0 {
        img
    } else {
        load_icon(name, px)
    }
}

fn populate_discovered(ui: &Main) {
    let items: Vec<DiscoveredArchiveItem> = discover_archives()
        .into_iter()
        .map(|a| DiscoveredArchiveItem {
            name: SharedString::from(&a.name),
            path: SharedString::from(a.path.to_string_lossy().as_ref()),
            parent_label: SharedString::from(&a.parent_label),
            format_label: SharedString::from(a.format.short_ext()),
            size_text: SharedString::from(&a.size_text),
            modified_text: SharedString::from(&a.modified_text),
            icon: color_or_sym(a.format.icon_name(), 28),
        })
        .collect();
    ui.set_discovered_archives(ModelRc::new(VecModel::from(items)));
}

fn sync_archive_view(ui: &Main, state: &mut AppState) {
    let Some(summary) = state.archive.as_ref() else {
        ui.set_archive_open(false);
        ui.set_entries(ModelRc::new(VecModel::from(Vec::<ArkEntryItem>::new())));
        ui.set_breadcrumbs(ModelRc::new(VecModel::from(Vec::<ArkBreadcrumb>::new())));
        ui.set_selected_count(0);
        ui.set_all_selected(false);
        return;
    };

    ui.set_archive_open(true);
    ui.set_archive_name(SharedString::from(&summary.name));
    ui.set_archive_path(SharedString::from(summary.path.to_string_lossy().as_ref()));
    ui.set_archive_format_label(SharedString::from(summary.format.label()));
    ui.set_archive_supports_add(summary.format.supports_add());
    ui.set_current_vdir(SharedString::from(&state.current_vdir));
    ui.set_archive_subtitle(SharedString::from(format!(
        "{} files · {} · {}",
        summary.file_count,
        format_bytes(summary.archive_size),
        summary.overall_ratio_text()
    )));

    // Properties sheet fields
    ui.set_prop_archive_size(SharedString::from(format_bytes(summary.archive_size)));
    ui.set_prop_uncompressed_size(SharedString::from(format_bytes(summary.total_uncompressed)));
    ui.set_prop_ratio(SharedString::from(summary.overall_ratio_text()));
    ui.set_prop_counts(SharedString::from(format!(
        "{} files, {} folders",
        summary.file_count, summary.dir_count
    )));
    ui.set_prop_icon(color_or_sym(summary.format.icon_name(), 32));

    // Breadcrumbs
    let raw_crumbs = build_virtual_breadcrumbs(&summary.name, &state.current_vdir);
    let last_idx = raw_crumbs.len().saturating_sub(1);
    let crumbs: Vec<ArkBreadcrumb> = raw_crumbs
        .into_iter()
        .enumerate()
        .map(|(i, (label, vpath))| ArkBreadcrumb {
            label: SharedString::from(label),
            vpath: SharedString::from(vpath),
            is_last: i == last_idx,
        })
        .collect();
    ui.set_breadcrumbs(ModelRc::new(VecModel::from(crumbs)));

    // Visible entries
    let visible = list_virtual_dir(&summary.entries, &state.current_vdir, &state.filter);
    let all_sel = !visible.is_empty()
        && visible
            .iter()
            .all(|e| state.selected_paths.contains(&e.full_path));

    let rows: Vec<ArkEntryItem> = visible
        .iter()
        .map(|e| ArkEntryItem {
            full_path: SharedString::from(&e.full_path),
            name: SharedString::from(&e.name),
            subtitle: SharedString::from(&e.rel_subtitle),
            is_dir: e.is_dir,
            size_text: SharedString::from(e.size_text()),
            compressed_text: SharedString::from(e.compressed_text()),
            ratio_text: SharedString::from(e.ratio_text()),
            modified_text: SharedString::from(&e.modified),
            selected: state.selected_paths.contains(&e.full_path),
            icon: color_or_sym(e.icon_name, 32),
        })
        .collect();

    state.visible_entries = visible;
    ui.set_entries(ModelRc::new(VecModel::from(rows)));
    ui.set_selected_count(state.selected_paths.len() as i32);
    ui.set_all_selected(all_sel);
}

fn show_banner(ui: &Main, kind: i32, text: impl Into<String>) {
    ui.set_banner_type(kind);
    ui.set_banner_text(SharedString::from(text.into()));
    ui.set_banner_shown(true);
}

fn open_archive_async(ui: &Main, state: Arc<Mutex<AppState>>, path: PathBuf) {
    if !path.is_file() {
        show_banner(ui, 2, format!("Archive not found: {}", path.display()));
        return;
    }
    ui.set_busy(true);
    ui.set_busy_text(SharedString::from(format!(
        "Opening {}…",
        path.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string())
    )));
    ui.set_banner_shown(false);

    let weak = ui.as_weak();
    std::thread::spawn(move || {
        let result = open_archive(&path);
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else { return };
            ui.set_busy(false);
            match result {
                Ok(summary) => {
                    let mut st = lock_or_recover(&state);
                    st.archive = Some(summary);
                    st.current_vdir.clear();
                    st.filter.clear();
                    st.selected_paths.clear();
                    ui.set_filter_query(SharedString::default());
                    sync_archive_view(&ui, &mut st);
                }
                Err(err) => {
                    show_banner(&ui, 2, err);
                }
            }
        });
    });
}

fn parse_cli(args: &[String]) -> (Option<PathBuf>, Option<PathBuf>) {
    let mut open_path = None;
    let mut create_src = None;
    let mut iter = args.iter().skip(1);
    while let Some(arg) = iter.next() {
        if arg == "--create" {
            if let Some(p) = iter.next() {
                create_src = Some(expand_tilde(p));
            }
        } else if !arg.starts_with('-') && open_path.is_none() {
            open_path = Some(expand_tilde(arg));
        }
    }
    (open_path, create_src)
}

pub fn run_with_args(args: &[String]) -> i32 {
    match run_inner(args) {
        Ok(()) => 0,
        Err(err) => {
            eprintln!("ark-rs: {err}");
            1
        }
    }
}

fn run_inner(args: &[String]) -> Result<(), slint::PlatformError> {
    snapshot::install_headless_if_requested();

    let ui = Main::new()?;
    let _pal = rustma_extra_common::apply_theme_to_slint!(&ui, Theme);

    // Live theme reload timer (watches ~/.config/plasmamobilerc)
    let _theme_timer = {
        let weak = ui.as_weak();
        let last = Cell::new(theme::theme_stamp());
        let timer = slint::Timer::default();
        timer.start(slint::TimerMode::Repeated, Duration::from_secs(2), move || {
            let now = theme::theme_stamp();
            if now != last.get() {
                last.set(now);
                if let Some(win) = weak.upgrade() {
                    let _ = rustma_extra_common::apply_theme_to_slint!(&win, Theme);
                }
            }
        });
        timer
    };

    // Load crisp Breeze icons
    ui.set_ic_ark(color_or_sym("ark", 32));
    ui.set_ic_back(load_icon("go-previous", 22));
    ui.set_ic_up(load_icon("go-up", 16));
    ui.set_ic_extract(load_icon("archive-extract", 22));
    ui.set_ic_extract_16(load_icon("archive-extract", 16));
    ui.set_ic_create(load_icon("archive-insert", 22));
    ui.set_ic_create_16(load_icon("archive-insert", 16));
    ui.set_ic_add(load_icon("list-add", 22));
    ui.set_ic_add_16(load_icon("list-add", 16));
    ui.set_ic_test(load_icon("dialog-ok-apply", 22));
    ui.set_ic_test_16(load_icon("dialog-ok-apply", 16));
    ui.set_ic_properties(load_icon("document-properties", 22));
    ui.set_ic_search(load_icon("edit-find", 16));
    ui.set_ic_folder(load_icon("folder", 16));
    ui.set_ic_archive(load_icon("application-x-archive", 22));
    ui.set_ic_archive_16(load_icon("application-x-archive", 16));
    ui.set_ic_ok(load_icon("dialog-ok", 18));
    ui.set_ic_warn(load_icon("dialog-warning", 18));
    ui.set_ic_error(load_icon("dialog-error", 18));
    ui.set_ic_close(load_icon("window-close", 16));
    ui.set_ic_refresh(load_icon("view-refresh", 22));

    let state = Arc::new(Mutex::new(AppState {
        archive: None,
        current_vdir: String::new(),
        filter: String::new(),
        visible_entries: Vec::new(),
        selected_paths: HashSet::new(),
    }));

    populate_discovered(&ui);

    // Pre-populate create sheet defaults
    let home = home_dir();
    let default_src = if home.join("Documents").is_dir() {
        home.join("Documents")
    } else {
        home.clone()
    };
    let default_dest = if home.join("Downloads").is_dir() {
        home.join("Downloads")
    } else {
        home.clone()
    };
    ui.set_create_source_input(SharedString::from(default_src.to_string_lossy().as_ref()));
    ui.set_create_dest_input(SharedString::from(default_dest.to_string_lossy().as_ref()));
    ui.set_create_name_input(SharedString::from("documents-backup"));

    // Wire callbacks
    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_open_archive_path(move |raw| {
            let Some(ui) = weak.upgrade() else { return };
            let path = expand_tilde(raw.as_str());
            open_archive_async(&ui, st.clone(), path);
        });
    }

    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_close_archive(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut s = lock_or_recover(&st);
            s.archive = None;
            s.current_vdir.clear();
            s.filter.clear();
            s.selected_paths.clear();
            ui.set_filter_query(SharedString::default());
            ui.set_banner_shown(false);
            ui.set_active_sheet(0);
            sync_archive_view(&ui, &mut s);
            populate_discovered(&ui);
        });
    }

    {
        let weak = ui.as_weak();
        ui.on_refresh_discovered(move || {
            if let Some(ui) = weak.upgrade() {
                populate_discovered(&ui);
            }
        });
    }

    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_navigate_vdir(move |vpath| {
            let Some(ui) = weak.upgrade() else { return };
            let mut s = lock_or_recover(&st);
            s.current_vdir = vpath.to_string();
            s.filter.clear();
            ui.set_filter_query(SharedString::default());
            sync_archive_view(&ui, &mut s);
        });
    }

    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_navigate_up(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut s = lock_or_recover(&st);
            if let Some((parent, _)) = s.current_vdir.rsplit_once('/') {
                s.current_vdir = parent.to_string();
            } else {
                s.current_vdir.clear();
            }
            sync_archive_view(&ui, &mut s);
        });
    }

    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_filter_changed(move |q| {
            let Some(ui) = weak.upgrade() else { return };
            let mut s = lock_or_recover(&st);
            s.filter = q.to_string();
            sync_archive_view(&ui, &mut s);
        });
    }

    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_entry_clicked(move |idx| {
            let Some(ui) = weak.upgrade() else { return };
            let mut s = lock_or_recover(&st);
            let Some(entry) = s.visible_entries.get(idx as usize).cloned() else {
                return;
            };
            if entry.is_dir {
                s.current_vdir = entry.full_path;
                s.filter.clear();
                ui.set_filter_query(SharedString::default());
            } else if !s.selected_paths.remove(&entry.full_path) {
                s.selected_paths.insert(entry.full_path);
            }
            sync_archive_view(&ui, &mut s);
        });
    }

    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_entry_toggled(move |idx| {
            let Some(ui) = weak.upgrade() else { return };
            let mut s = lock_or_recover(&st);
            let Some(entry) = s.visible_entries.get(idx as usize).cloned() else {
                return;
            };
            if !s.selected_paths.remove(&entry.full_path) {
                s.selected_paths.insert(entry.full_path);
            }
            sync_archive_view(&ui, &mut s);
        });
    }

    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_toggle_select_all(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut s = lock_or_recover(&st);
            let all_now = !s.visible_entries.is_empty()
                && s.visible_entries
                    .iter()
                    .all(|e| s.selected_paths.contains(&e.full_path));
            if all_now {
                let paths: Vec<String> = s
                    .visible_entries
                    .iter()
                    .map(|e| e.full_path.clone())
                    .collect();
                for p in paths {
                    s.selected_paths.remove(&p);
                }
            } else {
                let paths: Vec<String> = s
                    .visible_entries
                    .iter()
                    .map(|e| e.full_path.clone())
                    .collect();
                for p in paths {
                    s.selected_paths.insert(p);
                }
            }
            sync_archive_view(&ui, &mut s);
        });
    }

    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_open_extract_sheet(move |selected_only| {
            let Some(ui) = weak.upgrade() else { return };
            let s = lock_or_recover(&st);
            let dest = s
                .archive
                .as_ref()
                .and_then(|a| a.path.parent().map(PathBuf::from))
                .unwrap_or_else(home_dir);
            ui.set_extract_dest_input(SharedString::from(dest.to_string_lossy().as_ref()));
            ui.set_extract_selected_only(selected_only && !s.selected_paths.is_empty());
            ui.set_active_sheet(1);
        });
    }

    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_quick_extract_dest(move |which| {
            let Some(ui) = weak.upgrade() else { return };
            let h = home_dir();
            let path = match which {
                0 => lock_or_recover(&st)
                    .archive
                    .as_ref()
                    .and_then(|a| a.path.parent().map(PathBuf::from))
                    .unwrap_or(h),
                1 => h.join("Downloads"),
                _ => h.join("Documents"),
            };
            ui.set_extract_dest_input(SharedString::from(path.to_string_lossy().as_ref()));
        });
    }

    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_confirm_extract(move || {
            let Some(ui) = weak.upgrade() else { return };
            let (archive_path, format, selected) = {
                let s = lock_or_recover(&st);
                let Some(a) = s.archive.as_ref() else { return };
                let sel = if ui.get_extract_selected_only() {
                    s.selected_paths.iter().cloned().collect::<Vec<_>>()
                } else {
                    Vec::new()
                };
                (a.path.clone(), a.format, sel)
            };
            let dest = expand_tilde(ui.get_extract_dest_input().as_str());
            let into_sub = ui.get_extract_into_subfolder();
            ui.set_active_sheet(0);
            ui.set_busy(true);
            ui.set_busy_text(SharedString::from(if selected.is_empty() {
                "Extracting archive…"
            } else {
                "Extracting selected items…"
            }));

            let weak2 = ui.as_weak();
            std::thread::spawn(move || {
                let res = extract_archive(&archive_path, format, &dest, into_sub, &selected);
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = weak2.upgrade() else { return };
                    ui.set_busy(false);
                    match res {
                        Ok(out_dir) => {
                            show_banner(&ui, 0, format!("Extracted to {}", out_dir.display()));
                        }
                        Err(err) => {
                            show_banner(&ui, 2, err);
                        }
                    }
                });
            });
        });
    }

    {
        let weak = ui.as_weak();
        ui.on_open_create_sheet(move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_active_sheet(2);
            }
        });
    }

    {
        let weak = ui.as_weak();
        ui.on_quick_create_source(move |which| {
            let Some(ui) = weak.upgrade() else { return };
            let h = home_dir();
            let (p, suggested) = match which {
                0 => (h.join("Documents"), "documents-backup"),
                1 => (h.join("Downloads"), "downloads-backup"),
                _ => (h.join("Pictures"), "pictures-backup"),
            };
            ui.set_create_source_input(SharedString::from(p.to_string_lossy().as_ref()));
            ui.set_create_name_input(SharedString::from(suggested));
        });
    }

    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_confirm_create(move || {
            let Some(ui) = weak.upgrade() else { return };
            let src = expand_tilde(ui.get_create_source_input().as_str());
            let dest = expand_tilde(ui.get_create_dest_input().as_str());
            let name = ui.get_create_name_input().to_string();
            let format = match ui.get_create_format_idx() {
                1 => ArchiveFormat::TarXz,
                2 => ArchiveFormat::TarZst,
                3 => ArchiveFormat::Zip,
                4 => ArchiveFormat::SevenZ,
                _ => ArchiveFormat::TarGz,
            };
            let level = match ui.get_create_level_idx() {
                0 => CompressionLevel::Fast,
                2 => CompressionLevel::Ultra,
                _ => CompressionLevel::Normal,
            };

            ui.set_active_sheet(0);
            ui.set_busy(true);
            ui.set_busy_text(SharedString::from(format!(
                "Creating {}{}…",
                name.trim(),
                format.short_ext()
            )));

            let weak2 = ui.as_weak();
            let st2 = st.clone();
            std::thread::spawn(move || {
                let res = create_archive(&dest, &name, format, level, &src);
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = weak2.upgrade() else { return };
                    ui.set_busy(false);
                    match res {
                        Ok(created_path) => {
                            populate_discovered(&ui);
                            show_banner(
                                &ui,
                                0,
                                format!("Created {}", created_path.display()),
                            );
                            open_archive_async(&ui, st2.clone(), created_path);
                        }
                        Err(err) => {
                            show_banner(&ui, 2, err);
                        }
                    }
                });
            });
        });
    }

    {
        let weak = ui.as_weak();
        ui.on_open_add_sheet(move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_add_source_input(SharedString::from(home_dir().to_string_lossy().as_ref()));
                ui.set_active_sheet(3);
            }
        });
    }

    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_confirm_add(move || {
            let Some(ui) = weak.upgrade() else { return };
            let (archive_path, format) = {
                let s = lock_or_recover(&st);
                let Some(a) = s.archive.as_ref() else { return };
                (a.path.clone(), a.format)
            };
            let src = expand_tilde(ui.get_add_source_input().as_str());
            ui.set_active_sheet(0);
            ui.set_busy(true);
            ui.set_busy_text(SharedString::from("Adding files to archive…"));

            let weak2 = ui.as_weak();
            let st2 = st.clone();
            std::thread::spawn(move || {
                let res = add_to_archive(&archive_path, format, &src);
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = weak2.upgrade() else { return };
                    ui.set_busy(false);
                    match res {
                        Ok(()) => {
                            show_banner(&ui, 0, format!("Added {} to archive", src.display()));
                            open_archive_async(&ui, st2.clone(), archive_path);
                        }
                        Err(err) => show_banner(&ui, 2, err),
                    }
                });
            });
        });
    }

    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_test_integrity(move || {
            let Some(ui) = weak.upgrade() else { return };
            let (archive_path, format) = {
                let s = lock_or_recover(&st);
                let Some(a) = s.archive.as_ref() else { return };
                (a.path.clone(), a.format)
            };
            ui.set_busy(true);
            ui.set_busy_text(SharedString::from("Testing archive integrity…"));

            let weak2 = ui.as_weak();
            std::thread::spawn(move || {
                let res = test_archive_integrity(&archive_path, format);
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = weak2.upgrade() else { return };
                    ui.set_busy(false);
                    match res {
                        Ok(msg) => show_banner(&ui, 0, msg),
                        Err(err) => show_banner(&ui, 2, err),
                    }
                });
            });
        });
    }

    {
        let weak = ui.as_weak();
        ui.on_open_properties_sheet(move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_active_sheet(4);
            }
        });
    }

    {
        let weak = ui.as_weak();
        ui.on_dismiss_banner(move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_banner_shown(false);
            }
        });
    }

    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_virtual_key(move |key| {
            let Some(ui) = weak.upgrade() else { return };
            match ui.get_active_input() {
                1 => {
                    let mut val = ui.get_open_path_input().to_string();
                    let enter = apply_virtual_key(&mut val, key.as_str(), false);
                    ui.set_open_path_input(SharedString::from(&val));
                    if enter {
                        ui.set_keyboard_visible(false);
                        open_archive_async(&ui, st.clone(), expand_tilde(&val));
                    }
                }
                2 => {
                    let mut val = ui.get_filter_query().to_string();
                    let enter = apply_virtual_key(&mut val, key.as_str(), false);
                    ui.set_filter_query(SharedString::from(&val));
                    let mut s = lock_or_recover(&st);
                    s.filter = val;
                    sync_archive_view(&ui, &mut s);
                    if enter {
                        ui.set_keyboard_visible(false);
                    }
                }
                3 => {
                    let mut val = ui.get_extract_dest_input().to_string();
                    let enter = apply_virtual_key(&mut val, key.as_str(), false);
                    ui.set_extract_dest_input(SharedString::from(&val));
                    if enter {
                        ui.set_keyboard_visible(false);
                    }
                }
                4 => {
                    let mut val = ui.get_create_source_input().to_string();
                    let enter = apply_virtual_key(&mut val, key.as_str(), false);
                    ui.set_create_source_input(SharedString::from(&val));
                    if enter {
                        ui.set_keyboard_visible(false);
                    }
                }
                5 => {
                    let mut val = ui.get_create_name_input().to_string();
                    let enter = apply_virtual_key(&mut val, key.as_str(), false);
                    ui.set_create_name_input(SharedString::from(&val));
                    if enter {
                        ui.set_keyboard_visible(false);
                    }
                }
                6 => {
                    let mut val = ui.get_create_dest_input().to_string();
                    let enter = apply_virtual_key(&mut val, key.as_str(), false);
                    ui.set_create_dest_input(SharedString::from(&val));
                    if enter {
                        ui.set_keyboard_visible(false);
                    }
                }
                7 => {
                    let mut val = ui.get_add_source_input().to_string();
                    let enter = apply_virtual_key(&mut val, key.as_str(), false);
                    ui.set_add_source_input(SharedString::from(&val));
                    if enter {
                        ui.set_keyboard_visible(false);
                    }
                }
                _ => {}
            }
        });
    }

    // Handle CLI args or debug view for headless screenshots
    let (cli_open, cli_create) = parse_cli(args);
    if let Some(src) = cli_create {
        ui.set_create_source_input(SharedString::from(src.to_string_lossy().as_ref()));
        if let Some(stem) = src.file_name().map(|n| n.to_string_lossy().into_owned()) {
            ui.set_create_name_input(SharedString::from(stem));
        }
        if let Some(parent) = src.parent() {
            ui.set_create_dest_input(SharedString::from(parent.to_string_lossy().as_ref()));
        }
        ui.set_active_sheet(2);
    } else if let Some(path) = cli_open {
        // Synchronous load at startup so headless screenshots see populated entries immediately!
        match open_archive(&path) {
            Ok(summary) => {
                let mut s = lock_or_recover(&state);
                s.archive = Some(summary);
                sync_archive_view(&ui, &mut s);
            }
            Err(err) => show_banner(&ui, 2, err),
        }
    }

    if let Ok(debug_view) = std::env::var("RUSTMA_ARK_DEBUG_VIEW") {
        match debug_view.trim().to_lowercase().as_str() {
            "archive" => {
                if lock_or_recover(&state).archive.is_none() {
                    if let Some(first) = discover_archives().into_iter().next() {
                        if let Ok(summary) = open_archive(&first.path) {
                            let mut s = lock_or_recover(&state);
                            s.archive = Some(summary);
                            sync_archive_view(&ui, &mut s);
                        }
                    }
                }
            }
            "create" => {
                ui.set_active_sheet(2);
            }
            "properties" => {
                if lock_or_recover(&state).archive.is_none() {
                    if let Some(first) = discover_archives().into_iter().next() {
                        if let Ok(summary) = open_archive(&first.path) {
                            let mut s = lock_or_recover(&state);
                            s.archive = Some(summary);
                            sync_archive_view(&ui, &mut s);
                        }
                    }
                }
                if lock_or_recover(&state).archive.is_some() {
                    ui.set_active_sheet(4);
                }
            }
            _ => {}
        }
    }

    snapshot::arm(&ui, "rustma-ark");
    ui.run()
}
