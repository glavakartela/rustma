// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! RustFish — native Rust port of KDE Plasma Mobile Angelfish web browser.

mod adblock;
mod browser;
mod ffi;
mod storage;

use storage::{render_home_page, resolve_input_to_url, BrowserStorage, SearchEngine, HOME_URL};
use std::env;
use std::fs;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn print_usage() {
    println!("RustFish (rustma-angelfish) {VERSION}");
    println!("Usage: rustma-angelfish [OPTIONS] [URL]");
    println!();
    println!("Options:");
    println!("  -h, --help       Show this help message");
    println!("  -v, --version    Show version information");
    println!("      --self-test  Run internal storage, URL, and adblock checks without a display");
}

fn run_self_test() -> Result<(), String> {
    // 1. URL resolution & search query encoding
    let home = resolve_input_to_url("", SearchEngine::DuckDuckGo);
    if home != HOME_URL {
        return Err(format!("expected {HOME_URL}, got {home}"));
    }
    let domain = resolve_input_to_url("plasma-mobile.org/docs", SearchEngine::DuckDuckGo);
    if domain != "https://plasma-mobile.org/docs" {
        return Err(format!("unexpected domain URL: {domain}"));
    }
    let search = resolve_input_to_url("kde plasma mobile", SearchEngine::DuckDuckGo);
    if search != "https://duckduckgo.com/?q=kde+plasma+mobile" {
        return Err(format!("unexpected search URL: {search}"));
    }

    // 2. Adblock checks
    if !adblock::is_blocked_url("https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js") {
        return Err("adblock failed to block known ad domain".to_string());
    }
    if adblock::is_blocked_url("https://kde.org") {
        return Err("adblock falsely blocked kde.org".to_string());
    }
    let css = adblock::build_cosmetic_css();
    let js = adblock::build_blocker_script();
    if !css.contains("display: none !important;") || !js.contains("__rustfishAdblockInstalled") {
        return Err("adblock failed to generate cosmetic CSS or blocker JS".to_string());
    }

    // 3. Persistent JSON storage round-trip in isolated temp dir
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_dir = env::temp_dir().join(format!("rustma-angelfish-selftest-{nanos}"));
    {
        let mut store = BrowserStorage::open_in(tmp_dir.clone());
        if !store.add_bookmark("https://kde.org", "KDE") {
            let _ = fs::remove_dir_all(&tmp_dir);
            return Err("failed to add bookmark".to_string());
        }
        store.record_visit("https://kde.org", "KDE");
        store.record_visit("https://kde.org", "KDE Community");
        store.settings.desktop_mode = true;
        store.settings.search_engine = SearchEngine::Qwant;
        store
            .save_settings()
            .map_err(|e| format!("failed to save settings: {e}"))?;
    }

    let reloaded = BrowserStorage::open_in(tmp_dir.clone());
    let _ = fs::remove_dir_all(&tmp_dir);

    if !reloaded.is_bookmarked("https://kde.org") {
        return Err("bookmark did not persist".to_string());
    }
    if reloaded.history.len() != 1 || reloaded.history[0].visit_count != 2 {
        return Err("history deduplication or persistence failed".to_string());
    }
    if !reloaded.settings.desktop_mode || reloaded.settings.search_engine != SearchEngine::Qwant {
        return Err("settings persistence failed".to_string());
    }

    let html = render_home_page(
        &reloaded.bookmarks,
        &reloaded.history,
        &reloaded.settings,
        false,
    );
    if !html.contains("RustFish") || !html.contains("https://www.qwant.com/") {
        return Err("about:home HTML render failed".to_string());
    }

    println!("rustma-angelfish self-test OK (URL resolution, adblock, JSON storage, about:home)");
    Ok(())
}

fn main() -> ExitCode {
    let mut initial_url: Option<String> = None;

    for arg in env::args().skip(1) {
        match arg.as_str() {
            "-h" | "--help" => {
                print_usage();
                return ExitCode::SUCCESS;
            }
            "-v" | "--version" => {
                println!("RustFish (rustma-angelfish) {VERSION}");
                return ExitCode::SUCCESS;
            }
            "--self-test" => {
                return match run_self_test() {
                    Ok(()) => ExitCode::SUCCESS,
                    Err(e) => {
                        eprintln!("rustma-angelfish self-test FAILED: {e}");
                        ExitCode::FAILURE
                    }
                };
            }
            other => {
                if initial_url.is_none() {
                    initial_url = Some(other.to_string());
                }
            }
        }
    }

    browser::run_browser(initial_url);
    ExitCode::SUCCESS
}
