// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! System login user discovery from `/etc/passwd` and avatar lookup.

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use std::path::{Path, PathBuf};

const MIN_LOGIN_UID: u32 = 1000;
const MAX_LOGIN_UID_EXCLUSIVE: u32 = 65534;

/// A real local user account eligible for interactive login.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginUser {
    pub username: String,
    pub display_name: String,
    pub uid: u32,
    pub home_dir: PathBuf,
    pub shell: String,
    pub avatar_path: Option<PathBuf>,
}

fn is_disallowed_shell(shell: &str) -> bool {
    let trimmed = shell.trim();
    if trimmed.is_empty() {
        return true;
    }
    let basename = Path::new(trimmed)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(trimmed);
    trimmed.ends_with("nologin")
        || trimmed.ends_with("false")
        || trimmed.ends_with("sync")
        || matches!(basename, "nologin" | "false" | "sync")
}

/// Finds a user's avatar image in standard KDE / Freedesktop locations.
pub fn find_avatar(username: &str, home_dir: &Path) -> Option<PathBuf> {
    let candidates = [
        home_dir.join(".face.icon"),
        home_dir.join(".face"),
        PathBuf::from("/var/lib/AccountsService/icons").join(username),
    ];
    candidates.into_iter().find(|path| path.is_file())
}

/// Parses `/etc/passwd` contents and returns eligible interactive login users.
pub fn parse_passwd(contents: &str) -> Vec<LoginUser> {
    let mut users = Vec::new();
    for line in contents.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let fields: Vec<&str> = trimmed.split(':').collect();
        if fields.len() < 7 {
            continue;
        }
        let username = fields[0].trim();
        if username.is_empty() {
            continue;
        }
        let Ok(uid) = fields[2].trim().parse::<u32>() else {
            continue;
        };
        if !(MIN_LOGIN_UID..MAX_LOGIN_UID_EXCLUSIVE).contains(&uid) {
            continue;
        }
        let shell = fields[6].trim();
        if is_disallowed_shell(shell) {
            continue;
        }
        let gecos_name = fields[4]
            .split(',')
            .next()
            .map(str::trim)
            .unwrap_or("");
        let display_name = if gecos_name.is_empty() {
            username.to_owned()
        } else {
            gecos_name.to_owned()
        };
        let home_dir = PathBuf::from(fields[5].trim());
        let avatar_path = find_avatar(username, &home_dir);

        users.push(LoginUser {
            username: username.to_owned(),
            display_name,
            uid,
            home_dir,
            shell: shell.to_owned(),
            avatar_path,
        });
    }

    users.sort_by(|a, b| a.uid.cmp(&b.uid).then_with(|| a.username.cmp(&b.username)));
    users
}

/// Discovers interactive login users from `/etc/passwd`, with a safe fallback
/// entry if no accounts match (for minimal container or test environments).
pub fn discover_users() -> Vec<LoginUser> {
    let parsed = std::fs::read_to_string("/etc/passwd")
        .map(|data| parse_passwd(&data))
        .unwrap_or_default();
    if !parsed.is_empty() {
        return parsed;
    }

    let fallback_name = std::env::var("USER")
        .ok()
        .filter(|u| !u.trim().is_empty() && u != "root")
        .unwrap_or_else(|| "user".to_owned());
    let home_dir = std::env::var("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/home").join(&fallback_name));
    let avatar_path = find_avatar(&fallback_name, &home_dir);

    vec![LoginUser {
        display_name: fallback_name.clone(),
        username: fallback_name,
        uid: 1000,
        home_dir,
        shell: "/bin/bash".to_owned(),
        avatar_path,
    }]
}

/// Loads, center-crops, resizes, and circularly masks an avatar image for Slint.
pub fn load_avatar_image(path: &Path, size_px: u32) -> Option<Image> {
    let size = size_px.max(32);
    let dyn_img = image::open(path).ok()?;
    let rgba = dyn_img.to_rgba8();
    let (w, h) = rgba.dimensions();
    if w == 0 || h == 0 {
        return None;
    }

    let side = w.min(h);
    let x0 = (w - side) / 2;
    let y0 = (h - side) / 2;
    let cropped = image::imageops::crop_imm(&rgba, x0, y0, side, side).to_image();
    let mut resized = image::imageops::resize(
        &cropped,
        size,
        size,
        image::imageops::FilterType::Lanczos3,
    );

    // Apply anti-aliased circular mask so avatars stay crisp across all renderers.
    let center = (size as f32) * 0.5;
    let radius = center - 0.5;
    for y in 0..size {
        for x in 0..size {
            let dx = (x as f32 + 0.5) - center;
            let dy = (y as f32 + 0.5) - center;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist > radius + 0.5 {
                resized.get_pixel_mut(x, y).0[3] = 0;
            } else if dist > radius - 0.5 {
                let coverage = (radius + 0.5 - dist).clamp(0.0, 1.0);
                let p = resized.get_pixel_mut(x, y);
                p.0[3] = ((p.0[3] as f32) * coverage).round() as u8;
            }
        }
    }

    let buf = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(resized.as_raw(), size, size);
    Some(Image::from_rgba8(buf))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_passwd_filters_system_and_nologin_accounts() {
        let sample = "\
# comment line
root:x:0:0:root:/root:/bin/bash
daemon:x:1:1:daemon:/usr/sbin:/usr/sbin/nologin
greeter:x:970:970:Greetd Greeter:/var/lib/greeter:/usr/bin/nologin
alice:x:1001:1001:Alice Cooper,Room 42,555-0100:/home/alice:/bin/zsh
bob:x:1000:1000::/home/bob:/bin/bash
serviceuser:x:1002:1002:Background Service:/srv/app:/usr/bin/false
syncuser:x:1003:1003:Sync Account:/home/sync:/bin/sync
nobody:x:65534:65534:Kernel Overflow User:/:/usr/bin/nologin
broken:line:only
";
        let users = parse_passwd(sample);
        assert_eq!(users.len(), 2);

        // Sorted by UID ascending: bob (1000), alice (1001).
        assert_eq!(users[0].username, "bob");
        assert_eq!(users[0].display_name, "bob");
        assert_eq!(users[0].uid, 1000);
        assert_eq!(users[0].home_dir, PathBuf::from("/home/bob"));
        assert_eq!(users[0].shell, "/bin/bash");

        assert_eq!(users[1].username, "alice");
        assert_eq!(users[1].display_name, "Alice Cooper");
        assert_eq!(users[1].uid, 1001);
        assert_eq!(users[1].shell, "/bin/zsh");
    }

    #[test]
    fn avatar_lookup_prefers_face_icon_over_face() {
        let unique = format!(
            "rustma-login-test-avatar-{}-{}",
            std::process::id(),
            chrono::Local::now().timestamp_nanos_opt().unwrap_or(0)
        );
        let dir = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&dir).unwrap();

        let face = dir.join(".face");
        let face_icon = dir.join(".face.icon");

        assert_eq!(find_avatar("nonexistent_test_user_xyz", &dir), None);

        std::fs::write(&face, b"stub").unwrap();
        assert_eq!(
            find_avatar("nonexistent_test_user_xyz", &dir),
            Some(face.clone())
        );

        std::fs::write(&face_icon, b"stub").unwrap();
        assert_eq!(
            find_avatar("nonexistent_test_user_xyz", &dir),
            Some(face_icon.clone())
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
