// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Standalone Display Manager daemon for Rustma (`rustma-login-manager --daemon`).
//!
//! Directly replaces `tinydm`, `sddm`, and `greetd` under `systemd`:
//! - Manages Linux VT activation and TTY ownership (`/dev/tty<N>`).
//! - Supports optional `[Autologin]` straight into Rustma (like `tinydm`), or
//!   interactive login via our Wayland Slint greeter running under `kwin_wayland`
//!   (with automatic `cage` fallback).
//! - Opens full PAM + `systemd-logind` sessions (`pam_open_session` -> seat0 DRM/input
//!   and `/run/user/<uid>`), drops privileges (`initgroups` / `setgid` / `setuid`),
//!   launches the chosen desktop session, and cleanly closes PAM on logout.
//! - Remembers the last user and session in `/var/lib/rustma-login/state.json`.

use crate::auth::{
    read_greetd_message, write_greetd_message, AuthMessageType, GreetdErrorType, GreetdRequest,
    GreetdResponse,
};
use crate::config::{LoginConfig, LoginState};
use crate::pam_session::{PamSession, PamSessionParams};
use crate::sessions::{self, split_exec_command, DesktopSession};
use crate::vt;

use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

pub const DAEMON_SOCK_ENV: &str = "RUSTMA_LOGIN_SOCK";
const RUNTIME_DIR: &str = "/run/rustma-login";

static STOP_DAEMON: AtomicBool = AtomicBool::new(false);

extern "C" fn handle_stop_sig(_sig: libc::c_int) {
    STOP_DAEMON.store(true, Ordering::SeqCst);
}

#[derive(Debug, Clone)]
struct PasswdAccount {
    username: String,
    uid: u32,
    gid: u32,
    home: PathBuf,
    shell: PathBuf,
}

fn lookup_passwd_user(username: &str) -> Option<PasswdAccount> {
    let c_name = CString::new(username).ok()?;
    unsafe {
        let pw = libc::getpwnam(c_name.as_ptr());
        if pw.is_null() {
            return None;
        }
        let home = if (*pw).pw_dir.is_null() {
            PathBuf::from("/")
        } else {
            PathBuf::from(CStr::from_ptr((*pw).pw_dir).to_string_lossy().into_owned())
        };
        let shell = if (*pw).pw_shell.is_null() {
            PathBuf::from("/bin/sh")
        } else {
            PathBuf::from(CStr::from_ptr((*pw).pw_shell).to_string_lossy().into_owned())
        };
        Some(PasswdAccount {
            username: username.to_owned(),
            uid: (*pw).pw_uid,
            gid: (*pw).pw_gid,
            home,
            shell,
        })
    }
}

fn resolve_greeter_account(preferred: &str) -> Option<PasswdAccount> {
    let candidates = [preferred, "greeter", "plasmalogin", "sddm", "nobody"];
    for name in candidates {
        if let Some(acc) = lookup_passwd_user(name) {
            return Some(acc);
        }
    }
    None
}

fn find_in_path(bin: &str) -> Option<PathBuf> {
    let p = Path::new(bin);
    if p.is_absolute() && p.is_file() {
        return Some(p.to_path_buf());
    }
    for dir in [
        "/usr/bin",
        "/usr/local/bin",
        "/bin",
        "/usr/lib/rustma",
    ] {
        let cand = Path::new(dir).join(bin);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

/// Builds the Wayland compositor argv that hosts the unprivileged Slint greeter.
fn build_greeter_command(cfg: &LoginConfig, self_exe: &Path) -> Result<Vec<String>, String> {
    let greeter_cmd = format!("{} --greeter", self_exe.display());
    match cfg.compositor.as_str() {
        "auto" => {
            if let Some(kwin) = find_in_path("kwin_wayland") {
                return Ok(vec![
                    kwin.to_string_lossy().into_owned(),
                    "--drm".into(),
                    "--no-lockscreen".into(),
                    "--no-global-shortcuts".into(),
                    "--exit-with-session".into(),
                    greeter_cmd,
                ]);
            }
            if let Some(cage) = find_in_path("cage") {
                return Ok(vec![
                    cage.to_string_lossy().into_owned(),
                    "-s".into(),
                    "--".into(),
                    self_exe.to_string_lossy().into_owned(),
                    "--greeter".into(),
                ]);
            }
            Err("No Wayland compositor found for greeter (install kwin or cage)".into())
        }
        "kwin_wayland" => {
            let kwin = find_in_path("kwin_wayland")
                .ok_or_else(|| "kwin_wayland not found in PATH".to_owned())?;
            Ok(vec![
                kwin.to_string_lossy().into_owned(),
                "--drm".into(),
                "--no-lockscreen".into(),
                "--no-global-shortcuts".into(),
                "--exit-with-session".into(),
                greeter_cmd,
            ])
        }
        "cage" => {
            let cage = find_in_path("cage")
                .ok_or_else(|| "cage not found in PATH".to_owned())?;
            Ok(vec![
                cage.to_string_lossy().into_owned(),
                "-s".into(),
                "--".into(),
                self_exe.to_string_lossy().into_owned(),
                "--greeter".into(),
            ])
        }
        custom => {
            let mut argv = split_exec_command(custom);
            if argv.is_empty() {
                return Err("Empty custom Compositor command".into());
            }
            argv.push(self_exe.to_string_lossy().into_owned());
            argv.push("--greeter".into());
            Ok(argv)
        }
    }
}

/// Launches a child process inside a freshly opened PAM + VT session with full
/// privilege drop (`initgroups` -> `setgid` -> `setuid`) and clean environment.
fn spawn_session_process(
    account: &PasswdAccount,
    vt_num: u32,
    pam: &PamSession,
    cmd_argv: &[String],
    extra_env: &[(String, String)],
) -> Result<libc::pid_t, String> {
    if cmd_argv.is_empty() {
        return Err("Session command is empty".into());
    }

    // Build merged environment (standard login env -> PAM env -> session overrides).
    let mut env_map: HashMap<String, String> = HashMap::new();
    env_map.insert("HOME".into(), account.home.to_string_lossy().into_owned());
    env_map.insert("USER".into(), account.username.clone());
    env_map.insert("LOGNAME".into(), account.username.clone());
    env_map.insert("SHELL".into(), account.shell.to_string_lossy().into_owned());
    env_map.insert(
        "PATH".into(),
        format!(
            "{}/.local/bin:/usr/local/sbin:/usr/local/bin:/usr/bin:/bin",
            account.home.display()
        ),
    );
    env_map.insert("TERM".into(), "linux".into());
    env_map.insert("XDG_SEAT".into(), "seat0".into());
    env_map.insert("XDG_VTNR".into(), vt_num.to_string());
    env_map.insert(
        "XDG_RUNTIME_DIR".into(),
        format!("/run/user/{}", account.uid),
    );

    for (k, v) in pam.env() {
        env_map.insert(k.clone(), v.clone());
    }
    for (k, v) in extra_env {
        env_map.insert(k.clone(), v.clone());
    }

    let c_user = CString::new(account.username.as_str()).map_err(|_| "Invalid username")?;
    let c_home = CString::new(account.home.to_string_lossy().as_ref())
        .map_err(|_| "Invalid home directory")?;
    let c_args: Vec<CString> = cmd_argv
        .iter()
        .map(|s| CString::new(s.as_str()).unwrap_or_else(|_| CString::new("").unwrap()))
        .collect();
    let c_envs: Vec<CString> = env_map
        .iter()
        .filter_map(|(k, v)| CString::new(format!("{k}={v}")).ok())
        .collect();

    let pid = unsafe { libc::fork() };
    if pid < 0 {
        return Err(format!("fork() failed: {}", std::io::Error::last_os_error()));
    }
    if pid == 0 {
        // === Session child ===
        unsafe {
            libc::signal(libc::SIGCHLD, libc::SIG_DFL);
            libc::signal(libc::SIGPIPE, libc::SIG_DFL);
            libc::signal(libc::SIGTERM, libc::SIG_DFL);
            libc::signal(libc::SIGINT, libc::SIG_DFL);
            libc::signal(libc::SIGHUP, libc::SIG_DFL);
        }

        let _ = vt::attach_child_to_vt(vt_num, account.uid, account.gid);

        unsafe {
            if libc::initgroups(c_user.as_ptr(), account.gid) != 0 {
                libc::_exit(126);
            }
            if libc::setgid(account.gid) != 0 {
                libc::_exit(126);
            }
            if libc::setuid(account.uid) != 0 {
                libc::_exit(126);
            }
            let _ = libc::chdir(c_home.as_ptr());
        }

        let mut argv_ptrs: Vec<*const libc::c_char> =
            c_args.iter().map(|s| s.as_ptr()).collect();
        argv_ptrs.push(std::ptr::null());

        let mut envp_ptrs: Vec<*const libc::c_char> =
            c_envs.iter().map(|s| s.as_ptr()).collect();
        envp_ptrs.push(std::ptr::null());

        // Set PATH for execvpe resolution.
        if let Some(path_val) = env_map.get("PATH") {
            std::env::set_var("PATH", path_val);
        }
        unsafe {
            libc::execvpe(argv_ptrs[0], argv_ptrs.as_ptr(), envp_ptrs.as_ptr());
            libc::_exit(127);
        }
    }

    Ok(pid)
}

fn wait_for_pid_or_stop(pid: libc::pid_t) {
    let mut status: libc::c_int = 0;
    while !STOP_DAEMON.load(Ordering::SeqCst) {
        let rc = unsafe { libc::waitpid(pid, &mut status, libc::WNOHANG) };
        if rc == pid || rc < 0 {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    // Graceful shutdown requested by systemd.
    unsafe {
        libc::kill(pid, libc::SIGTERM);
    }
    for _ in 0..30 {
        let rc = unsafe { libc::waitpid(pid, &mut status, libc::WNOHANG) };
        if rc == pid || rc < 0 {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    unsafe {
        libc::kill(pid, libc::SIGKILL);
        libc::waitpid(pid, &mut status, 0);
    }
}

/// Authenticated login request returned by the greeter over the IPC socket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingLogin {
    pub username: String,
    pub password: String,
    pub cmd: Vec<String>,
    pub env: Vec<(String, String)>,
}

/// Handles one greeter IPC connection using the exact `GreetdRequest`/`GreetdResponse`
/// state machine. `verify_fn` validates `(username, password)` so unit tests can
/// exercise the full protocol without root PAM.
pub fn handle_greeter_connection<S, F>(stream: &mut S, mut verify_fn: F) -> Option<PendingLogin>
where
    S: Read + Write,
    F: FnMut(&str, &str) -> Result<(), String>,
{
    let mut pending_user: Option<String> = None;
    let mut authed_pass: Option<String> = None;

    loop {
        let req: GreetdRequest = match read_greetd_message(stream) {
            Ok(r) => r,
            Err(_) => return None,
        };

        match req {
            GreetdRequest::CreateSession { username } => {
                if username.trim().is_empty() {
                    let _ = write_greetd_message(
                        stream,
                        &GreetdResponse::Error {
                            error_type: GreetdErrorType::Error,
                            description: "Username must not be empty".into(),
                        },
                    );
                    continue;
                }
                pending_user = Some(username);
                authed_pass = None;
                let _ = write_greetd_message(
                    stream,
                    &GreetdResponse::AuthMessage {
                        auth_message_type: AuthMessageType::Secret,
                        auth_message: "Password:".into(),
                    },
                );
            }
            GreetdRequest::PostAuthMessageResponse { response } => {
                let Some(ref user) = pending_user else {
                    let _ = write_greetd_message(
                        stream,
                        &GreetdResponse::Error {
                            error_type: GreetdErrorType::Error,
                            description: "No active login session".into(),
                        },
                    );
                    continue;
                };
                let pass = response.unwrap_or_default();
                match verify_fn(user, &pass) {
                    Ok(()) => {
                        authed_pass = Some(pass);
                        let _ = write_greetd_message(stream, &GreetdResponse::Success);
                    }
                    Err(msg) => {
                        authed_pass = None;
                        let _ = write_greetd_message(
                            stream,
                            &GreetdResponse::Error {
                                error_type: GreetdErrorType::AuthError,
                                description: msg,
                            },
                        );
                    }
                }
            }
            GreetdRequest::StartSession { cmd, env } => {
                let (Some(user), Some(pass)) = (pending_user.clone(), authed_pass.clone()) else {
                    let _ = write_greetd_message(
                        stream,
                        &GreetdResponse::Error {
                            error_type: GreetdErrorType::AuthError,
                            description: "Session is not authenticated".into(),
                        },
                    );
                    continue;
                };
                if cmd.is_empty() {
                    let _ = write_greetd_message(
                        stream,
                        &GreetdResponse::Error {
                            error_type: GreetdErrorType::Error,
                            description: "Session command is empty".into(),
                        },
                    );
                    continue;
                }
                let parsed_env: Vec<(String, String)> = env
                    .into_iter()
                    .filter_map(|e| e.split_once('=').map(|(k, v)| (k.to_owned(), v.to_owned())))
                    .collect();
                let _ = write_greetd_message(stream, &GreetdResponse::Success);
                return Some(PendingLogin {
                    username: user,
                    password: pass,
                    cmd,
                    env: parsed_env,
                });
            }
            GreetdRequest::CancelSession => {
                pending_user = None;
                authed_pass = None;
                let _ = write_greetd_message(stream, &GreetdResponse::Success);
            }
        }
    }
}

fn find_session_by_id(id: &str) -> Option<DesktopSession> {
    let all = sessions::discover_sessions();
    all.iter()
        .find(|s| s.id.eq_ignore_ascii_case(id) || s.name.eq_ignore_ascii_case(id))
        .cloned()
        .or_else(|| all.into_iter().next())
}

fn launch_authenticated_session(
    cfg: &LoginConfig,
    username: &str,
    password: Option<&str>,
    cmd: &[String],
    env: &[(String, String)],
) -> Result<(), String> {
    let account = lookup_passwd_user(username)
        .ok_or_else(|| format!("User '{username}' not found in /etc/passwd"))?;

    let session_type = env
        .iter()
        .find(|(k, _)| k == "XDG_SESSION_TYPE")
        .map(|(_, v)| v.as_str())
        .unwrap_or("wayland");
    let session_desktop = env
        .iter()
        .find(|(k, _)| k == "XDG_SESSION_DESKTOP")
        .map(|(_, v)| v.as_str())
        .unwrap_or(cfg.default_session.as_str());

    let service = if password.is_some() {
        cfg.pam_service.as_str()
    } else {
        cfg.pam_autologin_service.as_str()
    };

    let pam = PamSession::open(&PamSessionParams {
        service,
        fallback_service: "login",
        username,
        password,
        vt: cfg.vt,
        session_class: "user",
        session_type,
        session_desktop,
    })?;

    // Save last logged-in user and session for next greeter start.
    let state = LoginState {
        last_user: Some(username.to_owned()),
        last_session: Some(session_desktop.to_owned()),
    };
    let _ = state.save(&cfg.state_file);

    let _ = vt::activate_vt(cfg.vt);
    let pid = spawn_session_process(&account, cfg.vt, &pam, cmd, env)?;
    wait_for_pid_or_stop(pid);
    pam.close();
    vt::restore_vt_text_mode(cfg.vt);
    Ok(())
}

fn run_greeter_cycle(cfg: &LoginConfig, self_exe: &Path) -> Result<Option<PendingLogin>, String> {
    let greeter_acc = resolve_greeter_account(&cfg.greeter_user)
        .ok_or_else(|| format!("No greeter user '{}' found in /etc/passwd", cfg.greeter_user))?;

    fs::create_dir_all(RUNTIME_DIR)
        .map_err(|e| format!("Cannot create {RUNTIME_DIR}: {e}"))?;
    let sock_path = PathBuf::from(RUNTIME_DIR).join("greeter.sock");
    let _ = fs::remove_file(&sock_path);

    let listener = UnixListener::bind(&sock_path)
        .map_err(|e| format!("Failed to bind {}: {e}", sock_path.display()))?;
    let _ = fs::set_permissions(&sock_path, fs::Permissions::from_mode(0o600));
    if let Ok(c_sock) = CString::new(sock_path.to_string_lossy().as_ref()) {
        unsafe {
            let _ = libc::chown(c_sock.as_ptr(), greeter_acc.uid, greeter_acc.gid);
        }
    }
    let _ = listener.set_nonblocking(true);

    let pam = PamSession::open(&PamSessionParams {
        service: &cfg.pam_autologin_service,
        fallback_service: "login",
        username: &greeter_acc.username,
        password: None,
        vt: cfg.vt,
        session_class: "greeter",
        session_type: "wayland",
        session_desktop: "rustma-login",
    })?;

    let greeter_argv = build_greeter_command(cfg, self_exe)?;
    let extra_env = vec![
        (
            DAEMON_SOCK_ENV.to_owned(),
            sock_path.to_string_lossy().into_owned(),
        ),
        (
            "RUSTMA_LOGIN_STATE".to_owned(),
            cfg.state_file.to_string_lossy().into_owned(),
        ),
    ];

    let _ = vt::activate_vt(cfg.vt);
    let greeter_pid = spawn_session_process(&greeter_acc, cfg.vt, &pam, &greeter_argv, &extra_env)?;

    let mut pending: Option<PendingLogin> = None;
    let mut status: libc::c_int = 0;

    while !STOP_DAEMON.load(Ordering::SeqCst) {
        // Check if greeter compositor exited.
        let rc = unsafe { libc::waitpid(greeter_pid, &mut status, libc::WNOHANG) };
        if rc == greeter_pid || rc < 0 {
            break;
        }

        match listener.accept() {
            Ok((mut stream, _)) => {
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_read_timeout(Some(Duration::from_secs(60)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
                if let Some(login) = handle_greeter_connection(&mut stream, |user, pass| {
                    // Verify password with PAM immediately before approving StartSession.
                    let check = PamSession::open(&PamSessionParams {
                        service: &cfg.pam_service,
                        fallback_service: "login",
                        username: user,
                        password: Some(pass),
                        vt: cfg.vt,
                        session_class: "background",
                        session_type: "unspecified",
                        session_desktop: "rustma-login",
                    });
                    match check {
                        Ok(sess) => {
                            sess.close();
                            Ok(())
                        }
                        Err(e) => Err(e),
                    }
                }) {
                    pending = Some(login);
                    break;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(_) => {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }

    // Wait briefly for greeter to exit on its own after SessionStarted, then terminate cleanly.
    let mut exited = false;
    for _ in 0..25 {
        let rc = unsafe { libc::waitpid(greeter_pid, &mut status, libc::WNOHANG) };
        if rc == greeter_pid || rc < 0 {
            exited = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(80));
    }
    if !exited {
        unsafe {
            libc::kill(greeter_pid, libc::SIGTERM);
        }
        std::thread::sleep(Duration::from_millis(250));
        if unsafe { libc::waitpid(greeter_pid, &mut status, libc::WNOHANG) } == 0 {
            unsafe {
                libc::kill(greeter_pid, libc::SIGKILL);
                libc::waitpid(greeter_pid, &mut status, 0);
            }
        }
    }

    let _ = fs::remove_file(&sock_path);
    pam.close();
    vt::restore_vt_text_mode(cfg.vt);
    Ok(pending)
}

/// Main entrypoint for `rustma-login-manager --daemon`.
pub fn run_daemon(config_path: Option<&Path>) -> i32 {
    if unsafe { libc::geteuid() } != 0 {
        eprintln!(
            "rustma-login-manager --daemon must run as root (via rustma-login-manager.service)"
        );
        return 1;
    }

    unsafe {
        libc::signal(libc::SIGTERM, handle_stop_sig as *const () as libc::sighandler_t);
        libc::signal(libc::SIGINT, handle_stop_sig as *const () as libc::sighandler_t);
        libc::signal(libc::SIGPIPE, libc::SIG_IGN);
    }

    let self_exe = std::env::current_exe()
        .unwrap_or_else(|_| PathBuf::from("/usr/bin/rustma-login-manager"));
    let cfg = LoginConfig::load(config_path);
    let mut try_autologin = cfg.autologin_user.is_some();

    while !STOP_DAEMON.load(Ordering::SeqCst) {
        if try_autologin {
            try_autologin = cfg.autologin_relogin;
            if let Some(ref user) = cfg.autologin_user {
                if let Some(sess) = find_session_by_id(&cfg.autologin_session) {
                    let argv = split_exec_command(&sess.exec);
                    let mut env = vec![
                        ("XDG_SESSION_TYPE".into(), sess.kind.xdg_session_type().into()),
                        ("XDG_SESSION_DESKTOP".into(), sess.id.clone()),
                    ];
                    if !sess.desktop_names.is_empty() {
                        env.push(("XDG_CURRENT_DESKTOP".into(), sess.desktop_names.join(":")));
                    }
                    if let Err(e) = launch_authenticated_session(&cfg, user, None, &argv, &env) {
                        eprintln!("rustma-login-manager: autologin for '{user}' failed: {e}");
                    }
                    continue;
                } else {
                    eprintln!(
                        "rustma-login-manager: autologin session '{}' not found, falling back to greeter",
                        cfg.autologin_session
                    );
                }
            }
        }

        match run_greeter_cycle(&cfg, &self_exe) {
            Ok(Some(login)) => {
                if let Err(e) = launch_authenticated_session(
                    &cfg,
                    &login.username,
                    Some(&login.password),
                    &login.cmd,
                    &login.env,
                ) {
                    eprintln!(
                        "rustma-login-manager: session launch for '{}' failed: {e}",
                        login.username
                    );
                    std::thread::sleep(Duration::from_secs(1));
                }
            }
            Ok(None) => {
                if !STOP_DAEMON.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(500));
                }
            }
            Err(e) => {
                eprintln!("rustma-login-manager: greeter cycle failed: {e}");
                std::thread::sleep(Duration::from_secs(2));
            }
        }
    }

    let _ = fs::remove_file(Path::new(RUNTIME_DIR).join("greeter.sock"));
    0
}

#[allow(dead_code)]
fn _keep_child_type(_: Option<Child>, _: Option<Command>, _: Stdio) {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::authenticate_greetd_stream as authenticate_over_stream;
    use crate::sessions::SessionKind;
    use std::os::unix::net::UnixStream;

    #[test]
    fn daemon_greeter_ipc_full_handshake_and_auth_retry() {
        let (mut client, mut server) = UnixStream::pair().expect("socketpair");

        let handle = std::thread::spawn(move || {
            handle_greeter_connection(&mut server, |user, pass| {
                if user == "evgeniy" && pass == "secret123" {
                    Ok(())
                } else {
                    Err("Incorrect password".into())
                }
            })
        });

        let session = DesktopSession {
            id: "plasma-mobile-rust".into(),
            name: "Plasma Mobile (Rust)".into(),
            exec: "/usr/bin/start-plasma-mobile-rust".into(),
            comment: String::new(),
            kind: SessionKind::Wayland,
            desktop_names: vec!["KDE".into(), "Rustma".into()],
            source_path: PathBuf::from("/usr/share/wayland-sessions/plasma-mobile-rust.desktop"),
        };

        // First attempt with wrong password must fail cleanly.
        let err = authenticate_over_stream(&mut client, "evgeniy", "badpass", &session)
            .expect_err("wrong password must be rejected");
        assert!(err.0.contains("Incorrect password"));

        // Second attempt on the same connection with valid password succeeds and starts session.
        let outcome = authenticate_over_stream(&mut client, "evgeniy", "secret123", &session)
            .expect("valid password must succeed");
        assert_eq!(outcome, crate::auth::AuthOutcome::SessionStarted);

        let login = handle
            .join()
            .expect("server thread joined")
            .expect("server received PendingLogin");
        assert_eq!(login.username, "evgeniy");
        assert_eq!(login.password, "secret123");
        assert_eq!(login.cmd, vec!["/usr/bin/start-plasma-mobile-rust"]);
        assert!(login
            .env
            .iter()
            .any(|(k, v)| k == "XDG_SESSION_DESKTOP" && v == "plasma-mobile-rust"));
    }
}
