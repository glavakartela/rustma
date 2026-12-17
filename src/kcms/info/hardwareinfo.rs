/*
// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
    SPDX-FileCopyrightText: 2019 Jonah Brüchert <jbb@kaidan.im>
    SPDX-FileCopyrightText: 2012-2019 Harald Sitter <sitter@kde.org>

    SPDX-License-Identifier: GPL-2.0-only OR GPL-3.0-only OR LicenseRef-KDE-Accepted-GPL
*/

use std::collections::BTreeMap;
use std::fs;
use std::thread;

/// Reports hardware processor and memory information matching `HardwareInfo`.
#[derive(Debug, Clone, Default)]
pub struct HardwareInfo;

impl HardwareInfo {
    /// Creates a new `HardwareInfo` instance.
    pub fn new() -> Self {
        Self
    }

    /// Returns the number of logical processors reported by the system.
    pub fn processor_count(&self) -> i32 {
        // NOTE(port): Solid::Device::listFromType(Processor) is replaced by /proc/cpuinfo
        // inspection with an available_parallelism fallback to avoid Qt/Solid dependencies.
        let products = read_processor_products();
        if !products.is_empty() {
            return products.len() as i32;
        }
        thread::available_parallelism()
            .map(|n| n.get() as i32)
            .unwrap_or(0)
    }

    /// Returns a formatted, grouped summary of installed processors.
    pub fn processors(&self) -> String {
        let list = read_processor_products();
        format_processors(&list)
    }

    /// Returns total physical memory formatted with IEC binary units (`KFormat::formatByteSize`).
    pub fn memory(&self) -> String {
        let total_ram = read_total_ram_bytes();
        format_byte_size(total_ram)
    }
}

fn format_processors(products: &[String]) -> String {
    // Format processor string
    // Group by processor name
    let mut processor_map: BTreeMap<&str, i32> = BTreeMap::new();
    for product in products {
        *processor_map.entry(product.as_str()).or_insert(0) += 1;
    }

    // Create a formatted list of grouped processors
    let mut names = Vec::with_capacity(processor_map.len());
    for (raw_name, count) in processor_map {
        let replaced = raw_name
            .replace("(TM)", "\u{2122}")
            .replace("(R)", "\u{00AE}");
        let simplified = simplify_whitespace(&replaced);
        names.push(format!("{count} \u{00D7} {simplified}"));
    }

    names.join(", ")
}

fn simplify_whitespace(input: &str) -> String {
    input.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn read_processor_products() -> Vec<String> {
    match fs::read_to_string("/proc/cpuinfo") {
        Ok(content) => parse_cpuinfo(&content),
        Err(_) => Vec::new(),
    }
}

fn parse_cpuinfo(content: &str) -> Vec<String> {
    let mut blocks: Vec<(bool, Option<String>)> = Vec::new();
    let mut in_processor_block = false;
    let mut current_model: Option<String> = None;
    let mut fallback_model: Option<String> = None;

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            if in_processor_block {
                blocks.push((true, current_model.take()));
                in_processor_block = false;
            }
            continue;
        }

        let Some((raw_key, raw_val)) = trimmed.split_once(':') else {
            continue;
        };
        let key = raw_key.trim();
        let val = raw_val.trim();

        if key == "processor" {
            if in_processor_block {
                blocks.push((true, current_model.take()));
            }
            in_processor_block = true;
            current_model = None;
        } else if key.eq_ignore_ascii_case("model name") {
            if in_processor_block {
                current_model = Some(val.to_string());
            } else if fallback_model.is_none() && !val.is_empty() {
                fallback_model = Some(val.to_string());
            }
        } else if matches!(key, "Model" | "Hardware" | "Processor")
            && fallback_model.is_none()
            && !val.is_empty()
        {
            fallback_model = Some(val.to_string());
        }
    }

    if in_processor_block {
        blocks.push((true, current_model));
    }

    blocks
        .into_iter()
        .filter(|(is_proc, _)| *is_proc)
        .map(|(_, model)| model.or_else(|| fallback_model.clone()).unwrap_or_default())
        .collect()
}

fn read_total_ram_bytes() -> i64 {
    // NOTE(port): Reads /proc/meminfo on Linux (and sysctl on FreeBSD) instead of calling
    // sysinfo(2)/sysctlbyname via FFI so this module remains safe, pure-std Rust.
    #[cfg(target_os = "linux")]
    {
        if let Ok(content) = fs::read_to_string("/proc/meminfo") {
            if let Some(bytes) = parse_meminfo_total_bytes(&content) {
                return bytes;
            }
        }
        -1
    }
    #[cfg(target_os = "freebsd")]
    {
        if let Ok(output) = std::process::Command::new("sysctl")
            .args(["-n", "hw.physmem"])
            .output()
        {
            if output.status.success() {
                if let Ok(text) = String::from_utf8(output.stdout) {
                    if let Ok(bytes) = text.trim().parse::<i64>() {
                        return bytes;
                    }
                }
            }
        }
        -1
    }
    #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
    {
        -1
    }
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn parse_meminfo_total_bytes(content: &str) -> Option<i64> {
    for line in content.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            let kb_str = rest.split_whitespace().next()?;
            let kb = kb_str.parse::<i64>().ok()?;
            return kb.checked_mul(1024);
        }
    }
    None
}

fn format_byte_size(bytes: i64) -> String {
    const UNITS: [&str; 9] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB", "ZiB", "YiB"];

    let mut value = bytes as f64;
    let mut unit = 0usize;
    while value.abs() >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }

    if unit == 0 {
        format!("{:.0} {}", value, UNITS[unit])
    } else {
        format!("{:.1} {}", value, UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_and_groups_processors() {
        let cpus = vec![
            "Intel(R) Core(TM) i7-8550U   CPU @ 1.80GHz".to_string(),
            "Intel(R) Core(TM) i7-8550U   CPU @ 1.80GHz".to_string(),
            "ARM Cortex-A53".to_string(),
        ];
        assert_eq!(
            format_processors(&cpus),
            "1 \u{00D7} ARM Cortex-A53, 2 \u{00D7} Intel\u{00AE} Core\u{2122} i7-8550U CPU @ 1.80GHz"
        );
    }

    #[test]
    fn parses_x86_and_arm_cpuinfo() {
        let x86 = "\
processor\t: 0
model name\t: AMD Ryzen 5 5600X

processor\t: 1
model name\t: AMD Ryzen 5 5600X
";
        assert_eq!(
            parse_cpuinfo(x86),
            vec!["AMD Ryzen 5 5600X", "AMD Ryzen 5 5600X"]
        );

        let arm = "\
processor\t: 0
BogoMIPS\t: 48.00

processor\t: 1
BogoMIPS\t: 48.00

Hardware\t: Allwinner sun50iw1
";
        assert_eq!(
            parse_cpuinfo(arm),
            vec!["Allwinner sun50iw1", "Allwinner sun50iw1"]
        );
    }

    #[test]
    fn parses_meminfo_and_formats_bytes() {
        let meminfo = "MemTotal:       16384000 kB\nMemFree:         8000000 kB\n";
        assert_eq!(parse_meminfo_total_bytes(meminfo), Some(16_384_000 * 1024));
        assert_eq!(format_byte_size(512), "512 B");
        assert_eq!(format_byte_size(1536), "1.5 KiB");
        assert_eq!(format_byte_size(16 * 1024 * 1024 * 1024), "16.0 GiB");
        assert_eq!(format_byte_size(-1), "-1 B");
    }
}
