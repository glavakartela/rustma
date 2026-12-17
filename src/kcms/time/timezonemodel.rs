// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2014 Kai Uwe Broulik &lt;kde@privat.broulik.de&gt;
// SPDX-FileCopyrightText: 2014 Martin Klapetek &lt;mklapetek@kde.org&gt;
// SPDX-License-Identifier: GPL-2.0-or-later

use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

pub const TIME_ZONE_ID_ROLE: i32 = 257;
pub const REGION_ROLE: i32 = 258;
pub const CITY_ROLE: i32 = 259;
pub const COMMENT_ROLE: i32 = 260;
pub const CHECKED_ROLE: i32 = 261;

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
    Bool(bool),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelEvent {
    ModelAboutToBeReset,
    ModelReset,
    DataChanged { first: usize, last: usize },
    SelectedTimeZonesChanged,
    FilterInvalidated,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TimeZoneData {
    pub id: String,
    pub region: String,
    pub city: String,
    pub comment: String,
    pub checked: bool,
    pub offset_from_utc: i32,
}

#[derive(Clone, Debug)]
struct ZoneEntry {
    id: String,
    country_code: String,
    comment: String,
}

pub trait TimeZoneSourceModel {
    fn row_count(&self, parent: ModelIndex) -> i32;
    fn data(&self, index: ModelIndex, role: i32) -> ModelValue;
}

pub struct TimeZoneFilterProxy {
    filter_string: String,
    source_model: Option<Arc<dyn TimeZoneSourceModel>>,
    events: Vec<ModelEvent>,
    filter_string_changed_handlers: Vec<Box<dyn FnMut() + Send>>,
}

impl TimeZoneFilterProxy {
    pub fn new() -> Self {
        Self {
            filter_string: String::new(),
            source_model: None,
            events: Vec::new(),
            filter_string_changed_handlers: Vec::new(),
        }
    }

    pub fn filter_string(&self) -> &str {
        &self.filter_string
    }

    pub fn set_filter_string(&mut self, filter_string: impl Into<String>) {
        self.filter_string = filter_string.into();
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
        match &self.source_model {
            Some(model) => self.filter_accepts_row_in(model.as_ref(), source_row, source_parent),
            None => true,
        }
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
        if source_row < 0 {
            return false;
        }

        let index = ModelIndex::new(source_row, 0);
        let needle = self.filter_string.to_lowercase();
        [CITY_ROLE, REGION_ROLE, COMMENT_ROLE].iter().any(|role| {
            matches!(model.data(index, *role), ModelValue::String(text)
                if text.to_lowercase().contains(&needle))
        })
    }

    pub fn invalidate_filter(&mut self) {
        self.events.push(ModelEvent::FilterInvalidated);
    }

    pub fn row_count(&self, parent: ModelIndex) -> i32 {
        if parent.is_valid() {
            return 0;
        }
        let Some(model) = &self.source_model else {
            return 0;
        };
        let count = model.row_count(ModelIndex::invalid()).max(0);
        (0..count)
            .filter(|row| self.filter_accepts_row(*row, ModelIndex::invalid()))
            .count()
            .min(i32::MAX as usize) as i32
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

impl std::fmt::Debug for TimeZoneFilterProxy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TimeZoneFilterProxy")
            .field("filter_string", &self.filter_string)
            .field("has_source_model", &self.source_model.is_some())
            .finish()
    }
}

pub struct TimeZoneModel {
    data: Vec<TimeZoneData>,
    offset_data: HashMap<String, i32>,
    selected_time_zones: Vec<String>,
    events: Vec<ModelEvent>,
    selected_time_zones_changed_handlers: Vec<Box<dyn FnMut() + Send>>,
}

impl TimeZoneModel {
    pub fn new() -> Self {
        let mut model = Self::default();
        model.update();
        model
    }

    pub fn row_count(&self, parent: ModelIndex) -> i32 {
        if parent.is_valid() {
            0
        } else {
            self.data.len().min(i32::MAX as usize) as i32
        }
    }

    pub fn data(&self, index: ModelIndex, role: i32) -> ModelValue {
        if !index.is_valid() || index.column != 0 {
            return ModelValue::None;
        }
        let Ok(row) = usize::try_from(index.row) else {
            return ModelValue::None;
        };
        let Some(zone) = self.data.get(row) else {
            return ModelValue::None;
        };
        match role {
            TIME_ZONE_ID_ROLE => ModelValue::String(zone.id.clone()),
            REGION_ROLE => ModelValue::String(zone.region.clone()),
            CITY_ROLE => ModelValue::String(if zone.city.is_empty() {
                zone.id.clone()
            } else {
                zone.city.clone()
            }),
            COMMENT_ROLE => ModelValue::String(zone.comment.clone()),
            CHECKED_ROLE => ModelValue::Bool(zone.checked),
            _ => ModelValue::None,
        }
    }

    pub fn set_data(&mut self, index: ModelIndex, value: ModelValue, role: i32) -> bool {
        if !index.is_valid() || index.column != 0 || role != CHECKED_ROLE {
            return false;
        }
        let ModelValue::Bool(checked) = value else {
            return false;
        };
        let Ok(row_index) = usize::try_from(index.row) else {
            return false;
        };
        let Some(row) = self.data.get_mut(row_index) else {
            return false;
        };

        row.checked = checked;
        let id = row.id.clone();
        let offset = row.offset_from_utc;
        self.events.push(ModelEvent::DataChanged {
            first: row_index,
            last: row_index,
        });

        if checked {
            self.selected_time_zones.push(id.clone());
            self.offset_data.insert(id, offset);
        } else {
            self.selected_time_zones.retain(|selected| selected != &id);
            self.offset_data.remove(&id);
        }
        self.sort_time_zones();
        self.emit_selected_time_zones_changed();
        true
    }

    pub fn update(&mut self) {
        self.events.push(ModelEvent::ModelAboutToBeReset);
        self.data.clear();

        let mut keys = Vec::new();
        let mut zones_by_key = HashMap::new();
        for zone in available_zone_entries() {
            let parts: Vec<&str> = zone.id.split('/').collect();
            let city = parts.last().copied().unwrap_or(&zone.id);
            let continent = parts.first().copied().unwrap_or(&zone.id);
            let key = format!("{city}|{}|{continent}", zone.country_code);
            keys.push(key.clone());
            zones_by_key.insert(key, zone);
        }
        keys.sort_by(|left: &String, right: &String| {
            left.to_lowercase().cmp(&right.to_lowercase())
        });

        for key in keys {
            let Some(zone) = zones_by_key.remove(&key) else {
                continue;
            };
            let mut fields = key.splitn(3, '|');
            let city = fields.next().unwrap_or_default();
            let country = fields.next().unwrap_or_default();
            let continent = fields.next().unwrap_or_default();
            self.data.push(TimeZoneData {
                id: zone.id.clone(),
                // BLOCKED(port): KDE TimezonesI18n and QLocale localized city,
                // continent and territory data are unavailable in this crate.
                region: if country.is_empty() {
                    String::new()
                } else {
                    format!("{continent}/{country}")
                },
                city: city.to_owned(),
                comment: zone.comment,
                checked: false,
                offset_from_utc: offset_from_utc(&zone.id).unwrap_or_default(),
            });
        }
        self.events.push(ModelEvent::ModelReset);
    }

    pub fn set_selected_time_zones(&mut self, selected_time_zones: &[String]) {
        self.selected_time_zones = selected_time_zones.to_vec();
        for row_index in 0..self.data.len() {
            if self.selected_time_zones.contains(&self.data[row_index].id) {
                self.data[row_index].checked = true;
                self.offset_data.insert(
                    self.data[row_index].id.clone(),
                    self.data[row_index].offset_from_utc,
                );
                self.events.push(ModelEvent::DataChanged {
                    first: row_index,
                    last: row_index,
                });
            }
        }
        self.sort_time_zones();
    }

    pub fn select_local_time_zone(&mut self) {
        self.data[0].checked = true;
        let id = self.data[0].id.clone();
        self.events
            .push(ModelEvent::DataChanged { first: 0, last: 0 });
        self.selected_time_zones.push(id);
        self.emit_selected_time_zones_changed();
    }

    pub fn selected_time_zones(&self) -> &[String] {
        &self.selected_time_zones
    }

    pub fn rows(&self) -> &[TimeZoneData] {
        &self.data
    }

    pub fn role_names() -> HashMap<i32, String> {
        HashMap::from([
            (TIME_ZONE_ID_ROLE, "timeZoneId".to_owned()),
            (REGION_ROLE, "region".to_owned()),
            (CITY_ROLE, "city".to_owned()),
            (COMMENT_ROLE, "comment".to_owned()),
            (CHECKED_ROLE, "checked".to_owned()),
        ])
    }

    pub fn take_events(&mut self) -> Vec<ModelEvent> {
        std::mem::take(&mut self.events)
    }

    pub fn on_selected_time_zones_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.selected_time_zones_changed_handlers
            .push(Box::new(handler));
    }

    fn emit_selected_time_zones_changed(&mut self) {
        self.events.push(ModelEvent::SelectedTimeZonesChanged);
        for handler in &mut self.selected_time_zones_changed_handlers {
            handler();
        }
    }

    fn sort_time_zones(&mut self) {
        let offsets = &self.offset_data;
        self.selected_time_zones.sort_by(|left, right| {
            offsets
                .get(left)
                .copied()
                .unwrap_or_default()
                .cmp(&offsets.get(right).copied().unwrap_or_default())
        });
    }
}

impl Default for TimeZoneModel {
    fn default() -> Self {
        Self {
            data: Vec::new(),
            offset_data: HashMap::new(),
            selected_time_zones: Vec::new(),
            events: Vec::new(),
            selected_time_zones_changed_handlers: Vec::new(),
        }
    }
}

impl TimeZoneSourceModel for TimeZoneModel {
    fn row_count(&self, parent: ModelIndex) -> i32 {
        TimeZoneModel::row_count(self, parent)
    }

    fn data(&self, index: ModelIndex, role: i32) -> ModelValue {
        TimeZoneModel::data(self, index, role)
    }
}

fn available_zone_entries() -> Vec<ZoneEntry> {
    // BLOCKED(port): QTimeZone supplies all available IDs and aliases; zone.tab
    // only supplies canonical location records on systems without Qt APIs.
    let Some(table) = [
        "/usr/share/zoneinfo/zone.tab",
        "/usr/share/zoneinfo/zone1970.tab",
        "/usr/share/lib/zoneinfo/zone.tab",
    ]
    .iter()
    .find_map(|path| fs::read_to_string(Path::new(path)).ok()) else {
        return Vec::new();
    };

    table
        .lines()
        .filter(|line| !line.starts_with('#') && !line.trim().is_empty())
        .filter_map(|line| {
            let mut fields = line.splitn(4, '\t');
            let country_code = fields.next()?.to_owned();
            let _coordinates = fields.next()?;
            let id = fields.next()?.to_owned();
            let comment = fields.next().unwrap_or_default().to_owned();
            Some(ZoneEntry {
                id,
                country_code,
                comment,
            })
        })
        .collect()
}

fn offset_from_utc(zone_id: &str) -> Option<i32> {
    let output = Command::new("date")
        .arg("+%z")
        .env("TZ", format!(":{zone_id}"))
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let value = String::from_utf8(output.stdout).ok()?;
    let value = value.trim();
    if value.len() != 5 {
        return None;
    }
    let sign = match value.as_bytes()[0] {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let hours = value[1..3].parse::<i32>().ok()?;
    let minutes = value[3..5].parse::<i32>().ok()?;
    Some(sign * (hours * 3600 + minutes * 60))
}
