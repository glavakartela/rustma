// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

mod storage;

use rustma_extra_common::icons::load_icon;
use rustma_extra_common::snapshot;
use rustma_extra_common::theme;
use rustma_extra_common::util::apply_virtual_key;
use slint::{Color, ComponentHandle, Image, ModelRc, SharedString, Timer, TimerMode, VecModel};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;
use storage::{
    check_format_safety, check_fsck_safety, check_partition_fs, check_unmount_safety,
    compute_bar_layout, filesystem_color, format_bytes_human, format_partition, label_partition,
    mount_partition, protected_system_mount_reason, scan_storage, unmount_partition, DiskInfo,
    FsColor, PartitionInfo,
};

slint::include_modules!();

struct AppState {
    disks: Vec<DiskInfo>,
    selected_disk_path: String,
    selected_part_index: usize,
    source_label: String,
}

fn load_first_icon(names: &[&str], size: u32) -> Image {
    for name in names {
        let img = load_icon(name, size);
        if img.size().width > 0 {
            return img;
        }
    }
    Image::default()
}

fn slint_color(c: FsColor) -> Color {
    Color::from_rgb_u8(c.r, c.g, c.b)
}

fn current_disk<'a>(state: &'a AppState) -> Option<&'a DiskInfo> {
    state
        .disks
        .iter()
        .find(|d| d.path == state.selected_disk_path)
        .or_else(|| state.disks.first())
}

fn current_partition<'a>(state: &'a AppState) -> Option<&'a PartitionInfo> {
    let disk = current_disk(state)?;
    disk.partitions
        .get(state.selected_part_index)
        .or_else(|| disk.partitions.first())
}

fn sync_ui(ui: &Main, state: &mut AppState) {
    if state.disks.is_empty() {
        state.selected_disk_path.clear();
        state.selected_part_index = 0;
        ui.set_disks(ModelRc::new(VecModel::from(Vec::<DiskRow>::new())));
        ui.set_bar_segments(ModelRc::new(VecModel::from(Vec::<BarSegment>::new())));
        ui.set_legend_items(ModelRc::new(VecModel::from(Vec::<LegendItem>::new())));
        ui.set_partitions(ModelRc::new(VecModel::from(Vec::<PartitionRow>::new())));
        ui.set_has_disk(false);
        ui.set_has_partition(false);
        ui.set_header_subtitle(SharedString::from("No block devices detected"));
        return;
    }

    if !state.disks.iter().any(|d| d.path == state.selected_disk_path) {
        state.selected_disk_path = state.disks[0].path.clone();
        state.selected_part_index = 0;
    }

    let disk_rows: Vec<DiskRow> = state
        .disks
        .iter()
        .map(|d| DiskRow {
            path: SharedString::from(&d.path),
            name: SharedString::from(&d.name),
            model: SharedString::from(&d.model),
            size_text: SharedString::from(format_bytes_human(d.size_bytes)),
            transport: SharedString::from(&d.transport),
            removable: d.removable,
            read_only: d.read_only,
            part_count: d.partitions.iter().filter(|p| !p.is_unallocated).count() as i32,
            selected: d.path == state.selected_disk_path,
            icon: if d.removable {
                ui.get_ic_usb()
            } else {
                ui.get_ic_disk()
            },
        })
        .collect();
    ui.set_disks(ModelRc::new(VecModel::from(disk_rows)));

    ui.set_header_subtitle(SharedString::from(format!(
        "{} block devices via {}",
        state.disks.len(),
        state.source_label
    )));

    let Some(disk) = current_disk(state).cloned() else {
        return;
    };

    if state.selected_part_index >= disk.partitions.len() {
        state.selected_part_index = 0;
    }

    ui.set_has_disk(true);
    ui.set_sel_disk_path(SharedString::from(&disk.path));
    ui.set_sel_disk_model(SharedString::from(&disk.model));
    ui.set_sel_disk_size(SharedString::from(format_bytes_human(disk.size_bytes)));
    ui.set_sel_disk_transport(SharedString::from(&disk.transport));
    ui.set_sel_disk_removable(disk.removable);
    ui.set_sel_disk_readonly(disk.read_only);

    // Horizontal visual partition bar segments
    let layout = compute_bar_layout(&disk.partitions, disk.size_bytes);
    let mut bar_segments = Vec::with_capacity(disk.partitions.len());
    let mut seen_fs = HashSet::new();
    let mut legend_items = Vec::new();

    for (idx, (part, (start_frac, width_frac))) in
        disk.partitions.iter().zip(layout.into_iter()).enumerate()
    {
        let fs_key = part.effective_fstype().to_string();
        let color = slint_color(filesystem_color(&fs_key));
        bar_segments.push(BarSegment {
            index: idx as i32,
            label: SharedString::from(if part.is_unallocated {
                "Free".to_string()
            } else if !part.label.is_empty() {
                part.label.clone()
            } else {
                part.name.clone()
            }),
            fstype: SharedString::from(&fs_key),
            size_text: SharedString::from(format_bytes_human(part.size_bytes)),
            start_frac,
            width_frac,
            color,
            selected: idx == state.selected_part_index,
        });

        let fs_lower = fs_key.to_ascii_lowercase();
        if seen_fs.insert(fs_lower) {
            legend_items.push(LegendItem {
                label: SharedString::from(&fs_key),
                color,
            });
        }
    }

    ui.set_bar_segments(ModelRc::new(VecModel::from(bar_segments)));
    ui.set_legend_items(ModelRc::new(VecModel::from(legend_items)));

    // Detailed partition list rows
    let part_rows: Vec<PartitionRow> = disk
        .partitions
        .iter()
        .enumerate()
        .map(|(idx, p)| {
            let fs = p.effective_fstype();
            let color = slint_color(filesystem_color(fs));
            let is_protected = protected_system_mount_reason(&p.mountpoint).is_some();
            let usage_text = match (p.fs_use_pct, p.fs_avail_bytes) {
                (Some(pct), Some(avail)) => {
                    format!("{:.0}% used ({} free)", pct, format_bytes_human(avail))
                }
                (Some(pct), None) => format!("{:.0}% used", pct),
                _ => String::new(),
            };
            PartitionRow {
                index: idx as i32,
                path: SharedString::from(&p.path),
                name: SharedString::from(&p.name),
                fstype: SharedString::from(fs),
                fs_color: color,
                label: SharedString::from(if p.label.is_empty() { "-" } else { p.label.as_str() }),
                mountpoint: SharedString::from(if p.mountpoint.is_empty() {
                    "Not mounted"
                } else {
                    p.mountpoint.as_str()
                }),
                is_mounted: p.is_mounted(),
                is_protected,
                is_unallocated: p.is_unallocated,
                part_type: SharedString::from(&p.part_type_name),
                size_text: SharedString::from(format_bytes_human(p.size_bytes)),
                uuid: SharedString::from(&p.uuid),
                has_usage: p.fs_use_pct.is_some(),
                usage_pct: p.fs_use_pct.unwrap_or(0.0),
                usage_text: SharedString::from(usage_text),
                selected: idx == state.selected_part_index,
            }
        })
        .collect();
    ui.set_partitions(ModelRc::new(VecModel::from(part_rows)));

    // Selected partition action bar state
    if let Some(p) = disk.partitions.get(state.selected_part_index) {
        ui.set_has_partition(true);
        ui.set_sel_part_path(SharedString::from(&p.path));
        ui.set_sel_part_fs(SharedString::from(p.effective_fstype()));
        ui.set_sel_part_label(SharedString::from(&p.label));
        ui.set_sel_part_size(SharedString::from(format_bytes_human(p.size_bytes)));
        ui.set_sel_part_mountpoint(SharedString::from(&p.mountpoint));
        ui.set_sel_part_mounted(p.is_mounted());
        ui.set_sel_part_unallocated(p.is_unallocated);

        let protected_msg = protected_system_mount_reason(&p.mountpoint).unwrap_or("");
        ui.set_sel_part_protected(!protected_msg.is_empty());
        ui.set_sel_part_lock_reason(SharedString::from(protected_msg));

        ui.set_can_mount(!p.is_unallocated && !p.is_mounted());
        ui.set_can_unmount(check_unmount_safety(p).is_ok());
        ui.set_can_fsck(check_fsck_safety(p).is_ok());
        ui.set_can_label(!p.is_unallocated && !p.read_only);
        ui.set_can_format(check_format_safety(p).is_ok());
    } else {
        ui.set_has_partition(false);
    }
}

fn rescan_and_sync(ui: &Main, state: &mut AppState) {
    let scan = scan_storage();
    state.disks = scan.disks;
    state.source_label = scan.source_label;
    sync_ui(ui, state);
}

fn show_banner(ui: &Main, msg_type: i32, text: impl Into<String>) {
    ui.set_banner_type(msg_type);
    ui.set_banner_message(SharedString::from(text.into()));
}

pub fn run_with_args(args: &[String]) -> i32 {
    match run_inner(args) {
        Ok(()) => 0,
        Err(err) => {
            eprintln!("partitionmanager-rs error: {err}");
            1
        }
    }
}

fn run_inner(_args: &[String]) -> Result<(), slint::PlatformError> {
    snapshot::install_headless_if_requested();

    let ui = Main::new()?;
    let _pal = rustma_extra_common::apply_theme_to_slint!(&ui, Theme);

    // Live theme reload timer
    let _theme_timer = {
        let weak = ui.as_weak();
        let last = Cell::new(theme::theme_stamp());
        let timer = Timer::default();
        timer.start(TimerMode::Repeated, Duration::from_secs(2), move || {
            let now = theme::theme_stamp();
            if now != last.get() {
                last.set(now);
                if let Some(win) = weak.upgrade() {
                    let _ = rustma_extra_common::apply_theme_to_slint!(&win, Theme);
                }
            }
        });
        timer
    };

    // Load Breeze icons
    ui.set_ic_app(load_first_icon(&["drive-harddisk-symbolic", "drive-harddisk"], 24));
    ui.set_ic_disk(load_first_icon(&["drive-harddisk", "drive-harddisk-solidstate"], 22));
    ui.set_ic_usb(load_first_icon(&["drive-removable-media", "drive-harddisk-usb", "drive-harddisk"], 22));
    ui.set_ic_refresh(load_first_icon(&["view-refresh", "view-refresh-symbolic"], 20));
    ui.set_ic_mount(load_first_icon(&["media-mount", "media-mount-symbolic"], 18));
    ui.set_ic_unmount(load_first_icon(&["media-eject", "media-eject-symbolic"], 18));
    ui.set_ic_check(load_first_icon(&["tools-check-spelling", "dialog-ok-apply"], 18));
    ui.set_ic_label(load_first_icon(&["edit-rename", "document-edit"], 18));
    ui.set_ic_format(load_first_icon(&["edit-delete-shred", "edit-delete"], 18));
    ui.set_ic_lock(load_first_icon(&["object-locked", "object-locked-symbolic"], 16));
    ui.set_ic_warning(load_first_icon(&["dialog-warning", "dialog-information"], 18));

    let state = Rc::new(RefCell::new(AppState {
        disks: Vec::new(),
        selected_disk_path: String::new(),
        selected_part_index: 0,
        source_label: String::new(),
    }));

    rescan_and_sync(&ui, &mut state.borrow_mut());

    // Refresh
    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_refresh_devices(move || {
            let Some(u) = weak.upgrade() else { return };
            rescan_and_sync(&u, &mut st.borrow_mut());
            show_banner(&u, 0, "Block devices rescanned.");
        });
    }

    // Select disk
    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_select_disk(move |path| {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            s.selected_disk_path = path.to_string();
            s.selected_part_index = 0;
            sync_ui(&u, &mut s);
        });
    }

    // Select partition (from either visual bar or list)
    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_select_partition(move |idx| {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            s.selected_part_index = idx.max(0) as usize;
            sync_ui(&u, &mut s);
        });
    }

    // Mount selected partition
    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_mount_selected(move || {
            let Some(u) = weak.upgrade() else { return };
            let part = current_partition(&st.borrow()).cloned();
            let Some(p) = part else { return };
            match mount_partition(&p) {
                Ok(msg) => {
                    show_banner(&u, 0, msg);
                    rescan_and_sync(&u, &mut st.borrow_mut());
                }
                Err(err) => show_banner(&u, 2, err),
            }
        });
    }

    // Unmount selected partition
    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_unmount_selected(move || {
            let Some(u) = weak.upgrade() else { return };
            let part = current_partition(&st.borrow()).cloned();
            let Some(p) = part else { return };
            match unmount_partition(&p) {
                Ok(msg) => {
                    show_banner(&u, 0, msg);
                    rescan_and_sync(&u, &mut st.borrow_mut());
                }
                Err(err) => show_banner(&u, 2, err),
            }
        });
    }

    // Check filesystem (fsck -n via pkexec)
    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_check_fs_selected(move || {
            let Some(u) = weak.upgrade() else { return };
            let part = current_partition(&st.borrow()).cloned();
            let Some(p) = part else { return };
            match check_partition_fs(&p) {
                Ok(msg) => show_banner(&u, 0, msg),
                Err(err) => show_banner(&u, 2, err),
            }
        });
    }

    // Open Label dialog
    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_open_label_dialog(move || {
            let Some(u) = weak.upgrade() else { return };
            let part = current_partition(&st.borrow()).cloned();
            let Some(p) = part else { return };
            if p.is_unallocated {
                show_banner(&u, 1, "Unallocated space cannot be labeled.");
                return;
            }
            u.set_label_input(SharedString::from(&p.label));
            u.set_label_dialog_open(true);
        });
    }

    // Confirm Label
    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_confirm_label(move |new_label| {
            let Some(u) = weak.upgrade() else { return };
            u.set_label_dialog_open(false);
            u.set_keyboard_open(false);
            let part = current_partition(&st.borrow()).cloned();
            let Some(p) = part else { return };
            match label_partition(&p, new_label.as_str()) {
                Ok(msg) => {
                    show_banner(&u, 0, msg);
                    rescan_and_sync(&u, &mut st.borrow_mut());
                }
                Err(err) => show_banner(&u, 2, err),
            }
        });
    }

    // Open Format dialog (strictly guarded!)
    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_open_format_dialog(move || {
            let Some(u) = weak.upgrade() else { return };
            let part = current_partition(&st.borrow()).cloned();
            let Some(p) = part else { return };
            if let Err(reason) = check_format_safety(&p) {
                show_banner(&u, 2, reason);
                return;
            }
            u.set_format_fs_choice(SharedString::from("ext4"));
            u.set_format_label_input(SharedString::from(&p.label));
            u.set_format_confirm_checked(false);
            u.set_format_dialog_open(true);
        });
    }

    // Confirm Format (re-validates safety lock before running mkfs)
    {
        let weak = ui.as_weak();
        let st = state.clone();
        ui.on_confirm_format(move |target_fs, new_label| {
            let Some(u) = weak.upgrade() else { return };
            u.set_format_dialog_open(false);
            u.set_keyboard_open(false);
            let part = current_partition(&st.borrow()).cloned();
            let Some(p) = part else { return };
            match format_partition(&p, target_fs.as_str(), new_label.as_str()) {
                Ok(msg) => {
                    show_banner(&u, 0, msg);
                    rescan_and_sync(&u, &mut st.borrow_mut());
                }
                Err(err) => show_banner(&u, 2, err),
            }
        });
    }

    // Dismiss status banner
    {
        let weak = ui.as_weak();
        ui.on_dismiss_banner(move || {
            if let Some(u) = weak.upgrade() {
                u.set_banner_message(SharedString::default());
            }
        });
    }

    // VirtualKeyboard input routed to active modal input
    {
        let weak = ui.as_weak();
        ui.on_kb_key_pressed(move |key| {
            let Some(u) = weak.upgrade() else { return };
            if u.get_label_dialog_open() {
                let mut val = u.get_label_input().to_string();
                let enter = apply_virtual_key(&mut val, key.as_str(), false);
                u.set_label_input(SharedString::from(&val));
                if enter {
                    u.set_keyboard_open(false);
                }
            } else if u.get_format_dialog_open() {
                let mut val = u.get_format_label_input().to_string();
                let enter = apply_virtual_key(&mut val, key.as_str(), false);
                u.set_format_label_input(SharedString::from(&val));
                if enter {
                    u.set_keyboard_open(false);
                }
            }
        });
    }

    snapshot::arm(&ui, "partitionmanager");
    ui.run()
}
