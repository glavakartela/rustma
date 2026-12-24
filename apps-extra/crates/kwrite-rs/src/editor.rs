// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

use rustma_extra_common::util::home_dir;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const DEFAULT_FONT_SIZE: i32 = 13;
pub const MIN_FONT_SIZE: i32 = 9;
pub const MAX_FONT_SIZE: i32 = 28;
pub const MAX_RECENT_FILES: usize = 15;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextStats {
    pub lines: usize,
    pub words: usize,
    pub chars: usize,
    pub bytes: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    pub id: u64,
    pub path: Option<PathBuf>,
    pub untitled_label: String,
    pub content: String,
    pub saved_content: String,
}

impl Document {
    pub fn new_untitled(id: u64, seq: usize) -> Self {
        let untitled_label = if seq <= 1 {
            "Untitled".to_string()
        } else {
            format!("Untitled {seq}")
        };
        Self {
            id,
            path: None,
            untitled_label,
            content: String::new(),
            saved_content: String::new(),
        }
    }

    pub fn from_file(id: u64, path: PathBuf, content: String, dirty: bool) -> Self {
        let saved_content = if dirty { String::new() } else { content.clone() };
        Self {
            id,
            path: Some(path),
            untitled_label: "Untitled".to_string(),
            content,
            saved_content,
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.content != self.saved_content
    }

    pub fn display_name(&self) -> String {
        match &self.path {
            Some(p) => p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| p.display().to_string()),
            None => self.untitled_label.clone(),
        }
    }

    pub fn tab_title(&self) -> String {
        let name = self.display_name();
        if self.is_dirty() {
            format!("{name} *")
        } else {
            name
        }
    }

    pub fn mark_saved(&mut self) {
        self.saved_content = self.content.clone();
    }

    pub fn stats(&self) -> TextStats {
        count_stats(&self.content)
    }
}

/// Counts lines, words, Unicode scalar characters, and UTF-8 bytes in `text`.
pub fn count_stats(text: &str) -> TextStats {
    let chars = text.chars().count();
    let bytes = text.len();
    let words = text.split_whitespace().count();
    let lines = if text.is_empty() {
        1
    } else {
        text.split('\n').count()
    };
    TextStats {
        lines,
        words,
        chars,
        bytes,
    }
}

/// Computes 1-based `(line, column)` for a byte offset inside `text`.
pub fn line_col_at_byte(text: &str, byte_idx: usize) -> (usize, usize) {
    let clamped = byte_idx.min(text.len());
    let mut safe = clamped;
    while safe > 0 && !text.is_char_boundary(safe) {
        safe -= 1;
    }
    let prefix = &text[..safe];
    let line = prefix.bytes().filter(|&b| b == b'\n').count() + 1;
    let col = match prefix.rfind('\n') {
        Some(pos) => prefix[pos + 1..].chars().count() + 1,
        None => prefix.chars().count() + 1,
    };
    (line, col)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchMatch {
    pub start: usize,
    pub end: usize,
}

/// Finds all non-overlapping byte ranges of `query` in `text`.
/// Always produces valid UTF-8 char boundaries even for case-insensitive Unicode text.
pub fn find_matches(text: &str, query: &str, case_sensitive: bool) -> Vec<SearchMatch> {
    if query.is_empty() || text.is_empty() {
        return Vec::new();
    }

    if case_sensitive {
        let mut matches = Vec::new();
        let mut offset = 0;
        while offset <= text.len() {
            let Some(pos) = text[offset..].find(query) else {
                break;
            };
            let start = offset + pos;
            let end = start + query.len();
            matches.push(SearchMatch { start, end });
            offset = end;
        }
        return matches;
    }

    // Build character-level folded slices so original byte spans are exact for all Unicode.
    let hay_chars: Vec<(usize, usize, String)> = text
        .char_indices()
        .map(|(idx, ch)| (idx, idx + ch.len_utf8(), ch.to_lowercase().collect()))
        .collect();
    let needle_chars: Vec<String> = query
        .chars()
        .map(|ch| ch.to_lowercase().collect())
        .collect();

    if needle_chars.is_empty() || needle_chars.len() > hay_chars.len() {
        return Vec::new();
    }

    let mut matches = Vec::new();
    let mut i = 0;
    let n = needle_chars.len();
    while i + n <= hay_chars.len() {
        let mut matched = true;
        for j in 0..n {
            if hay_chars[i + j].2 != needle_chars[j] {
                matched = false;
                break;
            }
        }
        if matched {
            matches.push(SearchMatch {
                start: hay_chars[i].0,
                end: hay_chars[i + n - 1].1,
            });
            i += n;
        } else {
            i += 1;
        }
    }
    matches
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NextMatchResult {
    pub matched: SearchMatch,
    /// 1-based index among all matches
    pub index_1based: usize,
    pub total: usize,
}

/// Finds the next match at or after `from_byte`, wrapping around to the first match if needed.
pub fn find_next(
    text: &str,
    query: &str,
    from_byte: usize,
    case_sensitive: bool,
) -> Option<NextMatchResult> {
    let matches = find_matches(text, query, case_sensitive);
    if matches.is_empty() {
        return None;
    }
    let total = matches.len();
    if let Some((idx, &m)) = matches
        .iter()
        .enumerate()
        .find(|(_, m)| m.start >= from_byte)
    {
        return Some(NextMatchResult {
            matched: m,
            index_1based: idx + 1,
            total,
        });
    }
    Some(NextMatchResult {
        matched: matches[0],
        index_1based: 1,
        total,
    })
}

/// Replaces a single match range in `text` with `replacement`.
pub fn replace_range(text: &str, matched: SearchMatch, replacement: &str) -> String {
    if matched.start > matched.end
        || matched.end > text.len()
        || !text.is_char_boundary(matched.start)
        || !text.is_char_boundary(matched.end)
    {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len() - (matched.end - matched.start) + replacement.len());
    out.push_str(&text[..matched.start]);
    out.push_str(replacement);
    out.push_str(&text[matched.end..]);
    out
}

/// Replaces all non-overlapping occurrences of `query` in `text` with `replacement`.
/// Returns `(updated_text, replacements_count)`.
pub fn replace_all(
    text: &str,
    query: &str,
    replacement: &str,
    case_sensitive: bool,
) -> (String, usize) {
    let matches = find_matches(text, query, case_sensitive);
    if matches.is_empty() {
        return (text.to_string(), 0);
    }
    let count = matches.len();
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for m in matches {
        out.push_str(&text[last..m.start]);
        out.push_str(replacement);
        last = m.end;
    }
    out.push_str(&text[last..]);
    (out, count)
}

pub fn expand_tilde(input: &str) -> PathBuf {
    let trimmed = input.trim();
    if trimmed == "~" {
        return home_dir();
    }
    if let Some(rest) = trimmed.strip_prefix("~/") {
        return home_dir().join(rest);
    }
    PathBuf::from(trimmed)
}

pub fn open_file(path: &Path) -> io::Result<String> {
    fs::read_to_string(path)
}

pub fn save_file(path: &Path, content: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    fs::write(path, content)
}

pub fn recent_files_path() -> PathBuf {
    if let Ok(xdg_data) = std::env::var("XDG_DATA_HOME") {
        if !xdg_data.trim().is_empty() {
            return PathBuf::from(xdg_data).join("rustma/kwrite-recent.json");
        }
    }
    home_dir().join(".local/share/rustma/kwrite-recent.json")
}

pub fn load_recent_files_from(path: &Path) -> Vec<String> {
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<String>>(&raw).unwrap_or_default()
}

pub fn save_recent_files_to(path: &Path, entries: &[String]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(entries)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    fs::write(path, json)
}

pub fn record_recent_file(entries: &mut Vec<String>, file_path: &Path, max_entries: usize) {
    let normalized = file_path
        .canonicalize()
        .unwrap_or_else(|_| file_path.to_path_buf())
        .to_string_lossy()
        .into_owned();
    if normalized.is_empty() {
        return;
    }
    entries.retain(|item| item != &normalized);
    entries.insert(0, normalized);
    if entries.len() > max_entries {
        entries.truncate(max_entries);
    }
}

pub fn clamp_font_size(size: i32) -> i32 {
    size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_count_stats_empty_multiline_and_unicode() {
        let empty = count_stats("");
        assert_eq!(
            empty,
            TextStats {
                lines: 1,
                words: 0,
                chars: 0,
                bytes: 0
            }
        );

        let sample = "Hello KDE\nПривет мир\nRust + Slint";
        let st = count_stats(sample);
        assert_eq!(st.lines, 3);
        assert_eq!(st.words, 7);
        assert_eq!(st.chars, sample.chars().count());
        assert_eq!(st.bytes, sample.len());

        let trailing_nl = count_stats("one\ntwo\n");
        assert_eq!(trailing_nl.lines, 3);
        assert_eq!(trailing_nl.words, 2);
    }

    #[test]
    fn test_find_matches_case_sensitive_and_insensitive() {
        let text = "Alpha beta ALPHA alpha";
        let sens = find_matches(text, "alpha", true);
        assert_eq!(sens.len(), 1);
        assert_eq!(&text[sens[0].start..sens[0].end], "alpha");

        let insens = find_matches(text, "alpha", false);
        assert_eq!(insens.len(), 3);
        assert_eq!(&text[insens[0].start..insens[0].end], "Alpha");
        assert_eq!(&text[insens[1].start..insens[1].end], "ALPHA");
        assert_eq!(&text[insens[2].start..insens[2].end], "alpha");

        // Unicode case-insensitive search
        let uni = "Привет, ПРИВЕТ!";
        let uni_m = find_matches(uni, "привет", false);
        assert_eq!(uni_m.len(), 2);
        assert_eq!(&uni[uni_m[0].start..uni_m[0].end], "Привет");
        assert_eq!(&uni[uni_m[1].start..uni_m[1].end], "ПРИВЕТ");
    }

    #[test]
    fn test_find_next_wrap_around() {
        let text = "foo bar foo baz foo";
        let first = find_next(text, "foo", 0, true).unwrap();
        assert_eq!(first.index_1based, 1);
        assert_eq!(first.total, 3);
        assert_eq!(first.matched.start, 0);

        let second = find_next(text, "foo", first.matched.end, true).unwrap();
        assert_eq!(second.index_1based, 2);
        assert_eq!(second.matched.start, 8);

        let third = find_next(text, "foo", second.matched.end, true).unwrap();
        assert_eq!(third.index_1based, 3);
        assert_eq!(third.matched.start, 16);

        // Wrapping past the end returns to the first match
        let wrapped = find_next(text, "foo", third.matched.end, true).unwrap();
        assert_eq!(wrapped.index_1based, 1);
        assert_eq!(wrapped.matched.start, 0);
    }

    #[test]
    fn test_replace_single_and_replace_all() {
        let text = "Cat cat CAT";
        let m = find_next(text, "cat", 0, false).unwrap();
        let single = replace_range(text, m.matched, "Dog");
        assert_eq!(single, "Dog cat CAT");

        let (all_ci, count_ci) = replace_all(text, "cat", "Fox", false);
        assert_eq!(count_ci, 3);
        assert_eq!(all_ci, "Fox Fox Fox");

        let (all_cs, count_cs) = replace_all(text, "cat", "Fox", true);
        assert_eq!(count_cs, 1);
        assert_eq!(all_cs, "Cat Fox CAT");
    }

    #[test]
    fn test_recent_files_persistence_and_dedup() {
        let dir = std::env::temp_dir().join(format!(
            "rustma-kwrite-recent-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let recent_json = dir.join("kwrite-recent.json");

        let mut list = Vec::new();
        record_recent_file(&mut list, Path::new("/tmp/a.txt"), 3);
        record_recent_file(&mut list, Path::new("/tmp/b.txt"), 3);
        record_recent_file(&mut list, Path::new("/tmp/c.txt"), 3);
        record_recent_file(&mut list, Path::new("/tmp/d.txt"), 3);
        // Truncates to max 3, newest first
        assert_eq!(list.len(), 3);
        assert_eq!(list[0], "/tmp/d.txt");
        assert_eq!(list[2], "/tmp/b.txt");

        // Re-recording an existing entry moves it to front without duplicates
        record_recent_file(&mut list, Path::new("/tmp/b.txt"), 3);
        assert_eq!(list, vec!["/tmp/b.txt", "/tmp/d.txt", "/tmp/c.txt"]);

        save_recent_files_to(&recent_json, &list).unwrap();
        let loaded = load_recent_files_from(&recent_json);
        assert_eq!(loaded, list);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_document_dirty_and_line_col() {
        let mut doc = Document::new_untitled(1, 1);
        assert!(!doc.is_dirty());
        assert_eq!(doc.tab_title(), "Untitled");
        doc.content = "line1\nline2".to_string();
        assert!(doc.is_dirty());
        assert_eq!(doc.tab_title(), "Untitled *");
        doc.mark_saved();
        assert!(!doc.is_dirty());
        assert_eq!(line_col_at_byte(&doc.content, 8), (2, 3));
    }
}
