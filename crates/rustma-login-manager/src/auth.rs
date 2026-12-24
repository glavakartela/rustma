// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Authentication backends:
//! 1. Full `greetd` IPC client over `$GREETD_SOCK` (length-prefixed JSON protocol).
//! 2. Direct PAM verification fallback via `dlopen("libpam.so.0")` when `$GREETD_SOCK` is unset.
//! 3. Safe `--test-mode` verification for UI preview and automated testing.

use crate::sessions::{split_exec_command, DesktopSession};
use serde::{Deserialize, Serialize};
use std::ffi::{c_char, c_int, c_void, CString};
use std::fmt;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;

const MAX_IPC_FRAME_BYTES: usize = 1024 * 1024;

/// Result of a successful authentication flow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthOutcome {
    /// `greetd` accepted the session launch; the greeter should exit cleanly.
    SessionStarted,
    /// `--test-mode` accepted the credentials without modifying the active session.
    TestSuccess {
        username: String,
        session_name: String,
    },
    /// PAM verified credentials directly (no `GREETD_SOCK` available to hand off VT).
    VerifiedOnly { message: String },
}

/// User-facing authentication error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthError(pub String);

impl fmt::Display for AuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for AuthError {}

/// Request messages sent to `greetd` over `$GREETD_SOCK`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum GreetdRequest {
    CreateSession {
        username: String,
    },
    PostAuthMessageResponse {
        #[serde(skip_serializing_if = "Option::is_none")]
        response: Option<String>,
    },
    StartSession {
        cmd: Vec<String>,
        env: Vec<String>,
    },
    CancelSession,
}

/// Error kind returned by `greetd`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GreetdErrorType {
    AuthError,
    Error,
}

/// Prompt category sent by `greetd` during PAM conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthMessageType {
    Visible,
    Secret,
    Info,
    Error,
}

/// Response messages received from `greetd`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum GreetdResponse {
    Success,
    Error {
        error_type: GreetdErrorType,
        description: String,
    },
    AuthMessage {
        auth_message_type: AuthMessageType,
        auth_message: String,
    },
}

/// Writes one length-prefixed JSON message to a `greetd` IPC stream.
pub fn write_greetd_message<W: Write, T: Serialize>(
    stream: &mut W,
    message: &T,
) -> Result<(), AuthError> {
    let payload = serde_json::to_vec(message)
        .map_err(|err| AuthError(format!("Failed to encode greetd request: {err}")))?;
    let len = u32::try_from(payload.len())
        .map_err(|_| AuthError("greetd request payload is too large".to_owned()))?;
    stream
        .write_all(&len.to_ne_bytes())
        .map_err(|err| AuthError(format!("Failed to write greetd frame length: {err}")))?;
    stream
        .write_all(&payload)
        .map_err(|err| AuthError(format!("Failed to write greetd frame body: {err}")))?;
    stream
        .flush()
        .map_err(|err| AuthError(format!("Failed to flush greetd stream: {err}")))?;
    Ok(())
}

/// Reads one length-prefixed JSON message from a `greetd` IPC stream.
pub fn read_greetd_message<R: Read, T: for<'de> Deserialize<'de>>(
    stream: &mut R,
) -> Result<T, AuthError> {
    let mut len_buf = [0u8; 4];
    stream
        .read_exact(&mut len_buf)
        .map_err(|err| AuthError(format!("Failed to read greetd response length: {err}")))?;
    let len = u32::from_ne_bytes(len_buf) as usize;
    if len == 0 || len > MAX_IPC_FRAME_BYTES {
        return Err(AuthError(format!(
            "Invalid greetd IPC frame size ({len} bytes)"
        )));
    }
    let mut payload = vec![0u8; len];
    stream
        .read_exact(&mut payload)
        .map_err(|err| AuthError(format!("Failed to read greetd response body: {err}")))?;
    serde_json::from_slice(&payload)
        .map_err(|err| AuthError(format!("Invalid JSON from greetd: {err}")))
}

fn roundtrip_greetd<S: Read + Write>(
    stream: &mut S,
    request: &GreetdRequest,
) -> Result<GreetdResponse, AuthError> {
    write_greetd_message(stream, request)?;
    read_greetd_message(stream)
}

fn cancel_greetd_session<S: Read + Write>(stream: &mut S) {
    let _ = roundtrip_greetd(stream, &GreetdRequest::CancelSession);
}

fn build_session_env(session: &DesktopSession) -> Vec<String> {
    let mut env = vec![
        format!("XDG_SESSION_TYPE={}", session.kind.xdg_session_type()),
        format!("XDG_SESSION_DESKTOP={}", session.id),
    ];
    if !session.desktop_names.is_empty() {
        env.push(format!(
            "XDG_CURRENT_DESKTOP={}",
            session.desktop_names.join(":")
        ));
    }
    env
}

/// Performs a full Display Manager / `greetd` authentication and session start handshake on an open stream.
pub fn authenticate_greetd_stream<S: Read + Write>(
    stream: &mut S,
    username: &str,
    password: &str,
    session: &DesktopSession,
) -> Result<AuthOutcome, AuthError> {
    let cmd = split_exec_command(&session.exec);
    if cmd.is_empty() {
        return Err(AuthError(format!(
            "Selected session '{}' has an empty Exec command",
            session.name
        )));
    }

    let mut response = roundtrip_greetd(
        stream,
        &GreetdRequest::CreateSession {
            username: username.to_owned(),
        },
    )?;

    let mut password_sent = false;
    let mut steps = 0usize;

    loop {
        steps += 1;
        if steps > 16 {
            cancel_greetd_session(stream);
            return Err(AuthError(
                "Authentication aborted: too many PAM prompts from greetd".to_owned(),
            ));
        }

        match response {
            GreetdResponse::Success => break,
            GreetdResponse::Error {
                error_type,
                description,
            } => {
                cancel_greetd_session(stream);
                let msg = if !description.trim().is_empty() {
                    description
                } else if error_type == GreetdErrorType::AuthError {
                    "Incorrect password".to_owned()
                } else {
                    "Authentication failed".to_owned()
                };
                return Err(AuthError(msg));
            }
            GreetdResponse::AuthMessage {
                auth_message_type,
                auth_message,
            } => {
                let answer = match auth_message_type {
                    AuthMessageType::Secret => {
                        if password_sent {
                            cancel_greetd_session(stream);
                            return Err(AuthError("Incorrect password".to_owned()));
                        }
                        password_sent = true;
                        Some(password.to_owned())
                    }
                    AuthMessageType::Visible => {
                        if auth_message.to_ascii_lowercase().contains("user")
                            || auth_message.to_ascii_lowercase().contains("login")
                        {
                            Some(username.to_owned())
                        } else {
                            Some(password.to_owned())
                        }
                    }
                    AuthMessageType::Info | AuthMessageType::Error => None,
                };

                response = roundtrip_greetd(
                    stream,
                    &GreetdRequest::PostAuthMessageResponse { response: answer },
                )?;
            }
        }
    }

    let start_resp = roundtrip_greetd(
        stream,
        &GreetdRequest::StartSession {
            cmd,
            env: build_session_env(session),
        },
    )?;

    match start_resp {
        GreetdResponse::Success => Ok(AuthOutcome::SessionStarted),
        GreetdResponse::Error { description, .. } => {
            cancel_greetd_session(stream);
            let msg = if description.trim().is_empty() {
                format!("Failed to start session '{}'", session.name)
            } else {
                format!("Failed to start session: {description}")
            };
            Err(AuthError(msg))
        }
        GreetdResponse::AuthMessage { auth_message, .. } => {
            cancel_greetd_session(stream);
            Err(AuthError(format!(
                "Unexpected authentication prompt while starting session: {auth_message}"
            )))
        }
    }
}

fn authenticate_greetd(
    sock_path: &Path,
    username: &str,
    password: &str,
    session: &DesktopSession,
) -> Result<AuthOutcome, AuthError> {
    let mut stream = UnixStream::connect(sock_path).map_err(|err| {
        AuthError(format!(
            "Unable to connect to greetd socket {}: {err}",
            sock_path.display()
        ))
    })?;
    authenticate_greetd_stream(&mut stream, username, password, session)
}

// --- Direct PAM verification fallback via dlopen("libpam.so.0") ---

const PAM_SUCCESS: c_int = 0;
const PAM_PROMPT_ECHO_OFF: c_int = 1;
const PAM_PROMPT_ECHO_ON: c_int = 2;
const PAM_ERROR_MSG: c_int = 3;
const PAM_TEXT_INFO: c_int = 4;
const PAM_AUTH_ERR: c_int = 7;
const PAM_USER_UNKNOWN: c_int = 10;
const PAM_MAXTRIES: c_int = 11;
const PAM_NEW_AUTHTOK_REQD: c_int = 12;
const PAM_ACCT_EXPIRED: c_int = 13;
const PAM_CONV_ERR: c_int = 19;

#[repr(C)]
struct PamMessage {
    msg_style: c_int,
    msg: *const c_char,
}

#[repr(C)]
struct PamResponse {
    resp: *mut c_char,
    resp_retcode: c_int,
}

type PamConvFn = unsafe extern "C" fn(
    num_msg: c_int,
    msg: *mut *const PamMessage,
    resp: *mut *mut PamResponse,
    appdata_ptr: *mut c_void,
) -> c_int;

#[repr(C)]
struct PamConv {
    conv: Option<PamConvFn>,
    appdata_ptr: *mut c_void,
}

struct PamConvState {
    username: CString,
    password: CString,
}

unsafe extern "C" fn pam_conv_callback(
    num_msg: c_int,
    msg: *mut *const PamMessage,
    resp: *mut *mut PamResponse,
    appdata_ptr: *mut c_void,
) -> c_int {
    if num_msg <= 0 || msg.is_null() || resp.is_null() || appdata_ptr.is_null() {
        return PAM_CONV_ERR;
    }

    let state = &*(appdata_ptr as *const PamConvState);
    let count = num_msg as usize;
    let replies = libc::calloc(count, std::mem::size_of::<PamResponse>()) as *mut PamResponse;
    if replies.is_null() {
        return PAM_CONV_ERR;
    }

    for i in 0..count {
        let message_ptr = *msg.add(i);
        if message_ptr.is_null() {
            continue;
        }
        let style = (*message_ptr).msg_style;
        let reply = &mut *replies.add(i);
        reply.resp_retcode = 0;
        match style {
            PAM_PROMPT_ECHO_OFF => {
                let dup = libc::strdup(state.password.as_ptr());
                if dup.is_null() {
                    for j in 0..i {
                        libc::free((*replies.add(j)).resp as *mut c_void);
                    }
                    libc::free(replies as *mut c_void);
                    return PAM_CONV_ERR;
                }
                reply.resp = dup;
            }
            PAM_PROMPT_ECHO_ON => {
                let dup = libc::strdup(state.username.as_ptr());
                if dup.is_null() {
                    for j in 0..i {
                        libc::free((*replies.add(j)).resp as *mut c_void);
                    }
                    libc::free(replies as *mut c_void);
                    return PAM_CONV_ERR;
                }
                reply.resp = dup;
            }
            PAM_ERROR_MSG | PAM_TEXT_INFO => {
                reply.resp = std::ptr::null_mut();
            }
            _ => {
                for j in 0..i {
                    libc::free((*replies.add(j)).resp as *mut c_void);
                }
                libc::free(replies as *mut c_void);
                return PAM_CONV_ERR;
            }
        }
    }

    *resp = replies;
    PAM_SUCCESS
}

type PamStartFn = unsafe extern "C" fn(
    service_name: *const c_char,
    user: *const c_char,
    pam_conversation: *const PamConv,
    pamh: *mut *mut c_void,
) -> c_int;
type PamAuthenticateFn = unsafe extern "C" fn(pamh: *mut c_void, flags: c_int) -> c_int;
type PamAcctMgmtFn = unsafe extern "C" fn(pamh: *mut c_void, flags: c_int) -> c_int;
type PamEndFn = unsafe extern "C" fn(pamh: *mut c_void, pam_status: c_int) -> c_int;

fn pam_error_message(code: c_int) -> String {
    match code {
        PAM_AUTH_ERR => "Incorrect password".to_owned(),
        PAM_USER_UNKNOWN => "Unknown user account".to_owned(),
        PAM_MAXTRIES => "Too many failed login attempts".to_owned(),
        PAM_NEW_AUTHTOK_REQD => "Password expired and must be changed".to_owned(),
        PAM_ACCT_EXPIRED => "User account has expired".to_owned(),
        _ => format!("PAM authentication failed (code {code})"),
    }
}

fn authenticate_pam(
    username: &str,
    password: &str,
    session: &DesktopSession,
) -> Result<AuthOutcome, AuthError> {
    let c_user = CString::new(username)
        .map_err(|_| AuthError("Username contains invalid null bytes".to_owned()))?;
    let c_pass = CString::new(password)
        .map_err(|_| AuthError("Password contains invalid null bytes".to_owned()))?;

    unsafe {
        let mut lib = libc::dlopen(c"libpam.so.0".as_ptr(), libc::RTLD_NOW);
        if lib.is_null() {
            lib = libc::dlopen(c"libpam.so".as_ptr(), libc::RTLD_NOW);
        }
        if lib.is_null() {
            return Err(AuthError(
                "PAM library (libpam.so.0) is unavailable and GREETD_SOCK is not set".to_owned(),
            ));
        }

        let sym_start = libc::dlsym(lib, c"pam_start".as_ptr());
        let sym_auth = libc::dlsym(lib, c"pam_authenticate".as_ptr());
        let sym_acct = libc::dlsym(lib, c"pam_acct_mgmt".as_ptr());
        let sym_end = libc::dlsym(lib, c"pam_end".as_ptr());

        if sym_start.is_null() || sym_auth.is_null() || sym_acct.is_null() || sym_end.is_null() {
            libc::dlclose(lib);
            return Err(AuthError(
                "Required PAM symbols were not found in libpam.so.0".to_owned(),
            ));
        }

        let pam_start: PamStartFn = std::mem::transmute(sym_start);
        let pam_authenticate: PamAuthenticateFn = std::mem::transmute(sym_auth);
        let pam_acct_mgmt: PamAcctMgmtFn = std::mem::transmute(sym_acct);
        let pam_end: PamEndFn = std::mem::transmute(sym_end);

        let mut conv_state = PamConvState {
            username: c_user.clone(),
            password: c_pass,
        };
        let conv = PamConv {
            conv: Some(pam_conv_callback),
            appdata_ptr: (&mut conv_state as *mut PamConvState).cast::<c_void>(),
        };

        let mut handle: *mut c_void = std::ptr::null_mut();
        let start_rc = pam_start(
            c"login".as_ptr(),
            c_user.as_ptr(),
            &conv,
            &mut handle,
        );
        if start_rc != PAM_SUCCESS || handle.is_null() {
            if !handle.is_null() {
                pam_end(handle, start_rc);
            }
            libc::dlclose(lib);
            return Err(AuthError(pam_error_message(start_rc)));
        }

        let auth_rc = pam_authenticate(handle, 0);
        let final_rc = if auth_rc == PAM_SUCCESS {
            pam_acct_mgmt(handle, 0)
        } else {
            auth_rc
        };

        pam_end(handle, final_rc);
        libc::dlclose(lib);

        if final_rc == PAM_SUCCESS {
            Ok(AuthOutcome::VerifiedOnly {
                message: format!(
                    "Credentials verified via PAM for {username} ({}, no greetd socket active)",
                    session.name
                ),
            })
        } else {
            Err(AuthError(pam_error_message(final_rc)))
        }
    }
}

/// Authenticates `username` with `password` and launches `session` via `greetd`,
/// falling back to PAM verification when `$GREETD_SOCK` is unset, or simulated
/// verification when `test_mode` is true.
pub fn authenticate(
    username: &str,
    password: &str,
    session: &DesktopSession,
    test_mode: bool,
) -> Result<AuthOutcome, AuthError> {
    if username.trim().is_empty() {
        return Err(AuthError("No user account selected".to_owned()));
    }
    if password.is_empty() {
        return Err(AuthError("Please enter your password".to_owned()));
    }

    if test_mode {
        if password == "wrong" {
            return Err(AuthError(
                "Incorrect password. Enter 1234 in test mode.".to_owned(),
            ));
        }
        return Ok(AuthOutcome::TestSuccess {
            username: username.to_owned(),
            session_name: session.name.clone(),
        });
    }

    if let Ok(sock) = std::env::var(crate::daemon::DAEMON_SOCK_ENV) {
        let trimmed = sock.trim();
        if !trimmed.is_empty() {
            return authenticate_greetd(Path::new(trimmed), username, password, session);
        }
    }

    if let Ok(sock) = std::env::var("GREETD_SOCK") {
        let trimmed = sock.trim();
        if !trimmed.is_empty() {
            return authenticate_greetd(Path::new(trimmed), username, password, session);
        }
    }

    authenticate_pam(username, password, session)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sessions::SessionKind;
    use std::path::PathBuf;

    fn sample_session() -> DesktopSession {
        DesktopSession {
            id: "plasma-mobile-rust".to_owned(),
            name: "Plasma Mobile (Rust)".to_owned(),
            exec: "/usr/bin/start-plasma-mobile-rust".to_owned(),
            comment: "Rustma session".to_owned(),
            desktop_names: vec!["KDE".to_owned(), "Rustma".to_owned()],
            kind: SessionKind::Wayland,
            source_path: PathBuf::from("/usr/share/wayland-sessions/plasma-mobile-rust.desktop"),
        }
    }

    #[test]
    fn serializes_greetd_requests_according_to_protocol() {
        let create = serde_json::to_value(GreetdRequest::CreateSession {
            username: "alice".to_owned(),
        })
        .unwrap();
        assert_eq!(create["type"], "create_session");
        assert_eq!(create["username"], "alice");

        let reply_some = serde_json::to_value(GreetdRequest::PostAuthMessageResponse {
            response: Some("s3cr3t".to_owned()),
        })
        .unwrap();
        assert_eq!(reply_some["type"], "post_auth_message_response");
        assert_eq!(reply_some["response"], "s3cr3t");

        let reply_none = serde_json::to_value(GreetdRequest::PostAuthMessageResponse {
            response: None,
        })
        .unwrap();
        assert_eq!(reply_none["type"], "post_auth_message_response");
        assert!(reply_none.get("response").is_none());

        let start = serde_json::to_value(GreetdRequest::StartSession {
            cmd: vec!["start-plasma-mobile-rust".to_owned()],
            env: vec!["XDG_SESSION_TYPE=wayland".to_owned()],
        })
        .unwrap();
        assert_eq!(start["type"], "start_session");
        assert_eq!(start["cmd"][0], "start-plasma-mobile-rust");

        let cancel = serde_json::to_value(GreetdRequest::CancelSession).unwrap();
        assert_eq!(cancel["type"], "cancel_session");
    }

    #[test]
    fn deserializes_greetd_responses() {
        let ok: GreetdResponse = serde_json::from_str(r#"{"type":"success"}"#).unwrap();
        assert_eq!(ok, GreetdResponse::Success);

        let err: GreetdResponse = serde_json::from_str(
            r#"{"type":"error","error_type":"auth_error","description":"Bad password"}"#,
        )
        .unwrap();
        assert_eq!(
            err,
            GreetdResponse::Error {
                error_type: GreetdErrorType::AuthError,
                description: "Bad password".to_owned(),
            }
        );

        let prompt: GreetdResponse = serde_json::from_str(
            r#"{"type":"auth_message","auth_message_type":"secret","auth_message":"Password:"}"#,
        )
        .unwrap();
        assert_eq!(
            prompt,
            GreetdResponse::AuthMessage {
                auth_message_type: AuthMessageType::Secret,
                auth_message: "Password:".to_owned(),
            }
        );
    }

    #[test]
    fn greetd_full_handshake_over_unix_socket_pair() {
        let (mut client, mut server) = UnixStream::pair().unwrap();
        let session = sample_session();

        let server_thread = std::thread::spawn(move || {
            let req1: GreetdRequest = read_greetd_message(&mut server).unwrap();
            assert_eq!(
                req1,
                GreetdRequest::CreateSession {
                    username: "alice".to_owned()
                }
            );
            write_greetd_message(
                &mut server,
                &GreetdResponse::AuthMessage {
                    auth_message_type: AuthMessageType::Secret,
                    auth_message: "Password:".to_owned(),
                },
            )
            .unwrap();

            let req2: GreetdRequest = read_greetd_message(&mut server).unwrap();
            assert_eq!(
                req2,
                GreetdRequest::PostAuthMessageResponse {
                    response: Some("1234".to_owned())
                }
            );
            write_greetd_message(&mut server, &GreetdResponse::Success).unwrap();

            let req3: GreetdRequest = read_greetd_message(&mut server).unwrap();
            match req3 {
                GreetdRequest::StartSession { cmd, env } => {
                    assert_eq!(cmd, vec!["/usr/bin/start-plasma-mobile-rust"]);
                    assert!(env.contains(&"XDG_SESSION_TYPE=wayland".to_owned()));
                    assert!(env.contains(&"XDG_CURRENT_DESKTOP=KDE:Rustma".to_owned()));
                }
                other => panic!("expected StartSession, got {other:?}"),
            }
            write_greetd_message(&mut server, &GreetdResponse::Success).unwrap();
        });

        let outcome = authenticate_greetd_stream(&mut client, "alice", "1234", &session).unwrap();
        assert_eq!(outcome, AuthOutcome::SessionStarted);
        server_thread.join().unwrap();
    }

    #[test]
    fn greetd_auth_failure_sends_cancel_session() {
        let (mut client, mut server) = UnixStream::pair().unwrap();
        let session = sample_session();

        let server_thread = std::thread::spawn(move || {
            let _: GreetdRequest = read_greetd_message(&mut server).unwrap();
            write_greetd_message(
                &mut server,
                &GreetdResponse::Error {
                    error_type: GreetdErrorType::AuthError,
                    description: "Authentication failed".to_owned(),
                },
            )
            .unwrap();

            let cancel: GreetdRequest = read_greetd_message(&mut server).unwrap();
            assert_eq!(cancel, GreetdRequest::CancelSession);
            write_greetd_message(&mut server, &GreetdResponse::Success).unwrap();
        });

        let err = authenticate_greetd_stream(&mut client, "alice", "bad", &session).unwrap_err();
        assert_eq!(err.0, "Authentication failed");
        server_thread.join().unwrap();
    }

    #[test]
    fn test_mode_accepts_1234_and_rejects_wrong_and_empty() {
        let session = sample_session();
        assert!(authenticate("alice", "", &session, true).is_err());
        assert!(authenticate("alice", "wrong", &session, true).is_err());
        assert_eq!(
            authenticate("alice", "1234", &session, true).unwrap(),
            AuthOutcome::TestSuccess {
                username: "alice".to_owned(),
                session_name: "Plasma Mobile (Rust)".to_owned(),
            }
        );
    }
}
