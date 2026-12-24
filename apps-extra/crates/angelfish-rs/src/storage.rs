// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Persistent JSON storage (bookmarks, history, settings), URL resolution, and `about:home` renderer.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const HOME_URL: &str = "about:home";
pub const MAX_HISTORY_ENTRIES: usize = 500;
pub const MIN_ZOOM: f64 = 0.5;
pub const MAX_ZOOM: f64 = 3.0;

pub const MOBILE_USER_AGENT: &str =
    "Mozilla/5.0 (Linux; Android 14; Plasma Mobile) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/128.0.0.0 Mobile Safari/537.36";

pub const DESKTOP_USER_AGENT: &str =
    "Mozilla/5.0 (X11; Linux x86_64; rv:131.0) Gecko/20100101 Firefox/131.0";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SearchEngine {
    #[default]
    DuckDuckGo,
    Google,
    Startpage,
    Qwant,
    Wikipedia,
}

impl SearchEngine {
    pub const ALL: [SearchEngine; 5] = [
        SearchEngine::DuckDuckGo,
        SearchEngine::Google,
        SearchEngine::Startpage,
        SearchEngine::Qwant,
        SearchEngine::Wikipedia,
    ];

    pub fn display_name(self) -> &'static str {
        match self {
            SearchEngine::DuckDuckGo => "DuckDuckGo",
            SearchEngine::Google => "Google",
            SearchEngine::Startpage => "Startpage",
            SearchEngine::Qwant => "Qwant",
            SearchEngine::Wikipedia => "Wikipedia",
        }
    }

    pub fn index(self) -> usize {
        match self {
            SearchEngine::DuckDuckGo => 0,
            SearchEngine::Google => 1,
            SearchEngine::Startpage => 2,
            SearchEngine::Qwant => 3,
            SearchEngine::Wikipedia => 4,
        }
    }

    pub fn from_index(idx: usize) -> Self {
        Self::ALL.get(idx).copied().unwrap_or(SearchEngine::DuckDuckGo)
    }

    pub fn search_url(self, query: &str) -> String {
        let encoded = url_encode(query.trim());
        match self {
            SearchEngine::DuckDuckGo => format!("https://duckduckgo.com/?q={encoded}"),
            SearchEngine::Google => format!("https://www.google.com/search?q={encoded}"),
            SearchEngine::Startpage => {
                format!("https://www.startpage.com/sp/search?query={encoded}")
            }
            SearchEngine::Qwant => format!("https://www.qwant.com/?q={encoded}"),
            SearchEngine::Wikipedia => {
                format!("https://en.wikipedia.org/w/index.php?search={encoded}")
            }
        }
    }

    pub fn form_action_and_param(self) -> (&'static str, &'static str) {
        match self {
            SearchEngine::DuckDuckGo => ("https://duckduckgo.com/", "q"),
            SearchEngine::Google => ("https://www.google.com/search", "q"),
            SearchEngine::Startpage => ("https://www.startpage.com/sp/search", "query"),
            SearchEngine::Qwant => ("https://www.qwant.com/", "q"),
            SearchEngine::Wikipedia => ("https://en.wikipedia.org/w/index.php", "search"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bookmark {
    pub url: String,
    pub title: String,
    pub created_at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub url: String,
    pub title: String,
    pub last_visited: u64,
    pub visit_count: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BrowserSettings {
    pub adblock_enabled: bool,
    pub desktop_mode: bool,
    pub search_engine: SearchEngine,
    pub homepage: String,
    pub zoom_level: f64,
}

impl Default for BrowserSettings {
    fn default() -> Self {
        Self {
            adblock_enabled: true,
            desktop_mode: false,
            search_engine: SearchEngine::DuckDuckGo,
            homepage: HOME_URL.to_string(),
            zoom_level: 1.0,
        }
    }
}

impl BrowserSettings {
    pub fn active_user_agent(&self) -> &'static str {
        if self.desktop_mode {
            DESKTOP_USER_AGENT
        } else {
            MOBILE_USER_AGENT
        }
    }

    pub fn clamped_zoom(&self) -> f64 {
        self.zoom_level.clamp(MIN_ZOOM, MAX_ZOOM)
    }
}

#[derive(Debug, Clone)]
pub struct BrowserStorage {
    data_dir: PathBuf,
    pub bookmarks: Vec<Bookmark>,
    pub history: Vec<HistoryEntry>,
    pub settings: BrowserSettings,
}

impl BrowserStorage {
    /// Returns `~/.local/share/rustma-angelfish` (honoring `XDG_DATA_HOME`).
    pub fn default_data_dir() -> PathBuf {
        if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
            let trimmed = xdg.trim();
            if !trimmed.is_empty() {
                return PathBuf::from(trimmed).join("rustma-angelfish");
            }
        }
        let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
        PathBuf::from(home)
            .join(".local")
            .join("share")
            .join("rustma-angelfish")
    }

    /// Returns `~/.cache/rustma-angelfish` (honoring `XDG_CACHE_HOME`).
    pub fn default_cache_dir() -> PathBuf {
        if let Ok(xdg) = std::env::var("XDG_CACHE_HOME") {
            let trimmed = xdg.trim();
            if !trimmed.is_empty() {
                return PathBuf::from(trimmed).join("rustma-angelfish");
            }
        }
        let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
        PathBuf::from(home).join(".cache").join("rustma-angelfish")
    }

    pub fn open_default() -> Self {
        Self::open_in(Self::default_data_dir())
    }

    pub fn open_in(data_dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&data_dir);
        let bookmarks = read_json_or_default(&data_dir.join("bookmarks.json"));
        let history = read_json_or_default(&data_dir.join("history.json"));
        let mut settings: BrowserSettings = read_json_or_default(&data_dir.join("settings.json"));
        settings.zoom_level = settings.clamped_zoom();
        if settings.homepage.trim().is_empty() {
            settings.homepage = HOME_URL.to_string();
        }
        Self {
            data_dir,
            bookmarks,
            history,
            settings,
        }
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn save_bookmarks(&self) -> std::io::Result<()> {
        write_json_atomic(&self.data_dir.join("bookmarks.json"), &self.bookmarks)
    }

    pub fn save_history(&self) -> std::io::Result<()> {
        write_json_atomic(&self.data_dir.join("history.json"), &self.history)
    }

    pub fn save_settings(&self) -> std::io::Result<()> {
        write_json_atomic(&self.data_dir.join("settings.json"), &self.settings)
    }

    pub fn is_bookmarked(&self, url: &str) -> bool {
        let norm = normalize_comparable_url(url);
        self.bookmarks
            .iter()
            .any(|b| normalize_comparable_url(&b.url) == norm)
    }

    pub fn add_bookmark(&mut self, url: &str, title: &str) -> bool {
        let clean_url = url.trim();
        if clean_url.is_empty() || clean_url == HOME_URL || clean_url == "about:blank" {
            return false;
        }
        let norm = normalize_comparable_url(clean_url);
        let display_title = if title.trim().is_empty() {
            extract_host_or_url(clean_url)
        } else {
            title.trim().to_string()
        };

        if let Some(existing) = self
            .bookmarks
            .iter_mut()
            .find(|b| normalize_comparable_url(&b.url) == norm)
        {
            existing.title = display_title;
            existing.url = clean_url.to_string();
            let _ = self.save_bookmarks();
            return false;
        }

        self.bookmarks.insert(
            0,
            Bookmark {
                url: clean_url.to_string(),
                title: display_title,
                created_at: unix_now(),
            },
        );
        let _ = self.save_bookmarks();
        true
    }

    pub fn remove_bookmark(&mut self, url: &str) -> bool {
        let norm = normalize_comparable_url(url);
        let before = self.bookmarks.len();
        self.bookmarks
            .retain(|b| normalize_comparable_url(&b.url) != norm);
        if self.bookmarks.len() != before {
            let _ = self.save_bookmarks();
            true
        } else {
            false
        }
    }

    /// Toggles bookmark status; returns `true` if now bookmarked, `false` if removed.
    pub fn toggle_bookmark(&mut self, url: &str, title: &str) -> bool {
        if self.is_bookmarked(url) {
            self.remove_bookmark(url);
            false
        } else {
            self.add_bookmark(url, title)
        }
    }

    pub fn search_bookmarks(&self, query: &str) -> Vec<&Bookmark> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return self.bookmarks.iter().collect();
        }
        self.bookmarks
            .iter()
            .filter(|b| b.title.to_lowercase().contains(&q) || b.url.to_lowercase().contains(&q))
            .collect()
    }

    pub fn record_visit(&mut self, url: &str, title: &str) {
        let clean_url = url.trim();
        if clean_url.is_empty()
            || clean_url.starts_with("about:")
            || clean_url.starts_with("data:")
            || clean_url.starts_with("javascript:")
        {
            return;
        }

        let norm = normalize_comparable_url(clean_url);
        let now = unix_now();
        let display_title = if title.trim().is_empty() {
            extract_host_or_url(clean_url)
        } else {
            title.trim().to_string()
        };

        if let Some(pos) = self
            .history
            .iter()
            .position(|h| normalize_comparable_url(&h.url) == norm)
        {
            let mut entry = self.history.remove(pos);
            entry.url = clean_url.to_string();
            if !title.trim().is_empty() {
                entry.title = display_title;
            }
            entry.last_visited = now;
            entry.visit_count = entry.visit_count.saturating_add(1);
            self.history.insert(0, entry);
        } else {
            self.history.insert(
                0,
                HistoryEntry {
                    url: clean_url.to_string(),
                    title: display_title,
                    last_visited: now,
                    visit_count: 1,
                },
            );
            if self.history.len() > MAX_HISTORY_ENTRIES {
                self.history.truncate(MAX_HISTORY_ENTRIES);
            }
        }
        let _ = self.save_history();
    }

    pub fn update_history_title(&mut self, url: &str, title: &str) {
        let clean_title = title.trim();
        if clean_title.is_empty() {
            return;
        }
        let norm = normalize_comparable_url(url);
        if let Some(entry) = self
            .history
            .iter_mut()
            .find(|h| normalize_comparable_url(&h.url) == norm)
        {
            if entry.title != clean_title {
                entry.title = clean_title.to_string();
                let _ = self.save_history();
            }
        }
    }

    pub fn search_history(&self, query: &str) -> Vec<&HistoryEntry> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return self.history.iter().collect();
        }
        self.history
            .iter()
            .filter(|h| h.title.to_lowercase().contains(&q) || h.url.to_lowercase().contains(&q))
            .collect()
    }

    pub fn clear_history(&mut self) {
        self.history.clear();
        let _ = self.save_history();
    }
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn read_json_or_default<T: for<'de> Deserialize<'de> + Default>(path: &Path) -> T {
    fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    let data = serde_json::to_string_pretty(value)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    fs::write(&tmp, data)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

fn normalize_comparable_url(url: &str) -> String {
    let trimmed = url.trim();
    if trimmed.ends_with('/') && trimmed.matches('/').count() == 3 {
        trimmed.trim_end_matches('/').to_string()
    } else {
        trimmed.to_string()
    }
}

/// Percent-encodes a query component according to RFC 3986 unreserved characters.
pub fn url_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for &b in input.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push('+'),
            _ => {
                out.push('%');
                out.push(hex_nibble(b >> 4));
                out.push(hex_nibble(b & 0x0f));
            }
        }
    }
    out
}

fn hex_nibble(n: u8) -> char {
    match n {
        0..=9 => (b'0' + n) as char,
        10..=15 => (b'A' + (n - 10)) as char,
        _ => '0',
    }
}

/// Escapes text for safe embedding inside HTML content and attribute values.
pub fn html_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Extracts a concise hostname or fallback label from a URL.
pub fn extract_host_or_url(url: &str) -> String {
    let stripped = url
        .trim()
        .strip_prefix("https://")
        .or_else(|| url.trim().strip_prefix("http://"))
        .or_else(|| url.trim().strip_prefix("file://"))
        .unwrap_or(url.trim());
    let host = stripped.split('/').next().unwrap_or(stripped);
    host.strip_prefix("www.").unwrap_or(host).to_string()
}

/// Resolves user address-bar input into a navigable URL or search query URL.
pub fn resolve_input_to_url(raw: &str, engine: SearchEngine) -> String {
    let input = raw.trim();
    if input.is_empty() {
        return HOME_URL.to_string();
    }

    let lower = input.to_ascii_lowercase();
    if lower == HOME_URL || lower == "about:blank" {
        return lower;
    }

    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("file://")
        || lower.starts_with("data:")
    {
        return input.to_string();
    }

    // Bare file path starting with '/'
    if input.starts_with('/') && !input.contains(' ') {
        return format!("file://{input}");
    }

    // No whitespace: check if it looks like localhost, an IPv4 address, or a domain name
    if !input.chars().any(char::is_whitespace) {
        let authority = input.split('/').next().unwrap_or(input);
        let host_part = authority.split(':').next().unwrap_or(authority);

        if host_part.eq_ignore_ascii_case("localhost") || is_ipv4(host_part) {
            return format!("http://{input}");
        }

        if looks_like_domain(host_part) {
            return format!("https://{input}");
        }
    }

    engine.search_url(input)
}

fn is_ipv4(host: &str) -> bool {
    let parts: Vec<&str> = host.split('.').collect();
    if parts.len() != 4 {
        return false;
    }
    parts.iter().all(|p| !p.is_empty() && p.parse::<u8>().is_ok())
}

fn looks_like_domain(host: &str) -> bool {
    if !host.contains('.') || host.starts_with('.') || host.ends_with('.') || host.contains("..") {
        return false;
    }
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2 {
        return false;
    }
    let tld = *labels.last().unwrap_or(&"");
    if tld.len() < 2 || !tld.chars().all(|c| c.is_ascii_alphabetic()) {
        return false;
    }
    labels.iter().all(|label| {
        !label.is_empty()
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-')
    })
}

const DEFAULT_TOP_SITES: [(&str, &str); 8] = [
    ("KDE", "https://kde.org"),
    ("Arch Wiki", "https://wiki.archlinux.org"),
    ("GitHub", "https://github.com"),
    ("YouTube", "https://www.youtube.com"),
    ("Wikipedia", "https://en.wikipedia.org"),
    ("DuckDuckGo", "https://duckduckgo.com"),
    ("Plasma Mobile", "https://plasma-mobile.org"),
    ("Rust", "https://www.rust-lang.org"),
];

const RUSTFISH_LOGO_PNG: &[u8] = include_bytes!("../assets/rustfish-logo-96.png");

fn base64_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 0x3f) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn rustfish_logo_data_uri() -> &'static str {
    static URI: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    URI.get_or_init(|| format!("data:image/png;base64,{}", base64_encode(RUSTFISH_LOGO_PNG)))
}

/// Renders the `about:home` start page with the RustFish logo, real website favicons,
/// clean typography, and smartphone-first responsive layout.
pub fn render_home_page(
    bookmarks: &[Bookmark],
    history: &[HistoryEntry],
    settings: &BrowserSettings,
    is_private: bool,
) -> String {
    let (action, param) = settings.search_engine.form_action_and_param();
    let engine_name = settings.search_engine.display_name();
    let accent = if is_private { "#a569bd" } else { "#e05a2b" };
    let logo_uri = rustfish_logo_data_uri();
    let subtitle = if is_private {
        "Private tab. History and site data are cleared when closed."
    } else {
        ""
    };

    let mut pinned_tiles = String::new();
    if bookmarks.is_empty() {
        for (title, url) in DEFAULT_TOP_SITES {
            pinned_tiles.push_str(&render_pinned_tile(title, url));
        }
    } else {
        for bm in bookmarks.iter().take(12) {
            pinned_tiles.push_str(&render_pinned_tile(&bm.title, &bm.url));
        }
    }

    let pinned_heading = if bookmarks.is_empty() {
        "Pinned"
    } else {
        "Pinned & Bookmarks"
    };

    let mut recent_rows = String::new();
    if !history.is_empty() {
        let mut sorted: Vec<&HistoryEntry> = history.iter().collect();
        sorted.sort_by(|a, b| {
            b.last_visited
                .cmp(&a.last_visited)
                .then_with(|| b.visit_count.cmp(&a.visit_count))
        });
        for item in sorted.into_iter().take(8) {
            recent_rows.push_str(&render_recent_row(&item.title, &item.url));
        }
    }

    let recent_section = if recent_rows.is_empty() {
        String::new()
    } else {
        format!(
            r#"<section class="section" aria-label="Recent sites">
  <h2 class="section-heading">Recent</h2>
  <div class="recent-list">{recent_rows}</div>
</section>"#
        )
    };

    let subtitle_html = if subtitle.is_empty() {
        String::new()
    } else {
        format!(r#"<p class="subtitle">{subtitle}</p>"#)
    };

    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1.0">
<title>RustFish</title>
<style>
  :root {{
    color-scheme: dark;
    --bg: #14171c;
    --surface: #1d2128;
    --surface-hover: #252b34;
    --icon-bg: #262c35;
    --border: #2c333e;
    --ink: #eef1f5;
    --ink-muted: #93a0b0;
    --accent: {accent};
  }}
  * {{ box-sizing: border-box; margin: 0; padding: 0; }}
  body {{
    font-family: "Noto Sans", "Inter", system-ui, -apple-system, sans-serif;
    background: var(--bg);
    color: var(--ink);
    min-height: 100vh;
    padding: clamp(28px, 6vh, 64px) 20px 48px;
    display: flex;
    justify-content: center;
    -webkit-font-smoothing: antialiased;
  }}
  .wrap {{
    width: 100%;
    max-width: 760px;
  }}
  .hero {{
    margin-bottom: 28px;
  }}
  .brand-row {{
    display: flex;
    align-items: center;
    gap: 12px;
    margin-bottom: 18px;
  }}
  .brand-mark {{
    width: 42px;
    height: 42px;
    object-fit: contain;
    flex-shrink: 0;
    display: block;
  }}
  .brand-name {{
    font-size: 24px;
    font-weight: 700;
    letter-spacing: -0.025em;
    color: var(--ink);
  }}
  .subtitle {{
    margin-top: -10px;
    margin-bottom: 18px;
    color: var(--ink-muted);
    font-size: 13.5px;
    line-height: 1.45;
  }}
  .search-form {{
    display: flex;
    align-items: center;
    gap: 8px;
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 14px;
    padding: 5px 6px 5px 16px;
    transition: border-color 0.14s ease, box-shadow 0.14s ease;
  }}
  .search-form:focus-within {{
    border-color: var(--accent);
    box-shadow: 0 0 0 2px color-mix(in srgb, var(--accent) 26%, transparent);
  }}
  .search-icon {{
    width: 18px;
    height: 18px;
    color: var(--ink-muted);
    flex-shrink: 0;
  }}
  .search-input {{
    flex: 1;
    min-width: 0;
    height: 42px;
    background: transparent;
    color: var(--ink);
    border: none;
    font-size: 15px;
    outline: none;
  }}
  .search-input::placeholder {{
    color: var(--ink-muted);
  }}
  .search-btn {{
    height: 40px;
    min-width: 44px;
    padding: 0 18px;
    background: var(--accent);
    color: #ffffff;
    border: none;
    border-radius: 10px;
    font-size: 14px;
    font-weight: 600;
    cursor: pointer;
    flex-shrink: 0;
  }}
  .search-btn:hover {{
    filter: brightness(1.08);
  }}
  .search-btn:focus-visible,
  .pin-tile:focus-visible,
  .recent-item:focus-visible {{
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }}
  .section {{
    margin-top: 30px;
  }}
  .section-heading {{
    font-size: 14px;
    font-weight: 600;
    color: var(--ink-muted);
    margin-bottom: 14px;
  }}
  .pin-grid {{
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(84px, 1fr));
    gap: 14px 10px;
  }}
  .pin-tile {{
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
    padding: 8px 4px;
    border-radius: 12px;
    color: var(--ink);
    text-decoration: none;
    transition: background 0.14s ease;
    min-height: 44px;
  }}
  .pin-tile:hover {{
    background: var(--surface);
  }}
  .pin-icon-box {{
    width: 54px;
    height: 54px;
    border-radius: 14px;
    background: var(--surface);
    border: 1px solid var(--border);
    display: flex;
    align-items: center;
    justify-content: center;
    overflow: hidden;
    flex-shrink: 0;
  }}
  .pin-tile:hover .pin-icon-box {{
    background: var(--surface-hover);
    border-color: color-mix(in srgb, var(--accent) 55%, var(--border));
  }}
  .site-logo {{
    width: 30px;
    height: 30px;
    border-radius: 6px;
    object-fit: contain;
    display: block;
  }}
  .pin-label {{
    width: 100%;
    text-align: center;
    font-size: 12.5px;
    font-weight: 500;
    color: var(--ink);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }}
  .recent-list {{
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(220px, 1fr));
    gap: 10px;
  }}
  .recent-item {{
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 10px 12px;
    min-height: 54px;
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 12px;
    color: var(--ink);
    text-decoration: none;
    transition: background 0.14s ease, border-color 0.14s ease;
    overflow: hidden;
  }}
  .recent-item:hover {{
    background: var(--surface-hover);
    border-color: color-mix(in srgb, var(--accent) 55%, var(--border));
  }}
  .recent-icon-box {{
    width: 36px;
    height: 36px;
    border-radius: 10px;
    background: var(--icon-bg);
    display: flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
    overflow: hidden;
  }}
  .recent-icon-box .site-logo {{
    width: 22px;
    height: 22px;
    border-radius: 4px;
  }}
  .meta {{
    min-width: 0;
    flex: 1;
  }}
  .recent-title {{
    font-size: 13.5px;
    font-weight: 600;
    color: var(--ink);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }}
  .recent-host {{
    font-size: 12px;
    color: var(--ink-muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    margin-top: 1px;
  }}
  @media (max-width: 560px) {{
    body {{
      padding: 18px 14px 28px;
    }}
    .hero {{
      margin-bottom: 20px;
    }}
    .brand-row {{
      gap: 10px;
      margin-bottom: 14px;
    }}
    .brand-mark {{
      width: 38px;
      height: 38px;
    }}
    .brand-name {{
      font-size: 21px;
    }}
    .search-form {{
      border-radius: 12px;
      padding: 4px 5px 4px 12px;
    }}
    .search-input {{
      height: 40px;
      font-size: 16px;
    }}
    .search-btn {{
      height: 38px;
      padding: 0 14px;
    }}
    .section {{
      margin-top: 22px;
    }}
    .pin-grid {{
      grid-template-columns: repeat(4, minmax(0, 1fr));
      gap: 10px 6px;
    }}
    .pin-icon-box {{
      width: 48px;
      height: 48px;
      border-radius: 12px;
    }}
    .site-logo {{
      width: 26px;
      height: 26px;
    }}
    .pin-label {{
      font-size: 11.5px;
    }}
    .recent-list {{
      grid-template-columns: 1fr;
      gap: 8px;
    }}
  }}
</style>
</head>
<body>
  <main class="wrap">
    <header class="hero">
      <div class="brand-row">
        <img class="brand-mark" src="{logo_uri}" alt="RustFish">
        <h1 class="brand-name">RustFish</h1>
      </div>
      {subtitle_html}
      <form class="search-form" method="GET" action="{action}" role="search">
        <svg class="search-icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true">
          <circle cx="11" cy="11" r="7"/>
          <path d="M20 20l-3.8-3.8" stroke-linecap="round"/>
        </svg>
        <input class="search-input" type="search" name="{param}" placeholder="Search {engine_name} or enter address" autocomplete="off" aria-label="Search or enter address" autofocus>
        <button class="search-btn" type="submit">Go</button>
      </form>
    </header>
    <section class="section" aria-label="Pinned sites">
      <h2 class="section-heading">{pinned_heading}</h2>
      <div class="pin-grid">{pinned_tiles}</div>
    </section>
    {recent_section}
  </main>
  <script>
    (function() {{
      var fallbackSvg = "data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24' fill='none' stroke='%2393a0b0' stroke-width='1.8'%3E%3Ccircle cx='12' cy='12' r='9'/%3E%3Cellipse cx='12' cy='12' rx='4' ry='9'/%3E%3Cline x1='3' y1='12' x2='21' y2='12'/%3E%3C/svg%3E";
      var imgs = document.querySelectorAll('img.site-logo');
      for (var i = 0; i < imgs.length; i++) {{
        imgs[i].addEventListener('error', function() {{
          var step = parseInt(this.getAttribute('data-step') || '0', 10);
          var fb = this.getAttribute('data-fallback');
          if (step === 0 && fb) {{
            this.setAttribute('data-step', '1');
            this.src = fb;
          }} else {{
            this.setAttribute('data-step', '2');
            this.src = fallbackSvg;
          }}
        }});
      }}
    }})();
  </script>
</body>
</html>"#
    )
}

fn favicon_urls_for(url: &str) -> (String, String) {
    let host = extract_host_or_url(url);
    let clean_host = host.split('/').next().unwrap_or(&host).trim();
    if clean_host.is_empty() || !clean_host.contains('.') {
        return (String::new(), String::new());
    }
    let primary = format!("https://icons.duckduckgo.com/ip3/{clean_host}.ico");
    let fallback = format!("https://{clean_host}/favicon.ico");
    (primary, fallback)
}

fn render_pinned_tile(title: &str, url: &str) -> String {
    let host = extract_host_or_url(url);
    let esc_url = html_escape(url);
    let label = if title.trim().is_empty() {
        host.as_str()
    } else {
        title.trim()
    };
    let esc_title = html_escape(label);
    let (primary_icon, fallback_icon) = favicon_urls_for(url);
    let esc_primary = html_escape(&primary_icon);
    let esc_fallback = html_escape(&fallback_icon);
    format!(
        r#"<a class="pin-tile" href="{esc_url}" title="{esc_title}">
  <div class="pin-icon-box">
    <img class="site-logo" src="{esc_primary}" data-fallback="{esc_fallback}" alt="" loading="lazy">
  </div>
  <span class="pin-label">{esc_title}</span>
</a>"#
    )
}

fn render_recent_row(title: &str, url: &str) -> String {
    let host = extract_host_or_url(url);
    let esc_url = html_escape(url);
    let label = if title.trim().is_empty() {
        host.as_str()
    } else {
        title.trim()
    };
    let esc_title = html_escape(label);
    let esc_host = html_escape(&host);
    let (primary_icon, fallback_icon) = favicon_urls_for(url);
    let esc_primary = html_escape(&primary_icon);
    let esc_fallback = html_escape(&fallback_icon);
    format!(
        r#"<a class="recent-item" href="{esc_url}">
  <div class="recent-icon-box">
    <img class="site-logo" src="{esc_primary}" data-fallback="{esc_fallback}" alt="" loading="lazy">
  </div>
  <div class="meta">
    <div class="recent-title">{esc_title}</div>
    <div class="recent-host">{esc_host}</div>
  </div>
</a>"#
    )
}

/// Renders a dark Breeze error page when WebKit fails to load a URL.
pub fn render_error_page(failing_uri: &str, message: &str) -> String {
    let esc_uri = html_escape(failing_uri);
    let esc_msg = html_escape(message);
    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1.0">
<title>Unable to load page</title>
<style>
  body {{
    font-family: "Noto Sans", system-ui, sans-serif;
    background: #1b1e23;
    color: #eff0f1;
    display: flex;
    align-items: center;
    justify-content: center;
    min-height: 100vh;
    margin: 0;
    padding: 20px;
  }}
  .card {{
    background: #232629;
    border: 1px solid #31363b;
    border-radius: 14px;
    padding: 24px;
    max-width: 480px;
    width: 100%;
  }}
  h1 {{ font-size: 20px; margin: 0 0 10px; color: #3daee9; }}
  p {{ font-size: 14px; color: #bdc3c7; line-height: 1.5; word-break: break-word; }}
  .uri {{ font-family: monospace; font-size: 12px; color: #9ca3af; margin: 12px 0; }}
  .actions {{ display: flex; gap: 10px; margin-top: 18px; }}
  a.btn {{
    display: inline-block;
    padding: 10px 16px;
    border-radius: 10px;
    text-decoration: none;
    font-weight: 600;
    font-size: 14px;
  }}
  .primary {{ background: #3daee9; color: #fff; }}
  .secondary {{ background: #31363b; color: #eff0f1; }}
</style>
</head>
<body>
  <div class="card">
    <h1>Page could not be loaded</h1>
    <p>{esc_msg}</p>
    <div class="uri">{esc_uri}</div>
    <div class="actions">
      <a class="btn primary" href="{esc_uri}">Try Again</a>
      <a class="btn secondary" href="about:home">Home</a>
    </div>
  </div>
</body>
</html>"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("rustma-angelfish-test-{tag}-{nanos}"))
    }

    #[test]
    fn url_resolution_handles_schemes_domains_and_queries() {
        assert_eq!(
            resolve_input_to_url("", SearchEngine::DuckDuckGo),
            "about:home"
        );
        assert_eq!(
            resolve_input_to_url("about:home", SearchEngine::Google),
            "about:home"
        );
        assert_eq!(
            resolve_input_to_url("https://kde.org/plasma", SearchEngine::DuckDuckGo),
            "https://kde.org/plasma"
        );
        assert_eq!(
            resolve_input_to_url("file:///tmp/index.html", SearchEngine::DuckDuckGo),
            "file:///tmp/index.html"
        );
        assert_eq!(
            resolve_input_to_url("kde.org/plasma", SearchEngine::DuckDuckGo),
            "https://kde.org/plasma"
        );
        assert_eq!(
            resolve_input_to_url("localhost:8080/api", SearchEngine::DuckDuckGo),
            "http://localhost:8080/api"
        );
        assert_eq!(
            resolve_input_to_url("192.168.1.1", SearchEngine::DuckDuckGo),
            "http://192.168.1.1"
        );
        assert_eq!(
            resolve_input_to_url("rust plasma mobile", SearchEngine::DuckDuckGo),
            "https://duckduckgo.com/?q=rust+plasma+mobile"
        );
        assert_eq!(
            resolve_input_to_url("c++ & rust", SearchEngine::Google),
            "https://www.google.com/search?q=c%2B%2B+%26+rust"
        );
        assert_eq!(
            resolve_input_to_url("KDE Plasma", SearchEngine::Wikipedia),
            "https://en.wikipedia.org/w/index.php?search=KDE+Plasma"
        );
    }

    #[test]
    fn bookmarks_crud_and_persistence() {
        let dir = unique_temp_dir("bookmarks");
        {
            let mut store = BrowserStorage::open_in(dir.clone());
            assert!(store.bookmarks.is_empty());
            assert!(store.add_bookmark("https://kde.org/", "KDE"));
            assert!(store.is_bookmarked("https://kde.org"));
            assert!(!store.add_bookmark("https://kde.org", "KDE Community"));
            assert_eq!(store.bookmarks.len(), 1);
            assert_eq!(store.bookmarks[0].title, "KDE Community");
            assert!(store.add_bookmark("https://rust-lang.org", "Rust"));
            assert_eq!(store.search_bookmarks("rust").len(), 1);
        }

        // Reload from disk
        let mut reloaded = BrowserStorage::open_in(dir.clone());
        assert_eq!(reloaded.bookmarks.len(), 2);
        assert!(!reloaded.toggle_bookmark("https://kde.org", "KDE"));
        assert!(!reloaded.is_bookmarked("https://kde.org"));
        assert_eq!(reloaded.bookmarks.len(), 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn history_deduplication_and_persistence() {
        let dir = unique_temp_dir("history");
        {
            let mut store = BrowserStorage::open_in(dir.clone());
            store.record_visit("about:home", "Home");
            assert!(store.history.is_empty());

            store.record_visit("https://kde.org", "KDE");
            store.record_visit("https://rust-lang.org", "Rust");
            store.record_visit("https://kde.org/", "KDE Updated");

            assert_eq!(store.history.len(), 2);
            assert_eq!(store.history[0].url, "https://kde.org/");
            assert_eq!(store.history[0].title, "KDE Updated");
            assert_eq!(store.history[0].visit_count, 2);
            assert_eq!(store.search_history("rust").len(), 1);
        }

        let mut reloaded = BrowserStorage::open_in(dir.clone());
        assert_eq!(reloaded.history.len(), 2);
        assert_eq!(reloaded.history[0].visit_count, 2);
        reloaded.clear_history();
        assert!(reloaded.history.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn settings_round_trip_and_home_page_render() {
        let dir = unique_temp_dir("settings");
        {
            let mut store = BrowserStorage::open_in(dir.clone());
            store.settings.adblock_enabled = false;
            store.settings.desktop_mode = true;
            store.settings.search_engine = SearchEngine::Startpage;
            store.settings.zoom_level = 1.25;
            store.save_settings().unwrap();
            store.add_bookmark("https://kde.org", "KDE <Home>");
        }

        let reloaded = BrowserStorage::open_in(dir.clone());
        assert!(!reloaded.settings.adblock_enabled);
        assert!(reloaded.settings.desktop_mode);
        assert_eq!(reloaded.settings.search_engine, SearchEngine::Startpage);
        assert!((reloaded.settings.zoom_level - 1.25).abs() < 1e-6);
        assert_eq!(reloaded.settings.active_user_agent(), DESKTOP_USER_AGENT);

        let html = render_home_page(
            &reloaded.bookmarks,
            &reloaded.history,
            &reloaded.settings,
            false,
        );
        assert!(html.contains("RustFish"));
        assert!(html.contains("KDE &lt;Home&gt;"));
        assert!(html.contains("https://www.startpage.com/sp/search"));

        let _ = fs::remove_dir_all(&dir);
    }
}
