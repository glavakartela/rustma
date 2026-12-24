// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

mod editor;

use editor::{
    clamp_font_size, expand_tilde, find_matches, find_next, line_col_at_byte,
    load_recent_files_from, open_file, recent_files_path, record_recent_file, replace_all,
    replace_range, save_file, save_recent_files_to, Document, SearchMatch, DEFAULT_FONT_SIZE,
    MAX_RECENT_FILES,
};
use rustma_extra_common::icons::load_icon;
use rustma_extra_common::snapshot;
use rustma_extra_common::util::home_dir;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

slint::include_modules!();

struct AppState {
    docs: Vec<Document>,
    active_idx: usize,
    next_doc_id: u64,
    untitled_seq: usize,
    recent_files: Vec<String>,
    recent_path: PathBuf,
    search_cursor_byte: usize,
    current_match: Option<SearchMatch>,
    font_size: i32,
}

impl AppState {
    fn new(cli_files: Vec<PathBuf>) -> (Self, Option<String>) {
        let recent_path = recent_files_path();
        let mut recent_files = load_recent_files_from(&recent_path);
        let mut docs = Vec::new();
        let mut next_doc_id = 1u64;
        let mut warning = None;

        for file_path in cli_files {
            if file_path.exists() {
                match open_file(&file_path) {
                    Ok(content) => {
                        record_recent_file(&mut recent_files, &file_path, MAX_RECENT_FILES);
                        docs.push(Document::from_file(next_doc_id, file_path, content, false));
                        next_doc_id += 1;
                    }
                    Err(err) => {
                        warning = Some(format!("Could not open {}: {err}", file_path.display()));
                    }
                }
            } else {
                docs.push(Document::from_file(
                    next_doc_id,
                    file_path,
                    String::new(),
                    false,
                ));
                next_doc_id += 1;
            }
        }

        let _ = save_recent_files_to(&recent_path, &recent_files);

        let untitled_seq = if docs.is_empty() {
            docs.push(Document::new_untitled(next_doc_id, 1));
            next_doc_id += 1;
            1
        } else {
            0
        };

        (
            Self {
                docs,
                active_idx: 0,
                next_doc_id,
                untitled_seq,
                recent_files,
                recent_path,
                search_cursor_byte: 0,
                current_match: None,
                font_size: DEFAULT_FONT_SIZE,
            },
            warning,
        )
    }

    fn active_doc(&self) -> &Document {
        &self.docs[self.active_idx]
    }

    fn active_doc_mut(&mut self) -> &mut Document {
        &mut self.docs[self.active_idx]
    }

    fn record_recent(&mut self, path: &PathBuf) {
        record_recent_file(&mut self.recent_files, path, MAX_RECENT_FILES);
        let _ = save_recent_files_to(&self.recent_path, &self.recent_files);
    }
}

fn show_banner(ui: &Main, msg_type: i32, msg: impl Into<String>) {
    ui.set_banner_type(msg_type);
    ui.set_banner_text(SharedString::from(msg.into()));
    ui.set_banner_shown(true);
}

fn sync_tabs_and_status(ui: &Main, state: &AppState) {
    let tab_rows: Vec<TabItem> = state
        .docs
        .iter()
        .enumerate()
        .map(|(i, doc)| TabItem {
            title: SharedString::from(doc.tab_title()),
            dirty: doc.is_dirty(),
            active: i == state.active_idx,
        })
        .collect();
    ui.set_tabs(ModelRc::new(VecModel::from(tab_rows)));

    let doc = state.active_doc();
    let stats = doc.stats();
    ui.set_active_doc_title(SharedString::from(doc.tab_title()));
    ui.set_active_doc_path(SharedString::from(
        doc.path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "Unsaved document".to_string()),
    ));
    ui.set_active_dirty(doc.is_dirty());
    ui.set_status_counts(SharedString::from(format!(
        "Lines: {}  |  Words: {}  |  Chars: {}",
        stats.lines, stats.words, stats.chars
    )));
    ui.set_font_size_px(state.font_size);
    ui.set_zoom_label(SharedString::from(format!(
        "{}%",
        (state.font_size * 100) / DEFAULT_FONT_SIZE
    )));
}

fn sync_recent_model(ui: &Main, state: &AppState) {
    let items: Vec<RecentFileItem> = state
        .recent_files
        .iter()
        .map(|full| {
            let p = PathBuf::from(full);
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| full.clone());
            RecentFileItem {
                name: SharedString::from(name),
                path: SharedString::from(full),
            }
        })
        .collect();
    ui.set_recent_files(ModelRc::new(VecModel::from(items)));
}

fn sync_search_badge(ui: &Main, state: &AppState) {
    let query = ui.get_find_query().to_string();
    if query.is_empty() {
        ui.set_search_status(SharedString::default());
        return;
    }
    let case_sensitive = ui.get_case_sensitive();
    let matches = find_matches(&state.active_doc().content, &query, case_sensitive);
    if matches.is_empty() {
        ui.set_search_status(SharedString::from("0 matches"));
    } else if let Some(cur) = state.current_match {
        if let Some(pos) = matches.iter().position(|m| *m == cur) {
            let (line, col) = line_col_at_byte(&state.active_doc().content, cur.start);
            ui.set_search_status(SharedString::from(format!(
                "{}/{} (Ln {}, Col {})",
                pos + 1,
                matches.len(),
                line,
                col
            )));
            return;
        }
        ui.set_search_status(SharedString::from(format!("{} matches", matches.len())));
    } else {
        ui.set_search_status(SharedString::from(format!("{} matches", matches.len())));
    }
}

fn load_active_into_editor(ui: &Main, state: &mut AppState) {
    state.search_cursor_byte = 0;
    state.current_match = None;
    let text = state.active_doc().content.clone();
    ui.set_editor_text(SharedString::from(text));
    sync_tabs_and_status(ui, state);
    sync_search_badge(ui, state);
}

fn open_path_in_tab(ui: &Main, state: &mut AppState, path: PathBuf) {
    // Focus existing tab if already open
    if let Some(existing_idx) = state
        .docs
        .iter()
        .position(|d| d.path.as_ref() == Some(&path))
    {
        state.active_idx = existing_idx;
        load_active_into_editor(ui, state);
        return;
    }

    match open_file(&path) {
        Ok(content) => {
            state.record_recent(&path);
            let id = state.next_doc_id;
            state.next_doc_id += 1;
            let doc = Document::from_file(id, path.clone(), content, false);

            // Replace clean empty single Untitled tab instead of leaving clutter
            if state.docs.len() == 1
                && state.docs[0].path.is_none()
                && state.docs[0].content.is_empty()
                && !state.docs[0].is_dirty()
            {
                state.docs[0] = doc;
                state.active_idx = 0;
            } else {
                state.docs.push(doc);
                state.active_idx = state.docs.len() - 1;
            }

            sync_recent_model(ui, state);
            load_active_into_editor(ui, state);
            show_banner(ui, 0, format!("Opened {}", path.display()));
        }
        Err(err) => {
            show_banner(ui, 2, format!("Failed to open {}: {err}", path.display()));
        }
    }
}

fn save_active_to_path(ui: &Main, state: &mut AppState, target_path: PathBuf) {
    let content = state.active_doc().content.clone();
    match save_file(&target_path, &content) {
        Ok(()) => {
            {
                let doc = state.active_doc_mut();
                doc.path = Some(target_path.clone());
                doc.mark_saved();
            }
            state.record_recent(&target_path);
            sync_recent_model(ui, state);
            sync_tabs_and_status(ui, state);
            show_banner(ui, 0, format!("Saved {}", target_path.display()));
        }
        Err(err) => {
            show_banner(
                ui,
                2,
                format!("Failed to save {}: {err}", target_path.display()),
            );
        }
    }
}

pub fn run_with_args(args: &[String]) -> i32 {
    snapshot::install_headless_if_requested();

    let cli_files: Vec<PathBuf> = args
        .iter()
        .skip(1)
        .filter(|arg| !arg.starts_with('-'))
        .map(PathBuf::from)
        .collect();

    let ui = Main::new().expect("failed to initialize KWrite UI");
    rustma_extra_common::apply_theme_to_slint!(&ui, Theme);

    ui.set_icon_new(load_icon("document-new", 20));
    ui.set_icon_open(load_icon("document-open", 20));
    ui.set_icon_save(load_icon("document-save", 20));
    ui.set_icon_save_as(load_icon("document-save-as", 20));
    ui.set_icon_find(load_icon("edit-find-replace", 20));
    ui.set_icon_recent(load_icon("document-open-recent", 20));
    ui.set_icon_zoom_in(load_icon("zoom-in", 18));
    ui.set_icon_zoom_out(load_icon("zoom-out", 18));
    ui.set_icon_zoom_reset(load_icon("zoom-original", 18));
    ui.set_icon_close(load_icon("window-close", 16));
    ui.set_icon_add(load_icon("list-add", 18));
    ui.set_icon_warning(load_icon("dialog-warning", 18));

    let (initial_state, startup_warning) = AppState::new(cli_files);
    let state = Rc::new(RefCell::new(initial_state));

    {
        let mut s = state.borrow_mut();
        sync_recent_model(&ui, &s);
        load_active_into_editor(&ui, &mut s);
    }

    if let Some(msg) = startup_warning {
        show_banner(&ui, 1, msg);
    }

    // Text edited callback
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_editor_text_changed(move |text| {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            s.active_doc_mut().content = text.to_string();
            s.current_match = None;
            sync_tabs_and_status(&u, &s);
            sync_search_badge(&u, &s);
        });
    }

    // New document tab
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_new_document(move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            s.untitled_seq += 1;
            let id = s.next_doc_id;
            s.next_doc_id += 1;
            let seq = s.untitled_seq;
            s.docs.push(Document::new_untitled(id, seq));
            s.active_idx = s.docs.len() - 1;
            load_active_into_editor(&u, &mut s);
        });
    }

    // Switch tab
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_select_tab(move |idx| {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            let target = idx.max(0) as usize;
            if target < s.docs.len() && target != s.active_idx {
                s.active_idx = target;
                load_active_into_editor(&u, &mut s);
            }
        });
    }

    // Close tab
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_close_tab(move |idx| {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            let target = idx.max(0) as usize;
            if target >= s.docs.len() {
                return;
            }
            s.docs.remove(target);
            if s.docs.is_empty() {
                s.untitled_seq += 1;
                let id = s.next_doc_id;
                s.next_doc_id += 1;
                let seq = s.untitled_seq;
                s.docs.push(Document::new_untitled(id, seq));
                s.active_idx = 0;
            } else if s.active_idx >= s.docs.len() {
                s.active_idx = s.docs.len() - 1;
            } else if target < s.active_idx {
                s.active_idx -= 1;
            }
            load_active_into_editor(&u, &mut s);
        });
    }

    // Open file dialog trigger
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_request_open_dialog(move || {
            let Some(u) = weak.upgrade() else { return };
            let default_dir = st
                .borrow()
                .active_doc()
                .path
                .as_ref()
                .and_then(|p| p.parent())
                .map(|p| format!("{}/", p.display()))
                .unwrap_or_else(|| format!("{}/", home_dir().display()));
            u.set_dialog_path_input(SharedString::from(default_dir));
            u.set_dialog_mode(1);
        });
    }

    // Open file confirmed
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_confirm_open_path(move |raw_path| {
            let Some(u) = weak.upgrade() else { return };
            let trimmed = raw_path.trim();
            if trimmed.is_empty() {
                return;
            }
            let path = expand_tilde(trimmed);
            u.set_dialog_mode(0);
            let mut s = st.borrow_mut();
            open_path_in_tab(&u, &mut s, path);
        });
    }

    // Open recent file directly
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_open_recent_file(move |raw_path| {
            let Some(u) = weak.upgrade() else { return };
            u.set_dialog_mode(0);
            let mut s = st.borrow_mut();
            open_path_in_tab(&u, &mut s, PathBuf::from(raw_path.as_str()));
        });
    }

    // Clear recent files
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_clear_recent_files(move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            s.recent_files.clear();
            let _ = save_recent_files_to(&s.recent_path, &s.recent_files);
            sync_recent_model(&u, &s);
        });
    }

    // Save document (falls back to Save As dialog when untitled)
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_save_document(move || {
            let Some(u) = weak.upgrade() else { return };
            let existing = st.borrow().active_doc().path.clone();
            if let Some(path) = existing {
                let mut s = st.borrow_mut();
                save_active_to_path(&u, &mut s, path);
            } else {
                let suggested = home_dir().join("Documents").join("untitled.txt");
                u.set_dialog_path_input(SharedString::from(suggested.display().to_string()));
                u.set_dialog_mode(2);
            }
        });
    }

    // Save As dialog trigger
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_request_save_as(move || {
            let Some(u) = weak.upgrade() else { return };
            let suggested = st
                .borrow()
                .active_doc()
                .path
                .clone()
                .unwrap_or_else(|| home_dir().join("Documents").join("untitled.txt"));
            u.set_dialog_path_input(SharedString::from(suggested.display().to_string()));
            u.set_dialog_mode(2);
        });
    }

    // Confirm Save As
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_confirm_save_as(move |raw_path| {
            let Some(u) = weak.upgrade() else { return };
            let trimmed = raw_path.trim();
            if trimmed.is_empty() {
                return;
            }
            let path = expand_tilde(trimmed);
            u.set_dialog_mode(0);
            let mut s = st.borrow_mut();
            save_active_to_path(&u, &mut s, path);
        });
    }

    // Search query / case-sensitivity changed
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_search_params_changed(move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            s.search_cursor_byte = 0;
            s.current_match = None;
            sync_search_badge(&u, &s);
        });
    }

    // Find Next
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_find_next(move || {
            let Some(u) = weak.upgrade() else { return };
            let query = u.get_find_query().to_string();
            if query.is_empty() {
                return;
            }
            let case_sensitive = u.get_case_sensitive();
            let mut s = st.borrow_mut();
            let from = s.search_cursor_byte;
            let text = s.active_doc().content.clone();
            if let Some(res) = find_next(&text, &query, from, case_sensitive) {
                s.current_match = Some(res.matched);
                s.search_cursor_byte = res.matched.end;
                let (line, col) = line_col_at_byte(&text, res.matched.start);
                u.set_search_status(SharedString::from(format!(
                    "{}/{} (Ln {}, Col {})",
                    res.index_1based, res.total, line, col
                )));
            } else {
                s.current_match = None;
                u.set_search_status(SharedString::from("0 matches"));
            }
        });
    }

    // Replace current match (or first match)
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_replace_one(move || {
            let Some(u) = weak.upgrade() else { return };
            let query = u.get_find_query().to_string();
            if query.is_empty() {
                return;
            }
            let replacement = u.get_replace_query().to_string();
            let case_sensitive = u.get_case_sensitive();
            let mut s = st.borrow_mut();
            let text = s.active_doc().content.clone();

            let target_match = s
                .current_match
                .filter(|m| {
                    m.end <= text.len()
                        && text.is_char_boundary(m.start)
                        && text.is_char_boundary(m.end)
                })
                .or_else(|| {
                    find_next(&text, &query, s.search_cursor_byte, case_sensitive)
                        .map(|r| r.matched)
                });

            if let Some(m) = target_match {
                let updated = replace_range(&text, m, &replacement);
                let next_from = m.start + replacement.len();
                s.active_doc_mut().content = updated.clone();
                u.set_editor_text(SharedString::from(&updated));
                if let Some(next) = find_next(&updated, &query, next_from, case_sensitive) {
                    s.current_match = Some(next.matched);
                    s.search_cursor_byte = next.matched.end;
                } else {
                    s.current_match = None;
                    s.search_cursor_byte = 0;
                }
                sync_tabs_and_status(&u, &s);
                sync_search_badge(&u, &s);
            } else {
                u.set_search_status(SharedString::from("0 matches"));
            }
        });
    }

    // Replace All
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_replace_all(move || {
            let Some(u) = weak.upgrade() else { return };
            let query = u.get_find_query().to_string();
            if query.is_empty() {
                return;
            }
            let replacement = u.get_replace_query().to_string();
            let case_sensitive = u.get_case_sensitive();
            let mut s = st.borrow_mut();
            let text = s.active_doc().content.clone();
            let (updated, count) = replace_all(&text, &query, &replacement, case_sensitive);
            if count > 0 {
                s.active_doc_mut().content = updated.clone();
                s.current_match = None;
                s.search_cursor_byte = 0;
                u.set_editor_text(SharedString::from(&updated));
                sync_tabs_and_status(&u, &s);
                sync_search_badge(&u, &s);
                show_banner(&u, 0, format!("Replaced {count} occurrence(s)."));
            } else {
                u.set_search_status(SharedString::from("0 matches"));
            }
        });
    }

    // Zoom controls
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_zoom_delta(move |delta| {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            s.font_size = if delta == 0 {
                DEFAULT_FONT_SIZE
            } else {
                clamp_font_size(s.font_size + delta)
            };
            sync_tabs_and_status(&u, &s);
        });
    }

    {
        let weak = ui.as_weak();
        ui.on_dismiss_banner(move || {
            if let Some(u) = weak.upgrade() {
                u.set_banner_shown(false);
            }
        });
    }

    snapshot::arm(&ui, "kwrite");
    ui.run().expect("KWrite event loop failed");
    0
}
