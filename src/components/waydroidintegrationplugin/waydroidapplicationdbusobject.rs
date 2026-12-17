/*
// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
 *   SPDX-FileCopyrightText: 2025 Florian RICHER <florian.richer@protonmail.com>
 *
 *   SPDX-License-Identifier: GPL-2.0-or-later
 */

use std::io::{self, BufRead, Seek, SeekFrom};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use zbus::blocking::Connection;

const SERVICE: &str = "org.kde.plasmashell";

static SESSION_BUS: OnceLock<Mutex<Option<Connection>>> = OnceLock::new();

/// Share the session-bus connection used to publish the application's objects.
pub(crate) fn session_bus() -> zbus::Result<Connection> {
    let bus = SESSION_BUS.get_or_init(|| Mutex::new(None));
    let mut connection = bus
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if connection.is_none() {
        let session = Connection::session()?;
        session.request_name(SERVICE)?;
        *connection = Some(session);
    }
    Ok(connection
        .as_ref()
        .expect("session bus initialized")
        .clone())
}

/// Shared pointer type used for individual Waydroid application objects.
pub type Ptr = Arc<Mutex<WaydroidApplicationDBusObject>>;

#[derive(Default)]
struct ApplicationProperties {
    name: String,
    package_name: String,
}

/// D-Bus interface implementation for one Waydroid application.
#[derive(Clone)]
struct WaydroidApplicationDBusInterface {
    properties: Arc<RwLock<ApplicationProperties>>,
}

#[zbus::interface(name = "org.kde.plasmashell.WaydroidApplication")]
impl WaydroidApplicationDBusInterface {
    fn name(&self) -> String {
        self.properties
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .name
            .clone()
    }

    #[zbus(name = "packageName")]
    fn package_name(&self) -> String {
        self.properties
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .package_name
            .clone()
    }
}

/// This object provides the D-Bus interface for an individual Waydroid
/// application. Each application is registered at its own unique object path.
pub struct WaydroidApplicationDBusObject {
    dbus_initialized: bool,
    object_path: String,
    properties: Arc<RwLock<ApplicationProperties>>,
    connection: Option<Connection>,
}

impl WaydroidApplicationDBusObject {
    pub fn new() -> Self {
        Self {
            dbus_initialized: false,
            object_path: String::new(),
            properties: Arc::new(RwLock::new(ApplicationProperties::default())),
            connection: None,
        }
    }

    pub fn register_object(&mut self) {
        if !self.dbus_initialized {
            let package_name = self
                .properties
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .package_name
                .clone();
            let sanitized_package_name = package_name.replace('.', "_");
            let object_path = format!("/WaydroidApplication/{sanitized_package_name}");

            match session_bus() {
                Ok(connection) => {
                    if let Err(error) = connection.object_server().at(
                        object_path.as_str(),
                        WaydroidApplicationDBusInterface {
                            properties: Arc::clone(&self.properties),
                        },
                    ) {
                        eprintln!("Failed to register Waydroid application D-Bus object: {error}");
                    }
                    self.connection = Some(connection);
                }
                Err(error) => {
                    eprintln!("Failed to connect to the session bus: {error}");
                }
            }

            // The source assigns the path after attempting session-bus registration.
            self.object_path = object_path;
        }
    }

    pub fn unregister_object(&mut self) {
        if self.dbus_initialized {
            if let Some(connection) = &self.connection {
                if let Err(error) = connection
                    .object_server()
                    .remove::<WaydroidApplicationDBusInterface, _>(self.object_path.as_str())
                {
                    eprintln!("Failed to unregister Waydroid application D-Bus object: {error}");
                }
            }
            self.dbus_initialized = false;
        }
    }

    pub fn object_path(&self) -> &str {
        &self.object_path
    }

    /// Parse one application block from `waydroid app list` output. The input
    /// cursor must initially point at a line beginning with `Name:`. If the
    /// following application's `Name:` line is encountered, it is rewound so
    /// the next invocation can parse that block.
    pub fn parse_application_from_waydroid_log<R>(input: &mut R) -> io::Result<Option<Ptr>>
    where
        R: BufRead + Seek,
    {
        let mut line = String::new();
        if input.read_line(&mut line)? == 0 {
            return Ok(None);
        }

        let Some(name) = captured_field(&line, "Name:") else {
            return Ok(None);
        };

        let mut application = Self::new();
        application
            .properties
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .name = name.to_owned();
        let application = Arc::new(Mutex::new(application));

        let mut old_position = input.stream_position()?;
        loop {
            line.clear();
            if input.read_line(&mut line)? == 0 {
                break;
            }
            if line.trim().is_empty() {
                continue;
            }

            if captured_field(&line, "Name:").is_some() {
                input.seek(SeekFrom::Start(old_position))?;
                return Ok(Some(application));
            }

            if let Some(package_name) = captured_field(&line, "packageName:") {
                application
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .properties
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .package_name = package_name.to_owned();
            }

            old_position = input.stream_position()?;
        }

        Ok(Some(application))
    }

    /// Parse all application blocks from `waydroid app list` output.
    pub fn parse_applications_from_waydroid_log<R>(input: &mut R) -> io::Result<Vec<Ptr>>
    where
        R: BufRead + Seek,
    {
        let mut applications = Vec::new();
        while input.fill_buf()?.len() > 0 {
            let Some(application) = Self::parse_application_from_waydroid_log(input)? else {
                eprintln!(
                    "Failed to fetch the application: Maybe wrong QTextStream cursor position."
                );
                break;
            };

            let (name, package_name) = {
                let application = application
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                (application.name(), application.package_name())
            };
            eprintln!("Waydroid application found: {name} ({package_name})");
            applications.push(application);
        }
        Ok(applications)
    }

    pub fn name(&self) -> String {
        self.properties
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .name
            .clone()
    }

    pub fn package_name(&self) -> String {
        self.properties
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .package_name
            .clone()
    }
}

impl Default for WaydroidApplicationDBusObject {
    fn default() -> Self {
        Self::new()
    }
}

/// Match the source's anchored `^field:\s*(\S+)` expressions.
fn captured_field<'a>(line: &'a str, label: &str) -> Option<&'a str> {
    let value = line
        .strip_prefix(label)?
        .trim_start_matches(char::is_whitespace);
    let end = value
        .char_indices()
        .find_map(|(index, character)| character.is_whitespace().then_some(index))
        .unwrap_or(value.len());
    (end > 0).then_some(&value[..end])
}
