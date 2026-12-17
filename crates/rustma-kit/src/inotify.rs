// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Zero-extra-dependency Linux file/directory watcher built directly on
//! `libc::inotify_init1(IN_CLOEXEC)` and `libc::inotify_add_watch`.
//!
//! Blocks in the kernel inside `libc::read()` with 0% CPU and zero timer wakeups
//! while idle, and debounces rapid bursts (~120 ms) before invoking the callback.

use std::ffi::CString;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::io::RawFd;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const WATCH_MASK: u32 =
    libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO | libc::IN_CREATE | libc::IN_DELETE | libc::IN_ATTRIB;

const DEBOUNCE_WINDOW: Duration = Duration::from_millis(120);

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
    let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
    if fd < 0 {
        return;
    }
    let owned_fd = OwnedInotifyFd(fd);

    let mut watched_count = 0usize;
    for path in dirs {
        let Ok(c_path) = CString::new(path.as_os_str().as_bytes()) else {
            continue;
        };
        let wd = unsafe { libc::inotify_add_watch(owned_fd.0, c_path.as_ptr(), WATCH_MASK) };
        if wd >= 0 {
            watched_count += 1;
        }
    }

    if watched_count == 0 {
        return;
    }

    let _ = std::thread::Builder::new()
        .name("rustma-inotify".to_string())
        .spawn(move || {
            let _fd_guard = owned_fd;
            let fd = _fd_guard.0;
            let mut buf = [0u8; 4096];

            loop {
                // Sleep in the kernel until an inotify event arrives (0% CPU, zero timers).
                let n = unsafe {
                    libc::read(
                        fd,
                        buf.as_mut_ptr() as *mut libc::c_void,
                        buf.len(),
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
                                buf.as_mut_ptr() as *mut libc::c_void,
                                buf.len(),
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
}
