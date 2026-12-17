// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2024 Luis Büchi <luis.buechi@server23.cc>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

/// KWin's ElectricBorder value, kept as its source integer representation.
pub type ElectricBorder = i32;
/// Identifier for an effect instance used by the fullscreen-effect guard.
pub type EffectId = u64;
/// Identifier for the action registered with KWin.
pub type ActionId = u64;

static NEXT_ACTION_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PointF {
    pub x: f64,
    pub y: f64,
}

impl PointF {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}

/// KWin operations required by the touch-border effect.
///
/// `is_top_or_bottom_border` must use KWin's ElectricBorder values to identify
/// `ElectricTop` and `ElectricBottom`; those values are intentionally not
/// duplicated here.
pub trait EffectTouchBorderBackend {
    fn has_active_full_screen_effect(&self) -> bool;
    fn active_full_screen_effect(&self) -> Option<EffectId>;
    fn is_top_or_bottom_border(&self, border: ElectricBorder) -> bool;

    fn register_realtime_touch_border(
        &mut self,
        border: ElectricBorder,
        action: ActionId,
        callback: Box<dyn FnMut(ElectricBorder, PointF)>,
    );

    fn unregister_touch_border(&mut self, border: ElectricBorder, action: ActionId);
}

/// State associated with the effect's activation action.
pub struct EffectTouchBorderState {
    parent: EffectId,
    activate_action: ActionId,
    in_progress: bool,
    in_progress_changed_handlers: Vec<Box<dyn FnMut()>>,
}

impl EffectTouchBorderState {
    pub fn new(parent: EffectId) -> Self {
        Self {
            parent,
            activate_action: NEXT_ACTION_ID.fetch_add(1, Ordering::Relaxed),
            in_progress: false,
            in_progress_changed_handlers: Vec::new(),
        }
    }

    pub fn in_progress(&self) -> bool {
        self.in_progress
    }

    pub fn activate_action(&self) -> ActionId {
        self.activate_action
    }

    pub fn on_in_progress_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.in_progress_changed_handlers.push(Box::new(handler));
    }

    /// Mirrors the source guard: an active fullscreen effect permits changes
    /// only when it is this state's parent effect.
    pub fn set_in_progress<B: EffectTouchBorderBackend>(&mut self, in_progress: bool, effects: &B) {
        if !effects.has_active_full_screen_effect()
            || effects.active_full_screen_effect() == Some(self.parent)
        {
            if self.in_progress != in_progress {
                self.in_progress = in_progress;
                for handler in &mut self.in_progress_changed_handlers {
                    handler();
                }
            }
        }
    }

    /// Mirrors the QAction handler: triggering it ends an active gesture.
    pub fn trigger_activate_action<B: EffectTouchBorderBackend>(&mut self, effects: &B) {
        if self.in_progress {
            self.set_in_progress(false, effects);
        }
    }
}

/// Registers realtime touch-border callbacks and unregisters them on drop.
pub struct EffectTouchBorder<B: EffectTouchBorderBackend + 'static> {
    state: Rc<RefCell<EffectTouchBorderState>>,
    effects: Rc<RefCell<B>>,
    touch_border_activate: Vec<ElectricBorder>,
    touch_position_changed_handlers: Rc<RefCell<Vec<Box<dyn FnMut(f64, f64)>>>>,
}

impl<B: EffectTouchBorderBackend + 'static> EffectTouchBorder<B> {
    pub fn new(state: Rc<RefCell<EffectTouchBorderState>>, effects: Rc<RefCell<B>>) -> Self {
        Self {
            state,
            effects,
            touch_border_activate: Vec::new(),
            touch_position_changed_handlers: Rc::new(RefCell::new(Vec::new())),
        }
    }

    pub fn on_touch_position_changed<F>(&mut self, handler: F)
    where
        F: FnMut(f64, f64) + 'static,
    {
        self.touch_position_changed_handlers
            .borrow_mut()
            .push(Box::new(handler));
    }

    pub fn set_borders(&mut self, borders: &[ElectricBorder]) {
        self.unregister_borders();
        self.touch_border_activate.clear();

        for &border in borders {
            self.touch_border_activate.push(border);

            let state = Rc::clone(&self.state);
            let effects = Rc::clone(&self.effects);
            let handlers = Rc::clone(&self.touch_position_changed_handlers);
            let action = self.state.borrow().activate_action();

            self.effects.borrow_mut().register_realtime_touch_border(
                border,
                action,
                Box::new(move |callback_border, delta_progress| {
                    {
                        let mut state = state.borrow_mut();
                        let effects = effects.borrow();
                        state.set_in_progress(true, &*effects);
                    }

                    let is_top_or_bottom =
                        effects.borrow().is_top_or_bottom_border(callback_border);
                    let (primary_position, orthogonal_position) = if is_top_or_bottom {
                        (delta_progress.y, delta_progress.x)
                    } else {
                        (delta_progress.x, delta_progress.y)
                    };

                    for handler in handlers.borrow_mut().iter_mut() {
                        handler(primary_position, orthogonal_position);
                    }
                }),
            );
        }
    }

    fn unregister_borders(&mut self) {
        let action = self.state.borrow().activate_action();
        let mut effects = self.effects.borrow_mut();
        for &border in &self.touch_border_activate {
            effects.unregister_touch_border(border, action);
        }
    }
}

impl<B: EffectTouchBorderBackend> Drop for EffectTouchBorder<B> {
    fn drop(&mut self) {
        self.unregister_borders();
    }
}
