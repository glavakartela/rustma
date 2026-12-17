// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2025 Florian RICHER <florian.richer@protonmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};

use crate::components_waydroidintegrationplugin_waydroidapplicationdbusclient::WaydroidApplicationDBusClient;

/// Qt's `DisplayRole`.
pub const DISPLAY_ROLE: i32 = 0;
/// Qt's `UserRole + 1`.
pub const DELEGATE_ROLE: i32 = 0x0101;
/// Qt's `UserRole + 2`.
pub const NAME_ROLE: i32 = 0x0102;
/// Qt's `UserRole + 3`.
pub const ID_ROLE: i32 = 0x0103;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelIndex {
    row: i32,
    column: i32,
    valid: bool,
}

impl ModelIndex {
    pub const fn invalid() -> Self {
        Self {
            row: -1,
            column: -1,
            valid: false,
        }
    }

    pub const fn new(row: i32, column: i32) -> Self {
        Self {
            row,
            column,
            valid: true,
        }
    }

    pub fn is_valid(self) -> bool {
        self.valid
    }

    pub fn row(self) -> i32 {
        self.row
    }

    pub fn column(self) -> i32 {
        self.column
    }
}

impl Default for ModelIndex {
    fn default() -> Self {
        Self::invalid()
    }
}

/// Values exposed by the list model's roles.
pub enum ModelValue {
    Invalid,
    Application(Rc<RefCell<WaydroidApplicationDBusClient>>),
    String(String),
}

/// Observable changes corresponding to the Qt item-model signals.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModelEvent {
    ModelAboutToBeReset,
    ModelReset,
    RowsAboutToBeInserted {
        first: i32,
        last: i32,
    },
    RowsInserted {
        first: i32,
        last: i32,
    },
    RowsAboutToBeRemoved {
        first: i32,
        last: i32,
    },
    RowsRemoved {
        first: i32,
        last: i32,
    },
    DataChanged {
        first: i32,
        last: i32,
        roles: Vec<i32>,
    },
}

enum ApplicationChanged {
    Name(String),
    PackageName(String),
}

/// Rust model for the Waydroid applications list.
///
/// The underlying application DBus clients process their asynchronous
/// notifications when `process_pending_events` is called; resulting role
/// changes are exposed through `take_events`.
pub struct WaydroidApplicationListModel {
    applications: Vec<Rc<RefCell<WaydroidApplicationDBusClient>>>,
    changed_sender: Sender<(String, ApplicationChanged)>,
    changed_receiver: Receiver<(String, ApplicationChanged)>,
    events: Vec<ModelEvent>,
}

impl WaydroidApplicationListModel {
    pub fn new() -> Self {
        let (changed_sender, changed_receiver) = mpsc::channel();
        Self {
            applications: Vec::new(),
            changed_sender,
            changed_receiver,
            events: Vec::new(),
        }
    }

    pub fn initialize_applications<I, S>(&mut self, application_object_paths: I)
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        if !self.applications.is_empty() {
            return;
        }

        self.events.push(ModelEvent::ModelAboutToBeReset);
        for object_path in application_object_paths {
            self.applications
                .push(Rc::new(RefCell::new(WaydroidApplicationDBusClient::new(
                    object_path,
                ))));
        }
        self.events.push(ModelEvent::ModelReset);
    }

    pub fn add_application(&mut self, object_path: impl Into<String>) {
        let object_path = object_path.into();
        let row = self.applications.len() as i32;
        self.events.push(ModelEvent::RowsAboutToBeInserted {
            first: row,
            last: row,
        });

        let mut client = WaydroidApplicationDBusClient::new(object_path.clone());
        let sender = self.changed_sender.clone();
        let name_path = object_path.clone();
        client.on_name_changed(move || {
            let _ = sender.send((
                name_path.clone(),
                ApplicationChanged::Name(name_path.clone()),
            ));
        });
        let sender = self.changed_sender.clone();
        let package_path = object_path.clone();
        client.on_package_name_changed(move || {
            let _ = sender.send((
                package_path.clone(),
                ApplicationChanged::PackageName(package_path.clone()),
            ));
        });

        self.applications.push(Rc::new(RefCell::new(client)));
        self.events.push(ModelEvent::RowsInserted {
            first: row,
            last: row,
        });
    }

    pub fn remove_application(&mut self, object_path: &str) {
        let Some(row) = self
            .applications
            .iter()
            .position(|application| application.borrow().object_path() == object_path)
        else {
            return;
        };

        let row = row as i32;
        self.events.push(ModelEvent::RowsAboutToBeRemoved {
            first: row,
            last: row,
        });
        self.applications.remove(row as usize);
        self.events.push(ModelEvent::RowsRemoved {
            first: row,
            last: row,
        });
    }

    fn update_application(&mut self, object_path: &str, roles: Vec<i32>) {
        let Some(row) = self
            .applications
            .iter()
            .position(|application| application.borrow().object_path() == object_path)
        else {
            return;
        };
        let row = row as i32;
        self.events.push(ModelEvent::DataChanged {
            first: row,
            last: row,
            roles,
        });
    }

    pub fn role_names(&self) -> HashMap<i32, String> {
        HashMap::from([
            (DELEGATE_ROLE, "delegate".to_owned()),
            (NAME_ROLE, "name".to_owned()),
            (ID_ROLE, "id".to_owned()),
        ])
    }

    pub fn data(&self, index: ModelIndex, role: i32) -> ModelValue {
        if !index.is_valid() || index.row() < 0 {
            return ModelValue::Invalid;
        }
        let Some(application) = self.applications.get(index.row() as usize) else {
            return ModelValue::Invalid;
        };

        match role {
            DISPLAY_ROLE | DELEGATE_ROLE => ModelValue::Application(Rc::clone(application)),
            NAME_ROLE => ModelValue::String(application.borrow().name().to_owned()),
            ID_ROLE => ModelValue::String(application.borrow().package_name().to_owned()),
            _ => ModelValue::Invalid,
        }
    }

    pub fn row_count(&self, parent: ModelIndex) -> i32 {
        if parent.is_valid() {
            return 0;
        }
        self.applications.len() as i32
    }

    pub fn take_events(&mut self) -> Vec<ModelEvent> {
        std::mem::take(&mut self.events)
    }

    pub fn process_pending_events(&mut self) {
        for application in &self.applications {
            application.borrow_mut().process_pending_events();
        }

        loop {
            match self.changed_receiver.try_recv() {
                Ok((object_path, ApplicationChanged::Name(_))) => {
                    self.update_application(
                        &object_path,
                        vec![DISPLAY_ROLE, DELEGATE_ROLE, NAME_ROLE],
                    );
                }
                Ok((object_path, ApplicationChanged::PackageName(_))) => {
                    self.update_application(
                        &object_path,
                        vec![DISPLAY_ROLE, DELEGATE_ROLE, ID_ROLE],
                    );
                }
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            }
        }
    }
}

impl Default for WaydroidApplicationListModel {
    fn default() -> Self {
        Self::new()
    }
}
