// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Zero-extra-dependency Linux file/directory watcher built directly on
//! `libc::inotify_init1(IN_CLOEXEC)` and `libc::inotify_add_watch`.
//!
//! Blocks in the kernel inside `libc::read()` with 0% CPU and zero timer wakeups
//! while idle, and debounces rapid bursts (~120 ms) before invoking the callback.

use std::collections::HashMap;
use std::ffi::CString;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::io::RawFd;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const WATCH_MASK: u32 =
    libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO | libc::IN_CREATE | libc::IN_DELETE | libc::IN_ATTRIB;

const DEBOUNCE_WINDOW: Duration = Duration::from_millis(120);

#[repr(align(4))]
struct AlignedBuf([u8; 4096]);

struct OwnedInotifyFd(RawFd);

impl Drop for OwnedInotifyFd {
    fn drop(&mut self) {
        if self.0 >= 0 {
            unsafe {
                libc::close(self.0);
            }
        }
    }
}

fn matches_filter(name: &str, allowed: &[String]) -> bool {
    if allowed.is_empty() {
        return true;
    }
    if name.is_empty() {
        return false;
    }
    allowed.iter().any(|pattern| {
        if let Some(suffix) = pattern.strip_prefix('*') {
            !suffix.is_empty()
                && name
                    .to_ascii_lowercase()
                    .ends_with(&suffix.to_ascii_lowercase())
        } else {
            name == pattern
        }
    })
}

fn buffer_has_matching_event(bytes: &[u8], filters: &HashMap<libc::c_int, Vec<String>>) -> bool {
    let hdr_size = std::mem::size_of::<libc::inotify_event>();
    let mut offset = 0usize;
    while let Some(name_start) = offset.checked_add(hdr_size) {
        if name_start > bytes.len() {
            break;
        }
        let ev = unsafe {
            std::ptr::read_unaligned(bytes.as_ptr().add(offset) as *const libc::inotify_event)
        };
        let name_end = name_start.saturating_add(ev.len as usize).min(bytes.len());
        offset = name_end;

        if (ev.mask & libc::IN_Q_OVERFLOW) != 0 {
            return true;
        }
        if (ev.mask & libc::IN_IGNORED) != 0 {
            continue;
        }
        let Some(allowed) = filters.get(&ev.wd) else {
            continue;
        };
        if allowed.is_empty() {
            return true;
        }
        let raw_name = &bytes[name_start..name_end];
        let nul_pos = raw_name
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(raw_name.len());
        let name = std::str::from_utf8(&raw_name[..nul_pos]).unwrap_or("");
        if matches_filter(name, allowed) {
            return true;
        }
    }
    false
}

/// Watches `(dir, allowed_filenames)` pairs using Linux inotify and calls `on_change()`
/// after debouncing bursts (~120 ms), ONLY when a changed filename matches the directory's
/// filter rules:
/// - Empty `allowed` list: any event in that directory triggers `on_change`.
/// - Entry starting with `"*"` (e.g. `"*.json"`): matches filenames ending with that suffix.
/// - Otherwise: exact filename match (e.g. `"plasmamobilerc"`, `"kdeglobals"`).
///
/// All inotify watches are registered synchronously before spawning the background
/// daemon thread, so changes occurring immediately after `watch_files()` returns
/// are never missed.
///
/// If inotify initialization fails or none of the supplied paths can be watched,
/// returns silently without spawning a thread.
pub fn watch_files(
    specs: Vec<(PathBuf, Vec<String>)>,
    on_change: impl Fn() + Send + 'static,
) {
    let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
    if fd < 0 {
        return;
    }
    let owned_fd = OwnedInotifyFd(fd);

    let mut filters: HashMap<libc::c_int, Vec<String>> = HashMap::new();
    for (path, allowed) in specs {
        let Ok(c_path) = CString::new(path.as_os_str().as_bytes()) else {
            continue;
        };
        let wd = unsafe { libc::inotify_add_watch(owned_fd.0, c_path.as_ptr(), WATCH_MASK) };
        if wd >= 0 {
            filters
                .entry(wd)
                .and_modify(|existing| {
                    if existing.is_empty() || allowed.is_empty() {
                        existing.clear();
                    } else {
                        for item in &allowed {
                            if !existing.contains(item) {
                                existing.push(item.clone());
                            }
                        }
                    }
                })
                .or_insert(allowed);
        }
    }

    if filters.is_empty() {
        return;
    }

    let _ = std::thread::Builder::new()
        .name("rustma-inotify".to_string())
        .spawn(move || {
            let _fd_guard = owned_fd;
            let fd = _fd_guard.0;
            let mut buf = AlignedBuf([0u8; 4096]);

            loop {
                // Sleep in the kernel until an inotify event arrives (0% CPU, zero timers).
                let n = unsafe {
                    libc::read(
                        fd,
                        buf.0.as_mut_ptr() as *mut libc::c_void,
                        buf.0.len(),
                    )
                };
                if n < 0 {
                    let err = io::Error::last_os_error();
                    if err.kind() == io::ErrorKind::Interrupted {
                        continue;
                    }
                    break;
                }
                if n == 0 {
                    break;
                }

                if !buffer_has_matching_event(&buf.0[..n as usize], &filters) {
                    continue;
                }

                // Debounce bursts (~120ms): drain any follow-up events that arrive within
                // the debounce window before triggering `on_change()` once.
                let deadline = Instant::now() + DEBOUNCE_WINDOW;
                loop {
                    let now = Instant::now();
                    if now >= deadline {
                        break;
                    }
                    let remaining_ms = deadline
                        .saturating_duration_since(now)
                        .as_millis()
                        .min(i32::MAX as u128) as i32;
                    if remaining_ms <= 0 {
                        break;
                    }

                    let mut pfd = libc::pollfd {
                        fd,
                        events: libc::POLLIN,
                        revents: 0,
                    };
                    let ready = unsafe { libc::poll(&mut pfd, 1, remaining_ms) };
                    if ready < 0 {
                        let err = io::Error::last_os_error();
                        if err.kind() == io::ErrorKind::Interrupted {
                            continue;
                        }
                        break;
                    }
                    if ready == 0 {
                        break;
                    }
                    if (pfd.revents & libc::POLLIN) != 0 {
                        let drained = unsafe {
                            libc::read(
                                fd,
                                buf.0.as_mut_ptr() as *mut libc::c_void,
                                buf.0.len(),
                            )
                        };
                        if drained <= 0 {
                            break;
                        }
                    } else {
                        break;
                    }
                }

                on_change();
            }
        });
}

/// Watches `dirs` (directories or files) for filesystem changes using Linux inotify
/// and calls `on_change()` after debouncing bursts (~120 ms).
///
/// All inotify watches are registered synchronously before spawning the background
/// daemon thread, so changes occurring immediately after `watch_paths()` returns
/// are never missed.
///
/// If inotify initialization fails or none of the supplied paths can be watched,
/// returns silently without spawning a thread.
pub fn watch_paths(dirs: Vec<PathBuf>, on_change: impl Fn() + Send + 'static) {
    let specs = dirs.into_iter().map(|dir| (dir, Vec::new())).collect();
    watch_files(specs, on_change);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{mpsc, Arc};

    fn unique_temp_dir(label: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "rustma-kit-inotify-{label}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn watch_paths_fires_within_500ms_and_debounces_bursts() {
        let dir = unique_temp_dir("burst");
        let hits = Arc::new(AtomicUsize::new(0));
        let (tx, rx) = mpsc::channel::<()>();

        let hits_clone = Arc::clone(&hits);
        watch_paths(vec![dir.clone()], move || {
            hits_clone.fetch_add(1, Ordering::SeqCst);
            let _ = tx.send(());
        });

        // Write a small burst of files immediately after starting the watcher.
        fs::write(dir.join("a.txt"), b"hello").expect("write a.txt");
        fs::write(dir.join("b.txt"), b"world").expect("write b.txt");
        fs::write(dir.join("c.txt"), b"burst").expect("write c.txt");

        let received = rx.recv_timeout(Duration::from_millis(500));
        assert!(
            received.is_ok(),
            "expected inotify callback to fire within 500ms"
        );

        // Give a short moment to ensure the 3 rapid writes were debounced into 1 callback.
        assert!(
            rx.recv_timeout(Duration::from_millis(180)).is_err(),
            "expected rapid burst to coalesce into a single debounced callback"
        );
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn watch_paths_ignores_missing_directories_gracefully() {
        let missing = std::env::temp_dir().join("rustma-kit-definitely-nonexistent-dir-999999");
        watch_paths(vec![missing], || {});
    }

    #[test]
    fn watch_files_ignores_unrelated_files_and_fires_on_allowed() {
        let dir = unique_temp_dir("filtered");
        let hits = Arc::new(AtomicUsize::new(0));
        let (tx, rx) = mpsc::channel::<()>();

        let hits_clone = Arc::clone(&hits);
        watch_files(
            vec![(
                dir.clone(),
                vec![
                    "plasmamobilerc".to_string(),
                    "kdeglobals".to_string(),
                    "*.json".to_string(),
                ],
            )],
            move || {
                hits_clone.fetch_add(1, Ordering::SeqCst);
                let _ = tx.send(());
            },
        );

        // Unrelated files in the same directory must NOT trigger on_change.
        fs::write(dir.join("firefox.sqlite"), b"noise").expect("write firefox.sqlite");
        fs::write(dir.join("pipewire.conf"), b"noise").expect("write pipewire.conf");
        fs::write(dir.join("kwinrc"), b"noise").expect("write kwinrc");
        assert!(
            rx.recv_timeout(Duration::from_millis(260)).is_err(),
            "unrelated files in watched directory must NOT trigger on_change"
        );
        assert_eq!(hits.load(Ordering::SeqCst), 0);

        // Allowed exact filename must trigger on_change.
        fs::write(dir.join("plasmamobilerc"), b"[Theme]\nactiveTheme=nordic\n")
            .expect("write plasmamobilerc");
        assert!(
            rx.recv_timeout(Duration::from_millis(500)).is_ok(),
            "expected allowed filename plasmamobilerc to trigger on_change"
        );
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // More unrelated noise must still be ignored.
        fs::write(dir.join("other.tmp"), b"more noise").expect("write other.tmp");
        assert!(
            rx.recv_timeout(Duration::from_millis(260)).is_err(),
            "subsequent unrelated files must NOT trigger on_change"
        );
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // Allowed wildcard suffix (*.json) must trigger on_change.
        fs::write(dir.join("custom-theme.json"), b"{}").expect("write custom-theme.json");
        assert!(
            rx.recv_timeout(Duration::from_millis(500)).is_ok(),
            "expected *.json glob to trigger on_change"
        );
        assert_eq!(hits.load(Ordering::SeqCst), 2);

        let _ = fs::remove_dir_all(&dir);
    }

    fn make_raw_event(wd: libc::c_int, mask: u32, len: u32, tail: &[u8]) -> Vec<u8> {
        let hdr = libc::inotify_event {
            wd,
            mask,
            cookie: 0,
            len,
        };
        let hdr_bytes = unsafe {
            std::slice::from_raw_parts(
                (&hdr as *const libc::inotify_event) as *const u8,
                std::mem::size_of::<libc::inotify_event>(),
            )
        };
        let mut buf = Vec::with_capacity(hdr_bytes.len() + tail.len());
        buf.extend_from_slice(hdr_bytes);
        buf.extend_from_slice(tail);
        buf
    }

    #[test]
    fn buffer_has_matching_event_handles_truncated_buffer() {
        let hdr_size = std::mem::size_of::<libc::inotify_event>();
        let mut filters = HashMap::new();
        filters.insert(1, vec!["plasmamobilerc".to_string()]);

        assert!(!buffer_has_matching_event(&[], &filters));
        let truncated = vec![0xAAu8; hdr_size.saturating_sub(1)];
        assert!(!buffer_has_matching_event(&truncated, &filters));
    }

    #[test]
    fn buffer_has_matching_event_clamps_ev_len_exceeding_buffer() {
        let mut filters = HashMap::new();
        filters.insert(7, vec!["plasmamobilerc".to_string()]);

        // ev.len claims 4096 bytes of filename, but buffer only contains "other\0".
        let buf_miss = make_raw_event(7, libc::IN_CLOSE_WRITE, 4096, b"other\0");
        assert!(!buffer_has_matching_event(&buf_miss, &filters));

        // ev.len claims 4096 bytes, buffer contains truncated valid matching name without NUL.
        let buf_hit = make_raw_event(7, libc::IN_CLOSE_WRITE, 4096, b"plasmamobilerc");
        assert!(buffer_has_matching_event(&buf_hit, &filters));
    }

    #[test]
    fn buffer_has_matching_event_handles_u32_max_ev_len() {
        let mut filters = HashMap::new();
        filters.insert(3, vec!["*.json".to_string()]);

        // Must never overflow usize or read out of bounds when ev.len == u32::MAX.
        let buf_empty_tail = make_raw_event(3, libc::IN_CLOSE_WRITE, u32::MAX, &[]);
        assert!(!buffer_has_matching_event(&buf_empty_tail, &filters));

        let buf_non_match = make_raw_event(3, libc::IN_CLOSE_WRITE, u32::MAX, b"theme.toml\0");
        assert!(!buffer_has_matching_event(&buf_non_match, &filters));

        let buf_match = make_raw_event(3, libc::IN_CLOSE_WRITE, u32::MAX, b"custom.json\0");
        assert!(buffer_has_matching_event(&buf_match, &filters));
    }
}
