// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

use std::collections::{HashMap, HashSet};
use std::ffi::CString;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::time::Instant;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CpuTicks {
    pub total: u64,
    pub active: u64,
}

#[derive(Clone, Debug, Default)]
pub struct MemInfo {
    pub mem_total_kb: u64,
    pub mem_used_kb: u64,
    pub swap_total_kb: u64,
    pub swap_used_kb: u64,
}

impl MemInfo {
    pub fn ram_pct(&self) -> f32 {
        if self.mem_total_kb == 0 {
            0.0
        } else {
            ((self.mem_used_kb as f64 / self.mem_total_kb as f64) * 100.0).clamp(0.0, 100.0) as f32
        }
    }

    pub fn swap_pct(&self) -> f32 {
        if self.swap_total_kb == 0 {
            0.0
        } else {
            ((self.swap_used_kb as f64 / self.swap_total_kb as f64) * 100.0).clamp(0.0, 100.0) as f32
        }
    }
}

#[derive(Clone, Debug)]
pub struct DiskInfo {
    pub mount: String,
    pub total_bytes: u64,
    pub used_bytes: u64,
    pub avail_bytes: u64,
    pub pct: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NetSample {
    pub rx_bytes: u64,
    pub tx_bytes: u64,
}

#[derive(Clone, Debug)]
pub struct TempSensor {
    pub label: String,
    pub temp_c: f32,
}

#[derive(Clone, Debug)]
pub struct ProcessInfo {
    pub pid: i32,
    pub name: String,
    pub state: char,
    pub cpu_pct: f32,
    pub mem_kb: u64,
    pub uid: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcSort {
    Cpu,
    Memory,
    Name,
}

impl ProcSort {
    pub fn from_index(idx: i32) -> Self {
        match idx {
            1 => ProcSort::Memory,
            2 => ProcSort::Name,
            _ => ProcSort::Cpu,
        }
    }
}

#[derive(Clone, Debug)]
pub struct TelemetrySnapshot {
    pub total_cpu_pct: f32,
    pub core_cpu_pcts: Vec<f32>,
    pub mem: MemInfo,
    pub disks: Vec<DiskInfo>,
    pub net_rx_bps: f64,
    pub net_tx_bps: f64,
    pub net_total_rx: u64,
    pub net_total_tx: u64,
    pub temps: Vec<TempSensor>,
    pub processes: Vec<ProcessInfo>,
    pub uptime_text: String,
    pub load_avg_text: String,
    pub total_procs: usize,
}

pub fn parse_proc_stat(content: &str) -> (CpuTicks, Vec<CpuTicks>) {
    let mut total = CpuTicks::default();
    let mut cores = Vec::new();

    for line in content.lines() {
        if !line.starts_with("cpu") {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(label) = parts.next() else {
            continue;
        };
        let nums: Vec<u64> = parts.filter_map(|p| p.parse::<u64>().ok()).collect();
        if nums.len() < 4 {
            continue;
        }
        let user = nums.first().copied().unwrap_or(0);
        let nice = nums.get(1).copied().unwrap_or(0);
        let system = nums.get(2).copied().unwrap_or(0);
        let idle = nums.get(3).copied().unwrap_or(0);
        let iowait = nums.get(4).copied().unwrap_or(0);
        let irq = nums.get(5).copied().unwrap_or(0);
        let softirq = nums.get(6).copied().unwrap_or(0);
        let steal = nums.get(7).copied().unwrap_or(0);

        let idle_all = idle + iowait;
        let non_idle = user + nice + system + irq + softirq + steal;
        let sum = idle_all + non_idle;
        let ticks = CpuTicks {
            total: sum,
            active: non_idle,
        };

        if label == "cpu" {
            total = ticks;
        } else if label.starts_with("cpu") && label[3..].chars().all(|c| c.is_ascii_digit()) {
            cores.push(ticks);
        }
    }

    (total, cores)
}

pub fn cpu_usage_pct(prev: CpuTicks, curr: CpuTicks) -> f32 {
    let dt = curr.total.saturating_sub(prev.total);
    if dt == 0 {
        return 0.0;
    }
    let da = curr.active.saturating_sub(prev.active);
    ((da as f64 / dt as f64) * 100.0).clamp(0.0, 100.0) as f32
}

pub fn parse_proc_meminfo(content: &str) -> MemInfo {
    let mut map: HashMap<&str, u64> = HashMap::new();
    for line in content.lines() {
        if let Some((key, rest)) = line.split_once(':') {
            if let Some(val_str) = rest.split_whitespace().next() {
                if let Ok(kb) = val_str.parse::<u64>() {
                    map.insert(key.trim(), kb);
                }
            }
        }
    }
    let mem_total_kb = map.get("MemTotal").copied().unwrap_or(0);
    let mem_avail_kb = map.get("MemAvailable").copied().unwrap_or_else(|| {
        map.get("MemFree").copied().unwrap_or(0)
            + map.get("Buffers").copied().unwrap_or(0)
            + map.get("Cached").copied().unwrap_or(0)
    });
    let mem_used_kb = mem_total_kb.saturating_sub(mem_avail_kb);
    let swap_total_kb = map.get("SwapTotal").copied().unwrap_or(0);
    let swap_free_kb = map.get("SwapFree").copied().unwrap_or(0);
    let swap_used_kb = swap_total_kb.saturating_sub(swap_free_kb);

    MemInfo {
        mem_total_kb,
        mem_used_kb,
        swap_total_kb,
        swap_used_kb,
    }
}

pub fn parse_proc_net_dev(content: &str) -> NetSample {
    let mut rx = 0u64;
    let mut tx = 0u64;
    for line in content.lines().skip(2) {
        let Some((iface, stats)) = line.split_once(':') else {
            continue;
        };
        let iface = iface.trim();
        if iface == "lo" || iface.is_empty() {
            continue;
        }
        let cols: Vec<u64> = stats
            .split_whitespace()
            .filter_map(|v| v.parse::<u64>().ok())
            .collect();
        if cols.len() >= 9 {
            rx = rx.saturating_add(cols[0]);
            tx = tx.saturating_add(cols[8]);
        }
    }
    NetSample {
        rx_bytes: rx,
        tx_bytes: tx,
    }
}

pub fn format_rate(bytes_per_sec: f64) -> String {
    let bps = bytes_per_sec.max(0.0);
    if bps < 1024.0 {
        format!("{:.0} B/s", bps)
    } else if bps < 1024.0 * 1024.0 {
        format!("{:.1} KB/s", bps / 1024.0)
    } else if bps < 1024.0 * 1024.0 * 1024.0 {
        format!("{:.2} MB/s", bps / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB/s", bps / (1024.0 * 1024.0 * 1024.0))
    }
}

pub fn statvfs_mount(mount: &str) -> Option<DiskInfo> {
    let cpath = CString::new(mount).ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::statvfs(cpath.as_ptr(), &mut st) };
    if rc != 0 {
        return None;
    }
    let frsize = if st.f_frsize > 0 {
        st.f_frsize as u64
    } else {
        st.f_bsize as u64
    };
    let total_bytes = (st.f_blocks as u64).saturating_mul(frsize);
    let free_bytes = (st.f_bfree as u64).saturating_mul(frsize);
    let avail_bytes = (st.f_bavail as u64).saturating_mul(frsize);
    let used_bytes = total_bytes.saturating_sub(free_bytes);
    let pct = if total_bytes == 0 {
        0.0
    } else {
        ((used_bytes as f64 / total_bytes as f64) * 100.0).clamp(0.0, 100.0) as f32
    };
    Some(DiskInfo {
        mount: mount.to_string(),
        total_bytes,
        used_bytes,
        avail_bytes,
        pct,
    })
}

pub fn read_disks() -> Vec<DiskInfo> {
    let candidates = ["/", "/home", "/boot"];
    let mut seen_devs = HashSet::new();
    let mut out = Vec::new();
    for m in candidates {
        let p = Path::new(m);
        if !p.exists() {
            continue;
        }
        let dev = fs::metadata(p).map(|md| md.dev()).ok();
        if let Some(d) = dev {
            if !seen_devs.insert(d) {
                continue;
            }
        }
        if let Some(info) = statvfs_mount(m) {
            if info.total_bytes > 0 {
                out.push(info);
            }
        }
    }
    out
}

pub fn read_temperatures() -> Vec<TempSensor> {
    let mut sensors = Vec::new();

    if let Ok(rd) = fs::read_dir("/sys/class/hwmon") {
        let mut hwmons: Vec<_> = rd.flatten().map(|e| e.path()).collect();
        hwmons.sort();
        for hw in hwmons {
            let chip = fs::read_to_string(hw.join("name"))
                .unwrap_or_default()
                .trim()
                .to_string();
            for idx in 1..=12 {
                let input_path = hw.join(format!("temp{idx}_input"));
                let Ok(raw) = fs::read_to_string(&input_path) else {
                    continue;
                };
                let Ok(milli_c) = raw.trim().parse::<i64>() else {
                    continue;
                };
                let temp_c = milli_c as f32 / 1000.0;
                if !(0.0..=140.0).contains(&temp_c) {
                    continue;
                }
                let sub_label = fs::read_to_string(hw.join(format!("temp{idx}_label")))
                    .ok()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty());
                let label = match (chip.is_empty(), sub_label) {
                    (false, Some(sub)) => format!("{chip} · {sub}"),
                    (false, None) => {
                        if idx == 1 {
                            chip.clone()
                        } else {
                            format!("{chip} #{idx}")
                        }
                    }
                    (true, Some(sub)) => sub,
                    (true, None) => format!("Sensor {idx}"),
                };
                sensors.push(TempSensor { label, temp_c });
            }
        }
    }

    if sensors.is_empty() {
        if let Ok(rd) = fs::read_dir("/sys/class/thermal") {
            let mut zones: Vec<_> = rd.flatten().map(|e| e.path()).collect();
            zones.sort();
            for zone in zones {
                let Some(fname) = zone.file_name().and_then(|s| s.to_str()) else {
                    continue;
                };
                if !fname.starts_with("thermal_zone") {
                    continue;
                }
                let Ok(raw) = fs::read_to_string(zone.join("temp")) else {
                    continue;
                };
                let Ok(milli_c) = raw.trim().parse::<i64>() else {
                    continue;
                };
                let temp_c = milli_c as f32 / 1000.0;
                if !(0.0..=140.0).contains(&temp_c) {
                    continue;
                }
                let ztype = fs::read_to_string(zone.join("type"))
                    .unwrap_or_else(|_| fname.to_string())
                    .trim()
                    .to_string();
                sensors.push(TempSensor {
                    label: ztype,
                    temp_c,
                });
            }
        }
    }

    sensors.truncate(8);
    sensors
}

/// Parses `/proc/[pid]/stat` returning `(comm, state, utime + stime)`.
pub fn parse_proc_pid_stat(content: &str) -> Option<(String, char, u64)> {
    let open = content.find('(')?;
    let close = content.rfind(')')?;
    if close <= open {
        return None;
    }
    let name = content[open + 1..close].to_string();
    let rest = content.get(close + 2..)?;
    let cols: Vec<&str> = rest.split_whitespace().collect();
    // After ')': index 0 = state (field 3), index 11 = utime (field 14), index 12 = stime (field 15)
    if cols.len() < 13 {
        return None;
    }
    let state = cols[0].chars().next().unwrap_or('?');
    let utime = cols[11].parse::<u64>().unwrap_or(0);
    let stime = cols[12].parse::<u64>().unwrap_or(0);
    Some((name, state, utime.saturating_add(stime)))
}

/// Parses `/proc/[pid]/status` returning `(vm_rss_kb, real_uid)`.
pub fn parse_proc_pid_status(content: &str) -> (u64, u32) {
    let mut rss_kb = 0u64;
    let mut uid = 0u32;
    for line in content.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            if let Some(val) = rest.split_whitespace().next() {
                rss_kb = val.parse::<u64>().unwrap_or(0);
            }
        } else if let Some(rest) = line.strip_prefix("Uid:") {
            if let Some(val) = rest.split_whitespace().next() {
                uid = val.parse::<u32>().unwrap_or(0);
            }
        }
    }
    (rss_kb, uid)
}

pub fn format_uptime(secs: u64) -> String {
    let days = secs / 86400;
    let hours = (secs % 86400) / 3600;
    let mins = (secs % 3600) / 60;
    if days > 0 {
        format!("{days}d {hours}h {mins}m")
    } else if hours > 0 {
        format!("{hours}h {mins}m")
    } else {
        format!("{mins}m")
    }
}

pub fn read_uptime_and_load() -> (String, String) {
    let uptime = fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok())
        .map(|s| format_uptime(s as u64))
        .unwrap_or_else(|| "0m".to_string());

    let load = fs::read_to_string("/proc/loadavg")
        .ok()
        .map(|s| {
            let parts: Vec<&str> = s.split_whitespace().take(3).collect();
            parts.join(" ")
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "0.00 0.00 0.00".to_string());

    (uptime, load)
}

pub fn send_process_signal(pid: i32, signal: i32) -> Result<(), String> {
    if pid <= 1 {
        return Err("Refusing to signal init/kernel PID.".to_string());
    }
    let rc = unsafe { libc::kill(pid as libc::pid_t, signal) };
    if rc == 0 {
        Ok(())
    } else {
        let err = std::io::Error::last_os_error();
        let msg = match err.raw_os_error() {
            Some(libc::EPERM) => format!("Permission denied signalling PID {pid}."),
            Some(libc::ESRCH) => format!("Process {pid} has already exited."),
            _ => format!("Signal failed for PID {pid}: {err}"),
        };
        Err(msg)
    }
}

pub struct TelemetryCollector {
    prev_total: CpuTicks,
    prev_cores: Vec<CpuTicks>,
    prev_net: NetSample,
    prev_proc_ticks: HashMap<i32, u64>,
    prev_time: Instant,
}

impl TelemetryCollector {
    pub fn new() -> Self {
        let stat = fs::read_to_string("/proc/stat").unwrap_or_default();
        let (prev_total, prev_cores) = parse_proc_stat(&stat);
        let net_raw = fs::read_to_string("/proc/net/dev").unwrap_or_default();
        let prev_net = parse_proc_net_dev(&net_raw);
        let prev_proc_ticks = Self::read_raw_proc_ticks();
        Self {
            prev_total,
            prev_cores,
            prev_net,
            prev_proc_ticks,
            prev_time: Instant::now(),
        }
    }

    fn read_raw_proc_ticks() -> HashMap<i32, u64> {
        let mut map = HashMap::new();
        let Ok(rd) = fs::read_dir("/proc") else {
            return map;
        };
        for entry in rd.flatten() {
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|s| s.parse::<i32>().ok())
            else {
                continue;
            };
            if let Ok(stat) = fs::read_to_string(entry.path().join("stat")) {
                if let Some((_, _, ticks)) = parse_proc_pid_stat(&stat) {
                    map.insert(pid, ticks);
                }
            }
        }
        map
    }

    pub fn sample(&mut self) -> TelemetrySnapshot {
        let now = Instant::now();
        let elapsed_secs = now.duration_since(self.prev_time).as_secs_f64().max(0.05);

        let stat_raw = fs::read_to_string("/proc/stat").unwrap_or_default();
        let (curr_total, curr_cores) = parse_proc_stat(&stat_raw);
        let total_cpu_pct = cpu_usage_pct(self.prev_total, curr_total);
        let core_cpu_pcts: Vec<f32> = curr_cores
            .iter()
            .enumerate()
            .map(|(i, &c)| {
                let prev = self.prev_cores.get(i).copied().unwrap_or(c);
                cpu_usage_pct(prev, c)
            })
            .collect();

        let delta_total_ticks = curr_total.total.saturating_sub(self.prev_total.total);

        let mem_raw = fs::read_to_string("/proc/meminfo").unwrap_or_default();
        let mem = parse_proc_meminfo(&mem_raw);

        let disks = read_disks();

        let net_raw = fs::read_to_string("/proc/net/dev").unwrap_or_default();
        let curr_net = parse_proc_net_dev(&net_raw);
        let net_rx_bps = curr_net.rx_bytes.saturating_sub(self.prev_net.rx_bytes) as f64 / elapsed_secs;
        let net_tx_bps = curr_net.tx_bytes.saturating_sub(self.prev_net.tx_bytes) as f64 / elapsed_secs;

        let temps = read_temperatures();
        let (uptime_text, load_avg_text) = read_uptime_and_load();

        // Processes
        let mut processes = Vec::new();
        let mut new_proc_ticks = HashMap::new();
        if let Ok(rd) = fs::read_dir("/proc") {
            for entry in rd.flatten() {
                let Some(pid) = entry
                    .file_name()
                    .to_str()
                    .and_then(|s| s.parse::<i32>().ok())
                else {
                    continue;
                };
                let pdir = entry.path();
                let Ok(stat_str) = fs::read_to_string(pdir.join("stat")) else {
                    continue;
                };
                let Some((stat_name, state, ticks)) = parse_proc_pid_stat(&stat_str) else {
                    continue;
                };
                let name = fs::read_to_string(pdir.join("comm"))
                    .ok()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or(stat_name);
                let (mem_kb, uid) = fs::read_to_string(pdir.join("status"))
                    .map(|s| parse_proc_pid_status(&s))
                    .unwrap_or((0, 0));

                let cpu_pct = if delta_total_ticks > 0 {
                    if let Some(&prev_t) = self.prev_proc_ticks.get(&pid) {
                        let dp = ticks.saturating_sub(prev_t);
                        ((dp as f64 / delta_total_ticks as f64) * 100.0).clamp(0.0, 100.0) as f32
                    } else {
                        0.0
                    }
                } else {
                    0.0
                };

                new_proc_ticks.insert(pid, ticks);
                processes.push(ProcessInfo {
                    pid,
                    name,
                    state,
                    cpu_pct,
                    mem_kb,
                    uid,
                });
            }
        }

        let total_procs = processes.len();

        self.prev_total = curr_total;
        self.prev_cores = curr_cores;
        self.prev_net = curr_net;
        self.prev_proc_ticks = new_proc_ticks;
        self.prev_time = now;

        TelemetrySnapshot {
            total_cpu_pct,
            core_cpu_pcts,
            mem,
            disks,
            net_rx_bps,
            net_tx_bps,
            net_total_rx: curr_net.rx_bytes,
            net_total_tx: curr_net.tx_bytes,
            temps,
            processes,
            uptime_text,
            load_avg_text,
            total_procs,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_proc_stat_and_delta() {
        let s1 = "cpu  100 0 50 850 0 0 0 0 0 0\ncpu0 50 0 25 425 0 0 0 0\ncpu1 50 0 25 425 0 0 0 0\n";
        let s2 = "cpu  150 0 75 925 0 0 0 0 0 0\ncpu0 90 0 35 450 0 0 0 0\ncpu1 60 0 40 475 0 0 0 0\n";
        let (t1, c1) = parse_proc_stat(s1);
        let (t2, c2) = parse_proc_stat(s2);
        assert_eq!(c1.len(), 2);
        assert_eq!(c2.len(), 2);
        // Delta total = 150, delta active = 75 -> 50%
        let pct = cpu_usage_pct(t1, t2);
        assert!((pct - 50.0).abs() < 0.1);
    }

    #[test]
    fn test_parse_proc_meminfo() {
        let raw = "MemTotal:       16000000 kB\nMemFree:         2000000 kB\nMemAvailable:    8000000 kB\nSwapTotal:       4000000 kB\nSwapFree:        3000000 kB\n";
        let m = parse_proc_meminfo(raw);
        assert_eq!(m.mem_total_kb, 16_000_000);
        assert_eq!(m.mem_used_kb, 8_000_000);
        assert!((m.ram_pct() - 50.0).abs() < 0.1);
        assert_eq!(m.swap_used_kb, 1_000_000);
        assert!((m.swap_pct() - 25.0).abs() < 0.1);
    }

    #[test]
    fn test_parse_proc_net_dev() {
        let raw = "Inter-|   Receive                                                |  Transmit\n face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed\n    lo: 999999   100    0    0    0     0          0         0   999999   100    0    0    0     0       0          0\n  wlan0:  10240    10    0    0    0     0          0         0     2048     5    0    0    0     0       0          0\n";
        let net = parse_proc_net_dev(raw);
        assert_eq!(net.rx_bytes, 10240);
        assert_eq!(net.tx_bytes, 2048);
    }

    #[test]
    fn test_parse_proc_pid_stat_with_parens_and_spaces() {
        let raw = "4242 (Web Content (1)) S 1 4242 4242 0 -1 4194304 100 0 0 0 120 30 0 0 20 0 1 0 1000 0 0";
        let (name, state, ticks) = parse_proc_pid_stat(raw).unwrap();
        assert_eq!(name, "Web Content (1)");
        assert_eq!(state, 'S');
        assert_eq!(ticks, 150);
    }

    #[test]
    fn test_parse_proc_pid_status() {
        let raw = "Name:\trustma-sysmon\nUid:\t1000\t1000\t1000\t1000\nVmRSS:\t   42180 kB\n";
        let (rss, uid) = parse_proc_pid_status(raw);
        assert_eq!(rss, 42180);
        assert_eq!(uid, 1000);
    }

    #[test]
    fn test_format_rate_and_uptime() {
        assert_eq!(format_rate(512.0), "512 B/s");
        assert_eq!(format_rate(2048.0), "2.0 KB/s");
        assert_eq!(format_uptime(90061), "1d 1h 1m");
    }
}
