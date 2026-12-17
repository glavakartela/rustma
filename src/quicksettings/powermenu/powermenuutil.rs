// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2022 by Devin Lin <devin@kde.org>
//
// SPDX-License-Identifier: GPL-2.0-or-later

use std::fmt;
use std::io;
use std::process::Command;
use std::sync::{Arc, Mutex, OnceLock};

/// D-Bus service name used by KDE's `SessionManagement::requestShutdown()`.
pub const LOGOUT_PROMPT_SERVICE: &str = "org.kde.LogoutPrompt";
/// D-Bus object path for the logout/shutdown prompt.
pub const LOGOUT_PROMPT_PATH: &str = "/LogoutPrompt";
/// D-Bus interface for the logout/shutdown prompt.
pub const LOGOUT_PROMPT_INTERFACE: &str = "org.kde.LogoutPrompt";
/// D-Bus method invoked to display the shutdown confirmation screen.
pub const PROMPT_SHUTDOWN_METHOD: &str = "promptShutDown";

/// Backend abstraction for KDE's `SessionManagement::requestShutdown()`.
pub trait SessionManagementBackend: Send + Sync {
    /// Requests the desktop session's shutdown screen.
    fn request_shutdown(&self) -> io::Result<()>;
}

/// Default non-Qt D-Bus backend for `SessionManagement`.
///
/// NOTE(port): Upstream uses `SessionManagement::requestShutdown()` from
/// `libkworkspace`, which delegates to the `org.kde.LogoutPrompt` D-Bus service.
/// Since `libkworkspace` and Qt are not used in this port, we invoke the same
/// D-Bus method via `busctl` with a `dbus-send` fallback.
#[derive(Debug, Default, Clone, Copy)]
pub struct DbusSessionManagementBackend;

impl SessionManagementBackend for DbusSessionManagementBackend {
    fn request_shutdown(&self) -> io::Result<()> {
        match run_command(
            "busctl",
            &[
                "--user",
                "call",
                LOGOUT_PROMPT_SERVICE,
                LOGOUT_PROMPT_PATH,
                LOGOUT_PROMPT_INTERFACE,
                PROMPT_SHUTDOWN_METHOD,
            ],
        ) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => run_command(
                "dbus-send",
                &[
                    "--session",
                    "--type=method_call",
                    &format!("--dest={LOGOUT_PROMPT_SERVICE}"),
                    LOGOUT_PROMPT_PATH,
                    &format!("{LOGOUT_PROMPT_INTERFACE}.{PROMPT_SHUTDOWN_METHOD}"),
                ],
            ),
            result => result,
        }
    }
}

fn run_command(program: &str, args: &[&str]) -> io::Result<()> {
    let status = Command::new(program).args(args).status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::Other,
            format!("{program} exited with status {status}"),
        ))
    }
}

/// Port of `SessionManagement` from `sessionmanagement.h` for shutdown requests.
#[derive(Clone)]
pub struct SessionManagement {
    backend: Arc<dyn SessionManagementBackend>,
}

impl SessionManagement {
    /// Creates a new `SessionManagement` using the default D-Bus backend.
    pub fn new() -> Self {
        Self {
            backend: Arc::new(DbusSessionManagementBackend),
        }
    }

    /// Creates a `SessionManagement` with a custom backend.
    pub fn with_backend<B: SessionManagementBackend + 'static>(backend: B) -> Self {
        Self {
            backend: Arc::new(backend),
        }
    }

    fn with_shared_backend(backend: Arc<dyn SessionManagementBackend>) -> Self {
        Self { backend }
    }

    /// Requests the shutdown screen (`SessionManagement::requestShutdown()`).
    pub fn request_shutdown(&self) -> io::Result<()> {
        self.backend.request_shutdown()
    }
}

impl Default for SessionManagement {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for SessionManagement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SessionManagement").finish_non_exhaustive()
    }
}

/// Port of `PowerMenuUtil` from `quicksettings/powermenu/powermenuutil.h`.
#[derive(Clone)]
pub struct PowerMenuUtil {
    backend: Arc<dyn SessionManagementBackend>,
}

impl PowerMenuUtil {
    /// Creates a new `PowerMenuUtil` instance.
    pub fn new() -> Self {
        Self {
            backend: Arc::new(DbusSessionManagementBackend),
        }
    }

    /// Creates a `PowerMenuUtil` with a custom `SessionManagementBackend`.
    pub fn with_backend<B: SessionManagementBackend + 'static>(backend: B) -> Self {
        Self {
            backend: Arc::new(backend),
        }
    }

    /// Returns the global singleton instance (`QML_SINGLETON`).
    pub fn instance() -> &'static Mutex<PowerMenuUtil> {
        static INSTANCE: OnceLock<Mutex<PowerMenuUtil>> = OnceLock::new();
        INSTANCE.get_or_init(|| Mutex::new(PowerMenuUtil::new()))
    }

    /// Opens the system shutdown confirmation screen (`Q_INVOKABLE openShutdownScreen`).
    pub fn open_shutdown_screen(&self) {
        let session_management = SessionManagement::with_shared_backend(Arc::clone(&self.backend));
        if let Err(err) = session_management.request_shutdown() {
            eprintln!("Failed to open shutdown screen: {err}");
        }
    }
}

impl Default for PowerMenuUtil {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for PowerMenuUtil {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PowerMenuUtil").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct MockBackend {
        calls: Arc<AtomicUsize>,
    }

    impl SessionManagementBackend for MockBackend {
        fn request_shutdown(&self) -> io::Result<()> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }

    #[test]
    fn open_shutdown_screen_requests_shutdown() {
        let calls = Arc::new(AtomicUsize::new(0));
        let util = PowerMenuUtil::with_backend(MockBackend {
            calls: Arc::clone(&calls),
        });

        util.open_shutdown_screen();
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn instance_returns_same_singleton() {
        let first = PowerMenuUtil::instance() as *const Mutex<PowerMenuUtil>;
        let second = PowerMenuUtil::instance() as *const Mutex<PowerMenuUtil>;
        assert_eq!(first, second);
    }
}
