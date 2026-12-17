// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Real ModemManager1 D-Bus integration for Voice calls and SMS messaging.
//! Honestly reports when no cellular modem is detected — never fakes calls or SMS delivery.

use std::collections::HashMap;
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

const MM_SERVICE: &str = "org.freedesktop.ModemManager1";
const MM_ROOT_PATH: &str = "/org/freedesktop/ModemManager1";
const DBUS_OBJECT_MANAGER: &str = "org.freedesktop.DBus.ObjectManager";
const MM_VOICE_IFACE: &str = "org.freedesktop.ModemManager1.Modem.Voice";
const MM_CALL_IFACE: &str = "org.freedesktop.ModemManager1.Call";
const MM_MESSAGING_IFACE: &str = "org.freedesktop.ModemManager1.Modem.Messaging";
const MM_SMS_IFACE: &str = "org.freedesktop.ModemManager1.Sms";

type ManagedObjects = HashMap<OwnedObjectPath, HashMap<String, HashMap<String, OwnedValue>>>;

/// Discovers the first ModemManager modem path implementing `required_iface`.
fn find_modem_with_iface(conn: &Connection, required_iface: &str) -> Option<OwnedObjectPath> {
    let proxy = Proxy::new(conn, MM_SERVICE, MM_ROOT_PATH, DBUS_OBJECT_MANAGER).ok()?;
    let objects: ManagedObjects = proxy.call("GetManagedObjects", &()).ok()?;
    for (path, ifaces) in objects {
        if ifaces.contains_key(required_iface) {
            return Some(path);
        }
    }
    None
}

/// Checks if a ModemManager modem with Voice capability is reachable.
pub fn has_voice_modem() -> bool {
    let Ok(conn) = Connection::system() else {
        return false;
    };
    find_modem_with_iface(&conn, MM_VOICE_IFACE).is_some()
}

/// Checks if a ModemManager modem with Messaging (SMS) capability is reachable.
pub fn has_messaging_modem() -> bool {
    let Ok(conn) = Connection::system() else {
        return false;
    };
    find_modem_with_iface(&conn, MM_MESSAGING_IFACE).is_some()
}

#[derive(Debug, Clone)]
pub enum DialOutcome {
    /// Real call started on ModemManager; contains D-Bus call object path.
    ModemCall { call_path: String },
    /// No cellular modem available or call initiation failed.
    NoModem { reason: String },
}

/// Initiates an outgoing voice call via `org.freedesktop.ModemManager1.Modem.Voice`.
pub fn dial_voice_call(number: &str) -> DialOutcome {
    let conn = match Connection::system() {
        Ok(c) => c,
        Err(_) => {
            return DialOutcome::NoModem {
                reason: "No cellular modem detected".into(),
            };
        }
    };
    let Some(modem_path) = find_modem_with_iface(&conn, MM_VOICE_IFACE) else {
        return DialOutcome::NoModem {
            reason: "No cellular modem detected".into(),
        };
    };

    let voice_proxy = match Proxy::new(&conn, MM_SERVICE, modem_path.as_str(), MM_VOICE_IFACE) {
        Ok(p) => p,
        Err(e) => {
            return DialOutcome::NoModem {
                reason: format!("Modem voice interface error: {e}"),
            };
        }
    };

    let mut props: HashMap<&str, Value<'_>> = HashMap::new();
    props.insert("number", Value::from(number));

    let call_path: OwnedObjectPath = match voice_proxy.call("CreateCall", &(props,)) {
        Ok(p) => p,
        Err(e) => {
            return DialOutcome::NoModem {
                reason: format!("Could not start call: {e}"),
            };
        }
    };

    if let Ok(call_proxy) = Proxy::new(&conn, MM_SERVICE, call_path.as_str(), MM_CALL_IFACE) {
        let _: Result<(), _> = call_proxy.call("Start", &());
    }

    DialOutcome::ModemCall {
        call_path: call_path.to_string(),
    }
}

/// Hangs up an active ModemManager voice call.
pub fn hangup_voice_call(call_path: &str) {
    if call_path.is_empty() {
        return;
    }
    if let Ok(conn) = Connection::system() {
        if let Ok(proxy) = Proxy::new(&conn, MM_SERVICE, call_path, MM_CALL_IFACE) {
            let _: Result<(), _> = proxy.call("Hangup", &());
        }
    }
}

/// Sends DTMF tone(s) on an active ModemManager voice call.
pub fn send_dtmf(call_path: &str, dtmf: &str) {
    if call_path.is_empty() || dtmf.is_empty() {
        return;
    }
    if let Ok(conn) = Connection::system() {
        if let Ok(proxy) = Proxy::new(&conn, MM_SERVICE, call_path, MM_CALL_IFACE) {
            let _: Result<(), _> = proxy.call("SendDtmf", &(dtmf,));
        }
    }
}

#[derive(Debug, Clone)]
pub enum SmsOutcome {
    SentViaModem,
    NoModem { reason: String },
}

/// Sends an SMS via `org.freedesktop.ModemManager1.Modem.Messaging`.
/// Honestly reports `NoModem` if no cellular modem is available.
pub fn send_sms(number: &str, text: &str) -> SmsOutcome {
    let conn = match Connection::system() {
        Ok(c) => c,
        Err(_) => {
            return SmsOutcome::NoModem {
                reason: "No cellular modem detected".into(),
            };
        }
    };
    let Some(modem_path) = find_modem_with_iface(&conn, MM_MESSAGING_IFACE) else {
        return SmsOutcome::NoModem {
            reason: "No cellular modem detected".into(),
        };
    };

    let msg_proxy = match Proxy::new(&conn, MM_SERVICE, modem_path.as_str(), MM_MESSAGING_IFACE) {
        Ok(p) => p,
        Err(e) => {
            return SmsOutcome::NoModem {
                reason: format!("Modem messaging interface error: {e}"),
            };
        }
    };

    let mut props: HashMap<&str, Value<'_>> = HashMap::new();
    props.insert("number", Value::from(number));
    props.insert("text", Value::from(text));

    let sms_path: OwnedObjectPath = match msg_proxy.call("Create", &(props,)) {
        Ok(p) => p,
        Err(e) => {
            return SmsOutcome::NoModem {
                reason: format!("Could not create SMS: {e}"),
            };
        }
    };

    let outcome = match Proxy::new(&conn, MM_SERVICE, sms_path.as_str(), MM_SMS_IFACE) {
        Ok(sms_proxy) => match sms_proxy.call::<_, _, ()>("Send", &()) {
            Ok(()) => SmsOutcome::SentViaModem,
            Err(e) => SmsOutcome::NoModem {
                reason: format!("Could not send SMS: {e}"),
            },
        },
        Err(e) => SmsOutcome::NoModem {
            reason: format!("SMS proxy error: {e}"),
        },
    };
    outcome
}
