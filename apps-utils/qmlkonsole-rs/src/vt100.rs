// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

use crate::themes::{xterm_256_color, Rgb, TerminalColorScheme};
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TermColor {
    Default,
    Indexed(u8),
    Rgb(u8, u8, u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellAttr {
    pub fg: TermColor,
    pub bg: TermColor,
    pub bold: bool,
    pub dim: bool,
    pub underline: bool,
    pub reverse: bool,
}

impl Default for CellAttr {
    fn default() -> Self {
        Self {
            fg: TermColor::Default,
            bg: TermColor::Default,
            bold: false,
            dim: false,
            underline: false,
            reverse: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub ch: char,
    pub attr: CellAttr,
}

impl Default for Cell {
    fn default() -> Self {
        Self {
            ch: ' ',
            attr: CellAttr::default(),
        }
    }
}

impl CellAttr {
    pub fn resolve_colors(&self, scheme: &TerminalColorScheme) -> (Rgb, Rgb) {
        let mut fg = match self.fg {
            TermColor::Default => scheme.fg,
            TermColor::Indexed(i) => {
                if self.bold && i < 8 {
                    scheme.bright[i as usize]
                } else {
                    xterm_256_color(i, scheme)
                }
            }
            TermColor::Rgb(r, g, b) => Rgb(r, g, b),
        };
        let mut bg = match self.bg {
            TermColor::Default => scheme.bg,
            TermColor::Indexed(i) => xterm_256_color(i, scheme),
            TermColor::Rgb(r, g, b) => Rgb(r, g, b),
        };
        if self.dim {
            fg = Rgb(
                ((fg.0 as u16 * 2) / 3) as u8,
                ((fg.1 as u16 * 2) / 3) as u8,
                ((fg.2 as u16 * 2) / 3) as u8,
            );
        }
        if self.reverse {
            std::mem::swap(&mut fg, &mut bg);
        }
        (fg, bg)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ParseState {
    Ground,
    Escape,
    EscapeCharset,
    Csi,
    Osc,
    OscEsc,
}

#[derive(Clone, Debug)]
struct SavedScreen {
    grid: Vec<Vec<Cell>>,
    cursor_row: usize,
    cursor_col: usize,
    pending_wrap: bool,
    attr: CellAttr,
    scroll_top: usize,
    scroll_bottom: usize,
}

pub struct Vt100Screen {
    pub cols: usize,
    pub rows: usize,
    grid: Vec<Vec<Cell>>,
    scrollback: VecDeque<Vec<Cell>>,
    max_scrollback: usize,
    pub scroll_offset: usize,

    pub cursor_row: usize,
    pub cursor_col: usize,
    pub cursor_visible: bool,
    pub app_cursor_keys: bool,
    pub bracketed_paste: bool,
    pending_wrap: bool,

    scroll_top: usize,
    scroll_bottom: usize,

    attr: CellAttr,
    saved_cursor: (usize, usize, CellAttr),
    alt_saved: Option<SavedScreen>,

    pub title: String,
    pub bell_count: u64,

    // Parser state
    state: ParseState,
    csi_private: bool,
    csi_params: Vec<u16>,
    csi_current: Option<u16>,
    osc_buf: String,
    utf8_buf: Vec<u8>,
    utf8_needed: usize,
}

impl Vt100Screen {
    pub fn new(cols: usize, rows: usize) -> Self {
        let cols = cols.max(10);
        let rows = rows.max(2);
        Self {
            cols,
            rows,
            grid: vec![vec![Cell::default(); cols]; rows],
            scrollback: VecDeque::new(),
            max_scrollback: 2000,
            scroll_offset: 0,
            cursor_row: 0,
            cursor_col: 0,
            cursor_visible: true,
            app_cursor_keys: false,
            bracketed_paste: false,
            pending_wrap: false,
            scroll_top: 0,
            scroll_bottom: rows - 1,
            attr: CellAttr::default(),
            saved_cursor: (0, 0, CellAttr::default()),
            alt_saved: None,
            title: String::new(),
            bell_count: 0,
            state: ParseState::Ground,
            csi_private: false,
            csi_params: Vec::new(),
            csi_current: None,
            osc_buf: String::new(),
            utf8_buf: Vec::with_capacity(4),
            utf8_needed: 0,
        }
    }

    pub fn is_alt_screen(&self) -> bool {
        self.alt_saved.is_some()
    }

    pub fn scrollback_len(&self) -> usize {
        if self.is_alt_screen() {
            0
        } else {
            self.scrollback.len()
        }
    }

    pub fn scroll_by(&mut self, delta_lines: isize) {
        if self.is_alt_screen() {
            self.scroll_offset = 0;
            return;
        }
        let max_off = self.scrollback.len();
        let cur = self.scroll_offset as isize;
        self.scroll_offset = (cur + delta_lines).clamp(0, max_off as isize) as usize;
    }

    pub fn scroll_to_bottom(&mut self) {
        self.scroll_offset = 0;
    }

    pub fn resize(&mut self, new_cols: usize, new_rows: usize) {
        let new_cols = new_cols.max(10);
        let new_rows = new_rows.max(2);
        if new_cols == self.cols && new_rows == self.rows {
            return;
        }

        // Adjust row widths
        for row in &mut self.grid {
            row.resize(new_cols, Cell::default());
        }
        // Adjust row count
        if new_rows > self.rows {
            let extra = new_rows - self.rows;
            for _ in 0..extra {
                self.grid.push(vec![Cell::default(); new_cols]);
            }
        } else if new_rows < self.rows {
            let excess = self.rows - new_rows;
            // Push top lines into scrollback if cursor is near the bottom
            let drop_top = excess.min(self.cursor_row.saturating_sub(new_rows - 1));
            for _ in 0..drop_top {
                let line = self.grid.remove(0);
                if !self.is_alt_screen() {
                    self.push_scrollback(line);
                }
            }
            self.cursor_row = self.cursor_row.saturating_sub(drop_top);
            self.grid.truncate(new_rows);
        }

        self.cols = new_cols;
        self.rows = new_rows;
        self.scroll_top = 0;
        self.scroll_bottom = new_rows - 1;
        self.cursor_row = self.cursor_row.min(new_rows - 1);
        self.cursor_col = self.cursor_col.min(new_cols - 1);
        self.pending_wrap = false;
    }

    pub fn process_bytes(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.process_byte(b);
        }
    }

    fn process_byte(&mut self, b: u8) {
        // Handle multi-byte UTF-8 continuation in Ground state
        if self.state == ParseState::Ground && self.utf8_needed > 0 {
            if (b & 0xC0) == 0x80 {
                self.utf8_buf.push(b);
                if self.utf8_buf.len() == self.utf8_needed {
                    let bytes = std::mem::take(&mut self.utf8_buf);
                    self.utf8_needed = 0;
                    if let Ok(s) = std::str::from_utf8(&bytes) {
                        for ch in s.chars() {
                            self.put_char(ch);
                        }
                    }
                }
                return;
            } else {
                // Invalid continuation; drop incomplete sequence and re-process byte
                self.utf8_buf.clear();
                self.utf8_needed = 0;
            }
        }

        match self.state {
            ParseState::Ground => match b {
                0x1b => self.state = ParseState::Escape,
                0x07 => self.bell_count += 1,
                0x08 => {
                    self.pending_wrap = false;
                    if self.cursor_col > 0 {
                        self.cursor_col -= 1;
                    }
                }
                0x09 => {
                    self.pending_wrap = false;
                    let next_tab = ((self.cursor_col / 8) + 1) * 8;
                    self.cursor_col = next_tab.min(self.cols - 1);
                }
                0x0a | 0x0b | 0x0c => self.line_feed(),
                0x0d => {
                    self.cursor_col = 0;
                    self.pending_wrap = false;
                }
                0x00..=0x1f | 0x7f => {}
                0x20..=0x7e => self.put_char(b as char),
                0xC0..=0xDF => {
                    self.utf8_buf.clear();
                    self.utf8_buf.push(b);
                    self.utf8_needed = 2;
                }
                0xE0..=0xEF => {
                    self.utf8_buf.clear();
                    self.utf8_buf.push(b);
                    self.utf8_needed = 3;
                }
                0xF0..=0xF7 => {
                    self.utf8_buf.clear();
                    self.utf8_buf.push(b);
                    self.utf8_needed = 4;
                }
                _ => {}
            },
            ParseState::Escape => match b {
                b'[' => {
                    self.state = ParseState::Csi;
                    self.csi_private = false;
                    self.csi_params.clear();
                    self.csi_current = None;
                }
                b']' => {
                    self.state = ParseState::Osc;
                    self.osc_buf.clear();
                }
                b'(' | b')' | b'*' | b'+' => {
                    self.state = ParseState::EscapeCharset;
                }
                b'7' => {
                    self.saved_cursor = (self.cursor_row, self.cursor_col, self.attr);
                    self.state = ParseState::Ground;
                }
                b'8' => {
                    let (r, c, a) = self.saved_cursor;
                    self.cursor_row = r.min(self.rows - 1);
                    self.cursor_col = c.min(self.cols - 1);
                    self.attr = a;
                    self.pending_wrap = false;
                    self.state = ParseState::Ground;
                }
                b'D' => {
                    self.line_feed();
                    self.state = ParseState::Ground;
                }
                b'E' => {
                    self.cursor_col = 0;
                    self.line_feed();
                    self.state = ParseState::Ground;
                }
                b'M' => {
                    self.reverse_index();
                    self.state = ParseState::Ground;
                }
                b'c' => {
                    self.full_reset();
                    self.state = ParseState::Ground;
                }
                _ => {
                    self.state = ParseState::Ground;
                }
            },
            ParseState::EscapeCharset => {
                self.state = ParseState::Ground;
            }
            ParseState::Csi => match b {
                b'?' => {
                    if self.csi_params.is_empty() && self.csi_current.is_none() {
                        self.csi_private = true;
                    }
                }
                b'0'..=b'9' => {
                    let digit = (b - b'0') as u16;
                    self.csi_current = Some(
                        self.csi_current
                            .unwrap_or(0)
                            .saturating_mul(10)
                            .saturating_add(digit),
                    );
                }
                b';' | b':' => {
                    self.csi_params.push(self.csi_current.unwrap_or(0));
                    self.csi_current = None;
                }
                0x20..=0x2f => {
                    // Intermediate bytes (e.g., cursor style CSI Ps SP q), ignore
                }
                0x40..=0x7e => {
                    if let Some(v) = self.csi_current.take() {
                        self.csi_params.push(v);
                    }
                    self.dispatch_csi(b as char);
                    self.state = ParseState::Ground;
                }
                0x1b => {
                    self.state = ParseState::Escape;
                }
                _ => {
                    self.state = ParseState::Ground;
                }
            },
            ParseState::Osc => match b {
                0x07 => {
                    self.finish_osc();
                    self.state = ParseState::Ground;
                }
                0x1b => {
                    self.state = ParseState::OscEsc;
                }
                _ => {
                    if self.osc_buf.len() < 512 {
                        self.osc_buf.push(b as char);
                    }
                }
            },
            ParseState::OscEsc => {
                if b == b'\\' {
                    self.finish_osc();
                }
                self.state = ParseState::Ground;
            }
        }
    }

    fn finish_osc(&mut self) {
        if let Some((code, rest)) = self.osc_buf.split_once(';') {
            if code == "0" || code == "2" {
                self.title = rest.trim().to_string();
            }
        }
        self.osc_buf.clear();
    }

    fn put_char(&mut self, ch: char) {
        if self.pending_wrap {
            self.pending_wrap = false;
            self.cursor_col = 0;
            self.line_feed();
        }
        if self.cursor_row < self.rows && self.cursor_col < self.cols {
            self.grid[self.cursor_row][self.cursor_col] = Cell {
                ch,
                attr: self.attr,
            };
        }
        if self.cursor_col + 1 >= self.cols {
            self.pending_wrap = true;
        } else {
            self.cursor_col += 1;
        }
    }

    fn push_scrollback(&mut self, line: Vec<Cell>) {
        if self.max_scrollback == 0 {
            return;
        }
        if self.scrollback.len() >= self.max_scrollback {
            self.scrollback.pop_front();
        }
        self.scrollback.push_back(line);
        if self.scroll_offset > 0 {
            self.scroll_offset = (self.scroll_offset + 1).min(self.scrollback.len());
        }
    }

    fn line_feed(&mut self) {
        self.pending_wrap = false;
        if self.cursor_row == self.scroll_bottom {
            self.scroll_up(1);
        } else if self.cursor_row + 1 < self.rows {
            self.cursor_row += 1;
        }
    }

    fn reverse_index(&mut self) {
        self.pending_wrap = false;
        if self.cursor_row == self.scroll_top {
            self.scroll_down(1);
        } else if self.cursor_row > 0 {
            self.cursor_row -= 1;
        }
    }

    fn blank_cell(&self) -> Cell {
        Cell {
            ch: ' ',
            attr: CellAttr {
                fg: TermColor::Default,
                bg: self.attr.bg,
                ..CellAttr::default()
            },
        }
    }

    fn scroll_up(&mut self, count: usize) {
        let top = self.scroll_top.min(self.rows - 1);
        let bot = self.scroll_bottom.min(self.rows - 1);
        if top > bot {
            return;
        }
        let n = count.min(bot - top + 1);
        for _ in 0..n {
            let removed = self.grid.remove(top);
            if top == 0 && bot == self.rows - 1 && !self.is_alt_screen() {
                self.push_scrollback(removed);
            }
            self.grid.insert(bot, vec![self.blank_cell(); self.cols]);
        }
    }

    fn scroll_down(&mut self, count: usize) {
        let top = self.scroll_top.min(self.rows - 1);
        let bot = self.scroll_bottom.min(self.rows - 1);
        if top > bot {
            return;
        }
        let n = count.min(bot - top + 1);
        for _ in 0..n {
            self.grid.remove(bot);
            self.grid.insert(top, vec![self.blank_cell(); self.cols]);
        }
    }

    fn full_reset(&mut self) {
        self.alt_saved = None;
        self.grid = vec![vec![Cell::default(); self.cols]; self.rows];
        self.cursor_row = 0;
        self.cursor_col = 0;
        self.pending_wrap = false;
        self.scroll_top = 0;
        self.scroll_bottom = self.rows - 1;
        self.attr = CellAttr::default();
        self.cursor_visible = true;
        self.app_cursor_keys = false;
        self.bracketed_paste = false;
    }

    fn param(&self, idx: usize, default: usize) -> usize {
        match self.csi_params.get(idx).copied() {
            Some(0) | None => default,
            Some(v) => v as usize,
        }
    }

    fn dispatch_csi(&mut self, cmd: char) {
        if self.csi_private {
            self.dispatch_private_csi(cmd);
            return;
        }

        match cmd {
            'A' => {
                let n = self.param(0, 1);
                self.cursor_row = self.cursor_row.saturating_sub(n);
                self.pending_wrap = false;
            }
            'B' | 'e' => {
                let n = self.param(0, 1);
                self.cursor_row = (self.cursor_row + n).min(self.rows - 1);
                self.pending_wrap = false;
            }
            'C' | 'a' => {
                let n = self.param(0, 1);
                self.cursor_col = (self.cursor_col + n).min(self.cols - 1);
                self.pending_wrap = false;
            }
            'D' => {
                let n = self.param(0, 1);
                self.cursor_col = self.cursor_col.saturating_sub(n);
                self.pending_wrap = false;
            }
            'E' => {
                let n = self.param(0, 1);
                self.cursor_row = (self.cursor_row + n).min(self.rows - 1);
                self.cursor_col = 0;
                self.pending_wrap = false;
            }
            'F' => {
                let n = self.param(0, 1);
                self.cursor_row = self.cursor_row.saturating_sub(n);
                self.cursor_col = 0;
                self.pending_wrap = false;
            }
            'G' | '`' => {
                let col = self.param(0, 1).saturating_sub(1);
                self.cursor_col = col.min(self.cols - 1);
                self.pending_wrap = false;
            }
            'd' => {
                let row = self.param(0, 1).saturating_sub(1);
                self.cursor_row = row.min(self.rows - 1);
                self.pending_wrap = false;
            }
            'H' | 'f' => {
                let row = self.param(0, 1).saturating_sub(1);
                let col = self.param(1, 1).saturating_sub(1);
                self.cursor_row = row.min(self.rows - 1);
                self.cursor_col = col.min(self.cols - 1);
                self.pending_wrap = false;
            }
            'J' => {
                let mode = self.csi_params.first().copied().unwrap_or(0);
                let blank = self.blank_cell();
                match mode {
                    0 => {
                        for c in self.cursor_col..self.cols {
                            self.grid[self.cursor_row][c] = blank;
                        }
                        for r in (self.cursor_row + 1)..self.rows {
                            self.grid[r].fill(blank);
                        }
                    }
                    1 => {
                        for r in 0..self.cursor_row {
                            self.grid[r].fill(blank);
                        }
                        for c in 0..=self.cursor_col.min(self.cols - 1) {
                            self.grid[self.cursor_row][c] = blank;
                        }
                    }
                    2 => {
                        for r in 0..self.rows {
                            self.grid[r].fill(blank);
                        }
                    }
                    3 => {
                        self.scrollback.clear();
                        self.scroll_offset = 0;
                        for r in 0..self.rows {
                            self.grid[r].fill(blank);
                        }
                    }
                    _ => {}
                }
            }
            'K' => {
                let mode = self.csi_params.first().copied().unwrap_or(0);
                let blank = self.blank_cell();
                let r = self.cursor_row;
                match mode {
                    0 => {
                        for c in self.cursor_col..self.cols {
                            self.grid[r][c] = blank;
                        }
                    }
                    1 => {
                        for c in 0..=self.cursor_col.min(self.cols - 1) {
                            self.grid[r][c] = blank;
                        }
                    }
                    2 => {
                        self.grid[r].fill(blank);
                    }
                    _ => {}
                }
            }
            'X' => {
                let n = self.param(0, 1);
                let blank = self.blank_cell();
                let end = (self.cursor_col + n).min(self.cols);
                for c in self.cursor_col..end {
                    self.grid[self.cursor_row][c] = blank;
                }
            }
            'L' => {
                let n = self.param(0, 1);
                if self.cursor_row >= self.scroll_top && self.cursor_row <= self.scroll_bottom {
                    let prev_top = self.scroll_top;
                    self.scroll_top = self.cursor_row;
                    self.scroll_down(n);
                    self.scroll_top = prev_top;
                }
            }
            'M' => {
                let n = self.param(0, 1);
                if self.cursor_row >= self.scroll_top && self.cursor_row <= self.scroll_bottom {
                    let prev_top = self.scroll_top;
                    self.scroll_top = self.cursor_row;
                    self.scroll_up(n);
                    self.scroll_top = prev_top;
                }
            }
            'P' => {
                let n = self.param(0, 1).min(self.cols - self.cursor_col);
                let blank = self.blank_cell();
                let row = &mut self.grid[self.cursor_row];
                row.drain(self.cursor_col..self.cursor_col + n);
                row.resize(self.cols, blank);
            }
            '@' => {
                let n = self.param(0, 1).min(self.cols - self.cursor_col);
                let blank = self.blank_cell();
                let row = &mut self.grid[self.cursor_row];
                for _ in 0..n {
                    row.insert(self.cursor_col, blank);
                }
                row.truncate(self.cols);
            }
            'S' => {
                let n = self.param(0, 1);
                self.scroll_up(n);
            }
            'T' => {
                let n = self.param(0, 1);
                self.scroll_down(n);
            }
            'r' => {
                let top = self.param(0, 1).saturating_sub(1);
                let bot = self.param(1, self.rows).saturating_sub(1).min(self.rows - 1);
                if top < bot {
                    self.scroll_top = top;
                    self.scroll_bottom = bot;
                } else {
                    self.scroll_top = 0;
                    self.scroll_bottom = self.rows - 1;
                }
                self.cursor_row = 0;
                self.cursor_col = 0;
                self.pending_wrap = false;
            }
            's' => {
                self.saved_cursor = (self.cursor_row, self.cursor_col, self.attr);
            }
            'u' => {
                let (r, c, a) = self.saved_cursor;
                self.cursor_row = r.min(self.rows - 1);
                self.cursor_col = c.min(self.cols - 1);
                self.attr = a;
                self.pending_wrap = false;
            }
            'm' => self.apply_sgr(),
            _ => {}
        }
    }

    fn dispatch_private_csi(&mut self, cmd: char) {
        let enable = match cmd {
            'h' => true,
            'l' => false,
            _ => return,
        };
        let params = self.csi_params.clone();
        for p in params {
            match p {
                1 => self.app_cursor_keys = enable,
                25 => self.cursor_visible = enable,
                2004 => self.bracketed_paste = enable,
                47 | 1047 | 1049 => {
                    if enable {
                        if self.alt_saved.is_none() {
                            self.alt_saved = Some(SavedScreen {
                                grid: self.grid.clone(),
                                cursor_row: self.cursor_row,
                                cursor_col: self.cursor_col,
                                pending_wrap: self.pending_wrap,
                                attr: self.attr,
                                scroll_top: self.scroll_top,
                                scroll_bottom: self.scroll_bottom,
                            });
                            self.grid = vec![vec![Cell::default(); self.cols]; self.rows];
                            self.cursor_row = 0;
                            self.cursor_col = 0;
                            self.pending_wrap = false;
                            self.scroll_top = 0;
                            self.scroll_bottom = self.rows - 1;
                            self.scroll_offset = 0;
                        }
                    } else if let Some(saved) = self.alt_saved.take() {
                        self.grid = saved.grid;
                        // Ensure grid matches current dimensions if resized while in alt screen
                        for row in &mut self.grid {
                            row.resize(self.cols, Cell::default());
                        }
                        self.grid.resize(self.rows, vec![Cell::default(); self.cols]);
                        self.cursor_row = saved.cursor_row.min(self.rows - 1);
                        self.cursor_col = saved.cursor_col.min(self.cols - 1);
                        self.pending_wrap = saved.pending_wrap;
                        self.attr = saved.attr;
                        self.scroll_top = saved.scroll_top.min(self.rows - 1);
                        self.scroll_bottom = saved.scroll_bottom.min(self.rows - 1);
                    }
                }
                _ => {}
            }
        }
    }

    fn apply_sgr(&mut self) {
        if self.csi_params.is_empty() {
            self.attr = CellAttr::default();
            return;
        }
        let mut i = 0;
        while i < self.csi_params.len() {
            let p = self.csi_params[i];
            match p {
                0 => self.attr = CellAttr::default(),
                1 => self.attr.bold = true,
                2 => self.attr.dim = true,
                4 => self.attr.underline = true,
                7 => self.attr.reverse = true,
                22 => {
                    self.attr.bold = false;
                    self.attr.dim = false;
                }
                24 => self.attr.underline = false,
                27 => self.attr.reverse = false,
                30..=37 => self.attr.fg = TermColor::Indexed((p - 30) as u8),
                39 => self.attr.fg = TermColor::Default,
                40..=47 => self.attr.bg = TermColor::Indexed((p - 40) as u8),
                49 => self.attr.bg = TermColor::Default,
                90..=97 => self.attr.fg = TermColor::Indexed((p - 90 + 8) as u8),
                100..=107 => self.attr.bg = TermColor::Indexed((p - 100 + 8) as u8),
                38 | 48 => {
                    let is_fg = p == 38;
                    if i + 1 < self.csi_params.len() {
                        match self.csi_params[i + 1] {
                            5 if i + 2 < self.csi_params.len() => {
                                let idx = (self.csi_params[i + 2].min(255)) as u8;
                                if is_fg {
                                    self.attr.fg = TermColor::Indexed(idx);
                                } else {
                                    self.attr.bg = TermColor::Indexed(idx);
                                }
                                i += 2;
                            }
                            2 if i + 4 < self.csi_params.len() => {
                                let r = self.csi_params[i + 2].min(255) as u8;
                                let g = self.csi_params[i + 3].min(255) as u8;
                                let b = self.csi_params[i + 4].min(255) as u8;
                                if is_fg {
                                    self.attr.fg = TermColor::Rgb(r, g, b);
                                } else {
                                    self.attr.bg = TermColor::Rgb(r, g, b);
                                }
                                i += 4;
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
            i += 1;
        }
    }

    /// Returns a slice of cells for visual viewport row `view_row` (accounting for scroll_offset).
    pub fn viewport_row(&self, view_row: usize) -> &[Cell] {
        let sb_len = if self.is_alt_screen() {
            0
        } else {
            self.scrollback.len()
        };
        let offset = self.scroll_offset.min(sb_len);
        let global_idx = sb_len.saturating_sub(offset) + view_row;
        if global_idx < sb_len {
            &self.scrollback[global_idx]
        } else {
            let g_row = (global_idx - sb_len).min(self.rows - 1);
            &self.grid[g_row]
        }
    }

    pub fn visible_text(&self) -> String {
        let mut lines = Vec::with_capacity(self.rows);
        for r in 0..self.rows {
            let row = self.viewport_row(r);
            let s: String = row.iter().map(|c| c.ch).collect();
            lines.push(s.trim_end().to_string());
        }
        while lines.last().map(|l| l.is_empty()).unwrap_or(false) {
            lines.pop();
        }
        lines.join("\n")
    }

    #[cfg(test)]
    pub fn row_text(&self, row: usize) -> String {
        self.grid[row]
            .iter()
            .map(|c| c.ch)
            .collect::<String>()
            .trim_end()
            .to_string()
    }

    #[cfg(test)]
    pub fn cell_at(&self, row: usize, col: usize) -> Cell {
        self.grid[row][col]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_basic_text_and_crlf() {
        let mut term = Vt100Screen::new(40, 10);
        term.process_bytes(b"Hello, world!\r\nSecond line");
        assert_eq!(term.row_text(0), "Hello, world!");
        assert_eq!(term.row_text(1), "Second line");
        assert_eq!(term.cursor_row, 1);
        assert_eq!(term.cursor_col, 11);
    }

    #[test]
    fn test_cursor_positioning_and_erase() {
        let mut term = Vt100Screen::new(20, 6);
        term.process_bytes(b"ABCDEFGHIJ");
        // Move to row 1 col 4 (1-based) and overwrite + erase to end of line
        term.process_bytes(b"\x1b[1;4HXY\x1b[K");
        assert_eq!(term.row_text(0), "ABCXY");

        // Move down 2 rows, write, then clear whole display
        term.process_bytes(b"\x1b[2Bhello");
        assert_eq!(term.cursor_row, 2);
        term.process_bytes(b"\x1b[2J");
        assert_eq!(term.row_text(0), "");
        assert_eq!(term.row_text(2), "");
    }

    #[test]
    fn test_sgr_colors_16_256_truecolor_and_attrs() {
        let mut term = Vt100Screen::new(30, 4);
        // Bold green FG, 256-color BG, then truecolor FG, then reverse, then reset
        term.process_bytes(b"\x1b[1;32;48;5;200mA\x1b[38;2;10;20;30;7mB\x1b[0mC");
        let a = term.cell_at(0, 0);
        assert_eq!(a.ch, 'A');
        assert!(a.attr.bold);
        assert_eq!(a.attr.fg, TermColor::Indexed(2));
        assert_eq!(a.attr.bg, TermColor::Indexed(200));

        let b = term.cell_at(0, 1);
        assert_eq!(b.ch, 'B');
        assert_eq!(b.attr.fg, TermColor::Rgb(10, 20, 30));
        assert!(b.attr.reverse);

        let c = term.cell_at(0, 2);
        assert_eq!(c.ch, 'C');
        assert!(!c.attr.bold);
        assert!(!c.attr.reverse);
        assert_eq!(c.attr.fg, TermColor::Default);
    }

    #[test]
    fn test_scroll_region_and_scrollback() {
        let mut term = Vt100Screen::new(20, 4);
        for i in 1..=6 {
            term.process_bytes(format!("line{i}\r\n").as_bytes());
        }
        // 6 newlines on 4-row screen -> 3 lines scrolled into scrollback
        assert!(term.scrollback_len() >= 2);
        assert_eq!(term.row_text(2), "line6");

        // Test DECSTBM scroll region rows 2..3 (1-based)
        term.process_bytes(b"\x1b[2J\x1b[1;1HTOP\x1b[4;1HBOT\x1b[2;3r\x1b[2;1HR1\r\nR2\r\nR3");
        assert_eq!(term.row_text(0), "TOP");
        assert_eq!(term.row_text(1), "R2");
        assert_eq!(term.row_text(2), "R3");
        assert_eq!(term.row_text(3), "BOT");
    }

    #[test]
    fn test_alt_screen_buffer() {
        let mut term = Vt100Screen::new(20, 5);
        term.process_bytes(b"main prompt$ ");
        assert!(!term.is_alt_screen());
        // Enter alternate screen (like vim/htop)
        term.process_bytes(b"\x1b[?1049h\x1b[1;1HALT SCREEN");
        assert!(term.is_alt_screen());
        assert_eq!(term.row_text(0), "ALT SCREEN");
        // Leave alternate screen -> original content restored!
        term.process_bytes(b"\x1b[?1049l");
        assert!(!term.is_alt_screen());
        assert_eq!(term.row_text(0), "main prompt$");
    }

    #[test]
    fn test_osc_window_title_and_utf8() {
        let mut term = Vt100Screen::new(30, 4);
        term.process_bytes("\x1b]0;user@phone: ~/src\x07Привіт 🚀".as_bytes());
        assert_eq!(term.title, "user@phone: ~/src");
        assert_eq!(term.row_text(0), "Привіт 🚀");
    }

    #[test]
    fn test_backspace_tab_and_wrap() {
        let mut term = Vt100Screen::new(10, 4);
        term.process_bytes(b"ab\x08c\td");
        // 'a', 'b', BS -> col 1, 'c' -> "ac" at col 2, TAB -> col 8, 'd' at col 8
        assert_eq!(term.cell_at(0, 0).ch, 'a');
        assert_eq!(term.cell_at(0, 1).ch, 'c');
        assert_eq!(term.cell_at(0, 8).ch, 'd');

        // Wrap across 10-column width
        term.process_bytes(b"\r\n0123456789XY");
        assert_eq!(term.row_text(1), "0123456789");
        assert_eq!(term.row_text(2), "XY");
    }
}
