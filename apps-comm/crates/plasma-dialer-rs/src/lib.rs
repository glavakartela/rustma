// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

use rustma_common::icons::load_icon;
use rustma_common::modem::{dial_voice_call, hangup_voice_call, has_voice_modem, send_dtmf, DialOutcome};
use rustma_common::snapshot;
use rustma_common::store::{
    avatar_color_for, find_contact_by_phone, format_duration, format_phone_display,
    format_timestamp_short, initials_for, launch_sibling_app, load_call_history, load_contacts,
    match_t9_contact, now_unix, save_call_history, CallDirection, CallEntry, Contact,
};
use slint::{ModelRc, SharedString, Timer, TimerMode, VecModel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

fn lock_or_recover<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

slint::include_modules!();

struct DialerState {
    dialed: String,
    contacts: Vec<Contact>,
    history: Vec<CallEntry>,
    active_call_number: String,
    active_call_path: Arc<Mutex<String>>,
    active_call_secs: u32,
    active_call_running: bool,
    dtmf_log: String,
}

impl DialerState {
    fn new() -> Self {
        Self {
            dialed: String::new(),
            contacts: load_contacts(),
            history: load_call_history(),
            active_call_number: String::new(),
            active_call_path: Arc::new(Mutex::new(String::new())),
            active_call_secs: 0,
            active_call_running: false,
            dtmf_log: String::new(),
        }
    }

    fn sync_dialed(&self, ui: &MainWindow) {
        ui.set_dialed_number(SharedString::from(&self.dialed));
        ui.set_formatted_number(SharedString::from(format_phone_display(&self.dialed)));
        if let Some(c) = match_t9_contact(&self.contacts, &self.dialed) {
            ui.set_t9_has_match(true);
            ui.set_t9_name(SharedString::from(&c.name));
            ui.set_t9_phone(SharedString::from(&c.phone));
            ui.set_t9_initials(SharedString::from(c.initials()));
            ui.set_t9_color(c.avatar_color());
        } else {
            ui.set_t9_has_match(false);
        }
    }

    fn sync_history(&self, ui: &MainWindow) {
        let rows: Vec<CallLogRow> = self
            .history
            .iter()
            .map(|e| {
                let contact_name = if !e.contact_name.is_empty() {
                    e.contact_name.clone()
                } else {
                    find_contact_by_phone(&self.contacts, &e.number)
                        .map(|c| c.name.clone())
                        .unwrap_or_default()
                };
                let title = if contact_name.is_empty() {
                    format_phone_display(&e.number)
                } else {
                    contact_name.clone()
                };
                let dir = match e.direction {
                    CallDirection::Incoming => 0,
                    CallDirection::Outgoing => 1,
                    CallDirection::Missed => 2,
                };
                let dur = if e.direction == CallDirection::Missed {
                    "Missed".into()
                } else if e.duration_secs == 0 {
                    "00:00".into()
                } else {
                    format_duration(e.duration_secs)
                };
                CallLogRow {
                    id: SharedString::from(&e.id),
                    title: SharedString::from(&title),
                    number: SharedString::from(&e.number),
                    direction: dir,
                    time_label: SharedString::from(format_timestamp_short(e.timestamp)),
                    duration_label: SharedString::from(dur),
                    initials: SharedString::from(initials_for(&title)),
                    avatar_color: avatar_color_for(&title),
                }
            })
            .collect();
        ui.set_call_history(ModelRc::new(VecModel::from(rows)));
    }

    fn sync_contacts(&self, ui: &MainWindow, query: &str) {
        let q = query.trim().to_lowercase();
        let rows: Vec<DialerContactRow> = self
            .contacts
            .iter()
            .filter(|c| {
                q.is_empty()
                    || c.name.to_lowercase().contains(&q)
                    || c.phone.to_lowercase().contains(&q)
            })
            .map(|c| DialerContactRow {
                id: SharedString::from(&c.id),
                name: SharedString::from(&c.name),
                phone: SharedString::from(&c.phone),
                initials: SharedString::from(c.initials()),
                avatar_color: c.avatar_color(),
            })
            .collect();
        ui.set_contacts(ModelRc::new(VecModel::from(rows)));
    }

    fn open_call_screen(&mut self, ui: &MainWindow, num: &str, status: &str) {
        let peer_name = find_contact_by_phone(&self.contacts, num)
            .map(|c| c.name.clone())
            .unwrap_or_else(|| format_phone_display(num));

        self.active_call_number = num.to_string();
        self.active_call_secs = 0;
        self.active_call_running = true;
        self.dtmf_log.clear();

        ui.set_call_peer_name(SharedString::from(&peer_name));
        ui.set_call_peer_number(SharedString::from(format_phone_display(num)));
        ui.set_call_peer_initials(SharedString::from(initials_for(&peer_name)));
        ui.set_call_peer_color(avatar_color_for(&peer_name));
        ui.set_call_status(SharedString::from(status));
        ui.set_call_timer(SharedString::from("00:00"));
        ui.set_call_muted(false);
        ui.set_call_speaker(false);
        ui.set_call_held(false);
        ui.set_call_dtmf_open(false);
        ui.set_call_dtmf_digits(SharedString::from(""));
        ui.set_call_overlay_visible(true);
    }

    fn start_call(state_arc: &Arc<Mutex<Self>>, ui: &MainWindow, number: &str) {
        let num = number.trim().to_string();
        if num.is_empty() {
            return;
        }
        let path_slot = {
            let mut st = lock_or_recover(state_arc);
            st.contacts = load_contacts();
            lock_or_recover(&st.active_call_path).clear();
            st.active_call_path.clone()
        };

        ui.set_banner_visible(false);

        // Dial via real ModemManager1 D-Bus on background thread.
        // If no cellular modem is detected, show an honest Kirigami InlineMessage
        // instead of faking a pretend call.
        let weak = ui.as_weak();
        let num_bg = num.clone();
        let state_bg = state_arc.clone();
        std::thread::spawn(move || {
            let outcome = dial_voice_call(&num_bg);
            if let DialOutcome::ModemCall { ref call_path } = outcome {
                *lock_or_recover(&path_slot) = call_path.clone();
            }
            let _ = slint::invoke_from_event_loop(move || {
                let Some(ui) = weak.upgrade() else { return };
                match outcome {
                    DialOutcome::ModemCall { .. } => {
                        ui.set_has_modem(true);
                        lock_or_recover(&state_bg).open_call_screen(&ui, &num_bg, "Calling…");
                    }
                    DialOutcome::NoModem { reason } => {
                        ui.set_has_modem(false);
                        ui.set_banner_text(SharedString::from(reason));
                        ui.set_banner_visible(true);
                    }
                }
            });
        });
    }

    fn finish_call(&mut self, ui: &MainWindow) {
        if !self.active_call_running {
            ui.set_call_overlay_visible(false);
            return;
        }
        let call_path = std::mem::take(&mut *lock_or_recover(&self.active_call_path));
        if !call_path.is_empty() {
            std::thread::spawn(move || hangup_voice_call(&call_path));
        }

        let num = self.active_call_number.clone();
        let contact_name = find_contact_by_phone(&self.contacts, &num)
            .map(|c| c.name.clone())
            .unwrap_or_default();
        self.history.insert(
            0,
            CallEntry {
                id: format!("call-{}", now_unix()),
                number: num,
                contact_name,
                direction: CallDirection::Outgoing,
                timestamp: now_unix(),
                duration_secs: self.active_call_secs,
            },
        );
        self.history.truncate(200);
        let _ = save_call_history(&self.history);

        self.active_call_running = false;
        self.active_call_secs = 0;
        ui.set_call_overlay_visible(false);
        self.sync_history(ui);
    }
}

fn parse_cli(args: &[String]) -> (Option<String>, Option<String>) {
    let mut call_arg = None;
    let mut debug_page = std::env::var("RUSTMA_DEBUG_PAGE").ok();
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--call" => {
                if let Some(n) = args.get(i + 1) {
                    call_arg = Some(n.clone());
                    i += 1;
                }
            }
            "--debug-page" => {
                if let Some(p) = args.get(i + 1) {
                    debug_page = Some(p.to_lowercase());
                    i += 1;
                }
            }
            other if other.starts_with("tel:") => {
                call_arg = Some(other.trim_start_matches("tel:").to_string());
            }
            _ => {}
        }
        i += 1;
    }
    (call_arg, debug_page)
}

pub fn run_with_args(args: &[String]) -> i32 {
    match run_inner(args) {
        Ok(()) => 0,
        Err(err) => {
            eprintln!("plasma-dialer-rs: {err}");
            1
        }
    }
}

fn run_inner(args: &[String]) -> Result<(), slint::PlatformError> {
    snapshot::install_headless_if_requested();

    let ui = MainWindow::new()?;
    ui.set_icon_call_start(load_icon("call-start", 22));
    ui.set_icon_call_start_big(load_icon("call-start", 26));
    ui.set_icon_call_start_small(load_icon("call-start", 16));
    ui.set_icon_call_stop(load_icon("call-stop", 28));
    ui.set_icon_history(load_icon("clock", 22));
    ui.set_icon_contacts(load_icon("view-pim-contacts", 22));
    ui.set_icon_contacts_small(load_icon("view-pim-contacts", 16));
    ui.set_icon_contacts_large(load_icon("view-pim-contacts", 48));
    ui.set_icon_backspace(load_icon("edit-clear", 22));
    ui.set_icon_delete(load_icon("edit-delete", 16));
    ui.set_icon_clear_history(load_icon("edit-clear-history", 18));
    ui.set_icon_call_in(load_icon("call-incoming", 14));
    ui.set_icon_call_out(load_icon("call-outgoing", 14));
    ui.set_icon_call_out_large(load_icon("call-outgoing", 48));
    ui.set_icon_call_missed(load_icon("call-missed", 14));
    ui.set_icon_mute(load_icon("microphone-sensitivity-muted-symbolic", 22));
    ui.set_icon_mic(load_icon("microphone-sensitivity-high-symbolic", 22));
    ui.set_icon_keypad(load_icon("input-dialpad-symbolic", 22));
    ui.set_icon_speaker(load_icon("audio-speakers-symbolic", 22));
    ui.set_icon_hold(load_icon("media-playback-pause", 22));
    ui.set_icon_add_call(load_icon("list-add", 22));
    ui.set_icon_add_header(load_icon("list-add", 18));
    ui.set_icon_search(load_icon("edit-find", 16));
    ui.set_icon_warning(load_icon("dialog-warning", 18));

    let state = Arc::new(Mutex::new(DialerState::new()));

    // Check real ModemManager presence on background thread without blocking UI startup
    {
        let weak = ui.as_weak();
        std::thread::spawn(move || {
            let modem = has_voice_modem();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak.upgrade() {
                    ui.set_has_modem(modem);
                }
            });
        });
    }

    let (call_arg, debug_page) = parse_cli(args);
    let mut snapshot_tag = "dialer-dialpad".to_string();

    if let Some(num) = call_arg {
        lock_or_recover(&state).dialed = num.clone();
        DialerState::start_call(&state, &ui, &num);
        snapshot_tag = "dialer-dialpad".into();
    } else if let Some(page) = debug_page {
        let mut st = lock_or_recover(&state);
        match page.as_str() {
            "dialpad" => {
                ui.set_active_tab(0);
                snapshot_tag = "dialer-dialpad".into();
            }
            "no-modem" => {
                ui.set_active_tab(0);
                st.dialed = "+15550100".into();
                ui.set_banner_text(SharedString::from("No cellular modem detected"));
                ui.set_banner_visible(true);
                snapshot_tag = "dialer-no-modem".into();
            }
            "history" => {
                ui.set_active_tab(1);
                snapshot_tag = "dialer-history".into();
            }
            "contacts" => {
                ui.set_active_tab(2);
                snapshot_tag = "dialer-contacts".into();
            }
            "active-call" | "call" => {
                let preview_num = st
                    .contacts
                    .first()
                    .map(|c| c.phone.clone())
                    .unwrap_or_else(|| "+1 555 010 0199".into());
                st.open_call_screen(&ui, &preview_num, "Active");
                st.active_call_secs = 84;
                ui.set_call_timer(SharedString::from("01:24"));
                snapshot_tag = "dialer-active-call".into();
            }
            _ => {}
        }
    }

    {
        let st = lock_or_recover(&state);
        st.sync_dialed(&ui);
        st.sync_history(&ui);
        st.sync_contacts(&ui, "");
    }

    // 1-second timer for active call duration
    let call_timer = Timer::default();
    {
        let st = state.clone();
        let weak = ui.as_weak();
        call_timer.start(TimerMode::Repeated, Duration::from_secs(1), move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = lock_or_recover(&st);
            if st.active_call_running && !ui.get_call_held() {
                st.active_call_secs += 1;
                ui.set_call_timer(SharedString::from(format_duration(st.active_call_secs)));
            }
        });
    }

    // Dialpad callbacks
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_dial_append(move |ch| {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = lock_or_recover(&st);
            if st.dialed.len() < 24 {
                st.dialed.push_str(ch.as_str());
                st.sync_dialed(&ui);
            }
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_dial_backspace(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = lock_or_recover(&st);
            st.dialed.pop();
            st.sync_dialed(&ui);
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_dial_clear(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = lock_or_recover(&st);
            st.dialed.clear();
            st.sync_dialed(&ui);
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_place_call(move |num| {
            let Some(ui) = weak.upgrade() else { return };
            DialerState::start_call(&st, &ui, num.as_str());
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_hangup_call(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = lock_or_recover(&st);
            st.finish_call(&ui);
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_send_dtmf(move |d| {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = lock_or_recover(&st);
            st.dtmf_log.push_str(d.as_str());
            ui.set_call_dtmf_digits(SharedString::from(&st.dtmf_log));
            let path = lock_or_recover(&st.active_call_path).clone();
            let tone = d.to_string();
            if !path.is_empty() {
                std::thread::spawn(move || send_dtmf(&path, &tone));
            }
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_toggle_mute(move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_call_muted(!ui.get_call_muted());
            }
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_toggle_speaker(move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_call_speaker(!ui.get_call_speaker());
            }
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_toggle_hold(move || {
            if let Some(ui) = weak.upgrade() {
                let held = !ui.get_call_held();
                ui.set_call_held(held);
                ui.set_call_status(SharedString::from(if held { "On Hold" } else { "Active" }));
            }
        });
    }

    // History callbacks
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_delete_history_item(move |id| {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = lock_or_recover(&st);
            st.history.retain(|e| e.id != id.as_str());
            let _ = save_call_history(&st.history);
            st.sync_history(&ui);
        });
    }
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_clear_history(move || {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = lock_or_recover(&st);
            st.history.clear();
            let _ = save_call_history(&st.history);
            st.sync_history(&ui);
        });
    }

    // Contacts search & launch Phonebook
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_search_contacts(move |q| {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = lock_or_recover(&st);
            st.contacts = load_contacts();
            st.sync_contacts(&ui, q.as_str());
        });
    }
    ui.on_open_phonebook(|| {
        launch_sibling_app("rustma-phonebook", &[]);
    });

    snapshot::arm(&ui, &snapshot_tag);
    ui.run()
}
