// DEPS: zbus = "4"
// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2025 Sebastian Kügler <sebas@kde.org>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};

pub const KSCREEN_OSD_SERVICE: &str = "org.kde.kscreen.osdService";
pub const KSCREEN_OSD_PATH: &str = "/org/kde/kscreen/osdService";
pub const KSCREEN_OSD_INTERFACE: &str = "org.kde.kscreen.osdService";
pub const KSCREEN_OSD_METHOD: &str = "showActionSelector";

type NotifyCallback = Box<dyn FnMut() + 'static>;
type SendNotifyCallback = Box<dyn FnMut() + Send + 'static>;
type GetConfigCallback = Box<dyn FnMut() + 'static>;
type OsdInvokeCallback = Box<dyn Fn(&str, &str, &str, &str) + Send + Sync + 'static>;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct KScreenOutput {
    pub id: i32,
    pub name: String,
    pub enabled: bool,
}

impl KScreenOutput {
    pub fn new(id: i32, name: impl Into<String>, enabled: bool) -> Self {
        Self {
            id,
            name: name.into(),
            enabled,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct KScreenConfig {
    outputs: Vec<KScreenOutput>,
}

impl KScreenConfig {
    pub fn new(outputs: Vec<KScreenOutput>) -> Self {
        Self { outputs }
    }

    pub fn outputs(&self) -> &[KScreenOutput] {
        &self.outputs
    }

    pub fn set_outputs(&mut self, outputs: Vec<KScreenOutput>) {
        self.outputs = outputs;
    }

    pub fn output_count(&self) -> usize {
        self.outputs.len()
    }
}

pub struct ConfigMonitor {
    configs: Vec<Arc<Mutex<KScreenConfig>>>,
    configuration_changed_handlers: Vec<SendNotifyCallback>,
}

impl fmt::Debug for ConfigMonitor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConfigMonitor")
            .field("configs_len", &self.configs.len())
            .field(
                "configuration_changed_handlers_len",
                &self.configuration_changed_handlers.len(),
            )
            .finish()
    }
}

impl Default for ConfigMonitor {
    fn default() -> Self {
        Self::new()
    }
}

impl ConfigMonitor {
    pub fn new() -> Self {
        Self {
            configs: Vec::new(),
            configuration_changed_handlers: Vec::new(),
        }
    }

    pub fn instance() -> &'static Mutex<ConfigMonitor> {
        static INSTANCE: OnceLock<Mutex<ConfigMonitor>> = OnceLock::new();
        INSTANCE.get_or_init(|| Mutex::new(ConfigMonitor::new()))
    }

    pub fn add_config(&mut self, config: Arc<Mutex<KScreenConfig>>) {
        if !self
            .configs
            .iter()
            .any(|existing| Arc::ptr_eq(existing, &config))
        {
            self.configs.push(config);
        }
    }

    pub fn configs(&self) -> &[Arc<Mutex<KScreenConfig>>] {
        &self.configs
    }

    pub fn on_configuration_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + Send + 'static,
    {
        self.configuration_changed_handlers.push(Box::new(handler));
    }

    pub fn emit_configuration_changed(&mut self) {
        for handler in &mut self.configuration_changed_handlers {
            handler();
        }
    }
}

pub struct KScreenOSDUtil {
    config: Option<Arc<Mutex<KScreenConfig>>>,
    outputs: i32,
    outputs_changed_handlers: Vec<NotifyCallback>,
    config_changed_pending: Arc<AtomicBool>,
    pending_config_rx: mpsc::Receiver<Option<Arc<Mutex<KScreenConfig>>>>,
    pending_config_tx: mpsc::Sender<Option<Arc<Mutex<KScreenConfig>>>>,
    get_config_requester: Option<GetConfigCallback>,
    osd_invoker: Option<OsdInvokeCallback>,
    pending_get_config_requests: usize,
}

impl fmt::Debug for KScreenOSDUtil {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KScreenOSDUtil")
            .field("has_config", &self.config.is_some())
            .field("outputs", &self.outputs)
            .field(
                "outputs_changed_handlers_len",
                &self.outputs_changed_handlers.len(),
            )
            .field(
                "pending_get_config_requests",
                &self.pending_get_config_requests,
            )
            .finish()
    }
}

impl Default for KScreenOSDUtil {
    fn default() -> Self {
        Self::new()
    }
}

impl KScreenOSDUtil {
    pub fn new() -> Self {
        let config_changed_pending = Arc::new(AtomicBool::new(false));
        let pending_for_monitor = Arc::clone(&config_changed_pending);

        if let Ok(mut monitor) = ConfigMonitor::instance().lock() {
            monitor.on_configuration_changed(move || {
                pending_for_monitor.store(true, Ordering::SeqCst);
            });
        }

        let (pending_config_tx, pending_config_rx) = mpsc::channel();

        Self {
            config: None,
            outputs: 0,
            outputs_changed_handlers: Vec::new(),
            config_changed_pending,
            pending_config_rx,
            pending_config_tx,
            get_config_requester: None,
            osd_invoker: None,
            pending_get_config_requests: 0,
        }
    }

    pub fn set_get_config_requester<F>(&mut self, requester: F)
    where
        F: FnMut() + 'static,
    {
        self.get_config_requester = Some(Box::new(requester));
    }

    pub fn set_osd_invoker<F>(&mut self, invoker: F)
    where
        F: Fn(&str, &str, &str, &str) + Send + Sync + 'static,
    {
        self.osd_invoker = Some(Box::new(invoker));
    }

    pub fn config_sender(&self) -> mpsc::Sender<Option<Arc<Mutex<KScreenConfig>>>> {
        self.pending_config_tx.clone()
    }

    pub fn pending_get_config_requests(&self) -> usize {
        self.pending_get_config_requests
    }

    pub fn show_kscreen_osd(&self) {
        if let Some(invoker) = &self.osd_invoker {
            invoker(
                KSCREEN_OSD_SERVICE,
                KSCREEN_OSD_PATH,
                KSCREEN_OSD_INTERFACE,
                KSCREEN_OSD_METHOD,
            );
            return;
        }

        // This is equivalent to this call from the command line:
        // busctl --user call org.kde.kscreen.osdService /org/kde/kscreen/osdService org.kde.kscreen.osdService showActionSelector
        std::thread::spawn(|| {
            if let Ok(connection) = zbus::blocking::Connection::session() {
                let _ = connection.call_method(
                    Some(KSCREEN_OSD_SERVICE),
                    KSCREEN_OSD_PATH,
                    Some(KSCREEN_OSD_INTERFACE),
                    KSCREEN_OSD_METHOD,
                    &(),
                );
            }
        });
    }

    pub fn outputs(&self) -> i32 {
        self.outputs
    }

    pub fn set_outputs(&mut self, outputs: i32) {
        if outputs != self.outputs {
            self.outputs = outputs;
            for handler in &mut self.outputs_changed_handlers {
                handler();
            }
        }
    }

    pub fn on_outputs_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.outputs_changed_handlers.push(Box::new(handler));
    }

    pub fn handle_configuration_changed(&mut self) {
        let Some(config) = &self.config else {
            return;
        };
        let output_count = config
            .lock()
            .map(|cfg| cfg.outputs().len() as i32)
            .unwrap_or(0);
        self.set_outputs(output_count);
    }

    pub fn handle_get_config_finished(&mut self, config: Option<Arc<Mutex<KScreenConfig>>>) {
        let Some(cfg) = config else {
            eprintln!("kscreenosdutil: Unable to obtain kscreen config, attempting again");
            self.retrieve_kscreen();
            return;
        };

        let output_count = cfg
            .lock()
            .map(|guard| guard.outputs().len() as i32)
            .unwrap_or(0);

        if let Ok(mut monitor) = ConfigMonitor::instance().lock() {
            monitor.add_config(Arc::clone(&cfg));
        }

        self.config = Some(cfg);
        self.set_outputs(output_count);
    }

    pub fn process_pending_events(&mut self) {
        while let Ok(config) = self.pending_config_rx.try_recv() {
            self.handle_get_config_finished(config);
        }

        if self.config_changed_pending.swap(false, Ordering::SeqCst) {
            self.handle_configuration_changed();
        }
    }

    fn retrieve_kscreen(&mut self) {
        self.pending_get_config_requests += 1;
        if let Some(requester) = &mut self.get_config_requester {
            requester();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    #[test]
    fn outputs_property_emits_only_on_change() {
        let mut util = KScreenOSDUtil::new();
        assert_eq!(util.outputs(), 0);

        let changes = Rc::new(Cell::new(0));
        let changes_clone = Rc::clone(&changes);
        util.on_outputs_changed(move || {
            changes_clone.set(changes_clone.get() + 1);
        });

        util.set_outputs(0);
        assert_eq!(changes.get(), 0);

        util.set_outputs(2);
        assert_eq!(util.outputs(), 2);
        assert_eq!(changes.get(), 1);

        util.set_outputs(2);
        assert_eq!(changes.get(), 1);
    }

    #[test]
    fn config_finished_updates_outputs_and_retries_on_none() {
        let mut util = KScreenOSDUtil::new();
        let retries = Rc::new(Cell::new(0));
        let retries_clone = Rc::clone(&retries);
        util.set_get_config_requester(move || {
            retries_clone.set(retries_clone.get() + 1);
        });

        util.handle_get_config_finished(None);
        assert_eq!(retries.get(), 1);
        assert_eq!(util.pending_get_config_requests(), 1);
        assert_eq!(util.outputs(), 0);

        let cfg = Arc::new(Mutex::new(KScreenConfig::new(vec![
            KScreenOutput::new(1, "DSI-1", true),
            KScreenOutput::new(2, "HDMI-A-1", true),
        ])));
        util.handle_get_config_finished(Some(Arc::clone(&cfg)));
        assert_eq!(util.outputs(), 2);

        cfg.lock()
            .unwrap()
            .set_outputs(vec![KScreenOutput::new(1, "DSI-1", true)]);
        if let Ok(mut monitor) = ConfigMonitor::instance().lock() {
            monitor.emit_configuration_changed();
        }
        util.process_pending_events();
        assert_eq!(util.outputs(), 1);
    }

    #[test]
    fn show_kscreen_osd_uses_expected_dbus_target() {
        let mut util = KScreenOSDUtil::new();
        let captured = Arc::new(Mutex::new(None));
        let captured_clone = Arc::clone(&captured);

        util.set_osd_invoker(move |service, path, interface, method| {
            *captured_clone.lock().unwrap() = Some((
                service.to_string(),
                path.to_string(),
                interface.to_string(),
                method.to_string(),
            ));
        });

        util.show_kscreen_osd();
        assert_eq!(
            *captured.lock().unwrap(),
            Some((
                "org.kde.kscreen.osdService".to_string(),
                "/org/kde/kscreen/osdService".to_string(),
                "org.kde.kscreen.osdService".to_string(),
                "showActionSelector".to_string(),
            ))
        );
    }
}
