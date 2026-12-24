// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Time/Date/Region, Icons, Fonts, Animations, Default Apps, Users, Autostart, Feedback/Accounts.

use super::{has_tool, kconfig_path, kwin_reconfigure, run_cmd};
use crate::config;
use std::collections::HashSet;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

// ========================================================================= Time, Date & Region

#[derive(Clone, Debug)]
pub struct LanguageItem {
    pub code: String,
    pub native_name: String,
    pub english_name: String,
}

#[derive(Clone, Debug)]
pub struct RegionTimeState {
    pub time_text: String,
    pub date_text: String,
    pub use_24h: bool,
    pub ntp_enabled: bool,
    pub timezone: String,
    pub locale: String,
    pub timezones: Vec<String>,
    pub languages: Vec<LanguageItem>,
    pub status: String,
}

/// Core world languages matching stock KDE Plasma's Region & Language KCM.
const PLASMA_LANGUAGES: &[(&str, &str, &str)] = &[
    ("en_US.UTF-8", "English (United States)", "English (US)"),
    ("en_GB.UTF-8", "English (United Kingdom)", "English (UK)"),
    ("ru_RU.UTF-8", "Русский", "Russian"),
    ("uk_UA.UTF-8", "Українська", "Ukrainian"),
    ("be_BY.UTF-8", "Беларуская", "Belarusian"),
    ("kk_KZ.UTF-8", "Қазақша", "Kazakh"),
    ("de_DE.UTF-8", "Deutsch", "German"),
    ("fr_FR.UTF-8", "Français", "French"),
    ("es_ES.UTF-8", "Español (España)", "Spanish (Spain)"),
    ("es_MX.UTF-8", "Español (México)", "Spanish (Mexico)"),
    ("it_IT.UTF-8", "Italiano", "Italian"),
    ("pt_BR.UTF-8", "Português (Brasil)", "Portuguese (Brazil)"),
    ("pt_PT.UTF-8", "Português (Portugal)", "Portuguese (Portugal)"),
    ("pl_PL.UTF-8", "Polski", "Polish"),
    ("cs_CZ.UTF-8", "Čeština", "Czech"),
    ("sk_SK.UTF-8", "Slovenčina", "Slovak"),
    ("nl_NL.UTF-8", "Nederlands", "Dutch"),
    ("sv_SE.UTF-8", "Svenska", "Swedish"),
    ("nb_NO.UTF-8", "Norsk bokmål", "Norwegian Bokmål"),
    ("da_DK.UTF-8", "Dansk", "Danish"),
    ("fi_FI.UTF-8", "Suomi", "Finnish"),
    ("tr_TR.UTF-8", "Türkçe", "Turkish"),
    ("el_GR.UTF-8", "Ελληνικά", "Greek"),
    ("hu_HU.UTF-8", "Magyar", "Hungarian"),
    ("ro_RO.UTF-8", "Română", "Romanian"),
    ("bg_BG.UTF-8", "Български", "Bulgarian"),
    ("hr_HR.UTF-8", "Hrvatski", "Croatian"),
    ("sr_RS.UTF-8", "Српски", "Serbian"),
    ("sl_SI.UTF-8", "Slovenščina", "Slovenian"),
    ("lt_LT.UTF-8", "Lietuvių", "Lithuanian"),
    ("lv_LV.UTF-8", "Latviešu", "Latvian"),
    ("et_EE.UTF-8", "Eesti", "Estonian"),
    ("ar_EG.UTF-8", "العربية", "Arabic"),
    ("he_IL.UTF-8", "עברית", "Hebrew"),
    ("fa_IR.UTF-8", "فارسی", "Persian"),
    ("hi_IN.UTF-8", "हिन्दी", "Hindi"),
    ("zh_CN.UTF-8", "中文 (简体)", "Chinese (Simplified)"),
    ("zh_TW.UTF-8", "中文 (繁體)", "Chinese (Traditional)"),
    ("ja_JP.UTF-8", "日本語", "Japanese"),
    ("ko_KR.UTF-8", "한국어", "Korean"),
    ("vi_VN.UTF-8", "Tiếng Việt", "Vietnamese"),
    ("th_TH.UTF-8", "ไทย", "Thai"),
    ("id_ID.UTF-8", "Bahasa Indonesia", "Indonesian"),
    ("ms_MY.UTF-8", "Bahasa Melayu", "Malay"),
    ("ka_GE.UTF-8", "ქართული", "Georgian"),
    ("hy_AM.UTF-8", "Հայերեն", "Armenian"),
    ("az_AZ.UTF-8", "Azərbaycan", "Azerbaijani"),
    ("uz_UZ.UTF-8", "Oʻzbekcha", "Uzbek"),
    ("ca_ES.UTF-8", "Català", "Catalan"),
    ("eu_ES.UTF-8", "Euskara", "Basque"),
    ("gl_ES.UTF-8", "Galego", "Galician"),
    ("is_IS.UTF-8", "Íslenska", "Icelandic"),
    ("ga_IE.UTF-8", "Gaeilge", "Irish"),
    ("cy_GB.UTF-8", "Cymraeg", "Welsh"),
];

pub fn list_languages() -> Vec<LanguageItem> {
    let mut list: Vec<LanguageItem> = PLASMA_LANGUAGES
        .iter()
        .map(|(code, native, english)| LanguageItem {
            code: (*code).to_owned(),
            native_name: (*native).to_owned(),
            english_name: (*english).to_owned(),
        })
        .collect();
    let mut seen: HashSet<String> = list
        .iter()
        .map(|item| item.code.to_ascii_lowercase())
        .collect();

    // Append any additional UTF-8 locales available on the system (/usr/share/i18n/SUPPORTED).
    if let Ok(text) = fs::read_to_string("/usr/share/i18n/SUPPORTED") {
        for line in text.lines() {
            let Some(loc) = line.split_whitespace().next() else {
                continue;
            };
            if !loc.ends_with(".UTF-8") || loc.contains('@') {
                continue;
            }
            if seen.insert(loc.to_ascii_lowercase()) {
                let short = loc.trim_end_matches(".UTF-8");
                list.push(LanguageItem {
                    code: loc.to_owned(),
                    native_name: short.to_owned(),
                    english_name: loc.to_owned(),
                });
            }
        }
    }
    list
}

pub fn current_locale() -> String {
    if let Some(saved) = config::read_value("General", "Language") {
        let trimmed = saved.trim();
        if !trimmed.is_empty() {
            return trimmed.to_owned();
        }
    }
    if let Ok(text) = fs::read_to_string(kconfig_path("plasma-localerc")) {
        for line in text.lines() {
            if let Some(val) = line.trim().strip_prefix("LANG=") {
                let trimmed = val.trim();
                if !trimmed.is_empty() {
                    return trimmed.to_owned();
                }
            }
        }
    }
    env::var("LANG")
        .or_else(|_| env::var("LC_ALL"))
        .unwrap_or_else(|_| "en_US.UTF-8".into())
}

pub fn set_system_language(locale_code: &str) -> String {
    let locale = locale_code.trim();
    if locale.is_empty() {
        return "Invalid locale".into();
    }
    config::write_value("General", "Language", locale);
    let short_lang = locale.split('.').next().unwrap_or(locale);
    let plasma_localerc = kconfig_path("plasma-localerc");
    if let Some(parent) = plasma_localerc.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let content = format!(
        "[Formats]\nLANG={locale}\n\n[Translations]\nLANGUAGE={short_lang}\n"
    );
    let _ = fs::write(&plasma_localerc, content);

    if has_tool("localectl") {
        let (ok, _, _) = run_cmd("localectl", &["set-locale", &format!("LANG={locale}")]);
        if ok {
            return format!("Language set to {locale} (applied to system & session)");
        }
    }
    format!("Language saved as {locale} (restart session to apply everywhere)")
}

fn format_local_time(use_24h: bool) -> (String, String) {
    let Some(lt) = rustma_kit::timefmt::now_local() else {
        return ("--:--:--".into(), String::new());
    };
    let time_str = if use_24h {
        format!("{:02}:{:02}:{:02}", lt.hour, lt.minute, lt.second)
    } else {
        let (h12, ampm) = match lt.hour {
            0 => (12, "AM"),
            1..=11 => (lt.hour, "AM"),
            12 => (12, "PM"),
            h => (h - 12, "PM"),
        };
        format!("{h12:02}:{:02}:{:02} {ampm}", lt.minute, lt.second)
    };
    const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] = [
        "January", "February", "March", "April", "May", "June",
        "July", "August", "September", "October", "November", "December",
    ];
    let wd = WEEKDAYS.get(lt.weekday as usize).copied().unwrap_or("");
    let mo = MONTHS
        .get(lt.month.saturating_sub(1) as usize)
        .copied()
        .unwrap_or("");
    let date_str = format!("{wd}, {} {mo} {}", lt.day, lt.year);
    (time_str, date_str)
}

/// Lightweight local time/date snapshot without invoking `timedatectl` or scanning zoneinfo.
pub fn current_time_and_date() -> (String, String) {
    let use_24h = config::read_bool("Clock", "Use24HourFormat", true);
    format_local_time(use_24h)
}

fn current_timezone() -> String {
    if let Ok(target) = fs::read_link("/etc/localtime") {
        let s = target.to_string_lossy();
        if let Some(pos) = s.find("zoneinfo/") {
            return s[pos + "zoneinfo/".len()..].to_string();
        }
    }
    if let Ok(tz) = fs::read_to_string("/etc/timezone") {
        let trimmed = tz.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    env::var("TZ").unwrap_or_else(|_| "UTC".into())
}

pub fn list_timezones() -> Vec<String> {
    let mut zones = Vec::new();
    // Fast & accurate: /usr/share/zoneinfo/zone1970.tab
    if let Ok(text) = fs::read_to_string("/usr/share/zoneinfo/zone1970.tab") {
        for line in text.lines() {
            let l = line.trim();
            if l.is_empty() || l.starts_with('#') {
                continue;
            }
            let parts: Vec<&str> = l.split('\t').collect();
            if parts.len() >= 3 {
                zones.push(parts[2].trim().to_string());
            }
        }
    }
    if zones.is_empty() && has_tool("timedatectl") {
        let (ok, out, _) = run_cmd("timedatectl", &["list-timezones"]);
        if ok {
            zones = out.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
        }
    }
    if zones.is_empty() {
        zones = vec![
            "UTC".into(),
            "Europe/Kyiv".into(),
            "Europe/London".into(),
            "Europe/Berlin".into(),
            "Europe/Warsaw".into(),
            "Europe/Moscow".into(),
            "America/New_York".into(),
            "America/Los_Angeles".into(),
            "Asia/Tokyo".into(),
        ];
    }
    zones.sort();
    zones.dedup();
    zones
}

pub fn region_time_state() -> RegionTimeState {
    let use_24h = config::read_bool("Clock", "Use24HourFormat", true);
    let (time_text, date_text) = format_local_time(use_24h);
    let mut timezone = current_timezone();
    let mut ntp_enabled = config::read_bool("Clock", "NtpSync", true);

    if has_tool("timedatectl") {
        let (ok, out, _) = run_cmd("timedatectl", &["status"]);
        if ok {
            for line in out.lines() {
                let l = line.trim();
                if let Some(rest) = l.strip_prefix("Time zone:") {
                    if let Some(tz) = rest.trim().split_whitespace().next() {
                        timezone = tz.to_string();
                    }
                } else if let Some(rest) = l.strip_prefix("NTP service:") {
                    ntp_enabled = rest.trim().eq_ignore_ascii_case("active");
                }
            }
        }
    }

    let locale = current_locale();
    let timezones = list_timezones();
    let languages = list_languages();

    RegionTimeState {
        time_text,
        date_text,
        use_24h,
        ntp_enabled,
        timezone,
        locale,
        timezones,
        languages,
        status: String::new(),
    }
}

pub fn set_24h_format(use_24h: bool) {
    config::write_bool("Clock", "Use24HourFormat", use_24h);
}

pub fn set_ntp(enabled: bool) -> String {
    config::write_bool("Clock", "NtpSync", enabled);
    if has_tool("timedatectl") {
        let (ok, _, err) = run_cmd("timedatectl", &["set-ntp", if enabled { "true" } else { "false" }]);
        if ok {
            return if enabled { "Automatic NTP enabled".into() } else { "Automatic NTP disabled".into() };
        }
        return format!("Saved preference (timedatectl: {})", err.lines().next().unwrap_or("unavailable").trim());
    }
    "Saved preference".into()
}

pub fn set_timezone(tz: &str) -> String {
    if has_tool("timedatectl") {
        let (ok, _, err) = run_cmd("timedatectl", &["set-timezone", tz]);
        if ok {
            return format!("Timezone changed to {tz}");
        }
        return format!("Could not apply {tz}: {}", err.lines().next().unwrap_or("requires privileges").trim());
    }
    "timedatectl unavailable".into()
}

// ========================================================================= Icon Themes

#[derive(Clone, Debug)]
pub struct IconThemeItem {
    pub id: String,
    pub name: String,
    pub comment: String,
    pub current: bool,
}

pub fn list_icon_themes() -> (Vec<IconThemeItem>, String) {
    let kdeglobals = kconfig_path("kdeglobals");
    let current = config::read_value_in(&kdeglobals, "Icons", "Theme")
        .unwrap_or_else(|| "breeze-dark".into());

    let mut dirs = Vec::new();
    if let Some(home) = env::var_os("HOME") {
        dirs.push(PathBuf::from(home).join(".local/share/icons"));
    }
    dirs.push(PathBuf::from("/usr/local/share/icons"));
    dirs.push(PathBuf::from("/usr/share/icons"));

    let mut seen = HashSet::new();
    let mut items = Vec::new();
    for base in dirs {
        let Ok(entries) = fs::read_dir(&base) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let id = entry.file_name().to_string_lossy().to_string();
            if matches!(id.as_str(), "hicolor" | "locolor" | "default" | "AdwaitaLegacy")
                || id.contains("cursor")
                || !seen.insert(id.clone())
            {
                continue;
            }
            let index_file = path.join("index.theme");
            let Ok(text) = fs::read_to_string(&index_file) else { continue };
            // Must have Directories= so we skip cursor-only themes
            let mut has_dirs = false;
            let mut name = id.clone();
            let mut comment = String::new();
            let mut in_main = false;
            for line in text.lines() {
                let l = line.trim();
                if l.starts_with('[') {
                    in_main = l == "[Icon Theme]";
                    continue;
                }
                if !in_main {
                    continue;
                }
                if let Some((k, v)) = l.split_once('=') {
                    match k.trim() {
                        "Name" => name = v.trim().to_string(),
                        "Comment" => comment = v.trim().to_string(),
                        "Directories" if !v.trim().is_empty() => has_dirs = true,
                        _ => {}
                    }
                }
            }
            if !has_dirs {
                continue;
            }
            items.push(IconThemeItem {
                current: id == current,
                id,
                name,
                comment,
            });
        }
    }
    items.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    (items, current)
}

pub fn set_icon_theme(id: &str) -> String {
    let kdeglobals = kconfig_path("kdeglobals");
    config::write_value_in(&kdeglobals, "Icons", "Theme", id);
    format!("Icon theme set to {id}")
}

// ========================================================================= Fonts

pub const FONT_FAMILIES: &[&str] = &[
    "Noto Sans",
    "DejaVu Sans",
    "Liberation Sans",
    "Inter",
    "Roboto",
    "Ubuntu",
    "Cantarell",
    "Hack",
];
pub const FONT_SIZES: &[i32] = &[8, 9, 10, 11, 12, 14];

#[derive(Clone, Debug)]
pub struct FontState {
    pub family_index: i32,
    pub size_index: i32,
    pub current_spec: String,
}

pub fn font_state() -> FontState {
    let kdeglobals = kconfig_path("kdeglobals");
    let raw = config::read_value_in(&kdeglobals, "General", "font")
        .unwrap_or_else(|| "Noto Sans,10,-1,5,400,0,0,0,0,0,0,0,0,0,0,1".into());
    let parts: Vec<&str> = raw.split(',').collect();
    let family = parts.first().map(|s| s.trim()).unwrap_or("Noto Sans");
    let size: i32 = parts.get(1).and_then(|s| s.trim().parse().ok()).unwrap_or(10);

    let family_index = FONT_FAMILIES
        .iter()
        .position(|f| f.eq_ignore_ascii_case(family))
        .unwrap_or(0) as i32;
    let size_index = FONT_SIZES
        .iter()
        .position(|&s| s == size)
        .unwrap_or(2) as i32;

    FontState {
        family_index,
        size_index,
        current_spec: format!("{family}, {size} pt"),
    }
}

pub fn set_font(family_index: i32, size_index: i32) -> String {
    let fi = family_index.clamp(0, (FONT_FAMILIES.len() - 1) as i32) as usize;
    let si = size_index.clamp(0, (FONT_SIZES.len() - 1) as i32) as usize;
    let fam = FONT_FAMILIES[fi];
    let sz = FONT_SIZES[si];
    let spec = format!("{fam},{sz},-1,5,400,0,0,0,0,0,0,0,0,0,0,1");
    let kdeglobals = kconfig_path("kdeglobals");
    config::write_value_in(&kdeglobals, "General", "font", &spec);
    format!("{fam}, {sz} pt")
}

// ========================================================================= Animations

pub const ANIM_FACTORS: &[f32] = &[0.0, 0.25, 0.5, 1.0, 1.5, 2.0];
pub const ANIM_LABELS: &[&str] = &["Instant", "Very Fast", "Fast", "Normal", "Slow", "Very Slow"];

pub fn animation_speed_index() -> i32 {
    let kdeglobals = kconfig_path("kdeglobals");
    let val: f32 = config::read_value_in(&kdeglobals, "KDE", "AnimationDurationFactor")
        .and_then(|v| v.parse().ok())
        .unwrap_or(1.0);
    let mut best = 3usize;
    let mut best_diff = f32::MAX;
    for (i, &f) in ANIM_FACTORS.iter().enumerate() {
        let d = (f - val).abs();
        if d < best_diff {
            best_diff = d;
            best = i;
        }
    }
    best as i32
}

pub fn set_animation_speed(index: i32) -> String {
    let idx = index.clamp(0, (ANIM_FACTORS.len() - 1) as i32) as usize;
    let factor = ANIM_FACTORS[idx];
    let kdeglobals = kconfig_path("kdeglobals");
    config::write_value_in(&kdeglobals, "KDE", "AnimationDurationFactor", &format!("{factor}"));
    kwin_reconfigure();
    format!("Animation speed: {} ({factor}x)", ANIM_LABELS[idx])
}

// ========================================================================= Default Applications

#[derive(Clone, Debug)]
pub struct DefaultAppsState {
    pub browsers: Vec<String>,
    pub browser_index: i32,
    pub terminals: Vec<String>,
    pub terminal_index: i32,
    pub file_managers: Vec<String>,
    pub file_manager_index: i32,
    pub status: String,
}

fn find_installed_desktops(candidates: &[&str]) -> Vec<String> {
    let mut found = Vec::new();
    let sys_dir = Path::new("/usr/share/applications");
    let user_dir = env::var_os("HOME")
        .map(|h| PathBuf::from(h).join(".local/share/applications"));
    for &c in candidates {
        let in_user = user_dir
            .as_ref()
            .map(|d| d.join(c).is_file())
            .unwrap_or(false);
        if in_user || sys_dir.join(c).is_file() {
            found.push(c.to_string());
        }
    }
    if found.is_empty() {
        found.push(candidates[0].to_string());
    }
    found
}

pub fn default_apps_state() -> DefaultAppsState {
    let mut browsers = find_installed_desktops(&[
        "org.rustma.angelfish.desktop",
        "firefox.desktop",
        "chromium.desktop",
        "google-chrome.desktop",
        "org.kde.angelfish.desktop",
        "org.kde.falkon.desktop",
        "brave-browser.desktop",
    ]);
    let mut cur_browser = browsers[0].clone();
    if has_tool("xdg-settings") {
        let (ok, out, _) = run_cmd("xdg-settings", &["get", "default-web-browser"]);
        if ok && !out.trim().is_empty() {
            cur_browser = out.trim().to_string();
            if !browsers.contains(&cur_browser) {
                browsers.insert(0, cur_browser.clone());
            }
        }
    }
    let browser_index = browsers.iter().position(|b| b == &cur_browser).unwrap_or(0) as i32;

    let mut terminals: Vec<String> = ["konsole", "qmlkonsole", "alacritty", "kitty", "foot", "xterm"]
        .into_iter()
        .filter(|t| has_tool(t))
        .map(String::from)
        .collect();
    if terminals.is_empty() {
        terminals.push("konsole".into());
    }
    let kdeglobals = kconfig_path("kdeglobals");
    let cur_term = config::read_value_in(&kdeglobals, "General", "TerminalApplication")
        .unwrap_or_else(|| terminals[0].clone());
    if !terminals.contains(&cur_term) {
        terminals.insert(0, cur_term.clone());
    }
    let terminal_index = terminals.iter().position(|t| t == &cur_term).unwrap_or(0) as i32;

    let mut file_managers = find_installed_desktops(&[
        "org.kde.dolphin.desktop",
        "org.kde.index.desktop",
        "thunar.desktop",
        "org.gnome.Nautilus.desktop",
        "pcmanfm.desktop",
    ]);
    let mut cur_fm = file_managers[0].clone();
    if has_tool("xdg-mime") {
        let (ok, out, _) = run_cmd("xdg-mime", &["query", "default", "inode/directory"]);
        if ok && !out.trim().is_empty() {
            cur_fm = out.trim().to_string();
            if !file_managers.contains(&cur_fm) {
                file_managers.insert(0, cur_fm.clone());
            }
        }
    }
    let file_manager_index = file_managers.iter().position(|f| f == &cur_fm).unwrap_or(0) as i32;

    DefaultAppsState {
        browsers,
        browser_index,
        terminals,
        terminal_index,
        file_managers,
        file_manager_index,
        status: String::new(),
    }
}

pub fn set_default_browser(desktop: &str) -> String {
    if has_tool("xdg-settings") {
        let (ok, _, err) = run_cmd("xdg-settings", &["set", "default-web-browser", desktop]);
        if ok {
            return format!("Default browser: {desktop}");
        }
        return format!("Could not set browser: {}", err.trim());
    }
    "xdg-settings not installed".into()
}

pub fn set_default_terminal(term: &str) -> String {
    let kdeglobals = kconfig_path("kdeglobals");
    config::write_value_in(&kdeglobals, "General", "TerminalApplication", term);
    format!("Default terminal: {term}")
}

pub fn set_default_file_manager(desktop: &str) -> String {
    if has_tool("xdg-mime") {
        let (ok, _, err) = run_cmd("xdg-mime", &["default", desktop, "inode/directory"]);
        if ok {
            return format!("Default file manager: {desktop}");
        }
        return format!("Could not set file manager: {}", err.trim());
    }
    "xdg-mime not installed".into()
}

// ========================================================================= Users

#[derive(Clone, Debug)]
pub struct UserInfo {
    pub initials: String,
    pub full_name: String,
    pub username: String,
    pub uid_gid: String,
    pub home_dir: String,
    pub shell: String,
    pub groups: String,
    pub account_type: String,
}

pub fn current_user_info() -> UserInfo {
    let uid = unsafe { libc::getuid() };
    let gid = unsafe { libc::getgid() };
    let mut username = env::var("USER").unwrap_or_else(|_| "user".into());
    let mut full_name = username.clone();
    let mut home_dir = env::var("HOME").unwrap_or_else(|_| "/home".into());
    let mut shell = env::var("SHELL").unwrap_or_else(|_| "/bin/bash".into());

    if let Ok(passwd) = fs::read_to_string("/etc/passwd") {
        let uid_s = uid.to_string();
        for line in passwd.lines() {
            let parts: Vec<&str> = line.split(':').collect();
            if parts.len() >= 7 && parts[2] == uid_s {
                username = parts[0].to_string();
                let gecos = parts[4].split(',').next().unwrap_or("").trim();
                if !gecos.is_empty() {
                    full_name = gecos.to_string();
                } else {
                    full_name = username.clone();
                }
                home_dir = parts[5].to_string();
                shell = parts[6].to_string();
                break;
            }
        }
    }

    let groups = {
        let (ok, out, _) = run_cmd("id", &["-Gn"]);
        if ok && !out.trim().is_empty() {
            out.split_whitespace().collect::<Vec<_>>().join(", ")
        } else {
            "—".into()
        }
    };

    let is_admin = groups.split(", ").any(|g| matches!(g, "wheel" | "sudo" | "adm" | "root"));
    let account_type = if is_admin { "Administrator" } else { "Standard User" }.into();

    let initials: String = full_name
        .split_whitespace()
        .filter_map(|w| w.chars().next())
        .take(2)
        .collect::<String>()
        .to_uppercase();
    let initials = if initials.is_empty() { "U".into() } else { initials };

    UserInfo {
        initials,
        full_name,
        username,
        uid_gid: format!("UID {uid} / GID {gid}"),
        home_dir,
        shell,
        groups,
        account_type,
    }
}

// ========================================================================= Autostart

#[derive(Clone, Debug)]
pub struct AutostartApp {
    pub filename: String,
    pub name: String,
    pub comment: String,
    pub enabled: bool,
    pub is_user_entry: bool,
}

fn parse_autostart_file(path: &Path, is_user_entry: bool) -> Option<AutostartApp> {
    let text = fs::read_to_string(path).ok()?;
    let filename = path.file_name()?.to_string_lossy().to_string();
    let mut name = filename.trim_end_matches(".desktop").to_string();
    let mut comment = String::new();
    let mut hidden = false;
    let mut in_entry = false;
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            in_entry = l == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        if let Some((k, v)) = l.split_once('=') {
            match k.trim() {
                "Name" => name = v.trim().to_string(),
                "Comment" => comment = v.trim().to_string(),
                "Hidden" => hidden = v.trim().eq_ignore_ascii_case("true"),
                _ => {}
            }
        }
    }
    Some(AutostartApp {
        filename,
        name,
        comment,
        enabled: !hidden,
        is_user_entry,
    })
}

pub fn list_autostart_apps() -> Vec<AutostartApp> {
    let user_dir = config::config_dir().join("autostart");
    let mut apps = Vec::new();
    let mut seen = HashSet::new();

    if let Ok(entries) = fs::read_dir(&user_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) == Some("desktop") {
                if let Some(app) = parse_autostart_file(&p, true) {
                    seen.insert(app.filename.clone());
                    apps.push(app);
                }
            }
        }
    }
    // Also show system autostart entries from /etc/xdg/autostart if not overridden
    if let Ok(entries) = fs::read_dir("/etc/xdg/autostart") {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) == Some("desktop") {
                let fname = entry.file_name().to_string_lossy().to_string();
                if seen.contains(&fname) {
                    continue;
                }
                if let Some(app) = parse_autostart_file(&p, false) {
                    apps.push(app);
                }
            }
        }
    }
    apps.sort_by(|a, b| {
        b.is_user_entry
            .cmp(&a.is_user_entry)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    apps
}

pub fn set_autostart_enabled(filename: &str, enabled: bool) -> String {
    let user_dir = config::config_dir().join("autostart");
    let _ = fs::create_dir_all(&user_dir);
    let user_file = user_dir.join(filename);
    if !user_file.exists() {
        let sys_file = Path::new("/etc/xdg/autostart").join(filename);
        if sys_file.is_file() {
            let _ = fs::copy(&sys_file, &user_file);
        }
    }
    config::write_value_in(
        &user_file,
        "Desktop Entry",
        "Hidden",
        if enabled { "false" } else { "true" },
    );
    if enabled {
        format!("Enabled autostart for {filename}")
    } else {
        format!("Disabled autostart for {filename}")
    }
}

// ========================================================================= Feedback & Accounts

pub const FEEDBACK_LEVELS: &[i32] = &[0, 16, 32, 64];

pub fn feedback_level_index() -> i32 {
    let rc = kconfig_path("PlasmaUserFeedback");
    let val: i32 = config::read_value_in(&rc, "Global", "FeedbackLevel")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    FEEDBACK_LEVELS.iter().position(|&v| v == val).unwrap_or(0) as i32
}

pub fn set_feedback_level(index: i32) -> String {
    let idx = index.clamp(0, (FEEDBACK_LEVELS.len() - 1) as i32) as usize;
    let val = FEEDBACK_LEVELS[idx];
    let rc = kconfig_path("PlasmaUserFeedback");
    config::write_value_in(&rc, "Global", "FeedbackLevel", &val.to_string());
    let labels = ["Disabled", "Basic System Info", "Basic Usage", "Detailed"];
    format!("User feedback set to: {}", labels[idx])
}

// ========================================================================= Folio Homescreen Grid

pub const FOLIO_MIN_COLS: i32 = 3;
pub const FOLIO_MAX_COLS: i32 = 6;
pub const FOLIO_MIN_ROWS: i32 = 4;
pub const FOLIO_MAX_ROWS: i32 = 8;
pub const FOLIO_DEFAULT_COLS: i32 = 4;
pub const FOLIO_DEFAULT_ROWS: i32 = 6;

/// Preset grid layouts: 4×5, 4×6 (default), 5×6, 5×7.
pub const FOLIO_GRID_PRESETS: &[(i32, i32)] = &[(4, 5), (4, 6), (5, 6), (5, 7)];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolioGridState {
    pub columns: i32,
    pub rows: i32,
    /// Index into `FOLIO_GRID_PRESETS`, or `-1` if custom.
    pub preset_index: i32,
    pub status: String,
}

pub fn folio_preset_for(columns: i32, rows: i32) -> i32 {
    FOLIO_GRID_PRESETS
        .iter()
        .position(|&(c, r)| c == columns && r == rows)
        .map(|i| i as i32)
        .unwrap_or(-1)
}

pub fn folio_grid_state() -> FolioGridState {
    let columns = config::read_value("Folio", "columns")
        .and_then(|v| v.trim().parse::<i32>().ok())
        .unwrap_or(FOLIO_DEFAULT_COLS)
        .clamp(FOLIO_MIN_COLS, FOLIO_MAX_COLS);
    let rows = config::read_value("Folio", "rows")
        .and_then(|v| v.trim().parse::<i32>().ok())
        .unwrap_or(FOLIO_DEFAULT_ROWS)
        .clamp(FOLIO_MIN_ROWS, FOLIO_MAX_ROWS);
    FolioGridState {
        columns,
        rows,
        preset_index: folio_preset_for(columns, rows),
        status: String::new(),
    }
}

pub fn set_folio_grid(columns: i32, rows: i32) -> FolioGridState {
    let cols = columns.clamp(FOLIO_MIN_COLS, FOLIO_MAX_COLS);
    let r = rows.clamp(FOLIO_MIN_ROWS, FOLIO_MAX_ROWS);
    config::write_value("Folio", "columns", &cols.to_string());
    config::write_value("Folio", "rows", &r.to_string());
    FolioGridState {
        columns: cols,
        rows: r,
        preset_index: folio_preset_for(cols, r),
        status: format!("Folio grid saved: {cols}×{r} ({} slots per page)", cols * r),
    }
}

pub fn set_folio_grid_preset(index: i32) -> FolioGridState {
    let idx = index.clamp(0, (FOLIO_GRID_PRESETS.len() - 1) as i32) as usize;
    let (cols, rows) = FOLIO_GRID_PRESETS[idx];
    set_folio_grid(cols, rows)
}

#[cfg(test)]
mod folio_tests {
    use super::*;

    #[test]
    fn folio_preset_lookup_and_defaults() {
        assert_eq!(FOLIO_DEFAULT_COLS, 4);
        assert_eq!(FOLIO_DEFAULT_ROWS, 6);
        assert_eq!(folio_preset_for(4, 5), 0);
        assert_eq!(folio_preset_for(4, 6), 1);
        assert_eq!(folio_preset_for(5, 6), 2);
        assert_eq!(folio_preset_for(5, 7), 3);
        assert_eq!(folio_preset_for(3, 8), -1);
    }
}
