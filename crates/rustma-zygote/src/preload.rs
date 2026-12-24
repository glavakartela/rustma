// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Single-threaded pre-fork warmups and `/proc/self/smaps_rollup` telemetry.
//!
//! Everything here runs strictly on the main thread before any `fork()` call,
//! touching zero Wayland/EGL/D-Bus connections and spawning zero threads.
//! All populated structures stay read-mostly and are shared Copy-On-Write
//! across every forked child app.

use std::ffi::CString;
use std::fs::{self, File};
use std::os::unix::io::AsRawFd;
use std::path::Path;

#[derive(Debug, Default, Clone, Copy)]
pub struct PreloadStats {
    pub fontconfig_ok: bool,
    pub icons_preloaded: usize,
    pub threads_after: u32,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct MemMetrics {
    pub rss_kb: u64,
    pub pss_kb: u64,
    pub private_dirty_kb: u64,
    pub shared_clean_kb: u64,
}

/// Calls `FcInitLoadConfigAndFonts()` via `dlopen("libfontconfig.so.1")` so
/// Fontconfig parses `/etc/fonts/fonts.conf` and `~/.cache/fontconfig` once in
/// the Zygote parent; every forked child inherits the parsed font set via COW.
fn preload_fontconfig() -> bool {
    const CANDIDATES: &[&str] = &["libfontconfig.so.1", "libfontconfig.so"];
    for lib in CANDIDATES {
        let Ok(c_lib) = CString::new(*lib) else {
            continue;
        };
        // SAFETY: dlopen with RTLD_NOW | RTLD_GLOBAL loads libfontconfig into
        // the process address space; we intentionally keep it loaded for children.
        let handle = unsafe { libc::dlopen(c_lib.as_ptr(), libc::RTLD_NOW | libc::RTLD_GLOBAL) };
        if handle.is_null() {
            continue;
        }
        let Ok(sym_name) = CString::new("FcInitLoadConfigAndFonts") else {
            continue;
        };
        // SAFETY: symbol lookup on a valid dlopen handle.
        let sym = unsafe { libc::dlsym(handle, sym_name.as_ptr()) };
        if sym.is_null() {
            continue;
        }
        // SAFETY: FcInitLoadConfigAndFonts has C signature `FcConfig* (void)`.
        let init_fn: unsafe extern "C" fn() -> *mut libc::c_void =
            unsafe { std::mem::transmute(sym) };
        let cfg = unsafe { init_fn() };
        return !cfg.is_null();
    }
    false
}

/// Runs single-threaded pre-fork warmups for COW sharing across all forked apps.
pub fn preload_shared_state(skip_icons: bool) -> PreloadStats {
    let fontconfig_ok = preload_fontconfig();
    let icons_preloaded = if skip_icons {
        0
    } else {
        rustma_kit::icons::preload_common_icons()
    };
    let threads_after = current_thread_count();
    PreloadStats {
        fontconfig_ok,
        icons_preloaded,
        threads_after,
    }
}

/// Advises the kernel to pull an external binary (e.g. `rustma-angelfish`)
/// into the shared page cache (`POSIX_FADV_WILLNEED`).
pub fn prewarm_file(path: &Path) -> bool {
    let Ok(file) = File::open(path) else {
        return false;
    };
    let fd = file.as_raw_fd();
    // SAFETY: `fd` is an open file descriptor for the duration of this call.
    unsafe { libc::posix_fadvise(fd, 0, 0, libc::POSIX_FADV_WILLNEED) == 0 }
}

/// Reads the current process thread count from `/proc/self/status`.
/// Must be `1` before calling `fork()` without `exec()`.
pub fn current_thread_count() -> u32 {
    let Ok(status) = fs::read_to_string("/proc/self/status") else {
        return 1;
    };
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("Threads:") {
            if let Ok(n) = rest.trim().parse::<u32>() {
                return n;
            }
        }
    }
    1
}

/// Reads real kernel memory accounting from `/proc/self/smaps_rollup` (falling
/// back to `/proc/self/status` VmRSS if `smaps_rollup` is unavailable).
pub fn read_self_memory() -> MemMetrics {
    let mut m = MemMetrics::default();
    if let Ok(text) = fs::read_to_string("/proc/self/smaps_rollup") {
        for line in text.lines() {
            let mut parts = line.split_whitespace();
            let Some(key) = parts.next() else { continue };
            let Some(val) = parts.next().and_then(|s| s.parse::<u64>().ok()) else {
                continue;
            };
            match key {
                "Rss:" => m.rss_kb = val,
                "Pss:" => m.pss_kb = val,
                "Private_Dirty:" => m.private_dirty_kb = val,
                "Shared_Clean:" => m.shared_clean_kb = val,
                _ => {}
            }
        }
        if m.rss_kb > 0 {
            return m;
        }
    }
    if let Ok(status) = fs::read_to_string("/proc/self/status") {
        for line in status.lines() {
            if let Some(rest) = line.strip_prefix("VmRSS:") {
                if let Some(kb) = rest.split_whitespace().next().and_then(|s| s.parse().ok()) {
                    m.rss_kb = kb;
                    m.pss_kb = kb;
                    break;
                }
            }
        }
    }
    m
}
