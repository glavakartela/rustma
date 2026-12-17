// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2015 Marco Martin <mart@kde.org>
// SPDX-FileCopyrightText: 2018 Bhushan Shah <bshah@kde.org>
// SPDX-FileCopyrightText: 2021 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Rust port of `components/mobileshell/shellutil.cpp`.
//!
// BLOCKED(port): Slint does not expose the source's QQuickItem stacking, QWindow input mask/flags, or LayerShellQt window-layer APIs. This Rust module preserves their state semantics but cannot apply them to a native Slint window without a corresponding Slint/platform API.

use crate::components_mobileshell_components_darkmodecontrol::{ConfigWatcher, SharedConfig};
use std::env;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

const FORMAT24H: &str = "HH:mm:ss";
const LOCALE_GROUP: &str = "Locale";
const TIME_FORMAT_ENTRY: &str = "TimeFormat";

/// A lightweight representation of a Quick item used by the stacking helpers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StackItem {
    /// Item identity, unique within its parent's children.
    pub id: u64,
    /// Identity of the parent item. Items without a parent share `None`.
    pub parent_id: Option<u64>,
    /// Relative stacking order; lower values are behind higher values.
    pub stacking_order: i64,
}

/// Integer rectangle corresponding to the QRect accepted by `setInputRegion`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InputRegion {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// Window properties managed by the source shell utility.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowState {
    /// Qt's `WindowTransparentForInput` flag state.
    pub input_transparent: bool,
    /// The input mask; `None` represents an empty QRect/full-window reset.
    pub input_region: Option<InputRegion>,
    /// LayerShellQt layer represented as its caller-provided raw value.
    pub layer: Option<i32>,
}

/// Miscellaneous utility functions used by the mobile shell.
pub struct ShellUtil {
    locale_config: SharedConfig,
    locale_watcher: Option<ConfigWatcher>,
    locale_changed_handlers: Vec<Box<dyn FnMut() + Send + 'static>>,
}

impl Default for ShellUtil {
    fn default() -> Self {
        Self::new()
    }
}

impl ShellUtil {
    /// Creates the shell utility and opens the shared `kdeglobals` config.
    pub fn new() -> Self {
        Self {
            locale_config: SharedConfig::open_config("kdeglobals"),
            locale_watcher: None,
            locale_changed_handlers: Vec::new(),
        }
    }

    /// Registers a handler for locale configuration changes.
    pub fn on_is_system_24_hour_format_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.locale_changed_handlers.push(Box::new(handler));
    }

    /// Change stacking order so `item1` is behind `item2`.
    ///
    /// The items are identified in `siblings`, which contains the relevant
    /// parent's child items. Null, missing, identical, or differently-parented
    /// items are ignored just as in the QQuickItem implementation.
    pub fn stack_item_before(siblings: &mut [StackItem], item1: Option<u64>, item2: Option<u64>) {
        Self::reorder_siblings(siblings, item1, item2, false);
    }

    /// Change stacking order so `item1` is in front of `item2`.
    pub fn stack_item_after(siblings: &mut [StackItem], item1: Option<u64>, item2: Option<u64>) {
        Self::reorder_siblings(siblings, item1, item2, true);
    }

    fn reorder_siblings(
        siblings: &mut [StackItem],
        item1: Option<u64>,
        item2: Option<u64>,
        after: bool,
    ) {
        let (Some(item1), Some(item2)) = (item1, item2) else {
            return;
        };
        if item1 == item2 {
            return;
        }
        let Some(first) = siblings.iter().find(|item| item.id == item1) else {
            return;
        };
        let Some(second) = siblings.iter().find(|item| item.id == item2) else {
            return;
        };
        if first.parent_id != second.parent_id {
            return;
        }
        let parent = first.parent_id;
        let mut order: Vec<usize> = siblings
            .iter()
            .enumerate()
            .filter_map(|(index, item)| (item.parent_id == parent).then_some(index))
            .collect();
        order.sort_by_key(|&index| siblings[index].stacking_order);
        let Some(from) = order.iter().position(|&index| siblings[index].id == item1) else {
            return;
        };
        let Some(target) = order.iter().position(|&index| siblings[index].id == item2) else {
            return;
        };
        let moving = order.remove(from);
        let target_after_removal = order
            .iter()
            .position(|&index| siblings[index].id == item2)
            .unwrap_or(target.min(order.len()));
        let destination = if after {
            target_after_removal + 1
        } else {
            target_after_removal
        };
        order.insert(destination.min(order.len()), moving);
        for (position, index) in order.into_iter().enumerate() {
            siblings[index].stacking_order = position as i64;
        }
    }

    /// Execute a command as a detached child process using Qt-style command
    /// line splitting (quotes and backslash escapes are honored).
    pub fn execute_command(command: &str) {
        eprintln!("Executing {command}");
        let mut words = split_command(command);
        if words.is_empty() {
            return;
        }
        let program = words.remove(0);
        if let Err(error) = Command::new(program).args(words).spawn() {
            eprintln!("Could not execute command: {error}");
        }
    }

    /// Whether the system config requests the exact 24-hour format used by
    /// the original utility (`HH:mm:ss`). The watcher is created lazily.
    pub fn is_system_24_hour_format(&mut self) -> bool {
        if self.locale_watcher.is_none() {
            self.locale_watcher = Some(ConfigWatcher::create(&self.locale_config));
        }
        self.locale_config
            .read_entry_or(LOCALE_GROUP, TIME_FORMAT_ENTRY, FORMAT24H)
            == FORMAT24H
    }

    /// Dispatches pending configuration notifications to registered handlers.
    /// Call this from the application's event loop after watcher activity.
    pub fn process_pending_events(&mut self) {
        let changed = self
            .locale_watcher
            .as_mut()
            .map(|watcher| watcher.take_events())
            .unwrap_or_default();
        if changed.iter().any(|event| event.group == LOCALE_GROUP) {
            for handler in &mut self.locale_changed_handlers {
                handler();
            }
        }
    }

    /// Launch an installed application identified by its desktop-file storage
    /// id. A missing service or failed launch is reported, matching the source
    /// method's warning-and-return behavior.
    pub fn launch_app(&self, storage_id: &str) {
        let Some(desktop_file) = find_desktop_file(storage_id) else {
            eprintln!("Could not find {storage_id}");
            return;
        };
        let Ok(contents) = fs::read_to_string(&desktop_file) else {
            eprintln!("Could not find {storage_id}");
            return;
        };
        let Some((name, icon, exec)) = read_desktop_entry(&contents) else {
            eprintln!("Could not find {storage_id}");
            return;
        };
        let Some((program, arguments)) = expand_desktop_exec(&exec, &name, &icon, &desktop_file)
        else {
            eprintln!("Could not find {storage_id}");
            return;
        };
        if let Err(error) = Command::new(program).args(arguments).spawn() {
            eprintln!("Could not launch {storage_id}: {error}");
        }
    }

    /// Open the software-center page for the application through its appstream
    /// URL, corresponding to the `KIO::OpenUrlJob` used by the source.
    pub fn show_app_info(&self, storage_id: &str) {
        let url = format!("appstream:{storage_id}");
        if let Err(error) = Command::new("xdg-open").arg(url).spawn() {
            eprintln!("Could not open application information for {storage_id}: {error}");
        }
    }

    /// Set whether input events pass through the represented window.
    pub fn set_input_transparent(window: Option<&mut WindowState>, transparent: bool) {
        if let Some(window) = window {
            window.input_transparent = transparent;
        }
    }

    /// Set the represented window's layer value.
    pub fn set_window_layer(window: Option<&mut WindowState>, layer: i32) {
        if let Some(window) = window {
            window.layer = Some(layer);
        }
    }

    /// Set a window input region. An empty rectangle clears the mask, matching
    /// `QWindow::setMask(QRect())`.
    pub fn set_input_region(window: Option<&mut WindowState>, region: InputRegion) {
        if let Some(window) = window {
            window.input_region = if region.width <= 0 || region.height <= 0 {
                None
            } else {
                Some(region)
            };
        }
    }

    /// Convert rich text to plain text.
    pub fn to_plain_text(html: &str) -> String {
        html_to_plain_text(html)
    }
}

fn split_command(command: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut chars = command.chars().peekable();
    let mut quote = None;
    let mut token_started = false;

    while let Some(ch) = chars.next() {
        match (quote, ch) {
            (Some('\''), '\'') | (Some('"'), '"') => quote = None,
            (Some('\''), _) => current.push(ch),
            (Some('"'), '\\') => {
                if let Some(next) = chars.next() {
                    current.push(next);
                } else {
                    current.push('\\');
                }
            }
            (Some(_), _) => current.push(ch),
            (None, '\'' | '"') => {
                quote = Some(ch);
                token_started = true;
            }
            (None, '\\') => {
                token_started = true;
                if let Some(next) = chars.next() {
                    current.push(next);
                } else {
                    current.push('\\');
                }
            }
            (None, ch) if ch.is_whitespace() => {
                if token_started {
                    words.push(std::mem::take(&mut current));
                    token_started = false;
                }
            }
            (None, ch) => {
                current.push(ch);
                token_started = true;
            }
        }
    }
    if token_started {
        words.push(current);
    }
    words
}

fn find_desktop_file(storage_id: &str) -> Option<PathBuf> {
    for root in data_directories() {
        let applications = root.join("applications");
        if let Some(path) = find_named_file(&applications, storage_id) {
            return Some(path);
        }
    }
    None
}

fn data_directories() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(home) = env::var_os("XDG_DATA_HOME").map(PathBuf::from) {
        if home.is_absolute() {
            paths.push(home);
        }
    } else if let Some(home) = env::var_os("HOME").map(PathBuf::from) {
        paths.push(home.join(".local/share"));
    }
    let system_dirs =
        env::var_os("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    paths.extend(env::split_paths(&system_dirs));
    paths
}

fn find_named_file(root: &Path, name: &str) -> Option<PathBuf> {
    let entries = fs::read_dir(root).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if entry.file_type().ok()?.is_dir() {
            if let Some(found) = find_named_file(&path, name) {
                return Some(found);
            }
        } else if entry.file_name() == name {
            return Some(path);
        }
    }
    None
}

fn read_desktop_entry(contents: &str) -> Option<(String, String, String)> {
    let mut in_desktop_entry = false;
    let mut name = String::new();
    let mut icon = String::new();
    let mut exec = None;
    for line in contents.lines() {
        let line = line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            in_desktop_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_desktop_entry || line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            match key {
                "Name" => name = value.to_string(),
                "Icon" => icon = value.to_string(),
                "Exec" => exec = Some(value.to_string()),
                _ => {}
            }
        }
    }
    Some((name, icon, exec?))
}

fn expand_desktop_exec(
    exec: &str,
    name: &str,
    icon: &str,
    desktop_file: &Path,
) -> Option<(String, Vec<String>)> {
    let tokens = split_command(exec);
    let mut expanded = Vec::new();
    for token in tokens {
        if token == "%i" {
            if !icon.is_empty() {
                expanded.push("--icon".to_string());
                expanded.push(icon.to_string());
            }
            continue;
        }
        let mut value = String::new();
        let mut chars = token.chars();
        while let Some(ch) = chars.next() {
            if ch != '%' {
                value.push(ch);
                continue;
            }
            let Some(code) = chars.next() else {
                value.push('%');
                break;
            };
            match code {
                '%' => value.push('%'),
                'c' => value.push_str(name),
                'k' => value.push_str(&desktop_file.to_string_lossy()),
                // No input files or URLs are passed by launchApp.
                'f' | 'F' | 'u' | 'U' | 'd' | 'D' | 'n' | 'N' | 'v' | 'm' => {}
                _ => {}
            }
        }
        if !value.is_empty() {
            expanded.push(value);
        }
    }
    if expanded.is_empty() {
        return None;
    }
    let program = expanded.remove(0);
    Some((program, expanded))
}

fn html_to_plain_text(html: &str) -> String {
    let mut text = String::new();
    let mut chars = html.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '<' {
            let mut tag = String::new();
            let mut quote = None;
            let mut closed = false;
            while let Some(next) = chars.next() {
                if let Some(active_quote) = quote {
                    if next == active_quote {
                        quote = None;
                    }
                } else if next == '\'' || next == '"' {
                    quote = Some(next);
                } else if next == '>' {
                    closed = true;
                    break;
                }
                tag.push(next);
            }
            if !closed {
                text.push('<');
                text.push_str(&tag);
                continue;
            }
            let tag = tag.trim().trim_start_matches('/').trim_start();
            let name: String = tag
                .chars()
                .take_while(|ch| ch.is_ascii_alphanumeric())
                .flat_map(char::to_lowercase)
                .collect();
            if matches!(
                name.as_str(),
                "br" | "p" | "div" | "li" | "tr" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "hr"
            ) {
                append_line_break(&mut text);
            }
        } else if ch == '&' {
            let mut entity = String::new();
            while let Some(&next) = chars.peek() {
                if next == ';' || entity.len() >= 32 || next.is_whitespace() || next == '&' {
                    break;
                }
                entity.push(next);
                chars.next();
            }
            if chars.peek() == Some(&';') {
                chars.next();
                text.push_str(&decode_entity(&entity));
            } else {
                text.push('&');
                text.push_str(&entity);
            }
        } else {
            text.push(ch);
        }
    }
    text.trim_matches('\n').to_string()
}

fn append_line_break(text: &mut String) {
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
}

fn decode_entity(entity: &str) -> String {
    if let Some(number) = entity
        .strip_prefix("#x")
        .or_else(|| entity.strip_prefix("#X"))
    {
        return u32::from_str_radix(number, 16)
            .ok()
            .and_then(char::from_u32)
            .map(|ch| ch.to_string())
            .unwrap_or_else(|| format!("&{entity};"));
    }
    if let Some(number) = entity.strip_prefix('#') {
        return number
            .parse::<u32>()
            .ok()
            .and_then(char::from_u32)
            .map(|ch| ch.to_string())
            .unwrap_or_else(|| format!("&{entity};"));
    }
    match entity {
        "amp" => "&".to_string(),
        "apos" => "'".to_string(),
        "gt" => ">".to_string(),
        "lt" => "<".to_string(),
        "quot" => "\"".to_string(),
        "nbsp" => "\u{00a0}".to_string(),
        _ => format!("&{entity};"),
    }
}

#[allow(dead_code)]
fn _io_result_type(_: io::Result<()>) {}
