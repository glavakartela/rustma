// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

// SPDX-License-Identifier: GPL-2.0-or-later
//! Hardware, OS, kernel, CPU P/E core topology, memory, GPU, storage, camera,
//! and display info collected directly from Linux (`/etc/os-release`, `/proc`,
//! `/sys`, `uname`, `statvfs`, `lspci`, `/usr/share/hwdata/pci.ids`).

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::CStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StorageMount {
    pub label: String,
    pub summary: String,
    pub detail: String,
    pub used_ratio: f32,
}

#[derive(Clone, Debug, Default)]
pub struct SystemInfo {
    pub os_name: String,
    pub os_version: String,
    pub os_logo_path_dark: Option<PathBuf>,
    pub os_logo_path_light: Option<PathBuf>,
    pub os_url: String,
    pub desktop_env: String,
    pub window_system: String,
    pub kernel_release: String,
    pub kernel_arch: String,
    pub cpu_model: String,
    pub cpu_cores_summary: String,
    pub memory_summary: String,
    pub memory_detail: String,
    pub memory_used_ratio: f32,
    pub gpus: Vec<String>,
    pub root_storage: StorageMount,
    pub home_storage: Option<StorageMount>,
    pub cameras: Vec<String>,
    pub display_summary: String,
    pub hostname: String,
    pub uptime: String,
}

impl SystemInfo {
    pub fn collect() -> Self {
        let os = parse_os_release();
        let os_name = os
            .get("PRETTY_NAME")
            .or_else(|| os.get("NAME"))
            .cloned()
            .unwrap_or_else(|| "Linux".into());
        let os_version = if let Some(v) = os.get("VERSION").filter(|s| !s.is_empty()) {
            v.clone()
        } else if let Some(v) = os.get("VERSION_ID").filter(|s| !s.is_empty()) {
            v.clone()
        } else if let Some(b) = os.get("BUILD_ID").filter(|s| !s.is_empty()) {
            format!("Build {b}")
        } else {
            String::new()
        };
        let os_logo_name = os
            .get("LOGO")
            .or_else(|| os.get("ID"))
            .cloned()
            .unwrap_or_default();
        let os_logo_path_dark = find_distro_logo(&os_logo_name, false);
        let os_logo_path_light = find_distro_logo(&os_logo_name, true);
        let os_url = os.get("HOME_URL").cloned().unwrap_or_default();

        let (kernel_release, kernel_arch) = kernel_info();
        let (cpu_model, cpu_cores_summary) = cpu_info();
        let (memory_summary, memory_detail, memory_used_ratio) = memory_info();
        let gpus = gpu_info();
        let (root_storage, home_storage) = storage_info();
        let cameras = camera_info();
        let display_summary = display_info();
        let hostname = hostname_info();
        let uptime = uptime_info();

        let desktop_env = "Rustma Plasma Mobile 6".to_string();
        let session = std::env::var("XDG_SESSION_TYPE")
            .ok()
            .filter(|s| !s.is_empty())
            .map(|s| {
                let mut c = s.chars();
                match c.next() {
                    Some(first) => first.to_uppercase().collect::<String>() + c.as_str(),
                    None => "Wayland".into(),
                }
            })
            .unwrap_or_else(|| "Wayland".into());
        let window_system = format!("{session} · Slint");

        Self {
            os_name,
            os_version,
            os_logo_path_dark,
            os_logo_path_light,
            os_url,
            desktop_env,
            window_system,
            kernel_release,
            kernel_arch,
            cpu_model,
            cpu_cores_summary,
            memory_summary,
            memory_detail,
            memory_used_ratio,
            gpus,
            root_storage,
            home_storage,
            cameras,
            display_summary,
            hostname,
            uptime,
        }
    }

    pub fn logo_path_for(&self, is_light: bool) -> Option<&Path> {
        if is_light {
            self.os_logo_path_light
                .as_deref()
                .or(self.os_logo_path_dark.as_deref())
        } else {
            self.os_logo_path_dark
                .as_deref()
                .or(self.os_logo_path_light.as_deref())
        }
    }

    pub fn gpu_summary(&self) -> String {
        if self.gpus.is_empty() {
            "Unknown GPU".into()
        } else {
            self.gpus.join("\n")
        }
    }

    pub fn cameras_summary(&self) -> String {
        if self.cameras.is_empty() {
            String::new()
        } else {
            self.cameras.join(" · ")
        }
    }

    pub fn format_for_clipboard(&self) -> String {
        let mut lines = vec![
            if self.os_version.is_empty() {
                format!("Operating System: {}", self.os_name)
            } else {
                format!("Operating System: {} ({})", self.os_name, self.os_version)
            },
            format!("Desktop Shell: {}", self.desktop_env),
            format!("Graphics / Session: {}", self.window_system),
            format!("Kernel Version: {} ({})", self.kernel_release, self.kernel_arch),
            format!("Processor: {}", self.cpu_model),
        ];
        if !self.cpu_cores_summary.is_empty() {
            lines.push(format!("CPU Topology: {}", self.cpu_cores_summary));
        }
        if self.memory_detail.is_empty() {
            lines.push(format!("Memory: {}", self.memory_summary));
        } else {
            lines.push(format!("Memory: {} ({})", self.memory_summary, self.memory_detail));
        }
        if !self.gpus.is_empty() {
            for (idx, gpu) in self.gpus.iter().enumerate() {
                if self.gpus.len() == 1 {
                    lines.push(format!("Graphics: {gpu}"));
                } else {
                    lines.push(format!("Graphics {}: {gpu}", idx + 1));
                }
            }
        }
        if !self.root_storage.summary.is_empty() {
            let lbl = if self.root_storage.label.is_empty() {
                "Internal Storage"
            } else {
                self.root_storage.label.as_str()
            };
            lines.push(format!(
                "{lbl}: {} ({})",
                self.root_storage.summary, self.root_storage.detail
            ));
        }
        if let Some(home) = &self.home_storage {
            let lbl = if home.label.is_empty() {
                "Home Storage"
            } else {
                home.label.as_str()
            };
            lines.push(format!("{lbl}: {} ({})", home.summary, home.detail));
        }
        if !self.cameras.is_empty() {
            lines.push(format!("Cameras: {}", self.cameras.join(", ")));
        }
        if !self.display_summary.is_empty() {
            lines.push(format!("Display: {}", self.display_summary));
        }
        lines.push(format!("Hostname: {}", self.hostname));
        if !self.uptime.is_empty() {
            lines.push(format!("Uptime: {}", self.uptime));
        }
        lines.join("\n")
    }
}

fn hostname_info() -> String {
    if let Ok(text) = fs::read_to_string("/etc/hostname") {
        if let Some(line) = text
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty() && !l.starts_with('#'))
        {
            return line.to_string();
        }
    }
    if let Ok(text) = fs::read_to_string("/proc/sys/kernel/hostname") {
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    unsafe {
        let mut buf = [0u8; 256];
        if libc::gethostname(buf.as_mut_ptr() as *mut libc::c_char, buf.len()) == 0 {
            let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
            let name = String::from_utf8_lossy(&buf[..end]).trim().to_string();
            if !name.is_empty() {
                return name;
            }
        }
    }
    "localhost".into()
}

fn parse_os_release() -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let text = fs::read_to_string("/etc/os-release")
        .or_else(|_| fs::read_to_string("/usr/lib/os-release"))
        .unwrap_or_default();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let v = v.trim().trim_matches('"').trim_matches('\'').to_string();
            map.insert(k.trim().to_string(), v);
        }
    }
    map
}

pub fn find_distro_logo(logo: &str, is_light: bool) -> Option<PathBuf> {
    if logo.is_empty() {
        return None;
    }
    let direct = Path::new(logo);
    if direct.is_absolute() && direct.is_file() {
        return Some(direct.to_path_buf());
    }
    // Prefer pure icon emblems (`{logo}-icon`, `distributor-logo-{logo}`) before
    // wordmark variants (`{logo}`, `{logo}-dark`) that often embed tiny text.
    let stems = if is_light {
        vec![
            format!("{logo}-icon"),
            format!("distributor-logo-{logo}"),
            format!("{logo}-logo"),
            logo.to_string(),
            format!("{logo}-dark"),
            format!("{logo}-logo-dark"),
        ]
    } else {
        vec![
            format!("{logo}-icon"),
            format!("distributor-logo-{logo}"),
            format!("{logo}-logo-dark"),
            format!("{logo}-dark"),
            format!("{logo}-logo"),
            logo.to_string(),
        ]
    };
    let dirs = [
        "/usr/share/pixmaps",
        "/usr/share/icons/hicolor/scalable/apps",
        "/usr/share/icons/hicolor/256x256/apps",
        "/usr/share/icons/hicolor/128x128/apps",
        "/usr/share/icons/breeze/places/96",
        "/usr/share/icons/breeze/apps/48",
    ];
    for stem in &stems {
        for dir in dirs {
            for ext in ["svg", "png"] {
                let p = Path::new(dir).join(format!("{stem}.{ext}"));
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    None
}

fn kernel_info() -> (String, String) {
    unsafe {
        let mut uts: libc::utsname = std::mem::zeroed();
        if libc::uname(&mut uts) == 0 {
            let release = CStr::from_ptr(uts.release.as_ptr())
                .to_string_lossy()
                .into_owned();
            let machine = CStr::from_ptr(uts.machine.as_ptr())
                .to_string_lossy()
                .into_owned();
            let bits = if std::mem::size_of::<usize>() == 8 {
                "64-bit"
            } else {
                "32-bit"
            };
            return (release, format!("{machine} · {bits}"));
        }
    }
    ("Unknown".into(), "Unknown".into())
}

// ========================================================================= CPU Topology

#[derive(Clone, Debug)]
pub struct CpuRecord {
    pub cpu_id: u32,
    pub package_id: u32,
    pub core_id: u32,
    pub core_type: Option<String>,
    pub max_khz: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CpufreqPolicy {
    pub cpus: BTreeSet<u32>,
    pub max_khz: u64,
}

/// Parses Linux CPU list strings such as `"0-11"`, `"12-15"`, `"0,2,4-7"`, or
/// space-separated lists like `"0 1 2 3"` (used by `cpufreq/policy*/related_cpus`).
pub fn parse_cpu_list(spec: &str) -> BTreeSet<u32> {
    let mut set = BTreeSet::new();
    for part in spec.split(|c: char| c == ',' || c.is_whitespace()) {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if let Some((a, b)) = part.split_once('-') {
            if let (Ok(start), Ok(end)) = (a.trim().parse::<u32>(), b.trim().parse::<u32>()) {
                for id in start..=end {
                    set.insert(id);
                }
            }
        } else if let Ok(id) = part.parse::<u32>() {
            set.insert(id);
        }
    }
    set
}

/// Formats heterogeneous ARM64 big.LITTLE / tri-cluster cpufreq policies cleanly:
/// e.g. `"4× 1.80 GHz + 4× 1.60 GHz · 8 cores"` (Qualcomm Snapdragon 636 `whyred`).
pub fn format_arm_cpufreq_clusters(policies: &[CpufreqPolicy], total_cores: usize) -> Option<String> {
    // Group unique CPUs by their policy max frequency (kHz)
    let mut seen_cpus = BTreeSet::new();
    let mut by_freq: BTreeMap<u64, usize> = BTreeMap::new();
    for policy in policies {
        if policy.max_khz == 0 || policy.cpus.is_empty() {
            continue;
        }
        let mut count = 0usize;
        for &cpu in &policy.cpus {
            if seen_cpus.insert(cpu) {
                count += 1;
            }
        }
        if count > 0 {
            *by_freq.entry(policy.max_khz).or_insert(0) += count;
        }
    }
    if by_freq.len() < 2 {
        return None;
    }
    // Sort highest clock cluster first (big + LITTLE)
    let parts: Vec<String> = by_freq
        .iter()
        .rev()
        .map(|(&khz, &count)| format!("{count}× {:.2} GHz", khz as f64 / 1_000_000.0))
        .collect();
    let cores = total_cores.max(seen_cpus.len());
    Some(format!("{} · {cores} cores", parts.join(" + ")))
}

/// Formats a minimalist CPU topology subtitle from sysfs records and optional
/// Intel hybrid PMU lists (`/sys/devices/cpu_core/cpus` & `/sys/devices/cpu_atom/cpus`).
///
/// Example output: `"6 P-cores + 4 E-cores · 16 threads · up to 4.70 GHz"`.
#[allow(dead_code)]
pub fn format_cpu_topology(
    records: &[CpuRecord],
    cpu_core_list: Option<&str>,
    cpu_atom_list: Option<&str>,
    fallback_threads: usize,
) -> String {
    format_cpu_topology_with_policies(records, cpu_core_list, cpu_atom_list, &[], fallback_threads)
}

/// Full CPU topology formatter supporting x86 hybrid P/E cores AND ARM64 big.LITTLE
/// `cpufreq/policy*` heterogeneous frequency clusters.
pub fn format_cpu_topology_with_policies(
    records: &[CpuRecord],
    cpu_core_list: Option<&str>,
    cpu_atom_list: Option<&str>,
    cpufreq_policies: &[CpufreqPolicy],
    fallback_threads: usize,
) -> String {
    let threads = if !records.is_empty() {
        records.len()
    } else {
        fallback_threads
    };
    let policy_max_khz = cpufreq_policies.iter().map(|p| p.max_khz).max().unwrap_or(0);
    let global_max_khz = records
        .iter()
        .map(|r| r.max_khz)
        .max()
        .unwrap_or(0)
        .max(policy_max_khz);
    let freq_part = if global_max_khz > 0 {
        format!(" · up to {:.2} GHz", global_max_khz as f64 / 1_000_000.0)
    } else {
        String::new()
    };

    if records.is_empty() {
        if let Some(arm_clusters) = format_arm_cpufreq_clusters(cpufreq_policies, threads) {
            return arm_clusters;
        }
        return if threads > 0 {
            format!("{threads} threads{freq_part}")
        } else {
            String::new()
        };
    }

    // 1. Primary: Intel hybrid PMU lists (/sys/devices/cpu_core/cpus & /sys/devices/cpu_atom/cpus)
    if let (Some(p_str), Some(e_str)) = (cpu_core_list, cpu_atom_list) {
        let p_set = parse_cpu_list(p_str);
        let e_set = parse_cpu_list(e_str);
        if !p_set.is_empty() && !e_set.is_empty() {
            let mut p_phys = BTreeSet::new();
            let mut e_phys = BTreeSet::new();
            for rec in records {
                if p_set.contains(&rec.cpu_id) {
                    p_phys.insert((rec.package_id, rec.core_id));
                } else if e_set.contains(&rec.cpu_id) {
                    e_phys.insert((rec.package_id, rec.core_id));
                }
            }
            if !p_phys.is_empty() && !e_phys.is_empty() {
                return format!(
                    "{} P-cores + {} E-cores · {threads} threads{freq_part}",
                    p_phys.len(),
                    e_phys.len()
                );
            }
        }
    }

    // 2. Fallback: per-CPU topology/core_type (e.g. "Core" / "Atom" or "Performance" / "Efficiency")
    let mut p_typed = BTreeSet::new();
    let mut e_typed = BTreeSet::new();
    for rec in records {
        if let Some(ct) = rec.core_type.as_deref() {
            let lower = ct.to_ascii_lowercase();
            if lower.contains("core") || lower.contains("perf") || lower.contains("big") {
                p_typed.insert((rec.package_id, rec.core_id));
            } else if lower.contains("atom") || lower.contains("eff") || lower.contains("little") {
                e_typed.insert((rec.package_id, rec.core_id));
            }
        }
    }
    if !p_typed.is_empty() && !e_typed.is_empty() {
        return format!(
            "{} P-cores + {} E-cores · {threads} threads{freq_part}",
            p_typed.len(),
            e_typed.len()
        );
    }

    // 3. Generic physical cores grouping + SMT/ARM big.LITTLE/frequency fallback
    #[derive(Default)]
    struct CoreGroup {
        threads: usize,
        max_khz: u64,
    }
    let mut phys_cores: BTreeMap<(u32, u32), CoreGroup> = BTreeMap::new();
    for rec in records {
        let g = phys_cores.entry((rec.package_id, rec.core_id)).or_default();
        g.threads += 1;
        g.max_khz = g.max_khz.max(rec.max_khz);
    }
    let phys = phys_cores.len();

    let ht_cores = phys_cores.values().filter(|g| g.threads > 1).count();
    let single_cores = phys_cores.values().filter(|g| g.threads == 1).count();
    if ht_cores > 0 && single_cores > 0 {
        return format!("{ht_cores} P-cores + {single_cores} E-cores · {threads} threads{freq_part}");
    }

    // 4. ARM64 big.LITTLE / heterogeneous cpufreq policy clusters (no SMT)
    if threads == phys {
        if let Some(arm_clusters) = format_arm_cpufreq_clusters(cpufreq_policies, phys) {
            return arm_clusters;
        }
    }

    let max_f = phys_cores.values().map(|g| g.max_khz).max().unwrap_or(0);
    let min_f = phys_cores
        .values()
        .filter(|g| g.max_khz > 0)
        .map(|g| g.max_khz)
        .min()
        .unwrap_or(0);
    if max_f > 0 && min_f > 0 && (max_f - min_f) >= 400_000 {
        let threshold = (max_f + min_f) / 2;
        let big = phys_cores.values().filter(|g| g.max_khz >= threshold).count();
        let little = phys - big;
        if big > 0 && little > 0 {
            return format!("{big} P-cores + {little} E-cores · {threads} threads{freq_part}");
        }
    }

    if threads > phys {
        format!("{phys} cores / {threads} threads{freq_part}")
    } else {
        format!("{phys} cores{freq_part}")
    }
}

fn read_cpufreq_policies() -> Vec<CpufreqPolicy> {
    let Ok(entries) = fs::read_dir("/sys/devices/system/cpu/cpufreq") else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|s| s.to_str())
                .map(|n| n.starts_with("policy"))
                .unwrap_or(false)
        })
        .collect();
    dirs.sort();

    let mut out = Vec::new();
    for dir in dirs {
        let cpus_raw = fs::read_to_string(dir.join("related_cpus"))
            .or_else(|_| fs::read_to_string(dir.join("affected_cpus")))
            .unwrap_or_default();
        let cpus = parse_cpu_list(&cpus_raw);
        let max_khz = fs::read_to_string(dir.join("cpuinfo_max_freq"))
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .unwrap_or(0);
        if !cpus.is_empty() && max_khz > 0 {
            out.push(CpufreqPolicy { cpus, max_khz });
        }
    }
    out
}

fn clean_cpu_model(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn cpu_info() -> (String, String) {
    let mut model = String::new();
    let mut logical = 0usize;
    if let Ok(text) = fs::read_to_string("/proc/cpuinfo") {
        for line in text.lines() {
            if line.starts_with("processor") {
                logical += 1;
            } else if model.is_empty() {
                if let Some((k, v)) = line.split_once(':') {
                    let k = k.trim();
                    if k == "model name" || k == "Hardware" || k == "Model" {
                        model = clean_cpu_model(v);
                    }
                }
            }
        }
    }
    // ARM64 fallback (e.g. mainline Linux on Qualcomm Snapdragon / whyred)
    if model.is_empty() {
        let soc_machine = fs::read_to_string("/sys/devices/soc0/machine")
            .or_else(|_| fs::read_to_string("/sys/devices/soc0/soc_id"))
            .ok()
            .map(|s| clean_cpu_model(s.trim_matches('\0')))
            .filter(|s| !s.is_empty());
        let dt_model = fs::read_to_string("/proc/device-tree/model")
            .ok()
            .map(|s| clean_cpu_model(s.trim_matches('\0')))
            .filter(|s| !s.is_empty());
        model = soc_machine
            .or(dt_model)
            .unwrap_or_else(|| "Unknown Processor".into());
    }

    let mut records = Vec::new();
    if let Ok(entries) = fs::read_dir("/sys/devices/system/cpu") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(rest) = name.strip_prefix("cpu") else {
                continue;
            };
            let Ok(cpu_id) = rest.parse::<u32>() else {
                continue;
            };
            let base = entry.path();
            let package_id = fs::read_to_string(base.join("topology/physical_package_id"))
                .ok()
                .and_then(|s| s.trim().parse::<u32>().ok())
                .unwrap_or(0);
            let core_id = fs::read_to_string(base.join("topology/core_id"))
                .ok()
                .and_then(|s| s.trim().parse::<u32>().ok())
                .unwrap_or(cpu_id);
            let core_type = fs::read_to_string(base.join("topology/core_type"))
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            let max_khz = fs::read_to_string(base.join("cpufreq/cpuinfo_max_freq"))
                .ok()
                .and_then(|s| s.trim().parse::<u64>().ok())
                .unwrap_or(0);
            records.push(CpuRecord {
                cpu_id,
                package_id,
                core_id,
                core_type,
                max_khz,
            });
        }
    }
    records.sort_by_key(|r| r.cpu_id);

    let cpu_core_list = fs::read_to_string("/sys/devices/cpu_core/cpus").ok();
    let cpu_atom_list = fs::read_to_string("/sys/devices/cpu_atom/cpus").ok();
    let policies = read_cpufreq_policies();
    let summary = format_cpu_topology_with_policies(
        &records,
        cpu_core_list.as_deref(),
        cpu_atom_list.as_deref(),
        &policies,
        logical,
    );

    (model, summary)
}

// ========================================================================= Memory

fn memory_info() -> (String, String, f32) {
    let text = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let mut total_kb = 0u64;
    let mut avail_kb = 0u64;
    let mut swap_total_kb = 0u64;
    let mut swap_free_kb = 0u64;

    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let Some(key) = parts.next() else { continue };
        let val = parts.next().and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
        match key {
            "MemTotal:" => total_kb = val,
            "MemAvailable:" => avail_kb = val,
            "SwapTotal:" => swap_total_kb = val,
            "SwapFree:" => swap_free_kb = val,
            _ => {}
        }
    }

    let to_gib = |kb: u64| kb as f64 / (1024.0 * 1024.0);
    let used_kb = total_kb.saturating_sub(avail_kb);
    let ratio = if total_kb > 0 {
        (used_kb as f64 / total_kb as f64).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    let pct = (ratio * 100.0).round() as u32;
    let summary = format!(
        "{:.1} GiB / {:.1} GiB ({pct}%)",
        to_gib(used_kb),
        to_gib(total_kb)
    );

    let mut detail = format!("{:.1} GiB free", to_gib(avail_kb));
    if swap_total_kb > 0 {
        let swap_used = swap_total_kb.saturating_sub(swap_free_kb);
        detail.push_str(&format!(
            " · Swap {:.1}/{:.1} GiB",
            to_gib(swap_used),
            to_gib(swap_total_kb)
        ));
    }
    (summary, detail, ratio)
}

// ========================================================================= GPUs

fn lookup_pci_ids(vendor_hex: &str, device_hex: &str) -> Option<String> {
    let target_v = vendor_hex.to_ascii_lowercase();
    let target_d = device_hex.to_ascii_lowercase();
    let text = fs::read_to_string("/usr/share/hwdata/pci.ids")
        .or_else(|_| fs::read_to_string("/usr/share/misc/pci.ids"))
        .ok()?;
    let mut vendor_name = String::new();
    let mut in_vendor = false;
    for line in text.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if !line.starts_with('\t') {
            if in_vendor {
                break;
            }
            if let Some((code, name)) = line.split_once("  ") {
                if code.trim().eq_ignore_ascii_case(&target_v) {
                    vendor_name = name.trim().replace("Corporation", "").trim().to_string();
                    in_vendor = true;
                }
            }
        } else if in_vendor && !line.starts_with("\t\t") {
            let trimmed = line.trim_start_matches('\t');
            if let Some((code, name)) = trimmed.split_once("  ") {
                if code.trim().eq_ignore_ascii_case(&target_d) {
                    let dev = name.trim();
                    return Some(if vendor_name.is_empty() {
                        dev.to_string()
                    } else {
                        format!("{vendor_name} {dev}")
                    });
                }
            }
        }
    }
    (!vendor_name.is_empty()).then_some(vendor_name)
}

fn clean_gpu_name(raw: &str) -> String {
    let no_rev = raw.split(" (rev ").next().unwrap_or(raw);
    let cleaned = no_rev
        .replace("Corporation ", "")
        .replace("Inc. ", "")
        .trim()
        .to_string();
    // Simplify "NVIDIA AD107M [GeForce RTX 4060 Max-Q / Mobile]" -> "NVIDIA GeForce RTX 4060 Max-Q / Mobile"
    if let Some(bracket_start) = cleaned.find('[') {
        if let Some(bracket_end) = cleaned[bracket_start + 1..].find(']') {
            let inside = cleaned[bracket_start + 1..bracket_start + 1 + bracket_end].trim();
            let prefix = cleaned[..bracket_start].trim();
            if prefix.starts_with("NVIDIA") && inside.contains("GeForce") {
                return format!("NVIDIA {inside}");
            }
        }
    }
    cleaned
}

/// Parses ARM SoC GPU strings from `/sys/class/kgsl/kgsl-3d0/gpu_model` or
/// `/sys/class/drm/card*/device/of_node/compatible` (e.g. `Adreno509`,
/// `qcom,adreno-509.0`, `arm,mali-g78`).
pub fn parse_arm_gpu_name(raw: &str) -> Option<String> {
    for token in raw.split('\0').map(str::trim).filter(|s| !s.is_empty()) {
        let lower = token.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("qcom,adreno-") {
            let model = rest.split('.').next().unwrap_or(rest).trim();
            if !model.is_empty() {
                return Some(format!("Qualcomm Adreno {}", model.to_ascii_uppercase()));
            }
        }
        if lower.starts_with("adreno") {
            let rest = token[6..].trim_start_matches(|c: char| c == ' ' || c == '-' || c == '_');
            if !rest.is_empty() {
                return Some(format!("Qualcomm Adreno {rest}"));
            }
        }
        if let Some(rest) = lower.strip_prefix("arm,mali-") {
            let model = rest.trim();
            if !model.is_empty() {
                return Some(format!("ARM Mali-{}", model.to_ascii_uppercase()));
            }
        }
        if lower.contains("brcm,") && (lower.contains("v3d") || lower.contains("vc4") || lower.contains("vc5")) {
            return Some("Broadcom VideoCore".into());
        }
    }
    None
}

fn gpu_info() -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(output) = Command::new("lspci")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
    {
        if output.status.success() {
            let stdout = String::from_utf8_lossy(&output.stdout);
            for line in stdout.lines() {
                let lower = line.to_ascii_lowercase();
                if lower.contains("vga compatible controller")
                    || lower.contains("3d controller")
                    || lower.contains("display controller")
                {
                    if let Some((_, rest)) = line.split_once(": ") {
                        let cleaned = clean_gpu_name(rest);
                        if !cleaned.is_empty() && !out.contains(&cleaned) {
                            out.push(cleaned);
                        }
                    }
                }
            }
        }
    }

    // ARM KGSL fallback (Qualcomm Adreno on Android/mainline kernels, e.g. whyred Adreno 509)
    if out.is_empty() {
        if let Ok(model) = fs::read_to_string("/sys/class/kgsl/kgsl-3d0/gpu_model") {
            if let Some(parsed) = parse_arm_gpu_name(&model) {
                out.push(parsed);
            } else {
                let trimmed = model.trim();
                if !trimmed.is_empty() {
                    out.push(trimmed.to_string());
                }
            }
        }
    }

    // Fallback: inspect /sys/class/drm/card*/device/{of_node/compatible,uevent} and resolve via pci.ids
    if out.is_empty() {
        if let Ok(entries) = fs::read_dir("/sys/class/drm") {
            let mut cards: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    let n = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
                    n.starts_with("card") && !n.contains('-')
                })
                .collect();
            cards.sort();
            for card in cards {
                if let Ok(compat_bytes) = fs::read(card.join("device/of_node/compatible")) {
                    let compat_str = String::from_utf8_lossy(&compat_bytes);
                    if let Some(parsed) = parse_arm_gpu_name(&compat_str) {
                        if !out.contains(&parsed) {
                            out.push(parsed);
                        }
                        continue;
                    }
                }
                if let Ok(uevent) = fs::read_to_string(card.join("device/uevent")) {
                    let mut driver = String::new();
                    let mut pci_id = String::new();
                    let mut of_compat = String::new();
                    for line in uevent.lines() {
                        if let Some(v) = line.strip_prefix("DRIVER=") {
                            driver = v.to_string();
                        } else if let Some(v) = line.strip_prefix("PCI_ID=") {
                            pci_id = v.to_string();
                        } else if let Some(v) = line.strip_prefix("OF_COMPATIBLE_0=") {
                            of_compat = v.to_string();
                        }
                    }
                    let resolved = parse_arm_gpu_name(&of_compat).or_else(|| {
                        pci_id
                            .split_once(':')
                            .and_then(|(v, d)| lookup_pci_ids(v, d))
                            .map(|s| clean_gpu_name(&s))
                    });
                    let desc = if let Some(name) = resolved {
                        name
                    } else if !driver.is_empty() && !pci_id.is_empty() {
                        format!("{driver} ({pci_id})")
                    } else {
                        driver
                    };
                    if !desc.is_empty() && !out.contains(&desc) {
                        out.push(desc);
                    }
                }
            }
        }
    }
    out
}

// ========================================================================= Storage

#[derive(Clone, Debug)]
pub struct MountCandidate {
    pub mount_point: String,
    pub fs_type: String,
    #[allow(dead_code)]
    pub source: String,
    pub dev_id: u64,
    pub total_bytes: u128,
    pub used_bytes: u128,
    pub avail_bytes: u128,
}

pub fn is_virtual_fs(fs_type: &str) -> bool {
    let lower = fs_type.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "tmpfs"
            | "devtmpfs"
            | "ramfs"
            | "overlay"
            | "squashfs"
            | "proc"
            | "sysfs"
            | "cgroup"
            | "cgroup2"
            | "devpts"
            | "mqueue"
            | "hugetlbfs"
            | "pstore"
            | "securityfs"
            | "debugfs"
            | "tracefs"
            | "configfs"
            | "fusectl"
            | "autofs"
            | "efivarfs"
            | "bpf"
            | "binfmt_misc"
            | "nsfs"
            | "rpc_pipefs"
            | "fuse.portal"
            | "fuse.gvfsd-fuse"
            | "fuse.lxcfs"
    )
}

fn format_storage_mount(label: &str, m: &MountCandidate) -> StorageMount {
    let gib = 1024.0 * 1024.0 * 1024.0;
    let ratio = if m.total_bytes > 0 {
        (m.used_bytes as f64 / m.total_bytes as f64).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    let pct = (ratio * 100.0).round() as u32;
    StorageMount {
        label: label.to_string(),
        summary: format!(
            "{:.1} GiB / {:.1} GiB ({pct}%)",
            m.used_bytes as f64 / gib,
            m.total_bytes as f64 / gib
        ),
        detail: format!("{:.1} GiB free", m.avail_bytes as f64 / gib),
        used_ratio: ratio,
    }
}

fn is_ignored_mount_point(mp: &str) -> bool {
    mp == "/boot"
        || mp == "/boot/efi"
        || mp == "/efi"
        || mp.starts_with("/snap/")
        || mp.starts_with("/run/")
        || mp.starts_with("/dev/")
        || mp.starts_with("/proc/")
        || mp.starts_with("/sys/")
        || mp.starts_with("/var/lib/docker/")
}

/// Filters out virtual/tmpfs/overlay/zero-used mounts, deduplicates mounts
/// sharing the same underlying device (`dev_id` / `st_dev`), and returns
/// `(primary_internal_storage, optional_separate_home_storage)`.
pub fn select_storage_mounts(
    candidates: &[MountCandidate],
    home_dir: Option<&str>,
) -> (StorageMount, Option<StorageMount>) {
    let real: Vec<&MountCandidate> = candidates
        .iter()
        .filter(|c| {
            !is_virtual_fs(&c.fs_type)
                && c.total_bytes > 0
                && c.used_bytes > 0
                && !is_ignored_mount_point(&c.mount_point)
        })
        .collect();

    if real.is_empty() {
        return (StorageMount::default(), None);
    }

    // Deduplicate by underlying device ID (prefer cleaner/higher-priority mount point per device)
    let priority = |mp: &str| -> usize {
        if mp == "/" {
            0
        } else if mp == "/home" {
            1
        } else if home_dir.map(|h| h == mp).unwrap_or(false) {
            2
        } else if mp == "/data" {
            3
        } else if mp == "/usr" {
            4
        } else {
            10 + mp.len()
        }
    };

    let mut by_dev: BTreeMap<u64, &MountCandidate> = BTreeMap::new();
    for c in &real {
        by_dev
            .entry(c.dev_id)
            .and_modify(|existing| {
                if priority(&c.mount_point) < priority(&existing.mount_point) {
                    *existing = c;
                }
            })
            .or_insert(c);
    }

    let mut unique: Vec<&MountCandidate> = by_dev.into_values().collect();
    unique.sort_by(|a, b| {
        priority(&a.mount_point)
            .cmp(&priority(&b.mount_point))
            .then_with(|| b.total_bytes.cmp(&a.total_bytes))
    });

    let primary = unique[0];
    let primary_mount = format_storage_mount("Internal Storage", primary);

    // Show separate Home Storage ONLY when /home or $HOME lives on a distinct real block device
    let home_candidate = unique.iter().skip(1).find(|c| {
        c.mount_point == "/home" || home_dir.map(|h| h == c.mount_point).unwrap_or(false)
    });
    let home_mount = home_candidate.map(|h| format_storage_mount("Home Storage", h));

    (primary_mount, home_mount)
}

fn stat_mount_candidate(mount_point: &str, fs_type: &str, source: &str) -> Option<MountCandidate> {
    let cpath = std::ffi::CString::new(mount_point).ok()?;
    unsafe {
        let mut sb: libc::stat = std::mem::zeroed();
        if libc::stat(cpath.as_ptr(), &mut sb) != 0 {
            return None;
        }
        // Skip single-file bind mounts (e.g. /etc/resolv.conf or ~/.bashrc)
        if (sb.st_mode & libc::S_IFMT) != libc::S_IFDIR {
            return None;
        }
        let mut st: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(cpath.as_ptr(), &mut st) != 0 || st.f_blocks == 0 {
            return None;
        }
        let frsize = st.f_frsize as u128;
        let total_bytes = st.f_blocks as u128 * frsize;
        let avail_bytes = st.f_bavail as u128 * frsize;
        let used_bytes = total_bytes.saturating_sub(st.f_bfree as u128 * frsize);
        Some(MountCandidate {
            mount_point: mount_point.to_string(),
            fs_type: fs_type.to_string(),
            source: source.to_string(),
            dev_id: sb.st_dev as u64,
            total_bytes,
            used_bytes,
            avail_bytes,
        })
    }
}

fn unescape_mount_path(raw: &str) -> String {
    raw.replace("\\040", " ")
        .replace("\\011", "\t")
        .replace("\\012", "\n")
        .replace("\\134", "\\")
}

fn storage_info() -> (StorageMount, Option<StorageMount>) {
    let home_env = std::env::var("HOME").ok();
    let mut mounts_by_target: BTreeMap<String, (String, String)> = BTreeMap::new();
    if let Ok(text) = fs::read_to_string("/proc/mounts") {
        for line in text.lines() {
            let mut parts = line.split_whitespace();
            let Some(src) = parts.next() else { continue };
            let Some(dst) = parts.next() else { continue };
            let Some(fstype) = parts.next() else { continue };
            let dst = unescape_mount_path(dst);
            mounts_by_target.insert(dst, (src.to_string(), fstype.to_string()));
        }
    }

    let mut candidates = Vec::new();
    for (target, (src, fstype)) in mounts_by_target {
        if is_virtual_fs(&fstype) || is_ignored_mount_point(&target) {
            continue;
        }
        if let Some(cand) = stat_mount_candidate(&target, &fstype, &src) {
            candidates.push(cand);
        }
    }

    select_storage_mounts(&candidates, home_env.as_deref())
}

// ========================================================================= Cameras

#[derive(Clone, Debug)]
pub struct V4lNode {
    pub name: String,
    pub index: Option<u32>,
    pub device_id: String,
}

fn clean_camera_name(raw: &str) -> String {
    let trimmed = raw.trim();
    // Collapse duplicated UVC names like "HD Webcam: HD Webcam" -> "HD Webcam"
    if let Some((left, right)) = trimmed.split_once(':') {
        let l = left.trim();
        let r = right.trim();
        if l.eq_ignore_ascii_case(r) && !l.is_empty() {
            return l.to_string();
        }
    }
    trimmed.to_string()
}

/// Deduplicates video4linux nodes by keeping capture nodes (`index == 0` when
/// available) and collapsing identical `(cleaned_name, device_id)` pairs.
pub fn deduplicate_cameras(nodes: &[V4lNode]) -> Vec<String> {
    let mut seen_keys = BTreeSet::new();
    let mut out = Vec::new();
    for node in nodes {
        if let Some(idx) = node.index {
            if idx != 0 {
                continue;
            }
        }
        let cleaned = clean_camera_name(&node.name);
        if cleaned.is_empty() {
            continue;
        }
        let key = (cleaned.to_ascii_lowercase(), node.device_id.clone());
        if seen_keys.insert(key) {
            out.push(cleaned);
        }
    }
    out
}

fn camera_info() -> Vec<String> {
    let Ok(entries) = fs::read_dir("/sys/class/video4linux") else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|s| s.to_str())
                .map(|n| n.starts_with("video"))
                .unwrap_or(false)
        })
        .collect();
    paths.sort();

    let mut nodes = Vec::new();
    for path in paths {
        let name = fs::read_to_string(path.join("name"))
            .unwrap_or_default()
            .trim()
            .to_string();
        let index = fs::read_to_string(path.join("index"))
            .ok()
            .and_then(|s| s.trim().parse::<u32>().ok());
        let device_id = fs::canonicalize(path.join("device"))
            .or_else(|_| fs::read_link(path.join("device")))
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|_| path.to_string_lossy().into_owned());
        nodes.push(V4lNode {
            name,
            index,
            device_id,
        });
    }
    deduplicate_cameras(&nodes)
}

// ========================================================================= Display & Uptime

fn drm_connected_display() -> Option<(String, String)> {
    let entries = fs::read_dir("/sys/class/drm").ok()?;
    let mut conns: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let n = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
            n.starts_with("card") && n.contains('-')
        })
        .collect();
    conns.sort();
    for conn in conns {
        let status = fs::read_to_string(conn.join("status")).unwrap_or_default();
        if status.trim() != "connected" {
            continue;
        }
        let modes = fs::read_to_string(conn.join("modes")).unwrap_or_default();
        if let Some(first_mode) = modes.lines().map(str::trim).find(|l| !l.is_empty()) {
            let raw_name = conn.file_name().and_then(|s| s.to_str()).unwrap_or("");
            let out_name = raw_name
                .split_once('-')
                .map(|(_, rest)| rest.to_string())
                .unwrap_or_else(|| raw_name.to_string());
            return Some((out_name, first_mode.to_string()));
        }
    }
    None
}

fn display_info() -> String {
    let st = crate::backends::display::display_state();
    let scale_str = crate::backends::display::SCALE_VALUES
        .get(st.scale_index.max(0) as usize)
        .copied()
        .unwrap_or("1");
    let scale_pct = (scale_str.parse::<f32>().unwrap_or(1.0) * 100.0).round() as i32;
    let res = st.resolution.replace('x', "×");
    if !st.output_name.is_empty() && !res.is_empty() && res != "Unknown" {
        format!("{} · {res} · {scale_pct}% scale", st.output_name)
    } else if !res.is_empty() && res != "Unknown" {
        format!("{res} · {scale_pct}% scale")
    } else if let Some((out_name, mode)) = drm_connected_display() {
        let mode_fmt = mode.replace('x', "×");
        format!("{out_name} · {mode_fmt} · {scale_pct}% scale")
    } else {
        String::new()
    }
}

fn uptime_info() -> String {
    let secs = fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok())
        .unwrap_or(0.0) as u64;
    if secs == 0 {
        return String::new();
    }
    let days = secs / 86_400;
    let hours = (secs % 86_400) / 3_600;
    let mins = (secs % 3_600) / 60;
    if days > 0 {
        format!("{days}d {hours}h {mins}m")
    } else if hours > 0 {
        format!("{hours}h {mins}m")
    } else {
        format!("{mins}m")
    }
}

/// Copies `text` to the Wayland/X11 clipboard using whichever helper is present.
pub fn copy_to_clipboard(text: &str) -> bool {
    for (cmd, args) in [
        ("wl-copy", &[][..]),
        ("xclip", &["-selection", "clipboard"][..]),
        ("xsel", &["--clipboard", "--input"][..]),
    ] {
        if let Ok(mut child) = Command::new(cmd)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            if let Some(mut stdin) = child.stdin.take() {
                use std::io::Write;
                let _ = stdin.write_all(text.as_bytes());
            }
            if child.wait().map(|s| s.success()).unwrap_or(false) {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_hybrid_pe_topology_parser() {
        // Matches host Alder Lake-P: 6 P-cores (cpus 0-11, 2 threads each) + 4 E-cores (cpus 12-15)
        let mut records = Vec::new();
        let p_core_ids = [0u32, 0, 4, 4, 8, 8, 12, 12, 16, 16, 20, 20];
        for (i, &cid) in p_core_ids.iter().enumerate() {
            records.push(CpuRecord {
                cpu_id: i as u32,
                package_id: 0,
                core_id: cid,
                core_type: None,
                max_khz: if cid == 8 || cid == 12 { 4_700_000 } else { 4_600_000 },
            });
        }
        for i in 0..4u32 {
            records.push(CpuRecord {
                cpu_id: 12 + i,
                package_id: 0,
                core_id: 28 + i,
                core_type: None,
                max_khz: 3_500_000,
            });
        }

        let summary = format_cpu_topology(&records, Some("0-11"), Some("12-15"), 16);
        assert_eq!(summary, "6 P-cores + 4 E-cores · 16 threads · up to 4.70 GHz");
    }

    #[test]
    fn cpu_non_hybrid_topology_fallback() {
        let mut records = Vec::new();
        for core in 0..8u32 {
            for t in 0..2u32 {
                records.push(CpuRecord {
                    cpu_id: core * 2 + t,
                    package_id: 0,
                    core_id: core,
                    core_type: None,
                    max_khz: 5_100_000,
                });
            }
        }
        let summary = format_cpu_topology(&records, None, None, 16);
        assert_eq!(summary, "8 cores / 16 threads · up to 5.10 GHz");
    }

    #[test]
    fn camera_deduplication_filters_metadata_nodes() {
        let nodes = vec![
            V4lNode {
                name: "HD Webcam: HD Webcam".into(),
                index: Some(0),
                device_id: "/sys/devices/usb1/1-6:1.0".into(),
            },
            V4lNode {
                name: "HD Webcam: HD Webcam".into(),
                index: Some(1),
                device_id: "/sys/devices/usb1/1-6:1.0".into(),
            },
            V4lNode {
                name: "IR Camera".into(),
                index: Some(0),
                device_id: "/sys/devices/usb1/1-6:1.2".into(),
            },
            V4lNode {
                name: "IR Camera".into(),
                index: Some(0),
                device_id: "/sys/devices/usb1/1-6:1.2".into(),
            },
        ];
        let cams = deduplicate_cameras(&nodes);
        assert_eq!(cams, vec!["HD Webcam".to_string(), "IR Camera".to_string()]);
    }

    #[test]
    fn arm64_big_little_cpufreq_cluster_formatting() {
        // Qualcomm Snapdragon 636 (Xiaomi Redmi Note 5 Pro / whyred):
        // policy0: cpus 0 1 2 3 @ 1.60 GHz, policy4: cpus 4 5 6 7 @ 1.80 GHz
        let policies = vec![
            CpufreqPolicy {
                cpus: parse_cpu_list("0 1 2 3"),
                max_khz: 1_600_000,
            },
            CpufreqPolicy {
                cpus: parse_cpu_list("4 5 6 7"),
                max_khz: 1_800_000,
            },
        ];
        let records: Vec<CpuRecord> = (0..8u32)
            .map(|id| CpuRecord {
                cpu_id: id,
                package_id: 0,
                core_id: id,
                core_type: None,
                max_khz: if id >= 4 { 1_800_000 } else { 1_600_000 },
            })
            .collect();

        let summary = format_cpu_topology_with_policies(&records, None, None, &policies, 8);
        assert_eq!(summary, "4× 1.80 GHz + 4× 1.60 GHz · 8 cores");

        // Tri-cluster ARM64 SoC (1 prime + 3 big + 4 little)
        let tri_policies = vec![
            CpufreqPolicy { cpus: parse_cpu_list("0-3"), max_khz: 1_800_000 },
            CpufreqPolicy { cpus: parse_cpu_list("4-6"), max_khz: 2_400_000 },
            CpufreqPolicy { cpus: parse_cpu_list("7"), max_khz: 2_840_000 },
        ];
        assert_eq!(
            format_arm_cpufreq_clusters(&tri_policies, 8).as_deref(),
            Some("1× 2.84 GHz + 3× 2.40 GHz + 4× 1.80 GHz · 8 cores")
        );
    }

    #[test]
    fn arm_gpu_name_parsing() {
        assert_eq!(parse_arm_gpu_name("Adreno509").as_deref(), Some("Qualcomm Adreno 509"));
        assert_eq!(
            parse_arm_gpu_name("qcom,adreno-509.0\0qcom,adreno\0").as_deref(),
            Some("Qualcomm Adreno 509")
        );
        assert_eq!(
            parse_arm_gpu_name("arm,mali-g78\0arm,mali-valhall\0").as_deref(),
            Some("ARM Mali-G78")
        );
    }

    #[test]
    fn smart_storage_skips_tmpfs_zero_and_deduplicates_same_st_dev() {
        let gib = 1024u128 * 1024 * 1024;
        // Case 1: Sandbox environment where `/` is 0-used tmpfs and `/home/evgeniy` + `/usr` share ext4 dev 2049
        let sandbox_mounts = vec![
            MountCandidate {
                mount_point: "/".into(),
                fs_type: "tmpfs".into(),
                source: "tmpfs".into(),
                dev_id: 42,
                total_bytes: 8 * gib,
                used_bytes: 0,
                avail_bytes: 8 * gib,
            },
            MountCandidate {
                mount_point: "/home/evgeniy".into(),
                fs_type: "ext4".into(),
                source: "/dev/nvme0n1p2".into(),
                dev_id: 2049,
                total_bytes: 920 * gib,
                used_bytes: 507 * gib,
                avail_bytes: 366 * gib,
            },
            MountCandidate {
                mount_point: "/usr".into(),
                fs_type: "ext4".into(),
                source: "/dev/nvme0n1p2".into(),
                dev_id: 2049,
                total_bytes: 920 * gib,
                used_bytes: 507 * gib,
                avail_bytes: 366 * gib,
            },
        ];
        let (root, home) = select_storage_mounts(&sandbox_mounts, Some("/home/evgeniy"));
        assert_eq!(root.label, "Internal Storage");
        assert!(root.summary.contains("507.0 GiB / 920.0 GiB"), "got: {}", root.summary);
        assert!(home.is_none(), "Same st_dev must not duplicate into Home Storage");

        // Case 2: Standard Linux with `/` and `/home` on the SAME partition -> deduplicated
        let single_disk = vec![
            MountCandidate {
                mount_point: "/".into(),
                fs_type: "btrfs".into(),
                source: "/dev/mmcblk0p2".into(),
                dev_id: 100,
                total_bytes: 64 * gib,
                used_bytes: 20 * gib,
                avail_bytes: 44 * gib,
            },
            MountCandidate {
                mount_point: "/home".into(),
                fs_type: "btrfs".into(),
                source: "/dev/mmcblk0p2".into(),
                dev_id: 100,
                total_bytes: 64 * gib,
                used_bytes: 20 * gib,
                avail_bytes: 44 * gib,
            },
        ];
        let (root2, home2) = select_storage_mounts(&single_disk, Some("/home/user"));
        assert!(root2.summary.contains("20.0 GiB / 64.0 GiB"));
        assert!(home2.is_none());

        // Case 3: Distinct `/home` partition (`dev_id` differs) -> both shown
        let split_disk = vec![
            MountCandidate {
                mount_point: "/".into(),
                fs_type: "ext4".into(),
                source: "/dev/nvme0n1p2".into(),
                dev_id: 100,
                total_bytes: 100 * gib,
                used_bytes: 40 * gib,
                avail_bytes: 60 * gib,
            },
            MountCandidate {
                mount_point: "/home".into(),
                fs_type: "ext4".into(),
                source: "/dev/nvme0n1p3".into(),
                dev_id: 200,
                total_bytes: 500 * gib,
                used_bytes: 250 * gib,
                avail_bytes: 250 * gib,
            },
        ];
        let (root3, home3) = select_storage_mounts(&split_disk, Some("/home/user"));
        assert!(root3.summary.contains("40.0 GiB / 100.0 GiB"));
        let home3 = home3.expect("Distinct /home st_dev should be returned");
        assert_eq!(home3.label, "Home Storage");
        assert!(home3.summary.contains("250.0 GiB / 500.0 GiB"));
    }
}
