// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

use rustma_common::icons::load_icon;
use rustma_common::snapshot;
use rustma_common::store::{
    export_contacts_vcard, launch_sibling_app, load_contacts, now_unix, save_contacts, Contact,
};
use slint::{ModelRc, SharedString, Timer, VecModel};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

slint::include_modules!();

struct PhonebookState {
    contacts: Vec<Contact>,
    query: String,
    selected_id: Option<String>,
}

impl PhonebookState {
    fn new() -> Self {
        Self {
            contacts: load_contacts(),
            query: String::new(),
            selected_id: None,
        }
    }

    fn sync_list(&self, ui: &MainWindow) {
        let q = self.query.trim().to_lowercase();
        let rows: Vec<PhonebookRow> = self
            .contacts
            .iter()
            .filter(|c| {
                q.is_empty()
                    || c.name.to_lowercase().contains(&q)
                    || c.phone.to_lowercase().contains(&q)
                    || c.email.to_lowercase().contains(&q)
            })
            .map(|c| PhonebookRow {
                id: SharedString::from(&c.id),
                name: SharedString::from(&c.name),
                phone: SharedString::from(&c.phone),
                email: SharedString::from(&c.email),
                birthday: SharedString::from(&c.birthday),
                notes: SharedString::from(&c.notes),
                initials: SharedString::from(c.initials()),
                avatar_color: c.avatar_color(),
            })
            .collect();
        ui.set_contacts(ModelRc::new(VecModel::from(rows)));
    }

    fn open_detail(&mut self, ui: &MainWindow, id: &str) {
        if let Some(c) = self.contacts.iter().find(|c| c.id == id) {
            self.selected_id = Some(c.id.clone());
            ui.set_sel_id(SharedString::from(&c.id));
            ui.set_sel_name(SharedString::from(&c.name));
            ui.set_sel_phone(SharedString::from(&c.phone));
            ui.set_sel_email(SharedString::from(&c.email));
            ui.set_sel_birthday(SharedString::from(&c.birthday));
            ui.set_sel_notes(SharedString::from(&c.notes));
            ui.set_sel_initials(SharedString::from(c.initials()));
            ui.set_sel_color(c.avatar_color());
            ui.set_page(1);
        }
    }
}

fn show_toast(ui: &MainWindow, msg: &str) {
    ui.set_toast_text(SharedString::from(msg));
    let weak = ui.as_weak();
    Timer::single_shot(Duration::from_millis(2600), move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_toast_text(SharedString::from(""));
        }
    });
}

fn parse_debug_page(args: &[String]) -> Option<String> {
    for i in 1..args.len() {
        if args[i] == "--debug-page" {
            if let Some(p) = args.get(i + 1) {
                return Some(p.to_lowercase());
            }
        }
    }
    std::env::var("RUSTMA_DEBUG_PAGE").ok().map(|v| v.to_lowercase())
}

pub fn run_with_args(args: &[String]) -> i32 {
    match run_inner(args) {
        Ok(()) => 0,
        Err(err) => {
            eprintln!("plasma-phonebook-rs: {err}");
            1
        }
    }
}

fn run_inner(args: &[String]) -> Result<(), slint::PlatformError> {
    snapshot::install_headless_if_requested();

    let ui = MainWindow::new()?;
    ui.set_icon_search(load_icon("edit-find", 16));
    ui.set_icon_add(load_icon("list-add", 20));
    ui.set_icon_add_small(load_icon("list-add", 16));
    ui.set_icon_back(load_icon("go-previous", 20));
    ui.set_icon_call(load_icon("call-start", 16));
    ui.set_icon_message(load_icon("dialog-messages", 16));
    ui.set_icon_mail(load_icon("mail-message", 18));
    ui.set_icon_edit(load_icon("document-edit", 18));
    ui.set_icon_edit_small(load_icon("document-edit", 16));
    ui.set_icon_delete(load_icon("edit-delete", 18));
    ui.set_icon_delete_small(load_icon("edit-delete", 16));
    ui.set_icon_export(load_icon("document-export", 18));
    ui.set_icon_save(load_icon("document-save", 16));
    ui.set_icon_keyboard(load_icon("input-keyboard-virtual", 18));
    ui.set_icon_contacts(load_icon("view-pim-contacts", 48));

    let state = Rc::new(RefCell::new(PhonebookState::new()));
    state.borrow().sync_list(&ui);

    let mut snapshot_tag = "phonebook-list".to_string();
    if let Some(page) = parse_debug_page(args) {
        match page.as_str() {
            "list" => {
                ui.set_page(0);
                snapshot_tag = "phonebook-list".into();
            }
            "detail" => {
                let first_id = state.borrow().contacts.first().map(|c| c.id.clone());
                if let Some(id) = first_id {
                    state.borrow_mut().open_detail(&ui, &id);
                }
                snapshot_tag = "phonebook-detail".into();
            }
            "edit" | "add" => {
                ui.set_form_is_edit(false);
                ui.set_form_active_field(0);
                ui.set_show_keyboard(true);
                ui.set_page(2);
                snapshot_tag = "phonebook-edit".into();
            }
            _ => {}
        }
    }

    // Search
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_search_changed(move |q| {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = st.borrow_mut();
            st.query = q.to_string();
            st.sync_list(&ui);
        });
    }

    // Select contact -> detail
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_select_contact(move |id| {
            let Some(ui) = weak.upgrade() else { return };
            st.borrow_mut().open_detail(&ui, id.as_str());
        });
    }

    // Start Add Contact
    {
        let weak = ui.as_weak();
        ui.on_start_add_contact(move || {
            let Some(ui) = weak.upgrade() else { return };
            ui.set_form_is_edit(false);
            ui.set_form_id(SharedString::from(""));
            ui.set_form_name(SharedString::from(""));
            ui.set_form_phone(SharedString::from(""));
            ui.set_form_email(SharedString::from(""));
            ui.set_form_birthday(SharedString::from(""));
            ui.set_form_notes(SharedString::from(""));
            ui.set_form_active_field(0);
            ui.set_page(2);
        });
    }

    // Start Edit Contact
    {
        let weak = ui.as_weak();
        ui.on_start_edit_contact(move || {
            let Some(ui) = weak.upgrade() else { return };
            ui.set_form_is_edit(true);
            ui.set_form_id(ui.get_sel_id());
            ui.set_form_name(ui.get_sel_name());
            ui.set_form_phone(ui.get_sel_phone());
            ui.set_form_email(ui.get_sel_email());
            ui.set_form_birthday(ui.get_sel_birthday());
            ui.set_form_notes(ui.get_sel_notes());
            ui.set_form_active_field(0);
            ui.set_page(2);
        });
    }

    // Save Contact
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_save_contact(move || {
            let Some(ui) = weak.upgrade() else { return };
            let name = ui.get_form_name().trim().to_string();
            if name.is_empty() {
                show_toast(&ui, "Contact name is required");
                return;
            }
            let phone = ui.get_form_phone().trim().to_string();
            let email = ui.get_form_email().trim().to_string();
            let birthday = ui.get_form_birthday().trim().to_string();
            let notes = ui.get_form_notes().trim().to_string();

            let mut st = st.borrow_mut();
            let id = if ui.get_form_is_edit() && !ui.get_form_id().is_empty() {
                let edit_id = ui.get_form_id().to_string();
                if let Some(existing) = st.contacts.iter_mut().find(|c| c.id == edit_id) {
                    existing.name = name;
                    existing.phone = phone;
                    existing.email = email;
                    existing.birthday = birthday;
                    existing.notes = notes;
                }
                edit_id
            } else {
                let new_id = format!("c-{}", now_unix());
                st.contacts.push(Contact {
                    id: new_id.clone(),
                    name,
                    phone,
                    email,
                    birthday,
                    notes,
                });
                new_id
            };

            st.contacts
                .sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
            let _ = save_contacts(&st.contacts);
            st.sync_list(&ui);
            st.open_detail(&ui, &id);
            show_toast(&ui, "Contact saved");
        });
    }

    // Delete Contact
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_delete_contact(move |id| {
            let Some(ui) = weak.upgrade() else { return };
            let mut st = st.borrow_mut();
            st.contacts.retain(|c| c.id != id.as_str());
            let _ = save_contacts(&st.contacts);
            st.selected_id = None;
            st.sync_list(&ui);
            ui.set_page(0);
            show_toast(&ui, "Contact deleted");
        });
    }

    // Call & Message cross-app actions
    {
        let weak = ui.as_weak();
        ui.on_call_number(move |num| {
            let Some(ui) = weak.upgrade() else { return };
            let n = num.trim();
            if n.is_empty() {
                return;
            }
            if launch_sibling_app("rustma-dialer", &["--call", n]) {
                show_toast(&ui, &format!("Launching Dialer for {n}"));
            } else {
                show_toast(&ui, "Could not launch rustma-dialer");
            }
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_message_number(move |num| {
            let Some(ui) = weak.upgrade() else { return };
            let n = num.trim();
            if n.is_empty() {
                return;
            }
            if launch_sibling_app("rustma-spacebar", &["--chat", n]) {
                show_toast(&ui, &format!("Opening Spacebar chat with {n}"));
            } else {
                show_toast(&ui, "Could not launch rustma-spacebar");
            }
        });
    }

    // vCard export
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_export_vcard(move || {
            let Some(ui) = weak.upgrade() else { return };
            let st = st.borrow();
            if st.contacts.is_empty() {
                show_toast(&ui, "No contacts to export");
                return;
            }
            match export_contacts_vcard(&st.contacts) {
                Ok(path) => show_toast(&ui, &format!("Exported to {}", path.display())),
                Err(e) => show_toast(&ui, &format!("Export failed: {e}")),
            }
        });
    }

    // Built-in VirtualKeyboard routing to active form field
    {
        let weak = ui.as_weak();
        ui.on_vk_key(move |k| {
            let Some(ui) = weak.upgrade() else { return };
            let field = ui.get_form_active_field();
            let mut val = match field {
                0 => ui.get_form_name().to_string(),
                1 => ui.get_form_phone().to_string(),
                2 => ui.get_form_email().to_string(),
                3 => ui.get_form_birthday().to_string(),
                _ => ui.get_form_notes().to_string(),
            };
            match k.as_str() {
                "backspace" | "Backspace" | "\u{8}" => {
                    val.pop();
                }
                "enter" | "Return" | "\n" => {
                    ui.set_form_active_field((field + 1) % 5);
                    return;
                }
                "space" | "Space" => val.push(' '),
                "lang" => return,
                other => val.push_str(other),
            }
            let s = SharedString::from(val);
            match field {
                0 => ui.set_form_name(s),
                1 => ui.set_form_phone(s),
                2 => ui.set_form_email(s),
                3 => ui.set_form_birthday(s),
                _ => ui.set_form_notes(s),
            }
        });
    }

    snapshot::arm(&ui, &snapshot_tag);
    ui.run()
}
