// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Core hex buffer, decoding inspector, search, checksums, and atomic persistence for RustHex.

use rustma_extra_common::util::{format_bytes, home_dir};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub const BYTES_PER_ROW: usize = 16;
pub const DEFAULT_VISIBLE_ROWS: usize = 24;
pub const MAX_RECENT_FILES: usize = 15;
pub const MAX_UNDO_HISTORY: usize = 4096;

static ATOMIC_TMP_COUNTER: AtomicU64 = AtomicU64::new(1);

const fn make_crc32_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut i = 0usize;
    while i < 256 {
        let mut crc = i as u32;
        let mut bit = 0;
        while bit < 8 {
            if (crc & 1) != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
}

const CRC32_TABLE: [u32; 256] = make_crc32_table();

/// Computes standard IEEE 802.3 CRC-32 (`0xEDB88320` reflected polynomial).
pub fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        let idx = ((crc ^ byte as u32) & 0xFF) as usize;
        crc = (crc >> 8) ^ CRC32_TABLE[idx];
    }
    !crc
}

/// Computes 64-bit FNV-1a hash.
pub fn fnv1a_64(data: &[u8]) -> u64 {
    const OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0100_0000_01b3;
    let mut hash = OFFSET_BASIS;
    for &byte in data {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(PRIME);
    }
    hash
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchMode {
    Hex,
    Ascii,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataInspection {
    pub valid: bool,
    pub offset_hex: String,
    pub offset_dec: String,
    pub byte_hex: String,
    pub uint8: String,
    pub int8: String,
    pub binary: String,
    pub uint16_le: String,
    pub uint16_be: String,
    pub int16_le: String,
    pub uint32_le: String,
    pub uint32_be: String,
    pub int32_le: String,
    pub uint64_le: String,
    pub float32_le: String,
    pub ascii_char: String,
}

/// Decodes typed integer, binary, floating-point, and ASCII representations at `offset`.
pub fn inspect_at(data: &[u8], offset: usize) -> DataInspection {
    if offset >= data.len() {
        let dash = "—".to_string();
        return DataInspection {
            valid: false,
            offset_hex: format!("0x{offset:08X}"),
            offset_dec: offset.to_string(),
            byte_hex: "--".to_string(),
            uint8: dash.clone(),
            int8: dash.clone(),
            binary: dash.clone(),
            uint16_le: dash.clone(),
            uint16_be: dash.clone(),
            int16_le: dash.clone(),
            uint32_le: dash.clone(),
            uint32_be: dash.clone(),
            int32_le: dash.clone(),
            uint64_le: dash.clone(),
            float32_le: dash.clone(),
            ascii_char: dash,
        };
    }

    let slice = &data[offset..];
    let b0 = slice[0];
    let binary = format!("{:04b} {:04b}", (b0 >> 4) & 0x0F, b0 & 0x0F);

    let (uint16_le, uint16_be, int16_le) = if slice.len() >= 2 {
        let arr = [slice[0], slice[1]];
        (
            u16::from_le_bytes(arr).to_string(),
            u16::from_be_bytes(arr).to_string(),
            i16::from_le_bytes(arr).to_string(),
        )
    } else {
        ("—".to_string(), "—".to_string(), "—".to_string())
    };

    let (uint32_le, uint32_be, int32_le, float32_le) = if slice.len() >= 4 {
        let arr = [slice[0], slice[1], slice[2], slice[3]];
        let f = f32::from_le_bytes(arr);
        let f_str = if f.is_nan() {
            "NaN".to_string()
        } else if f.is_infinite() {
            if f.is_sign_positive() {
                "+Inf".to_string()
            } else {
                "-Inf".to_string()
            }
        } else if f == 0.0 {
            if f.is_sign_negative() {
                "-0.0".to_string()
            } else {
                "0.0".to_string()
            }
        } else if f.abs() >= 1e6 || f.abs() < 1e-4 {
            format!("{f:.5e}")
        } else {
            format!("{f:.6}")
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_string()
        };
        (
            u32::from_le_bytes(arr).to_string(),
            u32::from_be_bytes(arr).to_string(),
            i32::from_le_bytes(arr).to_string(),
            f_str,
        )
    } else {
        (
            "—".to_string(),
            "—".to_string(),
            "—".to_string(),
            "—".to_string(),
        )
    };

    let uint64_le = if slice.len() >= 8 {
        let arr = [
            slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
        ];
        u64::from_le_bytes(arr).to_string()
    } else {
        "—".to_string()
    };

    DataInspection {
        valid: true,
        offset_hex: format!("0x{offset:08X}"),
        offset_dec: offset.to_string(),
        byte_hex: format!("{b0:02X}"),
        uint8: b0.to_string(),
        int8: (b0 as i8).to_string(),
        binary,
        uint16_le,
        uint16_be,
        int16_le,
        uint32_le,
        uint32_be,
        int32_le,
        uint64_le,
        float32_le,
        ascii_char: describe_ascii_byte(b0),
    }
}

/// Human-readable description of a single byte as an ASCII / control character.
pub fn describe_ascii_byte(byte: u8) -> String {
    if (0x20..=0x7E).contains(&byte) {
        format!("'{}' (0x{byte:02X})", byte as char)
    } else {
        let name = match byte {
            0x00 => "NUL",
            0x07 => "BEL",
            0x08 => "BS",
            0x09 => "TAB",
            0x0A => "LF",
            0x0B => "VT",
            0x0C => "FF",
            0x0D => "CR",
            0x1B => "ESC",
            0x7F => "DEL",
            0x01..=0x1F => "CTRL",
            _ => "EXT",
        };
        format!("{name} (0x{byte:02X})")
    }
}

/// Maps a byte to its printable ASCII character or `.` for non-printable bytes.
pub fn printable_ascii_char(byte: u8) -> char {
    if (0x20..=0x7E).contains(&byte) {
        byte as char
    } else {
        '.'
    }
}

/// Parses an offset string in hex (`0x100`, `0X1A`) or decimal (`256`).
pub fn parse_offset(input: &str) -> Result<usize, String> {
    let clean: String = input.trim().chars().filter(|&c| c != '_').collect();
    if clean.is_empty() {
        return Err("Offset cannot be empty".to_string());
    }
    if let Some(hex_part) = clean
        .strip_prefix("0x")
        .or_else(|| clean.strip_prefix("0X"))
    {
        if hex_part.is_empty() {
            return Err("Missing hex digits after 0x".to_string());
        }
        usize::from_str_radix(hex_part, 16)
            .map_err(|_| format!("Invalid hexadecimal offset: {input}"))
    } else {
        clean
            .parse::<usize>()
            .map_err(|_| format!("Invalid offset (use decimal or 0xHEX): {input}"))
    }
}

/// Parses a single hex byte (`00`..`FF`, optional `0x` prefix).
pub fn parse_hex_byte(input: &str) -> Result<u8, String> {
    let trimmed = input.trim();
    let hex_part = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    if hex_part.is_empty() || hex_part.len() > 2 {
        return Err(format!("Expected 1-2 hex digits (00..FF), got '{input}'"));
    }
    u8::from_str_radix(hex_part, 16).map_err(|_| format!("Invalid hex byte: '{input}'"))
}

/// Parses a hex byte sequence such as `"7f 45 4c 46"`, `"DEADBEEF"`, or `"0x7f, 0x45"`.
pub fn parse_hex_pattern(input: &str) -> Result<Vec<u8>, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("Search pattern is empty".to_string());
    }

    let has_separators = trimmed
        .chars()
        .any(|c| c.is_whitespace() || c == ',' || c == ':' || c == '-');

    if has_separators {
        let mut bytes = Vec::new();
        for raw_tok in trimmed.split(|c: char| c.is_whitespace() || c == ',' || c == ':' || c == '-')
        {
            if raw_tok.is_empty() {
                continue;
            }
            let tok = raw_tok
                .strip_prefix("0x")
                .or_else(|| raw_tok.strip_prefix("0X"))
                .unwrap_or(raw_tok);
            if tok.is_empty() || !tok.chars().all(|c| c.is_ascii_hexdigit()) {
                return Err(format!("Invalid hex token '{raw_tok}'"));
            }
            if tok.len() <= 2 {
                let b = u8::from_str_radix(tok, 16)
                    .map_err(|_| format!("Invalid hex token '{raw_tok}'"))?;
                bytes.push(b);
            } else if tok.len() % 2 == 0 {
                for chunk in tok.as_bytes().chunks_exact(2) {
                    let s = std::str::from_utf8(chunk).unwrap_or("");
                    let b = u8::from_str_radix(s, 16)
                        .map_err(|_| format!("Invalid hex token '{raw_tok}'"))?;
                    bytes.push(b);
                }
            } else {
                return Err(format!("Odd number of hex digits in '{raw_tok}'"));
            }
        }
        if bytes.is_empty() {
            return Err("Search pattern is empty".to_string());
        }
        Ok(bytes)
    } else {
        let hex_str = trimmed
            .strip_prefix("0x")
            .or_else(|| trimmed.strip_prefix("0X"))
            .unwrap_or(trimmed);
        if hex_str.is_empty() || !hex_str.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(format!("Invalid hex pattern '{input}'"));
        }
        if hex_str.len() == 1 {
            let b = u8::from_str_radix(hex_str, 16)
                .map_err(|_| format!("Invalid hex pattern '{input}'"))?;
            return Ok(vec![b]);
        }
        if hex_str.len() % 2 != 0 {
            return Err("Contiguous hex pattern must have an even number of digits".to_string());
        }
        let mut bytes = Vec::with_capacity(hex_str.len() / 2);
        for chunk in hex_str.as_bytes().chunks_exact(2) {
            let s = std::str::from_utf8(chunk).unwrap_or("");
            let b = u8::from_str_radix(s, 16)
                .map_err(|_| format!("Invalid hex pattern '{input}'"))?;
            bytes.push(b);
        }
        Ok(bytes)
    }
}

fn bytes_match(window: &[u8], needle: &[u8], case_insensitive_ascii: bool) -> bool {
    if !case_insensitive_ascii {
        window == needle
    } else {
        window
            .iter()
            .zip(needle.iter())
            .all(|(&a, &b)| a.to_ascii_lowercase() == b.to_ascii_lowercase())
    }
}

/// Finds the next occurrence of `needle` at or after `from_offset`, wrapping around to 0.
/// Returns `(offset, wrapped)`.
pub fn search_bytes_next(
    data: &[u8],
    needle: &[u8],
    from_offset: usize,
    case_insensitive_ascii: bool,
) -> Option<(usize, bool)> {
    if needle.is_empty() || needle.len() > data.len() {
        return None;
    }
    let last_start = data.len() - needle.len();
    let start = from_offset.min(data.len());

    if start <= last_start {
        for pos in start..=last_start {
            if bytes_match(&data[pos..pos + needle.len()], needle, case_insensitive_ascii) {
                return Some((pos, false));
            }
        }
    }
    let wrap_limit = start.min(last_start + 1);
    for pos in 0..wrap_limit {
        if bytes_match(&data[pos..pos + needle.len()], needle, case_insensitive_ascii) {
            return Some((pos, true));
        }
    }
    None
}

/// Finds the previous occurrence of `needle` strictly before `before_offset`, wrapping to the end.
/// Returns `(offset, wrapped)`.
pub fn search_bytes_prev(
    data: &[u8],
    needle: &[u8],
    before_offset: usize,
    case_insensitive_ascii: bool,
) -> Option<(usize, bool)> {
    if needle.is_empty() || needle.len() > data.len() {
        return None;
    }
    let last_start = data.len() - needle.len();

    if before_offset > 0 {
        let hi = (before_offset - 1).min(last_start);
        for pos in (0..=hi).rev() {
            if bytes_match(&data[pos..pos + needle.len()], needle, case_insensitive_ascii) {
                return Some((pos, false));
            }
        }
    }
    for pos in (0..=last_start).rev() {
        if bytes_match(&data[pos..pos + needle.len()], needle, case_insensitive_ascii) {
            return Some((pos, true));
        }
    }
    None
}

/// Builds search needle bytes according to `SearchMode`.
pub fn build_search_needle(query: &str, mode: SearchMode) -> Result<Vec<u8>, String> {
    match mode {
        SearchMode::Hex => parse_hex_pattern(query),
        SearchMode::Ascii => {
            if query.is_empty() {
                Err("Search query is empty".to_string())
            } else {
                Ok(query.as_bytes().to_vec())
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileStats {
    pub size_bytes: usize,
    pub size_human: String,
    pub crc32: u32,
    pub fnv1a64: u64,
    pub modified_count: usize,
    pub total_rows: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HexCellView {
    pub offset: usize,
    pub hex: String,
    pub ascii: String,
    pub present: bool,
    pub selected: bool,
    pub modified: bool,
    pub matched: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HexRowView {
    pub row_index: usize,
    pub offset_hex: String,
    pub cells: Vec<HexCellView>,
    pub ascii_line: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EditOp {
    Replace {
        offset: usize,
        old: u8,
        new: u8,
        prev_modified: bool,
    },
    Insert {
        offset: usize,
        value: u8,
    },
    Delete {
        offset: usize,
        old: u8,
        prev_modified: bool,
    },
}

#[derive(Debug, Clone)]
pub struct HexDocument {
    pub path: Option<PathBuf>,
    pub label: String,
    data: Vec<u8>,
    modified: Vec<bool>,
    undo_stack: Vec<EditOp>,
    redo_stack: Vec<EditOp>,
    saved_undo_depth: Option<usize>,
    pub selected_offset: usize,
    pub viewport_start_row: usize,
    pub visible_rows: usize,
    pub active_match: Option<(usize, usize)>,
    cached_crc32: u32,
    cached_fnv1a64: u64,
    checksums_dirty: bool,
}

impl HexDocument {
    /// Creates a rich built-in binary sample buffer (256 bytes) for immediate exploration.
    pub fn sample() -> Self {
        let mut buf = Vec::with_capacity(256);
        // Synthetic ELF-style 64-bit header signature & machine fields (32 bytes)
        buf.extend_from_slice(&[
            0x7F, b'E', b'L', b'F', 0x02, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x03, 0x00, 0x3E, 0x00, 0x01, 0x00, 0x00, 0x00, 0x40, 0x10, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00,
        ]);
        // Readable ASCII header string (32 bytes)
        buf.extend_from_slice(b"RustHex - KDE Okteta Hex Editor\0");
        // Structured binary values: u32 magic, float32 pi, u64 timestamp, u16 flags (32 bytes)
        buf.extend_from_slice(&0xDEAD_BEEFu32.to_le_bytes());
        buf.extend_from_slice(&0xCAFE_BABEu32.to_be_bytes());
        buf.extend_from_slice(&std::f32::consts::PI.to_le_bytes());
        buf.extend_from_slice(&1_776_000_000u64.to_le_bytes());
        buf.extend_from_slice(&[
            0x10, 0x20, 0x30, 0x40, 0x55, 0xAA, 0xFF, 0x00, 0x4B, 0x44, 0x45, 0x36,
        ]);
        // Printable ASCII table + sample record (96 bytes)
        buf.extend_from_slice(b"Plasma Mobile / Breeze Native UI");
        buf.extend_from_slice(b"0123456789ABCDEF fedcba987654321");
        buf.extend_from_slice(&[
            0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, b'I', b'H',
            b'D', b'R', 0x00, 0x00, 0x01, 0x86, 0x00, 0x00, 0x03, 0x4C, 0x08, 0x06, 0x00, 0x00,
            0x00, 0xA1, 0xB2, 0xC3,
        ]);
        // Trailing deterministic byte ramp to reach 256 bytes
        let mut v = 0u8;
        while buf.len() < 256 {
            buf.push(v);
            v = v.wrapping_add(0x11);
        }
        Self::from_buffer(None, "sample.bin".to_string(), buf)
    }

    /// Creates a new blank 64-byte zeroed buffer ready for editing.
    pub fn new_blank() -> Self {
        Self::from_buffer(None, "untitled.bin".to_string(), vec![0u8; 64])
    }

    /// Creates a document backed by a loaded file on disk.
    pub fn from_file(path: PathBuf, data: Vec<u8>) -> Self {
        let label = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        Self::from_buffer(Some(path), label, data)
    }

    /// Creates a document from raw bytes.
    pub fn from_buffer(path: Option<PathBuf>, label: String, data: Vec<u8>) -> Self {
        let len = data.len();
        let mut doc = Self {
            path,
            label,
            data,
            modified: vec![false; len],
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            saved_undo_depth: Some(0),
            selected_offset: 0,
            viewport_start_row: 0,
            visible_rows: DEFAULT_VISIBLE_ROWS,
            active_match: None,
            cached_crc32: 0,
            cached_fnv1a64: 0,
            checksums_dirty: true,
        };
        doc.ensure_checksums();
        doc
    }

    pub fn data(&self) -> &[u8] {
        &self.data
    }

    pub fn len(&self) -> usize {
        self.data.len()
    }

    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    pub fn total_rows(&self) -> usize {
        if self.data.is_empty() {
            0
        } else {
            self.data.len().div_ceil(BYTES_PER_ROW)
        }
    }

    pub fn max_start_row(&self) -> usize {
        self.total_rows().saturating_sub(self.visible_rows)
    }

    pub fn is_dirty(&self) -> bool {
        self.saved_undo_depth != Some(self.undo_stack.len())
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn modified_count(&self) -> usize {
        self.modified.iter().filter(|&&m| m).count()
    }

    pub fn display_title(&self) -> String {
        if self.is_dirty() {
            format!("{} *", self.label)
        } else {
            self.label.clone()
        }
    }

    pub fn selected_byte(&self) -> Option<u8> {
        self.data.get(self.selected_offset).copied()
    }

    pub fn mark_saved(&mut self) {
        self.modified.fill(false);
        self.saved_undo_depth = Some(self.undo_stack.len());
    }

    fn ensure_checksums(&mut self) {
        if self.checksums_dirty {
            self.cached_crc32 = crc32_ieee(&self.data);
            self.cached_fnv1a64 = fnv1a_64(&self.data);
            self.checksums_dirty = false;
        }
    }

    pub fn stats(&mut self) -> FileStats {
        self.ensure_checksums();
        FileStats {
            size_bytes: self.data.len(),
            size_human: format_bytes(self.data.len() as u64),
            crc32: self.cached_crc32,
            fnv1a64: self.cached_fnv1a64,
            modified_count: self.modified_count(),
            total_rows: self.total_rows(),
        }
    }

    pub fn inspect_selected(&self) -> DataInspection {
        inspect_at(&self.data, self.selected_offset)
    }

    fn push_undo(&mut self, op: EditOp) {
        if let Some(saved) = self.saved_undo_depth {
            if saved > self.undo_stack.len() {
                self.saved_undo_depth = None;
            }
        }
        self.redo_stack.clear();
        if self.undo_stack.len() >= MAX_UNDO_HISTORY {
            self.undo_stack.remove(0);
            self.saved_undo_depth = self.saved_undo_depth.and_then(|d| d.checked_sub(1));
        }
        self.undo_stack.push(op);
        self.checksums_dirty = true;
    }

    /// Overwrites the byte at `offset`. Returns `true` if a change was applied.
    pub fn set_byte(&mut self, offset: usize, value: u8) -> bool {
        if offset >= self.data.len() {
            return false;
        }
        let old = self.data[offset];
        if old == value {
            return false;
        }
        let prev_modified = self.modified[offset];
        self.data[offset] = value;
        self.modified[offset] = true;
        self.selected_offset = offset;
        self.active_match = None;
        self.push_undo(EditOp::Replace {
            offset,
            old,
            new: value,
            prev_modified,
        });
        self.ensure_offset_visible(offset);
        true
    }

    /// Increments the byte at `offset` with wrapping (`0xFF -> 0x00`).
    pub fn increment_byte(&mut self, offset: usize) -> bool {
        let Some(&cur) = self.data.get(offset) else {
            return false;
        };
        self.set_byte(offset, cur.wrapping_add(1))
    }

    /// Decrements the byte at `offset` with wrapping (`0x00 -> 0xFF`).
    pub fn decrement_byte(&mut self, offset: usize) -> bool {
        let Some(&cur) = self.data.get(offset) else {
            return false;
        };
        self.set_byte(offset, cur.wrapping_sub(1))
    }

    /// Inserts a byte at `offset` (clamped to `len()`). Returns the inserted offset.
    pub fn insert_byte(&mut self, offset: usize, value: u8) -> usize {
        let pos = offset.min(self.data.len());
        self.data.insert(pos, value);
        self.modified.insert(pos, true);
        self.selected_offset = pos;
        self.active_match = None;
        self.push_undo(EditOp::Insert { offset: pos, value });
        self.ensure_offset_visible(pos);
        pos
    }

    /// Deletes the byte at `offset`. Returns `true` if removed.
    pub fn delete_byte(&mut self, offset: usize) -> bool {
        if offset >= self.data.len() {
            return false;
        }
        let old = self.data.remove(offset);
        let prev_modified = self.modified.remove(offset);
        if self.data.is_empty() {
            self.selected_offset = 0;
        } else {
            self.selected_offset = offset.min(self.data.len() - 1);
        }
        self.active_match = None;
        self.push_undo(EditOp::Delete {
            offset,
            old,
            prev_modified,
        });
        self.clamp_viewport();
        if !self.data.is_empty() {
            self.ensure_offset_visible(self.selected_offset);
        }
        true
    }

    /// Undoes the most recent edit, returning the affected offset.
    pub fn undo(&mut self) -> Option<usize> {
        let op = self.undo_stack.pop()?;
        let affected = match op {
            EditOp::Replace {
                offset,
                old,
                prev_modified,
                ..
            } => {
                if offset < self.data.len() {
                    self.data[offset] = old;
                    self.modified[offset] = prev_modified;
                }
                offset
            }
            EditOp::Insert { offset, .. } => {
                if offset < self.data.len() {
                    self.data.remove(offset);
                    self.modified.remove(offset);
                }
                if self.data.is_empty() {
                    0
                } else {
                    offset.min(self.data.len() - 1)
                }
            }
            EditOp::Delete {
                offset,
                old,
                prev_modified,
            } => {
                let pos = offset.min(self.data.len());
                self.data.insert(pos, old);
                self.modified.insert(pos, prev_modified);
                pos
            }
        };
        self.redo_stack.push(op);
        self.checksums_dirty = true;
        self.active_match = None;
        self.selected_offset = if self.data.is_empty() {
            0
        } else {
            affected.min(self.data.len() - 1)
        };
        self.clamp_viewport();
        if !self.data.is_empty() {
            self.ensure_offset_visible(self.selected_offset);
        }
        Some(self.selected_offset)
    }

    /// Redoes the most recently undone edit, returning the affected offset.
    pub fn redo(&mut self) -> Option<usize> {
        let op = self.redo_stack.pop()?;
        let affected = match op {
            EditOp::Replace { offset, new, .. } => {
                if offset < self.data.len() {
                    self.data[offset] = new;
                    self.modified[offset] = true;
                }
                offset
            }
            EditOp::Insert { offset, value } => {
                let pos = offset.min(self.data.len());
                self.data.insert(pos, value);
                self.modified.insert(pos, true);
                pos
            }
            EditOp::Delete { offset, .. } => {
                if offset < self.data.len() {
                    self.data.remove(offset);
                    self.modified.remove(offset);
                }
                if self.data.is_empty() {
                    0
                } else {
                    offset.min(self.data.len() - 1)
                }
            }
        };
        self.undo_stack.push(op);
        self.checksums_dirty = true;
        self.active_match = None;
        self.selected_offset = if self.data.is_empty() {
            0
        } else {
            affected.min(self.data.len() - 1)
        };
        self.clamp_viewport();
        if !self.data.is_empty() {
            self.ensure_offset_visible(self.selected_offset);
        }
        Some(self.selected_offset)
    }

    pub fn select_offset(&mut self, offset: usize) {
        if self.data.is_empty() {
            self.selected_offset = 0;
            self.viewport_start_row = 0;
            return;
        }
        self.selected_offset = offset.min(self.data.len() - 1);
        self.ensure_offset_visible(self.selected_offset);
    }

    pub fn jump_to_offset(&mut self, offset: usize) -> Result<usize, String> {
        if self.data.is_empty() {
            return Err("Buffer is empty".to_string());
        }
        if offset >= self.data.len() {
            return Err(format!(
                "Offset 0x{offset:X} exceeds file size ({} bytes)",
                self.data.len()
            ));
        }
        self.selected_offset = offset;
        let target_row = offset / BYTES_PER_ROW;
        let half = self.visible_rows / 3;
        self.viewport_start_row = target_row.saturating_sub(half).min(self.max_start_row());
        Ok(offset)
    }

    pub fn move_cursor(&mut self, delta: isize) {
        if self.data.is_empty() {
            return;
        }
        let max_off = (self.data.len() - 1) as isize;
        let next = (self.selected_offset as isize + delta).clamp(0, max_off) as usize;
        self.select_offset(next);
    }

    pub fn scroll_rows(&mut self, delta: isize) {
        let max_row = self.max_start_row() as isize;
        let next = (self.viewport_start_row as isize + delta).clamp(0, max_row) as usize;
        self.viewport_start_row = next;
    }

    pub fn page_up(&mut self) {
        let step = self.visible_rows.saturating_sub(2).max(1) as isize;
        self.scroll_rows(-step);
    }

    pub fn page_down(&mut self) {
        let step = self.visible_rows.saturating_sub(2).max(1) as isize;
        self.scroll_rows(step);
    }

    pub fn go_top(&mut self) {
        self.viewport_start_row = 0;
        if !self.data.is_empty() {
            self.selected_offset = 0;
        }
    }

    pub fn go_bottom(&mut self) {
        self.viewport_start_row = self.max_start_row();
        if !self.data.is_empty() {
            self.selected_offset = self.data.len() - 1;
        }
    }

    pub fn clamp_viewport(&mut self) {
        self.viewport_start_row = self.viewport_start_row.min(self.max_start_row());
    }

    pub fn ensure_offset_visible(&mut self, offset: usize) {
        let row = offset / BYTES_PER_ROW;
        if row < self.viewport_start_row {
            self.viewport_start_row = row;
        } else if row >= self.viewport_start_row + self.visible_rows {
            self.viewport_start_row = row + 1 - self.visible_rows;
        }
        self.clamp_viewport();
    }

    /// Searches forward from `selected_offset + 1`, jumping the cursor and viewport to any hit.
    pub fn find_next(
        &mut self,
        query: &str,
        mode: SearchMode,
        case_sensitive: bool,
    ) -> Result<Option<(usize, bool)>, String> {
        let needle = build_search_needle(query, mode)?;
        let ci = mode == SearchMode::Ascii && !case_sensitive;
        let from = if self.data.is_empty() {
            0
        } else {
            (self.selected_offset + 1).min(self.data.len())
        };
        let found = search_bytes_next(&self.data, &needle, from, ci);
        if let Some((pos, wrapped)) = found {
            self.active_match = Some((pos, needle.len()));
            let _ = self.jump_to_offset(pos);
            Ok(Some((pos, wrapped)))
        } else {
            self.active_match = None;
            Ok(None)
        }
    }

    /// Searches backward from `selected_offset`, jumping the cursor and viewport to any hit.
    pub fn find_prev(
        &mut self,
        query: &str,
        mode: SearchMode,
        case_sensitive: bool,
    ) -> Result<Option<(usize, bool)>, String> {
        let needle = build_search_needle(query, mode)?;
        let ci = mode == SearchMode::Ascii && !case_sensitive;
        let found = search_bytes_prev(&self.data, &needle, self.selected_offset, ci);
        if let Some((pos, wrapped)) = found {
            self.active_match = Some((pos, needle.len()));
            let _ = self.jump_to_offset(pos);
            Ok(Some((pos, wrapped)))
        } else {
            self.active_match = None;
            Ok(None)
        }
    }

    /// Materializes only the currently visible paged rows (`viewport_start_row..end_row`).
    pub fn visible_rows_data(&self) -> Vec<HexRowView> {
        let total = self.total_rows();
        if total == 0 {
            return Vec::new();
        }
        let start = self.viewport_start_row.min(total - 1);
        let end = (start + self.visible_rows).min(total);
        let mut rows = Vec::with_capacity(end - start);

        for row_idx in start..end {
            let row_start = row_idx * BYTES_PER_ROW;
            let mut cells = Vec::with_capacity(BYTES_PER_ROW);
            let mut ascii_line = String::with_capacity(BYTES_PER_ROW);

            for col in 0..BYTES_PER_ROW {
                let offset = row_start + col;
                if offset < self.data.len() {
                    let byte = self.data[offset];
                    let ch = printable_ascii_char(byte);
                    ascii_line.push(ch);
                    let matched = self
                        .active_match
                        .is_some_and(|(m_start, m_len)| offset >= m_start && offset < m_start + m_len);
                    cells.push(HexCellView {
                        offset,
                        hex: format!("{byte:02X}"),
                        ascii: ch.to_string(),
                        present: true,
                        selected: offset == self.selected_offset,
                        modified: self.modified[offset],
                        matched,
                    });
                } else {
                    ascii_line.push(' ');
                    cells.push(HexCellView {
                        offset,
                        hex: String::new(),
                        ascii: String::new(),
                        present: false,
                        selected: false,
                        modified: false,
                        matched: false,
                    });
                }
            }

            rows.push(HexRowView {
                row_index: row_idx,
                offset_hex: format!("{row_start:08X}"),
                cells,
                ascii_line,
            });
        }
        rows
    }
}

/// Expands a leading `~` or `~/` path prefix using `$HOME`.
pub fn expand_tilde(raw: &str) -> PathBuf {
    let trimmed = raw.trim();
    if trimmed == "~" {
        return home_dir();
    }
    if let Some(rest) = trimmed.strip_prefix("~/") {
        return home_dir().join(rest);
    }
    PathBuf::from(trimmed)
}

/// Loads all bytes from `path`.
pub fn load_file(path: &Path) -> io::Result<Vec<u8>> {
    fs::read(path)
}

/// Atomically writes `data` to `path` via a same-directory temporary file and rename.
pub fn save_file_atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;

    let seq = ATOMIC_TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "buffer".to_string());
    let tmp_path = parent.join(format!(
        ".{file_name}.rustma-okteta.{}.{seq}.tmp",
        std::process::id()
    ));

    let write_res = (|| -> io::Result<()> {
        let mut f = File::create(&tmp_path)?;
        f.write_all(data)?;
        f.flush()?;
        f.sync_all()?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    Ok(())
}

/// Path to `~/.local/share/rustma-okteta/recent.json` (respecting `XDG_DATA_HOME`).
pub fn recent_files_path() -> PathBuf {
    let base = std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".local/share"));
    base.join("rustma-okteta").join("recent.json")
}

/// Loads the recent-files list from a JSON array file.
pub fn load_recent_files_from(path: &Path) -> Vec<String> {
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<String>>(&text).unwrap_or_default()
}

/// Saves the recent-files list atomically as pretty JSON.
pub fn save_recent_files_to(path: &Path, entries: &[String]) -> io::Result<()> {
    let json = serde_json::to_string_pretty(entries)
        .map_err(|e| io::Error::other(format!("serialize recent files: {e}")))?;
    save_file_atomic(path, json.as_bytes())
}

/// Inserts `path` at the front of `entries`, deduplicating and capping to `max_items`.
pub fn record_recent_file(entries: &mut Vec<String>, path: &Path, max_items: usize) {
    let canonical = path.to_string_lossy().into_owned();
    entries.retain(|existing| existing != &canonical);
    entries.insert(0, canonical);
    entries.truncate(max_items);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn test_crc32_ieee_known_vector() {
        assert_eq!(crc32_ieee(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32_ieee(b""), 0x0000_0000);
    }

    #[test]
    fn test_fnv1a_64_known_vectors() {
        assert_eq!(fnv1a_64(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a_64(b"foobar"), 0x8594_4171_f739_67e8);
    }

    #[test]
    fn test_parse_offset_hex_and_decimal() {
        assert_eq!(parse_offset("0"), Ok(0));
        assert_eq!(parse_offset("256"), Ok(256));
        assert_eq!(parse_offset("0x100"), Ok(256));
        assert_eq!(parse_offset("0X0000_00FF"), Ok(255));
        assert!(parse_offset("").is_err());
        assert!(parse_offset("0x").is_err());
        assert!(parse_offset("xyz").is_err());
    }

    #[test]
    fn test_parse_hex_byte_and_pattern() {
        assert_eq!(parse_hex_byte("4d"), Ok(0x4D));
        assert_eq!(parse_hex_byte("0xFF"), Ok(0xFF));
        assert_eq!(parse_hex_byte("A"), Ok(0x0A));
        assert!(parse_hex_byte("100").is_err());
        assert!(parse_hex_byte("GG").is_err());

        assert_eq!(
            parse_hex_pattern("7f 45 4c 46"),
            Ok(vec![0x7F, 0x45, 0x4C, 0x46])
        );
        assert_eq!(
            parse_hex_pattern("DEADBEEF"),
            Ok(vec![0xDE, 0xAD, 0xBE, 0xEF])
        );
        assert_eq!(parse_hex_pattern("0xca:0xfe"), Ok(vec![0xCA, 0xFE]));
        assert!(parse_hex_pattern("ABC").is_err());
        assert!(parse_hex_pattern("").is_err());
    }

    #[test]
    fn test_search_hex_and_ascii() {
        let mut doc = HexDocument::sample();
        // Hex search for ELF magic
        let hit = doc
            .find_next("7f 45 4c 46", SearchMode::Hex, true)
            .unwrap();
        assert_eq!(hit, Some((0, true)));
        assert_eq!(doc.selected_offset, 0);

        // Hex search for DEADBEEF (stored LE: EF BE AD DE)
        let hit2 = doc
            .find_next("EFBEADDE", SearchMode::Hex, true)
            .unwrap();
        assert_eq!(hit2, Some((64, false)));
        assert_eq!(doc.selected_offset, 64);

        // ASCII search case-insensitive
        let hit3 = doc
            .find_next("okteta", SearchMode::Ascii, false)
            .unwrap();
        assert!(hit3.is_some());
        let (off, _) = hit3.unwrap();
        assert_eq!(&doc.data()[off..off + 6], b"Okteta");

        // Search previous wraps back cleanly
        let prev = doc
            .find_prev("7f 45 4c 46", SearchMode::Hex, true)
            .unwrap();
        assert_eq!(prev, Some((0, false)));
    }

    #[test]
    fn test_data_inspector_decoding() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&0x1234_5678u32.to_le_bytes()); // 78 56 34 12
        bytes.extend_from_slice(&(-1.5f32).to_le_bytes()); // 00 00 C0 BF

        let insp = inspect_at(&bytes, 0);
        assert!(insp.valid);
        assert_eq!(insp.uint8, "120");
        assert_eq!(insp.int8, "120");
        assert_eq!(insp.binary, "0111 1000");
        assert_eq!(insp.uint16_le, format!("{}", 0x5678u16));
        assert_eq!(insp.uint16_be, format!("{}", 0x7856u16));
        assert_eq!(insp.int16_le, format!("{}", 0x5678i16));
        assert_eq!(insp.uint32_le, format!("{}", 0x1234_5678u32));
        assert_eq!(insp.uint32_be, format!("{}", 0x7856_3412u32));
        assert_eq!(insp.int32_le, format!("{}", 0x1234_5678i32));
        assert_eq!(insp.ascii_char, "'x' (0x78)");

        let expected_u64 = u64::from_le_bytes(bytes[0..8].try_into().unwrap());
        assert_eq!(insp.uint64_le, expected_u64.to_string());

        let insp_f = inspect_at(&bytes, 4);
        assert_eq!(insp_f.float32_le, "-1.5");
        assert_eq!(insp_f.uint64_le, "—");

        // Near EOF (1 byte remaining)
        let insp_end = inspect_at(&bytes, 7);
        assert_eq!(insp_end.uint8, "191");
        assert_eq!(insp_end.int8, "-65");
        assert_eq!(insp_end.uint16_le, "—");
        assert_eq!(insp_end.uint32_le, "—");
    }

    #[test]
    fn test_edit_undo_redo_and_insert_delete() {
        let mut doc = HexDocument::from_buffer(None, "test.bin".into(), vec![0x10, 0x20, 0x30]);
        assert!(!doc.is_dirty());
        assert_eq!(doc.modified_count(), 0);

        assert!(doc.set_byte(1, 0xAB));
        assert!(doc.is_dirty());
        assert_eq!(doc.data(), &[0x10, 0xAB, 0x30]);
        assert_eq!(doc.modified_count(), 1);

        assert!(doc.increment_byte(1));
        assert_eq!(doc.data()[1], 0xAC);

        assert!(doc.decrement_byte(1));
        assert_eq!(doc.data()[1], 0xAB);

        // Insert byte
        let ins_pos = doc.insert_byte(1, 0x00);
        assert_eq!(ins_pos, 1);
        assert_eq!(doc.data(), &[0x10, 0x00, 0xAB, 0x30]);

        // Delete byte
        assert!(doc.delete_byte(2));
        assert_eq!(doc.data(), &[0x10, 0x00, 0x30]);

        // Undo all 5 edits -> back to original clean state
        for _ in 0..5 {
            assert!(doc.undo().is_some());
        }
        assert_eq!(doc.data(), &[0x10, 0x20, 0x30]);
        assert!(!doc.is_dirty());
        assert_eq!(doc.modified_count(), 0);
        assert!(!doc.can_undo());
        assert!(doc.can_redo());

        // Redo all 5 edits
        for _ in 0..5 {
            assert!(doc.redo().is_some());
        }
        assert_eq!(doc.data(), &[0x10, 0x00, 0x30]);
        assert!(doc.is_dirty());
    }

    #[test]
    fn test_paged_viewport_large_buffer() {
        let data = vec![0x5Au8; 1024 * 1024]; // 1 MiB
        let mut doc = HexDocument::from_buffer(None, "large.bin".into(), data);
        assert_eq!(doc.total_rows(), 65_536);

        let rows = doc.visible_rows_data();
        assert_eq!(rows.len(), DEFAULT_VISIBLE_ROWS);
        assert_eq!(rows[0].offset_hex, "00000000");

        doc.jump_to_offset(0x0008_0014).unwrap();
        let jumped = doc.visible_rows_data();
        assert_eq!(jumped.len(), DEFAULT_VISIBLE_ROWS);
        assert!(jumped
            .iter()
            .any(|r| r.cells.iter().any(|c| c.offset == 0x0008_0014 && c.selected)));
    }

    #[test]
    fn test_atomic_save_load_and_recent_files_roundtrip() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!("rustma-okteta-test-{nanos}"));
        let bin_path = dir.join("payload.bin");
        let recent_path = dir.join("recent.json");

        let payload: Vec<u8> = (0u8..=255u8).collect();
        save_file_atomic(&bin_path, &payload).unwrap();
        let loaded = load_file(&bin_path).unwrap();
        assert_eq!(loaded, payload);

        let mut recents = Vec::new();
        record_recent_file(&mut recents, &bin_path, MAX_RECENT_FILES);
        record_recent_file(&mut recents, &dir.join("other.bin"), MAX_RECENT_FILES);
        record_recent_file(&mut recents, &bin_path, MAX_RECENT_FILES);
        assert_eq!(recents.len(), 2);
        assert_eq!(recents[0], bin_path.to_string_lossy());

        save_recent_files_to(&recent_path, &recents).unwrap();
        let reloaded_recents = load_recent_files_from(&recent_path);
        assert_eq!(reloaded_recents, recents);

        let _ = fs::remove_dir_all(&dir);
    }
}
