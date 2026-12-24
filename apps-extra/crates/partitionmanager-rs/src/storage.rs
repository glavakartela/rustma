// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Linux block device and partition scanner (`lsblk` JSON + `/proc/partitions` fallback),
//! filesystem color mapping, system-partition safety guards, and `udisksctl`/`pkexec` actions.

use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::process::Command;

/// Minimum leftover gap (16 MiB) on a disk before reporting an unallocated segment.
const UNALLOCATED_MIN_BYTES: u64 = 16 * 1024 * 1024;

/// RGB color tuple for filesystem visualization.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FsColor {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl FsColor {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }
}

/// Logical partition or unallocated segment belonging to a disk.
#[derive(Clone, Debug, PartialEq)]
pub struct PartitionInfo {
    pub name: String,
    pub kname: String,
    pub path: String,
    pub size_bytes: u64,
    pub dev_type: String,
    pub fstype: String,
    pub label: String,
    pub uuid: String,
    pub mountpoint: String,
    pub part_type_name: String,
    pub read_only: bool,
    pub fs_use_pct: Option<f32>,
    pub fs_avail_bytes: Option<u64>,
    pub is_unallocated: bool,
}

impl PartitionInfo {
    pub fn is_mounted(&self) -> bool {
        !self.mountpoint.trim().is_empty()
    }

    pub fn effective_fstype(&self) -> &str {
        if self.is_unallocated {
            "unallocated"
        } else if self.fstype.trim().is_empty() {
            if self.mountpoint.eq_ignore_ascii_case("[SWAP]") {
                "swap"
            } else {
                "unknown"
            }
        } else {
            self.fstype.trim()
        }
    }
}

/// Top-level physical or virtual block disk.
#[derive(Clone, Debug, PartialEq)]
pub struct DiskInfo {
    pub name: String,
    pub kname: String,
    pub path: String,
    pub model: String,
    pub size_bytes: u64,
    pub transport: String,
    pub removable: bool,
    pub read_only: bool,
    pub partitions: Vec<PartitionInfo>,
}

/// Complete scan output returned to the UI.
#[derive(Clone, Debug)]
pub struct StorageScan {
    pub disks: Vec<DiskInfo>,
    pub source_label: String,
}

#[derive(Debug, Deserialize)]
struct LsblkRoot {
    #[serde(default)]
    blockdevices: Vec<LsblkNode>,
}

#[derive(Debug, Deserialize)]
struct LsblkNode {
    #[serde(default)]
    name: String,
    #[serde(default)]
    kname: Option<String>,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    size: Option<Value>,
    #[serde(rename = "type", default)]
    dev_type: Option<String>,
    #[serde(default)]
    fstype: Option<String>,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    uuid: Option<String>,
    #[serde(default)]
    mountpoint: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    ro: Option<Value>,
    #[serde(default)]
    rm: Option<Value>,
    #[serde(default)]
    tran: Option<String>,
    #[serde(default)]
    parttypename: Option<String>,
    #[serde(rename = "fsuse%", default)]
    fsuse_pct: Option<String>,
    #[serde(default)]
    fsavail: Option<Value>,
    #[serde(default)]
    children: Vec<LsblkNode>,
}

fn value_to_u64(v: &Option<Value>) -> Option<u64> {
    match v.as_ref()? {
        Value::Number(n) => n.as_u64().or_else(|| n.as_f64().map(|f| f.max(0.0) as u64)),
        Value::String(s) => s.trim().parse::<u64>().ok(),
        _ => None,
    }
}

fn value_to_bool(v: &Option<Value>) -> bool {
    match v.as_ref() {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_u64().unwrap_or(0) != 0,
        Some(Value::String(s)) => matches!(s.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"),
        _ => false,
    }
}

fn parse_fsuse_pct(raw: Option<&str>) -> Option<f32> {
    let s = raw?.trim().trim_end_matches('%').trim();
    if s.is_empty() {
        return None;
    }
    let val = s.parse::<f32>().ok()?;
    Some(val.clamp(0.0, 100.0))
}

fn clean_opt(s: Option<&str>) -> String {
    s.unwrap_or("").trim().to_string()
}

/// Formats bytes into human-readable binary units (B, KiB, MiB, GiB, TiB).
pub fn format_bytes_human(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    const TIB: f64 = GIB * 1024.0;
    let b = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if b < MIB {
        format!("{:.1} KiB", b / KIB)
    } else if b < GIB {
        format!("{:.1} MiB", b / MIB)
    } else if b < TIB {
        format!("{:.2} GiB", b / GIB)
    } else {
        format!("{:.2} TiB", b / TIB)
    }
}

/// Formats a disk transport identifier into a clean uppercase badge label.
pub fn format_transport(raw: &str, name: &str) -> String {
    let t = raw.trim().to_ascii_lowercase();
    match t.as_str() {
        "nvme" => "NVMe".to_string(),
        "sata" => "SATA".to_string(),
        "usb" => "USB".to_string(),
        "mmc" => "MMC".to_string(),
        "sas" => "SAS".to_string(),
        "scsi" => "SCSI".to_string(),
        "virtio" => "VirtIO".to_string(),
        "" => {
            let n = name.to_ascii_lowercase();
            if n.starts_with("nvme") {
                "NVMe".to_string()
            } else if n.starts_with("mmcblk") {
                "MMC".to_string()
            } else if n.starts_with("zram") {
                "ZRAM".to_string()
            } else if n.starts_with("vd") {
                "VirtIO".to_string()
            } else {
                "Block".to_string()
            }
        }
        other => other.to_ascii_uppercase(),
    }
}

/// Maps a Linux filesystem name to a distinct KDE Partition Manager Breeze color.
pub fn filesystem_color(fstype: &str) -> FsColor {
    match fstype.trim().to_ascii_lowercase().as_str() {
        "ext4" => FsColor::new(0x3d, 0xae, 0xe9),        // Breeze Blue
        "ext3" | "ext2" => FsColor::new(0x29, 0x80, 0xb9), // Deep Blue
        "btrfs" => FsColor::new(0xe6, 0x7e, 0x22),       // Warm Orange
        "vfat" | "fat32" | "fat16" | "fat12" | "fat" => FsColor::new(0x27, 0xae, 0x60), // Green
        "ntfs" | "ntfs3" | "exfat" => FsColor::new(0x16, 0xa0, 0x85), // Teal
        "swap" | "linux-swap" => FsColor::new(0xda, 0x44, 0x53), // Breeze Red
        "xfs" => FsColor::new(0x9b, 0x59, 0xb6),         // Purple
        "f2fs" => FsColor::new(0xd3, 0x54, 0x00),        // Burnt Orange
        "zfs_member" | "zfs" => FsColor::new(0x1a, 0xbc, 0x9c), // Turquoise
        "crypto_luks" | "luks" => FsColor::new(0x7f, 0x8c, 0x8d), // Slate
        "unallocated" | "" => FsColor::new(0x4d, 0x54, 0x5c), // Muted Gray
        _ => FsColor::new(0x5d, 0x6d, 0x7e),             // Steel Gray
    }
}

/// Returns `Some(reason)` if `mountpoint` is a critical mounted Linux system path.
pub fn protected_system_mount_reason(mountpoint: &str) -> Option<&'static str> {
    let mp = mountpoint.trim();
    if mp.is_empty() {
        return None;
    }
    let normalized = if mp.len() > 1 {
        mp.trim_end_matches('/')
    } else {
        mp
    };
    match normalized {
        "/" => Some("Root filesystem (/) is protected and cannot be formatted or unmounted."),
        "/boot" => Some("System /boot partition is protected and cannot be formatted or unmounted."),
        "/boot/efi" | "/efi" => {
            Some("EFI System Partition (/boot/efi) is protected and cannot be formatted or unmounted.")
        }
        "/usr" | "/var" | "/etc" => {
            Some("Core system mount (/usr, /var, /etc) is protected from destructive operations.")
        }
        _ if normalized.starts_with("/boot/") => {
            Some("System /boot mountpoint is protected and cannot be formatted or unmounted.")
        }
        _ => None,
    }
}

/// Checks whether formatting a partition is permitted by safety rules.
pub fn check_format_safety(part: &PartitionInfo) -> Result<(), String> {
    if part.is_unallocated {
        return Err("Unallocated space must first be partitioned before formatting.".to_string());
    }
    if part.read_only {
        return Err(format!("{} is marked read-only.", part.path));
    }
    if let Some(reason) = protected_system_mount_reason(&part.mountpoint) {
        return Err(reason.to_string());
    }
    if part.is_mounted() {
        return Err(format!(
            "{} is currently mounted at {}. Unmount it before formatting.",
            part.path, part.mountpoint
        ));
    }
    Ok(())
}

/// Checks whether unmounting a partition is permitted by safety rules.
pub fn check_unmount_safety(part: &PartitionInfo) -> Result<(), String> {
    if part.is_unallocated || !part.is_mounted() {
        return Err("Partition is not currently mounted.".to_string());
    }
    if part.mountpoint.eq_ignore_ascii_case("[SWAP]") {
        return Err("Active swap devices should be disabled with swapoff instead of udisksctl unmount.".to_string());
    }
    if let Some(reason) = protected_system_mount_reason(&part.mountpoint) {
        return Err(reason.to_string());
    }
    Ok(())
}

/// Checks whether running `fsck` on a partition is permitted.
pub fn check_fsck_safety(part: &PartitionInfo) -> Result<(), String> {
    if part.is_unallocated {
        return Err("Cannot check filesystem on unallocated space.".to_string());
    }
    if let Some(reason) = protected_system_mount_reason(&part.mountpoint) {
        return Err(reason.to_string());
    }
    if part.is_mounted() {
        return Err(format!(
            "{} is mounted at {}. Unmount it before running fsck.",
            part.path, part.mountpoint
        ));
    }
    Ok(())
}

/// Validates a filesystem label string before passing it to `pkexec`.
pub fn validate_label(label: &str) -> Result<String, String> {
    let trimmed = label.trim();
    if trimmed.len() > 32 {
        return Err("Filesystem label must be 32 characters or fewer.".to_string());
    }
    if trimmed
        .chars()
        .any(|c| c.is_control() || c == '/' || c == '\\' || c == '\0')
    {
        return Err("Filesystem label contains invalid characters.".to_string());
    }
    Ok(trimmed.to_string())
}

fn collect_partitions_from_node(node: &LsblkNode, out: &mut Vec<PartitionInfo>) {
    let dev_type = clean_opt(node.dev_type.as_deref());
    let kname = clean_opt(node.kname.as_deref().or(Some(node.name.as_str())));
    let path = clean_opt(node.path.as_deref());
    let path = if path.is_empty() {
        format!("/dev/{kname}")
    } else {
        path
    };
    let size_bytes = value_to_u64(&node.size).unwrap_or(0);
    let fstype = clean_opt(node.fstype.as_deref());
    let mountpoint = clean_opt(node.mountpoint.as_deref());

    // If a partition has nested logical children (e.g., LUKS -> ext4/btrfs), include both or children
    if !node.children.is_empty() && dev_type == "part" {
        let mut child_mount = mountpoint.clone();
        let mut child_fs = fstype.clone();
        let mut child_label = clean_opt(node.label.as_deref());
        let mut child_use = parse_fsuse_pct(node.fsuse_pct.as_deref());
        let mut child_avail = value_to_u64(&node.fsavail);

        // If there's a single mapped child (common LUKS setup), surface its mounted filesystem
        if node.children.len() == 1 {
            let c = &node.children[0];
            let cm = clean_opt(c.mountpoint.as_deref());
            if !cm.is_empty() {
                child_mount = cm;
            }
            let cfs = clean_opt(c.fstype.as_deref());
            if !cfs.is_empty() {
                child_fs = if fstype.is_empty() {
                    cfs
                } else {
                    format!("{cfs}")
                };
            }
            let cl = clean_opt(c.label.as_deref());
            if !cl.is_empty() {
                child_label = cl;
            }
            if let Some(u) = parse_fsuse_pct(c.fsuse_pct.as_deref()) {
                child_use = Some(u);
            }
            if let Some(a) = value_to_u64(&c.fsavail) {
                child_avail = Some(a);
            }
            out.push(PartitionInfo {
                name: node.name.clone(),
                kname,
                path,
                size_bytes,
                dev_type,
                fstype: child_fs,
                label: child_label,
                uuid: clean_opt(node.uuid.as_deref()),
                mountpoint: child_mount,
                part_type_name: clean_opt(node.parttypename.as_deref()),
                read_only: value_to_bool(&node.ro),
                fs_use_pct: child_use,
                fs_avail_bytes: child_avail,
                is_unallocated: false,
            });
            return;
        }
    }

    out.push(PartitionInfo {
        name: node.name.clone(),
        kname,
        path,
        size_bytes,
        dev_type,
        fstype,
        label: clean_opt(node.label.as_deref()),
        uuid: clean_opt(node.uuid.as_deref()),
        mountpoint,
        part_type_name: clean_opt(node.parttypename.as_deref()),
        read_only: value_to_bool(&node.ro),
        fs_use_pct: parse_fsuse_pct(node.fsuse_pct.as_deref()),
        fs_avail_bytes: value_to_u64(&node.fsavail),
        is_unallocated: false,
    });

    for child in &node.children {
        collect_partitions_from_node(child, out);
    }
}

/// Parses `lsblk -J -b -o ...` JSON output into structured `DiskInfo` entries.
pub fn parse_lsblk_json(json_str: &str) -> Result<Vec<DiskInfo>, String> {
    let root: LsblkRoot =
        serde_json::from_str(json_str).map_err(|e| format!("Failed to parse lsblk JSON: {e}"))?;

    let mut disks = Vec::new();
    for dev in root.blockdevices {
        let dev_type = clean_opt(dev.dev_type.as_deref());
        // Skip loop devices and optical empty drives; keep disks (nvme, sata, usb, mmc, zram, etc.)
        if dev_type == "loop" || dev_type == "rom" {
            continue;
        }
        let size_bytes = value_to_u64(&dev.size).unwrap_or(0);
        if size_bytes == 0 {
            continue;
        }

        let kname = clean_opt(dev.kname.as_deref().or(Some(dev.name.as_str())));
        let path = clean_opt(dev.path.as_deref());
        let path = if path.is_empty() {
            format!("/dev/{kname}")
        } else {
            path
        };
        let model = clean_opt(dev.model.as_deref());
        let model = if model.is_empty() {
            format!("{} Block Device", format_transport(&clean_opt(dev.tran.as_deref()), &dev.name))
        } else {
            model
        };
        let transport = format_transport(&clean_opt(dev.tran.as_deref()), &dev.name);
        let removable = value_to_bool(&dev.rm);
        let read_only = value_to_bool(&dev.ro);

        let mut partitions = Vec::new();
        for child in &dev.children {
            collect_partitions_from_node(child, &mut partitions);
        }

        if partitions.is_empty() {
            // Whole-disk filesystem (e.g. zram swap or superfloppy USB) or completely unallocated disk
            let fstype = clean_opt(dev.fstype.as_deref());
            let mp = clean_opt(dev.mountpoint.as_deref());
            let has_fs = !fstype.is_empty() || !mp.is_empty();
            partitions.push(PartitionInfo {
                name: dev.name.clone(),
                kname: kname.clone(),
                path: path.clone(),
                size_bytes,
                dev_type: if has_fs { dev_type.clone() } else { "free".to_string() },
                fstype: if has_fs { fstype } else { "unallocated".to_string() },
                label: clean_opt(dev.label.as_deref()),
                uuid: clean_opt(dev.uuid.as_deref()),
                mountpoint: mp,
                part_type_name: if has_fs {
                    "Whole Disk".to_string()
                } else {
                    "Unallocated Space".to_string()
                },
                read_only,
                fs_use_pct: parse_fsuse_pct(dev.fsuse_pct.as_deref()),
                fs_avail_bytes: value_to_u64(&dev.fsavail),
                is_unallocated: !has_fs,
            });
        } else {
            // Compute trailing unallocated space when partitions do not cover the full disk
            let allocated: u64 = partitions.iter().map(|p| p.size_bytes).fold(0u64, u64::saturating_add);
            if size_bytes > allocated && size_bytes - allocated >= UNALLOCATED_MIN_BYTES {
                let free = size_bytes - allocated;
                partitions.push(PartitionInfo {
                    name: "unallocated".to_string(),
                    kname: String::new(),
                    path: "Unallocated".to_string(),
                    size_bytes: free,
                    dev_type: "free".to_string(),
                    fstype: "unallocated".to_string(),
                    label: String::new(),
                    uuid: String::new(),
                    mountpoint: String::new(),
                    part_type_name: "Unallocated Space".to_string(),
                    read_only,
                    fs_use_pct: None,
                    fs_avail_bytes: None,
                    is_unallocated: true,
                });
            }
        }

        disks.push(DiskInfo {
            name: dev.name,
            kname,
            path,
            model,
            size_bytes,
            transport,
            removable,
            read_only,
            partitions,
        });
    }

    // Sort physical NVMe/SATA/USB disks ahead of virtual zram disks
    disks.sort_by(|a, b| {
        let a_zram = a.name.starts_with("zram");
        let b_zram = b.name.starts_with("zram");
        a_zram.cmp(&b_zram).then_with(|| a.name.cmp(&b.name))
    });

    Ok(disks)
}

/// Derives parent disk name for a partition name in `/proc/partitions` (e.g. `nvme0n1p2` -> `nvme0n1`, `sda1` -> `sda`).
fn parent_disk_for_proc_part(name: &str) -> Option<String> {
    if name.starts_with("nvme") || name.starts_with("mmcblk") {
        if let Some(pos) = name.rfind('p') {
            if pos > 0 && name[pos + 1..].chars().all(|c| c.is_ascii_digit()) && !name[pos + 1..].is_empty() {
                return Some(name[..pos].to_string());
            }
        }
        return None;
    }
    let trimmed = name.trim_end_matches(|c: char| c.is_ascii_digit());
    if trimmed.len() < name.len() && !trimmed.is_empty() {
        Some(trimmed.to_string())
    } else {
        None
    }
}

/// Parses `/proc/partitions` text (enriched with optional `/proc/mounts` map) as a fallback when `lsblk` is unavailable.
pub fn parse_proc_partitions(
    proc_partitions_text: &str,
    mounts: &HashMap<String, (String, String)>,
) -> Vec<DiskInfo> {
    let mut entries: Vec<(String, u64)> = Vec::new();
    for line in proc_partitions_text.lines().skip(2) {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 4 {
            continue;
        }
        let Ok(blocks_kb) = cols[2].parse::<u64>() else {
            continue;
        };
        let name = cols[3].to_string();
        if name.starts_with("loop") || name.starts_with("ram") {
            continue;
        }
        entries.push((name, blocks_kb.saturating_mul(1024)));
    }

    let mut disk_map: HashMap<String, DiskInfo> = HashMap::new();
    let mut part_entries: Vec<(String, String, u64)> = Vec::new();

    for (name, size_bytes) in entries {
        if let Some(parent) = parent_disk_for_proc_part(&name) {
            part_entries.push((parent, name, size_bytes));
        } else {
            let path = format!("/dev/{name}");
            let transport = format_transport("", &name);
            disk_map.insert(
                name.clone(),
                DiskInfo {
                    name: name.clone(),
                    kname: name.clone(),
                    path,
                    model: format!("{transport} Disk"),
                    size_bytes,
                    transport,
                    removable: false,
                    read_only: false,
                    partitions: Vec::new(),
                },
            );
        }
    }

    for (parent, name, size_bytes) in part_entries {
        if let Some(disk) = disk_map.get_mut(&parent) {
            let path = format!("/dev/{name}");
            let (mountpoint, fstype) = mounts
                .get(&path)
                .cloned()
                .unwrap_or_else(|| (String::new(), String::new()));
            disk.partitions.push(PartitionInfo {
                name: name.clone(),
                kname: name,
                path,
                size_bytes,
                dev_type: "part".to_string(),
                fstype,
                label: String::new(),
                uuid: String::new(),
                mountpoint,
                part_type_name: "Partition".to_string(),
                read_only: false,
                fs_use_pct: None,
                fs_avail_bytes: None,
                is_unallocated: false,
            });
        }
    }

    let mut disks: Vec<DiskInfo> = disk_map.into_values().collect();
    for d in &mut disks {
        d.partitions.sort_by(|a, b| a.name.cmp(&b.name));
        let allocated: u64 = d.partitions.iter().map(|p| p.size_bytes).fold(0u64, u64::saturating_add);
        if d.size_bytes > allocated && d.size_bytes - allocated >= UNALLOCATED_MIN_BYTES {
            d.partitions.push(PartitionInfo {
                name: "unallocated".to_string(),
                kname: String::new(),
                path: "Unallocated".to_string(),
                size_bytes: d.size_bytes - allocated,
                dev_type: "free".to_string(),
                fstype: "unallocated".to_string(),
                label: String::new(),
                uuid: String::new(),
                mountpoint: String::new(),
                part_type_name: "Unallocated Space".to_string(),
                read_only: false,
                fs_use_pct: None,
                fs_avail_bytes: None,
                is_unallocated: true,
            });
        }
    }
    disks.sort_by(|a, b| a.name.cmp(&b.name));
    disks
}

fn read_proc_mounts() -> HashMap<String, (String, String)> {
    let mut map: HashMap<String, (String, String)> = HashMap::new();
    if let Ok(content) = fs::read_to_string("/proc/mounts") {
        for line in content.lines() {
            let cols: Vec<&str> = line.split_whitespace().collect();
            if cols.len() >= 3 && cols[0].starts_with("/dev/") {
                let dev = cols[0].to_string();
                let mp = cols[1].to_string();
                let fs_type = cols[2].to_string();
                let replace = match map.get(&dev) {
                    None => true,
                    Some((existing_mp, _)) => {
                        // Prefer root "/" or shorter canonical mountpoints over deep subvolume/bind mounts
                        mp == "/"
                            || (existing_mp != "/"
                                && (mp.starts_with("/boot") || mp.len() < existing_mp.len()))
                    }
                };
                if replace {
                    map.insert(dev, (mp, fs_type));
                }
            }
        }
    }
    map
}

/// Enriches parsed `lsblk` disks with `/proc/mounts` when unprivileged `lsblk` omits `fstype` or `mountpoint`.
pub fn enrich_disks_with_mounts(disks: &mut [DiskInfo], mounts: &HashMap<String, (String, String)>) {
    for disk in disks.iter_mut() {
        for part in disk.partitions.iter_mut() {
            if part.is_unallocated {
                continue;
            }
            if let Some((mp, fs)) = mounts.get(&part.path) {
                if part.fstype.is_empty() && !fs.is_empty() {
                    part.fstype = fs.clone();
                }
                if part.mountpoint.is_empty() && !mp.is_empty() {
                    part.mountpoint = mp.clone();
                } else if mp == "/" && part.mountpoint != "/" {
                    part.mountpoint = "/".to_string();
                }
            }
        }
    }
}

/// Scans system storage using `lsblk` JSON with automatic `/proc/partitions` fallback.
pub fn scan_storage() -> StorageScan {
    let mounts = read_proc_mounts();
    let output = Command::new("lsblk")
        .args([
            "-J",
            "-b",
            "-o",
            "NAME,KNAME,PATH,SIZE,TYPE,FSTYPE,LABEL,UUID,MOUNTPOINT,MODEL,RO,RM,TRAN,PARTTYPENAME,FSUSE%,FSAVAIL",
        ])
        .output();

    if let Ok(out) = output {
        if out.status.success() {
            if let Ok(text) = String::from_utf8(out.stdout) {
                if let Ok(mut disks) = parse_lsblk_json(&text) {
                    enrich_disks_with_mounts(&mut disks, &mounts);
                    return StorageScan {
                        disks,
                        source_label: "lsblk".to_string(),
                    };
                }
            }
        }
    }

    let proc_text = fs::read_to_string("/proc/partitions").unwrap_or_default();
    let disks = parse_proc_partitions(&proc_text, &mounts);
    StorageScan {
        disks,
        source_label: "/proc/partitions fallback".to_string(),
    }
}

/// Computes normalized visual bar segments (start fraction, width fraction) summing to 1.0,
/// guaranteeing tiny partitions (like 512 MiB EFI on a 1 TiB disk) stay visible and clickable.
pub fn compute_bar_layout(partitions: &[PartitionInfo], disk_total: u64) -> Vec<(f32, f32)> {
    if partitions.is_empty() {
        return Vec::new();
    }
    let denom = disk_total.max(
        partitions
            .iter()
            .map(|p| p.size_bytes)
            .fold(0u64, u64::saturating_add),
    );
    if denom == 0 {
        let eq = 1.0 / (partitions.len() as f32);
        return (0..partitions.len())
            .map(|i| (i as f32 * eq, eq))
            .collect();
    }

    let min_frac = (0.03_f32).min(0.6 / (partitions.len() as f32));
    let raw: Vec<f32> = partitions
        .iter()
        .map(|p| ((p.size_bytes as f64 / denom as f64) as f32).max(min_frac))
        .collect();
    let sum: f32 = raw.iter().sum();
    let mut cursor = 0.0_f32;
    let mut result = Vec::with_capacity(raw.len());
    for w in raw {
        let norm_w = if sum > 0.0 { w / sum } else { 0.0 };
        result.push((cursor, norm_w));
        cursor += norm_w;
    }
    result
}

fn run_command_capture(program: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(program)
        .args(args)
        .output()
        .map_err(|e| format!("Failed to launch {program}: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if out.status.success() {
        Ok(if !stdout.is_empty() { stdout } else { stderr })
    } else {
        let detail = if !stderr.is_empty() {
            stderr
        } else if !stdout.is_empty() {
            stdout
        } else {
            format!("exit status {}", out.status)
        };
        Err(format!("{program} failed: {detail}"))
    }
}

/// Mounts a partition using `udisksctl`.
pub fn mount_partition(part: &PartitionInfo) -> Result<String, String> {
    if part.is_unallocated {
        return Err("Cannot mount unallocated space.".to_string());
    }
    if part.is_mounted() {
        return Err(format!("{} is already mounted at {}.", part.path, part.mountpoint));
    }
    let out = run_command_capture("udisksctl", &["mount", "-b", &part.path, "--no-user-interaction"])?;
    if out.is_empty() {
        Ok(format!("Mounted {}.", part.path))
    } else {
        Ok(out)
    }
}

/// Unmounts a partition using `udisksctl` after verifying safety guards.
pub fn unmount_partition(part: &PartitionInfo) -> Result<String, String> {
    check_unmount_safety(part)?;
    let out = run_command_capture("udisksctl", &["unmount", "-b", &part.path, "--no-user-interaction"])?;
    if out.is_empty() {
        Ok(format!("Unmounted {}.", part.path))
    } else {
        Ok(out)
    }
}

/// Runs a non-destructive read-only filesystem check via `pkexec fsck -n`.
pub fn check_partition_fs(part: &PartitionInfo) -> Result<String, String> {
    check_fsck_safety(part)?;
    let out = run_command_capture("pkexec", &["fsck", "-n", &part.path])?;
    if out.is_empty() {
        Ok(format!("Filesystem check completed cleanly on {}.", part.path))
    } else {
        Ok(format!("fsck {}: {}", part.path, out.lines().last().unwrap_or(&out)))
    }
}

/// Sets a partition filesystem label via `pkexec` using the appropriate filesystem tool.
pub fn label_partition(part: &PartitionInfo, new_label: &str) -> Result<String, String> {
    if part.is_unallocated {
        return Err("Cannot label unallocated space.".to_string());
    }
    if part.read_only {
        return Err(format!("{} is read-only.", part.path));
    }
    let clean = validate_label(new_label)?;
    let fs = part.effective_fstype().to_ascii_lowercase();
    let res = match fs.as_str() {
        "ext4" | "ext3" | "ext2" => run_command_capture("pkexec", &["e2label", &part.path, &clean]),
        "btrfs" => run_command_capture("pkexec", &["btrfs", "filesystem", "label", &part.path, &clean]),
        "vfat" | "fat32" | "fat16" | "fat" => run_command_capture("pkexec", &["fatlabel", &part.path, &clean]),
        "ntfs" | "ntfs3" => run_command_capture("pkexec", &["ntfslabel", &part.path, &clean]),
        "xfs" => {
            if part.is_mounted() {
                return Err("Unmount XFS partition before changing its label.".to_string());
            }
            run_command_capture("pkexec", &["xfs_admin", "-L", &clean, &part.path])
        }
        "swap" => {
            if part.is_mounted() {
                return Err("Disable swap before changing its label.".to_string());
            }
            run_command_capture("pkexec", &["swaplabel", "-L", &clean, &part.path])
        }
        other => {
            return Err(format!("Labeling filesystem '{other}' is not supported."));
        }
    };
    res?;
    Ok(format!("Updated label of {} to '{}'.", part.path, clean))
}

/// Formats an unmounted non-system partition with the chosen filesystem via `pkexec mkfs.*`.
pub fn format_partition(part: &PartitionInfo, target_fs: &str, label: &str) -> Result<String, String> {
    check_format_safety(part)?;
    let clean_label = validate_label(label)?;
    let fs = target_fs.trim().to_ascii_lowercase();

    let mut args: Vec<String> = Vec::new();
    match fs.as_str() {
        "ext4" => {
            args.push("mkfs.ext4".into());
            args.push("-F".into());
            if !clean_label.is_empty() {
                args.push("-L".into());
                args.push(clean_label.clone());
            }
            args.push(part.path.clone());
        }
        "btrfs" => {
            args.push("mkfs.btrfs".into());
            args.push("-f".into());
            if !clean_label.is_empty() {
                args.push("-L".into());
                args.push(clean_label.clone());
            }
            args.push(part.path.clone());
        }
        "vfat" | "fat32" => {
            args.push("mkfs.vfat".into());
            args.push("-F".into());
            args.push("32".into());
            if !clean_label.is_empty() {
                args.push("-n".into());
                args.push(clean_label.chars().take(11).collect());
            }
            args.push(part.path.clone());
        }
        "xfs" => {
            args.push("mkfs.xfs".into());
            args.push("-f".into());
            if !clean_label.is_empty() {
                args.push("-L".into());
                args.push(clean_label.chars().take(12).collect());
            }
            args.push(part.path.clone());
        }
        "ntfs" => {
            args.push("mkfs.ntfs".into());
            args.push("-f".into());
            if !clean_label.is_empty() {
                args.push("-L".into());
                args.push(clean_label.clone());
            }
            args.push(part.path.clone());
        }
        "swap" => {
            args.push("mkswap".into());
            if !clean_label.is_empty() {
                args.push("-L".into());
                args.push(clean_label.clone());
            }
            args.push(part.path.clone());
        }
        other => {
            return Err(format!("Unsupported target filesystem: {other}"));
        }
    }

    let arg_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    run_command_capture("pkexec", &arg_refs)?;
    Ok(format!("Formatted {} as {}.", part.path, fs))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_lsblk_json_and_unallocated() {
        let sample = r#"{
            "blockdevices": [
                {
                    "name": "nvme0n1",
                    "kname": "nvme0n1",
                    "path": "/dev/nvme0n1",
                    "size": 100000000000,
                    "type": "disk",
                    "fstype": null,
                    "label": null,
                    "uuid": null,
                    "mountpoint": null,
                    "model": "WD Black SN850   ",
                    "ro": false,
                    "rm": false,
                    "tran": "nvme",
                    "parttypename": null,
                    "fsuse%": null,
                    "fsavail": null,
                    "children": [
                        {
                            "name": "nvme0n1p1",
                            "kname": "nvme0n1p1",
                            "path": "/dev/nvme0n1p1",
                            "size": 536870912,
                            "type": "part",
                            "fstype": "vfat",
                            "label": "EFI",
                            "uuid": "ABCD-1234",
                            "mountpoint": "/boot/efi",
                            "model": null,
                            "ro": false,
                            "rm": false,
                            "tran": "nvme",
                            "parttypename": "EFI System",
                            "fsuse%": "12%",
                            "fsavail": 470000000
                        },
                        {
                            "name": "nvme0n1p2",
                            "kname": "nvme0n1p2",
                            "path": "/dev/nvme0n1p2",
                            "size": "80000000000",
                            "type": "part",
                            "fstype": "ext4",
                            "label": "RootFS",
                            "uuid": "1111-2222-3333",
                            "mountpoint": "/",
                            "model": null,
                            "ro": "0",
                            "rm": "0",
                            "tran": "nvme",
                            "parttypename": "Linux filesystem",
                            "fsuse%": "54%",
                            "fsavail": "36000000000"
                        }
                    ]
                },
                {
                    "name": "loop0",
                    "kname": "loop0",
                    "path": "/dev/loop0",
                    "size": 1048576,
                    "type": "loop"
                }
            ]
        }"#;

        let disks = parse_lsblk_json(sample).expect("parse sample lsblk");
        assert_eq!(disks.len(), 1);
        let d = &disks[0];
        assert_eq!(d.path, "/dev/nvme0n1");
        assert_eq!(d.model, "WD Black SN850");
        assert_eq!(d.transport, "NVMe");
        assert_eq!(d.partitions.len(), 3); // p1, p2, plus unallocated remainder
        assert_eq!(d.partitions[0].fstype, "vfat");
        assert_eq!(d.partitions[0].fs_use_pct, Some(12.0));
        assert_eq!(d.partitions[1].fstype, "ext4");
        assert_eq!(d.partitions[1].size_bytes, 80_000_000_000);
        assert_eq!(d.partitions[1].fs_use_pct, Some(54.0));
        assert!(d.partitions[2].is_unallocated);
        assert_eq!(d.partitions[2].effective_fstype(), "unallocated");
    }

    #[test]
    fn test_parse_proc_partitions_fallback() {
        let proc_text = "\
major minor  #blocks  name

 259        0  100000000 nvme0n1
 259        1     524288 nvme0n1p1
 259        2   80000000 nvme0n1p2
   8        0   15000000 sda
   8        1   15000000 sda1
";
        let mut mounts = HashMap::new();
        mounts.insert("/dev/nvme0n1p2".to_string(), ("/".to_string(), "btrfs".to_string()));

        let disks = parse_proc_partitions(proc_text, &mounts);
        assert_eq!(disks.len(), 2);
        let nvme = disks.iter().find(|d| d.name == "nvme0n1").unwrap();
        assert_eq!(nvme.partitions.len(), 3); // p1, p2, unallocated
        assert_eq!(nvme.partitions[1].mountpoint, "/");
        assert_eq!(nvme.partitions[1].fstype, "btrfs");

        let sda = disks.iter().find(|d| d.name == "sda").unwrap();
        assert_eq!(sda.partitions.len(), 1);
        assert_eq!(sda.partitions[0].path, "/dev/sda1");
    }

    #[test]
    fn test_format_bytes_human() {
        assert_eq!(format_bytes_human(0), "0 B");
        assert_eq!(format_bytes_human(512), "512 B");
        assert_eq!(format_bytes_human(1024), "1.0 KiB");
        assert_eq!(format_bytes_human(512 * 1024 * 1024), "512.0 MiB");
        assert_eq!(format_bytes_human(2 * 1024 * 1024 * 1024), "2.00 GiB");
        assert_eq!(format_bytes_human(1024_u64.pow(4)), "1.00 TiB");
    }

    #[test]
    fn test_filesystem_color_mapping() {
        let ext4 = filesystem_color("ext4");
        let btrfs = filesystem_color("btrfs");
        let vfat = filesystem_color("vfat");
        let fat32 = filesystem_color("FAT32");
        let ntfs = filesystem_color("ntfs");
        let swap = filesystem_color("swap");
        let xfs = filesystem_color("xfs");
        let unalloc = filesystem_color("unallocated");

        assert_eq!(vfat, fat32);
        assert_ne!(ext4, btrfs);
        assert_ne!(ext4, vfat);
        assert_ne!(ntfs, swap);
        assert_ne!(xfs, unalloc);
    }

    #[test]
    fn test_mounted_system_partition_safety_guard() {
        let make_part = |mp: &str, ro: bool, unalloc: bool| PartitionInfo {
            name: "nvme0n1p2".into(),
            kname: "nvme0n1p2".into(),
            path: "/dev/nvme0n1p2".into(),
            size_bytes: 50_000_000_000,
            dev_type: "part".into(),
            fstype: "ext4".into(),
            label: "Test".into(),
            uuid: "1234".into(),
            mountpoint: mp.into(),
            part_type_name: "Linux filesystem".into(),
            read_only: ro,
            fs_use_pct: Some(30.0),
            fs_avail_bytes: Some(35_000_000_000),
            is_unallocated: unalloc,
        };

        // Protected system mounts must always be rejected
        assert!(check_format_safety(&make_part("/", false, false)).is_err());
        assert!(check_format_safety(&make_part("/boot", false, false)).is_err());
        assert!(check_format_safety(&make_part("/boot/efi", false, false)).is_err());
        assert!(check_unmount_safety(&make_part("/", false, false)).is_err());
        assert!(check_unmount_safety(&make_part("/boot", false, false)).is_err());
        assert!(check_fsck_safety(&make_part("/", false, false)).is_err());

        // Mounted non-system partition must be unmounted before formatting, but can be unmounted
        let mounted_data = make_part("/run/media/user/USB", false, false);
        assert!(check_format_safety(&mounted_data).is_err());
        assert!(check_unmount_safety(&mounted_data).is_ok());

        // Unmounted read-only or unallocated rejected
        assert!(check_format_safety(&make_part("", true, false)).is_err());
        assert!(check_format_safety(&make_part("", false, true)).is_err());

        // Unmounted writable partition is permitted
        let safe_part = make_part("", false, false);
        assert!(check_format_safety(&safe_part).is_ok());
        assert!(check_fsck_safety(&safe_part).is_ok());
    }
}
