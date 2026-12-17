// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Shared JSON persistence under `~/.local/share/rustma/` for contacts,
//! call history, SMS messages, and calculator history, plus read-only KDE
//! KAddressBook/Phonebook vCard (`~/.local/share/contacts/*.vcf`) loading
//! and phone/avatar/vCard helpers.

use serde::{Deserialize, Serialize};
use slint::Color;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn xdg_data_base() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local").join("share"))
        })
        .unwrap_or_else(|| PathBuf::from("/tmp"))
}

pub fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("RUSTMA_DATA_DIR").filter(|v| !v.is_empty()) {
        let p = PathBuf::from(dir);
        let _ = std::fs::create_dir_all(&p);
        return p;
    }
    let dir = xdg_data_base().join("rustma");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// Real KDE KAddressBook / Plasma Phonebook vCard directory (`~/.local/share/contacts/`).
pub fn kde_contacts_dir() -> PathBuf {
    xdg_data_base().join("contacts")
}

pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Format unix timestamp as "HH:MM" if today, or "Mon DD" / "YYYY-MM-DD" otherwise.
pub fn format_timestamp_short(unix_secs: i64) -> String {
    let now = now_unix();
    let local_tm = unix_to_tm(unix_secs);
    let now_tm = unix_to_tm(now);
    if local_tm.tm_year == now_tm.tm_year && local_tm.tm_yday == now_tm.tm_yday {
        format!("{:02}:{:02}", local_tm.tm_hour, local_tm.tm_min)
    } else if local_tm.tm_year == now_tm.tm_year {
        const MONTHS: [&str; 12] = [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ];
        let m = MONTHS
            .get(local_tm.tm_mon.clamp(0, 11) as usize)
            .copied()
            .unwrap_or("Jan");
        format!("{m} {:02}", local_tm.tm_mday)
    } else {
        format!(
            "{:04}-{:02}-{:02}",
            local_tm.tm_year + 1900,
            local_tm.tm_mon + 1,
            local_tm.tm_mday
        )
    }
}

pub fn format_time_hm(unix_secs: i64) -> String {
    let tm = unix_to_tm(unix_secs);
    format!("{:02}:{:02}", tm.tm_hour, tm.tm_min)
}

pub fn format_duration(seconds: u32) -> String {
    let h = seconds / 3600;
    let m = (seconds % 3600) / 60;
    let s = seconds % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

fn unix_to_tm(unix_secs: i64) -> libc::tm {
    let t = unix_secs as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe {
        libc::localtime_r(&t, &mut tm);
    }
    tm
}

fn save_json_atomic<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    let data = serde_json::to_string_pretty(value).map_err(std::io::Error::other)?;
    std::fs::write(&tmp, data)?;
    std::fs::rename(tmp, path)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Contacts (~/.local/share/contacts/*.vcf + ~/.local/share/rustma/contacts.json)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Contact {
    pub id: String,
    pub name: String,
    pub phone: String,
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub birthday: String,
    #[serde(default)]
    pub notes: String,
}

impl Contact {
    pub fn initials(&self) -> String {
        initials_for(&self.name)
    }

    pub fn avatar_color(&self) -> Color {
        avatar_color_for(&self.name)
    }

    pub fn to_vcard(&self) -> String {
        let mut s = String::from("BEGIN:VCARD\r\nVERSION:3.0\r\n");
        s.push_str(&format!("FN:{}\r\n", escape_vcard_value(&self.name)));
        if !self.phone.is_empty() {
            s.push_str(&format!("TEL;TYPE=CELL:{}\r\n", self.phone));
        }
        if !self.email.is_empty() {
            s.push_str(&format!("EMAIL:{}\r\n", self.email));
        }
        if !self.birthday.is_empty() {
            s.push_str(&format!("BDAY:{}\r\n", self.birthday));
        }
        if !self.notes.is_empty() {
            s.push_str(&format!("NOTE:{}\r\n", escape_vcard_value(&self.notes)));
        }
        s.push_str("END:VCARD\r\n");
        s
    }
}

fn escape_vcard_value(v: &str) -> String {
    v.replace('\\', "\\\\")
        .replace('\n', "\\n")
        .replace(',', "\\,")
        .replace(';', "\\;")
}

fn unescape_vcard_value(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    let mut chars = v.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') | Some('N') => out.push('\n'),
                Some(',') => out.push(','),
                Some(';') => out.push(';'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn format_vcard_bday(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() == 8 && trimmed.chars().all(|c| c.is_ascii_digit()) {
        format!("{}-{}-{}", &trimmed[0..4], &trimmed[4..6], &trimmed[6..8])
    } else if let Some(date_part) = trimmed.split('T').next() {
        if date_part.len() == 8 && date_part.chars().all(|c| c.is_ascii_digit()) {
            format!(
                "{}-{}-{}",
                &date_part[0..4],
                &date_part[4..6],
                &date_part[6..8]
            )
        } else {
            date_part.to_string()
        }
    } else {
        trimmed.to_string()
    }
}

/// Unfold RFC 2426 / RFC 6350 folded vCard lines and parse all `BEGIN:VCARD`..`END:VCARD` entries.
pub fn parse_vcards(content: &str, source_tag: &str) -> Vec<Contact> {
    let normalized = content.replace("\r\n", "\n").replace('\r', "\n");
    let mut unfolded: Vec<String> = Vec::new();
    for line in normalized.split('\n') {
        if let Some(rest) = line.strip_prefix(' ').or_else(|| line.strip_prefix('\t')) {
            if let Some(last) = unfolded.last_mut() {
                last.push_str(rest);
                continue;
            }
        }
        unfolded.push(line.to_string());
    }

    let mut contacts = Vec::new();
    let mut in_card = false;
    let mut uid = String::new();
    let mut fn_name = String::new();
    let mut n_fallback = String::new();
    let mut phone = String::new();
    let mut phone_is_preferred = false;
    let mut email = String::new();
    let mut birthday = String::new();
    let mut notes = String::new();
    let mut card_index = 0usize;

    for raw_line in unfolded {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if line.eq_ignore_ascii_case("BEGIN:VCARD") {
            in_card = true;
            uid.clear();
            fn_name.clear();
            n_fallback.clear();
            phone.clear();
            phone_is_preferred = false;
            email.clear();
            birthday.clear();
            notes.clear();
            continue;
        }
        if line.eq_ignore_ascii_case("END:VCARD") {
            if in_card {
                let name = if !fn_name.is_empty() {
                    fn_name.clone()
                } else if !n_fallback.is_empty() {
                    n_fallback.clone()
                } else {
                    phone.clone()
                };
                if !name.is_empty() || !phone.is_empty() {
                    let id = if !uid.is_empty() {
                        format!("vcf-{}", uid)
                    } else {
                        format!("vcf-{source_tag}-{card_index}")
                    };
                    contacts.push(Contact {
                        id,
                        name,
                        phone: phone.clone(),
                        email: email.clone(),
                        birthday: birthday.clone(),
                        notes: notes.clone(),
                    });
                }
                card_index += 1;
            }
            in_card = false;
            continue;
        }
        if !in_card {
            continue;
        }

        let Some((left, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        if value.is_empty() {
            continue;
        }

        let mut parts = left.split(';');
        let raw_prop = parts.next().unwrap_or("");
        // Strip vCard group prefix (e.g. "item1.TEL" -> "TEL")
        let prop = raw_prop
            .rsplit_once('.')
            .map(|(_, p)| p)
            .unwrap_or(raw_prop)
            .to_ascii_uppercase();
        let params_upper: Vec<String> = parts.map(|p| p.to_ascii_uppercase()).collect();

        match prop.as_str() {
            "UID" => {
                if uid.is_empty() {
                    uid = value.to_string();
                }
            }
            "FN" => {
                if fn_name.is_empty() {
                    fn_name = unescape_vcard_value(value).trim().to_string();
                }
            }
            "N" => {
                if n_fallback.is_empty() {
                    // Format: Family;Given;Additional;Prefix;Suffix
                    let segs: Vec<&str> = value.split(';').collect();
                    let given = segs.get(1).copied().unwrap_or("").trim();
                    let family = segs.first().copied().unwrap_or("").trim();
                    let combined = match (given.is_empty(), family.is_empty()) {
                        (false, false) => format!("{given} {family}"),
                        (false, true) => given.to_string(),
                        (true, false) => family.to_string(),
                        (true, true) => String::new(),
                    };
                    n_fallback = unescape_vcard_value(&combined);
                }
            }
            "TEL" => {
                let is_pref = params_upper
                    .iter()
                    .any(|p| p.contains("CELL") || p.contains("PREF"));
                let cleaned = value.trim_start_matches("tel:").trim().to_string();
                if !cleaned.is_empty() && (phone.is_empty() || (is_pref && !phone_is_preferred)) {
                    phone = cleaned;
                    phone_is_preferred = is_pref;
                }
            }
            "EMAIL" => {
                if email.is_empty() {
                    email = value.trim_start_matches("mailto:").trim().to_string();
                }
            }
            "BDAY" => {
                if birthday.is_empty() {
                    birthday = format_vcard_bday(value);
                }
            }
            "NOTE" => {
                if notes.is_empty() {
                    notes = unescape_vcard_value(value);
                }
            }
            _ => {}
        }
    }

    contacts
}

/// Scans `~/.local/share/contacts/*.vcf` (KDE KAddressBook / Plasma Phonebook's real directory)
/// read-only and returns all parsed contacts.
pub fn load_kde_vcard_contacts() -> Vec<Contact> {
    let dir = kde_contacts_dir();
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut vcf_paths: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("vcf"))
                    .unwrap_or(false)
        })
        .collect();
    vcf_paths.sort();

    let mut out = Vec::new();
    for path in vcf_paths {
        let Ok(raw) = std::fs::read_to_string(&path) else {
            continue;
        };
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("card");
        out.extend(parse_vcards(&raw, stem));
    }
    out
}

pub fn contacts_path() -> PathBuf {
    data_dir().join("contacts.json")
}

/// Loads user-saved contacts from `~/.local/share/rustma/contacts.json` merged with
/// real read-only vCards from `~/.local/share/contacts/*.vcf`. Never auto-seeds fake contacts.
pub fn load_contacts() -> Vec<Contact> {
    let path = contacts_path();
    let mut contacts: Vec<Contact> = if path.exists() {
        std::fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    } else {
        Vec::new()
    };

    for vcf_contact in load_kde_vcard_contacts() {
        let duplicate = contacts.iter().any(|existing| {
            existing.id == vcf_contact.id
                || (existing.name.eq_ignore_ascii_case(&vcf_contact.name)
                    && (existing.phone.is_empty() && vcf_contact.phone.is_empty()
                        || phones_match(&existing.phone, &vcf_contact.phone)))
        });
        if !duplicate {
            contacts.push(vcf_contact);
        }
    }

    contacts.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    contacts
}

pub fn save_contacts(contacts: &[Contact]) -> std::io::Result<()> {
    let mut sorted = contacts.to_vec();
    sorted.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    save_json_atomic(&contacts_path(), &sorted)
}

pub fn export_contacts_vcard(contacts: &[Contact]) -> std::io::Result<PathBuf> {
    let path = data_dir().join("contacts-export.vcf");
    let mut out = String::new();
    for c in contacts {
        out.push_str(&c.to_vcard());
    }
    std::fs::write(&path, out)?;
    Ok(path)
}

pub fn normalize_phone(number: &str) -> String {
    number
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == '+' || *c == '*' || *c == '#')
        .collect()
}

pub fn phones_match(a: &str, b: &str) -> bool {
    let na = normalize_phone(a);
    let nb = normalize_phone(b);
    if na.is_empty() || nb.is_empty() {
        return false;
    }
    if na == nb {
        return true;
    }
    // Match last 7+ digits if one omits country code
    let da: String = na.chars().filter(|c| c.is_ascii_digit()).collect();
    let db: String = nb.chars().filter(|c| c.is_ascii_digit()).collect();
    da.len() >= 7 && db.len() >= 7 && (da.ends_with(&db) || db.ends_with(&da))
}

pub fn find_contact_by_phone<'a>(contacts: &'a [Contact], number: &str) -> Option<&'a Contact> {
    contacts.iter().find(|c| phones_match(&c.phone, number))
}

/// Convert a character to its T9 dialpad digit ('2'..'9').
fn char_to_t9(c: char) -> Option<char> {
    match c.to_ascii_lowercase() {
        'a' | 'b' | 'c' => Some('2'),
        'd' | 'e' | 'f' => Some('3'),
        'g' | 'h' | 'i' => Some('4'),
        'j' | 'k' | 'l' => Some('5'),
        'm' | 'n' | 'o' => Some('6'),
        'p' | 'q' | 'r' | 's' => Some('7'),
        't' | 'u' | 'v' => Some('8'),
        'w' | 'x' | 'y' | 'z' => Some('9'),
        d if d.is_ascii_digit() => Some(d),
        _ => None,
    }
}

pub fn name_to_t9(name: &str) -> String {
    name.chars().filter_map(char_to_t9).collect()
}

/// Find best matching contact for typed dialpad digits (number substring OR T9 name match).
pub fn match_t9_contact<'a>(contacts: &'a [Contact], typed: &str) -> Option<&'a Contact> {
    let digits: String = typed.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return None;
    }
    // Direct phone number match first
    if let Some(c) = contacts.iter().find(|c| {
        let p: String = c.phone.chars().filter(|ch| ch.is_ascii_digit()).collect();
        p.contains(&digits)
    }) {
        return Some(c);
    }
    // T9 name match
    contacts.iter().find(|c| name_to_t9(&c.name).contains(&digits))
}

pub fn format_phone_display(raw: &str) -> String {
    if raw.contains('*') || raw.contains('#') {
        return raw.to_string();
    }
    let clean = normalize_phone(raw);
    if clean.starts_with("+1") && clean.len() == 12 {
        return format!("+1 ({}) {}-{}", &clean[2..5], &clean[5..8], &clean[8..12]);
    }
    if !clean.starts_with('+') && clean.len() == 10 {
        return format!("({}) {}-{}", &clean[0..3], &clean[3..6], &clean[6..10]);
    }
    raw.to_string()
}

// ---------------------------------------------------------------------------
// Call History (~/.local/share/rustma/call-history.json)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum CallDirection {
    Incoming,
    Outgoing,
    Missed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CallEntry {
    pub id: String,
    pub number: String,
    #[serde(default)]
    pub contact_name: String,
    pub direction: CallDirection,
    pub timestamp: i64,
    pub duration_secs: u32,
}

pub fn call_history_path() -> PathBuf {
    data_dir().join("call-history.json")
}

/// Loads persisted call history. Returns empty list if no history exists yet (never auto-seeds).
pub fn load_call_history() -> Vec<CallEntry> {
    let path = call_history_path();
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn save_call_history(entries: &[CallEntry]) -> std::io::Result<()> {
    save_json_atomic(&call_history_path(), &entries)
}

// ---------------------------------------------------------------------------
// Messages (~/.local/share/rustma/messages.json)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Message {
    pub id: String,
    pub phone: String,
    pub text: String,
    pub outgoing: bool,
    pub timestamp: i64,
    #[serde(default)]
    pub read: bool,
    /// "sent", "pending", "failed", "received"
    #[serde(default = "default_delivery_status")]
    pub status: String,
}

fn default_delivery_status() -> String {
    "sent".into()
}

pub fn messages_path() -> PathBuf {
    data_dir().join("messages.json")
}

/// Loads persisted SMS messages. Returns empty list if none exist yet (never auto-seeds).
pub fn load_messages() -> Vec<Message> {
    let path = messages_path();
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn save_messages(messages: &[Message]) -> std::io::Result<()> {
    save_json_atomic(&messages_path(), &messages)
}

// ---------------------------------------------------------------------------
// Calculator History (~/.local/share/rustma/calc-history.json)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CalcHistoryEntry {
    pub expression: String,
    pub result: String,
    pub timestamp: i64,
}

pub fn calc_history_path() -> PathBuf {
    data_dir().join("calc-history.json")
}

pub fn load_calc_history() -> Vec<CalcHistoryEntry> {
    let path = calc_history_path();
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return Vec::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn save_calc_history(entries: &[CalcHistoryEntry]) -> std::io::Result<()> {
    save_json_atomic(&calc_history_path(), &entries)
}

// ---------------------------------------------------------------------------
// Avatar helpers (Kirigami Addons Avatar palette)
// ---------------------------------------------------------------------------

pub fn initials_for(name: &str) -> String {
    if !name.chars().any(|c| c.is_alphabetic()) {
        return "#".into();
    }
    let parts: Vec<&str> = name.split_whitespace().collect();
    match parts.as_slice() {
        [] => "#".into(),
        [one] => one
            .chars()
            .take(2)
            .collect::<String>()
            .to_uppercase(),
        [first, .., last] => {
            let mut s = String::new();
            if let Some(c) = first.chars().next() {
                s.push(c);
            }
            if let Some(c) = last.chars().next() {
                s.push(c);
            }
            s.to_uppercase()
        }
    }
}

pub fn avatar_color_for(seed: &str) -> Color {
    // Kirigami Addons Avatar curated Breeze palette
    const PALETTE: [(u8, u8, u8); 10] = [
        (0x3d, 0xae, 0xe9), // Plasma Blue
        (0x27, 0xae, 0x60), // Emerald
        (0x9b, 0x59, 0xb6), // Amethyst
        (0xe6, 0x7e, 0x22), // Carrot
        (0x1a, 0xbc, 0x9c), // Turquoise
        (0xda, 0x44, 0x53), // Crimson
        (0x29, 0x80, 0xb9), // Belize Blue
        (0x8e, 0x44, 0xad), // Wisteria
        (0x16, 0xa0, 0x85), // Green Sea
        (0xd3, 0x54, 0x00), // Pumpkin
    ];
    let hash = seed
        .bytes()
        .fold(5381u32, |acc, b| acc.wrapping_mul(33).wrapping_add(b as u32));
    let (r, g, b) = PALETTE[(hash as usize) % PALETTE.len()];
    Color::from_rgb_u8(r, g, b)
}

// ---------------------------------------------------------------------------
// Sibling binary launcher (e.g. Phonebook -> Dialer / Spacebar)
// ---------------------------------------------------------------------------

pub fn launch_sibling_app(bin_name: &str, args: &[&str]) -> bool {
    // Try same directory as current executable first, then PATH
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let candidate = dir.join(bin_name);
            if candidate.is_file() {
                if std::process::Command::new(&candidate).args(args).spawn().is_ok() {
                    return true;
                }
            }
        }
    }
    std::process::Command::new(bin_name).args(args).spawn().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_contacts() -> Vec<Contact> {
        vec![
            Contact {
                id: "t-1".into(),
                name: "Anna Berg".into(),
                phone: "+1 555 234 5678".into(),
                email: "anna@example.org".into(),
                birthday: "1990-01-15".into(),
                notes: "Work contact".into(),
            },
            Contact {
                id: "t-2".into(),
                name: "Boris Kim".into(),
                phone: "+1 555 876 5432".into(),
                email: "boris@example.org".into(),
                birthday: "".into(),
                notes: "".into(),
            },
        ]
    }

    #[test]
    fn test_t9_matching() {
        let contacts = test_contacts();
        // "266" -> "ann" -> Anna Berg
        let matched = match_t9_contact(&contacts, "266").unwrap();
        assert_eq!(matched.name, "Anna Berg");

        // Phone number substring match
        let matched2 = match_t9_contact(&contacts, "87654").unwrap();
        assert_eq!(matched2.name, "Boris Kim");
    }

    #[test]
    fn test_phone_matching() {
        assert!(phones_match("+1 555 234 5678", "5552345678"));
        assert!(!phones_match("+1 555 234 5678", "9999999999"));
    }

    #[test]
    fn test_vcard_roundtrip_and_parsing() {
        let c = &test_contacts()[0];
        let vcf = c.to_vcard();
        assert!(vcf.contains("BEGIN:VCARD"));
        assert!(vcf.contains("FN:Anna Berg"));
        assert!(vcf.contains("TEL;TYPE=CELL:+1 555 234 5678"));
        assert!(vcf.contains("END:VCARD"));

        let parsed = parse_vcards(&vcf, "unit");
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].name, "Anna Berg");
        assert_eq!(parsed[0].phone, "+1 555 234 5678");
        assert_eq!(parsed[0].email, "anna@example.org");
        assert_eq!(parsed[0].birthday, "1990-01-15");
        assert_eq!(parsed[0].notes, "Work contact");
    }

    #[test]
    fn test_vcard_folded_and_n_fallback() {
        let raw = "\
BEGIN:VCARD\r\n\
VERSION:3.0\r\n\
UID:kde-42\r\n\
N:Sokolov;Ivan;;;\r\n\
TEL;TYPE=HOME:+49 30 123456\r\n\
TEL;TYPE=CELL:+49 170 987654\r\n\
EMAIL;TYPE=WORK:ivan@kde.org\r\n\
BDAY:19880704\r\n\
NOTE:Line one\\nLine \r\n two\r\n\
END:VCARD\r\n";
        let parsed = parse_vcards(raw, "kde");
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].id, "vcf-kde-42");
        assert_eq!(parsed[0].name, "Ivan Sokolov");
        // Prefers CELL over HOME
        assert_eq!(parsed[0].phone, "+49 170 987654");
        assert_eq!(parsed[0].email, "ivan@kde.org");
        assert_eq!(parsed[0].birthday, "1988-07-04");
        assert_eq!(parsed[0].notes, "Line one\nLine two");
    }

    #[test]
    fn test_no_fake_auto_seeding_and_vcf_merge() {
        let tmp = std::env::temp_dir().join(format!("rustma-store-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("contacts")).unwrap();

        let prev_xdg = std::env::var_os("XDG_DATA_HOME");
        let prev_data = std::env::var_os("RUSTMA_DATA_DIR");
        std::env::set_var("XDG_DATA_HOME", &tmp);
        std::env::remove_var("RUSTMA_DATA_DIR");

        // Fresh dir MUST be completely empty (zero fake contacts / history / messages)
        assert!(load_contacts().is_empty());
        assert!(load_call_history().is_empty());
        assert!(load_messages().is_empty());
        assert!(load_calc_history().is_empty());

        // Write a real .vcf into ~/.local/share/contacts/
        std::fs::write(
            tmp.join("contacts").join("kde.vcf"),
            "BEGIN:VCARD\nVERSION:3.0\nFN:KDE Contact\nTEL;TYPE=CELL:+49 151 111 2222\nEND:VCARD\n",
        )
        .unwrap();

        let loaded = load_contacts();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].name, "KDE Contact");
        assert_eq!(loaded[0].phone, "+49 151 111 2222");

        // Restore env and clean up temp dir
        if let Some(v) = prev_xdg {
            std::env::set_var("XDG_DATA_HOME", v);
        } else {
            std::env::remove_var("XDG_DATA_HOME");
        }
        if let Some(v) = prev_data {
            std::env::set_var("RUSTMA_DATA_DIR", v);
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
