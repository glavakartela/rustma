// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

mod notes;

use notes::{
    create_new_note, notes_root, parse_markdown, sanitize_filename, save_note,
    scan_notes_and_notebooks, toggle_checklist_line, NoteEntry, NotebookEntry,
};
use rustma_extra_common::icons::load_icon;
use rustma_extra_common::snapshot;
use rustma_extra_common::util::apply_virtual_key;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

slint::include_modules!();

struct AppState {
    notebooks: Vec<NotebookEntry>,
    all_notes: Vec<NoteEntry>,
    filtered_notes: Vec<NoteEntry>,
    selected_notebook_idx: usize,
    search_query: String,
    active_note_path: Option<PathBuf>,
}

fn sync_preview(ui: &Main, content: &str) {
    let blocks: Vec<PreviewBlock> = parse_markdown(content)
        .into_iter()
        .map(|b| PreviewBlock {
            kind: b.kind.as_i32(),
            text: SharedString::from(b.text),
            source_line: b.source_line as i32,
        })
        .collect();
    ui.set_preview_blocks(ModelRc::new(VecModel::from(blocks)));
}

fn refresh_and_sync(ui: &Main, state: &mut AppState) {
    let (notebooks, all_notes) = scan_notes_and_notebooks();
    state.notebooks = notebooks;
    state.all_notes = all_notes;
    if state.selected_notebook_idx >= state.notebooks.len() {
        state.selected_notebook_idx = 0;
    }

    let selected_nb = state.notebooks.get(state.selected_notebook_idx).cloned();
    let active_nb_name = selected_nb
        .as_ref()
        .map(|n| n.name.clone())
        .unwrap_or_else(|| "All Notes".to_string());
    ui.set_active_notebook_name(SharedString::from(&active_nb_name));

    let nb_items: Vec<NotebookItem> = state
        .notebooks
        .iter()
        .enumerate()
        .map(|(i, n)| NotebookItem {
            name: SharedString::from(&n.name),
            count_text: SharedString::from(n.count.to_string()),
            selected: i == state.selected_notebook_idx,
        })
        .collect();
    ui.set_notebooks(ModelRc::new(VecModel::from(nb_items)));

    let q = state.search_query.trim().to_lowercase();
    let nb_filter_path = selected_nb.and_then(|n| n.path);

    state.filtered_notes = state
        .all_notes
        .iter()
        .filter(|note| {
            if let Some(ref nb_dir) = nb_filter_path {
                if note.path.parent() != Some(nb_dir.as_path()) {
                    return false;
                }
            }
            if !q.is_empty() {
                let hay_title = note.title.to_lowercase();
                let hay_body = note.content.to_lowercase();
                if !hay_title.contains(&q) && !hay_body.contains(&q) {
                    return false;
                }
            }
            true
        })
        .cloned()
        .collect();

    let note_items: Vec<NoteListItem> = state
        .filtered_notes
        .iter()
        .map(|n| NoteListItem {
            title: SharedString::from(&n.title),
            snippet: SharedString::from(&n.snippet),
            notebook: SharedString::from(&n.notebook),
            modified_text: SharedString::from(&n.modified_text),
            path: SharedString::from(n.path.to_string_lossy().as_ref()),
        })
        .collect();
    ui.set_notes(ModelRc::new(VecModel::from(note_items)));
}

fn open_note_in_editor(ui: &Main, state: &mut AppState, note: &NoteEntry) {
    state.active_note_path = Some(note.path.clone());
    ui.set_editor_title(SharedString::from(&note.title));
    ui.set_editor_content(SharedString::from(&note.content));
    ui.set_editor_status(SharedString::from("Saved"));
    sync_preview(ui, &note.content);
    ui.set_preview_mode(false);
    ui.set_editor_open(true);
}

fn persist_active_note(ui: &Main, state: &mut AppState) {
    let Some(path) = state.active_note_path.clone() else {
        return;
    };
    let title = ui.get_editor_title().to_string();
    let content = ui.get_editor_content().to_string();
    match save_note(&path, &title, &content) {
        Ok(new_path) => {
            state.active_note_path = Some(new_path);
            ui.set_editor_status(SharedString::from("Saved"));
            sync_preview(ui, &content);
        }
        Err(_) => {
            ui.set_editor_status(SharedString::from("Save failed"));
        }
    }
}

pub fn run_with_args(_args: &[String]) -> i32 {
    snapshot::install_headless_if_requested();

    let ui = Main::new().expect("failed to initialize Marknote UI");

    ui.set_icon_menu(load_icon("application-menu", 22));
    ui.set_icon_add(load_icon("list-add", 22));
    ui.set_icon_folder_new(load_icon("folder-new", 22));
    ui.set_icon_notebook(load_icon("address-book-new", 20));
    ui.set_icon_note(load_icon("document-edit", 22));
    ui.set_icon_search(load_icon("edit-find", 20));
    ui.set_icon_back(load_icon("go-previous", 22));
    ui.set_icon_delete(load_icon("edit-delete", 20));
    ui.set_icon_keyboard(load_icon("input-keyboard-virtual-show", 20));
    ui.set_icon_preview(load_icon("view-preview", 18));
    ui.set_icon_edit(load_icon("document-edit", 18));
    ui.set_icon_close(load_icon("window-close", 18));

    let state = Rc::new(RefCell::new(AppState {
        notebooks: Vec::new(),
        all_notes: Vec::new(),
        filtered_notes: Vec::new(),
        selected_notebook_idx: 0,
        search_query: String::new(),
        active_note_path: None,
    }));

    refresh_and_sync(&ui, &mut state.borrow_mut());

    // Select notebook
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_select_notebook(move |idx| {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            s.selected_notebook_idx = idx.max(0) as usize;
            refresh_and_sync(&u, &mut s);
        });
    }

    // Create notebook subdirectory under ~/Notes/
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_create_notebook(move |name| {
            let Some(u) = weak.upgrade() else { return };
            let safe = sanitize_filename(name.as_str());
            if safe.is_empty() {
                return;
            }
            let dir = notes_root().join(&safe);
            if std::fs::create_dir_all(&dir).is_ok() {
                let mut s = st.borrow_mut();
                refresh_and_sync(&u, &mut s);
                if let Some(pos) = s.notebooks.iter().position(|n| n.name == safe) {
                    s.selected_notebook_idx = pos;
                    refresh_and_sync(&u, &mut s);
                }
            }
        });
    }

    // Create new note in active notebook (or ~/Notes/)
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_create_note(move || {
            let Some(u) = weak.upgrade() else { return };
            let target_dir = {
                let s = st.borrow();
                s.notebooks
                    .get(s.selected_notebook_idx)
                    .and_then(|n| n.path.clone())
                    .unwrap_or_else(notes_root)
            };
            if let Ok(note) = create_new_note(&target_dir) {
                let mut s = st.borrow_mut();
                refresh_and_sync(&u, &mut s);
                open_note_in_editor(&u, &mut s, &note);
            }
        });
    }

    // Open existing note
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_open_note(move |idx| {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            if let Some(note) = s.filtered_notes.get(idx as usize).cloned() {
                open_note_in_editor(&u, &mut s, &note);
            }
        });
    }

    // Close editor -> auto-save and refresh list
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_close_editor(move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            persist_active_note(&u, &mut s);
            s.active_note_path = None;
            u.set_editor_open(false);
            refresh_and_sync(&u, &mut s);
        });
    }

    // Search
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_search_changed(move |q| {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            s.search_query = q.to_string();
            refresh_and_sync(&u, &mut s);
        });
    }

    // Auto-save on title / content change
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_editor_title_changed(move |_| {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            persist_active_note(&u, &mut s);
        });
    }

    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_editor_content_changed(move |_| {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            persist_active_note(&u, &mut s);
        });
    }

    // Markdown formatting toolbar
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_insert_format(move |fmt| {
            let Some(u) = weak.upgrade() else { return };
            let mut text = u.get_editor_content().to_string();
            let needs_nl = !text.is_empty() && !text.ends_with('\n');
            match fmt.as_str() {
                "h1" => {
                    if needs_nl {
                        text.push('\n');
                    }
                    text.push_str("# ");
                }
                "h2" => {
                    if needs_nl {
                        text.push('\n');
                    }
                    text.push_str("## ");
                }
                "bold" => text.push_str("**bold**"),
                "italic" => text.push_str("*italic*"),
                "bullet" => {
                    if needs_nl {
                        text.push('\n');
                    }
                    text.push_str("- ");
                }
                "check" => {
                    if needs_nl {
                        text.push('\n');
                    }
                    text.push_str("- [ ] ");
                }
                "code" => text.push_str("`code`"),
                _ => {}
            }
            u.set_editor_content(SharedString::from(&text));
            let mut s = st.borrow_mut();
            persist_active_note(&u, &mut s);
        });
    }

    // Interactive checklist toggle in Preview mode
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_toggle_checklist(move |line_idx| {
            let Some(u) = weak.upgrade() else { return };
            let updated = toggle_checklist_line(
                u.get_editor_content().as_str(),
                line_idx.max(0) as usize,
            );
            u.set_editor_content(SharedString::from(&updated));
            let mut s = st.borrow_mut();
            persist_active_note(&u, &mut s);
        });
    }

    // Delete note from disk
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_confirm_delete_note(move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            if let Some(path) = s.active_note_path.take() {
                let _ = std::fs::remove_file(&path);
            }
            u.set_editor_open(false);
            refresh_and_sync(&u, &mut s);
        });
    }

    // VirtualKeyboard input
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_kb_key_pressed(move |key| {
            let Some(u) = weak.upgrade() else { return };
            let target = u.get_kb_target();
            match target {
                1 => {
                    let mut q = u.get_search_query().to_string();
                    let enter = apply_virtual_key(&mut q, key.as_str(), false);
                    u.set_search_query(SharedString::from(&q));
                    let mut s = st.borrow_mut();
                    s.search_query = q;
                    refresh_and_sync(&u, &mut s);
                    if enter {
                        u.set_keyboard_open(false);
                    }
                }
                2 => {
                    let mut t = u.get_editor_title().to_string();
                    let enter = apply_virtual_key(&mut t, key.as_str(), false);
                    u.set_editor_title(SharedString::from(&t));
                    let mut s = st.borrow_mut();
                    persist_active_note(&u, &mut s);
                    if enter {
                        u.set_kb_target(3);
                    }
                }
                3 => {
                    let mut body = u.get_editor_content().to_string();
                    apply_virtual_key(&mut body, key.as_str(), true);
                    u.set_editor_content(SharedString::from(&body));
                    let mut s = st.borrow_mut();
                    persist_active_note(&u, &mut s);
                }
                4 => {
                    let mut name = u.get_new_notebook_name().to_string();
                    let enter = apply_virtual_key(&mut name, key.as_str(), false);
                    u.set_new_notebook_name(SharedString::from(&name));
                    if enter {
                        u.set_new_notebook_open(false);
                        u.set_keyboard_open(false);
                        u.invoke_create_notebook(SharedString::from(name));
                    }
                }
                _ => {}
            }
        });
    }

    // Debug state for headless screenshots
    if let Ok(view) = std::env::var("RUSTMA_MARKNOTE_DEBUG_VIEW") {
        let mut s = state.borrow_mut();
        match view.as_str() {
            "editor" => {
                if let Some(first) = s.filtered_notes.first().cloned() {
                    open_note_in_editor(&ui, &mut s, &first);
                }
            }
            "preview" => {
                if let Some(first) = s.filtered_notes.first().cloned() {
                    open_note_in_editor(&ui, &mut s, &first);
                    ui.set_preview_mode(true);
                }
            }
            "notebooks" => {
                ui.set_drawer_open(true);
            }
            _ => {}
        }
    }

    snapshot::arm(&ui, "marknote");
    ui.run().expect("Marknote event loop failed");
    0
}
