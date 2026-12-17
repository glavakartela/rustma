// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Sound / Audio backend via PipeWire `wpctl` (with `pactl` fallback).

use super::{has_tool, run_cmd};
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioSink {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

#[derive(Clone, Debug)]
pub struct AudioState {
    pub out_volume: i32,
    pub out_muted: bool,
    pub in_volume: i32,
    pub in_muted: bool,
    pub sinks: Vec<AudioSink>,
    pub sources: Vec<AudioSink>,
    pub status: String,
}

fn is_monitor_source(id_or_name: &str, display_name: &str) -> bool {
    let n = id_or_name.to_lowercase();
    let d = display_name.to_lowercase();
    n.contains(".monitor") || d.contains(".monitor") || d.starts_with("monitor of ")
}

fn parse_wpctl_volume(text: &str) -> Option<(i32, bool)> {
    // Example: "Volume: 0.65" or "Volume: 0.65 [MUTED]"
    let line = text.lines().next()?.trim();
    let muted = line.contains("[MUTED]");
    let num_str = line
        .strip_prefix("Volume:")?
        .trim()
        .split_whitespace()
        .next()?;
    let val: f32 = num_str.parse().ok()?;
    Some(((val * 100.0).round() as i32, muted))
}

fn parse_wpctl_devices(text: &str) -> (Vec<AudioSink>, Vec<AudioSink>) {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum SubSection {
        None,
        Sinks,
        Sources,
    }

    let mut sinks = Vec::new();
    let mut sources = Vec::new();
    let mut in_audio = false;
    let mut section = SubSection::None;

    for raw in text.lines() {
        let trimmed = raw.trim();
        if trimmed == "Audio" {
            in_audio = true;
            section = SubSection::None;
            continue;
        }
        if trimmed == "Video" || trimmed == "Settings" {
            in_audio = false;
            section = SubSection::None;
            continue;
        }
        if !in_audio {
            continue;
        }

        let stripped = trimmed
            .trim_start_matches(|c: char| c == '│' || c == '├' || c == '└' || c == '─' || c == ' ');
        if stripped.is_empty() {
            continue;
        }
        if stripped.ends_with(':') {
            section = match stripped {
                "Sinks:" => SubSection::Sinks,
                "Sources:" => SubSection::Sources,
                _ => SubSection::None,
            };
            continue;
        }
        if section == SubSection::None {
            continue;
        }

        let is_default = stripped.starts_with('*');
        let rest = stripped.trim_start_matches('*').trim();
        if let Some((id_part, name_part)) = rest.split_once('.') {
            let id = id_part.trim();
            if id.chars().all(|c| c.is_ascii_digit()) && !id.is_empty() {
                let name = name_part
                    .split("[vol:")
                    .next()
                    .unwrap_or(name_part)
                    .trim()
                    .to_string();
                if section == SubSection::Sources && is_monitor_source(id, &name) {
                    continue;
                }
                let dev = AudioSink {
                    id: id.to_string(),
                    name,
                    is_default,
                };
                match section {
                    SubSection::Sinks => sinks.push(dev),
                    SubSection::Sources => sources.push(dev),
                    SubSection::None => {}
                }
            }
        }
    }

    (sinks, sources)
}

fn parse_pactl_descriptions(text: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let mut cur_name: Option<String> = None;
    for raw in text.lines() {
        let line = raw.trim();
        if let Some(name) = line.strip_prefix("Name:") {
            cur_name = Some(name.trim().to_string());
        } else if let Some(desc) = line.strip_prefix("Description:") {
            if let Some(ref key) = cur_name {
                let d = desc.trim();
                if !d.is_empty() {
                    map.insert(key.clone(), d.to_string());
                }
            }
        }
    }
    map
}

fn parse_pactl_short(
    text: &str,
    default_name: &str,
    descriptions: &HashMap<String, String>,
    exclude_monitors: bool,
) -> Vec<AudioSink> {
    let mut out = Vec::new();
    for raw in text.lines() {
        let mut cols = raw.split('\t');
        let _idx = match cols.next() {
            Some(c) if !c.trim().is_empty() => c.trim(),
            _ => continue,
        };
        let dev_name = match cols.next() {
            Some(c) if !c.trim().is_empty() => c.trim(),
            _ => continue,
        };
        let label = descriptions
            .get(dev_name)
            .cloned()
            .unwrap_or_else(|| dev_name.to_string());
        if exclude_monitors && is_monitor_source(dev_name, &label) {
            continue;
        }
        out.push(AudioSink {
            id: dev_name.to_string(),
            name: label,
            is_default: !default_name.is_empty() && dev_name == default_name,
        });
    }
    out
}

fn parse_pactl_volume(text: &str) -> Option<i32> {
    for tok in text.split_whitespace() {
        if let Some(num) = tok.strip_suffix('%') {
            if let Ok(v) = num.parse::<i32>() {
                return Some(v);
            }
        }
    }
    None
}

fn parse_pactl_mute(text: &str) -> Option<bool> {
    for line in text.lines() {
        if let Some(rest) = line.trim().strip_prefix("Mute:") {
            return Some(rest.trim().eq_ignore_ascii_case("yes"));
        }
    }
    None
}

fn pactl_devices() -> (Vec<AudioSink>, Vec<AudioSink>) {
    if !has_tool("pactl") {
        return (Vec::new(), Vec::new());
    }
    let (_, def_sink, _) = run_cmd("pactl", &["get-default-sink"]);
    let (_, def_src, _) = run_cmd("pactl", &["get-default-source"]);
    let (ok_ls_sinks, short_sinks, _) = run_cmd("pactl", &["list", "short", "sinks"]);
    let (ok_ls_srcs, short_srcs, _) = run_cmd("pactl", &["list", "short", "sources"]);
    let (ok_full_sinks, full_sinks, _) = run_cmd("pactl", &["list", "sinks"]);
    let (ok_full_srcs, full_srcs, _) = run_cmd("pactl", &["list", "sources"]);

    let sink_descs = if ok_full_sinks {
        parse_pactl_descriptions(&full_sinks)
    } else {
        HashMap::new()
    };
    let src_descs = if ok_full_srcs {
        parse_pactl_descriptions(&full_srcs)
    } else {
        HashMap::new()
    };

    let sinks = if ok_ls_sinks {
        parse_pactl_short(&short_sinks, def_sink.trim(), &sink_descs, false)
    } else {
        Vec::new()
    };
    let sources = if ok_ls_srcs {
        parse_pactl_short(&short_srcs, def_src.trim(), &src_descs, true)
    } else {
        Vec::new()
    };
    (sinks, sources)
}

fn format_audio_status(sinks: &[AudioSink], sources: &[AudioSink]) -> String {
    let active_sink = sinks
        .iter()
        .find(|s| s.is_default)
        .map(|s| s.name.as_str())
        .unwrap_or("Default Output");
    let active_src = sources
        .iter()
        .find(|s| s.is_default)
        .map(|s| s.name.as_str());
    match active_src {
        Some(mic) => format!("Output: {active_sink} · Mic: {mic}"),
        None => format!("Output: {active_sink}"),
    }
}

pub fn audio_state() -> AudioState {
    if std::env::var_os("PLASMA_MOBILE_DEBUG_AUDIO_MOCK").is_some() {
        let sinks = vec![
            AudioSink {
                id: "47".into(),
                name: "Built-in Audio Analog Stereo".into(),
                is_default: true,
            },
            AudioSink {
                id: "52".into(),
                name: "HDMI / DisplayPort Stereo".into(),
                is_default: false,
            },
            AudioSink {
                id: "61".into(),
                name: "Bluetooth Headphones (A2DP)".into(),
                is_default: false,
            },
        ];
        let sources = vec![
            AudioSink {
                id: "48".into(),
                name: "Internal Microphone".into(),
                is_default: true,
            },
            AudioSink {
                id: "55".into(),
                name: "USB-C Headset Microphone".into(),
                is_default: false,
            },
        ];
        let status = format_audio_status(&sinks, &sources);
        return AudioState {
            out_volume: 75,
            out_muted: false,
            in_volume: 85,
            in_muted: false,
            sinks,
            sources,
            status,
        };
    }

    if has_tool("wpctl") {
        let (ok_o, out_o, _) = run_cmd("wpctl", &["get-volume", "@DEFAULT_AUDIO_SINK@"]);
        let (ok_i, out_i, _) = run_cmd("wpctl", &["get-volume", "@DEFAULT_AUDIO_SOURCE@"]);
        let (ok_s, out_s, _) = run_cmd("wpctl", &["status"]);

        if ok_o || ok_i || ok_s {
            let (out_volume, out_muted) = parse_wpctl_volume(&out_o).unwrap_or((75, false));
            let (in_volume, in_muted) = parse_wpctl_volume(&out_i).unwrap_or((80, false));
            let (mut sinks, mut sources) = if ok_s {
                parse_wpctl_devices(&out_s)
            } else {
                (Vec::new(), Vec::new())
            };
            if sinks.is_empty() || sources.is_empty() {
                let (ps, pm) = pactl_devices();
                if sinks.is_empty() {
                    sinks = ps;
                }
                if sources.is_empty() {
                    sources = pm;
                }
            }
            let status = format_audio_status(&sinks, &sources);
            return AudioState {
                out_volume: out_volume.clamp(0, 150),
                out_muted,
                in_volume: in_volume.clamp(0, 150),
                in_muted,
                sinks,
                sources,
                status,
            };
        }
    }

    if has_tool("pactl") {
        let (ok_ov, out_ov, _) = run_cmd("pactl", &["get-sink-volume", "@DEFAULT_SINK@"]);
        let (ok_om, out_om, _) = run_cmd("pactl", &["get-sink-mute", "@DEFAULT_SINK@"]);
        let (ok_iv, out_iv, _) = run_cmd("pactl", &["get-source-volume", "@DEFAULT_SOURCE@"]);
        let (ok_im, out_im, _) = run_cmd("pactl", &["get-source-mute", "@DEFAULT_SOURCE@"]);
        let (sinks, sources) = pactl_devices();

        if ok_ov || ok_om || ok_iv || ok_im || !sinks.is_empty() || !sources.is_empty() {
            let out_volume = parse_pactl_volume(&out_ov).unwrap_or(75);
            let out_muted = parse_pactl_mute(&out_om).unwrap_or(false);
            let in_volume = parse_pactl_volume(&out_iv).unwrap_or(80);
            let in_muted = parse_pactl_mute(&out_im).unwrap_or(false);
            let status = format_audio_status(&sinks, &sources);
            return AudioState {
                out_volume: out_volume.clamp(0, 150),
                out_muted,
                in_volume: in_volume.clamp(0, 150),
                in_muted,
                sinks,
                sources,
                status,
            };
        }
    }

    AudioState {
        out_volume: 75,
        out_muted: false,
        in_volume: 80,
        in_muted: false,
        sinks: Vec::new(),
        sources: Vec::new(),
        status: "Audio service (PipeWire) not running".into(),
    }
}

pub fn set_output_volume(percent: i32) {
    let pct = percent.clamp(0, 150);
    if has_tool("wpctl") {
        let arg = format!("{pct}%");
        let _ = run_cmd("wpctl", &["set-volume", "-l", "1.5", "@DEFAULT_AUDIO_SINK@", &arg]);
    } else if has_tool("pactl") {
        let arg = format!("{pct}%");
        let _ = run_cmd("pactl", &["set-sink-volume", "@DEFAULT_SINK@", &arg]);
    }
}

pub fn set_output_mute(muted: bool) {
    if has_tool("wpctl") {
        let _ = run_cmd("wpctl", &["set-mute", "@DEFAULT_AUDIO_SINK@", if muted { "1" } else { "0" }]);
    } else if has_tool("pactl") {
        let _ = run_cmd("pactl", &["set-sink-mute", "@DEFAULT_SINK@", if muted { "1" } else { "0" }]);
    }
}

pub fn set_input_volume(percent: i32) {
    let pct = percent.clamp(0, 150);
    if has_tool("wpctl") {
        let arg = format!("{pct}%");
        let _ = run_cmd("wpctl", &["set-volume", "-l", "1.5", "@DEFAULT_AUDIO_SOURCE@", &arg]);
    } else if has_tool("pactl") {
        let arg = format!("{pct}%");
        let _ = run_cmd("pactl", &["set-source-volume", "@DEFAULT_SOURCE@", &arg]);
    }
}

pub fn set_input_mute(muted: bool) {
    if has_tool("wpctl") {
        let _ = run_cmd("wpctl", &["set-mute", "@DEFAULT_AUDIO_SOURCE@", if muted { "1" } else { "0" }]);
    } else if has_tool("pactl") {
        let _ = run_cmd("pactl", &["set-source-mute", "@DEFAULT_SOURCE@", if muted { "1" } else { "0" }]);
    }
}

pub fn set_default_sink(id: &str) -> String {
    let is_numeric = !id.is_empty() && id.chars().all(|c| c.is_ascii_digit());
    if is_numeric && has_tool("wpctl") {
        let (ok, _, err) = run_cmd("wpctl", &["set-default", id]);
        if ok {
            return format!("Switched default output to #{id}");
        }
        if !has_tool("pactl") {
            return format!("Failed: {}", err.trim());
        }
    }
    if has_tool("pactl") {
        let (ok, _, err) = run_cmd("pactl", &["set-default-sink", id]);
        if ok {
            return format!("Switched default output to {id}");
        }
        return format!("Failed: {}", err.trim());
    }
    "wpctl/pactl unavailable".into()
}

pub fn set_default_source(id: &str) -> String {
    let is_numeric = !id.is_empty() && id.chars().all(|c| c.is_ascii_digit());
    if is_numeric && has_tool("wpctl") {
        let (ok, _, err) = run_cmd("wpctl", &["set-default", id]);
        if ok {
            return format!("Switched default microphone to #{id}");
        }
        if !has_tool("pactl") {
            return format!("Failed: {}", err.trim());
        }
    }
    if has_tool("pactl") {
        let (ok, _, err) = run_cmd("pactl", &["set-default-source", id]);
        if ok {
            return format!("Switched default microphone to {id}");
        }
        return format!("Failed: {}", err.trim());
    }
    "wpctl/pactl unavailable".into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_wpctl_sinks_and_sources_excluding_monitors() {
        let sample = "\
PipeWire 'pipewire-0' [1.2.6]
Audio
 ├─ Devices:
 │      44. Built-in Audio                      [alsa]
 │
 ├─ Sinks:
 │  *   47. Built-in Audio Analog Stereo        [vol: 0.75]
 │      52. HDMI / DisplayPort Stereo           [vol: 1.00]
 │
 ├─ Sources:
 │  *   48. Internal Microphone                 [vol: 0.80]
 │      55. USB Condenser Microphone            [vol: 0.90]
 │      56. Monitor of Built-in Audio           [vol: 1.00]
 │      57. alsa_output.analog.monitor          [vol: 1.00]
 │
 └─ Streams:
        80. Firefox

Video
 ├─ Sinks:
 │      99. Fake Video
";
        let (sinks, sources) = parse_wpctl_devices(sample);
        assert_eq!(sinks.len(), 2);
        assert_eq!(sinks[0].id, "47");
        assert_eq!(sinks[0].name, "Built-in Audio Analog Stereo");
        assert!(sinks[0].is_default);
        assert_eq!(sinks[1].id, "52");
        assert!(!sinks[1].is_default);

        assert_eq!(sources.len(), 2);
        assert_eq!(sources[0].id, "48");
        assert_eq!(sources[0].name, "Internal Microphone");
        assert!(sources[0].is_default);
        assert_eq!(sources[1].id, "55");
        assert_eq!(sources[1].name, "USB Condenser Microphone");
        assert!(!sources[1].is_default);
    }

    #[test]
    fn parses_pactl_short_and_excludes_monitors() {
        let sample = "\
48\talsa_input.pci.analog\tPipeWire\ts32le 2ch 48000Hz\tRUNNING
49\talsa_output.pci.analog.monitor\tPipeWire\ts32le 2ch 48000Hz\tIDLE
55\talsa_input.usb.mic\tPipeWire\ts16le 1ch 48000Hz\tSUSPENDED
";
        let mut descs = HashMap::new();
        descs.insert("alsa_input.pci.analog".into(), "Internal Mic".into());
        descs.insert("alsa_input.usb.mic".into(), "USB Mic".into());

        let sources = parse_pactl_short(sample, "alsa_input.usb.mic", &descs, true);
        assert_eq!(sources.len(), 2);
        assert_eq!(sources[0].name, "Internal Mic");
        assert!(!sources[0].is_default);
        assert_eq!(sources[1].name, "USB Mic");
        assert!(sources[1].is_default);
    }
}
