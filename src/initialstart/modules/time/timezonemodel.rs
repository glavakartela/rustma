// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2014 Kai Uwe Broulik <kde@privat.broulik.de>
// SPDX-FileCopyrightText: 2014 Martin Klapetek <mklapetek@kde.org>
// SPDX-FileCopyrightText: 2023 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::collections::HashMap;
use std::env;
use std::fmt;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Qt::UserRole (0x0100) + 1
pub const TIME_ZONE_ID_ROLE: i32 = 257;
pub const TIME_ZONE_ID_ROLE_NAME: &str = "timeZoneId";

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Roles {
    TimeZoneIdRole = TIME_ZONE_ID_ROLE,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ModelIndex {
    row: i32,
    column: i32,
}

impl ModelIndex {
    pub const fn invalid() -> Self {
        Self {
            row: -1,
            column: -1,
        }
    }

    pub const fn new(row: i32, column: i32) -> Self {
        Self { row, column }
    }

    pub const fn is_valid(self) -> bool {
        self.row >= 0 && self.column >= 0
    }

    pub const fn row(self) -> i32 {
        self.row
    }

    pub const fn column(self) -> i32 {
        self.column
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ModelValue {
    #[default]
    None,
    String(String),
}

impl ModelValue {
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s.as_str()),
            Self::None => None,
        }
    }

    pub fn into_string(self) -> String {
        match self {
            Self::String(s) => s,
            Self::None => String::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelEvent {
    ModelAboutToBeReset,
    ModelReset,
    FilterInvalidated,
}

pub trait TimeZoneSourceModel: Send + Sync {
    fn row_count(&self, parent: ModelIndex) -> i32;
    fn data(&self, index: ModelIndex, role: i32) -> ModelValue;
    fn role_names(&self) -> HashMap<i32, String>;
}

pub struct TimeZoneFilterProxy {
    filter_string: String,
    lowercase_filter: String,
    source_model: Option<Arc<dyn TimeZoneSourceModel>>,
    accepted_rows: Vec<i32>,
    events: Vec<ModelEvent>,
    filter_string_changed_handlers: Vec<Box<dyn FnMut() + Send>>,
}

impl TimeZoneFilterProxy {
    pub fn new() -> Self {
        Self {
            filter_string: String::new(),
            lowercase_filter: String::new(),
            source_model: None,
            accepted_rows: Vec::new(),
            events: Vec::new(),
            filter_string_changed_handlers: Vec::new(),
        }
    }

    pub fn filter_string(&self) -> &str {
        &self.filter_string
    }

    pub fn set_filter_string(&mut self, filter_string: impl Into<String>) {
        self.filter_string = filter_string.into();
        self.lowercase_filter = self.filter_string.to_lowercase();
        for handler in &mut self.filter_string_changed_handlers {
            handler();
        }
        self.invalidate_filter();
    }

    pub fn on_filter_string_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.filter_string_changed_handlers.push(Box::new(handler));
    }

    pub fn source_model(&self) -> Option<&Arc<dyn TimeZoneSourceModel>> {
        self.source_model.as_ref()
    }

    pub fn set_source_model(&mut self, source_model: Option<Arc<dyn TimeZoneSourceModel>>) {
        self.source_model = source_model;
        self.invalidate_filter();
    }

    pub fn filter_accepts_row(&self, source_row: i32, source_parent: ModelIndex) -> bool {
        let Some(model) = &self.source_model else {
            return true;
        };
        self.filter_accepts_row_in(model.as_ref(), source_row, source_parent)
    }

    pub fn filter_accepts_row_in<M: TimeZoneSourceModel + ?Sized>(
        &self,
        model: &M,
        source_row: i32,
        _source_parent: ModelIndex,
    ) -> bool {
        if self.filter_string.is_empty() {
            return true;
        }
        let id = model
            .data(ModelIndex::new(source_row, 0), TIME_ZONE_ID_ROLE)
            .into_string();
        id.to_lowercase().contains(&self.lowercase_filter)
    }

    pub fn invalidate_filter(&mut self) {
        self.accepted_rows.clear();
        if let Some(model) = &self.source_model {
            let count = model.row_count(ModelIndex::invalid()).max(0);
            for row in 0..count {
                if self.filter_accepts_row_in(model.as_ref(), row, ModelIndex::invalid()) {
                    self.accepted_rows.push(row);
                }
            }
        }
        self.events.push(ModelEvent::FilterInvalidated);
    }

    pub fn row_count(&self, _parent: ModelIndex) -> i32 {
        self.accepted_rows.len() as i32
    }

    pub fn data(&self, index: ModelIndex, role: i32) -> ModelValue {
        let Some(model) = &self.source_model else {
            return ModelValue::None;
        };
        let source_index = self.map_to_source(index);
        if !source_index.is_valid() {
            return ModelValue::None;
        }
        model.data(source_index, role)
    }

    pub fn role_names(&self) -> HashMap<i32, String> {
        match &self.source_model {
            Some(model) => model.role_names(),
            None => HashMap::from([(TIME_ZONE_ID_ROLE, TIME_ZONE_ID_ROLE_NAME.to_owned())]),
        }
    }

    pub fn map_to_source(&self, proxy_index: ModelIndex) -> ModelIndex {
        if !proxy_index.is_valid() || proxy_index.column() != 0 {
            return ModelIndex::invalid();
        }
        let Ok(row_idx) = usize::try_from(proxy_index.row()) else {
            return ModelIndex::invalid();
        };
        match self.accepted_rows.get(row_idx) {
            Some(&source_row) => ModelIndex::new(source_row, 0),
            None => ModelIndex::invalid(),
        }
    }

    pub fn map_from_source(&self, source_index: ModelIndex) -> ModelIndex {
        if !source_index.is_valid() || source_index.column() != 0 {
            return ModelIndex::invalid();
        }
        match self
            .accepted_rows
            .iter()
            .position(|&row| row == source_index.row())
        {
            Some(proxy_row) => ModelIndex::new(proxy_row as i32, 0),
            None => ModelIndex::invalid(),
        }
    }

    pub fn take_events(&mut self) -> Vec<ModelEvent> {
        std::mem::take(&mut self.events)
    }
}

impl Default for TimeZoneFilterProxy {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for TimeZoneFilterProxy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TimeZoneFilterProxy")
            .field("filter_string", &self.filter_string)
            .field("has_source_model", &self.source_model.is_some())
            .field("accepted_rows", &self.accepted_rows.len())
            .finish()
    }
}

#[derive(Clone, Debug)]
pub struct TimeZoneModel {
    data: Vec<String>,
    events: Vec<ModelEvent>,
}

impl TimeZoneModel {
    pub fn new() -> Self {
        let mut model = Self {
            data: Vec::new(),
            events: Vec::new(),
        };
        model.update();
        model
    }

    pub fn row_count(&self, _parent: ModelIndex) -> i32 {
        self.data.len() as i32
    }

    pub fn data(&self, index: ModelIndex, role: i32) -> ModelValue {
        if index.is_valid() && index.column() == 0 && role == TIME_ZONE_ID_ROLE {
            if let Ok(row) = usize::try_from(index.row()) {
                if let Some(id) = self.data.get(row) {
                    return ModelValue::String(id.clone());
                }
            }
        }
        ModelValue::None
    }

    pub fn update(&mut self) {
        self.events.push(ModelEvent::ModelAboutToBeReset);
        self.data.clear();

        let local_zone_id = system_time_zone_id().unwrap_or_else(|| "UTC".to_owned());
        self.data.push(local_zone_id);

        let system_time_zones = available_time_zone_ids();
        self.data.extend(system_time_zones);

        self.events.push(ModelEvent::ModelReset);
    }

    pub fn role_names(&self) -> HashMap<i32, String> {
        HashMap::from([(TIME_ZONE_ID_ROLE, TIME_ZONE_ID_ROLE_NAME.to_owned())])
    }

    pub fn time_zones(&self) -> &[String] {
        &self.data
    }

    pub fn take_events(&mut self) -> Vec<ModelEvent> {
        std::mem::take(&mut self.events)
    }
}

impl Default for TimeZoneModel {
    fn default() -> Self {
        Self::new()
    }
}

impl TimeZoneSourceModel for TimeZoneModel {
    fn row_count(&self, parent: ModelIndex) -> i32 {
        TimeZoneModel::row_count(self, parent)
    }

    fn data(&self, index: ModelIndex, role: i32) -> ModelValue {
        TimeZoneModel::data(self, index, role)
    }

    fn role_names(&self) -> HashMap<i32, String> {
        TimeZoneModel::role_names(self)
    }
}

impl TimeZoneSourceModel for Mutex<TimeZoneModel> {
    fn row_count(&self, parent: ModelIndex) -> i32 {
        self.lock()
            .unwrap_or_else(|e| e.into_inner())
            .row_count(parent)
    }

    fn data(&self, index: ModelIndex, role: i32) -> ModelValue {
        self.lock()
            .unwrap_or_else(|e| e.into_inner())
            .data(index, role)
    }

    fn role_names(&self) -> HashMap<i32, String> {
        self.lock().unwrap_or_else(|e| e.into_inner()).role_names()
    }
}

fn timezone_database_root() -> Option<PathBuf> {
    if let Some(tzdir) = env::var_os("TZDIR") {
        let dir = PathBuf::from(tzdir);
        if dir.is_dir() {
            return Some(dir);
        }
    }

    for candidate in [
        "/usr/share/zoneinfo",
        "/usr/share/lib/zoneinfo",
        "/etc/zoneinfo",
    ] {
        let path = Path::new(candidate);
        if path.is_dir() {
            return Some(path.to_path_buf());
        }
    }

    None
}

fn available_time_zone_ids() -> Vec<String> {
    let Some(root) = timezone_database_root() else {
        return Vec::new();
    };

    let mut available = Vec::new();
    collect_time_zone_ids(&root, &root, &mut available);
    available.sort();
    available.dedup();
    available
}

fn system_time_zone_id() -> Option<String> {
    if let Ok(value) = env::var("TZ") {
        let candidate = value.strip_prefix(':').unwrap_or(&value);
        if !candidate.is_empty() {
            if let Some(id) = normalize_time_zone_name(candidate) {
                return Some(id);
            }
        }
    }

    if let Some(database) = timezone_database_root() {
        if let (Ok(canonical_db), Ok(localtime)) = (
            fs::canonicalize(&database),
            fs::canonicalize("/etc/localtime"),
        ) {
            if let Ok(relative) = localtime.strip_prefix(&canonical_db) {
                if is_time_zone_file(&localtime) {
                    return Some(
                        relative
                            .to_string_lossy()
                            .replace(std::path::MAIN_SEPARATOR, "/"),
                    );
                }
            }
        }
    }

    fs::read_to_string("/etc/timezone")
        .ok()
        .and_then(|name| normalize_time_zone_name(name.trim()))
}

fn normalize_time_zone_name(candidate: &str) -> Option<String> {
    let database = timezone_database_root()?;
    let candidate_path = Path::new(candidate);
    if candidate_path.is_absolute() {
        let canonical_db = fs::canonicalize(&database).ok()?;
        let canonical = fs::canonicalize(candidate_path).ok()?;
        let relative = canonical.strip_prefix(&canonical_db).ok()?;
        if is_time_zone_file(&canonical) {
            return Some(
                relative
                    .to_string_lossy()
                    .replace(std::path::MAIN_SEPARATOR, "/"),
            );
        }
        return None;
    }

    let name = candidate.trim_start_matches('/');
    if name.is_empty()
        || name
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return None;
    }

    let path = database.join(name);
    if path.is_file() && is_time_zone_file(&path) {
        Some(name.to_owned())
    } else {
        None
    }
}

fn collect_time_zone_ids(root: &Path, directory: &Path, output: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(relative) = path.strip_prefix(root) else {
            continue;
        };
        let Ok(file_type) = entry.file_type() else {
            continue;
        };

        if relative.components().count() == 1 {
            let name = entry.file_name();
            if name == "posix" || name == "right" || name == "localtime" || name == "posixrules" {
                continue;
            }
        }

        if file_type.is_dir() {
            collect_time_zone_ids(root, &path, output);
            continue;
        }

        if !file_type.is_file() && !(file_type.is_symlink() && path.is_file()) {
            continue;
        }

        let Some(name) = relative.to_str() else {
            continue;
        };
        if is_time_zone_file(&path) {
            output.push(name.replace(std::path::MAIN_SEPARATOR, "/"));
        }
    }
}

fn is_time_zone_file(path: &Path) -> bool {
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let mut magic = [0u8; 4];
    file.read_exact(&mut magic).is_ok() && &magic == b"TZif"
}

#[cfg(test)]
mod tests {
    use super::*;

    struct SampleModel(Vec<String>);

    impl TimeZoneSourceModel for SampleModel {
        fn row_count(&self, _parent: ModelIndex) -> i32 {
            self.0.len() as i32
        }

        fn data(&self, index: ModelIndex, role: i32) -> ModelValue {
            if index.is_valid() && index.column() == 0 && role == TIME_ZONE_ID_ROLE {
                if let Some(id) = self.0.get(index.row() as usize) {
                    return ModelValue::String(id.clone());
                }
            }
            ModelValue::None
        }

        fn role_names(&self) -> HashMap<i32, String> {
            HashMap::from([(TIME_ZONE_ID_ROLE, TIME_ZONE_ID_ROLE_NAME.to_owned())])
        }
    }

    #[test]
    fn filter_is_case_insensitive_and_empty_filter_accepts_all() {
        let model = Arc::new(SampleModel(vec![
            "America/Toronto".to_owned(),
            "Europe/Paris".to_owned(),
        ]));
        let mut filter = TimeZoneFilterProxy::new();
        filter.set_source_model(Some(model));

        assert_eq!(filter.row_count(ModelIndex::invalid()), 2);
        filter.set_filter_string("tOrOn");
        assert_eq!(filter.row_count(ModelIndex::invalid()), 1);
        assert_eq!(
            filter.data(ModelIndex::new(0, 0), TIME_ZONE_ID_ROLE),
            ModelValue::String("America/Toronto".to_owned())
        );
        assert_eq!(
            filter.map_to_source(ModelIndex::new(0, 0)),
            ModelIndex::new(0, 0)
        );
        filter.set_filter_string("not-a-zone");
        assert_eq!(filter.row_count(ModelIndex::invalid()), 0);
    }

    #[test]
    fn filter_accepts_row_without_source_model_matches_qt() {
        let mut filter = TimeZoneFilterProxy::new();
        filter.set_filter_string("Europe");
        assert!(filter.filter_accepts_row(0, ModelIndex::invalid()));
    }

    #[test]
    fn model_exposes_only_timezone_id_role() {
        let model = TimeZoneModel {
            data: vec!["Etc/UTC".to_owned()],
            events: Vec::new(),
        };

        assert_eq!(model.row_count(ModelIndex::invalid()), 1);
        assert_eq!(
            model.data(ModelIndex::new(0, 0), TIME_ZONE_ID_ROLE),
            ModelValue::String("Etc/UTC".to_owned())
        );
        assert_eq!(model.data(ModelIndex::new(0, 0), 0), ModelValue::None);
        assert_eq!(
            model
                .role_names()
                .get(&TIME_ZONE_ID_ROLE)
                .map(String::as_str),
            Some("timeZoneId")
        );
    }
}
