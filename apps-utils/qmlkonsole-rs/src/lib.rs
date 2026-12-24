// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

mod pty;
mod themes;
mod vt100;

use pty::PtySession;
use rustma_utils_common::{icons, snapshot};
use slint::{ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::time::{Duration, Instant};
use themes::{TerminalColorScheme, TerminalSettings};
use vt100::Vt100Screen;

slint::include_modules!();

struct TerminalTab {
    id: i32,
    fallback_name: String,
    pty: PtySession,
    screen: Vt100Screen,
}

impl TerminalTab {
    fn display_name(&self) -> String {
        if self.screen.title.trim().is_empty() {
            self.fallback_name.clone()
        } else {
            self.screen.title.clone()
        }
    }
}

struct AppState {
    tabs: Vec<TerminalTab>,
    active_idx: usize,
    next_tab_id: i32,
    cols: u16,
    rows: u16,
    viewport_w: f32,
    viewport_h: f32,
    settings: TerminalSettings,
    scheme: TerminalColorScheme,
    saved_commands: Vec<String>,
    clipboard_fallback: String,
    toast_until: Option<Instant>,
    dirty: bool,
}

fn calc_grid(viewport_w: f32, viewport_h: f32, font_size: i32) -> (u16, u16, f32) {
    let fs = font_size.clamp(9, 24) as f32;
    let char_w = (fs * 0.605).max(5.5);
    let line_h = (fs * 1.35).round().max(13.0);
    let usable_w = (viewport_w - 18.0).max(80.0);
    let usable_h = (viewport_h - 10.0).max(40.0);
    let cols = (usable_w / char_w).floor().clamp(20.0, 240.0) as u16;
    let rows = (usable_h / line_h).floor().clamp(4.0, 100.0) as u16;
    (cols, rows, line_h)
}

fn build_terminal_rows(screen: &Vt100Screen, scheme: &TerminalColorScheme) -> ModelRc<TermRow> {
    let mut rows_vec = Vec::with_capacity(screen.rows);
    let show_cursor = screen.cursor_visible && screen.scroll_offset == 0;
    let default_bg = scheme.bg;

    for r in 0..screen.rows {
        let cells = screen.viewport_row(r);
        let mut spans: Vec<TermSpan> = Vec::new();
        let mut cur_text = String::new();
        let mut cur_key: Option<(themes::Rgb, themes::Rgb, bool, bool, bool)> = None;

        // Trim trailing default-bg spaces unless cursor is on/after them
        let cursor_on_row = show_cursor && r == screen.cursor_row;
        let mut last_non_blank = 0usize;
        for (c, cell) in cells.iter().enumerate() {
            let is_cur = cursor_on_row && c == screen.cursor_col;
            let (_, bg) = cell.attr.resolve_colors(scheme);
            if cell.ch != ' ' || bg.0 != default_bg.0 || bg.1 != default_bg.1 || bg.2 != default_bg.2 || is_cur {
                last_non_blank = c + 1;
            }
        }
        let end_col = last_non_blank.min(cells.len());

        for (c, cell) in cells.iter().enumerate().take(end_col) {
            let is_cur = cursor_on_row && c == screen.cursor_col;
            let (fg, bg, has_bg, bold, underline) = if is_cur {
                (scheme.cursor_fg, scheme.cursor_bg, true, false, false)
            } else {
                let (fg, bg) = cell.attr.resolve_colors(scheme);
                let has_bg = bg.0 != default_bg.0 || bg.1 != default_bg.1 || bg.2 != default_bg.2;
                (fg, bg, has_bg, cell.attr.bold, cell.attr.underline)
            };
            let key = (fg, bg, has_bg, bold, underline);
            if cur_key == Some(key) && !is_cur {
                cur_text.push(cell.ch);
            } else {
                if let Some((k_fg, k_bg, k_has_bg, k_bold, k_ul)) = cur_key {
                    spans.push(TermSpan {
                        text: cur_text.clone().into(),
                        fg: k_fg.to_slint(),
                        bg: k_bg.to_slint(),
                        has_bg: k_has_bg,
                        bold: k_bold,
                        underline: k_ul,
                    });
                    cur_text.clear();
                }
                cur_text.push(cell.ch);
                if is_cur {
                    // Flush cursor as its own 1-char span immediately
                    spans.push(TermSpan {
                        text: cur_text.clone().into(),
                        fg: fg.to_slint(),
                        bg: bg.to_slint(),
                        has_bg,
                        bold,
                        underline,
                    });
                    cur_text.clear();
                    cur_key = None;
                } else {
                    cur_key = Some(key);
                }
            }
        }

        if let Some((k_fg, k_bg, k_has_bg, k_bold, k_ul)) = cur_key {
            if !cur_text.is_empty() {
                spans.push(TermSpan {
                    text: cur_text.into(),
                    fg: k_fg.to_slint(),
                    bg: k_bg.to_slint(),
                    has_bg: k_has_bg,
                    bold: k_bold,
                    underline: k_ul,
                });
            }
        }

        rows_vec.push(TermRow {
            spans: ModelRc::new(VecModel::from(spans)),
        });
    }

    ModelRc::new(VecModel::from(rows_vec))
}

fn sync_tabs_ui(ui: &MainWindow, state: &AppState) {
    let items: Vec<TabInfo> = state
        .tabs
        .iter()
        .enumerate()
        .map(|(i, t)| TabInfo {
            id: t.id,
            name: t.display_name().into(),
            active: i == state.active_idx,
        })
        .collect();
    let active_name = state
        .tabs
        .get(state.active_idx)
        .map(|t| t.display_name())
        .unwrap_or_else(|| "Shell".to_string());
    ui.set_active_tab_name(active_name.into());
    ui.set_tabs(ModelRc::new(VecModel::from(items)));
}

fn sync_settings_ui(ui: &MainWindow, state: &AppState) {
    let (_, _, line_h) = calc_grid(state.viewport_w, state.viewport_h, state.settings.font_size);
    ui.set_term_bg(state.scheme.bg.to_slint());
    ui.set_term_fg(state.scheme.fg.to_slint());
    ui.set_selected_scheme(state.settings.color_scheme.clone().into());
    ui.set_term_font_family(state.settings.font_family.clone().into());
    ui.set_term_font_size(state.settings.font_size as f32);
    ui.set_settings_font_size(state.settings.font_size);
    ui.set_line_height(line_h);
    ui.set_show_modifier_bar(state.settings.force_modifier_buttons);
}

fn sync_saved_commands_ui(ui: &MainWindow, state: &AppState) {
    let cmds: Vec<SharedString> = state.saved_commands.iter().cloned().map(Into::into).collect();
    ui.set_saved_commands(ModelRc::new(VecModel::from(cmds)));
}

fn sync_terminal_viewport(ui: &MainWindow, state: &AppState) {
    let Some(tab) = state.tabs.get(state.active_idx) else {
        return;
    };
    ui.set_terminal_rows(build_terminal_rows(&tab.screen, &state.scheme));
    let sb = tab.screen.scrollback_len();
    let total = sb + tab.screen.rows;
    let size = (tab.screen.rows as f32 / total.max(1) as f32).clamp(0.05, 1.0);
    let top_line = sb.saturating_sub(tab.screen.scroll_offset);
    let pos = if total > tab.screen.rows {
        (top_line as f32 / total as f32).clamp(0.0, 1.0 - size)
    } else {
        0.0
    };
    ui.set_scrollbar_size(size);
    ui.set_scrollbar_pos(pos);
    ui.set_scrolled_up(tab.screen.scroll_offset > 0);
}

fn show_toast(ui: &MainWindow, state: &mut AppState, msg: &str) {
    ui.set_status_toast(msg.into());
    state.toast_until = Some(Instant::now() + Duration::from_millis(1800));
}

fn spawn_new_tab(state: &mut AppState) -> Result<(), String> {
    let id = state.next_tab_id;
    state.next_tab_id += 1;
    let pty = PtySession::spawn(state.cols, state.rows, None).map_err(|e| e.to_string())?;
    let screen = Vt100Screen::new(state.cols as usize, state.rows as usize);
    state.tabs.push(TerminalTab {
        id,
        fallback_name: format!("Shell {id}"),
        pty,
        screen,
    });
    state.active_idx = state.tabs.len() - 1;
    state.dirty = true;
    Ok(())
}

fn send_to_active_pty(state: &mut AppState, bytes: &[u8]) {
    if let Some(tab) = state.tabs.get_mut(state.active_idx) {
        tab.screen.scroll_to_bottom();
        tab.pty.write_bytes(bytes);
        state.dirty = true;
    }
}

fn apply_modifiers_and_send(
    ui: &MainWindow,
    state: &mut AppState,
    text: &str,
    ctrl: bool,
    alt: bool,
) {
    let use_ctrl = ctrl || ui.get_ctrl_sticky();
    let use_alt = alt || ui.get_alt_sticky();
    if ui.get_ctrl_sticky() {
        ui.set_ctrl_sticky(false);
    }
    if ui.get_alt_sticky() {
        ui.set_alt_sticky(false);
    }

    if use_ctrl {
        if let Some(ch) = text.chars().next() {
            let b = ch.to_ascii_lowercase() as u8;
            let ctrl_byte = match b {
                b'a'..=b'z' => Some(b - b'a' + 1),
                b'@' | b' ' => Some(0),
                b'[' => Some(27),
                b'\\' => Some(28),
                b']' => Some(29),
                b'^' => Some(30),
                b'_' => Some(31),
                _ => None,
            };
            if let Some(cb) = ctrl_byte {
                send_to_active_pty(state, &[cb]);
                return;
            }
        }
    }

    if use_alt {
        let mut buf = vec![0x1b];
        buf.extend_from_slice(text.as_bytes());
        send_to_active_pty(state, &buf);
        return;
    }

    send_to_active_pty(state, text.as_bytes());
}

fn copy_to_system_clipboard(text: &str) {
    for (cmd, args) in [
        ("wl-copy", &[][..]),
        ("xclip", &["-selection", "clipboard"][..]),
        ("xsel", &["--clipboard", "--input"][..]),
    ] {
        if let Ok(mut child) = Command::new(cmd)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            if let Some(mut stdin) = child.stdin.take() {
                use std::io::Write;
                let _ = stdin.write_all(text.as_bytes());
            }
            let _ = child.wait();
            return;
        }
    }
}

fn paste_from_system_clipboard() -> Option<String> {
    for (cmd, args) in [
        ("wl-paste", &["--no-newline"][..]),
        ("xclip", &["-selection", "clipboard", "-o"][..]),
        ("xsel", &["--clipboard", "--output"][..]),
    ] {
        if let Ok(out) = Command::new(cmd).args(args).output() {
            if out.status.success() {
                if let Ok(s) = String::from_utf8(out.stdout) {
                    if !s.is_empty() {
                        return Some(s);
                    }
                }
            }
        }
    }
    None
}

pub fn run_with_args(_args: &[String]) -> i32 {
    snapshot::install_headless_if_requested();

    let ui = MainWindow::new().expect("failed to create MainWindow");

    ui.set_icon_add(icons::breeze_icon("list-add", 60));
    ui.set_icon_down(icons::breeze_icon("go-down", 48));
    ui.set_icon_scripts(icons::breeze_icon("dialog-scripts", 60));
    ui.set_icon_scripts_lg(icons::breeze_icon("dialog-scripts", 128));
    ui.set_icon_overflow(icons::breeze_icon("overflow-menu", 60));
    ui.set_icon_settings(icons::breeze_icon("settings-configure", 60));
    ui.set_icon_close(icons::breeze_icon("window-close", 54));
    ui.set_icon_delete(icons::breeze_icon("edit-delete", 54));
    ui.set_icon_copy(icons::breeze_icon("edit-copy", 54));
    ui.set_icon_paste(icons::breeze_icon("edit-paste", 54));
    ui.set_icon_kb_show(icons::breeze_icon("input-keyboard-virtual-show", 60));
    ui.set_icon_kb_hide(icons::breeze_icon("input-keyboard-virtual-hide", 60));
    ui.set_icon_back(icons::breeze_icon("go-previous", 60));

    let settings = themes::load_settings();
    let scheme = themes::scheme_by_name(&settings.color_scheme);
    let saved_commands = themes::load_saved_commands();

    let init_w = std::env::var("PLASMA_MOBILE_WIDTH")
        .ok()
        .and_then(|v| v.parse::<f32>().ok())
        .unwrap_or(360.0);
    let init_h = std::env::var("PLASMA_MOBILE_HEIGHT")
        .ok()
        .and_then(|v| v.parse::<f32>().ok())
        .unwrap_or(720.0);
    let show_kb = std::env::var_os("RUSTMA_QMLKONSOLE_KEYBOARD").is_some();
    let viewport_h = init_h - 48.0 - 44.0 - if show_kb { 236.0 } else { 0.0 };
    let (cols, rows, _) = calc_grid(init_w, viewport_h, settings.font_size);

    let mut initial_state = AppState {
        tabs: Vec::new(),
        active_idx: 0,
        next_tab_id: 1,
        cols,
        rows,
        viewport_w: init_w,
        viewport_h,
        settings,
        scheme,
        saved_commands,
        clipboard_fallback: String::new(),
        toast_until: None,
        dirty: true,
    };

    if let Err(err) = spawn_new_tab(&mut initial_state) {
        eprintln!("Failed to spawn initial PTY: {err}");
    }

    // Optional env hooks for headless visual verification
    if show_kb {
        ui.set_keyboard_visible(true);
    }
    if std::env::var_os("RUSTMA_QMLKONSOLE_SAVED_COMMANDS").is_some() {
        ui.set_saved_commands_open(true);
    }
    if std::env::var_os("RUSTMA_QMLKONSOLE_SETTINGS").is_some() {
        ui.set_settings_open(true);
    }
    if let Ok(cmd) = std::env::var("RUSTMA_QMLKONSOLE_RUN") {
        let mut line = cmd;
        if !line.ends_with('\n') {
            line.push('\n');
        }
        send_to_active_pty(&mut initial_state, line.as_bytes());
    }

    sync_settings_ui(&ui, &initial_state);
    sync_tabs_ui(&ui, &initial_state);
    sync_saved_commands_ui(&ui, &initial_state);
    sync_terminal_viewport(&ui, &initial_state);

    let state = Rc::new(RefCell::new(initial_state));

    // Resize callback
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_viewport_resized(move |w, h| {
            let mut s = st.borrow_mut();
            if w < 40.0 || h < 40.0 {
                return;
            }
            s.viewport_w = w;
            s.viewport_h = h;
            let (cols, rows, line_h) = calc_grid(w, h, s.settings.font_size);
            if cols != s.cols || rows != s.rows {
                s.cols = cols;
                s.rows = rows;
                for tab in &mut s.tabs {
                    tab.screen.resize(cols as usize, rows as usize);
                    tab.pty.resize(cols, rows);
                }
                s.dirty = true;
                if let Some(ui) = weak.upgrade() {
                    ui.set_line_height(line_h);
                    sync_terminal_viewport(&ui, &s);
                }
            }
        });
    }

    // Tab management
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_new_tab(move || {
            let mut s = st.borrow_mut();
            if let Ok(()) = spawn_new_tab(&mut s) {
                if let Some(ui) = weak.upgrade() {
                    sync_tabs_ui(&ui, &s);
                    sync_terminal_viewport(&ui, &s);
                }
            }
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_switch_tab(move |idx| {
            let mut s = st.borrow_mut();
            let i = idx as usize;
            if i < s.tabs.len() {
                s.active_idx = i;
                s.dirty = true;
                if let Some(ui) = weak.upgrade() {
                    sync_tabs_ui(&ui, &s);
                    sync_terminal_viewport(&ui, &s);
                }
            }
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_close_tab(move |idx| {
            let mut s = st.borrow_mut();
            let i = idx as usize;
            if i >= s.tabs.len() {
                return;
            }
            s.tabs.remove(i);
            if s.tabs.is_empty() {
                let _ = spawn_new_tab(&mut s);
            } else if s.active_idx >= s.tabs.len() {
                s.active_idx = s.tabs.len() - 1;
            }
            s.dirty = true;
            if let Some(ui) = weak.upgrade() {
                sync_tabs_ui(&ui, &s);
                sync_terminal_viewport(&ui, &s);
            }
        });
    }

    // VirtualKeyboard input -> live PTY
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_send_virtual_key(move |k: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            match k.as_str() {
                "backspace" => send_to_active_pty(&mut s, &[0x7f]),
                "enter" => send_to_active_pty(&mut s, b"\r"),
                "space" => apply_modifiers_and_send(&ui, &mut s, " ", false, false),
                "lang" => {}
                other => apply_modifiers_and_send(&ui, &mut s, other, false, false),
            }
        });
    }

    // TerminalKeyToolBar extra keys -> live PTY
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_send_extra_key(move |key: SharedString| {
            let Some(ui) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            let app_cursor = s
                .tabs
                .get(s.active_idx)
                .map(|t| t.screen.app_cursor_keys)
                .unwrap_or(false);
            let bytes: Option<&[u8]> = match key.as_str() {
                "Esc" => Some(b"\x1b"),
                "Tab" => Some(b"\t"),
                "Up" => Some(if app_cursor { b"\x1bOA" } else { b"\x1b[A" }),
                "Down" => Some(if app_cursor { b"\x1bOB" } else { b"\x1b[B" }),
                "Right" => Some(if app_cursor { b"\x1bOC" } else { b"\x1b[C" }),
                "Left" => Some(if app_cursor { b"\x1bOD" } else { b"\x1b[D" }),
                _ => None,
            };
            if let Some(b) = bytes {
                send_to_active_pty(&mut s, b);
            } else {
                apply_modifiers_and_send(&ui, &mut s, key.as_str(), false, false);
            }
        });
    }

    // Physical desktop keyboard -> live PTY
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_send_physical_key(move |text: SharedString, ctrl, alt, _shift| {
            let Some(ui) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            let app_cursor = s
                .tabs
                .get(s.active_idx)
                .map(|t| t.screen.app_cursor_keys)
                .unwrap_or(false);
            let t = text.as_str();
            if t.is_empty() {
                return;
            }
            // Slint encodes special keys as Private Use Area Unicode codepoints
            if let Some(ch) = t.chars().next() {
                let special: Option<&[u8]> = match ch {
                    '\u{0008}' => Some(&[0x7f]), // Backspace
                    '\u{0009}' => Some(b"\t"),
                    '\u{000a}' | '\u{000d}' => Some(b"\r"),
                    '\u{001b}' => Some(b"\x1b"),
                    '\u{007f}' => Some(b"\x1b[3~"), // Delete
                    '\u{f700}' => Some(if app_cursor { b"\x1bOA" } else { b"\x1b[A" }), // Up
                    '\u{f701}' => Some(if app_cursor { b"\x1bOB" } else { b"\x1b[B" }), // Down
                    '\u{f702}' => Some(if app_cursor { b"\x1bOD" } else { b"\x1b[D" }), // Left
                    '\u{f703}' => Some(if app_cursor { b"\x1bOC" } else { b"\x1b[C" }), // Right
                    '\u{f729}' => Some(b"\x1b[H"),   // Home
                    '\u{f72b}' => Some(b"\x1b[F"),   // End
                    '\u{f72c}' => Some(b"\x1b[5~"),  // PageUp
                    '\u{f72d}' => Some(b"\x1b[6~"),  // PageDown
                    _ => None,
                };
                if let Some(bytes) = special {
                    send_to_active_pty(&mut s, bytes);
                    return;
                }
            }
            apply_modifiers_and_send(&ui, &mut s, t, ctrl, alt);
        });
    }

    // Overflow Ctrl+<key> quick actions
    {
        let st = state.clone();
        ui.on_send_ctrl_char(move |ch: SharedString| {
            let mut s = st.borrow_mut();
            if let Some(c) = ch.chars().next() {
                let b = c.to_ascii_lowercase() as u8;
                if (b'a'..=b'z').contains(&b) {
                    send_to_active_pty(&mut s, &[b - b'a' + 1]);
                }
            }
        });
    }

    // Copy & Paste
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_copy_screen(move || {
            let mut s = st.borrow_mut();
            if let Some(tab) = s.tabs.get(s.active_idx) {
                let text = tab.screen.visible_text();
                s.clipboard_fallback = text.clone();
                copy_to_system_clipboard(&text);
                if let Some(ui) = weak.upgrade() {
                    show_toast(&ui, &mut s, "Copied terminal output");
                }
            }
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_paste_clipboard(move || {
            let mut s = st.borrow_mut();
            let text = paste_from_system_clipboard().unwrap_or_else(|| s.clipboard_fallback.clone());
            if !text.is_empty() {
                let bracketed = s
                    .tabs
                    .get(s.active_idx)
                    .map(|t| t.screen.bracketed_paste)
                    .unwrap_or(false);
                if bracketed {
                    let mut payload = Vec::with_capacity(text.len() + 12);
                    payload.extend_from_slice(b"\x1b[200~");
                    payload.extend_from_slice(text.as_bytes());
                    payload.extend_from_slice(b"\x1b[201~");
                    send_to_active_pty(&mut s, &payload);
                } else {
                    send_to_active_pty(&mut s, text.as_bytes());
                }
                if let Some(ui) = weak.upgrade() {
                    show_toast(&ui, &mut s, "Pasted from clipboard");
                }
            }
        });
    }

    // Scrollback
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_scroll_lines(move |delta| {
            let mut s = st.borrow_mut();
            let idx = s.active_idx;
            if let Some(tab) = s.tabs.get_mut(idx) {
                tab.screen.scroll_by(delta as isize);
                if let Some(ui) = weak.upgrade() {
                    sync_terminal_viewport(&ui, &s);
                }
            }
        });
    }

    // Saved commands callbacks
    {
        let st = state.clone();
        ui.on_run_saved_command(move |cmd: SharedString| {
            let mut s = st.borrow_mut();
            let mut payload = cmd.to_string();
            payload.push('\r');
            send_to_active_pty(&mut s, payload.as_bytes());
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_add_saved_command(move |cmd: SharedString| {
            let trimmed = cmd.trim().to_string();
            if trimmed.is_empty() {
                return;
            }
            let mut s = st.borrow_mut();
            if !s.saved_commands.contains(&trimmed) {
                s.saved_commands.insert(0, trimmed);
                themes::save_saved_commands(&s.saved_commands);
                if let Some(ui) = weak.upgrade() {
                    sync_saved_commands_ui(&ui, &s);
                }
            }
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_delete_saved_command(move |idx| {
            let mut s = st.borrow_mut();
            let i = idx as usize;
            if i < s.saved_commands.len() {
                s.saved_commands.remove(i);
                themes::save_saved_commands(&s.saved_commands);
                if let Some(ui) = weak.upgrade() {
                    sync_saved_commands_ui(&ui, &s);
                }
            }
        });
    }

    // Settings callbacks
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_set_color_scheme(move |name: SharedString| {
            let mut s = st.borrow_mut();
            s.settings.color_scheme = name.to_string();
            s.scheme = themes::scheme_by_name(&s.settings.color_scheme);
            themes::save_settings(&s.settings);
            if let Some(ui) = weak.upgrade() {
                sync_settings_ui(&ui, &s);
                sync_terminal_viewport(&ui, &s);
            }
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_set_font_family(move |family: SharedString| {
            let mut s = st.borrow_mut();
            s.settings.font_family = family.to_string();
            themes::save_settings(&s.settings);
            if let Some(ui) = weak.upgrade() {
                sync_settings_ui(&ui, &s);
                sync_terminal_viewport(&ui, &s);
            }
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_set_font_size(move |sz| {
            let mut s = st.borrow_mut();
            let clamped = sz.clamp(9, 24);
            s.settings.font_size = clamped;
            themes::save_settings(&s.settings);
            let (cols, rows, _) = calc_grid(s.viewport_w, s.viewport_h, clamped);
            s.cols = cols;
            s.rows = rows;
            for tab in &mut s.tabs {
                tab.screen.resize(cols as usize, rows as usize);
                tab.pty.resize(cols, rows);
            }
            if let Some(ui) = weak.upgrade() {
                sync_settings_ui(&ui, &s);
                sync_terminal_viewport(&ui, &s);
            }
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_toggle_modifier_bar(move || {
            let mut s = st.borrow_mut();
            s.settings.force_modifier_buttons = !s.settings.force_modifier_buttons;
            themes::save_settings(&s.settings);
            if let Some(ui) = weak.upgrade() {
                sync_settings_ui(&ui, &s);
            }
        });
    }

    // 16ms PTY drain & repaint timer
    let pty_timer = slint::Timer::default();
    {
        let st = state.clone();
        let weak = ui.as_weak();
        pty_timer.start(slint::TimerMode::Repeated, Duration::from_millis(16), move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();

            let mut any_output = false;
            let mut title_changed = false;
            let mut exited_indices = Vec::new();

            for (i, tab) in s.tabs.iter_mut().enumerate() {
                let prev_title = tab.screen.title.clone();
                let (bytes, exited) = tab.pty.drain();
                if !bytes.is_empty() {
                    tab.screen.process_bytes(&bytes);
                    any_output = true;
                    if tab.screen.title != prev_title {
                        title_changed = true;
                    }
                }
                if exited && tab.pty.is_exited() {
                    exited_indices.push(i);
                }
            }

            if !exited_indices.is_empty() {
                for &idx in exited_indices.iter().rev() {
                    if s.tabs.len() > 1 {
                        s.tabs.remove(idx);
                        if s.active_idx >= s.tabs.len() {
                            s.active_idx = s.tabs.len() - 1;
                        }
                        title_changed = true;
                        any_output = true;
                    } else if let Some(tab) = s.tabs.get_mut(0) {
                        tab.screen.process_bytes(b"\r\n[Process exited]\r\n");
                        any_output = true;
                    }
                }
            }

            if title_changed {
                sync_tabs_ui(&ui, &s);
            }
            if any_output || s.dirty {
                s.dirty = false;
                sync_terminal_viewport(&ui, &s);
            }

            if let Some(until) = s.toast_until {
                if Instant::now() >= until {
                    s.toast_until = None;
                    ui.set_status_toast("".into());
                }
            }
        });
    }

    let snap_tag = std::env::var("RUSTMA_SNAPSHOT_TAG").unwrap_or_else(|_| "qmlkonsole".to_string());
    snapshot::arm(&ui, &snap_tag);

    ui.run().expect("qmlkonsole-rs event loop failed");
    0
}
