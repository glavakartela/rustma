// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

mod editor;

use editor::{
    custom_themes_dir, default_preset_path, expand_tilde, export_preset_to, import_preset_from,
    load_state_from_rc, plasmamobilerc_path, save_custom_theme_to, save_state_to_rc,
    write_isolated_kwin_configs, EditorState, KWinApplier, LayoutPreset,
};
use rustma_extra_common::icons::{load_color_icon, load_icon, load_svg_path};
use rustma_extra_common::snapshot;
use rustma_extra_common::theme::{self, format_hex, luminance, mix_rgb, ThemePalette};
use rustma_extra_common::util::apply_virtual_key;
use slint::{Color, ComponentHandle, Image, SharedString};
use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

slint::include_modules!();

fn sync_keyboard_theme(ui: &Main, pal: &ThemePalette) {
    let kt = ui.global::<KeyboardTheme>();
    kt.set_is_light(pal.is_light);
    kt.set_bg(pal.window_bg);
    kt.set_key_bg(pal.button_bg);
    kt.set_key_pressed(pal.button_pressed);
    kt.set_action_bg(pal.card_bg);
    kt.set_action_pressed(pal.button_hover);
    kt.set_popup_bg(pal.card_bg);
    kt.set_border(pal.border);
    kt.set_text(pal.text);
    kt.set_hint(pal.secondary_text);
    kt.set_accent(pal.highlight);
    kt.set_accent_pressed(pal.highlight_pressed);
    kt.set_on_accent(pal.highlighted_text);
}

fn apply_app_theme(ui: &Main) {
    let pal = rustma_extra_common::apply_theme_to_slint!(ui, Theme);
    sync_keyboard_theme(ui, &pal);
}

fn load_app_icon(px: u32) -> Image {
    for candidate in [
        "/usr/share/icons/hicolor/scalable/apps/org.rustma.editor.svg",
        "/usr/share/icons/breeze/preferences/32/preferences-desktop-effects.svg",
    ] {
        if let Some(img) = load_svg_path(Path::new(candidate), px) {
            return img;
        }
    }
    let kwin = load_color_icon("kwin", px);
    if kwin.size().width > 0 {
        kwin
    } else {
        load_icon("tools-wizard", px)
    }
}

fn rgb_color(rgb: [u8; 3]) -> Color {
    Color::from_rgb_u8(rgb[0], rgb[1], rgb[2])
}

fn detect_layout_preset(s: &EditorState) -> &'static str {
    let mut classic = s.clone();
    classic.apply_layout_preset(LayoutPreset::Classic);
    if s.statusbar_height == classic.statusbar_height
        && s.navbar_height == classic.navbar_height
        && s.dock_radius == classic.dock_radius
        && s.dock_margin_x == classic.dock_margin_x
        && s.dock_bottom_offset == classic.dock_bottom_offset
        && s.columns == classic.columns
        && s.rows == classic.rows
        && s.icon_size_px == classic.icon_size_px
    {
        return "classic";
    }

    let mut floating = s.clone();
    floating.apply_layout_preset(LayoutPreset::FloatingDock);
    if s.statusbar_height == floating.statusbar_height
        && s.navbar_height == floating.navbar_height
        && s.dock_radius == floating.dock_radius
        && s.dock_margin_x == floating.dock_margin_x
        && s.dock_bottom_offset == floating.dock_bottom_offset
        && s.columns == floating.columns
        && s.rows == floating.rows
    {
        return "floating";
    }

    let mut compact = s.clone();
    compact.apply_layout_preset(LayoutPreset::Compact);
    if s.statusbar_height == compact.statusbar_height
        && s.navbar_height == compact.navbar_height
        && s.dock_radius == compact.dock_radius
        && s.columns == compact.columns
        && s.rows == compact.rows
        && s.icon_size_px == compact.icon_size_px
    {
        return "compact";
    }

    "custom"
}

fn slot_rgb(state: &EditorState, slot: i32) -> [u8; 3] {
    match slot {
        1 => state.window_bg_rgb,
        2 => state.card_bg_rgb,
        3 => state.border_rgb,
        4 => state.text_rgb,
        _ => state.accent_rgb,
    }
}

fn set_slot_rgb(state: &mut EditorState, slot: i32, rgb: [u8; 3]) {
    match slot {
        1 => state.window_bg_rgb = rgb,
        2 => state.card_bg_rgb = rgb,
        3 => state.border_rgb = rgb,
        4 => state.text_rgb = rgb,
        _ => state.accent_rgb = rgb,
    }
}

fn sync_color_preview(ui: &Main, state: &EditorState) {
    let slot = ui.get_selected_color_slot();
    let cur = slot_rgb(state, slot);
    ui.set_channel_r(cur[0] as i32);
    ui.set_channel_g(cur[1] as i32);
    ui.set_channel_b(cur[2] as i32);
    ui.set_selected_color_hex(SharedString::from(format_hex((cur[0], cur[1], cur[2]))));

    ui.set_preview_accent(rgb_color(state.accent_rgb));
    ui.set_preview_window_bg(rgb_color(state.window_bg_rgb));
    ui.set_preview_card_bg(rgb_color(state.card_bg_rgb));
    ui.set_preview_border(rgb_color(state.border_rgb));
    ui.set_preview_text(rgb_color(state.text_rgb));

    let win = (
        state.window_bg_rgb[0],
        state.window_bg_rgb[1],
        state.window_bg_rgb[2],
    );
    let txt = (state.text_rgb[0], state.text_rgb[1], state.text_rgb[2]);
    let acc = (
        state.accent_rgb[0],
        state.accent_rgb[1],
        state.accent_rgb[2],
    );
    let sec = mix_rgb(txt, win, 0.35);
    ui.set_preview_secondary_text(Color::from_rgb_u8(sec.0, sec.1, sec.2));

    let on_accent = if luminance(acc) >= 168.0 {
        Color::from_rgb_u8(24, 26, 28)
    } else {
        Color::from_rgb_u8(255, 255, 255)
    };
    ui.set_preview_on_accent(on_accent);

    let is_light = luminance(win) >= 140.0;
    ui.set_preview_polarity_label(SharedString::from(if is_light {
        "Light Theme"
    } else {
        "Dark Theme"
    }));
}

fn sync_ui_from_state(ui: &Main, raw_state: &EditorState) {
    let s = raw_state.clamped();

    // KWin Effects & Physics
    ui.set_wobbly_windows(s.wobbly_windows);
    ui.set_wobbly_stiffness(s.wobbly_stiffness);
    ui.set_wobbly_drag(s.wobbly_drag);
    ui.set_wobbly_move(s.wobbly_move);
    ui.set_wobbly_resize(s.wobbly_resize);

    ui.set_magic_lamp(s.magic_lamp);
    ui.set_squash(s.squash);
    ui.set_scale_effect(s.scale);
    ui.set_scale_duration(s.scale_duration);
    ui.set_scale_in(s.scale_in);
    ui.set_scale_out(s.scale_out);
    ui.set_animation_speed(s.animation_speed);
    ui.set_animation_speed_text(SharedString::from(format!(
        "{:.2}×",
        s.animation_speed as f32 / 100.0
    )));

    ui.set_blur_effect(s.blur);
    ui.set_blur_strength(s.blur_strength);
    ui.set_blur_noise(s.blur_noise);
    ui.set_background_contrast(s.background_contrast);
    ui.set_translucency(s.translucency);
    ui.set_dim_inactive(s.dim_inactive);
    ui.set_cube_effect(s.cube);
    ui.set_zoom_effect(s.zoom);

    // Pixel-Level Geometry
    ui.set_statusbar_height(s.statusbar_height);
    ui.set_navbar_height(s.navbar_height);
    ui.set_pill_width(s.pill_width);
    ui.set_pill_height(s.pill_height);
    ui.set_dock_radius(s.dock_radius);
    ui.set_dock_margin_x(s.dock_margin_x);
    ui.set_dock_bottom_offset(s.dock_bottom_offset);
    ui.set_dock_opacity(s.dock_opacity);
    ui.set_icon_size_px(s.icon_size_px);
    ui.set_grid_columns(s.columns);
    ui.set_grid_rows(s.rows);
    ui.set_corner_radius(s.corner_radius);
    ui.set_qs_tile_radius(s.qs_tile_radius);
    ui.set_recents_card_radius(s.recents_card_radius);
    ui.set_active_layout_preset(SharedString::from(detect_layout_preset(&s)));

    // Theme Color Studio
    ui.set_theme_name(SharedString::from(&s.theme_name));
    ui.set_activate_saved_theme(s.activate_saved_theme);
    sync_color_preview(ui, &s);
}

fn read_effects_from_ui(ui: &Main, state: &mut EditorState) {
    state.wobbly_windows = ui.get_wobbly_windows();
    state.wobbly_stiffness = ui.get_wobbly_stiffness();
    state.wobbly_drag = ui.get_wobbly_drag();
    state.wobbly_move = ui.get_wobbly_move();
    state.wobbly_resize = ui.get_wobbly_resize();

    state.magic_lamp = ui.get_magic_lamp();
    state.squash = ui.get_squash();
    state.scale = ui.get_scale_effect();
    state.scale_duration = ui.get_scale_duration();
    state.scale_in = ui.get_scale_in();
    state.scale_out = ui.get_scale_out();
    state.animation_speed = ui.get_animation_speed();

    state.blur = ui.get_blur_effect();
    state.blur_strength = ui.get_blur_strength();
    state.blur_noise = ui.get_blur_noise();
    state.background_contrast = ui.get_background_contrast();
    state.translucency = ui.get_translucency();
    state.dim_inactive = ui.get_dim_inactive();
    state.cube = ui.get_cube_effect();
    state.zoom = ui.get_zoom_effect();

    *state = state.clamped();
    ui.set_animation_speed_text(SharedString::from(format!(
        "{:.2}×",
        state.animation_speed as f32 / 100.0
    )));
}

fn read_layout_from_ui(ui: &Main, state: &mut EditorState) {
    state.statusbar_height = ui.get_statusbar_height();
    state.navbar_height = ui.get_navbar_height();
    state.pill_width = ui.get_pill_width();
    state.pill_height = ui.get_pill_height();
    state.dock_radius = ui.get_dock_radius();
    state.dock_margin_x = ui.get_dock_margin_x();
    state.dock_bottom_offset = ui.get_dock_bottom_offset();
    state.dock_opacity = ui.get_dock_opacity();
    state.icon_size_px = ui.get_icon_size_px();
    state.columns = ui.get_grid_columns();
    state.rows = ui.get_grid_rows();
    state.corner_radius = ui.get_corner_radius();
    state.qs_tile_radius = ui.get_qs_tile_radius();
    state.recents_card_radius = ui.get_recents_card_radius();

    *state = state.clamped();
    ui.set_active_layout_preset(SharedString::from(detect_layout_preset(state)));
}

fn show_status(ui: &Main, msg_type: i32, text: impl Into<String>) {
    ui.set_status_type(msg_type);
    ui.set_status_message(SharedString::from(text.into()));
}

pub fn run_with_args(args: &[String]) -> i32 {
    match run_inner(args) {
        Ok(()) => 0,
        Err(err) => {
            eprintln!("rustma-editor error: {err}");
            1
        }
    }
}

fn run_inner(_args: &[String]) -> Result<(), slint::PlatformError> {
    snapshot::install_headless_if_requested();

    let ui = Main::new()?;
    apply_app_theme(&ui);

    // Live theme reload when plasmamobilerc changes
    let _theme_timer = {
        let weak = ui.as_weak();
        let last = Cell::new(theme::theme_stamp());
        let timer = slint::Timer::default();
        timer.start(slint::TimerMode::Repeated, Duration::from_secs(2), move || {
            let now = theme::theme_stamp();
            if now != last.get() {
                last.set(now);
                if let Some(win) = weak.upgrade() {
                    apply_app_theme(&win);
                }
            }
        });
        timer
    };

    // Load crisp Breeze icons
    ui.set_icon_app(load_app_icon(26));
    ui.set_icon_effects(load_icon("tools-wizard", 22));
    ui.set_icon_layout(load_icon("view-grid", 22));
    ui.set_icon_colors(load_icon("draw-brush", 22));
    ui.set_icon_save(load_icon("document-save", 16));
    ui.set_icon_export(load_icon("document-export", 16));
    ui.set_icon_import(load_icon("document-import", 16));
    ui.set_icon_reset(load_icon("edit-undo", 16));
    ui.set_icon_status(load_icon("dialog-information", 18));

    let initial_state = load_state_from_rc(&plasmamobilerc_path());
    sync_ui_from_state(&ui, &initial_state);
    ui.set_preset_path(SharedString::from(
        default_preset_path().to_string_lossy().as_ref(),
    ));

    let state = Rc::new(RefCell::new(initial_state));
    let kwin_applier = Rc::new(KWinApplier::spawn());

    // Effects changed -> save plasmamobilerc + isolated kwinrc + live KWin D-Bus apply
    {
        let st = state.clone();
        let applier = kwin_applier.clone();
        let weak = ui.as_weak();
        ui.on_effects_changed(move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            read_effects_from_ui(&u, &mut s);
            if let Err(err) = save_state_to_rc(&plasmamobilerc_path(), &s) {
                show_status(&u, 2, err);
                return;
            }
            if let Err(err) = write_isolated_kwin_configs(&s) {
                show_status(&u, 1, err);
                return;
            }
            applier.apply_async(&s);
        });
    }

    // Layout changed -> save plasmamobilerc ([Editor], [StatusBar], [Folio], [Settings])
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_layout_changed(move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            read_layout_from_ui(&u, &mut s);
            if let Err(err) = save_state_to_rc(&plasmamobilerc_path(), &s) {
                show_status(&u, 2, err);
            }
        });
    }

    // Quick layout presets (Classic / Floating Dock / Compact)
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_apply_layout_preset(move |name| {
            let Some(u) = weak.upgrade() else { return };
            let preset = match name.as_str() {
                "floating" => LayoutPreset::FloatingDock,
                "compact" => LayoutPreset::Compact,
                _ => LayoutPreset::Classic,
            };
            let mut s = st.borrow_mut();
            s.apply_layout_preset(preset);
            sync_ui_from_state(&u, &s);
            match save_state_to_rc(&plasmamobilerc_path(), &s) {
                Ok(()) => show_status(
                    &u,
                    0,
                    format!(
                        "Applied {} preset ({}×{}, dock radius {}px).",
                        match preset {
                            LayoutPreset::Classic => "Classic",
                            LayoutPreset::FloatingDock => "Floating Dock",
                            LayoutPreset::Compact => "Compact",
                        },
                        s.columns,
                        s.rows,
                        s.dock_radius
                    ),
                ),
                Err(err) => show_status(&u, 2, err),
            }
        });
    }

    // Color studio slot selection
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_select_color_slot(move |slot| {
            let Some(u) = weak.upgrade() else { return };
            u.set_selected_color_slot(slot.clamp(0, 4));
            sync_color_preview(&u, &st.borrow());
        });
    }

    // Color channel slider updates
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_color_channel_changed(move |r, g, b| {
            let Some(u) = weak.upgrade() else { return };
            let slot = u.get_selected_color_slot();
            let rgb = [
                r.clamp(0, 255) as u8,
                g.clamp(0, 255) as u8,
                b.clamp(0, 255) as u8,
            ];
            let mut s = st.borrow_mut();
            set_slot_rgb(&mut s, slot, rgb);
            sync_color_preview(&u, &s);
            let _ = save_state_to_rc(&plasmamobilerc_path(), &s);
        });
    }

    // Theme name edited
    {
        let st = state.clone();
        ui.on_theme_name_changed(move |name| {
            st.borrow_mut().theme_name = name.to_string();
        });
    }

    // Activate saved theme toggle
    {
        let st = state.clone();
        ui.on_activate_saved_toggled(move |active| {
            let mut s = st.borrow_mut();
            s.activate_saved_theme = active;
            let _ = save_state_to_rc(&plasmamobilerc_path(), &s);
        });
    }

    // Save custom theme JSON
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_save_custom_theme(move || {
            let Some(u) = weak.upgrade() else { return };
            let mut s = st.borrow_mut();
            s.theme_name = u.get_theme_name().to_string();
            s.activate_saved_theme = u.get_activate_saved_theme();
            let rc_path = plasmamobilerc_path();
            let _ = save_state_to_rc(&rc_path, &s);
            match save_custom_theme_to(&custom_themes_dir(), &rc_path, &s) {
                Ok((slug, path)) => {
                    if s.activate_saved_theme {
                        apply_app_theme(&u);
                        show_status(
                            &u,
                            0,
                            format!("Saved and activated theme '{slug}' ({}).", path.display()),
                        );
                    } else {
                        show_status(&u, 0, format!("Saved theme '{slug}' to {}.", path.display()));
                    }
                }
                Err(err) => show_status(&u, 2, err),
            }
        });
    }

    // Preset path changed (no-op besides UI binding, kept for parity)
    ui.on_preset_path_changed(move |_| {});

    // Export preset JSON
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_export_preset(move || {
            let Some(u) = weak.upgrade() else { return };
            let raw_path = u.get_preset_path().to_string();
            let target = if raw_path.trim().is_empty() {
                default_preset_path()
            } else {
                expand_tilde(&raw_path)
            };
            match export_preset_to(&target, &st.borrow()) {
                Ok(path) => show_status(&u, 0, format!("Exported preset to {}.", path.display())),
                Err(err) => show_status(&u, 2, err),
            }
        });
    }

    // Import preset JSON
    {
        let st = state.clone();
        let applier = kwin_applier.clone();
        let weak = ui.as_weak();
        ui.on_import_preset(move || {
            let Some(u) = weak.upgrade() else { return };
            let raw_path = u.get_preset_path().to_string();
            let target = if raw_path.trim().is_empty() {
                default_preset_path()
            } else {
                expand_tilde(&raw_path)
            };
            match import_preset_from(&target) {
                Ok(loaded) => {
                    *st.borrow_mut() = loaded.clone();
                    sync_ui_from_state(&u, &loaded);
                    let _ = save_state_to_rc(&plasmamobilerc_path(), &loaded);
                    let _ = write_isolated_kwin_configs(&loaded);
                    applier.apply_async(&loaded);
                    show_status(&u, 0, format!("Imported preset from {}.", target.display()));
                }
                Err(err) => show_status(&u, 2, err),
            }
        });
    }

    // Reset all defaults
    {
        let st = state.clone();
        let applier = kwin_applier.clone();
        let weak = ui.as_weak();
        ui.on_reset_defaults(move || {
            let Some(u) = weak.upgrade() else { return };
            let defaults = EditorState::default();
            *st.borrow_mut() = defaults.clone();
            sync_ui_from_state(&u, &defaults);
            let _ = save_state_to_rc(&plasmamobilerc_path(), &defaults);
            let _ = write_isolated_kwin_configs(&defaults);
            applier.apply_async(&defaults);
            show_status(&u, 0, "Reset all effects, layout, and colors to defaults.");
        });
    }

    // Dismiss inline status banner
    {
        let weak = ui.as_weak();
        ui.on_dismiss_status(move || {
            if let Some(u) = weak.upgrade() {
                u.set_status_message(SharedString::default());
            }
        });
    }

    // Embedded VirtualKeyboard routing
    {
        let st = state.clone();
        let weak = ui.as_weak();
        ui.on_kb_key_pressed(move |key| {
            let Some(u) = weak.upgrade() else { return };
            let target = u.get_focused_input();
            if target == 1 {
                let mut val = u.get_preset_path().to_string();
                let enter = apply_virtual_key(&mut val, key.as_str(), false);
                u.set_preset_path(SharedString::from(&val));
                if enter {
                    u.set_keyboard_open(false);
                }
            } else {
                let mut val = u.get_theme_name().to_string();
                let enter = apply_virtual_key(&mut val, key.as_str(), false);
                u.set_theme_name(SharedString::from(&val));
                st.borrow_mut().theme_name = val;
                if enter {
                    u.set_keyboard_open(false);
                }
            }
        });
    }

    // Debug tab override for headless snapshot testing
    let snapshot_tag = match std::env::var("RUSTMA_EDITOR_DEBUG_TAB")
        .ok()
        .as_deref()
        .map(str::trim)
    {
        Some("effects") => {
            ui.set_active_tab(0);
            "editor-effects"
        }
        Some("layout") => {
            ui.set_active_tab(1);
            "editor-layout"
        }
        Some("colors") => {
            ui.set_active_tab(2);
            "editor-colors"
        }
        _ => "editor",
    };

    snapshot::arm(&ui, snapshot_tag);
    ui.run()
}
