// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

mod fs_model;

use fs_model::{
    build_breadcrumbs, create_folder, default_places, delete_entry, list_directory, open_with_xdg,
    rename_entry, FileEntry, PlaceItem, SortBy,
};
use rustma_extra_common::icons::{load_color_icon, load_icon};
use rustma_extra_common::snapshot;
use rustma_extra_common::util::{apply_virtual_key, home_dir};
use slint::{ComponentHandle, Image, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

slint::include_modules!();

struct AppState {
    current_dir: PathBuf,
    places: Vec<PlaceItem>,
    entries: Vec<FileEntry>,
    show_hidden: bool,
    sort_by: SortBy,
    search_query: String,
    selected_idx: Option<usize>,
}

fn parse_start_dir(args: &[String]) -> PathBuf {
    let mut iter = args.iter().skip(1);
    while let Some(arg) = iter.next() {
        if arg == "--dir" {
            if let Some(p) = iter.next() {
                let pb = PathBuf::from(p);
                if pb.is_dir() {
                    return pb;
                }
            }
        } else if !arg.starts_with('-') {
            let pb = PathBuf::from(arg);
            if pb.is_dir() {
                return pb;
            }
        }
    }
    let home = home_dir();
    if home.is_dir() {
        home
    } else {
        PathBuf::from("/")
    }
}

fn icon_for_entry(entry: &FileEntry, px: u32) -> Image {
    let img = load_color_icon(entry.icon_name, px);
    if img.size().width > 0 {
        img
    } else {
        load_icon(if entry.is_dir { "folder" } else { "text-x-generic" }, px)
    }
}

fn build_grid_rows(entries: &[FileEntry]) -> ModelRc<FileGridRow> {
    let mut rows = Vec::new();
    for chunk_start in (0..entries.len()).step_by(3) {
        let cell = |offset: usize| -> (bool, i32, SharedString, Image, bool, bool) {
            let idx = chunk_start + offset;
            if let Some(e) = entries.get(idx) {
                (
                    true,
                    idx as i32,
                    SharedString::from(&e.name),
                    icon_for_entry(e, 48),
                    e.is_dir,
                    e.is_hidden,
                )
            } else {
                (false, -1, SharedString::default(), Image::default(), false, false)
            }
        };
        let (c0v, c0i, c0n, c0ic, c0d, c0h) = cell(0);
        let (c1v, c1i, c1n, c1ic, c1d, c1h) = cell(1);
        let (c2v, c2i, c2n, c2ic, c2d, c2h) = cell(2);
        rows.push(FileGridRow {
            c0_valid: c0v,
            c0_idx: c0i,
            c0_name: c0n,
            c0_icon: c0ic,
            c0_is_dir: c0d,
            c0_hidden: c0h,
            c1_valid: c1v,
            c1_idx: c1i,
            c1_name: c1n,
            c1_icon: c1ic,
            c1_is_dir: c1d,
            c1_hidden: c1h,
            c2_valid: c2v,
            c2_idx: c2i,
            c2_name: c2n,
            c2_icon: c2ic,
            c2_is_dir: c2d,
            c2_hidden: c2h,
        });
    }
    ModelRc::new(VecModel::from(rows))
}

fn refresh_directory(ui: &Main, state: &mut AppState) {
    match list_directory(
        &state.current_dir,
        state.show_hidden,
        state.sort_by,
        &state.search_query,
    ) {
        Ok(entries) => {
            state.entries = entries;
            ui.set_status_error(SharedString::default());
        }
        Err(err) => {
            state.entries.clear();
            ui.set_status_error(SharedString::from(err));
        }
    }

    let home = home_dir();
    let dir_name = if state.current_dir == PathBuf::from("/") {
        "Root (/)".to_string()
    } else if state.current_dir == home {
        "Home".to_string()
    } else {
        state
            .current_dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| state.current_dir.to_string_lossy().into_owned())
    };
    ui.set_current_dir_name(SharedString::from(dir_name));
    ui.set_current_path(SharedString::from(
        state.current_dir.to_string_lossy().as_ref(),
    ));
    ui.set_can_go_up(state.current_dir.parent().is_some());

    let count = state.entries.len();
    ui.set_item_count_text(SharedString::from(if count == 1 {
        format!("1 item · Sorted by {}", state.sort_by.label())
    } else {
        format!("{count} items · Sorted by {}", state.sort_by.label())
    }));

    // Places model
    let place_items: Vec<PlaceEntry> = state
        .places
        .iter()
        .map(|p| PlaceEntry {
            label: SharedString::from(&p.label),
            path: SharedString::from(p.path.to_string_lossy().as_ref()),
            icon: load_icon(p.icon_name, 22),
            selected: p.path == state.current_dir,
        })
        .collect();
    ui.set_places(ModelRc::new(VecModel::from(place_items)));

    // Breadcrumbs model
    let crumbs = build_breadcrumbs(&state.current_dir);
    let last_idx = crumbs.len().saturating_sub(1);
    let crumb_items: Vec<BreadcrumbItem> = crumbs
        .into_iter()
        .enumerate()
        .map(|(i, c)| BreadcrumbItem {
            label: SharedString::from(c.label),
            path: SharedString::from(c.path.to_string_lossy().as_ref()),
            is_last: i == last_idx,
        })
        .collect();
    ui.set_breadcrumbs(ModelRc::new(VecModel::from(crumb_items)));

    // List model
    let list_items: Vec<FileListItem> = state
        .entries
        .iter()
        .map(|e| FileListItem {
            name: SharedString::from(&e.name),
            path: SharedString::from(e.path.to_string_lossy().as_ref()),
            is_dir: e.is_dir,
            is_hidden: e.is_hidden,
            size_text: SharedString::from(&e.size_text),
            modified_text: SharedString::from(&e.modified_text),
            mime_label: SharedString::from(e.mime_label),
            permissions: SharedString::from(&e.permissions_text),
            icon: icon_for_entry(e, 32),
        })
        .collect();
    ui.set_entries(ModelRc::new(VecModel::from(list_items)));
    ui.set_grid_rows(build_grid_rows(&state.entries));
}

fn populate_selected_metadata(ui: &Main, entry: &FileEntry, idx: usize) {
    ui.set_selected_index(idx as i32);
    ui.set_selected_name(SharedString::from(&entry.name));
    ui.set_selected_path(SharedString::from(entry.path.to_string_lossy().as_ref()));
    ui.set_selected_mime(SharedString::from(entry.mime_label));
    ui.set_selected_size(SharedString::from(&entry.size_text));
    ui.set_selected_modified(SharedString::from(&entry.modified_text));
    ui.set_selected_permissions(SharedString::from(&entry.permissions_text));
    ui.set_selected_is_dir(entry.is_dir);
    ui.set_selected_icon(icon_for_entry(entry, 32));
}

pub fn run_with_args(args: &[String]) -> i32 {
    snapshot::install_headless_if_requested();

    let ui = Main::new().expect("failed to initialize Files UI");

    ui.set_icon_menu(load_icon("application-menu", 22));
    ui.set_icon_search(load_icon("edit-find", 20));
    ui.set_icon_list(load_icon("view-list-details", 20));
    ui.set_icon_grid(load_icon("view-list-icons", 20));
    ui.set_icon_folder_new(load_icon("folder-new", 20));
    ui.set_icon_sort(load_icon("view-sort-ascending", 20));
    ui.set_icon_up(load_icon("go-up", 18));
    ui.set_icon_overflow(load_icon("overflow-menu", 20));
    ui.set_icon_open(load_icon("document-open", 18));
    ui.set_icon_properties(load_icon("document-properties", 18));
    ui.set_icon_rename(load_icon("edit-rename", 18));
    ui.set_icon_delete(load_icon("edit-delete", 18));
    ui.set_icon_close(load_icon("window-close", 18));
    ui.set_icon_folder_empty(load_icon("folder", 48));
    ui.set_icon_warning(load_icon("dialog-warning", 18));

    let state = Rc::new(RefCell::new(AppState {
        current_dir: parse_start_dir(args),
        places: default_places(),
        entries: Vec::new(),
        show_hidden: false,
        sort_by: SortBy::Name,
        search_query: String::new(),
        selected_idx: None,
    }));

    refresh_directory(&ui, &mut state.borrow_mut());

    // Navigate to specific path (Places or Breadcrumb)
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_navigate_to(move |path_str| {
            let Some(u) = weak.upgrade() else { return };
            let target = PathBuf::from(path_str.as_str());
            let mut s = st.borrow_mut();
            if target.is_dir() {
                s.current_dir = target;
                s.search_query.clear();
                u.set_search_query(SharedString::default());
                refresh_directory(&u, &mut s);
            } else {
                u.set_status_error(SharedString::from(format!(
                    "Folder does not exist: {}",
                    target.display()
                )));
            }
        });
    }

    // Navigate up one level
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_go_up(move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            if let Some(parent) = s.current_dir.parent().map(PathBuf::from) {
                s.current_dir = parent;
                s.search_query.clear();
                u.set_search_query(SharedString::default());
                refresh_directory(&u, &mut s);
            }
        });
    }

    // Tap file/folder row or tile
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_open_entry(move |idx| {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            let Some(entry) = s.entries.get(idx as usize).cloned() else {
                return;
            };
            if entry.is_dir {
                s.current_dir = entry.path;
                s.search_query.clear();
                u.set_search_query(SharedString::default());
                refresh_directory(&u, &mut s);
            } else if let Err(err) = open_with_xdg(&entry.path) {
                u.set_status_error(SharedString::from(err));
            }
        });
    }

    // Open action sheet for item
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_select_entry_actions(move |idx| {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            let idx_usize = idx.max(0) as usize;
            if let Some(entry) = s.entries.get(idx_usize).cloned() {
                s.selected_idx = Some(idx_usize);
                populate_selected_metadata(&u, &entry, idx_usize);
                u.set_action_sheet_open(true);
            }
        });
    }

    // Open currently selected entry from action sheet
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_open_selected_entry(move || {
            let Some(u) = weak.upgrade() else { return };
            let idx = {
                let s = st.borrow();
                s.selected_idx
            };
            if let Some(i) = idx {
                u.invoke_open_entry(i as i32);
            }
        });
    }

    // Show Hidden Files toggle
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_toggle_show_hidden(move |val| {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            s.show_hidden = val;
            refresh_directory(&u, &mut s);
        });
    }

    // Sort change
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_sort_changed(move |mode| {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            s.sort_by = SortBy::from_index(mode);
            refresh_directory(&u, &mut s);
        });
    }

    // Search filter
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_search_changed(move |q| {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            s.search_query = q.to_string();
            refresh_directory(&u, &mut s);
        });
    }

    // Create Folder
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_create_folder(move |name| {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            match create_folder(&s.current_dir, name.as_str()) {
                Ok(_) => refresh_directory(&u, &mut s),
                Err(err) => u.set_status_error(SharedString::from(err)),
            }
        });
    }

    // Rename selected
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_rename_selected(move |new_name| {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            let Some(path) = s
                .selected_idx
                .and_then(|i| s.entries.get(i))
                .map(|e| e.path.clone())
            else {
                return;
            };
            match rename_entry(&path, new_name.as_str()) {
                Ok(_) => refresh_directory(&u, &mut s),
                Err(err) => u.set_status_error(SharedString::from(err)),
            }
        });
    }

    // Delete selected
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_delete_selected(move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            let Some(path) = s
                .selected_idx
                .and_then(|i| s.entries.get(i))
                .map(|e| e.path.clone())
            else {
                return;
            };
            match delete_entry(&path) {
                Ok(()) => {
                    s.selected_idx = None;
                    refresh_directory(&u, &mut s);
                }
                Err(err) => u.set_status_error(SharedString::from(err)),
            }
        });
    }

    {
        let weak = ui.as_weak();
        ui.on_dismiss_error(move || {
            if let Some(u) = weak.upgrade() {
                u.set_status_error(SharedString::default());
            }
        });
    }

    // VirtualKeyboard handler
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_kb_key_pressed(move |key| {
            let Some(u) = weak.upgrade() else { return };
            match u.get_kb_target() {
                1 => {
                    let mut q = u.get_search_query().to_string();
                    let enter = apply_virtual_key(&mut q, key.as_str(), false);
                    u.set_search_query(SharedString::from(&q));
                    let mut s = st.borrow_mut();
                    s.search_query = q;
                    refresh_directory(&u, &mut s);
                    if enter {
                        u.set_keyboard_open(false);
                    }
                }
                2 => {
                    let mut name = u.get_new_folder_name().to_string();
                    let enter = apply_virtual_key(&mut name, key.as_str(), false);
                    u.set_new_folder_name(SharedString::from(&name));
                    if enter {
                        u.set_new_folder_open(false);
                        u.set_keyboard_open(false);
                        u.invoke_create_folder(SharedString::from(name));
                    }
                }
                3 => {
                    let mut name = u.get_rename_text().to_string();
                    let enter = apply_virtual_key(&mut name, key.as_str(), false);
                    u.set_rename_text(SharedString::from(&name));
                    if enter {
                        u.set_rename_open(false);
                        u.set_keyboard_open(false);
                        u.invoke_rename_selected(SharedString::from(name));
                    }
                }
                _ => {}
            }
        });
    }

    // Optional debug view for headless screenshot verification
    if let Ok(view) = std::env::var("RUSTMA_FILES_DEBUG_VIEW") {
        let mut s = state.borrow_mut();
        match view.as_str() {
            "grid" => ui.set_grid_mode(true),
            "drawer" => ui.set_drawer_open(true),
            "options" => ui.set_view_options_open(true),
            "properties" => {
                if let Some(first) = s.entries.first().cloned() {
                    s.selected_idx = Some(0);
                    populate_selected_metadata(&ui, &first, 0);
                    ui.set_properties_open(true);
                }
            }
            _ => {}
        }
    }

    snapshot::arm(&ui, "files");
    ui.run().expect("Files event loop failed");
    0
}
