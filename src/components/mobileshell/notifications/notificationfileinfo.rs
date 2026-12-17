// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2021 Kai Uwe Broulik <kde@broulik.de>
// SPDX-License-Identifier: LGPL-2.1-or-later

//! Rust port of `components/mobileshell/notifications/notificationfileinfo.cpp`.
//!
//! KDE's KIO, KService and QAction APIs are not available in this crate. The
//! same file metadata/action state is represented with Rust values and the
//! freedesktop `xdg-mime`, `gio`, and `xdg-open` tools.

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::thread;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OpenAction {
    pub text: String,
    pub icon_name: String,
    pub enabled: bool,
}

#[derive(Clone, Debug)]
struct LookupResult {
    generation: u64,
    url: String,
    result: Result<String, (i32, String)>,
}

/// File URL metadata and the corresponding open action.
pub struct NotificationFileInfo {
    url: String,
    busy: bool,
    error: i32,
    mime_type: String,
    icon_name: String,
    preferred_application: Option<PathBuf>,
    preferred_application_name: String,
    preferred_application_icon: String,
    open_action: Option<OpenAction>,
    generation: u64,
    sender: Sender<LookupResult>,
    receiver: Receiver<LookupResult>,
    url_changed: Vec<Box<dyn FnMut(String)>>,
    busy_changed: Vec<Box<dyn FnMut(bool)>>,
    error_changed: Vec<Box<dyn FnMut(i32)>>,
    mime_type_changed: Vec<Box<dyn FnMut()>>,
    icon_name_changed: Vec<Box<dyn FnMut(String)>>,
    open_action_changed: Vec<Box<dyn FnMut()>>,
    open_action_icon_name_changed: Vec<Box<dyn FnMut()>>,
}

impl Default for NotificationFileInfo {
    fn default() -> Self {
        Self::new()
    }
}

impl NotificationFileInfo {
    pub fn new() -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            url: String::new(),
            busy: false,
            error: 0,
            mime_type: String::new(),
            icon_name: String::new(),
            preferred_application: None,
            preferred_application_name: String::new(),
            preferred_application_icon: String::new(),
            open_action: None,
            generation: 0,
            sender,
            receiver,
            url_changed: Vec::new(),
            busy_changed: Vec::new(),
            error_changed: Vec::new(),
            mime_type_changed: Vec::new(),
            icon_name_changed: Vec::new(),
            open_action_changed: Vec::new(),
            open_action_icon_name_changed: Vec::new(),
        }
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn set_url(&mut self, url: impl Into<String>) {
        let url = url.into();
        if self.url != url {
            self.url = url.clone();
            self.reload();
            for handler in &mut self.url_changed {
                handler(url.clone());
            }
        }
    }

    pub fn busy(&self) -> bool {
        self.busy
    }
    pub fn error(&self) -> i32 {
        self.error
    }
    pub fn mime_type(&self) -> &str {
        &self.mime_type
    }
    pub fn icon_name(&self) -> &str {
        &self.icon_name
    }
    pub fn open_action(&self) -> Option<&OpenAction> {
        self.open_action.as_ref()
    }
    pub fn open_action_icon_name(&self) -> &str {
        self.open_action
            .as_ref()
            .map_or("", |action| action.icon_name.as_str())
    }

    pub fn on_url_changed<F: FnMut(String) + 'static>(&mut self, handler: F) {
        self.url_changed.push(Box::new(handler));
    }
    pub fn on_busy_changed<F: FnMut(bool) + 'static>(&mut self, handler: F) {
        self.busy_changed.push(Box::new(handler));
    }
    pub fn on_error_changed<F: FnMut(i32) + 'static>(&mut self, handler: F) {
        self.error_changed.push(Box::new(handler));
    }
    pub fn on_mime_type_changed<F: FnMut() + 'static>(&mut self, handler: F) {
        self.mime_type_changed.push(Box::new(handler));
    }
    pub fn on_icon_name_changed<F: FnMut(String) + 'static>(&mut self, handler: F) {
        self.icon_name_changed.push(Box::new(handler));
    }
    pub fn on_open_action_changed<F: FnMut() + 'static>(&mut self, handler: F) {
        self.open_action_changed.push(Box::new(handler));
    }
    pub fn on_open_action_icon_name_changed<F: FnMut() + 'static>(&mut self, handler: F) {
        self.open_action_icon_name_changed.push(Box::new(handler));
    }

    /// Trigger the action, launching the preferred desktop entry when known,
    /// otherwise deferring handler selection to the desktop's `xdg-open`.
    pub fn trigger_open_action(&self) {
        let Some(action) = &self.open_action else {
            return;
        };
        if !action.enabled || self.url.is_empty() {
            return;
        }
        let result = if let Some(desktop_file) = &self.preferred_application {
            Command::new("gio")
                .arg("launch")
                .arg(desktop_file)
                .arg(&self.url)
                .spawn()
        } else {
            Command::new("xdg-open").arg(&self.url).spawn()
        };
        if let Err(error) = result {
            eprintln!("Failed to open {}: {error}", self.url);
        }
    }

    /// Dispatch completed asynchronous MIME lookups. Call from the owning UI
    /// event loop, analogous to delivery of the KIO job's result signal.
    pub fn process_pending_events(&mut self) {
        let mut completed = Vec::new();
        loop {
            match self.receiver.try_recv() {
                Ok(result) => completed.push(result),
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            }
        }
        for result in completed {
            if result.generation != self.generation {
                continue;
            }
            match result.result {
                Ok(mime) => self.mime_type_found(&mime),
                Err((code, message)) => {
                    self.set_error(code);
                    eprintln!(
                        "Failed to determine mime type for {}: {}",
                        result.url, message
                    );
                }
            }
            self.set_busy(false);
        }
    }

    fn reload(&mut self) {
        if !is_valid_url(&self.url) {
            return;
        }
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        self.set_error(0);

        // Like QMimeDatabase::MatchExtension, this fast guess uses the URL's
        // path/name, without requiring the referenced file to exist.
        let path = url_path(&self.url);
        let guessed_mime_type = guess_mime_type_by_extension(&path).unwrap_or_default();
        self.mime_type_found(&guessed_mime_type);

        let url = self.url.clone();
        let lookup_path = path;
        let sender = self.sender.clone();
        thread::spawn(move || {
            let result = query_mime_type(&lookup_path).map_err(|message| (1, message));
            let _ = sender.send(LookupResult {
                generation,
                url,
                result,
            });
        });
        self.set_busy(true);
    }

    fn mime_type_found(&mut self, mime_type: &str) {
        if self.mime_type == mime_type {
            return;
        }
        let old_icon_name = self.icon_name.clone();
        let old_action_icon_name = self.open_action_icon_name().to_owned();
        let emit_action_changed = self.open_action.is_none();
        if self.open_action.is_none() {
            self.open_action = Some(OpenAction::default());
        }
        self.mime_type = mime_type.to_owned();
        self.preferred_application = None;
        self.preferred_application_name.clear();
        self.preferred_application_icon.clear();

        if !mime_type.is_empty() {
            self.icon_name = mime_icon_name(mime_type);
            if let Some(desktop_id) = preferred_desktop_id(mime_type) {
                if let Some(path) = find_desktop_file(&desktop_id) {
                    let (name, icon) = desktop_metadata(&path);
                    self.preferred_application = Some(path);
                    self.preferred_application_name = name;
                    self.preferred_application_icon = icon;
                }
            }
        } else {
            self.icon_name.clear();
        }

        // KAuthorized is a KDE-only policy API. In its absence, preserve the
        // ordinary desktop default (open-with enabled); callers can disable the
        // action through its exposed state if a platform policy requires it.
        if let Some(action) = &mut self.open_action {
            if self.preferred_application.is_some() {
                action.text = format!("Open with {}", self.preferred_application_name);
                action.icon_name = self.preferred_application_icon.clone();
                action.enabled = true;
            } else {
                action.text = "Open with…".to_owned();
                action.icon_name = "system-run".to_owned();
                action.enabled = true;
            }
        }

        for handler in &mut self.mime_type_changed {
            handler();
        }
        if old_icon_name != self.icon_name {
            for handler in &mut self.icon_name_changed {
                handler(self.icon_name.clone());
            }
        }
        if emit_action_changed {
            for handler in &mut self.open_action_changed {
                handler();
            }
        }
        if old_action_icon_name != self.open_action_icon_name() {
            for handler in &mut self.open_action_icon_name_changed {
                handler();
            }
        }
    }

    fn set_busy(&mut self, value: bool) {
        if self.busy != value {
            self.busy = value;
            for handler in &mut self.busy_changed {
                handler(value);
            }
        }
    }

    fn set_error(&mut self, value: i32) {
        if self.error != value {
            self.error = value;
            for handler in &mut self.error_changed {
                handler(value);
            }
        }
    }
}

fn is_valid_url(url: &str) -> bool {
    !url.is_empty() && !url.chars().any(char::is_control) && !url.chars().any(char::is_whitespace)
}

fn url_path(url: &str) -> PathBuf {
    if let Some(rest) = url.strip_prefix("file://") {
        let path = if rest.starts_with('/') {
            rest
        } else {
            rest.split_once('/').map_or("", |(_, p)| p)
        };
        return PathBuf::from(percent_decode(path));
    }
    if let Some((scheme, rest)) = url.split_once("://") {
        if !scheme.is_empty() {
            return PathBuf::from(rest.split_once('/').map_or_else(|| rest, |(_, path)| path));
        }
    }
    PathBuf::from(url)
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut result = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3])
                .ok()
                .and_then(|s| u8::from_str_radix(s, 16).ok())
                .ok_or(())
            {
                result.push(hex);
                i += 3;
                continue;
            }
        }
        result.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&result).into_owned()
}

fn guess_mime_type_by_extension(path: &Path) -> Option<String> {
    let file_name = path.file_name()?.to_str()?;
    let lower_name = file_name.to_ascii_lowercase();

    let mut best_match: Option<(u32, usize, String)> = None;
    for dir in data_directories() {
        let globs2 = dir.join("mime").join("globs2");
        if let Ok(contents) = std::fs::read_to_string(globs2) {
            for line in contents.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                let mut parts = line.splitn(4, ':');
                let Some(weight_str) = parts.next() else {
                    continue;
                };
                let Some(mime) = parts.next() else { continue };
                let Some(pattern) = parts.next() else {
                    continue;
                };
                let Ok(weight) = weight_str.parse::<u32>() else {
                    continue;
                };
                if let Some(ext) = pattern.strip_prefix("*.") {
                    let ext_lower = ext.to_ascii_lowercase();
                    if lower_name.len() > ext_lower.len() + 1
                        && lower_name.ends_with(&format!(".{ext_lower}"))
                    {
                        let candidate = (weight, pattern.len(), mime.to_owned());
                        if best_match
                            .as_ref()
                            .map_or(true, |best| (candidate.0, candidate.1) > (best.0, best.1))
                        {
                            best_match = Some(candidate);
                        }
                    }
                }
            }
        }
    }
    if let Some((_, _, mime)) = best_match {
        return Some(mime);
    }

    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    let fallback = match ext.as_str() {
        "txt" | "log" => "text/plain",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "csv" => "text/csv",
        "json" => "application/json",
        "xml" => "application/xml",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "gz" => "application/gzip",
        "tar" => "application/x-tar",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "mp3" => "audio/mpeg",
        "ogg" => "audio/ogg",
        "wav" => "audio/wav",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        _ => return None,
    };
    Some(fallback.to_owned())
}

fn query_mime_type(path: &Path) -> Result<String, String> {
    let output = Command::new("xdg-mime")
        .arg("query")
        .arg("filetype")
        .arg(path)
        .output()
        .map_err(|error| format!("could not run xdg-mime: {error}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn mime_icon_name(mime_type: &str) -> String {
    mime_type.replace('/', "-")
}

fn preferred_desktop_id(mime_type: &str) -> Option<String> {
    let output = Command::new("xdg-mime")
        .arg("query")
        .arg("default")
        .arg(mime_type)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let id = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (!id.is_empty()).then_some(id)
}

fn data_directories() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) = env::var_os("XDG_DATA_HOME") {
        dirs.push(PathBuf::from(home));
    } else if let Some(home) = env::var_os("HOME") {
        dirs.push(PathBuf::from(home).join(".local/share"));
    }
    let system =
        env::var_os("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    dirs.extend(env::split_paths(&system));
    dirs
}

fn find_desktop_file(id: &str) -> Option<PathBuf> {
    for root in data_directories() {
        let path = root.join("applications").join(id);
        if path.is_file() {
            return Some(path);
        }
        if let Some(found) = find_named_desktop_file(&root.join("applications"), id) {
            return Some(found);
        }
    }
    None
}

fn find_named_desktop_file(root: &Path, id: &str) -> Option<PathBuf> {
    for entry in std::fs::read_dir(root).ok()?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if let Some(found) = find_named_desktop_file(&path, id) {
                return Some(found);
            }
        } else if path.file_name().is_some_and(|name| name == id) {
            return Some(path);
        }
    }
    None
}

fn desktop_metadata(path: &Path) -> (String, String) {
    let Ok(contents) = std::fs::read_to_string(path) else {
        return (String::new(), String::new());
    };
    let mut in_entry = false;
    let (mut name, mut icon) = (String::new(), String::new());
    for line in contents.lines() {
        let line = line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            in_entry = line == "[Desktop Entry]";
        } else if in_entry {
            if let Some((key, value)) = line.split_once('=') {
                match key {
                    "Name" => name = value.to_owned(),
                    "Icon" => icon = value.to_owned(),
                    _ => {}
                }
            }
        }
    }
    (name, icon)
}
