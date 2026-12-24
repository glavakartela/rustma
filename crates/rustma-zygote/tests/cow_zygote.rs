// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! End-to-end Linux kernel integration tests for `rustma-zygote`.
//!
//! Verifies:
//! 1. Strictly single-threaded parent (`threads == 1`) with Fontconfig + USAP ready.
//! 2. True `fork()` without `exec()` via both USAP fast path and direct fork path.
//! 3. Per-launch fresh session environment (`WAYLAND_DISPLAY`, `DBUS_SESSION_BUS_ADDRESS`).
//! 4. `SIGCHLD` is `SIG_DFL` in forked children and `waitpid()` succeeds (never `SIG_IGN`).
//! 5. Automatic exit on `SHUTDOWN` and on parent death (`PR_SET_PDEATHSIG`).

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn zygote_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_rustma-zygote"))
}

fn send_cmd(sock: &Path, cmd: &str) -> String {
    let mut stream = UnixStream::connect(sock).expect("connect to zygote socket");
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .expect("set read timeout");
    stream
        .write_all(format!("{cmd}\n").as_bytes())
        .expect("write command");
    stream.flush().expect("flush");
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).expect("read reply");
    line.trim().to_owned()
}

fn wait_for_socket(sock: &Path, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if sock.exists() && UnixStream::connect(sock).is_ok() {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("zygote socket {} did not become ready", sock.display());
}

fn wait_for_file(path: &Path, timeout: Duration) -> String {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if let Ok(content) = fs::read_to_string(path) {
            if !content.is_empty() {
                return content;
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("probe output {} was not written in time", path.display());
}

struct ChildGuard(Child);
impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn cow_fork_usap_env_sigchld_and_shutdown() {
    let tmp = std::env::temp_dir().join(format!("rustma-zygote-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).expect("create temp dir");
    let sock = tmp.join("zygote.sock");

    // Deliberately start daemon with stale/empty Wayland & D-Bus env to prove
    // per-launch env propagation overrides parent env cleanly.
    let child = Command::new(zygote_bin())
        .args(["--daemon", "--no-icon-preload", "--socket"])
        .arg(&sock)
        .env_remove("WAYLAND_DISPLAY")
        .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/tmp/stale-bus")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("spawn rustma-zygote");
    let mut guard = ChildGuard(child);

    wait_for_socket(&sock, Duration::from_secs(5));

    // 1. Verify PING metrics: single-threaded, USAP ready, 22 apps linked.
    let pong = send_cmd(&sock, "PING");
    let json_str = pong.strip_prefix("PONG ").expect("expected PONG prefix");
    let status: serde_json::Value = serde_json::from_str(json_str).expect("valid PING json");
    assert_eq!(status["threads"].as_u64(), Some(1), "parent must be single-threaded");
    assert_eq!(status["usap_ready"].as_bool(), Some(true), "USAP standby must be ready");
    assert_eq!(status["apps_count"].as_u64(), Some(22), "all 22 Slint apps linked");

    // 2. Launch probe via USAP fast path with live Wayland/D-Bus env.
    let probe1_path = tmp.join("probe1.json");
    let req1 = serde_json::json!({
        "app": "__zygote_probe",
        "args": [probe1_path.to_string_lossy()],
        "env": {
            "WAYLAND_DISPLAY": "wayland-live-1",
            "DBUS_SESSION_BUS_ADDRESS": "unix:path=/run/user/1000/bus-live",
            "RUSTMA_TEST_TOKEN": "usap-pass-1"
        }
    });
    let resp1 = send_cmd(&sock, &format!("SPAWN {req1}"));
    assert!(
        resp1.starts_with("OK ") && resp1.ends_with(" usap"),
        "expected USAP fast-path launch, got: {resp1}"
    );

    let probe1: serde_json::Value =
        serde_json::from_str(&wait_for_file(&probe1_path, Duration::from_secs(3)))
            .expect("valid probe1 json");
    assert_eq!(probe1["exe"].as_str(), Some("rustma-zygote"), "must fork WITHOUT exec");
    assert_eq!(probe1["wayland_display"].as_str(), Some("wayland-live-1"));
    assert_eq!(
        probe1["dbus_addr"].as_str(),
        Some("unix:path=/run/user/1000/bus-live")
    );
    assert_eq!(probe1["test_token"].as_str(), Some("usap-pass-1"));
    assert_eq!(probe1["sigchld_is_dfl"].as_bool(), Some(true), "SIGCHLD must be SIG_DFL");
    assert_eq!(probe1["waitpid_ok"].as_bool(), Some(true), "waitpid in child must work");

    // 3. Disable USAP live, verify direct fork path with a different env.
    let set_off = send_cmd(&sock, "SET_USAP 0");
    assert_eq!(set_off, "OK usap=0");

    let probe2_path = tmp.join("probe2.json");
    let req2 = serde_json::json!({
        "app": "__zygote_probe",
        "args": [probe2_path.to_string_lossy()],
        "env": {
            "WAYLAND_DISPLAY": "wayland-live-2",
            "DBUS_SESSION_BUS_ADDRESS": "unix:path=/run/user/1000/bus-2",
            "RUSTMA_TEST_TOKEN": "direct-fork-2"
        }
    });
    let resp2 = send_cmd(&sock, &format!("SPAWN {req2}"));
    assert!(
        resp2.starts_with("OK ") && resp2.ends_with(" fork"),
        "expected direct fork launch, got: {resp2}"
    );

    let probe2: serde_json::Value =
        serde_json::from_str(&wait_for_file(&probe2_path, Duration::from_secs(3)))
            .expect("valid probe2 json");
    assert_eq!(probe2["exe"].as_str(), Some("rustma-zygote"));
    assert_eq!(probe2["wayland_display"].as_str(), Some("wayland-live-2"));
    assert_eq!(probe2["sigchld_is_dfl"].as_bool(), Some(true));
    assert_eq!(probe2["waitpid_ok"].as_bool(), Some(true));

    // 4. Verify SHUTDOWN exits cleanly and removes the socket.
    let shut = send_cmd(&sock, "SHUTDOWN");
    assert!(shut.starts_with("OK "));
    let exit_status = guard.0.wait().expect("wait for zygote exit");
    assert!(exit_status.success(), "zygote must exit cleanly on SHUTDOWN");
    assert!(!sock.exists(), "socket must be removed on shutdown");

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn zygote_exits_when_parent_dies() {
    let tmp = std::env::temp_dir().join(format!("rustma-zygote-pdeath-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).expect("create temp dir");
    let sock = tmp.join("pdeath.sock");

    // Spawn a short-lived parent shell that starts rustma-zygote with --parent-pid $$,
    // waits until the socket appears, then exits. PR_SET_PDEATHSIG must kill zygote.
    let script = format!(
        "\"{}\" --daemon --no-icon-preload --parent-pid $$ --socket \"{}\" &\n\
         ZPID=$!\n\
         for i in $(seq 1 40); do [ -S \"{}\" ] && break; sleep 0.05; done\n\
         echo $ZPID > \"{}\"\n\
         exit 0\n",
        zygote_bin().display(),
        sock.display(),
        sock.display(),
        tmp.join("zpid").display()
    );

    let status = Command::new("/bin/sh")
        .arg("-c")
        .arg(&script)
        .status()
        .expect("run parent-death helper");
    assert!(status.success());

    let zpid: i32 = fs::read_to_string(tmp.join("zpid"))
        .expect("read zpid")
        .trim()
        .parse()
        .expect("parse zpid");

    // Wait up to 3s for zygote to notice parent death, remove its socket, and exit.
    // Note: in minimal container sandboxes where PID 1 does not reap reparented
    // grandchildren immediately, an exited process may briefly show `State: Z (zombie)`
    // while `kill(pid, 0)` still returns 0.
    let is_exited = |pid: i32| -> bool {
        if unsafe { libc::kill(pid, 0) } != 0 {
            return true;
        }
        if let Ok(st) = fs::read_to_string(format!("/proc/{pid}/status")) {
            for line in st.lines() {
                if let Some(rest) = line.strip_prefix("State:") {
                    if rest.trim_start().starts_with('Z') {
                        return true;
                    }
                }
            }
        }
        false
    };

    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if is_exited(zpid) && !sock.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
    assert!(
        is_exited(zpid),
        "rustma-zygote (pid {zpid}) outlived its parent shell!"
    );
    assert!(
        !sock.exists(),
        "rustma-zygote did not remove its socket on parent death"
    );

    let _ = fs::remove_dir_all(&tmp);
}
