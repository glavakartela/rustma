// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

mod metrics;

use metrics::{
    format_rate, send_process_signal, ProcSort, ProcessInfo, TelemetryCollector, TelemetrySnapshot,
};
use rustma_extra_common::icons::load_icon;
use rustma_extra_common::snapshot;
use rustma_extra_common::util::{apply_virtual_key, format_bytes};
use slint::{ComponentHandle, ModelRc, SharedString, Timer, TimerMode, VecModel};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

slint::include_modules!();

struct AppState {
    collector: TelemetryCollector,
    last_snap: Option<TelemetrySnapshot>,
    search_query: String,
    sort_by: ProcSort,
}

fn state_label(ch: char) -> &'static str {
    match ch {
        'R' => "Running",
        'S' => "Sleeping",
        'D' => "Disk Sleep",
        'Z' => "Zombie",
        'T' => "Stopped",
        'I' => "Idle",
        _ => "Active",
    }
}

fn sync_processes_model(ui: &Main, state: &AppState) {
    let Some(ref snap) = state.last_snap else {
        return;
    };
    let q = state.search_query.trim().to_lowercase();
    let mut list: Vec<&ProcessInfo> = snap
        .processes
        .iter()
        .filter(|p| {
            if q.is_empty() {
                true
            } else {
                p.name.to_lowercase().contains(&q) || p.pid.to_string().contains(&q)
            }
        })
        .collect();

    match state.sort_by {
        ProcSort::Cpu => list.sort_by(|a, b| {
            b.cpu_pct
                .partial_cmp(&a.cpu_pct)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| b.mem_kb.cmp(&a.mem_kb))
        }),
        ProcSort::Memory => list.sort_by(|a, b| {
            b.mem_kb
                .cmp(&a.mem_kb)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        }),
        ProcSort::Name => list.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then_with(|| a.pid.cmp(&b.pid))
        }),
    }

    list.truncate(120);

    let rows: Vec<ProcessRow> = list
        .into_iter()
        .map(|p| ProcessRow {
            pid: p.pid,
            name: SharedString::from(&p.name),
            state: SharedString::from(state_label(p.state)),
            cpu_text: SharedString::from(format!("{:.1}%", p.cpu_pct)),
            cpu_pct: p.cpu_pct,
            mem_text: SharedString::from(format_bytes(p.mem_kb.saturating_mul(1024))),
        })
        .collect();

    ui.set_processes(ModelRc::new(VecModel::from(rows)));
}

fn apply_snapshot(ui: &Main, state: &mut AppState) {
    let snap = state.collector.sample();

    ui.set_uptime_text(SharedString::from(&snap.uptime_text));
    ui.set_load_avg_text(SharedString::from(&snap.load_avg_text));
    ui.set_proc_count_text(SharedString::from(snap.total_procs.to_string()));

    ui.set_total_cpu_pct(snap.total_cpu_pct);
    ui.set_total_cpu_text(SharedString::from(format!("{:.1}%", snap.total_cpu_pct)));
    ui.set_core_count_text(SharedString::from(format!("{} cores", snap.core_cpu_pcts.len())));

    // Pair cores into 2-column rows
    let mut core_rows = Vec::new();
    for chunk in snap.core_cpu_pcts.chunks(2).enumerate() {
        let base = chunk.0 * 2;
        let left_pct = chunk.1[0];
        let (r_valid, r_label, r_pct, r_text) = if chunk.1.len() > 1 {
            (
                true,
                SharedString::from(format!("Core {}", base + 1)),
                chunk.1[1],
                SharedString::from(format!("{:.0}%", chunk.1[1])),
            )
        } else {
            (false, SharedString::default(), 0.0, SharedString::default())
        };
        core_rows.push(CorePairRow {
            left_label: SharedString::from(format!("Core {base}")),
            left_pct,
            left_text: SharedString::from(format!("{:.0}%", left_pct)),
            right_valid: r_valid,
            right_label: r_label,
            right_pct: r_pct,
            right_text: r_text,
        });
    }
    ui.set_core_rows(ModelRc::new(VecModel::from(core_rows)));

    // Memory & Swap
    let ram_pct = snap.mem.ram_pct();
    ui.set_ram_pct(ram_pct);
    ui.set_ram_pct_text(SharedString::from(format!("{:.0}%", ram_pct)));
    ui.set_ram_detail_text(SharedString::from(format!(
        "{} / {}",
        format_bytes(snap.mem.mem_used_kb.saturating_mul(1024)),
        format_bytes(snap.mem.mem_total_kb.saturating_mul(1024))
    )));

    let has_swap = snap.mem.swap_total_kb > 0;
    let swap_pct = snap.mem.swap_pct();
    ui.set_has_swap(has_swap);
    ui.set_swap_pct(swap_pct);
    ui.set_swap_pct_text(SharedString::from(format!("{:.0}%", swap_pct)));
    ui.set_swap_detail_text(SharedString::from(format!(
        "{} / {}",
        format_bytes(snap.mem.swap_used_kb.saturating_mul(1024)),
        format_bytes(snap.mem.swap_total_kb.saturating_mul(1024))
    )));

    // Disks
    let disk_items: Vec<DiskItem> = snap
        .disks
        .iter()
        .map(|d| DiskItem {
            mount: SharedString::from(&d.mount),
            usage_text: SharedString::from(format!(
                "{} / {}",
                format_bytes(d.used_bytes),
                format_bytes(d.total_bytes)
            )),
            free_text: SharedString::from(format!("{} available", format_bytes(d.avail_bytes))),
            pct: d.pct,
            pct_text: SharedString::from(format!("{:.0}%", d.pct)),
        })
        .collect();
    ui.set_disks(ModelRc::new(VecModel::from(disk_items)));

    // Network
    ui.set_net_rx_rate(SharedString::from(format_rate(snap.net_rx_bps)));
    ui.set_net_tx_rate(SharedString::from(format_rate(snap.net_tx_bps)));
    ui.set_net_rx_total(SharedString::from(format_bytes(snap.net_total_rx)));
    ui.set_net_tx_total(SharedString::from(format_bytes(snap.net_total_tx)));

    // Temperatures
    let temp_items: Vec<TempItem> = snap
        .temps
        .iter()
        .map(|t| {
            let sev = if t.temp_c >= 80.0 {
                2
            } else if t.temp_c >= 60.0 {
                1
            } else {
                0
            };
            TempItem {
                label: SharedString::from(&t.label),
                temp_text: SharedString::from(format!("{:.1}°C", t.temp_c)),
                severity: sev,
            }
        })
        .collect();
    ui.set_temps(ModelRc::new(VecModel::from(temp_items)));

    state.last_snap = Some(snap);
    sync_processes_model(ui, state);
}

pub fn run_with_args(_args: &[String]) -> i32 {
    snapshot::install_headless_if_requested();

    let ui = Main::new().expect("failed to initialize System Monitor UI");

    ui.set_icon_overview(load_icon("speedometer", 22));
    ui.set_icon_processes(load_icon("view-process-all", 22));
    ui.set_icon_cpu(load_icon("speedometer", 20));
    ui.set_icon_memory(load_icon("dialog-memory", 16));
    ui.set_icon_disk(load_icon("drive-harddisk", 20));
    ui.set_icon_network(load_icon("network-wired", 20));
    ui.set_icon_temp(load_icon("dashboard-show", 20));
    ui.set_icon_refresh(load_icon("view-refresh", 20));
    ui.set_icon_search(load_icon("edit-find", 20));
    ui.set_icon_stop(load_icon("process-stop", 18));
    ui.set_icon_close(load_icon("window-close", 18));
    ui.set_icon_warning(load_icon("dialog-warning", 18));

    let collector = TelemetryCollector::new();
    // Brief initial interval so the first frame already shows real non-zero CPU/network deltas
    std::thread::sleep(Duration::from_millis(120));

    let state = Rc::new(RefCell::new(AppState {
        collector,
        last_snap: None,
        search_query: String::new(),
        sort_by: ProcSort::Cpu,
    }));

    apply_snapshot(&ui, &mut state.borrow_mut());

    // Live 1.5s refresh timer
    let timer = Timer::default();
    {
        let st = state.clone();
        let weak = ui.as_weak();
        timer.start(TimerMode::Repeated, Duration::from_millis(1500), move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            apply_snapshot(&u, &mut s);
        });
    }

    // Manual refresh
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_refresh_now(move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            apply_snapshot(&u, &mut s);
        });
    }

    // Search & sort
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_search_changed(move |q| {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            s.search_query = q.to_string();
            sync_processes_model(&u, &s);
        });
    }

    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_sort_changed(move |idx| {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            s.sort_by = ProcSort::from_index(idx);
            sync_processes_model(&u, &s);
        });
    }

    // Select process to open signal confirmation sheet
    {
        let weak = ui.as_weak();
        ui.on_select_process(move |pid, name, cpu, mem| {
            let Some(u) = weak.upgrade() else { return };
            u.set_selected_pid(pid);
            u.set_selected_proc_name(name);
            u.set_selected_proc_cpu(cpu);
            u.set_selected_proc_mem(mem);
            u.set_proc_sheet_open(true);
        });
    }

    // Terminate (SIGTERM)
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_terminate_process(move |pid| {
            let Some(u) = weak.upgrade() else { return };
            match send_process_signal(pid, libc::SIGTERM) {
                Ok(()) => {
                    u.set_status_type(0);
                    u.set_status_message(SharedString::from(format!("Sent SIGTERM to PID {pid}.")));
                    let mut s = st.borrow_mut();
                    apply_snapshot(&u, &mut s);
                }
                Err(err) => {
                    u.set_status_type(2);
                    u.set_status_message(SharedString::from(err));
                }
            }
        });
    }

    // Force Kill (SIGKILL)
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_kill_process(move |pid| {
            let Some(u) = weak.upgrade() else { return };
            match send_process_signal(pid, libc::SIGKILL) {
                Ok(()) => {
                    u.set_status_type(0);
                    u.set_status_message(SharedString::from(format!("Sent SIGKILL to PID {pid}.")));
                    let mut s = st.borrow_mut();
                    apply_snapshot(&u, &mut s);
                }
                Err(err) => {
                    u.set_status_type(2);
                    u.set_status_message(SharedString::from(err));
                }
            }
        });
    }

    {
        let weak = ui.as_weak();
        ui.on_dismiss_status(move || {
            if let Some(u) = weak.upgrade() {
                u.set_status_message(SharedString::default());
            }
        });
    }

    // VirtualKeyboard input for Process search
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_kb_key_pressed(move |key| {
            let Some(u) = weak.upgrade() else { return };
            let mut q = u.get_search_query().to_string();
            let enter = apply_virtual_key(&mut q, key.as_str(), false);
            u.set_search_query(SharedString::from(&q));
            let mut s = st.borrow_mut();
            s.search_query = q;
            sync_processes_model(&u, &s);
            if enter {
                u.set_keyboard_open(false);
            }
        });
    }

    // Debug state for headless screenshot verification
    if let Ok(tab) = std::env::var("RUSTMA_SYSMON_DEBUG_TAB") {
        if tab == "processes" {
            ui.set_active_tab(1);
        }
    }

    snapshot::arm(&ui, "sysmon");
    ui.run().expect("System Monitor event loop failed");
    0
}
