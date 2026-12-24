// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Folio homescreen layout persistence, multi-cell resizable folders (`1x1`, `2x1`, `2x2`),
//! and collision reflow.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlacedEntry {
    pub storage_id: String,
    /// Set for folders; `apps` then holds the storage ids inside.
    pub is_folder: bool,
    pub name: String,
    pub apps: Vec<String>,
    pub page: i32,
    pub row: i32,
    pub column: i32,
    /// Grid column span (`1` or `2` for folders; always `1` for apps).
    pub span_cols: i32,
    /// Grid row span (`1` or `2` for folders; always `1` for apps).
    pub span_rows: i32,
}

impl Default for PlacedEntry {
    fn default() -> Self {
        Self {
            storage_id: String::new(),
            is_folder: false,
            name: String::new(),
            apps: Vec::new(),
            page: 0,
            row: 0,
            column: 0,
            span_cols: 1,
            span_rows: 1,
        }
    }
}

impl PlacedEntry {
    pub fn eff_span_cols(&self) -> i32 {
        if self.is_folder {
            normalize_folder_span(self.span_cols, self.span_rows).0
        } else {
            1
        }
    }

    pub fn eff_span_rows(&self) -> i32 {
        if self.is_folder {
            normalize_folder_span(self.span_cols, self.span_rows).1
        } else {
            1
        }
    }

    /// Returns true if this entry covers `(page, row, col)`.
    pub fn covers(&self, page: i32, row: i32, col: i32) -> bool {
        self.page == page
            && row >= self.row
            && row < self.row + self.eff_span_rows()
            && col >= self.column
            && col < self.column + self.eff_span_cols()
    }

    /// Returns true if two entries overlap on any cell on the same page.
    pub fn overlaps(&self, other: &PlacedEntry) -> bool {
        if self.page != other.page {
            return false;
        }
        let a_r1 = self.row + self.eff_span_rows();
        let a_c1 = self.column + self.eff_span_cols();
        let b_r1 = other.row + other.eff_span_rows();
        let b_c1 = other.column + other.eff_span_cols();
        self.row < b_r1 && other.row < a_r1 && self.column < b_c1 && other.column < a_c1
    }
}

/// Normalizes folder span to any positive grid rectangle (`1..=12` cols x `1..=12` rows).
/// Actual upper bounds are clamped to `(grid_cols, grid_rows)` by `resize_folder` and `reflow_for_grid`.
pub fn normalize_folder_span(span_cols: i32, span_rows: i32) -> (i32, i32) {
    (span_cols.clamp(1, 12), span_rows.clamp(1, 12))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FolioLayout {
    pub favourites: Vec<String>,
    pub placed: Vec<PlacedEntry>,
}

impl FolioLayout {
    pub fn page_count(&self) -> i32 {
        self.placed
            .iter()
            .map(|entry| entry.page + 1)
            .max()
            .unwrap_or(1)
            .max(1)
    }

    /// Returns the index of the entry covering `(page, row, col)`, if any.
    pub fn cell_occupied(&self, page: i32, row: i32, col: i32) -> Option<usize> {
        self.placed
            .iter()
            .position(|entry| entry.covers(page, row, col))
    }

    /// Checks whether a rectangle `(page, row..row+sr, col..col+sc)` is inside grid bounds
    /// and free of any entry other than `ignore_idx`.
    pub fn rect_is_free(
        &self,
        page: i32,
        row: i32,
        col: i32,
        sc: i32,
        sr: i32,
        grid_cols: i32,
        grid_rows: i32,
        ignore_idx: Option<usize>,
    ) -> bool {
        if row < 0 || col < 0 || col + sc > grid_cols || row + sr > grid_rows {
            return false;
        }
        let probe = PlacedEntry {
            is_folder: sc > 1 || sr > 1,
            page,
            row,
            column: col,
            span_cols: sc,
            span_rows: sr,
            ..Default::default()
        };
        for (idx, entry) in self.placed.iter().enumerate() {
            if Some(idx) == ignore_idx {
                continue;
            }
            if probe.overlaps(entry) {
                return false;
            }
        }
        true
    }

    /// Finds the first free slot for an item of size `(sc, sr)`, starting at `start_page`.
    pub fn find_free_slot(
        &self,
        start_page: i32,
        sc: i32,
        sr: i32,
        grid_cols: i32,
        grid_rows: i32,
        ignore_idx: Option<usize>,
    ) -> (i32, i32, i32) {
        let start_page = start_page.max(0);
        let max_search_page = self.page_count().max(start_page + 1) + 4;
        for page in start_page..=max_search_page {
            for row in 0..=(grid_rows - sr).max(0) {
                for col in 0..=(grid_cols - sc).max(0) {
                    if self.rect_is_free(page, row, col, sc, sr, grid_cols, grid_rows, ignore_idx) {
                        return (page, row, col);
                    }
                }
            }
        }
        (max_search_page + 1, 0, 0)
    }

    /// Resizes folder at `index` to `(new_sc, new_sr)` (`1x1`, `2x1`, or `2x2`), keeping it
    /// inside grid bounds and smoothly reflowing any colliding entries to free cells
    /// (same page first, or next page if full). Preserves indices in `self.placed`.
    pub fn resize_folder(
        &mut self,
        index: usize,
        new_sc: i32,
        new_sr: i32,
        grid_cols: i32,
        grid_rows: i32,
    ) -> bool {
        let grid_cols = grid_cols.max(2);
        let grid_rows = grid_rows.max(2);
        let Some(entry) = self.placed.get(index) else {
            return false;
        };
        if !entry.is_folder {
            return false;
        }
        let (sc, sr) = normalize_folder_span(new_sc.min(grid_cols), new_sr.min(grid_rows));
        let anchor_page = entry.page.max(0);
        let anchor_col = entry.column.clamp(0, (grid_cols - sc).max(0));
        let anchor_row = entry.row.clamp(0, (grid_rows - sr).max(0));

        if let Some(target) = self.placed.get_mut(index) {
            target.page = anchor_page;
            target.column = anchor_col;
            target.row = anchor_row;
            target.span_cols = sc;
            target.span_rows = sr;
        }

        // Collect all colliding indices (other than the resized folder itself)
        let folder_snapshot = self.placed[index].clone();
        let colliding: Vec<usize> = self
            .placed
            .iter()
            .enumerate()
            .filter_map(|(i, other)| {
                if i != index && folder_snapshot.overlaps(other) {
                    Some(i)
                } else {
                    None
                }
            })
            .collect();

        // Park colliding entries temporarily off-grid so they don't block each other while reflowing
        let saved_pages: Vec<(usize, i32, i32, i32)> = colliding
            .iter()
            .map(|&i| {
                let e = &mut self.placed[i];
                let orig_page = e.page;
                let esc = e.eff_span_cols().min(grid_cols);
                let esr = e.eff_span_rows().min(grid_rows);
                e.page = -1000;
                (i, orig_page, esc, esr)
            })
            .collect();

        for (i, orig_page, esc, esr) in saved_pages {
            let (p, r, c) = self.find_free_slot(orig_page, esc, esr, grid_cols, grid_rows, Some(i));
            let e = &mut self.placed[i];
            e.page = p;
            e.row = r;
            e.column = c;
            if e.is_folder {
                e.span_cols = esc;
                e.span_rows = esr;
            }
        }
        true
    }

    /// Ensures every placed item fits within `(grid_cols, grid_rows)` with zero overlaps
    /// (called when the user changes Folio grid dimensions).
    pub fn reflow_for_grid(&mut self, grid_cols: i32, grid_rows: i32) {
        let grid_cols = grid_cols.max(2);
        let grid_rows = grid_rows.max(2);
        let n = self.placed.len();
        let mut needs_move = Vec::new();

        for i in 0..n {
            let e = &mut self.placed[i];
            if e.is_folder {
                let (sc, sr) = normalize_folder_span(e.span_cols.min(grid_cols), e.span_rows.min(grid_rows));
                e.span_cols = sc;
                e.span_rows = sr;
            } else {
                e.span_cols = 1;
                e.span_rows = 1;
            }
            let sc = e.eff_span_cols();
            let sr = e.eff_span_rows();
            let oob = e.page < 0
                || e.row < 0
                || e.column < 0
                || e.column + sc > grid_cols
                || e.row + sr > grid_rows;
            let overlaps_prior = (0..i).any(|j| {
                !needs_move.contains(&j) && self.placed[i].overlaps(&self.placed[j])
            });
            if oob || overlaps_prior {
                needs_move.push(i);
            }
        }

        let parked: Vec<(usize, i32, i32, i32)> = needs_move
            .into_iter()
            .map(|i| {
                let e = &mut self.placed[i];
                let orig_page = e.page.max(0);
                let sc = e.eff_span_cols();
                let sr = e.eff_span_rows();
                e.page = -1000;
                (i, orig_page, sc, sr)
            })
            .collect();

        for (i, orig_page, sc, sr) in parked {
            let (p, r, c) = self.find_free_slot(orig_page, sc, sr, grid_cols, grid_rows, Some(i));
            let e = &mut self.placed[i];
            e.page = p;
            e.row = r;
            e.column = c;
        }
    }

    /// Builds a clean default homescreen & favourites layout populated with installed
    /// Rustma apps (used only when the user has not customized their layout yet).
    /// Stock Rustma apps (RustSMS, RustPhone, RustCalc, etc.) are grouped into a
    /// neat "System Apps" folder right on the main homescreen.
    pub fn default_rustma_layout(available_ids: &[String], grid_cols: i32, grid_rows: i32) -> Self {
        let has = |id: &str| available_ids.iter().any(|a| a == id);
        let cols = grid_cols.max(4);
        let rows = grid_rows.max(4);

        let dock_candidates = [
            "org.rustma.dialer.desktop",
            "org.rustma.spacebar.desktop",
            "org.rustma.angelfish.desktop",
            "org.rustma.dolphin.desktop",
            "org.rustma.qmlkonsole.desktop",
        ];
        let favourites: Vec<String> = dock_candidates
            .iter()
            .filter(|id| has(id))
            .take(cols.min(5) as usize)
            .map(|id| (*id).to_owned())
            .collect();

        let mut layout = FolioLayout {
            favourites,
            placed: Vec::new(),
        };

        // Top-level everyday apps on Page 0 alongside the "System Apps" folder.
        let top_level_apps = [
            "org.rustma.angelfish.desktop",
            "org.rustma.dolphin.desktop",
            "org.rustma.qmlkonsole.desktop",
            "org.rustma.settings.desktop",
        ];

        // Stock Rustma apps grouped cleanly into the "System Apps" folder on the homescreen.
        let system_folder_apps: Vec<String> = [
            "org.rustma.spacebar.desktop",
            "org.rustma.dialer.desktop",
            "org.rustma.phonebook.desktop",
            "org.rustma.kcalc.desktop",
            "org.rustma.kclock.desktop",
            "org.rustma.kweather.desktop",
            "org.rustma.koko.desktop",
            "org.rustma.marknote.desktop",
            "org.rustma.kwrite.desktop",
            "org.rustma.okteta.desktop",
            "org.rustma.files.desktop",
            "org.rustma.ark.desktop",
            "org.rustma.spectacle.desktop",
            "org.rustma.haruna.desktop",
            "org.rustma.krecorder.desktop",
            "org.rustma.kdeconnect.desktop",
            "org.rustma.partitionmanager.desktop",
            "org.rustma.sysmon.desktop",
            "org.rustma.editor.desktop",
        ]
        .iter()
        .filter(|id| has(id))
        .map(|id| (*id).to_owned())
        .collect();

        if system_folder_apps.len() >= 2 {
            layout.placed.push(PlacedEntry {
                is_folder: true,
                name: "System Apps".to_owned(),
                apps: system_folder_apps,
                page: 0,
                row: 0,
                column: 0,
                span_cols: 2,
                span_rows: 2,
                ..Default::default()
            });
        } else if let Some(single) = system_folder_apps.into_iter().next() {
            layout.placed.push(PlacedEntry {
                storage_id: single,
                page: 0,
                row: 0,
                column: 0,
                span_cols: 1,
                span_rows: 1,
                ..Default::default()
            });
        }

        for id in top_level_apps {
            if !has(id) {
                continue;
            }
            let (page, row, col) = layout.find_free_slot(0, 1, 1, cols, rows, None);
            layout.placed.push(PlacedEntry {
                storage_id: id.to_owned(),
                page,
                row,
                column: col,
                span_cols: 1,
                span_rows: 1,
                ..Default::default()
            });
        }

        layout
    }

    pub fn from_json_str(text: &str) -> Self {
        let mut layout = FolioLayout::default();
        let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
            return layout;
        };
        if let Some(list) = value.get("favourites").and_then(|v| v.as_array()) {
            layout.favourites = list
                .iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect();
        }
        if let Some(list) = value.get("placed").and_then(|v| v.as_array()) {
            for entry in list {
                let id = entry.get("storage_id").and_then(|v| v.as_str());
                let page = entry.get("page").and_then(|v| v.as_i64());
                let row = entry.get("row").and_then(|v| v.as_i64());
                let column = entry.get("column").and_then(|v| v.as_i64());
                if let (Some(id), Some(page), Some(row), Some(column)) = (id, page, row, column) {
                    layout.placed.push(PlacedEntry {
                        storage_id: id.to_owned(),
                        page: page as i32,
                        row: row as i32,
                        column: column as i32,
                        span_cols: 1,
                        span_rows: 1,
                        ..Default::default()
                    });
                } else if let (Some(folder), Some(page), Some(row), Some(column)) =
                    (entry.get("folder"), page, row, column)
                {
                    let name = folder.get("name").and_then(|v| v.as_str()).unwrap_or("Folder");
                    let apps = folder
                        .get("apps")
                        .and_then(|v| v.as_array())
                        .map(|list| list.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
                        .unwrap_or_default();
                    let raw_sc = folder
                        .get("span_cols")
                        .or_else(|| entry.get("span_cols"))
                        .and_then(|v| v.as_i64())
                        .unwrap_or(1) as i32;
                    let raw_sr = folder
                        .get("span_rows")
                        .or_else(|| entry.get("span_rows"))
                        .and_then(|v| v.as_i64())
                        .unwrap_or(1) as i32;
                    let (span_cols, span_rows) = normalize_folder_span(raw_sc, raw_sr);
                    layout.placed.push(PlacedEntry {
                        is_folder: true,
                        name: name.to_owned(),
                        apps,
                        page: page as i32,
                        row: row as i32,
                        column: column as i32,
                        span_cols,
                        span_rows,
                        ..Default::default()
                    });
                }
            }
        }
        layout
    }

    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        let value = serde_json::json!({
            "favourites": self.favourites,
            "placed": self.placed.iter().map(|entry| if entry.is_folder {
                let (sc, sr) = normalize_folder_span(entry.span_cols, entry.span_rows);
                serde_json::json!({
                    "folder": {
                        "name": entry.name,
                        "apps": entry.apps,
                        "span_cols": sc,
                        "span_rows": sr,
                    },
                    "page": entry.page,
                    "row": entry.row,
                    "column": entry.column,
                })
            } else {
                serde_json::json!({
                    "storage_id": entry.storage_id,
                    "page": entry.page,
                    "row": entry.row,
                    "column": entry.column,
                })
            }).collect::<Vec<_>>(),
        });
        serde_json::to_string_pretty(&value)
    }
}

pub fn layout_path() -> Option<PathBuf> {
    let base = env::var_os("XDG_CONFIG_HOME")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;
    Some(base.join("plasma-mobile-rust").join("folio-layout.json"))
}

pub fn load_layout_from(path: &Path) -> FolioLayout {
    match fs::read_to_string(path) {
        Ok(text) => FolioLayout::from_json_str(&text),
        Err(_) => FolioLayout::default(),
    }
}

pub fn load_layout() -> FolioLayout {
    layout_path()
        .map(|p| load_layout_from(&p))
        .unwrap_or_default()
}

pub fn save_layout(layout: &FolioLayout) {
    let Some(path) = layout_path() else {
        return;
    };
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if let Ok(text) = layout.to_json_pretty() {
        if let Err(error) = fs::write(&path, text) {
            eprintln!("Could not save the Folio layout to {}: {error}", path.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app_entry(id: &str, page: i32, row: i32, col: i32) -> PlacedEntry {
        PlacedEntry {
            storage_id: id.into(),
            page,
            row,
            column: col,
            ..Default::default()
        }
    }

    fn folder_entry(name: &str, apps: &[&str], page: i32, row: i32, col: i32) -> PlacedEntry {
        PlacedEntry {
            is_folder: true,
            name: name.into(),
            apps: apps.iter().map(|s| (*s).to_owned()).collect(),
            page,
            row,
            column: col,
            span_cols: 1,
            span_rows: 1,
            ..Default::default()
        }
    }

    #[test]
    fn folder_resize_2x1_and_2x2_reflows_colliding_items() {
        let mut layout = FolioLayout {
            favourites: vec![],
            placed: vec![
                folder_entry("Tools", &["a.desktop", "b.desktop", "c.desktop", "d.desktop"], 0, 0, 0),
                app_entry("e.desktop", 0, 0, 1),
                app_entry("f.desktop", 0, 1, 0),
                app_entry("g.desktop", 0, 1, 1),
            ],
        };

        // Resize to 2x1: e.desktop at (0,1) collides and must move away
        assert!(layout.resize_folder(0, 2, 1, 4, 6));
        assert_eq!((layout.placed[0].span_cols, layout.placed[0].span_rows), (2, 1));
        assert_eq!(layout.cell_occupied(0, 0, 0), Some(0));
        assert_eq!(layout.cell_occupied(0, 0, 1), Some(0));
        assert!(!layout.placed[0].overlaps(&layout.placed[1]));
        assert_eq!((layout.placed[1].page, layout.placed[1].row, layout.placed[1].column), (0, 0, 2));

        // Resize to 1x2: f.desktop (1,0) collides and must move away cleanly
        assert!(layout.resize_folder(0, 1, 2, 4, 6));
        assert_eq!((layout.placed[0].span_cols, layout.placed[0].span_rows), (1, 2));
        assert_eq!(layout.cell_occupied(0, 0, 0), Some(0));
        assert_eq!(layout.cell_occupied(0, 1, 0), Some(0));

        // Resize to 4x2 (half-screen wide folder): all colliding items must reflow cleanly
        assert!(layout.resize_folder(0, 4, 2, 4, 6));
        assert_eq!((layout.placed[0].span_cols, layout.placed[0].span_rows), (4, 2));
        for c in 0..4 {
            for r in 0..2 {
                assert_eq!(layout.cell_occupied(0, r, c), Some(0));
            }
        }
        for i in 0..layout.placed.len() {
            for j in (i + 1)..layout.placed.len() {
                assert!(
                    !layout.placed[i].overlaps(&layout.placed[j]),
                    "entries {i} and {j} overlap after 4x2 resize: {:?} vs {:?}",
                    layout.placed[i],
                    layout.placed[j]
                );
            }
        }

        // Resize to 2x2: colliding neighbors must move cleanly
        assert!(layout.resize_folder(0, 2, 2, 4, 6));
        assert_eq!((layout.placed[0].span_cols, layout.placed[0].span_rows), (2, 2));
        for i in 0..layout.placed.len() {
            for j in (i + 1)..layout.placed.len() {
                assert!(
                    !layout.placed[i].overlaps(&layout.placed[j]),
                    "entries {i} and {j} overlap: {:?} vs {:?}",
                    layout.placed[i],
                    layout.placed[j]
                );
            }
        }
    }

    #[test]
    fn folder_resize_at_bottom_right_edge_clamps_anchor_into_bounds() {
        let mut layout = FolioLayout {
            favourites: vec![],
            placed: vec![
                folder_entry("Media", &["a.desktop", "b.desktop"], 0, 5, 3),
                app_entry("c.desktop", 0, 4, 2),
            ],
        };
        // In a 4x6 grid, (row=5, col=3) resized to 2x2 must clamp anchor to (row=4, col=2)
        // and shift c.desktop out of the way.
        assert!(layout.resize_folder(0, 2, 2, 4, 6));
        assert_eq!((layout.placed[0].row, layout.placed[0].column), (4, 2));
        assert_eq!((layout.placed[0].span_cols, layout.placed[0].span_rows), (2, 2));
        assert!(!layout.placed[0].overlaps(&layout.placed[1]));
        assert!(layout.placed[1].row < 6 && layout.placed[1].column < 4);
    }

    #[test]
    fn json_roundtrip_persists_span_and_defaults_legacy() {
        let mut layout = FolioLayout {
            favourites: vec!["fav.desktop".into()],
            placed: vec![
                PlacedEntry {
                    is_folder: true,
                    name: "Social".into(),
                    apps: vec!["a.desktop".into(), "b.desktop".into()],
                    page: 0,
                    row: 1,
                    column: 2,
                    span_cols: 2,
                    span_rows: 1,
                    ..Default::default()
                },
                app_entry("x.desktop", 0, 0, 0),
            ],
        };
        let json = layout.to_json_pretty().unwrap();
        let loaded = FolioLayout::from_json_str(&json);
        assert_eq!(loaded, layout);

        // Legacy folder JSON without span_cols/span_rows defaults to 1x1
        let legacy = r#"{"favourites":[],"placed":[{"folder":{"name":"Old","apps":["a.desktop"]},"page":0,"row":0,"column":0}]}"#;
        let parsed = FolioLayout::from_json_str(legacy);
        assert_eq!(parsed.placed.len(), 1);
        assert_eq!((parsed.placed[0].span_cols, parsed.placed[0].span_rows), (1, 1));

        // Reflow when shrinking grid from 5x6 -> 4x5
        layout.placed[1].column = 4;
        layout.placed[1].row = 5;
        layout.reflow_for_grid(4, 5);
        assert!(layout.placed[1].column < 4 && layout.placed[1].row < 5);
        assert!(!layout.placed[0].overlaps(&layout.placed[1]));
    }

    #[test]
    fn default_rustma_layout_places_system_apps_folder_and_dock() {
        let ids: Vec<String> = [
            "org.rustma.dialer.desktop",
            "org.rustma.spacebar.desktop",
            "org.rustma.angelfish.desktop",
            "org.rustma.qmlkonsole.desktop",
            "org.rustma.dolphin.desktop",
            "org.rustma.kcalc.desktop",
            "org.rustma.kdeconnect.desktop",
            "org.rustma.partitionmanager.desktop",
            "org.rustma.editor.desktop",
            "org.rustma.krecorder.desktop",
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
        let layout = FolioLayout::default_rustma_layout(&ids, 4, 6);
        assert_eq!(layout.favourites.len(), 4);
        assert!(layout.placed.iter().any(|e| e.storage_id == "org.rustma.angelfish.desktop"));
        assert!(layout.placed.iter().any(|e| {
            e.is_folder
                && e.name == "System Apps"
                && e.span_cols == 2
                && e.span_rows == 2
                && e.apps.iter().any(|a| a == "org.rustma.spacebar.desktop")
                && e.apps.iter().any(|a| a == "org.rustma.kcalc.desktop")
        }));
    }
}
