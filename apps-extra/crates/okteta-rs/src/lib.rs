// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! RustHex (`rustma-okteta`) — Native Rust + Slint port of KDE Okteta Hex Editor.

mod hex;

use hex::{
    crc32_ieee, expand_tilde, fnv1a_64, inspect_at, load_file, load_recent_files_from,
    parse_hex_byte, parse_offset, recent_files_path, record_recent_file, save_file_atomic,
    save_recent_files_to, HexDocument, SearchMode, MAX_RECENT_FILES,
};
use rustma_extra_common::icons::load_icon;
use rustma_extra_common::theme;
use rustma_extra_common::util::home_dir;
use slint::{ComponentHandle, ModelRc, SharedString, Timer, TimerMode, VecModel};
use std::cell::{Cell, RefCell};
use std::env;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

slint::include_modules!();

const VERSION: &str = env!("CARGO_PKG_VERSION");

struct AppState {
    doc: HexDocument,
    recent_files: Vec<String>,
    recent_path: PathBuf,
}

impl AppState {
    fn new(cli_file: Option<PathBuf>) -> (Self, Option<String>) {
        let recent_path = recent_files_path();
        let mut recent_files = load_recent_files_from(&recent_path);
        let mut warning = None;

        let doc = if let Some(path) = cli_file {
            match load_file(&path) {
                Ok(data) => {
                    record_recent_file(&mut recent_files, &path, MAX_RECENT_FILES);
                    let _ = save_recent_files_to(&recent_path, &recent_files);
                    HexDocument::from_file(path, data)
                }
                Err(err) => {
                    warning = Some(format!("Could not open {}: {err}", path.display()));
                    HexDocument::sample()
                }
            }
        } else {
            HexDocument::sample()
        };

        (
            Self {
                doc,
                recent_files,
                recent_path,
            },
            warning,
        )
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

fn sync_ui(ui: &Main, state: &mut AppState) {
    let doc = &mut state.doc;
    let stats = doc.stats();
    let insp = doc.inspect_selected();

    ui.set_doc_title(SharedString::from(doc.display_title()));
    ui.set_doc_path(SharedString::from(
        doc.path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "Unsaved buffer".to_string()),
    ));
    ui.set_is_dirty(doc.is_dirty());
    ui.set_is_empty(doc.is_empty());
    ui.set_can_undo(doc.can_undo());
    ui.set_can_redo(doc.can_redo());

    let total_rows = stats.total_rows;
    if total_rows == 0 {
        ui.set_page_range_text(SharedString::from("Empty (0 bytes)"));
        ui.set_can_page_up(false);
        ui.set_can_page_down(false);
    } else {
        let start_row = doc.viewport_start_row;
        let end_row = (start_row + doc.visible_rows).min(total_rows);
        ui.set_page_range_text(SharedString::from(format!(
            "Rows {}–{} / {}",
            start_row + 1,
            end_row,
            total_rows
        )));
        ui.set_can_page_up(start_row > 0);
        ui.set_can_page_down(start_row < doc.max_start_row());
    }

    ui.set_sel_offset_hex(SharedString::from(&insp.offset_hex));
    ui.set_sel_offset_dec(SharedString::from(&insp.offset_dec));
    ui.set_byte_hex_input(SharedString::from(
        doc.selected_byte()
            .map(|b| format!("{b:02X}"))
            .unwrap_or_default(),
    ));

    ui.set_insp_uint8(SharedString::from(insp.uint8));
    ui.set_insp_int8(SharedString::from(insp.int8));
    ui.set_insp_binary(SharedString::from(insp.binary));
    ui.set_insp_uint16_le(SharedString::from(insp.uint16_le));
    ui.set_insp_uint16_be(SharedString::from(insp.uint16_be));
    ui.set_insp_int16_le(SharedString::from(insp.int16_le));
    ui.set_insp_uint32_le(SharedString::from(insp.uint32_le));
    ui.set_insp_uint32_be(SharedString::from(insp.uint32_be));
    ui.set_insp_int32_le(SharedString::from(insp.int32_le));
    ui.set_insp_uint64_le(SharedString::from(insp.uint64_le));
    ui.set_insp_float32_le(SharedString::from(insp.float32_le));
    ui.set_insp_ascii(SharedString::from(insp.ascii_char));

    ui.set_stat_size_human(SharedString::from(stats.size_human));
    ui.set_stat_size_bytes(SharedString::from(stats.size_bytes.to_string()));
    ui.set_stat_crc32(SharedString::from(format!("{:08X}", stats.crc32)));
    ui.set_stat_fnv1a64(SharedString::from(format!("{:016X}", stats.fnv1a64)));
    ui.set_stat_modified_count(stats.modified_count as i32);

    let rows: Vec<HexRowItem> = doc
        .visible_rows_data()
        .into_iter()
        .map(|row| {
            let cells: Vec<HexCellItem> = row
                .cells
                .into_iter()
                .map(|c| {
                    let is_zero = c.present && c.hex == "00";
                    HexCellItem {
                        offset: c.offset as i32,
                        hex: SharedString::from(c.hex),
                        ascii: SharedString::from(c.ascii),
                        present: c.present,
                        selected: c.selected,
                        modified: c.modified,
                        matched: c.matched,
                        is_zero,
                    }
                })
                .collect();
            HexRowItem {
                row_index: row.row_index as i32,
                offset_hex: SharedString::from(row.offset_hex),
                alt_row: row.row_index % 2 == 1,
                cells: ModelRc::new(VecModel::from(cells)),
            }
        })
        .collect();
    ui.set_rows(ModelRc::new(VecModel::from(rows)));
}

fn open_path(ui: &Main, state: &mut AppState, path: PathBuf) {
    match load_file(&path) {
        Ok(data) => {
            let bytes_len = data.len();
            state.doc = HexDocument::from_file(path.clone(), data);
            state.record_recent(&path);
            sync_recent_model(ui, state);
            ui.set_search_status(SharedString::default());
            sync_ui(ui, state);
            show_banner(
                ui,
                0,
                format!("Opened {} ({bytes_len} bytes)", path.display()),
            );
        }
        Err(err) => {
            show_banner(ui, 2, format!("Failed to open {}: {err}", path.display()));
        }
    }
}

fn save_to_path(ui: &Main, state: &mut AppState, target: PathBuf) {
    match save_file_atomic(&target, state.doc.data()) {
        Ok(()) => {
            state.doc.path = Some(target.clone());
            state.doc.label = target
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| target.display().to_string());
            state.doc.mark_saved();
            state.record_recent(&target);
            sync_recent_model(ui, state);
            sync_ui(ui, state);
            show_banner(ui, 0, format!("Saved {}", target.display()));
        }
        Err(err) => {
            show_banner(ui, 2, format!("Failed to save {}: {err}", target.display()));
        }
    }
}

fn print_usage() {
    println!("RustHex (rustma-okteta) {VERSION}");
    println!("Usage: rustma-okteta [OPTIONS] [FILE]");
    println!();
    println!("Options:");
    println!("  -h, --help       Show this help message");
    println!("  -v, --version    Show version information");
    println!("      --self-test  Run internal hex engine, search, CRC32, and I/O checks");
}

fn run_self_test() -> Result<(), String> {
    // 1. Checksums
    let crc = crc32_ieee(b"123456789");
    if crc != 0xCBF4_3926 {
        return Err(format!("CRC32 mismatch: got 0x{crc:08X}"));
    }
    let fnv = fnv1a_64(b"foobar");
    if fnv != 0x8594_4171_F739_67E8 {
        return Err(format!("FNV-1a mismatch: got 0x{fnv:016X}"));
    }

    // 2. Sample buffer, search, inspector, editing, undo/redo
    let mut doc = HexDocument::sample();
    if doc.len() != 256 {
        return Err(format!("unexpected sample length: {}", doc.len()));
    }
    let hit = doc.find_next("7f 45 4c 46", SearchMode::Hex, true)?;
    if hit.map(|(off, _)| off) != Some(0) {
        return Err("hex search failed for ELF signature".to_string());
    }
    let ascii_hit = doc.find_next("Okteta", SearchMode::Ascii, true)?;
    if ascii_hit.is_none() {
        return Err("ASCII search failed".to_string());
    }
    let insp = inspect_at(doc.data(), 0);
    if insp.uint8 != "127" || insp.binary != "0111 1111" {
        return Err(format!("inspector decode mismatch: {:?}", insp));
    }

    let orig = doc.data()[0];
    doc.set_byte(0, 0xAA);
    if !doc.is_dirty() || doc.data()[0] != 0xAA {
        return Err("set_byte failed".to_string());
    }
    doc.insert_byte(1, 0x00);
    doc.delete_byte(1);
    doc.undo();
    doc.undo();
    doc.undo();
    if doc.is_dirty() || doc.data()[0] != orig {
        return Err("undo stack did not restore clean state".to_string());
    }
    doc.redo();
    if doc.data()[0] != 0xAA {
        return Err("redo failed".to_string());
    }

    // 3. Atomic save/load & recent files round-trip
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_dir = env::temp_dir().join(format!("rustma-okteta-selftest-{nanos}"));
    let bin_path = tmp_dir.join("check.bin");
    let recent_path = tmp_dir.join("recent.json");

    save_file_atomic(&bin_path, doc.data()).map_err(|e| format!("atomic save failed: {e}"))?;
    let loaded = load_file(&bin_path).map_err(|e| format!("load failed: {e}"))?;
    if loaded != doc.data() {
        let _ = fs::remove_dir_all(&tmp_dir);
        return Err("save/load byte mismatch".to_string());
    }

    let mut recents = Vec::new();
    record_recent_file(&mut recents, &bin_path, MAX_RECENT_FILES);
    save_recent_files_to(&recent_path, &recents)
        .map_err(|e| format!("save recent failed: {e}"))?;
    let reloaded_recents = load_recent_files_from(&recent_path);
    let _ = fs::remove_dir_all(&tmp_dir);

    if reloaded_recents.len() != 1 {
        return Err("recent files round-trip failed".to_string());
    }

    println!(
        "rustma-okteta self-test OK (CRC32, FNV-1a, hex/ASCII search, Data Inspector, undo/redo, atomic I/O)"
    );
    Ok(())
}

pub fn run_with_args(args: &[String]) -> i32 {
    let mut cli_file: Option<PathBuf> = None;

    for arg in args.iter().skip(1) {
        match arg.as_str() {
            "-h" | "--help" => {
                print_usage();
                return 0;
            }
            "-v" | "--version" => {
                println!("RustHex (rustma-okteta) {VERSION}");
                return 0;
            }
            "--self-test" => {
                return match run_self_test() {
                    Ok(()) => 0,
                    Err(e) => {
                        eprintln!("rustma-okteta self-test FAILED: {e}");
                        1
                    }
                };
            }
            other if !other.starts_with('-') => {
                if cli_file.is_none() {
                    cli_file = Some(PathBuf::from(other));
                }
            }
            _ => {}
        }
    }

    rustma_kit::snapshot::install_headless_if_requested();

    let ui = Main::new().expect("failed to initialize RustHex UI");
    let _pal = rustma_extra_common::apply_theme_to_slint!(&ui, Theme);

    // Live theme reload watcher (matches Plasma Mobile theme switches)
    let _theme_timer = {
        let weak = ui.as_weak();
        let last_stamp = Rc::new(Cell::new(theme::theme_stamp()));
        let timer = Timer::default();
        timer.start(TimerMode::Repeated, Duration::from_secs(2), move || {
            let stamp = theme::theme_stamp();
            if stamp != last_stamp.get() {
                last_stamp.set(stamp);
                if let Some(u) = weak.upgrade() {
                    let _ = rustma_extra_common::apply_theme_to_slint!(&u, Theme);
                }
            }
        });
        timer
    };

    // Load Breeze icons
    ui.set_icon_open(load_icon("document-open", 20));
    ui.set_icon_new(load_icon("document-new", 20));
    ui.set_icon_save(load_icon("document-save", 20));
    ui.set_icon_save_as(load_icon("document-save-as", 20));
    ui.set_icon_undo(load_icon("edit-undo", 20));
    ui.set_icon_redo(load_icon("edit-redo", 20));
    ui.set_icon_find(load_icon("edit-find", 20));
    ui.set_icon_goto(load_icon("go-jump", 20));
    ui.set_icon_inspector(load_icon("document-properties", 20));
    ui.set_icon_close(load_icon("window-close", 16));
    ui.set_icon_warning(load_icon("dialog-warning", 18));
    ui.set_icon_top(load_icon("go-top", 18));
    ui.set_icon_up(load_icon("go-up", 18));
    ui.set_icon_down(load_icon("go-down", 18));
    ui.set_icon_bottom(load_icon("go-bottom", 18));

    let (initial_state, startup_warning) = AppState::new(cli_file);
    let state = Rc::new(RefCell::new(initial_state));

    {
        let mut s = state.borrow_mut();
        sync_recent_model(&ui, &s);
        sync_ui(&ui, &mut s);
    }

    if let Some(msg) = startup_warning {
        show_banner(&ui, 1, msg);
    }

    // Select byte cell
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_select_byte(move |off| {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            s.doc.select_offset(off.max(0) as usize);
            sync_ui(&u, &mut s);
        });
    }

    // Keyboard cursor navigation
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_move_cursor(move |delta| {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            s.doc.move_cursor(delta as isize);
            sync_ui(&u, &mut s);
        });
    }

    // Paged viewport navigation
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_page_up(move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            s.doc.page_up();
            sync_ui(&u, &mut s);
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_page_down(move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            s.doc.page_down();
            sync_ui(&u, &mut s);
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_go_top(move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            s.doc.go_top();
            sync_ui(&u, &mut s);
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_go_bottom(move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            s.doc.go_bottom();
            sync_ui(&u, &mut s);
        });
    }

    // Byte Editing: Set / +1 / -1 / Ins / Del
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_apply_byte_hex(move |raw| {
            let Some(u) = weak.upgrade() else { return };
            match parse_hex_byte(&raw) {
                Ok(val) => {
                    let mut s = st.borrow_mut();
                    let off = s.doc.selected_offset;
                    if s.doc.set_byte(off, val) {
                        sync_ui(&u, &mut s);
                    }
                }
                Err(err) => {
                    show_banner(&u, 1, err);
                }
            }
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_inc_byte(move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            let off = s.doc.selected_offset;
            if s.doc.increment_byte(off) {
                sync_ui(&u, &mut s);
            }
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_dec_byte(move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            let off = s.doc.selected_offset;
            if s.doc.decrement_byte(off) {
                sync_ui(&u, &mut s);
            }
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_insert_byte(move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            let off = s.doc.selected_offset;
            s.doc.insert_byte(off, 0x00);
            sync_ui(&u, &mut s);
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_delete_byte(move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            let off = s.doc.selected_offset;
            if s.doc.delete_byte(off) {
                sync_ui(&u, &mut s);
            }
        });
    }

    // Undo / Redo
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_undo(move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            if s.doc.undo().is_some() {
                sync_ui(&u, &mut s);
            }
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_redo(move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            if s.doc.redo().is_some() {
                sync_ui(&u, &mut s);
            }
        });
    }

    // Search Next / Prev
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_find_next(move || {
            let Some(u) = weak.upgrade() else { return };
            let query = u.get_search_query().to_string();
            let mode = if u.get_search_hex_mode() {
                SearchMode::Hex
            } else {
                SearchMode::Ascii
            };
            let cs = u.get_search_case_sensitive();
            let mut s = st.borrow_mut();
            match s.doc.find_next(&query, mode, cs) {
                Ok(Some((pos, wrapped))) => {
                    u.set_search_status(SharedString::from(if wrapped {
                        format!("Found at 0x{pos:08X} (wrapped)")
                    } else {
                        format!("Found at 0x{pos:08X}")
                    }));
                    sync_ui(&u, &mut s);
                }
                Ok(None) => {
                    u.set_search_status(SharedString::from("No matches"));
                    sync_ui(&u, &mut s);
                }
                Err(err) => {
                    u.set_search_status(SharedString::from(err));
                }
            }
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_find_prev(move || {
            let Some(u) = weak.upgrade() else { return };
            let query = u.get_search_query().to_string();
            let mode = if u.get_search_hex_mode() {
                SearchMode::Hex
            } else {
                SearchMode::Ascii
            };
            let cs = u.get_search_case_sensitive();
            let mut s = st.borrow_mut();
            match s.doc.find_prev(&query, mode, cs) {
                Ok(Some((pos, wrapped))) => {
                    u.set_search_status(SharedString::from(if wrapped {
                        format!("Found at 0x{pos:08X} (wrapped)")
                    } else {
                        format!("Found at 0x{pos:08X}")
                    }));
                    sync_ui(&u, &mut s);
                }
                Ok(None) => {
                    u.set_search_status(SharedString::from("No matches"));
                    sync_ui(&u, &mut s);
                }
                Err(err) => {
                    u.set_search_status(SharedString::from(err));
                }
            }
        });
    }

    // Go-to-Offset
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_jump_to_offset(move |raw| {
            let Some(u) = weak.upgrade() else { return };
            match parse_offset(&raw) {
                Ok(off) => {
                    let mut s = st.borrow_mut();
                    match s.doc.jump_to_offset(off) {
                        Ok(target) => {
                            u.set_goto_open(false);
                            sync_ui(&u, &mut s);
                            show_banner(&u, 0, format!("Jumped to 0x{target:08X} ({target})"));
                        }
                        Err(err) => show_banner(&u, 1, err),
                    }
                }
                Err(err) => show_banner(&u, 1, err),
            }
        });
    }

    // New blank buffer
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_new_buffer(move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            s.doc = HexDocument::new_blank();
            u.set_search_status(SharedString::default());
            sync_ui(&u, &mut s);
            show_banner(&u, 0, "Created new 64-byte buffer");
        });
    }

    // Load sample buffer
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_open_sample_buffer(move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            s.doc = HexDocument::sample();
            u.set_search_status(SharedString::default());
            sync_ui(&u, &mut s);
            show_banner(&u, 0, "Loaded built-in sample binary buffer");
        });
    }

    // Open dialog & Recent files
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_request_open_dialog(move || {
            let Some(u) = weak.upgrade() else { return };
            let default_dir = st
                .borrow()
                .doc
                .path
                .as_ref()
                .and_then(|p| p.parent())
                .map(|p| format!("{}/", p.display()))
                .unwrap_or_else(|| format!("{}/", home_dir().display()));
            u.set_dialog_path_input(SharedString::from(default_dir));
            u.set_dialog_mode(1);
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_confirm_open_path(move |raw| {
            let Some(u) = weak.upgrade() else { return };
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return;
            }
            let path = expand_tilde(trimmed);
            u.set_dialog_mode(0);
            let mut s = st.borrow_mut();
            open_path(&u, &mut s, path);
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_open_recent_file(move |raw| {
            let Some(u) = weak.upgrade() else { return };
            u.set_dialog_mode(0);
            let mut s = st.borrow_mut();
            open_path(&u, &mut s, PathBuf::from(raw.as_str()));
        });
    }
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

    // Save & Save As
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_save_document(move || {
            let Some(u) = weak.upgrade() else { return };
            let existing = st.borrow().doc.path.clone();
            if let Some(path) = existing {
                let mut s = st.borrow_mut();
                save_to_path(&u, &mut s, path);
            } else {
                let suggested = home_dir().join("untitled.bin");
                u.set_dialog_path_input(SharedString::from(suggested.display().to_string()));
                u.set_dialog_mode(2);
            }
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_request_save_as(move || {
            let Some(u) = weak.upgrade() else { return };
            let suggested = st
                .borrow()
                .doc
                .path
                .clone()
                .unwrap_or_else(|| home_dir().join("untitled.bin"));
            u.set_dialog_path_input(SharedString::from(suggested.display().to_string()));
            u.set_dialog_mode(2);
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_confirm_save_as(move |raw| {
            let Some(u) = weak.upgrade() else { return };
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return;
            }
            let path = expand_tilde(trimmed);
            u.set_dialog_mode(0);
            let mut s = st.borrow_mut();
            save_to_path(&u, &mut s, path);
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

    rustma_kit::snapshot::arm(&ui, "okteta");
    ui.run().expect("RustHex event loop failed");
    0
}
