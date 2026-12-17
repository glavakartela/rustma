// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::Arc;
use std::thread;

/// Image data returned by a platform preview provider.
///
/// The payload is intentionally opaque: the upstream QPixmap is supplied by
/// KIO's PreviewJob, which is not available to this Rust crate.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pixmap {
    pub width: i32,
    pub height: i32,
    pub data: Vec<u8>,
}

impl Pixmap {
    pub fn is_null(&self) -> bool {
        self.width <= 0 || self.height <= 0
    }

    pub fn size(&self) -> (i32, i32) {
        (self.width, self.height)
    }
}

/// Adapter for the KIO PreviewJob operation used by the original component.
pub trait PreviewBackend: Send + Sync + 'static {
    fn generate_preview(&self, local_file: &Path, max_size: i32) -> Result<Pixmap, String>;
}

struct PreviewResult {
    url: String,
    result: Result<Pixmap, String>,
}

/// Rust equivalent of the QML NotificationThumbnailer object.
pub struct NotificationThumbnailer {
    inited: bool,
    menu_visible: bool,
    url: String,
    size: (i32, i32),
    busy: bool,
    pixmap: Pixmap,
    icon_name: String,
    backend: Option<Arc<dyn PreviewBackend>>,
    sender: Sender<PreviewResult>,
    receiver: Receiver<PreviewResult>,
    menu_visible_changed: Vec<Box<dyn FnMut()>>,
    url_changed: Vec<Box<dyn FnMut()>>,
    size_changed: Vec<Box<dyn FnMut()>>,
    busy_changed: Vec<Box<dyn FnMut()>>,
    pixmap_changed: Vec<Box<dyn FnMut()>>,
    icon_name_changed: Vec<Box<dyn FnMut()>>,
}

impl Default for NotificationThumbnailer {
    fn default() -> Self {
        Self::new()
    }
}

impl NotificationThumbnailer {
    pub fn new() -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            inited: false,
            menu_visible: false,
            url: String::new(),
            size: (-1, -1),
            busy: false,
            pixmap: Pixmap::default(),
            icon_name: String::new(),
            backend: None,
            sender,
            receiver,
            menu_visible_changed: Vec::new(),
            url_changed: Vec::new(),
            size_changed: Vec::new(),
            busy_changed: Vec::new(),
            pixmap_changed: Vec::new(),
            icon_name_changed: Vec::new(),
        }
    }

    /// Install the host's KIO-equivalent preview service.
    ///
    /// Setting the backend after component completion starts a preview for the
    /// current URL and size, just as completing the QML object does.
    pub fn set_preview_backend(&mut self, backend: Arc<dyn PreviewBackend>) {
        self.backend = Some(backend);
        self.generate_preview();
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn set_url(&mut self, url: impl Into<String>) {
        let url = url.into();
        if self.url != url {
            self.url = url;
            for handler in &mut self.url_changed {
                handler();
            }
            self.generate_preview();
        }
    }

    pub fn size(&self) -> (i32, i32) {
        self.size
    }

    pub fn set_size(&mut self, size: (i32, i32)) {
        if self.size != size {
            self.size = size;
            for handler in &mut self.size_changed {
                handler();
            }
            self.generate_preview();
        }
    }

    pub fn busy(&self) -> bool {
        self.busy
    }

    pub fn has_preview(&self) -> bool {
        !self.pixmap.is_null()
    }

    pub fn pixmap(&self) -> &Pixmap {
        &self.pixmap
    }

    pub fn pixmap_size(&self) -> (i32, i32) {
        self.pixmap.size()
    }

    pub fn icon_name(&self) -> &str {
        &self.icon_name
    }

    pub fn menu_visible(&self) -> bool {
        self.menu_visible
    }

    /// Equivalent to QQmlParserStatus::classBegin; intentionally does nothing.
    pub fn class_begin(&mut self) {}

    pub fn component_complete(&mut self) {
        self.inited = true;
        self.generate_preview();
    }

    pub fn on_menu_visible_changed<F: FnMut() + 'static>(&mut self, handler: F) {
        self.menu_visible_changed.push(Box::new(handler));
    }

    pub fn on_url_changed<F: FnMut() + 'static>(&mut self, handler: F) {
        self.url_changed.push(Box::new(handler));
    }

    pub fn on_size_changed<F: FnMut() + 'static>(&mut self, handler: F) {
        self.size_changed.push(Box::new(handler));
    }

    pub fn on_busy_changed<F: FnMut() + 'static>(&mut self, handler: F) {
        self.busy_changed.push(Box::new(handler));
    }

    pub fn on_pixmap_changed<F: FnMut() + 'static>(&mut self, handler: F) {
        self.pixmap_changed.push(Box::new(handler));
    }

    pub fn on_icon_name_changed<F: FnMut() + 'static>(&mut self, handler: F) {
        self.icon_name_changed.push(Box::new(handler));
    }

    /// Dispatch completed preview jobs on the owning UI thread.
    pub fn process_pending_events(&mut self) {
        let mut completed = Vec::new();
        loop {
            match self.receiver.try_recv() {
                Ok(result) => completed.push(result),
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            }
        }

        for result in completed {
            match result.result {
                Ok(preview) => {
                    self.pixmap = preview;
                    for handler in &mut self.pixmap_changed {
                        handler();
                    }
                    if !self.icon_name.is_empty() {
                        self.icon_name.clear();
                        for handler in &mut self.icon_name_changed {
                            handler();
                        }
                    }
                }
                Err(_) => {
                    self.pixmap = Pixmap::default();
                    for handler in &mut self.pixmap_changed {
                        handler();
                    }

                    let icon_name = mime_icon_for_url(&result.url);
                    if self.icon_name != icon_name {
                        self.icon_name = icon_name;
                        for handler in &mut self.icon_name_changed {
                            handler();
                        }
                    }
                }
            }

            self.busy = false;
            for handler in &mut self.busy_changed {
                handler();
            }
        }
    }

    fn generate_preview(&mut self) {
        if !self.inited {
            return;
        }

        let Some(local_file) = local_file_path(&self.url) else {
            return;
        };
        let (width, height) = self.size;
        if width < 0 || height < 0 || width == 0 || height == 0 {
            return;
        }
        let Some(backend) = self.backend.clone() else {
            return;
        };

        let max_size = width.max(height);
        let url = self.url.clone();
        let sender = self.sender.clone();

        self.busy = true;
        for handler in &mut self.busy_changed {
            handler();
        }

        thread::spawn(move || {
            let result = backend.generate_preview(&local_file, max_size);
            let _ = sender.send(PreviewResult { url, result });
        });
    }
}

fn local_file_path(url: &str) -> Option<PathBuf> {
    if url.is_empty() || url.chars().any(char::is_control) {
        return None;
    }

    let rest = url.strip_prefix("file://")?;
    let path = if rest.starts_with('/') {
        rest
    } else if let Some(path) = rest.strip_prefix("localhost/") {
        return Some(PathBuf::from(format!("/{}", percent_decode(path))));
    } else {
        return None;
    };

    let decoded = percent_decode(path);
    (!decoded.is_empty()).then(|| PathBuf::from(decoded))
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut result = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[index + 1..index + 3]) {
                if let Ok(byte) = u8::from_str_radix(hex, 16) {
                    result.push(byte);
                    index += 3;
                    continue;
                }
            }
        }
        result.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&result).into_owned()
}

fn mime_icon_for_url(url: &str) -> String {
    let Some(path) = local_file_path(url) else {
        return String::new();
    };
    let Ok(output) = Command::new("xdg-mime")
        .arg("query")
        .arg("filetype")
        .arg(path)
        .output()
    else {
        return String::new();
    };
    if !output.status.success() {
        return String::new();
    }
    String::from_utf8_lossy(&output.stdout)
        .trim()
        .replace('/', "-")
}
