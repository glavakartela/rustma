// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Real PAM + `systemd-logind` session lifecycle manager for the Display Manager.
//!
//! Uses `dlopen("libpam.so.0")` so no extra C build headers are required, and
//! executes the full Display Manager PAM flow:
//! 1. `pam_start` (with service `"rustma-login"` / `"rustma-autologin"`, falling back to `"login"`)
//! 2. `pam_set_item(PAM_TTY, "/dev/tty<vt>")`
//! 3. `pam_putenv("XDG_SEAT=seat0")`, `XDG_VTNR`, `XDG_SESSION_TYPE`, `XDG_SESSION_CLASS`, `XDG_SESSION_DESKTOP`
//! 4. `pam_authenticate` (skipped for autologin and greeter sessions) + `pam_acct_mgmt`
//! 5. `pam_setcred(PAM_ESTABLISH_CRED)` + `pam_open_session` (triggers `pam_systemd.so` -> registers seat0 & `/run/user/<uid>`)
//! 6. `pam_getenvlist` (forwards PAM environment into the launched DE session)
//! 7. On session exit: `pam_close_session` + `pam_setcred(PAM_DELETE_CRED)` + `pam_end`

use std::ffi::{c_char, c_int, c_void, CStr, CString};

const PAM_SUCCESS: c_int = 0;
const PAM_PROMPT_ECHO_OFF: c_int = 1;
const PAM_PROMPT_ECHO_ON: c_int = 2;
const PAM_ERROR_MSG: c_int = 3;
const PAM_TEXT_INFO: c_int = 4;
const PAM_CONV_ERR: c_int = 19;

const PAM_TTY: c_int = 3;
const PAM_ESTABLISH_CRED: c_int = 0x0002;
const PAM_DELETE_CRED: c_int = 0x0004;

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

type PamStartFn = unsafe extern "C" fn(
    service: *const c_char,
    user: *const c_char,
    conv: *const PamConv,
    pamh: *mut *mut c_void,
) -> c_int;
type PamSimpleFn = unsafe extern "C" fn(pamh: *mut c_void, flags: c_int) -> c_int;
type PamSetItemFn =
    unsafe extern "C" fn(pamh: *mut c_void, item_type: c_int, item: *const c_void) -> c_int;
type PamPutEnvFn = unsafe extern "C" fn(pamh: *mut c_void, name_value: *const c_char) -> c_int;
type PamGetEnvListFn = unsafe extern "C" fn(pamh: *mut c_void) -> *mut *mut c_char;
type PamStrErrorFn = unsafe extern "C" fn(pamh: *mut c_void, errnum: c_int) -> *const c_char;

struct ConvData {
    username: CString,
    password: CString,
}

unsafe extern "C" fn pam_conversation(
    num_msg: c_int,
    msg: *mut *const PamMessage,
    resp: *mut *mut PamResponse,
    appdata_ptr: *mut c_void,
) -> c_int {
    if num_msg <= 0 || msg.is_null() || resp.is_null() || appdata_ptr.is_null() {
        return PAM_CONV_ERR;
    }
    let state = &*(appdata_ptr as *const ConvData);
    let count = num_msg as usize;
    let replies = libc::calloc(count, std::mem::size_of::<PamResponse>()) as *mut PamResponse;
    if replies.is_null() {
        return PAM_CONV_ERR;
    }
    for i in 0..count {
        let m = *msg.add(i);
        if m.is_null() {
            continue;
        }
        match (*m).msg_style {
            PAM_PROMPT_ECHO_OFF => {
                (*replies.add(i)).resp = libc::strdup(state.password.as_ptr());
            }
            PAM_PROMPT_ECHO_ON => {
                (*replies.add(i)).resp = libc::strdup(state.username.as_ptr());
            }
            PAM_TEXT_INFO | PAM_ERROR_MSG => {}
            _ => {}
        }
    }
    *resp = replies;
    PAM_SUCCESS
}

/// Active PAM + `systemd-logind` session guard. Automatically closes the PAM
/// session and deletes credentials when dropped.
pub struct PamSession {
    lib: *mut c_void,
    handle: *mut c_void,
    session_open: bool,
    cred_established: bool,
    pam_close_session: PamSimpleFn,
    pam_setcred: PamSimpleFn,
    pam_end: PamSimpleFn,
    env: Vec<(String, String)>,
}

pub struct PamSessionParams<'a> {
    pub service: &'a str,
    pub fallback_service: &'a str,
    pub username: &'a str,
    pub password: Option<&'a str>,
    pub vt: u32,
    pub session_class: &'a str,
    pub session_type: &'a str,
    pub session_desktop: &'a str,
}

impl PamSession {
    /// Opens a full PAM + `systemd-logind` session for `params.username`.
    /// When `params.password` is `Some`, runs `pam_authenticate`; when `None`
    /// (autologin or greeter), skips password auth and opens the session directly.
    pub fn open(params: &PamSessionParams<'_>) -> Result<Self, String> {
        let c_user = CString::new(params.username)
            .map_err(|_| "Username contains null bytes".to_owned())?;
        let c_pass = CString::new(params.password.unwrap_or(""))
            .map_err(|_| "Password contains null bytes".to_owned())?;

        unsafe {
            let mut lib = libc::dlopen(c"libpam.so.0".as_ptr(), libc::RTLD_NOW);
            if lib.is_null() {
                lib = libc::dlopen(c"libpam.so".as_ptr(), libc::RTLD_NOW);
            }
            if lib.is_null() {
                return Err("Cannot load libpam.so.0".to_owned());
            }

            let load_sym = |name: &CStr| -> Result<*mut c_void, String> {
                let p = libc::dlsym(lib, name.as_ptr());
                if p.is_null() {
                    Err(format!("Missing PAM symbol {}", name.to_string_lossy()))
                } else {
                    Ok(p)
                }
            };

            let pam_start: PamStartFn = std::mem::transmute(load_sym(c"pam_start")?);
            let pam_authenticate: PamSimpleFn = std::mem::transmute(load_sym(c"pam_authenticate")?);
            let pam_acct_mgmt: PamSimpleFn = std::mem::transmute(load_sym(c"pam_acct_mgmt")?);
            let pam_setcred: PamSimpleFn = std::mem::transmute(load_sym(c"pam_setcred")?);
            let pam_open_session: PamSimpleFn = std::mem::transmute(load_sym(c"pam_open_session")?);
            let pam_close_session: PamSimpleFn =
                std::mem::transmute(load_sym(c"pam_close_session")?);
            let pam_end: PamSimpleFn = std::mem::transmute(load_sym(c"pam_end")?);
            let pam_set_item: PamSetItemFn = std::mem::transmute(load_sym(c"pam_set_item")?);
            let pam_putenv: PamPutEnvFn = std::mem::transmute(load_sym(c"pam_putenv")?);
            let pam_getenvlist: PamGetEnvListFn = std::mem::transmute(load_sym(c"pam_getenvlist")?);
            let pam_strerror: PamStrErrorFn = std::mem::transmute(load_sym(c"pam_strerror")?);

            let mut conv_data = ConvData {
                username: c_user.clone(),
                password: c_pass,
            };
            let conv = PamConv {
                conv: Some(pam_conversation),
                appdata_ptr: (&mut conv_data as *mut ConvData).cast::<c_void>(),
            };

            // Prefer custom /etc/pam.d/<service> if installed, otherwise fall back to "login".
            let chosen_service = if std::path::Path::new(&format!("/etc/pam.d/{}", params.service))
                .is_file()
            {
                params.service
            } else {
                params.fallback_service
            };
            let c_service = CString::new(chosen_service)
                .map_err(|_| "Invalid PAM service name".to_owned())?;

            let mut handle: *mut c_void = std::ptr::null_mut();
            let rc = pam_start(c_service.as_ptr(), c_user.as_ptr(), &conv, &mut handle);
            if rc != PAM_SUCCESS || handle.is_null() {
                if !handle.is_null() {
                    pam_end(handle, rc);
                }
                libc::dlclose(lib);
                return Err(format!("pam_start({chosen_service}) failed ({rc})"));
            }

            let err_msg = |step: &str, code: c_int| -> String {
                let ptr = pam_strerror(handle, code);
                let text = if ptr.is_null() {
                    format!("code {code}")
                } else {
                    CStr::from_ptr(ptr).to_string_lossy().into_owned()
                };
                format!("{step}: {text}")
            };

            let tty_str = CString::new(format!("/dev/tty{}", params.vt)).unwrap();
            let _ = pam_set_item(handle, PAM_TTY, tty_str.as_ptr().cast::<c_void>());

            // Populate XDG_* in PAM env BEFORE pam_open_session so pam_systemd.so
            // creates a real seat0 graphical/greeter session and /run/user/<uid>.
            let pam_vars = [
                "XDG_SEAT=seat0".to_owned(),
                format!("XDG_VTNR={}", params.vt),
                format!("XDG_SESSION_CLASS={}", params.session_class),
                format!("XDG_SESSION_TYPE={}", params.session_type),
                format!("XDG_SESSION_DESKTOP={}", params.session_desktop),
            ];
            for entry in &pam_vars {
                if let Ok(c_entry) = CString::new(entry.as_str()) {
                    let _ = pam_putenv(handle, c_entry.as_ptr());
                }
            }

            if params.password.is_some() {
                let auth_rc = pam_authenticate(handle, 0);
                if auth_rc != PAM_SUCCESS {
                    let msg = err_msg("Authentication failed", auth_rc);
                    pam_end(handle, auth_rc);
                    libc::dlclose(lib);
                    return Err(msg);
                }
            }

            let acct_rc = pam_acct_mgmt(handle, 0);
            if acct_rc != PAM_SUCCESS {
                let msg = err_msg("Account validation failed", acct_rc);
                pam_end(handle, acct_rc);
                libc::dlclose(lib);
                return Err(msg);
            }

            let cred_rc = pam_setcred(handle, PAM_ESTABLISH_CRED);
            if cred_rc != PAM_SUCCESS {
                let msg = err_msg("pam_setcred failed", cred_rc);
                pam_end(handle, cred_rc);
                libc::dlclose(lib);
                return Err(msg);
            }

            let open_rc = pam_open_session(handle, 0);
            if open_rc != PAM_SUCCESS {
                let msg = err_msg("pam_open_session failed", open_rc);
                let _ = pam_setcred(handle, PAM_DELETE_CRED);
                pam_end(handle, open_rc);
                libc::dlclose(lib);
                return Err(msg);
            }

            // Collect PAM-provided environment (includes XDG_RUNTIME_DIR, XDG_SESSION_ID, etc.).
            let mut env = Vec::new();
            let list = pam_getenvlist(handle);
            if !list.is_null() {
                let mut i = 0usize;
                loop {
                    let item = *list.add(i);
                    if item.is_null() {
                        break;
                    }
                    let s = CStr::from_ptr(item).to_string_lossy();
                    if let Some((k, v)) = s.split_once('=') {
                        env.push((k.to_owned(), v.to_owned()));
                    }
                    libc::free(item.cast::<c_void>());
                    i += 1;
                }
                libc::free(list.cast::<c_void>());
            }

            Ok(Self {
                lib,
                handle,
                session_open: true,
                cred_established: true,
                pam_close_session,
                pam_setcred,
                pam_end,
                env,
            })
        }
    }

    /// Environment variables exported by PAM modules (e.g. `XDG_RUNTIME_DIR`, `XDG_SESSION_ID`).
    pub fn env(&self) -> &[(String, String)] {
        &self.env
    }

    pub fn close(mut self) {
        self.close_inner();
    }

    fn close_inner(&mut self) {
        if self.handle.is_null() {
            return;
        }
        unsafe {
            let mut status = PAM_SUCCESS;
            if self.session_open {
                status = (self.pam_close_session)(self.handle, 0);
                self.session_open = false;
            }
            if self.cred_established {
                let _ = (self.pam_setcred)(self.handle, PAM_DELETE_CRED);
                self.cred_established = false;
            }
            let _ = (self.pam_end)(self.handle, status);
            self.handle = std::ptr::null_mut();
            if !self.lib.is_null() {
                libc::dlclose(self.lib);
                self.lib = std::ptr::null_mut();
            }
        }
    }
}

impl Drop for PamSession {
    fn drop(&mut self) {
        self.close_inner();
    }
}
