// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2022 Devin Lin <devin@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use crate::components_mobileshellstate_startupfeedbackmodel::PlasmaWindow;
use crate::components_mobileshellstate_windowlistener::WindowListener as PlasmaWindowListener;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

#[derive(Default)]
struct State {
    windows: HashMap<String, Vec<PlasmaWindow>>,
    handlers: Vec<Box<dyn FnMut(String) + Send>>,
}

impl State {
    fn created(&mut self, window: PlasmaWindow) {
        let storage_id = format!("{}.desktop", window.app_id());
        if storage_id == ".desktop" || storage_id == "org.kde.plasmashell.desktop" {
            return;
        }
        self.windows
            .entry(storage_id.clone())
            .or_default()
            .push(window);
        self.changed(storage_id);
    }

    fn removed(&mut self, storage_id: String) {
        self.windows.remove(&storage_id);
        self.changed(storage_id);
    }

    fn changed(&mut self, storage_id: String) {
        for handler in &mut self.handlers {
            handler(storage_id.clone());
        }
    }
}

pub struct WindowListener {
    state: Arc<Mutex<State>>,
}

impl WindowListener {
    pub fn new() -> Self {
        let state = Arc::new(Mutex::new(State::default()));
        let created_state = Arc::clone(&state);
        let removed_state = Arc::clone(&state);

        if let Ok(mut listener) = PlasmaWindowListener::instance().lock() {
            listener.on_window_created_event(move |window| {
                if let Ok(mut state) = created_state.lock() {
                    state.created(window);
                }
            });
            listener.on_window_removed(move |storage_id| {
                if let Ok(mut state) = removed_state.lock() {
                    state.removed(storage_id);
                }
            });
        }

        Self { state }
    }

    pub fn instance() -> &'static Mutex<Self> {
        static INSTANCE: OnceLock<Mutex<WindowListener>> = OnceLock::new();
        INSTANCE.get_or_init(|| Mutex::new(Self::new()))
    }

    pub fn windows_from_storage_id(&self, storage_id: &str) -> Vec<PlasmaWindow> {
        self.state
            .lock()
            .ok()
            .and_then(|state| state.windows.get(storage_id).cloned())
            .unwrap_or_default()
    }

    pub fn window_created(&mut self, window: PlasmaWindow) {
        if let Ok(mut state) = self.state.lock() {
            state.created(window);
        }
    }

    pub fn on_window_changed<F>(&mut self, handler: F)
    where
        F: FnMut(String) + Send + 'static,
    {
        if let Ok(mut state) = self.state.lock() {
            state.handlers.push(Box::new(handler));
        }
    }
}
