// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

use rustma_common::icons::load_icon;
use rustma_common::modem::{has_messaging_modem, send_sms, SmsOutcome};
use rustma_common::snapshot;
use rustma_common::store::{
    avatar_color_for, find_contact_by_phone, format_phone_display, format_time_hm,
    format_timestamp_short, initials_for, launch_sibling_app, load_contacts, load_messages,
    normalize_phone, now_unix, phones_match, save_messages, Contact, Message,
};
use slint::{ModelRc, SharedString, Timer, VecModel};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

slint::include_modules!();

struct SpacebarState {
    contacts: Vec<Contact>,
    messages: Vec<Message>,
    active_phone: String,
}

impl SpacebarState {
    fn new() -> Self {
        Self {
            contacts: load_contacts(),
            messages: load_messages(),
            active_phone: String::new(),
        }
    }

    fn display_name_for(&self, phone: &str) -> String {
        find_contact_by_phone(&self.contacts, phone)
            .map(|c| c.name.clone())
            .unwrap_or_else(|| format_phone_display(phone))
    }

    fn sync_conversations(&self, ui: &MainWindow) {
        let mut groups: HashMap<String, (String, &Message, i32)> = HashMap::new();
        for msg in &self.messages {
            let key = normalize_phone(&msg.phone);
            let unread_inc = if !msg.outgoing && !msg.read { 1 } else { 0 };
            groups
                .entry(key)
                .and_modify(|entry| {
                    entry.2 += unread_inc;
                    if msg.timestamp >= entry.1.timestamp {
                        entry.1 = msg;
                    }
                })
                .or_insert_with(|| (msg.phone.clone(), msg, unread_inc));
        }

        let mut list: Vec<(i64, ConversationRow)> = groups
            .into_values()
            .map(|(phone, last_msg, unread)| {
                let name = self.display_name_for(&phone);
                let preview = if last_msg.outgoing {
                    format!("You: {}", last_msg.text)
                } else {
                    last_msg.text.clone()
                };
                (
                    last_msg.timestamp,
                    ConversationRow {
                        phone: SharedString::from(&phone),
                        display_name: SharedString::from(&name),
                        initials: SharedString::from(initials_for(&name)),
                        avatar_color: avatar_color_for(&name),
                        last_preview: SharedString::from(preview),
                        timestamp: SharedString::from(format_timestamp_short(last_msg.timestamp)),
                        unread_count: unread,
                    },
                )
            })
            .collect();

        list.sort_by(|a, b| b.0.cmp(&a.0));
        let rows: Vec<ConversationRow> = list.into_iter().map(|(_, r)| r).collect();
        ui.set_conversations(ModelRc::new(VecModel::from(rows)));
    }

    fn sync_contacts(&self, ui: &MainWindow, filter: &str) {
        let q = filter.trim().to_lowercase();
        let rows: Vec<RecipientContactRow> = self
            .contacts
            .iter()
            .filter(|c| {
                q.is_empty()
                    || c.name.to_lowercase().contains(&q)
                    || c.phone.to_lowercase().contains(&q)
            })
            .map(|c| RecipientContactRow {
                name: SharedString::from(&c.name),
                phone: SharedString::from(&c.phone),
                initials: SharedString::from(c.initials()),
                avatar_color: c.avatar_color(),
            })
            .collect();
        ui.set_contacts(ModelRc::new(VecModel::from(rows)));
    }

    fn open_thread(&mut self, ui: &MainWindow, phone: &str) {
        let trimmed = phone.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        self.contacts = load_contacts();
        self.active_phone = trimmed.clone();

        let mut changed = false;
        for m in &mut self.messages {
            if phones_match(&m.phone, &trimmed) && !m.read {
                m.read = true;
                changed = true;
            }
        }
        if changed {
            let _ = save_messages(&self.messages);
        }

        let title = self.display_name_for(&trimmed);
        ui.set_active_phone(SharedString::from(&trimmed));
        ui.set_active_title(SharedString::from(&title));
        ui.set_active_initials(SharedString::from(initials_for(&title)));
        ui.set_active_color(avatar_color_for(&title));
        ui.set_banner_visible(false);
        self.sync_active_thread(ui);
        self.sync_conversations(ui);
        ui.set_page(1);
    }

    fn sync_active_thread(&self, ui: &MainWindow) {
        let mut thread: Vec<&Message> = self
            .messages
            .iter()
            .filter(|m| phones_match(&m.phone, &self.active_phone))
            .collect();
        thread.sort_by_key(|m| m.timestamp);

        let rows: Vec<ChatBubbleRow> = thread
            .into_iter()
            .map(|m| ChatBubbleRow {
                id: SharedString::from(&m.id),
                text: SharedString::from(&m.text),
                outgoing: m.outgoing,
                time_label: SharedString::from(format_time_hm(m.timestamp)),
                status: SharedString::from(match m.status.as_str() {
                    "sent" => "✓",
                    "pending" => "…",
                    "failed" => "!",
                    _ => "",
                }),
            })
            .collect();
        ui.set_messages(ModelRc::new(VecModel::from(rows)));
    }
}

fn show_toast(ui: &MainWindow, msg: &str) {
    ui.set_toast_text(SharedString::from(msg));
    let weak = ui.as_weak();
    Timer::single_shot(Duration::from_millis(2400), move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_toast_text(SharedString::from(""));
        }
    });
}

fn parse_cli(args: &[String]) -> (Option<String>, Option<String>) {
    let mut chat_arg = None;
    let mut debug_page = std::env::var("RUSTMA_DEBUG_PAGE").ok();
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--chat" => {
                if let Some(n) = args.get(i + 1) {
                    chat_arg = Some(n.clone());
                    i += 1;
                }
            }
            "--debug-page" => {
                if let Some(p) = args.get(i + 1) {
                    debug_page = Some(p.to_lowercase());
                    i += 1;
                }
            }
            other if other.starts_with("sms:") => {
                chat_arg = Some(other.trim_start_matches("sms:").to_string());
            }
            _ => {}
        }
        i += 1;
    }
    (chat_arg, debug_page)
}

pub fn run_with_args(args: &[String]) -> i32 {
    match run_inner(args) {
        Ok(()) => 0,
        Err(err) => {
            eprintln!("spacebar-rs: {err}");
            1
        }
    }
}

fn run_inner(args: &[String]) -> Result<(), slint::PlatformError> {
    snapshot::install_headless_if_requested();

    let ui = MainWindow::new()?;
    ui.set_icon_add(load_icon("list-add", 20));
    ui.set_icon_add_small(load_icon("list-add", 16));
    ui.set_icon_back(load_icon("go-previous", 20));
    ui.set_icon_call(load_icon("call-start", 18));
    ui.set_icon_send(load_icon("document-send", 16));
    ui.set_icon_delete(load_icon("edit-delete", 18));
    ui.set_icon_messages(load_icon("dialog-messages", 48));
    ui.set_icon_keyboard(load_icon("input-keyboard-virtual", 18));
    ui.set_icon_search(load_icon("edit-find", 16));
    ui.set_icon_warning(load_icon("dialog-warning", 18));
    ui.set_icon_contacts(load_icon("view-pim-contacts", 48));

    let state = Arc::new(Mutex::new(SpacebarState::new()));
    {
        let st = state.lock().unwrap();
        st.sync_conversations(&ui);
        st.sync_contacts(&ui, "");
    }

    // Background ModemManager1 Messaging detection
    {
        let weak = ui.as_weak();
        std::thread::spawn(move || {
            let modem = has_messaging_modem();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak.upgrade() {
                    ui.set_has_modem(modem);
                }
            });
        });
    }

    let (chat_arg, debug_page) = parse_cli(args);
    let mut snapshot_tag = "spacebar-chats".to_string();

    if let Some(num) = chat_arg {
        state.lock().unwrap().open_thread(&ui, &num);
        snapshot_tag = "spacebar-chat".into();
    } else if let Some(page) = debug_page {
        match page.as_str() {
            "chats" | "list" => {
                ui.set_page(0);
                snapshot_tag = "spacebar-chats".into();
            }
            "chat" | "thread" => {
                let mut st = state.lock().unwrap();
                let phone = st
                    .messages
                    .first()
                    .map(|m| m.phone.clone())
                    .or_else(|| st.contacts.first().map(|c| c.phone.clone()))
                    .unwrap_or_else(|| "+1 555 010 0199".into());
                st.open_thread(&ui, &phone);
                snapshot_tag = "spacebar-chat".into();
            }
            "no-modem" => {
                let mut st = state.lock().unwrap();
                let phone = st
                    .contacts
                    .first()
                    .map(|c| c.phone.clone())
                    .unwrap_or_else(|| "+1 555 010 0199".into());
                st.open_thread(&ui, &phone);
                ui.set_banner_text(SharedString::from("No cellular modem detected"));
                ui.set_banner_visible(true);
                ui.set_show_keyboard(true);
                snapshot_tag = "spacebar-no-modem".into();
            }
            "new" => {
                ui.set_page(2);
                snapshot_tag = "spacebar-new".into();
            }
            _ => {}
        }
    }

    // Open conversation
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_open_conversation(move |phone| {
            let Some(ui) = weak.upgrade() else { return };
            st.lock().unwrap().open_thread(&ui, phone.as_str());
        });
    }

    // Start new conversation
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_start_new_chat(move |recipient| {
            let Some(ui) = weak.upgrade() else { return };
            st.lock().unwrap().open_thread(&ui, recipient.as_str());
        });
    }

    // Send SMS via real ModemManager1 D-Bus on background thread.
    // Never fakes delivery when no cellular modem is detected: shows Kirigami InlineMessage.
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_send_message(move |text| {
            let Some(ui) = weak.upgrade() else { return };
            let body = text.trim().to_string();
            if body.is_empty() {
                return;
            }
            let phone = st.lock().unwrap().active_phone.clone();
            if phone.is_empty() {
                return;
            }

            ui.set_banner_visible(false);
            let weak_bg = ui.as_weak();
            let st_bg = st.clone();
            let body_bg = body.clone();
            std::thread::spawn(move || {
                let outcome = send_sms(&phone, &body_bg);
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = weak_bg.upgrade() else { return };
                    match outcome {
                        SmsOutcome::SentViaModem => {
                            ui.set_has_modem(true);
                            ui.set_composer_text(SharedString::from(""));
                            let mut st = st_bg.lock().unwrap();
                            st.messages.push(Message {
                                id: format!("m-{}", now_unix()),
                                phone: phone.clone(),
                                text: body_bg,
                                outgoing: true,
                                timestamp: now_unix(),
                                read: true,
                                status: "sent".into(),
                            });
                            let _ = save_messages(&st.messages);
                            st.sync_active_thread(&ui);
                            st.sync_conversations(&ui);
                        }
                        SmsOutcome::NoModem { reason } => {
                            ui.set_has_modem(false);
                            ui.set_banner_text(SharedString::from(reason));
                            ui.set_banner_visible(true);
                        }
                    }
                });
            });
        });
    }

    // Call shortcut -> launches rustma-dialer --call <num>
    {
        let weak = ui.as_weak();
        ui.on_call_peer(move |phone| {
            let Some(ui) = weak.upgrade() else { return };
            let n = phone.trim();
            if !n.is_empty() {
                if launch_sibling_app("rustma-dialer", &["--call", n]) {
                    show_toast(&ui, &format!("Launching Dialer for {n}"));
                } else {
                    show_toast(&ui, "Could not launch rustma-dialer");
                }
            }
        });
    }

    // Delete conversation
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_delete_conversation(move |phone| {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = st.lock().unwrap();
            st.messages.retain(|m| !phones_match(&m.phone, phone.as_str()));
            let _ = save_messages(&st.messages);
            st.sync_conversations(&ui);
            ui.set_page(0);
            show_toast(&ui, "Conversation deleted");
        });
    }

    // Filter recipient contacts
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_filter_contacts(move |q| {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = st.lock().unwrap();
            st.contacts = load_contacts();
            st.sync_contacts(&ui, q.as_str());
        });
    }

    // VirtualKeyboard input to composer
    {
        let weak = ui.as_weak();
        ui.on_vk_key(move |k| {
            let Some(ui) = weak.upgrade() else { return };
            let mut val = ui.get_composer_text().to_string();
            match k.as_str() {
                "backspace" | "Backspace" | "\u{8}" => {
                    val.pop();
                }
                "enter" | "Return" | "\n" => {
                    if !val.trim().is_empty() {
                        ui.invoke_send_message(SharedString::from(val));
                        return;
                    }
                }
                "space" | "Space" => val.push(' '),
                "lang" => return,
                other => val.push_str(other),
            }
            ui.set_composer_text(SharedString::from(val));
        });
    }

    snapshot::arm(&ui, &snapshot_tag);
    ui.run()
}
