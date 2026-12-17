// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Native Wayland `zwp_input_method_v1` + `zwp_input_panel_v1` backend for
//! `plasma-mobile-keyboard`.
//!
//! When KWin Wayland launches this binary via `--inputmethod`, it passes a
//! privileged `WAYLAND_SOCKET` fd on which KWin advertises `zwp_input_method_v1`
//! and `zwp_input_panel_v1`. Rendering `ui/keyboard/Main.slint` via Slint's
//! `SoftwareRenderer` directly onto a `zwp_input_panel_surface_v1` means:
//!   * KWin never transfers keyboard focus away from the active app;
//!   * KWin automatically pops up the keyboard whenever any Wayland app
//!     (Konsole, Firefox, Settings, Folio, ...) focuses a text field;
//!   * Full Unicode (EN & RU) commits directly via `commit_string`, with
//!     `keysym` for Backspace / Enter — zero `/dev/uinput` or root needed;
//!   * Completely isolated to the Rustma `kwin_wayland` session (never touches
//!     the user's host desktop config).

use crate::keyboard_ui;
use slint::platform::software_renderer::{
    MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType,
};
use slint::platform::{EventLoopProxy, Platform, PointerEventButton, WindowAdapter, WindowEvent};
use slint::{LogicalPosition, PhysicalSize, PlatformError};
use std::cell::RefCell;
use std::collections::HashMap;
use std::env;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wayland_client::protocol::{
    wl_buffer, wl_compositor, wl_output, wl_pointer, wl_registry, wl_seat, wl_shm, wl_shm_pool,
    wl_surface, wl_touch,
};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum};
use wayland_protocols::wp::input_method::zv1::client::{
    zwp_input_method_context_v1, zwp_input_method_v1, zwp_input_panel_surface_v1,
    zwp_input_panel_v1,
};

const XKB_KEY_BACKSPACE: u32 = 0xff08;
const XKB_KEY_RETURN: u32 = 0xff0d;
const BTN_LEFT: u32 = 0x110;
const DEFAULT_KEYBOARD_LOGICAL_HEIGHT: u32 = 242;

fn im_log(msg: &str) {
    if env::var_os("PLASMA_MOBILE_DEBUG_KWIN").is_none() {
        return;
    }
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let line = format!("[{ts}] keyboard_im: {msg}\n");
    eprint!("{line}");
    if let Ok(mut f) = OpenOptions::new()
        .create(true)
        .append(true)
        .open("/tmp/rustma-keyboard-im.log")
    {
        let _ = f.write_all(line.as_bytes());
    }
}

type Job = Box<dyn FnOnce() + Send>;

#[derive(Default)]
struct ProxyShared {
    queue: Mutex<Vec<Job>>,
    quit: AtomicBool,
}

struct ImProxy(Arc<ProxyShared>);

impl EventLoopProxy for ImProxy {
    fn quit_event_loop(&self) -> Result<(), slint::EventLoopError> {
        self.0.quit.store(true, Ordering::SeqCst);
        Ok(())
    }

    fn invoke_from_event_loop(&self, event: Job) -> Result<(), slint::EventLoopError> {
        self.0.queue.lock().unwrap().push(event);
        Ok(())
    }
}

struct ImPlatform {
    window: Rc<MinimalSoftwareWindow>,
    shared: Arc<ProxyShared>,
    start: Instant,
}

impl Platform for ImPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        Ok(self.window.clone())
    }

    fn duration_since_start(&self) -> Duration {
        self.start.elapsed()
    }

    fn new_event_loop_proxy(&self) -> Option<Box<dyn EventLoopProxy>> {
        Some(Box::new(ImProxy(self.shared.clone())))
    }
}

struct ShmSlot {
    buffer: wl_buffer::WlBuffer,
    _pool: wl_shm_pool::WlShmPool,
    _file: File,
    ptr: *mut u8,
    len: usize,
    width: u32,
    height: u32,
}

impl Drop for ShmSlot {
    fn drop(&mut self) {
        self.buffer.destroy();
        unsafe {
            libc::munmap(self.ptr as *mut libc::c_void, self.len);
        }
    }
}

impl ShmSlot {
    fn create(shm: &wl_shm::WlShm, qh: &QueueHandle<WlState>, width: u32, height: u32) -> Option<Self> {
        let stride = (width * 4) as i32;
        let len = (stride as usize) * (height as usize);
        let fd = unsafe {
            let name = c"rustma-keyboard-shm";
            let raw = libc::memfd_create(name.as_ptr(), libc::MFD_CLOEXEC);
            if raw < 0 {
                return None;
            }
            if libc::ftruncate(raw, len as libc::off_t) < 0 {
                libc::close(raw);
                return None;
            }
            OwnedFd::from_raw_fd(raw)
        };
        let ptr = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                len,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                fd.as_raw_fd(),
                0,
            )
        };
        if ptr == libc::MAP_FAILED {
            return None;
        }
        let file = File::from(fd);
        let pool = shm.create_pool(file.as_fd(), len as i32, qh, ());
        let buffer = pool.create_buffer(
            0,
            width as i32,
            height as i32,
            stride,
            wl_shm::Format::Argb8888,
            qh,
            (),
        );
        Some(Self {
            buffer,
            _pool: pool,
            _file: file,
            ptr: ptr as *mut u8,
            len,
            width,
            height,
        })
    }

    fn copy_from_slint(&mut self, pixels: &[PremultipliedRgbaColor]) {
        let out = unsafe { std::slice::from_raw_parts_mut(self.ptr, self.len) };
        for (src, dst) in pixels.iter().zip(out.chunks_exact_mut(4)) {
            dst[0] = src.blue;
            dst[1] = src.green;
            dst[2] = src.red;
            dst[3] = src.alpha;
        }
    }
}

struct WlState {
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    seat: Option<wl_seat::WlSeat>,
    pointer: Option<wl_pointer::WlPointer>,
    touch: Option<wl_touch::WlTouch>,
    output: Option<wl_output::WlOutput>,
    input_method: Option<zwp_input_method_v1::ZwpInputMethodV1>,
    input_panel: Option<zwp_input_panel_v1::ZwpInputPanelV1>,

    surface: Option<wl_surface::WlSurface>,
    panel_surface: Option<zwp_input_panel_surface_v1::ZwpInputPanelSurfaceV1>,
    panel_configured: bool,

    context: Option<zwp_input_method_context_v1::ZwpInputMethodContextV1>,
    serial: u32,
    visible: bool,
    dirty_visibility: bool,
    anim_gen: u64,
    start_closed_frame: bool,
    open_at: Option<(u64, Instant)>,
    start_hide_anim: bool,
    hiding_until: Option<(u64, Instant)>,
    haptics_enabled: bool,
    sound_enabled: bool,

    output_width: u32,
    logical_height: u32,
    output_scale: i32,
    refresh_config: bool,
    pointer_pos: (f32, f32),
    active_touch: Option<i32>,
    touches: HashMap<i32, (f32, f32)>,

    slint_window: Rc<MinimalSoftwareWindow>,
    pending_events: Vec<WindowEvent>,
}

impl WlState {
    fn new(slint_window: Rc<MinimalSoftwareWindow>) -> Self {
        let default_w = env::var("PLASMA_MOBILE_WIDTH")
            .ok()
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(360);
        Self {
            compositor: None,
            shm: None,
            seat: None,
            pointer: None,
            touch: None,
            output: None,
            input_method: None,
            input_panel: None,
            surface: None,
            panel_surface: None,
            panel_configured: false,
            context: None,
            serial: 0,
            visible: false,
            dirty_visibility: false,
            anim_gen: 0,
            start_closed_frame: false,
            open_at: None,
            start_hide_anim: false,
            hiding_until: None,
            haptics_enabled: true,
            sound_enabled: false,
            output_width: default_w,
            logical_height: DEFAULT_KEYBOARD_LOGICAL_HEIGHT,
            output_scale: 1,
            refresh_config: true,
            pointer_pos: (0.0, 0.0),
            active_touch: None,
            touches: HashMap::new(),
            slint_window,
            pending_events: Vec::new(),
        }
    }

    fn ensure_surface(&mut self, qh: &QueueHandle<Self>) {
        if self.surface.is_none() {
            if let Some(comp) = &self.compositor {
                let surface = comp.create_surface(qh, ());
                surface.set_buffer_scale(self.output_scale.max(1));
                self.surface = Some(surface);
            }
        }
        if self.panel_surface.is_none() {
            if let (Some(panel), Some(surface)) = (&self.input_panel, &self.surface) {
                self.panel_surface = Some(panel.get_input_panel_surface(surface, qh, ()));
            }
        }
        if !self.panel_configured {
            if let (Some(ps), Some(out)) = (&self.panel_surface, &self.output) {
                ps.set_toplevel(out, zwp_input_panel_surface_v1::Position::CenterBottom as u32);
                self.panel_configured = true;
                im_log(&format!(
                    "panel_surface set_toplevel(CenterBottom), visible={}",
                    self.visible
                ));
                if self.visible {
                    self.sync_slint_size();
                    self.dirty_visibility = true;
                }
            }
        }
    }

    fn logical_size(&self) -> (u32, u32) {
        let scale = self.output_scale.max(1) as u32;
        let w = (self.output_width / scale).clamp(280, 1280);
        (w, self.logical_height)
    }

    fn sync_slint_size(&self) {
        let (lw, lh) = self.logical_size();
        let scale = self.output_scale.max(1) as f32;
        self.slint_window.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
        self.slint_window.set_size(PhysicalSize::new(
            lw * self.output_scale.max(1) as u32,
            lh * self.output_scale.max(1) as u32,
        ));
    }

    fn begin_hide(&mut self) {
        self.anim_gen = self.anim_gen.wrapping_add(1);
        let gen = self.anim_gen;
        self.start_closed_frame = false;
        self.open_at = None;
        if self.visible && self.hiding_until.is_none() {
            self.start_hide_anim = true;
            self.hiding_until = Some((gen, Instant::now() + Duration::from_millis(250)));
        }
    }

    fn hide_surface(&mut self) {
        self.visible = false;
        self.start_closed_frame = false;
        self.open_at = None;
        self.start_hide_anim = false;
        self.hiding_until = None;
        if let Some(surface) = &self.surface {
            surface.attach(None, 0, 0);
            surface.commit();
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, ()> for WlState {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global { name, interface, version } = event {
            match interface.as_str() {
                "wl_compositor" => {
                    state.compositor =
                        Some(registry.bind::<wl_compositor::WlCompositor, _, _>(name, version.min(4), qh, ()));
                }
                "wl_shm" => {
                    state.shm = Some(registry.bind::<wl_shm::WlShm, _, _>(name, 1, qh, ()));
                }
                "wl_seat" => {
                    state.seat =
                        Some(registry.bind::<wl_seat::WlSeat, _, _>(name, version.min(5), qh, ()));
                }
                "wl_output" if state.output.is_none() => {
                    state.output =
                        Some(registry.bind::<wl_output::WlOutput, _, _>(name, version.min(3), qh, ()));
                    im_log(&format!("bound wl_output (name={name}, visible={})", state.visible));
                }
                "zwp_input_method_v1" => {
                    state.input_method =
                        Some(registry.bind::<zwp_input_method_v1::ZwpInputMethodV1, _, _>(name, 1, qh, ()));
                }
                "zwp_input_panel_v1" => {
                    state.input_panel =
                        Some(registry.bind::<zwp_input_panel_v1::ZwpInputPanelV1, _, _>(name, 1, qh, ()));
                }
                _ => {}
            }
            state.ensure_surface(qh);
        }
    }
}

impl Dispatch<wl_compositor::WlCompositor, ()> for WlState {
    fn event(_: &mut Self, _: &wl_compositor::WlCompositor, _: wl_compositor::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<wl_shm::WlShm, ()> for WlState {
    fn event(_: &mut Self, _: &wl_shm::WlShm, _: wl_shm::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<wl_shm_pool::WlShmPool, ()> for WlState {
    fn event(_: &mut Self, _: &wl_shm_pool::WlShmPool, _: wl_shm_pool::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<wl_buffer::WlBuffer, ()> for WlState {
    fn event(_: &mut Self, _: &wl_buffer::WlBuffer, _: wl_buffer::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<wl_surface::WlSurface, ()> for WlState {
    fn event(_: &mut Self, _: &wl_surface::WlSurface, _: wl_surface::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<zwp_input_panel_v1::ZwpInputPanelV1, ()> for WlState {
    fn event(_: &mut Self, _: &zwp_input_panel_v1::ZwpInputPanelV1, _: zwp_input_panel_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<zwp_input_panel_surface_v1::ZwpInputPanelSurfaceV1, ()> for WlState {
    fn event(_: &mut Self, _: &zwp_input_panel_surface_v1::ZwpInputPanelSurfaceV1, _: zwp_input_panel_surface_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<wl_output::WlOutput, ()> for WlState {
    fn event(
        state: &mut Self,
        _: &wl_output::WlOutput,
        event: wl_output::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_output::Event::Mode { width, flags, .. } => {
                if let WEnum::Value(f) = flags {
                    if f.contains(wl_output::Mode::Current) && width > 0 {
                        state.output_width = width as u32;
                        state.sync_slint_size();
                        state.ensure_surface(qh);
                        if state.visible {
                            state.dirty_visibility = true;
                        }
                        im_log(&format!("wl_output mode width={width}"));
                    }
                }
            }
            wl_output::Event::Scale { factor } => {
                if factor > 0 {
                    state.output_scale = factor;
                    if let Some(surface) = &state.surface {
                        surface.set_buffer_scale(factor);
                    }
                    state.sync_slint_size();
                    state.ensure_surface(qh);
                    if state.visible {
                        state.dirty_visibility = true;
                    }
                    im_log(&format!("wl_output scale={factor}"));
                }
            }
            wl_output::Event::Done => {
                state.ensure_surface(qh);
                if state.visible {
                    state.dirty_visibility = true;
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for WlState {
    fn event(
        state: &mut Self,
        seat: &wl_seat::WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(caps) } = event {
            if caps.contains(wl_seat::Capability::Pointer) && state.pointer.is_none() {
                state.pointer = Some(seat.get_pointer(qh, ()));
            }
            if caps.contains(wl_seat::Capability::Touch) && state.touch.is_none() {
                state.touch = Some(seat.get_touch(qh, ()));
            }
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for WlState {
    fn event(
        state: &mut Self,
        _: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_pointer::Event::Enter { surface_x, surface_y, .. }
            | wl_pointer::Event::Motion { surface_x, surface_y, .. } => {
                state.pointer_pos = (surface_x as f32, surface_y as f32);
                state.pending_events.push(WindowEvent::PointerMoved {
                    position: LogicalPosition::new(state.pointer_pos.0, state.pointer_pos.1),
                });
            }
            wl_pointer::Event::Leave { .. } => {
                state.pending_events.push(WindowEvent::PointerExited);
            }
            wl_pointer::Event::Button { button, state: btn_state, .. } if button == BTN_LEFT => {
                let position = LogicalPosition::new(state.pointer_pos.0, state.pointer_pos.1);
                match btn_state {
                    WEnum::Value(wl_pointer::ButtonState::Pressed) => {
                        state.pending_events.push(WindowEvent::PointerPressed {
                            position,
                            button: PointerEventButton::Left,
                        });
                    }
                    WEnum::Value(wl_pointer::ButtonState::Released) => {
                        state.pending_events.push(WindowEvent::PointerReleased {
                            position,
                            button: PointerEventButton::Left,
                        });
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_touch::WlTouch, ()> for WlState {
    fn event(
        state: &mut Self,
        _: &wl_touch::WlTouch,
        event: wl_touch::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_touch::Event::Down { id, x, y, .. } => {
                let pos = (x as f32, y as f32);
                state.touches.insert(id, pos);
                if state.active_touch.is_none() {
                    state.active_touch = Some(id);
                    let position = LogicalPosition::new(pos.0, pos.1);
                    state.pending_events.push(WindowEvent::PointerMoved { position });
                    state.pending_events.push(WindowEvent::PointerPressed {
                        position,
                        button: PointerEventButton::Left,
                    });
                }
            }
            wl_touch::Event::Motion { id, x, y, .. } => {
                let pos = (x as f32, y as f32);
                state.touches.insert(id, pos);
                if state.active_touch == Some(id) {
                    state.pending_events.push(WindowEvent::PointerMoved {
                        position: LogicalPosition::new(pos.0, pos.1),
                    });
                }
            }
            wl_touch::Event::Up { id, .. } => {
                let pos = state.touches.remove(&id).unwrap_or((0.0, 0.0));
                if state.active_touch == Some(id) {
                    state.active_touch = None;
                    state.pending_events.push(WindowEvent::PointerReleased {
                        position: LogicalPosition::new(pos.0, pos.1),
                        button: PointerEventButton::Left,
                    });
                    state.pending_events.push(WindowEvent::PointerExited);
                }
            }
            wl_touch::Event::Cancel => {
                state.touches.clear();
                state.active_touch = None;
                state.pending_events.push(WindowEvent::PointerExited);
            }
            _ => {}
        }
    }
}

impl Dispatch<zwp_input_method_v1::ZwpInputMethodV1, ()> for WlState {
    fn event(
        state: &mut Self,
        _: &zwp_input_method_v1::ZwpInputMethodV1,
        event: zwp_input_method_v1::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        match event {
            zwp_input_method_v1::Event::Activate { id } => {
                if let Some(old) = state.context.take() {
                    old.destroy();
                }
                state.context = Some(id);
                state.serial = 0;
                let was_visible = state.visible;
                state.anim_gen = state.anim_gen.wrapping_add(1);
                let gen = state.anim_gen;
                state.visible = true;
                state.hiding_until = None;
                state.start_hide_anim = false;
                if !was_visible {
                    state.start_closed_frame = true;
                    state.open_at = Some((gen, Instant::now() + Duration::from_millis(75)));
                } else {
                    state.start_closed_frame = false;
                    state.open_at = Some((gen, Instant::now()));
                }
                state.refresh_config = true;
                state.ensure_surface(qh);
                state.dirty_visibility = true;
                im_log(&format!(
                    "Activate: panel_configured={} has_output={} output={}x@{}x",
                    state.panel_configured,
                    state.output.is_some(),
                    state.output_width,
                    state.output_scale
                ));
            }
            zwp_input_method_v1::Event::Deactivate { context } => {
                im_log("Deactivate");
                if state.context.as_ref().map(|c| c.id()) == Some(context.id()) {
                    state.context = None;
                }
                context.destroy();
                state.begin_hide();
            }
            _ => {}
        }
    }

    wayland_client::event_created_child!(WlState, zwp_input_method_v1::ZwpInputMethodV1, [
        0 => (zwp_input_method_context_v1::ZwpInputMethodContextV1, ()),
    ]);
}

impl Dispatch<zwp_input_method_context_v1::ZwpInputMethodContextV1, ()> for WlState {
    fn event(
        state: &mut Self,
        _: &zwp_input_method_context_v1::ZwpInputMethodContextV1,
        event: zwp_input_method_context_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwp_input_method_context_v1::Event::CommitState { serial } = event {
            state.serial = serial;
        }
    }
}

/// Runs the keyboard as a Wayland `zwp_input_method_v1` + `zwp_input_panel_v1`
/// client connected to `WAYLAND_SOCKET` (passed by `kwin_wayland --inputmethod`).
pub fn run_wayland_input_method() -> Result<(), Box<dyn std::error::Error>> {
    match run_wayland_input_method_inner() {
        Ok(()) => {
            im_log("exited cleanly");
            Ok(())
        }
        Err(err) => {
            im_log(&format!("error: {err}"));
            Err(err)
        }
    }
}

fn run_wayland_input_method_inner() -> Result<(), Box<dyn std::error::Error>> {
    let raw_fd: i32 = env::var("WAYLAND_SOCKET")?.parse()?;
    im_log(&format!("starting on WAYLAND_SOCKET={raw_fd}"));
    // Consume WAYLAND_SOCKET so nothing else inherits it.
    env::remove_var("WAYLAND_SOCKET");
    let stream = unsafe { UnixStream::from_raw_fd(raw_fd) };
    let conn = Connection::from_socket(stream)?;
    let mut event_queue: EventQueue<WlState> = conn.new_event_queue();
    let qh = event_queue.handle();

    let slint_window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    let shared = Arc::new(ProxyShared::default());
    let start = Instant::now();
    slint::platform::set_platform(Box::new(ImPlatform {
        window: slint_window.clone(),
        shared: shared.clone(),
        start,
    }))?;

    let state = Rc::new(RefCell::new(WlState::new(slint_window.clone())));
    let display = conn.display();
    let _registry = display.get_registry(&qh, ());

    {
        let mut s = state.borrow_mut();
        event_queue.roundtrip(&mut *s)?;
        s.ensure_surface(&qh);
        s.sync_slint_size();
        im_log(&format!(
            "roundtrip done: compositor={} shm={} seat={} output={} im={} panel={}",
            s.compositor.is_some(),
            s.shm.is_some(),
            s.seat.is_some(),
            s.output.is_some(),
            s.input_method.is_some(),
            s.input_panel.is_some(),
        ));
    }

    let ui = keyboard_ui::Main::new()?;
    ui.set_show_gesture_pill(false);
    ui.set_panel_open(false);
    let last_default_lang = std::cell::Cell::new(None);
    {
        let cfg = crate::apply_keyboard_config(&ui, &last_default_lang);
        let mut s = state.borrow_mut();
        s.logical_height = cfg.window_height_px().round() as u32;
        s.haptics_enabled = cfg.haptics_enabled;
        s.sound_enabled = cfg.sound_enabled;
        s.refresh_config = false;
        s.sync_slint_size();
    }

    {
        let state = state.clone();
        let conn = conn.clone();
        ui.on_key_pressed(move |key| {
            let s = state.borrow();
            plasma_mobile::appconfig::trigger_key_feedback(s.haptics_enabled, s.sound_enabled);
            let Some(ctx) = &s.context else { return };
            let serial = s.serial;
            let time = start.elapsed().as_millis() as u32;
            match key.as_str() {
                "lang" => {}
                "backspace" => {
                    ctx.keysym(serial, time, XKB_KEY_BACKSPACE, 1, 0);
                    ctx.keysym(serial, time + 1, XKB_KEY_BACKSPACE, 0, 0);
                }
                "enter" => {
                    ctx.keysym(serial, time, XKB_KEY_RETURN, 1, 0);
                    ctx.keysym(serial, time + 1, XKB_KEY_RETURN, 0, 0);
                }
                "space" => {
                    ctx.commit_string(serial, " ".to_string());
                }
                text => {
                    ctx.commit_string(serial, text.to_string());
                }
            }
            let _ = conn.flush();
        });
    }
    {
        let state = state.clone();
        ui.on_hide_requested(move || {
            state.borrow_mut().begin_hide();
        });
    }
    ui.on_open_settings(|| {
        crate::open_keyboard_settings();
    });

    let mut shm_slot: Option<ShmSlot> = None;
    let mut pixel_buf: Vec<PremultipliedRgbaColor> = Vec::new();
    let wl_fd = conn.as_fd().as_raw_fd();
    let mut last_theme_check = Instant::now();
    let mut last_theme_stamp = plasma_mobile::theme::theme_stamp();

    loop {
        if shared.quit.load(Ordering::SeqCst) {
            break;
        }

        // Flush pending Wayland requests and poll Wayland socket with a short timeout
        // matching Slint's next animation/timer deadline.
        let _ = conn.flush();
        let timeout_ms = slint::platform::duration_until_next_timer_update()
            .map(|d| d.as_millis().min(16) as i32)
            .unwrap_or(16);

        if let Some(guard) = conn.prepare_read() {
            let mut pfd = libc::pollfd {
                fd: wl_fd,
                events: libc::POLLIN,
                revents: 0,
            };
            let ret = unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
            if ret > 0 && (pfd.revents & libc::POLLIN) != 0 {
                if guard.read().is_err() {
                    break;
                }
            } else {
                drop(guard);
            }
        }

        // Dispatch Wayland events.
        let events_to_slint = {
            let mut s = state.borrow_mut();
            if event_queue.dispatch_pending(&mut *s).is_err() {
                break;
            }
            std::mem::take(&mut s.pending_events)
        };
        for ev in events_to_slint {
            slint_window.dispatch_event(ev);
        }

        // Drive smooth bottom-to-top open and top-to-bottom close animations.
        let (do_refresh_cfg, do_close_frame, do_open, do_hide_anim, do_finish_hide) = {
            let mut s = state.borrow_mut();
            let now = Instant::now();
            let refresh_cfg = std::mem::take(&mut s.refresh_config);
            let close_frame = std::mem::take(&mut s.start_closed_frame);
            let open = !close_frame
                && s.open_at
                    .is_some_and(|(gen, t)| gen == s.anim_gen && now >= t);
            if open {
                s.open_at = None;
            }
            let hide_anim = std::mem::take(&mut s.start_hide_anim);
            let finish_hide = s
                .hiding_until
                .is_some_and(|(gen, deadline)| gen == s.anim_gen && now >= deadline);
            if finish_hide {
                s.hiding_until = None;
            }
            (refresh_cfg, close_frame, open, hide_anim, finish_hide)
        };
        if do_refresh_cfg {
            let cfg = crate::apply_keyboard_config(&ui, &last_default_lang);
            last_theme_stamp = plasma_mobile::theme::theme_stamp();
            let wanted_h = cfg.window_height_px().round() as u32;
            let mut s = state.borrow_mut();
            s.haptics_enabled = cfg.haptics_enabled;
            s.sound_enabled = cfg.sound_enabled;
            if s.logical_height != wanted_h {
                s.logical_height = wanted_h;
                s.sync_slint_size();
            }
        } else if last_theme_check.elapsed() >= Duration::from_millis(1500) {
            last_theme_check = Instant::now();
            let now_stamp = plasma_mobile::theme::theme_stamp();
            if now_stamp != last_theme_stamp {
                last_theme_stamp = now_stamp;
                crate::apply_keyboard_theme(&ui);
                slint_window.request_redraw();
            }
        }
        if do_close_frame {
            ui.set_panel_open(false);
            slint_window.request_redraw();
        } else if do_open {
            ui.set_panel_open(true);
            slint_window.request_redraw();
        }
        if do_hide_anim {
            ui.set_lang_picker_visible(false);
            ui.set_panel_open(false);
            slint_window.request_redraw();
        }
        if do_finish_hide {
            state.borrow_mut().hide_surface();
            let _ = conn.flush();
        }

        // Run Slint timers, animations, and cross-thread jobs.
        slint::platform::update_timers_and_animations();
        let jobs: Vec<Job> = std::mem::take(&mut *shared.queue.lock().unwrap());
        for job in jobs {
            job();
        }

        // Render and commit to wl_surface whenever visible and dirty.
        let mut s = state.borrow_mut();
        if s.visible {
            s.ensure_surface(&qh);
            let force = s.dirty_visibility;
            s.dirty_visibility = false;
            if force {
                slint_window.request_redraw();
            }
            let (lw, lh) = s.logical_size();
            let scale = s.output_scale.max(1) as u32;
            let pw = lw * scale;
            let ph = lh * scale;

            let need_realloc = shm_slot
                .as_ref()
                .map(|slot| slot.width != pw || slot.height != ph)
                .unwrap_or(true);
            if need_realloc {
                if let Some(shm) = &s.shm {
                    shm_slot = ShmSlot::create(shm, &qh, pw, ph);
                    pixel_buf.resize((pw * ph) as usize, PremultipliedRgbaColor::default());
                    slint_window.request_redraw();
                }
            }

            let drew = slint_window.draw_if_needed(|renderer| {
                if pixel_buf.len() == (pw * ph) as usize {
                    pixel_buf.fill(PremultipliedRgbaColor::default());
                    renderer.render(&mut pixel_buf, pw as usize);
                }
            });

            if drew || force {
                if let (Some(slot), Some(surface)) = (shm_slot.as_mut(), &s.surface) {
                    slot.copy_from_slint(&pixel_buf);
                    surface.set_buffer_scale(scale as i32);
                    surface.attach(Some(&slot.buffer), 0, 0);
                    surface.damage_buffer(0, 0, pw as i32, ph as i32);
                    surface.commit();
                }
            }
        }
    }

    Ok(())
}
