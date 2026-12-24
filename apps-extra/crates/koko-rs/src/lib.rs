// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

mod gallery;

use gallery::{
    build_folder_albums, default_scan_dirs, generate_thumbnail_rgba, load_viewer_image,
    probe_dimensions, scan_photos, FolderAlbum, PhotoEntry,
};
use rustma_extra_common::icons::load_icon;
use rustma_extra_common::snapshot;
use slint::{ComponentHandle, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

slint::include_modules!();

struct AppState {
    scan_dirs: Vec<PathBuf>,
    all_photos: Vec<PhotoEntry>,
    visible_photos: Vec<PhotoEntry>,
    albums: Vec<FolderAlbum>,
    active_folder: Option<PathBuf>,
    viewer_idx: usize,
    viewer_rotation: u8,
    thumbs: HashMap<PathBuf, Image>,
    generation: Arc<AtomicU64>,
}

fn parse_cli_dirs(args: &[String]) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let mut args = args.iter().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--dir" {
            if let Some(p) = args.next() {
                dirs.push(PathBuf::from(p));
            }
        } else if let Some(rest) = arg.strip_prefix("--dir=") {
            dirs.push(PathBuf::from(rest));
        }
    }
    if dirs.is_empty() {
        default_scan_dirs()
    } else {
        dirs
    }
}

fn build_photo_rows(photos: &[PhotoEntry], thumbs: &HashMap<PathBuf, Image>) -> ModelRc<PhotoRow> {
    let mut rows = Vec::new();
    for chunk_start in (0..photos.len()).step_by(3) {
        let cell = |offset: usize| -> (bool, i32, Image, bool) {
            let idx = chunk_start + offset;
            if let Some(photo) = photos.get(idx) {
                if let Some(img) = thumbs.get(&photo.path) {
                    (true, idx as i32, img.clone(), true)
                } else {
                    (true, idx as i32, Image::default(), false)
                }
            } else {
                (false, -1, Image::default(), false)
            }
        };
        let (c0v, c0i, c0t, c0l) = cell(0);
        let (c1v, c1i, c1t, c1l) = cell(1);
        let (c2v, c2i, c2t, c2l) = cell(2);
        rows.push(PhotoRow {
            c0_valid: c0v,
            c0_idx: c0i,
            c0_thumb: c0t,
            c0_loaded: c0l,
            c1_valid: c1v,
            c1_idx: c1i,
            c1_thumb: c1t,
            c1_loaded: c1l,
            c2_valid: c2v,
            c2_idx: c2i,
            c2_thumb: c2t,
            c2_loaded: c2l,
        });
    }
    ModelRc::new(VecModel::from(rows))
}

fn build_folder_model(
    albums: &[FolderAlbum],
    thumbs: &HashMap<PathBuf, Image>,
) -> ModelRc<FolderItem> {
    let items: Vec<FolderItem> = albums
        .iter()
        .map(|a| {
            let cover = thumbs.get(&a.cover_path).cloned();
            FolderItem {
                name: SharedString::from(&a.name),
                path: SharedString::from(a.path.to_string_lossy().as_ref()),
                count_text: SharedString::from(if a.count == 1 {
                    "1 photo".to_string()
                } else {
                    format!("{} photos", a.count)
                }),
                cover_loaded: cover.is_some(),
                cover: cover.unwrap_or_default(),
            }
        })
        .collect();
    ModelRc::new(VecModel::from(items))
}

fn sync_models(ui: &Main, state: &AppState) {
    ui.set_total_photos(state.visible_photos.len() as i32);
    ui.set_photo_rows(build_photo_rows(&state.visible_photos, &state.thumbs));
    ui.set_folders(build_folder_model(&state.albums, &state.thumbs));
    let folder_title = state
        .active_folder
        .as_ref()
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    ui.set_active_folder_name(SharedString::from(folder_title));
}

fn open_viewer_at(ui: &Main, state: &mut AppState, idx: usize) {
    if state.visible_photos.is_empty() {
        ui.set_viewer_open(false);
        return;
    }
    let idx = idx.min(state.visible_photos.len() - 1);
    state.viewer_idx = idx;
    let photo = &mut state.visible_photos[idx];
    let loaded = load_viewer_image(&photo.path, state.viewer_rotation);
    let (img, w, h) = match loaded {
        Some(v) => v,
        None => {
            let (pw, ph) = probe_dimensions(&photo.path);
            (Image::default(), pw, ph)
        }
    };
    photo.width = w;
    photo.height = h;

    ui.set_viewer_image(img);
    ui.set_viewer_name(SharedString::from(&photo.name));
    ui.set_viewer_path(SharedString::from(photo.path.to_string_lossy().as_ref()));
    ui.set_viewer_dimensions(SharedString::from(if w > 0 && h > 0 {
        format!("{w} × {h} px")
    } else {
        "Unknown".to_string()
    }));
    ui.set_viewer_size(SharedString::from(&photo.size_text));
    ui.set_viewer_modified(SharedString::from(&photo.modified_text));
    ui.set_viewer_index_text(SharedString::from(format!(
        "{} / {}",
        idx + 1,
        state.visible_photos.len()
    )));
    ui.set_viewer_has_prev(idx > 0);
    ui.set_viewer_has_next(idx + 1 < state.visible_photos.len());
    ui.set_viewer_open(true);
}

fn spawn_thumbnail_loader(ui: &Main, state: &Rc<RefCell<AppState>>) {
    let gen = {
        let st = state.borrow();
        let g = st.generation.fetch_add(1, Ordering::SeqCst) + 1;
        g
    };
    let paths: Vec<PathBuf> = {
        let st = state.borrow();
        st.all_photos
            .iter()
            .filter(|p| !st.thumbs.contains_key(&p.path))
            .map(|p| p.path.clone())
            .collect()
    };
    if paths.is_empty() {
        return;
    }

    let weak_ui = ui.as_weak();
    let gen_arc = state.borrow().generation.clone();
    // Keep a handle to update thumbs on UI thread
    // Note: Rc is not Send, so we pass batches via invoke_from_event_loop and use a thread-local or raw sync.
    // Instead, we store a channel/callback pattern: we can use a static/global mutex queue of decoded thumbnails
    // and trigger a UI callback on the Slint event loop!
    let pending = Arc::new(std::sync::Mutex::new(Vec::<(PathBuf, u32, u32, Vec<u8>)>::new()));
    let pending_worker = pending.clone();

    // Poll / drain on UI thread via a weak pointer closure stored on a single-shot notification
    let state_ui = state.clone();
    let drain_fn = Rc::new(move |ui_handle: Main| {
        let batch: Vec<(PathBuf, u32, u32, Vec<u8>)> = {
            let Ok(mut guard) = pending.lock() else {
                return;
            };
            std::mem::take(&mut *guard)
        };
        if batch.is_empty() {
            return;
        }
        let mut st = state_ui.borrow_mut();
        for (path, w, h, rgba) in batch {
            let spb = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&rgba, w, h);
            st.thumbs.insert(path, Image::from_rgba8(spb));
        }
        sync_models(&ui_handle, &st);
    });

    // Attach a periodic drain timer that stops once worker finishes
    let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let done_worker = done.clone();
    let timer = slint::Timer::default();
    let weak_timer_ui = ui.as_weak();
    let drain_timer = drain_fn.clone();
    timer.start(
        slint::TimerMode::Repeated,
        std::time::Duration::from_millis(60),
        move || {
            if let Some(u) = weak_timer_ui.upgrade() {
                drain_timer(u);
            }
            if done.load(Ordering::SeqCst) {
                // Keep quiet once drained
            }
        },
    );
    // Keep timer alive in a thread_local so it doesn't get dropped immediately
    thread_local! {
        static THUMB_TIMER: RefCell<Option<slint::Timer>> = const { RefCell::new(None) };
    }
    THUMB_TIMER.with(|slot| *slot.borrow_mut() = Some(timer));

    std::thread::spawn(move || {
        for path in paths {
            if gen_arc.load(Ordering::SeqCst) != gen {
                break;
            }
            if let Some((w, h, rgba)) = generate_thumbnail_rgba(&path, 140) {
                if let Ok(mut guard) = pending_worker.lock() {
                    guard.push((path, w, h, rgba));
                }
                let _ = weak_ui.upgrade_in_event_loop(|_| {});
            }
        }
        done_worker.store(true, Ordering::SeqCst);
        let _ = weak_ui.upgrade_in_event_loop(|_| {});
    });
}

fn reload_gallery(ui: &Main, state: &Rc<RefCell<AppState>>) {
    {
        let mut st = state.borrow_mut();
        let all = scan_photos(&st.scan_dirs);
        let albums = build_folder_albums(&all);
        let visible = if let Some(ref folder) = st.active_folder {
            all.iter()
                .filter(|p| &p.folder_path == folder)
                .cloned()
                .collect()
        } else {
            all.clone()
        };
        st.all_photos = all;
        st.albums = albums;
        st.visible_photos = visible;
        sync_models(ui, &st);
    }
    spawn_thumbnail_loader(ui, state);
}

pub fn run_with_args(args: &[String]) -> i32 {
    snapshot::install_headless_if_requested();

    let ui = Main::new().expect("failed to initialize Koko UI");

    // Load crisp 1:1 pixel-hinted Breeze Dark icons
    ui.set_icon_pictures(load_icon("view-preview", 22));
    ui.set_icon_folder(load_icon("folder", 22));
    ui.set_icon_back(load_icon("go-previous", 22));
    ui.set_icon_prev(load_icon("go-previous", 22));
    ui.set_icon_next(load_icon("go-next", 22));
    ui.set_icon_zoom_in(load_icon("zoom-in", 22));
    ui.set_icon_zoom_out(load_icon("zoom-out", 22));
    ui.set_icon_zoom_reset(load_icon("zoom-original", 22));
    ui.set_icon_rotate(load_icon("object-rotate-right", 22));
    ui.set_icon_info(load_icon("documentinfo", 22));
    ui.set_icon_delete(load_icon("edit-delete", 22));
    ui.set_icon_refresh(load_icon("view-refresh", 22));
    ui.set_icon_close(load_icon("window-close", 18));

    let state = Rc::new(RefCell::new(AppState {
        scan_dirs: parse_cli_dirs(args),
        all_photos: Vec::new(),
        visible_photos: Vec::new(),
        albums: Vec::new(),
        active_folder: None,
        viewer_idx: 0,
        viewer_rotation: 0,
        thumbs: HashMap::new(),
        generation: Arc::new(AtomicU64::new(0)),
    }));

    reload_gallery(&ui, &state);

    // Tab switching
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_tab_changed(move |tab| {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            if tab == 0 {
                s.active_folder = None;
                s.visible_photos = s.all_photos.clone();
                sync_models(&u, &s);
            } else {
                s.active_folder = None;
                sync_models(&u, &s);
            }
        });
    }

    // Refresh
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_refresh_requested(move || {
            let Some(u) = weak.upgrade() else { return };
            reload_gallery(&u, &st);
        });
    }

    // Open photo in full-screen viewer
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_open_photo(move |idx| {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            s.viewer_rotation = 0;
            u.set_viewer_zoom_pct(100);
            u.set_info_sheet_open(false);
            open_viewer_at(&u, &mut s, idx.max(0) as usize);
        });
    }

    // Open folder album
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_open_folder(move |path_str| {
            let Some(u) = weak.upgrade() else { return };
            let folder = PathBuf::from(path_str.as_str());
            let mut s = st.borrow_mut();
            s.visible_photos = s
                .all_photos
                .iter()
                .filter(|p| p.folder_path == folder)
                .cloned()
                .collect();
            s.active_folder = Some(folder);
            sync_models(&u, &s);
        });
    }

    // Close folder -> back to Folders list
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_close_folder(move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            s.active_folder = None;
            s.visible_photos = s.all_photos.clone();
            sync_models(&u, &s);
        });
    }

    // Viewer navigation & transforms
    {
        let weak = ui.as_weak();
        ui.on_viewer_close(move || {
            if let Some(u) = weak.upgrade() {
                u.set_viewer_open(false);
                u.set_info_sheet_open(false);
                u.set_delete_confirm_open(false);
            }
        });
    }

    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_viewer_prev(move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            if s.viewer_idx > 0 {
                let next = s.viewer_idx - 1;
                s.viewer_rotation = 0;
                u.set_viewer_zoom_pct(100);
                open_viewer_at(&u, &mut s, next);
            }
        });
    }

    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_viewer_next(move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            if s.viewer_idx + 1 < s.visible_photos.len() {
                let next = s.viewer_idx + 1;
                s.viewer_rotation = 0;
                u.set_viewer_zoom_pct(100);
                open_viewer_at(&u, &mut s, next);
            }
        });
    }

    {
        let weak = ui.as_weak();
        ui.on_viewer_zoom_in(move || {
            if let Some(u) = weak.upgrade() {
                let z = (u.get_viewer_zoom_pct() + 50).min(300);
                u.set_viewer_zoom_pct(z);
            }
        });
    }

    {
        let weak = ui.as_weak();
        ui.on_viewer_zoom_out(move || {
            if let Some(u) = weak.upgrade() {
                let z = (u.get_viewer_zoom_pct() - 50).max(100);
                u.set_viewer_zoom_pct(z);
            }
        });
    }

    {
        let weak = ui.as_weak();
        ui.on_viewer_zoom_reset(move || {
            if let Some(u) = weak.upgrade() {
                u.set_viewer_zoom_pct(100);
            }
        });
    }

    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_viewer_rotate(move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            s.viewer_rotation = (s.viewer_rotation + 1) % 4;
            let idx = s.viewer_idx;
            open_viewer_at(&u, &mut s, idx);
        });
    }

    // Real Delete on disk
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_viewer_delete_confirmed(move || {
            let Some(u) = weak.upgrade() else { return };
            let removed_path = {
                let s = st.borrow();
                s.visible_photos.get(s.viewer_idx).map(|p| p.path.clone())
            };
            if let Some(path) = removed_path {
                if std::fs::remove_file(&path).is_ok() {
                    let mut s = st.borrow_mut();
                    s.thumbs.remove(&path);
                    s.all_photos.retain(|p| p.path != path);
                    s.visible_photos.retain(|p| p.path != path);
                    s.albums = build_folder_albums(&s.all_photos);
                    sync_models(&u, &s);
                    if s.visible_photos.is_empty() {
                        u.set_viewer_open(false);
                        u.set_info_sheet_open(false);
                    } else {
                        let next_idx = s.viewer_idx.min(s.visible_photos.len() - 1);
                        s.viewer_rotation = 0;
                        u.set_viewer_zoom_pct(100);
                        open_viewer_at(&u, &mut s, next_idx);
                    }
                }
            }
        });
    }

    // Optional debug state for headless visual verification
    if let Ok(mode) = std::env::var("RUSTMA_KOKO_DEBUG_VIEW") {
        let mut s = state.borrow_mut();
        match mode.as_str() {
            "folders" => {
                ui.set_active_tab(1);
                sync_models(&ui, &s);
            }
            "viewer" => {
                if !s.visible_photos.is_empty() {
                    open_viewer_at(&ui, &mut s, 0);
                }
            }
            "info" => {
                if !s.visible_photos.is_empty() {
                    open_viewer_at(&ui, &mut s, 0);
                    ui.set_info_sheet_open(true);
                }
            }
            _ => {}
        }
    }

    snapshot::arm(&ui, "koko");
    ui.run().expect("Koko event loop failed");
    0
}
