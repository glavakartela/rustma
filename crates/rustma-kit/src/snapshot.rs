// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Headless software Slint platform & automated PNG snapshot helper for Rust Plasma Mobile.
//!
//! Environment variables:
//! - `RUSTMA_SNAPSHOT_DIR=/some/dir`     enables snapshots; armed windows are saved as `<dir>/<tag>.png`
//! - `RUSTMA_SNAPSHOT_DELAY_MS=2500`     delay after start-up before the snapshot is taken
//! - `RUSTMA_SNAPSHOT_QUIT=1`            quit the event loop once the snapshot is written
//! - `RUSTMA_HEADLESS=1`                 render with an in-process software platform (no compositor)
//! - `PLASMA_MOBILE_WIDTH` / `PLASMA_MOBILE_HEIGHT` / `RUSTMA_HEADLESS_SCALE`

use std::path::PathBuf;
use std::time::Duration;

/// Default logical width of a Plasma Mobile headless viewport.
pub const PLASMA_MOBILE_WIDTH: f32 = 360.0;
/// Default logical height of a Plasma Mobile headless viewport.
pub const PLASMA_MOBILE_HEIGHT: f32 = 720.0;

/// Environment variable selecting the output directory for PNG snapshots.
pub const RUSTMA_SNAPSHOT_DIR: &str = "RUSTMA_SNAPSHOT_DIR";
/// Environment variable overriding the snapshot capture delay in milliseconds.
pub const RUSTMA_SNAPSHOT_DELAY_MS: &str = "RUSTMA_SNAPSHOT_DELAY_MS";
/// Environment variable requesting event-loop termination after writing the snapshot.
pub const RUSTMA_SNAPSHOT_QUIT: &str = "RUSTMA_SNAPSHOT_QUIT";

/// Default capture delay (ms) used by [`arm`] when `RUSTMA_SNAPSHOT_DELAY_MS` is unset.
const DEFAULT_DELAY_MS: u64 = 800;

mod headless {
    use super::{PLASMA_MOBILE_HEIGHT, PLASMA_MOBILE_WIDTH};
    use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
    use slint::platform::{EventLoopProxy, Platform, WindowAdapter};
    use slint::PlatformError;
    use std::cell::RefCell;
    use std::rc::{Rc, Weak};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    type Job = Box<dyn FnOnce() + Send>;

    #[derive(Default)]
    struct Shared {
        queue: Mutex<Vec<Job>>,
        quit: AtomicBool,
    }

    struct Proxy(Arc<Shared>);

    impl EventLoopProxy for Proxy {
        fn quit_event_loop(&self) -> Result<(), slint::EventLoopError> {
            self.0.quit.store(true, Ordering::SeqCst);
            Ok(())
        }
        fn invoke_from_event_loop(&self, event: Job) -> Result<(), slint::EventLoopError> {
            self.0.queue.lock().unwrap().push(event);
            Ok(())
        }
    }

    pub struct HeadlessPlatform {
        shared: Arc<Shared>,
        windows: RefCell<Vec<Weak<MinimalSoftwareWindow>>>,
        start: Instant,
        size: (u32, u32),
        scale: f32,
    }

    impl HeadlessPlatform {
        pub fn new() -> Self {
            let num = |key: &str, default: f32| {
                std::env::var(key)
                    .ok()
                    .and_then(|v| v.parse::<f32>().ok())
                    .unwrap_or(default)
            };
            let scale = num("RUSTMA_HEADLESS_SCALE", 1.0);
            let w = num("PLASMA_MOBILE_WIDTH", PLASMA_MOBILE_WIDTH);
            let h = num("PLASMA_MOBILE_HEIGHT", PLASMA_MOBILE_HEIGHT);
            Self {
                shared: Arc::new(Shared::default()),
                windows: RefCell::new(Vec::new()),
                start: Instant::now(),
                size: ((w * scale) as u32, (h * scale) as u32),
                scale,
            }
        }
    }

    impl Platform for HeadlessPlatform {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
            let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
            window.dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged {
                scale_factor: self.scale,
            });
            window.set_size(slint::PhysicalSize::new(self.size.0, self.size.1));
            self.windows.borrow_mut().push(Rc::downgrade(&window));
            Ok(window)
        }

        fn duration_since_start(&self) -> Duration {
            self.start.elapsed()
        }

        fn new_event_loop_proxy(&self) -> Option<Box<dyn EventLoopProxy>> {
            Some(Box::new(Proxy(self.shared.clone())))
        }

        fn run_event_loop(&self) -> Result<(), PlatformError> {
            self.shared.quit.store(false, Ordering::SeqCst);
            loop {
                slint::platform::update_timers_and_animations();
                let jobs: Vec<Job> = std::mem::take(&mut *self.shared.queue.lock().unwrap());
                for job in jobs {
                    job();
                }
                if self.shared.quit.load(Ordering::SeqCst) {
                    return Ok(());
                }
                self.windows.borrow_mut().retain(|w| w.strong_count() > 0);
                for window in self.windows.borrow().iter().filter_map(|w| w.upgrade()) {
                    // Nothing is displayed; just consume the redraw request.
                    window.draw_if_needed(|_| {});
                }
                let wait = slint::platform::duration_until_next_timer_update()
                    .unwrap_or(Duration::from_millis(16))
                    .min(Duration::from_millis(16));
                std::thread::sleep(wait);
            }
        }
    }
}

/// Returns `true` when the in-process headless software renderer is requested (`RUSTMA_HEADLESS`).
pub fn is_headless() -> bool {
    std::env::var_os("RUSTMA_HEADLESS").is_some()
}

/// Returns the configured snapshot output directory (`RUSTMA_SNAPSHOT_DIR`), if any.
pub fn snapshot_dir() -> Option<PathBuf> {
    std::env::var_os(RUSTMA_SNAPSHOT_DIR).map(PathBuf::from)
}

/// Installs the in-process headless platform when `RUSTMA_HEADLESS` is set.
/// Must be called before the first Slint component is created.
pub fn install_headless_if_requested() {
    if is_headless() {
        if let Err(error) =
            slint::platform::set_platform(Box::new(headless::HeadlessPlatform::new()))
        {
            eprintln!("headless platform: {error}");
        }
    }
}

fn save_png(path: &std::path::Path, width: u32, height: u32, rgba: &[u8]) -> std::io::Result<()> {
    let file = std::fs::File::create(path)?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(std::io::Error::other)?;
    writer
        .write_image_data(rgba)
        .map_err(std::io::Error::other)?;
    Ok(())
}

/// Schedules a PNG snapshot of `component`'s window into `<dir>/<tag>.png` after `delay_ms`,
/// optionally quitting the Slint event loop once written.
pub fn arm_named<T: slint::ComponentHandle + 'static>(
    component: &T,
    dir: PathBuf,
    tag: &str,
    delay_ms: u64,
    quit: bool,
) {
    let weak = component.as_weak();
    let tag = tag.to_owned();
    slint::Timer::single_shot(Duration::from_millis(delay_ms), move || {
        let Some(ui) = weak.upgrade() else { return };
        ui.window().request_redraw();
        match ui.window().take_snapshot() {
            Ok(buffer) => {
                let _ = std::fs::create_dir_all(&dir);
                let path = dir.join(format!("{tag}.png"));
                match save_png(&path, buffer.width(), buffer.height(), buffer.as_bytes()) {
                    Ok(()) => eprintln!("snapshot written: {}", path.display()),
                    Err(error) => eprintln!("snapshot {}: {error}", path.display()),
                }
            }
            Err(error) => eprintln!("snapshot of {tag} failed: {error}"),
        }
        if quit {
            let _ = slint::quit_event_loop();
        }
    });
}

/// Takes a screenshot of `component`'s window after `RUSTMA_SNAPSHOT_DELAY_MS` (or `default_delay_ms`
/// if unset). No-op unless `RUSTMA_SNAPSHOT_DIR` is set.
pub fn arm_with_delay<T: slint::ComponentHandle + 'static>(
    component: &T,
    tag: &str,
    default_delay_ms: u64,
) {
    let Some(dir) = snapshot_dir() else {
        return;
    };
    let delay = std::env::var(RUSTMA_SNAPSHOT_DELAY_MS)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default_delay_ms);
    let quit = std::env::var_os(RUSTMA_SNAPSHOT_QUIT).is_some();
    arm_named(component, dir, tag, delay, quit);
}

/// Takes a screenshot of `component`'s window after the configured delay
/// (no-op unless `RUSTMA_SNAPSHOT_DIR` is set).
pub fn arm<T: slint::ComponentHandle + 'static>(component: &T, tag: &str) {
    arm_with_delay(component, tag, DEFAULT_DELAY_MS);
}
