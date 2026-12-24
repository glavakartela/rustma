// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

mod fs_ops;
mod thumbs;

use fs_ops::{
    build_breadcrumbs, compress_selection, compute_file_checksums, copy_path_into, create_folder,
    create_text_file, default_places, launch_in_ark, list_directory, list_storage_devices,
    move_path_into, move_to_trash, open_terminal_here, open_with_xdg, permanent_delete,
    rename_entry, FileEntry, PlaceEntry, SortBy, StorageDevice,
};
use rustma_extra_common::icons::{load_color_icon, load_icon};
use rustma_extra_common::snapshot;
use rustma_extra_common::theme;
use rustma_extra_common::util::{apply_virtual_key, home_dir};
use slint::{ComponentHandle, Image, ModelRc, SharedString, VecModel};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

slint::include_modules!();

#[derive(Clone)]
struct PaneState {
    current_dir: PathBuf,
    back_stack: Vec<PathBuf>,
    forward_stack: Vec<PathBuf>,
    entries: Vec<FileEntry>,
    selected: HashSet<PathBuf>,
}

impl PaneState {
    fn new(dir: PathBuf) -> Self {
        Self {
            current_dir: dir,
            back_stack: Vec::new(),
            forward_stack: Vec::new(),
            entries: Vec::new(),
            selected: HashSet::new(),
        }
    }

    fn navigate_to(&mut self, dest: PathBuf) {
        if dest == self.current_dir || !dest.is_dir() {
            return;
        }
        self.back_stack.push(self.current_dir.clone());
        self.forward_stack.clear();
        self.current_dir = dest;
        self.selected.clear();
    }

    fn go_back(&mut self) -> bool {
        if let Some(prev) = self.back_stack.pop() {
            self.forward_stack.push(self.current_dir.clone());
            self.current_dir = prev;
            self.selected.clear();
            true
        } else {
            false
        }
    }

    fn go_forward(&mut self) -> bool {
        if let Some(next) = self.forward_stack.pop() {
            self.back_stack.push(self.current_dir.clone());
            self.current_dir = next;
            self.selected.clear();
            true
        } else {
            false
        }
    }

    fn go_up(&mut self) -> bool {
        if let Some(parent) = self.current_dir.parent().map(PathBuf::from) {
            if parent != self.current_dir {
                self.navigate_to(parent);
                return true;
            }
        }
        false
    }

    fn dir_short_label(&self) -> String {
        if self.current_dir == Path::new("/") {
            "/".into()
        } else if self.current_dir == home_dir() {
            "Home".into()
        } else {
            self.current_dir
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| self.current_dir.display().to_string())
        }
    }
}

struct TabState {
    panes: [PaneState; 2],
    split_active: bool,
    active_pane: usize,
}

impl TabState {
    fn new(dir: PathBuf) -> Self {
        let second = if dir.join("Documents").is_dir() {
            dir.join("Documents")
        } else if dir.join("Downloads").is_dir() {
            dir.join("Downloads")
        } else {
            dir.clone()
        };
        Self {
            panes: [PaneState::new(dir), PaneState::new(second)],
            split_active: false,
            active_pane: 0,
        }
    }

    fn active(&self) -> &PaneState {
        let idx = if self.split_active {
            self.active_pane.min(1)
        } else {
            0
        };
        &self.panes[idx]
    }

    fn active_mut(&mut self) -> &mut PaneState {
        let idx = if self.split_active {
            self.active_pane.min(1)
        } else {
            0
        };
        &mut self.panes[idx]
    }
}

type ThumbItem = (u64, PathBuf, u32, u32, Vec<u8>);

struct AppState {
    tabs: Vec<TabState>,
    active_tab: usize,
    places: Vec<PlaceEntry>,
    devices: Vec<StorageDevice>,
    thumbs_cache: HashMap<PathBuf, Image>,
    thumb_gen: Arc<AtomicU64>,
    pending_thumbs: Arc<Mutex<Vec<ThumbItem>>>,
    sort_by: SortBy,
    sort_asc: bool,
    folders_first: bool,
    show_hidden: bool,
    filter: String,
    view_mode: i32,
    select_mode: bool,
    clipboard: Vec<PathBuf>,
    clipboard_is_cut: bool,
    action_target: Option<FileEntry>,
}

impl AppState {
    fn tab(&self) -> &TabState {
        let idx = self.active_tab.min(self.tabs.len().saturating_sub(1));
        &self.tabs[idx]
    }

    fn tab_mut(&mut self) -> &mut TabState {
        let idx = self.active_tab.min(self.tabs.len().saturating_sub(1));
        &mut self.tabs[idx]
    }

    fn active_selected_paths(&self) -> Vec<PathBuf> {
        let pane = self.tab().active();
        if !pane.selected.is_empty() {
            pane.entries
                .iter()
                .filter(|e| pane.selected.contains(&e.path))
                .map(|e| e.path.clone())
                .collect()
        } else if let Some(target) = &self.action_target {
            vec![target.path.clone()]
        } else {
            Vec::new()
        }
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

fn show_banner(ui: &Main, kind: i32, msg: impl Into<String>) {
    ui.set_banner_type(kind);
    ui.set_banner_text(SharedString::from(msg.into()));
    ui.set_banner_shown(true);
}

fn build_pane_models(
    pane: &PaneState,
    thumbs_cache: &HashMap<PathBuf, Image>,
    view_mode: i32,
) -> (ModelRc<DolphinEntry>, ModelRc<DolphinGridRow>) {
    let icon_px = if view_mode == 1 { 48 } else { 32 };
    let list_rows: Vec<DolphinEntry> = pane
        .entries
        .iter()
        .map(|e| {
            let (img, has_thumb) = if e.is_image {
                if let Some(t) = thumbs_cache.get(&e.path) {
                    (t.clone(), true)
                } else {
                    (color_or_sym(e.icon_name, icon_px), false)
                }
            } else {
                (color_or_sym(e.icon_name, icon_px), false)
            };
            DolphinEntry {
                name: SharedString::from(&e.name),
                path: SharedString::from(e.path.to_string_lossy().as_ref()),
                is_dir: e.is_dir,
                is_hidden: e.is_hidden,
                is_archive: e.is_archive,
                has_thumb,
                size_text: SharedString::from(&e.size_text),
                modified_text: SharedString::from(&e.modified_text),
                mime_label: SharedString::from(e.mime_label),
                selected: pane.selected.contains(&e.path),
                icon: img,
            }
        })
        .collect();

    let mut grid_rows = Vec::new();
    for chunk_start in (0..list_rows.len()).step_by(3) {
        let cell = |off: usize| -> (bool, i32, SharedString, Image, bool, bool, bool) {
            let idx = chunk_start + off;
            if let Some(item) = list_rows.get(idx) {
                (
                    true,
                    idx as i32,
                    item.name.clone(),
                    item.icon.clone(),
                    item.has_thumb,
                    item.is_hidden,
                    item.selected,
                )
            } else {
                (
                    false,
                    -1,
                    SharedString::default(),
                    Image::default(),
                    false,
                    false,
                    false,
                )
            }
        };
        let (v0, i0, n0, ic0, t0, h0, s0) = cell(0);
        let (v1, i1, n1, ic1, t1, h1, s1) = cell(1);
        let (v2, i2, n2, ic2, t2, h2, s2) = cell(2);
        grid_rows.push(DolphinGridRow {
            c0_valid: v0,
            c0_idx: i0,
            c0_name: n0,
            c0_icon: ic0,
            c0_has_thumb: t0,
            c0_hidden: h0,
            c0_selected: s0,
            c1_valid: v1,
            c1_idx: i1,
            c1_name: n1,
            c1_icon: ic1,
            c1_has_thumb: t1,
            c1_hidden: h1,
            c1_selected: s1,
            c2_valid: v2,
            c2_idx: i2,
            c2_name: n2,
            c2_icon: ic2,
            c2_has_thumb: t2,
            c2_hidden: h2,
            c2_selected: s2,
        });
    }

    (
        ModelRc::new(VecModel::from(list_rows)),
        ModelRc::new(VecModel::from(grid_rows)),
    )
}

fn push_ui_models(ui: &Main, state: &AppState) {
    let tab = state.tab();
    let active = tab.active();

    // Header & navigation state
    ui.set_header_title(SharedString::from(active.dir_short_label()));
    ui.set_header_subtitle(SharedString::from(format!(
        "{} items{}",
        active.entries.len(),
        if tab.split_active { " · Split View" } else { "" }
    )));
    ui.set_can_go_back(!active.back_stack.is_empty());
    ui.set_can_go_forward(!active.forward_stack.is_empty());
    ui.set_can_go_up(active.current_dir.parent().is_some());
    ui.set_path_input(SharedString::from(
        active.current_dir.to_string_lossy().as_ref(),
    ));

    // Tabs
    let tabs_ui: Vec<DolphinTab> = state
        .tabs
        .iter()
        .enumerate()
        .map(|(i, t)| DolphinTab {
            title: SharedString::from(t.active().dir_short_label()),
            active: i == state.active_tab,
        })
        .collect();
    ui.set_tabs(ModelRc::new(VecModel::from(tabs_ui)));

    // Breadcrumbs
    let raw_bc = build_breadcrumbs(&active.current_dir);
    let last_bc = raw_bc.len().saturating_sub(1);
    let bc_ui: Vec<BreadcrumbSeg> = raw_bc
        .into_iter()
        .enumerate()
        .map(|(i, (label, path))| BreadcrumbSeg {
            label: SharedString::from(label),
            path: SharedString::from(path.to_string_lossy().as_ref()),
            is_last: i == last_bc,
        })
        .collect();
    ui.set_breadcrumbs(ModelRc::new(VecModel::from(bc_ui)));

    // Split & view options
    ui.set_split_active(tab.split_active);
    ui.set_active_pane(tab.active_pane as i32);
    ui.set_view_mode(state.view_mode);
    ui.set_select_mode(state.select_mode);
    ui.set_selected_count(active.selected.len() as i32);
    ui.set_sort_by(match state.sort_by {
        SortBy::Name => 0,
        SortBy::Size => 1,
        SortBy::Modified => 2,
        SortBy::Type => 3,
    });
    ui.set_sort_asc(state.sort_asc);
    ui.set_folders_first(state.folders_first);
    ui.set_show_hidden(state.show_hidden);
    ui.set_clipboard_count(state.clipboard.len() as i32);
    ui.set_clipboard_is_cut(state.clipboard_is_cut);

    // Pane 0
    let (p0_list, p0_grid) = build_pane_models(&tab.panes[0], &state.thumbs_cache, state.view_mode);
    ui.set_pane0_label(SharedString::from(tab.panes[0].dir_short_label()));
    ui.set_pane0_summary(SharedString::from(format!("{} items", tab.panes[0].entries.len())));
    ui.set_pane0_entries(p0_list);
    ui.set_pane0_grid(p0_grid);

    // Pane 1
    let (p1_list, p1_grid) = build_pane_models(&tab.panes[1], &state.thumbs_cache, state.view_mode);
    ui.set_pane1_label(SharedString::from(tab.panes[1].dir_short_label()));
    ui.set_pane1_summary(SharedString::from(format!("{} items", tab.panes[1].entries.len())));
    ui.set_pane1_entries(p1_list);
    ui.set_pane1_grid(p1_grid);

    // Places & Devices drawer (monochrome icons tinted by Theme.text / Theme.highlight for dark & light!)
    let cur = &active.current_dir;
    let places_ui: Vec<PlaceItem> = state
        .places
        .iter()
        .map(|p| PlaceItem {
            label: SharedString::from(&p.label),
            path: SharedString::from(p.path.to_string_lossy().as_ref()),
            icon: load_icon(p.icon_name, 16),
            selected: &p.path == cur,
        })
        .collect();
    ui.set_places(ModelRc::new(VecModel::from(places_ui)));

    let devices_ui: Vec<DeviceItem> = state
        .devices
        .iter()
        .map(|d| DeviceItem {
            label: SharedString::from(&d.label),
            mount_point: SharedString::from(d.mount_point.to_string_lossy().as_ref()),
            fs_type: SharedString::from(&d.fs_type),
            usage_text: SharedString::from(d.usage_text()),
            ratio: d.ratio(),
            icon: load_icon(d.icon_name, 16),
            selected: &d.mount_point == cur,
        })
        .collect();
    ui.set_devices(ModelRc::new(VecModel::from(devices_ui)));
}

fn reload_and_sync(ui: &Main, state_rc: &Rc<RefCell<AppState>>) {
    let mut missing_thumbs: Vec<(usize, PathBuf)> = Vec::new();
    let gen_id: u64;
    let mut err_msg: Option<String> = None;

    {
        let mut st = state_rc.borrow_mut();
        st.places = default_places();
        st.devices = list_storage_devices();
        let show_hidden = st.show_hidden;
        let folders_first = st.folders_first;
        let sort_by = st.sort_by;
        let sort_asc = st.sort_asc;
        let filter = st.filter.clone();
        let split = st.tab().split_active;

        let pane_indices: &[usize] = if split { &[0, 1] } else { &[0] };
        for &pi in pane_indices {
            let dir = st.tab().panes[pi].current_dir.clone();
            match list_directory(&dir, show_hidden, folders_first, sort_by, sort_asc, &filter) {
                Ok(entries) => {
                    let valid: HashSet<PathBuf> = entries.iter().map(|e| e.path.clone()).collect();
                    st.tab_mut().panes[pi].selected.retain(|p| valid.contains(p));
                    for e in &entries {
                        if e.is_image && !st.thumbs_cache.contains_key(&e.path) {
                            missing_thumbs.push((pi, e.path.clone()));
                        }
                    }
                    st.tab_mut().panes[pi].entries = entries;
                }
                Err(e) => {
                    st.tab_mut().panes[pi].entries.clear();
                    err_msg = Some(e);
                }
            }
        }

        gen_id = st.thumb_gen.fetch_add(1, Ordering::SeqCst) + 1;
        push_ui_models(ui, &st);
    }

    if let Some(e) = err_msg {
        show_banner(ui, 2, e);
    }

    if !missing_thumbs.is_empty() {
        let weak = ui.as_weak();
        let gen_arc = state_rc.borrow().thumb_gen.clone();
        let queue = state_rc.borrow().pending_thumbs.clone();
        thumbs::spawn_thumb_batch(missing_thumbs, 96, move |_pane, path, w, h, rgba| {
            if gen_arc.load(Ordering::SeqCst) != gen_id {
                return;
            }
            if let Ok(mut q) = queue.lock() {
                q.push((gen_id, path, w, h, rgba));
            }
            let weak_inner = weak.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak_inner.upgrade() {
                    ui.invoke_drain_thumbs();
                }
            });
        });
    }
}

fn populate_properties_sheet(ui: &Main, state: &AppState, entry: &FileEntry) {
    ui.set_action_target_name(SharedString::from(&entry.name));
    ui.set_action_target_path(SharedString::from(entry.path.to_string_lossy().as_ref()));
    ui.set_action_target_is_dir(entry.is_dir);
    ui.set_action_target_is_archive(entry.is_archive);
    ui.set_prop_mime(SharedString::from(entry.mime_label));
    ui.set_prop_size(SharedString::from(&entry.size_text));
    ui.set_prop_perms(SharedString::from(&entry.permissions_text));
    ui.set_prop_owner(SharedString::from(&entry.owner_group));
    ui.set_prop_modified(SharedString::from(&entry.modified_text));
    let icon = if entry.is_image {
        state
            .thumbs_cache
            .get(&entry.path)
            .cloned()
            .unwrap_or_else(|| color_or_sym(entry.icon_name, 36))
    } else {
        color_or_sym(entry.icon_name, 36)
    };
    ui.set_prop_icon(icon);
    ui.set_prop_hash_busy(false);
    ui.set_prop_sha256(SharedString::default());
    ui.set_prop_crc32(SharedString::default());
    ui.set_prop_bytes(SharedString::default());
}

fn parse_start_dir(args: &[String]) -> PathBuf {
    for arg in args.iter().skip(1) {
        if !arg.starts_with('-') {
            let p = expand_tilde(arg);
            if p.is_dir() {
                return p;
            }
        }
    }
    let h = home_dir();
    if h.is_dir() {
        h
    } else {
        PathBuf::from("/")
    }
}

pub fn run_with_args(args: &[String]) -> i32 {
    match run_inner(args) {
        Ok(()) => 0,
        Err(err) => {
            eprintln!("dolphin-rs: {err}");
            1
        }
    }
}

fn run_inner(args: &[String]) -> Result<(), slint::PlatformError> {
    snapshot::install_headless_if_requested();

    let ui = Main::new()?;
    let _pal = rustma_extra_common::apply_theme_to_slint!(&ui, Theme);

    // Live theme reload timer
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
    ui.set_ic_dolphin(color_or_sym("system-file-manager", 32));
    ui.set_ic_menu(load_icon("application-menu", 22));
    ui.set_ic_back(load_icon("go-previous", 16));
    ui.set_ic_forward(load_icon("go-next", 16));
    ui.set_ic_up(load_icon("go-up", 16));
    ui.set_ic_split(load_icon("view-split-left-right", 22));
    ui.set_ic_view_details(load_icon("view-list-details", 22));
    ui.set_ic_view_icons(load_icon("view-list-icons", 22));
    ui.set_ic_view_compact(load_icon("view-list-text", 22));
    ui.set_ic_tab_new(load_icon("tab-new", 22));
    ui.set_ic_terminal(load_icon("utilities-terminal-symbolic", 22));
    ui.set_ic_more(load_icon("overflow-menu", 22));
    ui.set_ic_search(load_icon("edit-find", 16));
    ui.set_ic_edit(load_icon("document-edit", 16));
    ui.set_ic_folder(load_icon("folder", 22));
    ui.set_ic_folder_new(load_icon("folder-new", 16));
    ui.set_ic_file_new(load_icon("document-new", 16));
    ui.set_ic_copy(load_icon("edit-copy", 22));
    ui.set_ic_cut(load_icon("edit-cut", 22));
    ui.set_ic_paste(load_icon("edit-paste", 16));
    ui.set_ic_trash(load_icon("user-trash", 22));
    ui.set_ic_delete(load_icon("edit-delete", 22));
    ui.set_ic_compress(load_icon("archive-insert", 22));
    ui.set_ic_rename(load_icon("edit-rename", 22));
    ui.set_ic_select(load_icon("edit-select-all", 16));
    ui.set_ic_properties(load_icon("document-properties", 16));
    ui.set_ic_ark(load_icon("ark", 16));
    ui.set_ic_close(load_icon("window-close", 16));
    ui.set_ic_ok(load_icon("dialog-ok", 16));
    ui.set_ic_error(load_icon("dialog-error", 18));
    ui.set_ic_warn(load_icon("dialog-warning", 18));

    let start_dir = parse_start_dir(args);
    let state = Rc::new(RefCell::new(AppState {
        tabs: vec![TabState::new(start_dir)],
        active_tab: 0,
        places: default_places(),
        devices: list_storage_devices(),
        thumbs_cache: HashMap::new(),
        thumb_gen: Arc::new(AtomicU64::new(0)),
        pending_thumbs: Arc::new(Mutex::new(Vec::new())),
        sort_by: SortBy::Name,
        sort_asc: true,
        folders_first: true,
        show_hidden: false,
        filter: String::new(),
        view_mode: 0,
        select_mode: false,
        clipboard: Vec::new(),
        clipboard_is_cut: false,
        action_target: None,
    }));

    // Drain async thumbnail batch on UI thread
    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_drain_thumbs(move || {
            let Some(ui) = weak.upgrade() else { return };
            let batch: Vec<ThumbItem> = {
                let s = st.borrow();
                let mut q = s.pending_thumbs.lock().unwrap_or_else(|e| e.into_inner());
                std::mem::take(&mut *q)
            };
            if batch.is_empty() {
                return;
            }
            let mut s = st.borrow_mut();
            let cur_gen = s.thumb_gen.load(Ordering::SeqCst);
            let mut changed = false;
            for (g, path, w, h, rgba) in batch {
                if g == cur_gen {
                    s.thumbs_cache
                        .insert(path, thumbs::rgba_to_slint_image(w, h, rgba));
                    changed = true;
                }
            }
            if changed {
                push_ui_models(&ui, &s);
            }
        });
    }

    // Handle debug views for headless verification BEFORE initial reload
    let debug_view = std::env::var("RUSTMA_DOLPHIN_DEBUG_VIEW")
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    match debug_view.as_str() {
        "split" => {
            let mut st = state.borrow_mut();
            st.tab_mut().split_active = true;
            st.tab_mut().active_pane = 0;
            // Also show multi-tab strip if Downloads exists
            let dl = home_dir().join("Downloads");
            if dl.is_dir() {
                st.tab_mut().panes[1].current_dir = dl;
            }
        }
        "drawer" => {
            ui.set_drawer_open(true);
        }
        _ => {}
    }

    reload_and_sync(&ui, &state);

    // If properties debug view, select first non-dir entry and precompute checksum
    if debug_view == "properties" {
        let target = {
            let st = state.borrow();
            st.tab()
                .active()
                .entries
                .iter()
                .find(|e| !e.is_dir)
                .or_else(|| st.tab().active().entries.first())
                .cloned()
        };
        if let Some(entry) = target {
            state.borrow_mut().action_target = Some(entry.clone());
            populate_properties_sheet(&ui, &state.borrow(), &entry);
            if !entry.is_dir {
                if let Ok(hash) = compute_file_checksums(&entry.path) {
                    ui.set_prop_sha256(SharedString::from(hash.sha256_hex));
                    ui.set_prop_crc32(SharedString::from(hash.crc32_hex));
                    ui.set_prop_bytes(SharedString::from(hash.bytes.to_string()));
                }
            }
            ui.set_active_sheet(4);
        }
    }

    // Tabs
    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_select_tab(move |idx| {
            let Some(ui) = weak.upgrade() else { return };
            {
                let mut s = st.borrow_mut();
                if idx >= 0 && (idx as usize) < s.tabs.len() {
                    s.active_tab = idx as usize;
                }
            }
            reload_and_sync(&ui, &st);
        });
    }

    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_new_tab(move || {
            let Some(ui) = weak.upgrade() else { return };
            {
                let mut s = st.borrow_mut();
                let dir = s.tab().active().current_dir.clone();
                s.tabs.push(TabState::new(dir));
                s.active_tab = s.tabs.len() - 1;
            }
            reload_and_sync(&ui, &st);
        });
    }

    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_close_tab(move |idx| {
            let Some(ui) = weak.upgrade() else { return };
            {
                let mut s = st.borrow_mut();
                if idx >= 0 && s.tabs.len() > 1 && (idx as usize) < s.tabs.len() {
                    s.tabs.remove(idx as usize);
                    if s.active_tab >= s.tabs.len() {
                        s.active_tab = s.tabs.len() - 1;
                    }
                }
            }
            reload_and_sync(&ui, &st);
        });
    }

    // Navigation
    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_go_back(move || {
            let Some(ui) = weak.upgrade() else { return };
            if st.borrow_mut().tab_mut().active_mut().go_back() {
                reload_and_sync(&ui, &st);
            }
        });
    }

    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_go_forward(move || {
            let Some(ui) = weak.upgrade() else { return };
            if st.borrow_mut().tab_mut().active_mut().go_forward() {
                reload_and_sync(&ui, &st);
            }
        });
    }

    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_go_up(move || {
            let Some(ui) = weak.upgrade() else { return };
            if st.borrow_mut().tab_mut().active_mut().go_up() {
                reload_and_sync(&ui, &st);
            }
        });
    }

    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_pane_up(move |pane_id| {
            let Some(ui) = weak.upgrade() else { return };
            let moved = {
                let mut s = st.borrow_mut();
                let pi = (pane_id.max(0) as usize).min(1);
                s.tab_mut().active_pane = pi;
                s.tab_mut().panes[pi].go_up()
            };
            if moved {
                reload_and_sync(&ui, &st);
            }
        });
    }

    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_navigate_path(move |raw| {
            let Some(ui) = weak.upgrade() else { return };
            let target = expand_tilde(raw.as_str());
            if target.is_dir() {
                st.borrow_mut().tab_mut().active_mut().navigate_to(target);
                reload_and_sync(&ui, &st);
            } else {
                show_banner(&ui, 2, format!("Folder not found: {}", target.display()));
            }
        });
    }

    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_place_clicked(move |raw| {
            let Some(ui) = weak.upgrade() else { return };
            let target = PathBuf::from(raw.as_str());
            if target.is_dir() {
                st.borrow_mut().tab_mut().active_mut().navigate_to(target);
                reload_and_sync(&ui, &st);
            }
        });
    }

    // Split View & View Modes
    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_toggle_split(move || {
            let Some(ui) = weak.upgrade() else { return };
            {
                let mut s = st.borrow_mut();
                let tab = s.tab_mut();
                tab.split_active = !tab.split_active;
                if !tab.split_active {
                    tab.active_pane = 0;
                }
            }
            reload_and_sync(&ui, &st);
        });
    }

    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_set_active_pane(move |pane_id| {
            let Some(ui) = weak.upgrade() else { return };
            {
                let mut s = st.borrow_mut();
                let pi = (pane_id.max(0) as usize).min(1);
                if s.tab().active_pane != pi {
                    s.tab_mut().active_pane = pi;
                    push_ui_models(&ui, &s);
                }
            }
        });
    }

    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_cycle_view_mode(move || {
            let Some(ui) = weak.upgrade() else { return };
            {
                let mut s = st.borrow_mut();
                s.view_mode = (s.view_mode + 1) % 3;
                push_ui_models(&ui, &s);
            }
        });
    }

    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_toggle_select_mode(move || {
            let Some(ui) = weak.upgrade() else { return };
            {
                let mut s = st.borrow_mut();
                s.select_mode = !s.select_mode;
                if !s.select_mode {
                    s.tab_mut().panes[0].selected.clear();
                    s.tab_mut().panes[1].selected.clear();
                }
                push_ui_models(&ui, &s);
            }
        });
    }

    // Sort / Hidden / Folders First / Filter
    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_set_sort(move |idx| {
            let Some(ui) = weak.upgrade() else { return };
            st.borrow_mut().sort_by = match idx {
                1 => SortBy::Size,
                2 => SortBy::Modified,
                3 => SortBy::Type,
                _ => SortBy::Name,
            };
            reload_and_sync(&ui, &st);
        });
    }

    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_toggle_sort_dir(move || {
            let Some(ui) = weak.upgrade() else { return };
            {
                let mut s = st.borrow_mut();
                s.sort_asc = !s.sort_asc;
            }
            reload_and_sync(&ui, &st);
        });
    }

    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_set_folders_first(move |v| {
            let Some(ui) = weak.upgrade() else { return };
            st.borrow_mut().folders_first = v;
            reload_and_sync(&ui, &st);
        });
    }

    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_set_show_hidden(move |v| {
            let Some(ui) = weak.upgrade() else { return };
            st.borrow_mut().show_hidden = v;
            reload_and_sync(&ui, &st);
        });
    }

    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_filter_changed(move |q| {
            let Some(ui) = weak.upgrade() else { return };
            st.borrow_mut().filter = q.to_string();
            reload_and_sync(&ui, &st);
        });
    }

    // Pane item interaction
    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_pane_item_clicked(move |pane_id, idx| {
            let Some(ui) = weak.upgrade() else { return };
            let pi = (pane_id.max(0) as usize).min(1);
            let (select_mode, entry) = {
                let mut s = st.borrow_mut();
                s.tab_mut().active_pane = pi;
                let e = s.tab().panes[pi].entries.get(idx as usize).cloned();
                (s.select_mode, e)
            };
            let Some(entry) = entry else { return };
            if select_mode {
                let mut s = st.borrow_mut();
                let set = &mut s.tab_mut().panes[pi].selected;
                if !set.remove(&entry.path) {
                    set.insert(entry.path.clone());
                }
                push_ui_models(&ui, &s);
            } else if entry.is_dir {
                st.borrow_mut().tab_mut().panes[pi].navigate_to(entry.path);
                reload_and_sync(&ui, &st);
            } else if entry.is_archive {
                // Offer "Open in Ark" via item action sheet
                let mut s = st.borrow_mut();
                s.action_target = Some(entry.clone());
                populate_properties_sheet(&ui, &s, &entry);
                ui.set_active_sheet(2);
            } else if let Err(err) = open_with_xdg(&entry.path) {
                show_banner(&ui, 2, err);
            }
        });
    }

    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_pane_item_toggled(move |pane_id, idx| {
            let Some(ui) = weak.upgrade() else { return };
            let pi = (pane_id.max(0) as usize).min(1);
            let mut s = st.borrow_mut();
            s.tab_mut().active_pane = pi;
            if let Some(p) = s.tab().panes[pi].entries.get(idx as usize).map(|e| e.path.clone()) {
                let set = &mut s.tab_mut().panes[pi].selected;
                if !set.remove(&p) {
                    set.insert(p);
                }
            }
            push_ui_models(&ui, &s);
        });
    }

    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_pane_item_options(move |pane_id, idx| {
            let Some(ui) = weak.upgrade() else { return };
            let pi = (pane_id.max(0) as usize).min(1);
            let mut s = st.borrow_mut();
            s.tab_mut().active_pane = pi;
            if let Some(entry) = s.tab().panes[pi].entries.get(idx as usize).cloned() {
                s.action_target = Some(entry.clone());
                populate_properties_sheet(&ui, &s, &entry);
                ui.set_active_sheet(2);
            }
        });
    }

    // Open target default / Open in Ark / Properties / Checksums / Terminal
    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_open_target_default(move || {
            let Some(ui) = weak.upgrade() else { return };
            let target = st.borrow().action_target.clone();
            let Some(entry) = target else { return };
            if entry.is_dir {
                st.borrow_mut().tab_mut().active_mut().navigate_to(entry.path);
                reload_and_sync(&ui, &st);
            } else if let Err(err) = open_with_xdg(&entry.path) {
                show_banner(&ui, 2, err);
            }
        });
    }

    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_open_target_in_ark(move || {
            let Some(ui) = weak.upgrade() else { return };
            let target = st.borrow().action_target.clone();
            let Some(entry) = target else { return };
            match launch_in_ark(&entry.path) {
                Ok(()) => show_banner(&ui, 0, format!("Opened {} in Ark", entry.name)),
                Err(err) => show_banner(&ui, 2, err),
            }
        });
    }

    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_open_target_properties(move || {
            let Some(ui) = weak.upgrade() else { return };
            let s = st.borrow();
            if let Some(entry) = &s.action_target {
                populate_properties_sheet(&ui, &s, entry);
                ui.set_active_sheet(4);
            }
        });
    }

    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_compute_checksums(move || {
            let Some(ui) = weak.upgrade() else { return };
            let Some(path) = st.borrow().action_target.as_ref().map(|e| e.path.clone()) else {
                return;
            };
            ui.set_prop_hash_busy(true);
            let weak2 = ui.as_weak();
            std::thread::spawn(move || {
                let res = compute_file_checksums(&path);
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = weak2.upgrade() else { return };
                    ui.set_prop_hash_busy(false);
                    match res {
                        Ok(h) => {
                            ui.set_prop_sha256(SharedString::from(h.sha256_hex));
                            ui.set_prop_crc32(SharedString::from(h.crc32_hex));
                            ui.set_prop_bytes(SharedString::from(h.bytes.to_string()));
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
        ui.on_open_terminal(move || {
            let Some(ui) = weak.upgrade() else { return };
            let dir = st.borrow().tab().active().current_dir.clone();
            match open_terminal_here(&dir) {
                Ok(msg) => show_banner(&ui, 0, msg),
                Err(err) => show_banner(&ui, 2, err),
            }
        });
    }

    // Clipboard & Split Pane Copy/Move
    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_copy_selected(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            let paths = s.active_selected_paths();
            if !paths.is_empty() {
                let n = paths.len();
                s.clipboard = paths;
                s.clipboard_is_cut = false;
                push_ui_models(&ui, &s);
                show_banner(&ui, 0, format!("Copied {n} item(s) to clipboard"));
            }
        });
    }

    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_cut_selected(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            let paths = s.active_selected_paths();
            if !paths.is_empty() {
                let n = paths.len();
                s.clipboard = paths;
                s.clipboard_is_cut = true;
                push_ui_models(&ui, &s);
                show_banner(&ui, 0, format!("Cut {n} item(s) — navigate and tap Move"));
            }
        });
    }

    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_paste_here(move || {
            let Some(ui) = weak.upgrade() else { return };
            let (items, is_cut, dest_dir) = {
                let s = st.borrow();
                (
                    s.clipboard.clone(),
                    s.clipboard_is_cut,
                    s.tab().active().current_dir.clone(),
                )
            };
            if items.is_empty() {
                return;
            }
            let mut ok_count = 0usize;
            let mut last_err = None;
            for src in &items {
                let res = if is_cut {
                    move_path_into(src, &dest_dir)
                } else {
                    copy_path_into(src, &dest_dir)
                };
                match res {
                    Ok(_) => ok_count += 1,
                    Err(e) => last_err = Some(e),
                }
            }
            if is_cut && last_err.is_none() {
                st.borrow_mut().clipboard.clear();
            }
            reload_and_sync(&ui, &st);
            if let Some(err) = last_err {
                show_banner(&ui, 2, err);
            } else {
                show_banner(
                    &ui,
                    0,
                    format!(
                        "{} {ok_count} item(s) into {}",
                        if is_cut { "Moved" } else { "Copied" },
                        dest_dir.display()
                    ),
                );
            }
        });
    }

    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_copy_to_other_pane(move || {
            let Some(ui) = weak.upgrade() else { return };
            let (items, dest_dir) = {
                let s = st.borrow();
                if !s.tab().split_active {
                    return;
                }
                let other = 1 - s.tab().active_pane.min(1);
                (
                    s.active_selected_paths(),
                    s.tab().panes[other].current_dir.clone(),
                )
            };
            if items.is_empty() {
                return;
            }
            let mut ok = 0usize;
            let mut err_out = None;
            for src in &items {
                match copy_path_into(src, &dest_dir) {
                    Ok(_) => ok += 1,
                    Err(e) => err_out = Some(e),
                }
            }
            reload_and_sync(&ui, &st);
            if let Some(e) = err_out {
                show_banner(&ui, 2, e);
            } else {
                show_banner(&ui, 0, format!("Copied {ok} item(s) to {}", dest_dir.display()));
            }
        });
    }

    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_move_to_other_pane(move || {
            let Some(ui) = weak.upgrade() else { return };
            let (items, dest_dir) = {
                let s = st.borrow();
                if !s.tab().split_active {
                    return;
                }
                let other = 1 - s.tab().active_pane.min(1);
                (
                    s.active_selected_paths(),
                    s.tab().panes[other].current_dir.clone(),
                )
            };
            if items.is_empty() {
                return;
            }
            let mut ok = 0usize;
            let mut err_out = None;
            for src in &items {
                match move_path_into(src, &dest_dir) {
                    Ok(_) => ok += 1,
                    Err(e) => err_out = Some(e),
                }
            }
            reload_and_sync(&ui, &st);
            if let Some(e) = err_out {
                show_banner(&ui, 2, e);
            } else {
                show_banner(&ui, 0, format!("Moved {ok} item(s) to {}", dest_dir.display()));
            }
        });
    }

    // Trash & Permanent Delete
    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_trash_selected(move || {
            let Some(ui) = weak.upgrade() else { return };
            let items = st.borrow().active_selected_paths();
            if items.is_empty() {
                return;
            }
            let mut ok = 0usize;
            let mut err_out = None;
            for p in &items {
                match move_to_trash(p) {
                    Ok(_) => ok += 1,
                    Err(e) => err_out = Some(e),
                }
            }
            st.borrow_mut().tab_mut().active_mut().selected.clear();
            reload_and_sync(&ui, &st);
            if let Some(e) = err_out {
                show_banner(&ui, 2, e);
            } else {
                show_banner(&ui, 0, format!("Moved {ok} item(s) to Trash"));
            }
        });
    }

    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_request_permanent_delete(move || {
            let Some(ui) = weak.upgrade() else { return };
            let items = st.borrow().active_selected_paths();
            if items.is_empty() {
                return;
            }
            let msg = if items.len() == 1 {
                let name = items[0]
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                format!("Permanently delete '{name}'? This cannot be undone.")
            } else {
                format!(
                    "Permanently delete {} selected items? This cannot be undone.",
                    items.len()
                )
            };
            ui.set_delete_confirm_text(SharedString::from(msg));
            ui.set_active_sheet(5);
        });
    }

    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_confirm_permanent_delete(move || {
            let Some(ui) = weak.upgrade() else { return };
            let items = st.borrow().active_selected_paths();
            let mut ok = 0usize;
            let mut err_out = None;
            for p in &items {
                match permanent_delete(p) {
                    Ok(()) => ok += 1,
                    Err(e) => err_out = Some(e),
                }
            }
            st.borrow_mut().tab_mut().active_mut().selected.clear();
            reload_and_sync(&ui, &st);
            if let Some(e) = err_out {
                show_banner(&ui, 2, e);
            } else {
                show_banner(&ui, 0, format!("Permanently deleted {ok} item(s)"));
            }
        });
    }

    // Input sheet: New Folder (0), New File (1), Rename (2), Compress (3)
    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_open_input_sheet(move |mode| {
            let Some(ui) = weak.upgrade() else { return };
            ui.set_input_sheet_mode(mode);
            let (title, initial) = match mode {
                0 => ("New Folder", "New Folder".to_string()),
                1 => ("New Text File", "notes.txt".to_string()),
                2 => {
                    let s = st.borrow();
                    let name = s
                        .active_selected_paths()
                        .first()
                        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
                        .unwrap_or_default();
                    ("Rename", name)
                }
                _ => {
                    let s = st.borrow();
                    let stem = s
                        .active_selected_paths()
                        .first()
                        .and_then(|p| p.file_stem().map(|n| n.to_string_lossy().into_owned()))
                        .unwrap_or_else(|| "archive".into());
                    ("Compress Selection", stem)
                }
            };
            ui.set_input_sheet_title(SharedString::from(title));
            ui.set_input_sheet_text(SharedString::from(initial));
            ui.set_active_sheet(3);
            ui.set_active_input(3);
            ui.set_keyboard_visible(true);
        });
    }

    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_confirm_input_sheet(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mode = ui.get_input_sheet_mode();
            let text = ui.get_input_sheet_text().to_string();
            let cwd = st.borrow().tab().active().current_dir.clone();
            ui.set_active_sheet(0);

            let res = match mode {
                0 => create_folder(&cwd, &text).map(|p| format!("Created folder {}", p.display())),
                1 => create_text_file(&cwd, &text).map(|p| format!("Created file {}", p.display())),
                2 => {
                    let target = st.borrow().active_selected_paths().into_iter().next();
                    match target {
                        Some(p) => rename_entry(&p, &text)
                            .map(|n| format!("Renamed to {}", n.file_name().unwrap_or_default().to_string_lossy())),
                        None => Err("No item selected to rename".into()),
                    }
                }
                _ => {
                    let items = st.borrow().active_selected_paths();
                    let as_zip = ui.get_compress_as_zip();
                    compress_selection(&cwd, &items, &text, as_zip)
                        .map(|p| format!("Created archive {}", p.file_name().unwrap_or_default().to_string_lossy()))
                }
            };
            reload_and_sync(&ui, &st);
            match res {
                Ok(msg) => show_banner(&ui, 0, msg),
                Err(err) => show_banner(&ui, 2, err),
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

    // Virtual keyboard wiring
    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_virtual_key(move |key| {
            let Some(ui) = weak.upgrade() else { return };
            match ui.get_active_input() {
                1 => {
                    let mut val = ui.get_path_input().to_string();
                    let enter = apply_virtual_key(&mut val, key.as_str(), false);
                    ui.set_path_input(SharedString::from(&val));
                    if enter {
                        ui.set_editing_path(false);
                        ui.set_keyboard_visible(false);
                        let p = expand_tilde(&val);
                        if p.is_dir() {
                            st.borrow_mut().tab_mut().active_mut().navigate_to(p);
                            reload_and_sync(&ui, &st);
                        } else {
                            show_banner(&ui, 2, format!("Folder not found: {}", p.display()));
                        }
                    }
                }
                2 => {
                    let mut val = ui.get_filter_query().to_string();
                    let enter = apply_virtual_key(&mut val, key.as_str(), false);
                    ui.set_filter_query(SharedString::from(&val));
                    st.borrow_mut().filter = val;
                    reload_and_sync(&ui, &st);
                    if enter {
                        ui.set_keyboard_visible(false);
                    }
                }
                3 => {
                    let mut val = ui.get_input_sheet_text().to_string();
                    let enter = apply_virtual_key(&mut val, key.as_str(), false);
                    ui.set_input_sheet_text(SharedString::from(&val));
                    if enter {
                        ui.set_keyboard_visible(false);
                        ui.invoke_confirm_input_sheet();
                    }
                }
                _ => {}
            }
        });
    }

    snapshot::arm(&ui, "rustma-dolphin");
    ui.run()
}
