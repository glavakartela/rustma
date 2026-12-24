// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Linux Virtual Terminal (VT) allocation and TTY setup for the Display Manager.

use std::ffi::CString;

// Linux console / VT ioctl numbers (arch-independent standard Linux headers).
const VT_ACTIVATE: libc::c_ulong = 0x5606;
const VT_WAITACTIVE: libc::c_ulong = 0x5607;
const KDSETMODE: libc::c_ulong = 0x4B3A;
const KD_TEXT: libc::c_ulong = 0x00;
const TIOCSCTTY: libc::c_ulong = 0x540E;

/// Switches the active Linux console to `/dev/tty<vt>` and waits for it to become active.
pub fn activate_vt(vt: u32) -> Result<(), String> {
    let fd = unsafe {
        let mut f = libc::open(c"/dev/tty0".as_ptr(), libc::O_RDWR | libc::O_CLOEXEC);
        if f < 0 {
            f = libc::open(c"/dev/console".as_ptr(), libc::O_RDWR | libc::O_CLOEXEC);
        }
        f
    };
    if fd < 0 {
        return Err(format!(
            "Cannot open /dev/tty0 or /dev/console: {}",
            std::io::Error::last_os_error()
        ));
    }

    let rc_act = unsafe { libc::ioctl(fd, VT_ACTIVATE as _, vt as libc::c_ulong) };
    let rc_wait = if rc_act == 0 {
        unsafe { libc::ioctl(fd, VT_WAITACTIVE as _, vt as libc::c_ulong) }
    } else {
        -1
    };
    unsafe {
        libc::close(fd);
    }

    if rc_act != 0 {
        return Err(format!("VT_ACTIVATE({vt}) failed"));
    }
    if rc_wait != 0 {
        return Err(format!("VT_WAITACTIVE({vt}) failed"));
    }
    Ok(())
}

/// Ensures `/dev/tty<vt>` is returned to `KD_TEXT` mode if a Wayland compositor
/// crashed while holding `KD_GRAPHICS`.
pub fn restore_vt_text_mode(vt: u32) {
    let Ok(path) = CString::new(format!("/dev/tty{vt}")) else {
        return;
    };
    unsafe {
        let fd = libc::open(path.as_ptr(), libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC);
        if fd >= 0 {
            let _ = libc::ioctl(fd, KDSETMODE as _, KD_TEXT);
            libc::close(fd);
        }
    }
}

/// Attaches the current forked child process to `/dev/tty<vt>` as its controlling
/// terminal (sets ownership to `uid:gid`, calls `setsid()`, `TIOCSCTTY`, and binds
/// stdin/stdout/stderr to the TTY).
pub fn attach_child_to_vt(vt: u32, uid: u32, gid: u32) -> Result<(), String> {
    let path = CString::new(format!("/dev/tty{vt}"))
        .map_err(|_| "Invalid VT path".to_owned())?;
    unsafe {
        let _ = libc::setsid();
        let fd = libc::open(path.as_ptr(), libc::O_RDWR | libc::O_NOCTTY);
        if fd < 0 {
            return Err(format!(
                "open(/dev/tty{vt}) failed: {}",
                std::io::Error::last_os_error()
            ));
        }
        let _ = libc::fchown(fd, uid, gid);
        let _ = libc::fchmod(fd, 0o620);
        let _ = libc::ioctl(fd, KDSETMODE as _, KD_TEXT);
        let _ = libc::ioctl(fd, TIOCSCTTY as _, 1 as libc::c_int);

        for target in [0, 1, 2] {
            if fd != target {
                libc::dup2(fd, target);
            }
        }
        if fd > 2 {
            libc::close(fd);
        }
    }
    Ok(())
}
