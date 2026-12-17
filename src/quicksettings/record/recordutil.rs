// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2022 Aleix Pol Gonzalez <aleixpol@kde.org>
// SPDX-FileCopyrightText: 2022-2025 by Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Video encoder variants corresponding to `PipeWireRecord::Encoder`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PipeWireEncoder {
    #[default]
    NoEncoder,
    H264Main,
    H264Baseline,
    VP8,
    VP9,
    WebP,
    Gif,
}

/// Recording states corresponding to `PipeWireRecord::State`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PipeWireRecordState {
    #[default]
    Idle,
    Recording,
    Rendering,
}

/// Events emitted by a `PipeWireRecordBackend`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PipeWireRecordEvent {
    StateChanged,
    ActiveChanged,
}

/// Backend interface abstracting `KPipeWire`'s `PipeWireRecord`.
pub trait PipeWireRecordBackend {
    fn is_active(&self) -> bool;
    fn state(&self) -> PipeWireRecordState;
    fn encoder(&self) -> PipeWireEncoder;
    fn set_encoder(&mut self, encoder: PipeWireEncoder);
    fn suggested_encoders(&self) -> Vec<PipeWireEncoder>;
    fn output(&self) -> &str;
    fn set_output(&mut self, output: String);
    fn node_id(&self) -> i32;
    fn set_node_id(&mut self, node_id: i32);
    fn start(&mut self);
    fn stop(&mut self);
    fn take_events(&mut self) -> Vec<PipeWireRecordEvent>;
}

/// Default in-process representation of `PipeWireRecord`.
///
/// NOTE(port): `KPipeWire` is a C++/Qt library without a direct Rust crate here;
/// `PipeWireRecord` preserves the encoder/state contract and can be replaced via
/// `RecordUtil::with_backend` or `RecordUtil::set_pipe_wire_record` when a
/// platform PipeWire recorder is attached.
#[derive(Debug, Clone, Default)]
pub struct PipeWireRecord {
    active: bool,
    state: PipeWireRecordState,
    encoder: PipeWireEncoder,
    suggested_encoders: Vec<PipeWireEncoder>,
    output: String,
    node_id: i32,
    pending_events: Vec<PipeWireRecordEvent>,
}

impl PipeWireRecord {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_suggested_encoders(&mut self, encoders: Vec<PipeWireEncoder>) {
        self.suggested_encoders = encoders;
    }

    pub fn set_state(&mut self, state: PipeWireRecordState) {
        if self.state != state {
            self.state = state;
            self.pending_events.push(PipeWireRecordEvent::StateChanged);
        }
    }
}

impl PipeWireRecordBackend for PipeWireRecord {
    fn is_active(&self) -> bool {
        self.active
    }

    fn state(&self) -> PipeWireRecordState {
        self.state
    }

    fn encoder(&self) -> PipeWireEncoder {
        self.encoder
    }

    fn set_encoder(&mut self, encoder: PipeWireEncoder) {
        self.encoder = encoder;
    }

    fn suggested_encoders(&self) -> Vec<PipeWireEncoder> {
        self.suggested_encoders.clone()
    }

    fn output(&self) -> &str {
        &self.output
    }

    fn set_output(&mut self, output: String) {
        self.output = output;
    }

    fn node_id(&self) -> i32 {
        self.node_id
    }

    fn set_node_id(&mut self, node_id: i32) {
        self.node_id = node_id;
    }

    fn start(&mut self) {
        if !self.active {
            self.active = true;
            self.pending_events.push(PipeWireRecordEvent::ActiveChanged);
        }
        if self.state != PipeWireRecordState::Recording {
            self.state = PipeWireRecordState::Recording;
            self.pending_events.push(PipeWireRecordEvent::StateChanged);
        }
    }

    fn stop(&mut self) {
        if self.active {
            self.active = false;
            self.pending_events.push(PipeWireRecordEvent::ActiveChanged);
        }
        if self.state != PipeWireRecordState::Idle {
            self.state = PipeWireRecordState::Idle;
            self.pending_events.push(PipeWireRecordEvent::StateChanged);
        }
    }

    fn take_events(&mut self) -> Vec<PipeWireRecordEvent> {
        std::mem::take(&mut self.pending_events)
    }
}

type VoidSignalHandler = Box<dyn FnMut()>;
type NotificationHandler = Box<dyn FnMut(&str, &str, &str)>;

/// Port of `RecordUtil` (`quicksettings/record/recordutil.{h,cpp}`).
pub struct RecordUtil {
    quick_setting_text: String,
    quick_setting_status: String,
    // Only created when needed
    pipe_wire_record: Option<Box<dyn PipeWireRecordBackend>>,
    quick_setting_text_changed_handlers: Vec<VoidSignalHandler>,
    quick_setting_status_changed_handlers: Vec<VoidSignalHandler>,
    is_recording_changed_handlers: Vec<VoidSignalHandler>,
    notification_handler: Option<NotificationHandler>,
}

impl Default for RecordUtil {
    fn default() -> Self {
        Self::new()
    }
}

impl RecordUtil {
    pub fn new() -> Self {
        let mut util = Self {
            quick_setting_text: String::new(),
            quick_setting_status: String::new(),
            pipe_wire_record: None,
            quick_setting_text_changed_handlers: Vec::new(),
            quick_setting_status_changed_handlers: Vec::new(),
            is_recording_changed_handlers: Vec::new(),
            notification_handler: None,
        };
        util.update_quick_setting_text();
        util.update_quick_setting_status();
        util
    }

    pub fn with_backend<B: PipeWireRecordBackend + 'static>(backend: B) -> Self {
        let mut util = Self::new();
        util.set_pipe_wire_record(backend);
        util
    }

    pub fn set_pipe_wire_record<B: PipeWireRecordBackend + 'static>(&mut self, backend: B) {
        self.pipe_wire_record = Some(Box::new(backend));
        self.update_quick_setting_text();
        self.update_quick_setting_status();
        self.emit_is_recording_changed();
    }

    pub fn start_recording(&mut self, node_id: i32) -> bool {
        if self.pipe_wire_record.is_none() {
            self.create_pipe_wire_record();
        }

        let encoder = {
            let record = self
                .pipe_wire_record
                .as_mut()
                .expect("pipe_wire_record initialized");
            if record.is_active() {
                return false;
            }

            // Set an encoder from what's available
            let encoder = record
                .suggested_encoders()
                .into_iter()
                .next()
                .unwrap_or(PipeWireEncoder::NoEncoder);
            record.set_encoder(encoder);
            record.encoder()
        };

        let file_name = match encoder {
            PipeWireEncoder::H264Main | PipeWireEncoder::H264Baseline => "screen-recording.mp4",
            PipeWireEncoder::VP8 | PipeWireEncoder::VP9 => "screen-recording.webm",
            PipeWireEncoder::WebP => "screen-recording.webp",
            PipeWireEncoder::Gif => "screen-recording.gif",
            PipeWireEncoder::NoEncoder => {
                self.quick_setting_status = "No encoders available for recording".to_string();
                self.emit_quick_setting_status_changed();
                eprintln!("No video encoders available for screen recording!");
                return false;
            }
        };

        let output_path = self.video_location(file_name);
        let fallback_path = self.video_location("screen-recording.webm");

        let current_output = {
            let record = self
                .pipe_wire_record
                .as_mut()
                .expect("pipe_wire_record initialized");
            record.set_output(output_path);
            record.set_node_id(node_id);
            record.start();
            record.output().to_string()
        };

        self.sync_record_events();
        eprintln!(
            "Started recording screen with nodeId {} to file {} {}",
            node_id, current_output, fallback_path
        );
        true
    }

    pub fn stop_recording(&mut self) {
        let output = {
            let Some(record) = self.pipe_wire_record.as_mut() else {
                return;
            };
            if !record.is_active() {
                return;
            }

            record.stop();
            record.output().to_string()
        };

        self.sync_record_events();
        let notification_text = format!("New Screen Recording saved in {}", output);
        self.show_notification("New Screen Recording", &notification_text, &output);
    }

    pub fn quick_setting_text(&self) -> &str {
        &self.quick_setting_text
    }

    pub fn quick_setting_status(&self) -> &str {
        &self.quick_setting_status
    }

    pub fn is_recording(&self) -> bool {
        let Some(record) = self.pipe_wire_record.as_ref() else {
            return false;
        };
        record.is_active()
    }

    /// Allows us to get a filename in the standard videos directory (~/Videos by default)
    /// with a name that starts with `name`.
    ///
    /// Returns a non-existing path that can be written into.
    pub fn video_location(&self, name: &str) -> String {
        let dir = movies_location();
        if let Err(err) = fs::create_dir_all(&dir) {
            eprintln!("Unable to create directory {}: {}", dir.display(), err);
        }

        let mut new_path = dir.join(name);
        if new_path.exists() {
            new_path = dir.join(suggest_name(&dir, name));
        }
        new_path.to_string_lossy().into_owned()
    }

    pub fn show_notification(&mut self, title: &str, text: &str, file_path: &str) {
        if let Some(handler) = self.notification_handler.as_mut() {
            handler(title, text, file_path);
            return;
        }

        // NOTE(port): `KNotification("captured")` with component
        // `plasma_mobile_quicksetting_record` and file URL `file_path` is emulated
        // via `notify-send` when no custom notification handler is attached.
        let _ = Command::new("notify-send")
            .args([
                "--app-name=plasma_mobile_quicksetting_record",
                "--category=captured",
                title,
                text,
            ])
            .spawn();
    }

    pub fn on_quick_setting_text_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.quick_setting_text_changed_handlers
            .push(Box::new(handler));
    }

    pub fn on_quick_setting_status_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.quick_setting_status_changed_handlers
            .push(Box::new(handler));
    }

    pub fn on_is_recording_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.is_recording_changed_handlers.push(Box::new(handler));
    }

    pub fn on_notification<F>(&mut self, handler: F)
    where
        F: FnMut(&str, &str, &str) + 'static,
    {
        self.notification_handler = Some(Box::new(handler));
    }

    pub fn process_pending_events(&mut self) {
        self.sync_record_events();
    }

    fn update_quick_setting_text(&mut self) {
        let default_text = "Record Screen";
        let Some(record) = self.pipe_wire_record.as_ref() else {
            self.quick_setting_text = default_text.to_string();
            self.emit_quick_setting_text_changed();
            return;
        };

        self.quick_setting_text = match record.state() {
            PipeWireRecordState::Recording => "Recording…",
            PipeWireRecordState::Rendering => "Writing…",
            PipeWireRecordState::Idle => default_text,
        }
        .to_string();

        self.emit_quick_setting_text_changed();
    }

    fn update_quick_setting_status(&mut self) {
        let default_text = "Tap to start recording";
        let Some(record) = self.pipe_wire_record.as_ref() else {
            self.quick_setting_status = default_text.to_string();
            self.emit_quick_setting_status_changed();
            return;
        };

        self.quick_setting_status = match record.state() {
            PipeWireRecordState::Recording => "Screen is being captured…",
            PipeWireRecordState::Rendering => "Please wait…",
            PipeWireRecordState::Idle => default_text,
        }
        .to_string();

        self.emit_quick_setting_status_changed();
    }

    fn create_pipe_wire_record(&mut self) {
        self.pipe_wire_record = Some(Box::new(PipeWireRecord::new()));
    }

    fn sync_record_events(&mut self) {
        let events = match self.pipe_wire_record.as_mut() {
            Some(record) => record.take_events(),
            None => return,
        };

        let mut state_changed = false;
        let mut active_changed = false;
        for event in events {
            match event {
                PipeWireRecordEvent::StateChanged => state_changed = true,
                PipeWireRecordEvent::ActiveChanged => active_changed = true,
            }
        }

        if state_changed {
            self.update_quick_setting_text();
            self.update_quick_setting_status();
        }
        if active_changed {
            self.emit_is_recording_changed();
        }
    }

    fn emit_quick_setting_text_changed(&mut self) {
        for handler in &mut self.quick_setting_text_changed_handlers {
            handler();
        }
    }

    fn emit_quick_setting_status_changed(&mut self) {
        for handler in &mut self.quick_setting_status_changed_handlers {
            handler();
        }
    }

    fn emit_is_recording_changed(&mut self) {
        for handler in &mut self.is_recording_changed_handlers {
            handler();
        }
    }
}

/// Resolves `QStandardPaths::writableLocation(QStandardPaths::MoviesLocation)`.
fn movies_location() -> PathBuf {
    let home = env::var_os("HOME").map(PathBuf::from);
    let config_dir = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| home.as_ref().map(|h| h.join(".config")));

    if let Some(cfg) = config_dir {
        if let Ok(contents) = fs::read_to_string(cfg.join("user-dirs.dirs")) {
            for line in contents.lines() {
                let trimmed = line.trim();
                if trimmed.starts_with('#') {
                    continue;
                }
                if let Some(raw) = trimmed.strip_prefix("XDG_VIDEOS_DIR=") {
                    let unquoted = raw.trim().trim_matches('"').trim_matches('\'');
                    if let Some(rest) = unquoted.strip_prefix("$HOME/") {
                        if let Some(ref h) = home {
                            return h.join(rest);
                        }
                    } else if unquoted == "$HOME" {
                        if let Some(ref h) = home {
                            return h.clone();
                        }
                    } else if !unquoted.is_empty() {
                        return PathBuf::from(unquoted);
                    }
                }
            }
        }
    }

    home.map(|h| h.join("Videos"))
        .unwrap_or_else(|| PathBuf::from("Videos"))
}

/// Replicates `KFileUtils::suggestName` by appending an incrementing suffix before
/// the file extension until a non-existing path in `dir` is found.
fn suggest_name(dir: &Path, name: &str) -> String {
    let path = Path::new(name);
    let stem = path.file_stem().and_then(|s| s.to_str());
    let ext = path.extension().and_then(|e| e.to_str());

    for counter in 1usize.. {
        let candidate = match (stem, ext) {
            (Some(s), Some(e)) if !name.starts_with('.') || name[1..].contains('.') => {
                format!("{} {}.{}", s, counter, e)
            }
            _ => format!("{} {}", name, counter),
        };
        if !dir.join(&candidate).exists() {
            return candidate;
        }
    }
    unreachable!()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn initial_state_matches_cpp() {
        let util = RecordUtil::new();
        assert_eq!(util.quick_setting_text(), "Record Screen");
        assert_eq!(util.quick_setting_status(), "Tap to start recording");
        assert!(!util.is_recording());
    }

    #[test]
    fn start_recording_fails_without_encoders() {
        let status_changes = Rc::new(RefCell::new(0usize));
        let counter = Rc::clone(&status_changes);

        let mut util = RecordUtil::new();
        util.on_quick_setting_status_changed(move || {
            *counter.borrow_mut() += 1;
        });

        assert!(!util.start_recording(42));
        assert_eq!(
            util.quick_setting_status(),
            "No encoders available for recording"
        );
        assert!(!util.is_recording());
        assert_eq!(*status_changes.borrow(), 1);
    }

    #[test]
    fn start_and_stop_recording_updates_state_and_notifies() {
        let mut record = PipeWireRecord::new();
        record.set_suggested_encoders(vec![PipeWireEncoder::VP9]);

        let notifications = Rc::new(RefCell::new(Vec::<(String, String, String)>::new()));
        let notifications_ref = Rc::clone(&notifications);

        let mut util = RecordUtil::with_backend(record);
        util.on_notification(move |title, text, file_path| {
            notifications_ref.borrow_mut().push((
                title.to_string(),
                text.to_string(),
                file_path.to_string(),
            ));
        });

        assert!(util.start_recording(7));
        assert!(util.is_recording());
        assert_eq!(util.quick_setting_text(), "Recording…");
        assert_eq!(util.quick_setting_status(), "Screen is being captured…");
        assert!(!util.start_recording(7));

        util.stop_recording();
        assert!(!util.is_recording());
        assert_eq!(util.quick_setting_text(), "Record Screen");
        assert_eq!(util.quick_setting_status(), "Tap to start recording");

        let sent = notifications.borrow();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].0, "New Screen Recording");
        assert!(sent[0].1.starts_with("New Screen Recording saved in "));
        assert!(sent[0].2.ends_with(".webm"));
    }

    #[test]
    fn suggest_name_increments_past_existing_files() {
        let base = env::temp_dir().join(format!("recordutil-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        fs::write(base.join("screen-recording.mp4"), b"").unwrap();
        fs::write(base.join("screen-recording 1.mp4"), b"").unwrap();

        assert_eq!(
            suggest_name(&base, "screen-recording.mp4"),
            "screen-recording 2.mp4"
        );
        let _ = fs::remove_dir_all(&base);
    }
}
