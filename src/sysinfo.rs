// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Hardware, OS, kernel, CPU core topology, memory, GPU, and storage info
//! collected directly from Linux (`/etc/os-release`, `/proc`, `/sys`, `uname`,
//! `statvfs`, `lspci`).

use std::collections::{BTreeMap, HashSet};
use std::ffi::{CStr, CString};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Clone, Debug, Default)]
pub struct SystemInfo {
    pub os_name: String,
    pub os_version: String,
    pub os_logo_name: String,
    pub os_logo_path: Option<PathBuf>,
    pub os_url: String,
    pub desktop_env: String,
    pub window_system: String,
    pub kernel_release: String,
    pub kernel_arch: String,
    pub cpu_model: String,
    pub cpu_cores_summary: String,
    pub memory_total: String,
    pub memory_detail: String,
    pub gpus: Vec<String>,
    pub storage: String,
    pub storage_percent: f32,
    pub cameras: Vec<String>,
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
        let os_version = os
            .get("VERSION")
            .or_else(|| os.get("VERSION_ID"))
            .or_else(|| os.get("BUILD_ID"))
            .cloned()
            .unwrap_or_default();
        let os_logo_name = os.get("LOGO").cloned().unwrap_or_default();
        let os_logo_path = find_distro_logo(&os_logo_name);
        let os_url = os.get("HOME_URL").cloned().unwrap_or_default();

        let (kernel_release, kernel_arch) = kernel_info();
        let (cpu_model, cpu_cores_summary) = cpu_info();
        let (memory_total, memory_detail) = memory_info();
        let gpus = gpu_info();
        let (storage, storage_percent) = internal_storage_info();
        let cameras = camera_info();
        let hostname = fs::read_to_string("/proc/sys/kernel/hostname")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "localhost".into());
        let uptime = uptime_info();

        let desktop_env = "Rustma Plasma Mobile 6".to_string();
        let window_system = "Wayland · Slint".to_string();

        Self {
            os_name,
            os_version,
            os_logo_name,
            os_logo_path,
            os_url,
            desktop_env,
            window_system,
            kernel_release,
            kernel_arch,
            cpu_model,
            cpu_cores_summary,
            memory_total,
            memory_detail,
            gpus,
            storage,
            storage_percent,
            cameras,
            hostname,
            uptime,
        }
    }

    pub fn os_display_title(&self) -> String {
        if !self.os_version.is_empty() && !self.os_name.contains(&self.os_version) {
            format!("{} ({})", self.os_name, self.os_version)
        } else {
            self.os_name.clone()
        }
    }

    pub fn cameras_summary(&self) -> String {
        if self.cameras.is_empty() {
            "None detected".into()
        } else {
            self.cameras.join(", ")
        }
    }

    pub fn gpu_summary(&self) -> String {
        if self.gpus.is_empty() {
            "Unknown GPU".into()
        } else {
            self.gpus.join("\n")
        }
    }

    pub fn format_for_clipboard(&self) -> String {
        let mut lines = vec![
            format!("Operating System: {}", self.os_name),
            format!("Desktop Environment: {}", self.desktop_env),
            format!("Graphics Platform: {}", self.window_system),
            format!("Kernel Version: {} ({})", self.kernel_release, self.kernel_arch),
            format!("Processor: {}", self.cpu_model),
            format!("CPU Cores: {}", self.cpu_cores_summary),
            format!("Memory: {} ({})", self.memory_total, self.memory_detail),
        ];
        if !self.gpus.is_empty() {
            for (idx, gpu) in self.gpus.iter().enumerate() {
                if self.gpus.len() == 1 {
                    lines.push(format!("Graphics Processor: {gpu}"));
                } else {
                    lines.push(format!("Graphics Processor {}: {gpu}", idx + 1));
                }
            }
        }
        if !self.storage.is_empty() {
            lines.push(format!("Internal Storage: {}", self.storage));
        }
        if !self.cameras.is_empty() {
            lines.push(format!("Cameras: {}", self.cameras.join(", ")));
        }
        lines.push(format!("Hostname: {}", self.hostname));
        if !self.uptime.is_empty() {
            lines.push(format!("Uptime: {}", self.uptime));
        }
        lines.join("\n")
    }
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

fn find_distro_logo(logo: &str) -> Option<PathBuf> {
    if logo.is_empty() {
        return None;
    }
    let direct = Path::new(logo);
    if direct.is_absolute() && direct.is_file() {
        return Some(direct.to_path_buf());
    }
    // Prefer dark-theme variant ("<logo>-dark.svg") first so text stays legible on dark UI.
    let stems = [
        format!("{logo}-dark"),
        logo.to_string(),
        format!("{logo}-logo-dark"),
        format!("{logo}-logo"),
    ];
    let dirs = [
        "/usr/share/pixmaps",
        "/usr/share/icons/hicolor/scalable/apps",
        "/usr/share/icons/hicolor/256x256/apps",
        "/usr/share/icons/hicolor/128x128/apps",
        "/usr/share/icons/breeze/places/96",
        "/usr/share/icons/breeze/apps/48",
    ];
    for dir in dirs {
        for stem in &stems {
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
            return (release, format!("{machine}, {bits}"));
        }
    }
    ("Unknown".into(), "Unknown".into())
}

/// One frequency cluster parsed from `/sys/devices/system/cpu/cpufreq/policy*`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CpuCluster {
    pub cores: usize,
    pub max_khz: u64,
}

/// Parses a Linux CPU list or space-separated CPU IDs (e.g. `"0-3"`, `"4 5 6 7"`, `"0,2-3"`).
pub fn count_cpu_list(spec: &str) -> usize {
    let mut ids: HashSet<u32> = HashSet::new();
    for part in spec.split(|c: char| c == ',' || c.is_whitespace()) {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        if let Some((a, b)) = part.split_once('-') {
            if let (Ok(start), Ok(end)) = (a.trim().parse::<u32>(), b.trim().parse::<u32>()) {
                let (lo, hi) = if start <= end { (start, end) } else { (end, start) };
                for id in lo..=hi {
                    ids.insert(id);
                }
            }
        } else if let Ok(id) = part.parse::<u32>() {
            ids.insert(id);
        }
    }
    ids.len()
}

/// Parses ARM64 big.LITTLE / multi-cluster topology from `cpufreq/policy*`
/// directories containing `related_cpus` (or `affected_cpus`) and `cpuinfo_max_freq`.
pub fn parse_cpufreq_clusters(cpufreq_dir: &Path) -> Vec<CpuCluster> {
    let Ok(entries) = fs::read_dir(cpufreq_dir) else {
        return Vec::new();
    };
    let mut by_freq: BTreeMap<u64, usize> = BTreeMap::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("policy") {
            continue;
        }
        let path = entry.path();
        let cpus_str = fs::read_to_string(path.join("related_cpus"))
            .or_else(|_| fs::read_to_string(path.join("affected_cpus")))
            .unwrap_or_default();
        let count = count_cpu_list(&cpus_str);
        if count == 0 {
            continue;
        }
        let max_khz = fs::read_to_string(path.join("cpuinfo_max_freq"))
            .or_else(|_| fs::read_to_string(path.join("scaling_max_freq")))
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .unwrap_or(0);
        *by_freq.entry(max_khz).or_insert(0) += count;
    }
    let mut clusters: Vec<CpuCluster> = by_freq
        .into_iter()
        .map(|(max_khz, cores)| CpuCluster { cores, max_khz })
        .collect();
    // Highest frequency cluster first (Prime / big / P-cores first)
    clusters.sort_by(|a, b| b.max_khz.cmp(&a.max_khz));
    clusters
}

/// Formats ARM64 big.LITTLE / multi-cluster cpufreq policies into a minimalist
/// human-readable subtitle (e.g. `"4 big + 4 LITTLE · 8 cores · up to 1.80 GHz"`
/// or `"1 Prime + 3 Perf + 4 Eff · 8 cores · up to 3.20 GHz"`).
pub fn format_arm_clusters_summary(clusters: &[CpuCluster], total_threads: usize) -> Option<String> {
    if clusters.len() < 2 {
        return None;
    }
    let max_khz = clusters.iter().map(|c| c.max_khz).max().unwrap_or(0);
    let min_khz = clusters
        .iter()
        .filter(|c| c.max_khz > 0)
        .map(|c| c.max_khz)
        .min()
        .unwrap_or(0);
    if max_khz == 0 || min_khz == 0 || max_khz.saturating_sub(min_khz) < 50_000 {
        return None;
    }
    let total_cores: usize = clusters.iter().map(|c| c.cores).sum();
    let threads = total_threads.max(total_cores);
    let freq_suffix = format!(" · up to {:.2} GHz", max_khz as f64 / 1_000_000.0);

    let breakdown = match clusters.len() {
        2 => format!("{} big + {} LITTLE", clusters[0].cores, clusters[1].cores),
        3 => format!(
            "{} Prime + {} Perf + {} Eff",
            clusters[0].cores, clusters[1].cores, clusters[2].cores
        ),
        _ => clusters
            .iter()
            .map(|c| format!("{}×{:.2}GHz", c.cores, c.max_khz as f64 / 1_000_000.0))
            .collect::<Vec<_>>()
            .join(" + "),
    };

    if threads > total_cores {
        Some(format!("{breakdown} · {threads} threads{freq_suffix}"))
    } else {
        Some(format!("{breakdown} · {total_cores} cores{freq_suffix}"))
    }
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
                        model = v.trim().to_string();
                    }
                }
            }
        }
    }
    // ARM64 / mobile SoC fallback (Device Tree model when /proc/cpuinfo has no model name)
    if model.is_empty() {
        for dt_path in [
            "/sys/firmware/devicetree/base/model",
            "/proc/device-tree/model",
        ] {
            if let Ok(raw) = fs::read_to_string(dt_path) {
                let cleaned = raw.trim_matches(|c: char| c == '\0' || c.is_whitespace());
                if !cleaned.is_empty() {
                    model = cleaned.to_string();
                    break;
                }
            }
        }
    }
    if model.is_empty() {
        model = "Unknown Processor".into();
    }

    // Group physical cores from /sys/devices/system/cpu/cpu*/topology/core_cpus_list
    // so we can accurately report physical cores, threads, and hybrid P-core / E-core counts.
    #[derive(Default)]
    struct CoreGroup {
        threads: usize,
        max_khz: u64,
    }
    let mut phys_cores: BTreeMap<String, CoreGroup> = BTreeMap::new();
    let mut global_max_khz = 0u64;

    if let Ok(entries) = fs::read_dir("/sys/devices/system/cpu") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(rest) = name.strip_prefix("cpu") else { continue };
            if rest.is_empty() || !rest.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let base = entry.path();
            let pkg = fs::read_to_string(base.join("topology/physical_package_id"))
                .map(|s| s.trim().to_string())
                .unwrap_or_else(|_| "0".into());
            let core_key = fs::read_to_string(base.join("topology/core_cpus_list"))
                .or_else(|_| fs::read_to_string(base.join("topology/core_id")))
                .map(|s| format!("{pkg}:{}", s.trim()))
                .unwrap_or_else(|_| name.clone());
            let max_khz = fs::read_to_string(base.join("cpufreq/cpuinfo_max_freq"))
                .ok()
                .and_then(|s| s.trim().parse::<u64>().ok())
                .unwrap_or(0);
            if max_khz > global_max_khz {
                global_max_khz = max_khz;
            }
            let grp = phys_cores.entry(core_key).or_default();
            grp.threads += 1;
            if max_khz > grp.max_khz {
                grp.max_khz = max_khz;
            }
        }
    }

    let clusters = parse_cpufreq_clusters(Path::new("/sys/devices/system/cpu/cpufreq"));
    for c in &clusters {
        if c.max_khz > global_max_khz {
            global_max_khz = c.max_khz;
        }
    }

    let phys = phys_cores.len();
    let threads = if logical > 0 {
        logical
    } else {
        phys_cores.values().map(|g| g.threads).sum()
    };

    let freq_suffix = if global_max_khz > 0 {
        format!(" · up to {:.2} GHz", global_max_khz as f64 / 1_000_000.0)
    } else {
        String::new()
    };

    let ht_cores = phys_cores.values().filter(|g| g.threads > 1).count();
    let single_cores = phys_cores.values().filter(|g| g.threads == 1).count();

    let summary = if ht_cores > 0 && single_cores > 0 {
        // Hybrid x86 (e.g. Intel 12th–14th gen: 6 P-cores + 4 E-cores · 16 threads · up to 4.70 GHz)
        format!("{ht_cores} P-cores + {single_cores} E-cores · {threads} threads{freq_suffix}")
    } else if ht_cores == 0 {
        // Non-SMT systems: check ARM64 big.LITTLE cpufreq clusters first!
        if let Some(arm_summary) = format_arm_clusters_summary(&clusters, threads) {
            arm_summary
        } else if phys > 0 {
            let max_f = phys_cores.values().map(|g| g.max_khz).max().unwrap_or(0);
            let min_f = phys_cores
                .values()
                .filter(|g| g.max_khz > 0)
                .map(|g| g.max_khz)
                .min()
                .unwrap_or(0);
            if max_f > 0 && min_f > 0 && (max_f - min_f) >= 200_000 {
                let threshold = (max_f + min_f) / 2;
                let big = phys_cores.values().filter(|g| g.max_khz >= threshold).count();
                let little = phys - big;
                format!("{big} big + {little} LITTLE · {phys} cores{freq_suffix}")
            } else {
                format!("{phys} cores{freq_suffix}")
            }
        } else if threads > 0 {
            format!("{threads} threads{freq_suffix}")
        } else {
            "Unknown".into()
        }
    } else if phys > 0 {
        if threads > phys {
            format!("{phys} cores · {threads} threads{freq_suffix}")
        } else {
            format!("{phys} cores{freq_suffix}")
        }
    } else if threads > 0 {
        format!("{threads} threads{freq_suffix}")
    } else {
        "Unknown".into()
    };

    (model, summary)
}

fn memory_info() -> (String, String) {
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
    let total = format!("{:.1} GiB RAM", to_gib(total_kb));
    let used_kb = total_kb.saturating_sub(avail_kb);
    let mut detail = format!("{:.1} GiB used · {:.1} GiB free", to_gib(used_kb), to_gib(avail_kb));
    if swap_total_kb > 0 {
        let swap_used = swap_total_kb.saturating_sub(swap_free_kb);
        detail.push_str(&format!(
            " · Swap {:.1}/{:.1} GiB",
            to_gib(swap_used),
            to_gib(swap_total_kb)
        ));
    }
    (total, detail)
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
                        let cleaned = rest
                            .split(" (rev ")
                            .next()
                            .unwrap_or(rest)
                            .replace("Corporation ", "")
                            .trim()
                            .to_string();
                        if !cleaned.is_empty() && !out.contains(&cleaned) {
                            out.push(cleaned);
                        }
                    }
                }
            }
        }
    }

    // ARM Qualcomm Adreno (Snapdragon phones like whyred / SDM636)
    if out.is_empty() {
        for adreno_path in [
            "/sys/class/kgsl/kgsl-3d0/gpu_model",
            "/sys/devices/platform/soc/5000000.qcom,kgsl-3d0/kgsl/kgsl-3d0/gpu_model",
        ] {
            if let Ok(raw) = fs::read_to_string(adreno_path) {
                let model = raw.trim();
                if !model.is_empty() {
                    let formatted = if model.to_ascii_lowercase().starts_with("adreno") {
                        format!("Qualcomm {model}")
                    } else {
                        model.to_string()
                    };
                    if !out.contains(&formatted) {
                        out.push(formatted);
                    }
                }
            }
        }
    }

    // Fallback for ARM / SBC / systems without lspci: inspect /sys/class/drm/card*/device/uevent
    if out.is_empty() {
        if let Ok(entries) = fs::read_dir("/sys/class/drm") {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if !name.starts_with("card") || name.contains('-') {
                    continue;
                }
                let dev_dir = entry.path().join("device");
                if let Ok(compat) = fs::read_to_string(dev_dir.join("of_node/compatible")) {
                    let first = compat
                        .split('\0')
                        .map(str::trim)
                        .find(|s| !s.is_empty())
                        .unwrap_or("");
                    if first.contains("adreno") || first.contains("mali") || first.contains("panfrost") {
                        let nice = first.to_string();
                        if !out.contains(&nice) {
                            out.push(nice);
                            continue;
                        }
                    }
                }
                if let Ok(uevent) = fs::read_to_string(dev_dir.join("uevent")) {
                    let mut driver = String::new();
                    let mut pci_id = String::new();
                    for line in uevent.lines() {
                        if let Some(v) = line.strip_prefix("DRIVER=") {
                            driver = v.to_string();
                        } else if let Some(v) = line.strip_prefix("PCI_ID=") {
                            pci_id = v.to_string();
                        }
                    }
                    if !driver.is_empty() && driver != "simple-framebuffer" {
                        let desc = if pci_id.is_empty() {
                            driver
                        } else {
                            format!("{driver} ({pci_id})")
                        };
                        if !out.contains(&desc) {
                            out.push(desc);
                        }
                    }
                }
            }
        }
    }
    out
}

/// Raw mount volume statistics before smart deduplication.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MountStat {
    pub mount_point: String,
    pub fs_type: String,
    pub st_dev: u64,
    pub total_bytes: u128,
    pub used_bytes: u128,
    pub avail_bytes: u128,
}

fn is_virtual_fs(fs_type: &str) -> bool {
    matches!(
        fs_type,
        "tmpfs"
            | "devtmpfs"
            | "proc"
            | "sysfs"
            | "cgroup"
            | "cgroup2"
            | "devpts"
            | "pstore"
            | "bpf"
            | "tracefs"
            | "debugfs"
            | "securityfs"
            | "configfs"
            | "fusectl"
            | "hugetlbfs"
            | "mqueue"
            | "autofs"
            | "overlay"
            | "squashfs"
            | "ramfs"
            | "efivarfs"
            | "nsfs"
            | "rpc_pipefs"
            | "binfmt_misc"
            | "fuse.portal"
            | "fuse.gvfsd-fuse"
            | "fuse.doc"
            | "selinuxfs"
    )
}

fn is_ignored_mount_path(path: &str) -> bool {
    path.starts_with("/proc")
        || path.starts_with("/sys")
        || path.starts_with("/dev")
        || path.starts_with("/run")
        || path.starts_with("/tmp")
        || path.starts_with("/snap")
        || path == "/boot"
        || path.starts_with("/boot/")
}

/// Filters out empty (`0 B`) / virtual tmpfs sandbox mounts and deduplicates
/// multiple mount points (such as `/` and `/home` on the same partition/device)
/// that share the same `st_dev`.
pub fn deduplicate_storage_mounts(entries: Vec<MountStat>) -> Vec<MountStat> {
    let mut filtered: Vec<MountStat> = entries
        .into_iter()
        .filter(|m| {
            m.total_bytes > 0
                && !is_virtual_fs(&m.fs_type)
                && !is_ignored_mount_path(&m.mount_point)
        })
        .collect();

    // Prefer `/` first, then shorter canonical mount paths when two mounts share `st_dev`.
    filtered.sort_by(|a, b| {
        let a_root = a.mount_point == "/";
        let b_root = b.mount_point == "/";
        b_root
            .cmp(&a_root)
            .then_with(|| a.mount_point.len().cmp(&b.mount_point.len()))
            .then_with(|| a.mount_point.cmp(&b.mount_point))
    });

    let mut seen_devs: HashSet<u64> = HashSet::new();
    let mut out = Vec::new();
    for m in filtered {
        if seen_devs.insert(m.st_dev) {
            out.push(m);
        }
    }
    out
}

fn stat_mount(mount_point: &str, fs_type: &str) -> Option<MountStat> {
    let c_path = CString::new(mount_point).ok()?;
    unsafe {
        let mut st_meta: libc::stat = std::mem::zeroed();
        if libc::stat(c_path.as_ptr(), &mut st_meta) != 0 {
            return None;
        }
        let mut vfs: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(c_path.as_ptr(), &mut vfs) != 0 || vfs.f_blocks == 0 {
            return None;
        }
        let frsize = vfs.f_frsize as u128;
        let total_bytes = vfs.f_blocks as u128 * frsize;
        let avail_bytes = vfs.f_bavail as u128 * frsize;
        let used_bytes = total_bytes.saturating_sub(vfs.f_bfree as u128 * frsize);
        Some(MountStat {
            mount_point: mount_point.to_string(),
            fs_type: fs_type.to_string(),
            st_dev: st_meta.st_dev as u64,
            total_bytes,
            used_bytes,
            avail_bytes,
        })
    }
}

fn internal_storage_info() -> (String, f32) {
    let mut raw_mounts = Vec::new();
    if let Ok(text) = fs::read_to_string("/proc/mounts") {
        for line in text.lines() {
            // `/proc/mounts` fields are separated by single ASCII spaces; sandbox/bind
            // mounts can have an empty source field (leading space), so split on `' '`
            // rather than `split_whitespace()` to avoid shifting columns.
            let mut parts = line.split(' ');
            let Some(source) = parts.next() else { continue };
            let Some(mount_point) = parts.next() else { continue };
            let Some(fs_type) = parts.next() else { continue };
            if source.is_empty() || mount_point.is_empty() || fs_type.is_empty() {
                continue;
            }
            let mount_point = mount_point.replace("\\040", " ");
            if is_virtual_fs(fs_type) || is_ignored_mount_path(&mount_point) {
                continue;
            }
            if let Some(m) = stat_mount(&mount_point, fs_type) {
                raw_mounts.push(m);
            }
        }
    }

    let mut deduped = deduplicate_storage_mounts(raw_mounts);
    if deduped.is_empty() {
        if let Some(root) = stat_mount("/", "ext4") {
            deduped.push(root);
        }
    }

    if deduped.is_empty() {
        return (String::new(), 0.0);
    }

    let total: u128 = deduped.iter().map(|m| m.total_bytes).sum();
    let used: u128 = deduped.iter().map(|m| m.used_bytes).sum();
    let avail: u128 = deduped.iter().map(|m| m.avail_bytes).sum();
    let gib = 1024.0 * 1024.0 * 1024.0;
    let ratio = if total > 0 {
        (used as f64 / total as f64).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    let pct = (ratio * 100.0).round() as u32;
    let text = format!(
        "{:.1} GiB used / {:.1} GiB total ({pct}% · {:.1} GiB free)",
        used as f64 / gib,
        total as f64 / gib,
        avail as f64 / gib
    );
    (text, ratio)
}

fn camera_info() -> Vec<String> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir("/sys/class/video4linux") else {
        return out;
    };
    let mut nodes: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    nodes.sort();
    for node in nodes {
        // Only count primary capture interface (index 0) per camera device to avoid V4L2 metadata duplicates.
        if let Ok(idx) = fs::read_to_string(node.join("index")) {
            if idx.trim() != "0" {
                continue;
            }
        }
        if let Ok(raw_name) = fs::read_to_string(node.join("name")) {
            let cleaned = raw_name
                .trim()
                .split(':')
                .next()
                .unwrap_or(raw_name.trim())
                .trim()
                .to_string();
            if !cleaned.is_empty() && !out.contains(&cleaned) {
                out.push(cleaned);
            }
        }
    }
    out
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
    fn parses_arm64_big_little_cpufreq_clusters() {
        let dir = std::env::temp_dir().join(format!(
            "rustma-test-cpufreq-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("policy0")).unwrap();
        fs::create_dir_all(dir.join("policy4")).unwrap();
        // Snapdragon 636 (whyred): 4 LITTLE @ 1.61 GHz + 4 big @ 1.80 GHz
        fs::write(dir.join("policy0/related_cpus"), "0 1 2 3\n").unwrap();
        fs::write(dir.join("policy0/cpuinfo_max_freq"), "1612800\n").unwrap();
        fs::write(dir.join("policy4/related_cpus"), "4-7\n").unwrap();
        fs::write(dir.join("policy4/cpuinfo_max_freq"), "1804800\n").unwrap();

        let clusters = parse_cpufreq_clusters(&dir);
        let _ = fs::remove_dir_all(&dir);

        assert_eq!(
            clusters,
            vec![
                CpuCluster { cores: 4, max_khz: 1_804_800 },
                CpuCluster { cores: 4, max_khz: 1_612_800 },
            ]
        );
        let summary = format_arm_clusters_summary(&clusters, 8).unwrap();
        assert_eq!(summary, "4 big + 4 LITTLE · 8 cores · up to 1.80 GHz");
    }

    #[test]
    fn parses_arm64_tri_cluster_prime_perf_eff() {
        let clusters = vec![
            CpuCluster { cores: 1, max_khz: 3_200_000 },
            CpuCluster { cores: 3, max_khz: 2_800_000 },
            CpuCluster { cores: 4, max_khz: 2_000_000 },
        ];
        let summary = format_arm_clusters_summary(&clusters, 8).unwrap();
        assert_eq!(summary, "1 Prime + 3 Perf + 4 Eff · 8 cores · up to 3.20 GHz");
    }

    #[test]
    fn deduplicates_storage_mounts_and_filters_empty_tmpfs() {
        let gib: u128 = 1024 * 1024 * 1024;
        let mounts = vec![
            // Empty sandbox tmpfs (0 B) — must be filtered out
            MountStat {
                mount_point: "/sandbox".into(),
                fs_type: "tmpfs".into(),
                st_dev: 99,
                total_bytes: 0,
                used_bytes: 0,
                avail_bytes: 0,
            },
            // Non-empty tmpfs — must still be filtered out
            MountStat {
                mount_point: "/var/tmp/ram".into(),
                fs_type: "tmpfs".into(),
                st_dev: 100,
                total_bytes: 4 * gib,
                used_bytes: gib,
                avail_bytes: 3 * gib,
            },
            // /home sharing the same st_dev (42) as / — must be deduplicated
            MountStat {
                mount_point: "/home".into(),
                fs_type: "btrfs".into(),
                st_dev: 42,
                total_bytes: 500 * gib,
                used_bytes: 150 * gib,
                avail_bytes: 350 * gib,
            },
            // / on st_dev 42 — kept over /home
            MountStat {
                mount_point: "/".into(),
                fs_type: "btrfs".into(),
                st_dev: 42,
                total_bytes: 500 * gib,
                used_bytes: 150 * gib,
                avail_bytes: 350 * gib,
            },
            // Separate data disk on st_dev 43 — kept!
            MountStat {
                mount_point: "/mnt/sdcard".into(),
                fs_type: "ext4".into(),
                st_dev: 43,
                total_bytes: 128 * gib,
                used_bytes: 32 * gib,
                avail_bytes: 96 * gib,
            },
        ];

        let deduped = deduplicate_storage_mounts(mounts);
        assert_eq!(deduped.len(), 2);
        assert_eq!(deduped[0].mount_point, "/");
        assert_eq!(deduped[1].mount_point, "/mnt/sdcard");
    }
}
