// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Minimal Linux `/dev/uinput` virtual keyboard injector with `wtype` fallback.
//!
//! Shared between the `plasma_mobile` shell's `"Plasma Mobile Keyboard"` panel
//! window and the standalone `plasma-mobile-keyboard` binary.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::unix::io::AsRawFd;
use std::process::Command;

const EV_SYN: u16 = 0x00;
const EV_KEY: u16 = 0x01;
const SYN_REPORT: u16 = 0x00;
const BUS_VIRTUAL: u16 = 0x06;

// Linux ioctl request numbers for uinput (x86_64 / arm64 / generic Linux)
const UI_SET_EVBIT: libc::c_ulong = 0x4004_5564;
const UI_SET_KEYBIT: libc::c_ulong = 0x4004_5565;
const UI_DEV_SETUP: libc::c_ulong = 0x405c_5503;
const UI_DEV_CREATE: libc::c_ulong = 0x5501;
const UI_DEV_DESTROY: libc::c_ulong = 0x5502;

const KEY_LEFTSHIFT: u16 = 42;
const KEY_LEFTCTRL: u16 = 29;
const KEY_BACKSPACE: u16 = 14;
const KEY_ENTER: u16 = 28;
const KEY_SPACE: u16 = 57;

#[repr(C)]
struct InputId {
    bustype: u16,
    vendor: u16,
    product: u16,
    version: u16,
}

#[repr(C)]
struct UinputSetup {
    id: InputId,
    name: [libc::c_char; 80],
    ff_effects_max: u32,
}

#[repr(C)]
struct InputEvent {
    time: libc::timeval,
    type_: u16,
    code: u16,
    value: i32,
}

const _: () = assert!(
    std::mem::size_of::<InputEvent>() == std::mem::size_of::<libc::input_event>()
);

pub struct UinputKeyboard {
    file: File,
}

impl UinputKeyboard {
    pub fn open() -> std::io::Result<Self> {
        let file = OpenOptions::new().write(true).open("/dev/uinput")?;
        let fd = file.as_raw_fd();
        unsafe {
            if libc::ioctl(fd, UI_SET_EVBIT, EV_KEY as libc::c_int) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            if libc::ioctl(fd, UI_SET_EVBIT, EV_SYN as libc::c_int) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            for code in 1..=127 {
                let ret = libc::ioctl(fd, UI_SET_KEYBIT, code as libc::c_int);
                if ret < 0 {
                    eprintln!(
                        "uinput: UI_SET_KEYBIT failed for keycode {code}: {}",
                        std::io::Error::last_os_error()
                    );
                }
            }
            let mut setup = UinputSetup {
                id: InputId {
                    bustype: BUS_VIRTUAL,
                    vendor: 0x1d6b,
                    product: 0x0104,
                    version: 1,
                },
                name: [0; 80],
                ff_effects_max: 0,
            };
            for (dst, &byte) in setup
                .name
                .iter_mut()
                .zip(b"Plasma Mobile Virtual Keyboard".iter())
            {
                *dst = byte as libc::c_char;
            }
            if libc::ioctl(fd, UI_DEV_SETUP, &setup) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            if libc::ioctl(fd, UI_DEV_CREATE) < 0 {
                return Err(std::io::Error::last_os_error());
            }
        }
        Ok(Self { file })
    }

    fn emit(&mut self, type_: u16, code: u16, value: i32) {
        let event = InputEvent {
            time: libc::timeval {
                tv_sec: 0,
                tv_usec: 0,
            },
            type_,
            code,
            value,
        };
        let bytes = unsafe {
            std::slice::from_raw_parts(
                (&event as *const InputEvent).cast::<u8>(),
                std::mem::size_of::<InputEvent>(),
            )
        };
        let _ = self.file.write_all(bytes);
    }

    fn sync(&mut self) {
        self.emit(EV_SYN, SYN_REPORT, 0);
    }

    fn tap(&mut self, code: u16, shift: bool) {
        if shift {
            self.emit(EV_KEY, KEY_LEFTSHIFT, 1);
            self.sync();
        }
        self.emit(EV_KEY, code, 1);
        self.sync();
        self.emit(EV_KEY, code, 0);
        self.sync();
        if shift {
            self.emit(EV_KEY, KEY_LEFTSHIFT, 0);
            self.sync();
        }
    }

    /// Standard Linux/Wayland/GTK/Qt Unicode hex entry: Ctrl+Shift+U <hex> Enter.
    fn send_unicode_hex(&mut self, ch: char) {
        self.emit(EV_KEY, KEY_LEFTCTRL, 1);
        self.emit(EV_KEY, KEY_LEFTSHIFT, 1);
        self.sync();
        self.tap(22, false); // KEY_U
        self.emit(EV_KEY, KEY_LEFTSHIFT, 0);
        self.emit(EV_KEY, KEY_LEFTCTRL, 0);
        self.sync();
        let hex = format!("{:x}", ch as u32);
        for digit in hex.chars() {
            if let Some((code, shift)) = ascii_to_evdev(digit) {
                self.tap(code, shift);
            }
        }
        self.tap(KEY_ENTER, false);
    }

    pub fn send_key(&mut self, key: &str) {
        match key {
            "backspace" => self.tap(KEY_BACKSPACE, false),
            "enter" => self.tap(KEY_ENTER, false),
            "space" => self.tap(KEY_SPACE, false),
            "lang" => {}
            text => {
                if text.is_ascii() {
                    for ch in text.chars() {
                        if let Some((code, shift)) = ascii_to_evdev(ch) {
                            self.tap(code, shift);
                        }
                    }
                } else {
                    let wtype_ok = Command::new("wtype")
                        .arg("--")
                        .arg(text)
                        .status()
                        .map(|s| s.success())
                        .unwrap_or(false);
                    if !wtype_ok {
                        for ch in text.chars() {
                            if let Some((code, shift)) = ascii_to_evdev(ch) {
                                self.tap(code, shift);
                            } else {
                                self.send_unicode_hex(ch);
                            }
                        }
                    }
                }
            }
        }
    }
}

impl Drop for UinputKeyboard {
    fn drop(&mut self) {
        unsafe {
            let _ = libc::ioctl(self.file.as_raw_fd(), UI_DEV_DESTROY);
        }
    }
}

/// Lazily initialized virtual key injector using `/dev/uinput` with `wtype` fallback.
pub struct KeyInjector {
    enabled: bool,
    tried_open: bool,
    uinput: Option<UinputKeyboard>,
}

impl KeyInjector {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            tried_open: false,
            uinput: None,
        }
    }

    fn ensure_open(&mut self) {
        if !self.enabled || self.tried_open {
            return;
        }
        self.tried_open = true;
        match UinputKeyboard::open() {
            Ok(kb) => self.uinput = Some(kb),
            Err(err) => {
                eprintln!("uinput unavailable ({err}); keyboard falling back to wtype");
            }
        }
    }

    pub fn send_key(&mut self, key: &str) {
        if !self.enabled || key == "lang" {
            return;
        }
        self.ensure_open();
        if let Some(kb) = self.uinput.as_mut() {
            kb.send_key(key);
        } else {
            send_via_wtype(key);
        }
    }
}

fn send_via_wtype(key: &str) {
    match key {
        "backspace" => {
            let _ = Command::new("wtype").args(["-k", "BackSpace"]).status();
        }
        "enter" => {
            let _ = Command::new("wtype").args(["-k", "Return"]).status();
        }
        "space" => {
            let _ = Command::new("wtype").arg(" ").status();
        }
        "lang" => {}
        text => {
            let _ = Command::new("wtype").arg("--").arg(text).status();
        }
    }
}

pub fn ascii_to_evdev(ch: char) -> Option<(u16, bool)> {
    Some(match ch {
        '1' => (2, false),
        '!' => (2, true),
        '2' => (3, false),
        '@' => (3, true),
        '3' => (4, false),
        '#' => (4, true),
        '4' => (5, false),
        '$' => (5, true),
        '5' => (6, false),
        '%' => (6, true),
        '6' => (7, false),
        '^' => (7, true),
        '7' => (8, false),
        '&' => (8, true),
        '8' => (9, false),
        '*' => (9, true),
        '9' => (10, false),
        '(' => (10, true),
        '0' => (11, false),
        ')' => (11, true),
        '-' => (12, false),
        '_' => (12, true),
        '=' => (13, false),
        '+' => (13, true),
        'q' => (16, false),
        'Q' => (16, true),
        'w' => (17, false),
        'W' => (17, true),
        'e' => (18, false),
        'E' => (18, true),
        'r' => (19, false),
        'R' => (19, true),
        't' => (20, false),
        'T' => (20, true),
        'y' => (21, false),
        'Y' => (21, true),
        'u' => (22, false),
        'U' => (22, true),
        'i' => (23, false),
        'I' => (23, true),
        'o' => (24, false),
        'O' => (24, true),
        'p' => (25, false),
        'P' => (25, true),
        '[' => (26, false),
        '{' => (26, true),
        ']' => (27, false),
        '}' => (27, true),
        'a' => (30, false),
        'A' => (30, true),
        's' => (31, false),
        'S' => (31, true),
        'd' => (32, false),
        'D' => (32, true),
        'f' => (33, false),
        'F' => (33, true),
        'g' => (34, false),
        'G' => (34, true),
        'h' => (35, false),
        'H' => (35, true),
        'j' => (36, false),
        'J' => (36, true),
        'k' => (37, false),
        'K' => (37, true),
        'l' => (38, false),
        'L' => (38, true),
        ';' => (39, false),
        ':' => (39, true),
        '\'' => (40, false),
        '"' => (40, true),
        '`' => (41, false),
        '~' => (41, true),
        '\\' => (43, false),
        '|' => (43, true),
        'z' => (44, false),
        'Z' => (44, true),
        'x' => (45, false),
        'X' => (45, true),
        'c' => (46, false),
        'C' => (46, true),
        'v' => (47, false),
        'V' => (47, true),
        'b' => (48, false),
        'B' => (48, true),
        'n' => (49, false),
        'N' => (49, true),
        'm' => (50, false),
        'M' => (50, true),
        ',' => (51, false),
        '<' => (51, true),
        '.' => (52, false),
        '>' => (52, true),
        '/' => (53, false),
        '?' => (53, true),
        ' ' => (KEY_SPACE, false),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_event_matches_libc_layout() {
        assert_eq!(
            std::mem::size_of::<InputEvent>(),
            std::mem::size_of::<libc::input_event>()
        );
        assert_eq!(
            std::mem::align_of::<InputEvent>(),
            std::mem::align_of::<libc::input_event>()
        );
    }

    #[test]
    fn ascii_to_evdev_maps_common_keys() {
        assert_eq!(ascii_to_evdev('a'), Some((30, false)));
        assert_eq!(ascii_to_evdev('A'), Some((30, true)));
        assert_eq!(ascii_to_evdev('1'), Some((2, false)));
        assert_eq!(ascii_to_evdev('!'), Some((2, true)));
        assert_eq!(ascii_to_evdev(' '), Some((KEY_SPACE, false)));
        assert_eq!(ascii_to_evdev('€'), None);
    }

    #[test]
    fn disabled_key_injector_is_safe_noop() {
        let mut inj = KeyInjector::new(false);
        inj.send_key("a");
        inj.send_key("enter");
        inj.send_key("lang");
        assert!(!inj.tried_open);
    }
}
