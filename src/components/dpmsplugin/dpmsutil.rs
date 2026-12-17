// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2024 Devin Lin &lt;devin@kde.org&gt;
// SPDX-License-Identifier: GPL-2.0-or-later

//! Behavior-preserving Rust representation of the DPMS utility.
//!
//! The upstream class delegates hardware control and mode notifications to
//! `KScreen::Dpms`. A Rust KScreen DPMS binding/backend is not present in the
//! supplied output module map, so the platform adapter remains blocked; this
//! module preserves the utility's mode mapping and signal/callback behavior.

/// DPMS modes reported by the platform adapter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DpmsMode {
    On,
    Off,
    Standby,
    Suspend,
    Other,
}

/// Opaque identifier for a `QScreen *`, used by `RotationUtil`'s screen sets and
/// by the DPMS mode-changed callback. A backend chooses how screens are named.
pub type ScreenId = u64;

/// The upstream `QScreen*` signal argument represented by the adapter's screen
/// identifier. The actual screen type is selected by the backend.
pub trait DpmsBackend {
    type Screen;

    /// Request a mode change on the system DPMS service.
    fn switch_mode(&mut self, mode: DpmsMode);
}

/// Utility corresponding to the upstream `DPMSUtil` QObject.
pub struct DpmsUtil<B: DpmsBackend> {
    dpms: B,
    dpms_turned_on_handlers: Vec<Box<dyn FnMut(&B::Screen) + 'static>>,
    dpms_turned_off_handlers: Vec<Box<dyn FnMut(&B::Screen) + 'static>>,
}

impl<B: DpmsBackend> DpmsUtil<B> {
    pub fn new(dpms: B) -> Self {
        Self {
            dpms,
            dpms_turned_on_handlers: Vec::new(),
            dpms_turned_off_handlers: Vec::new(),
        }
    }

    pub fn on_dpms_turned_on<F>(&mut self, handler: F)
    where
        F: FnMut(&B::Screen) + 'static,
    {
        self.dpms_turned_on_handlers.push(Box::new(handler));
    }

    pub fn on_dpms_turned_off<F>(&mut self, handler: F)
    where
        F: FnMut(&B::Screen) + 'static,
    {
        self.dpms_turned_off_handlers.push(Box::new(handler));
    }

    /// Equivalent to the upstream `KScreen::Dpms::modeChanged` connection:
    /// only `On` emits the on signal; every other mode emits the off signal.
    pub fn mode_changed(&mut self, mode: DpmsMode, screen: &B::Screen) {
        let handlers = match mode {
            DpmsMode::On => &mut self.dpms_turned_on_handlers,
            DpmsMode::Off | DpmsMode::Standby | DpmsMode::Suspend | DpmsMode::Other => {
                &mut self.dpms_turned_off_handlers
            }
        };
        for handler in handlers {
            handler(screen);
        }
    }

    pub fn turn_dpms_on(&mut self) {
        self.dpms.switch_mode(DpmsMode::On);
    }

    pub fn turn_dpms_off(&mut self) {
        self.dpms.switch_mode(DpmsMode::Off);
    }

    pub fn backend(&self) -> &B {
        &self.dpms
    }

    pub fn backend_mut(&mut self) -> &mut B {
        &mut self.dpms
    }
}

// BLOCKED(port): the supplied project exposes no Rust binding/backend for
// KScreen::Dpms, so this module cannot instantiate the hardware DPMS service or
// receive its asynchronous modeChanged events. A platform adapter must
// implement DpmsBackend and forward those events to mode_changed().
