// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Plasma Settings for the Rust Plasma Mobile shell.
//!
//! A standalone program (not part of the shell): it shows the same category tree as
//! KDE's Plasma Settings, opens the KCMs through `kcmshell6`, and has a native page
//! for the settings of the Rust shell.

mod backends;
mod cbor;
mod config;
mod desktopfile;
mod icontheme;
mod model;
mod native;
mod pages_wiring;
mod plugins;
mod snapshot;
mod svgicon;
mod sysinfo;
mod theme;
mod themes;

use model::{Kind, Model};
use slint::{ComponentHandle, Image, Model as _, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::HashMap;
use std::process::{Command, Stdio};
use std::rc::Rc;

slint::include_modules!();

const HELP: &str = "Usage: plasma-settings [options]

  -l, --list                 list available settings modules and exit
  -x, --formfactor <name>    handset (default), tablet, desktop, mediacenter or all
  -m, --module <id>          open this KCM (e.g. kcm_kscreen) and exit
      --open <id>            start inside a category or page (e.g. network, native:shell)
      --import <path>        install a colour scheme / icon theme / theme package (file, folder, zip, tar)
      --width <px>           initial window width (720 and up shows the sidebar layout)
  -f, --fullscreen           start fullscreen
      --self-test            build the module tree and exit
  -h, --help                 this text

The default form factor can be set with FormFactor= in the [Settings] group of
~/.config/plasmamobilerc.
";

fn launch_module(id: &str) {
    let tool = ["kcmshell6", "systemsettings"]
        .into_iter()
        .find(|t| which(t))
        .unwrap_or("kcmshell6");
    if let Err(error) = Command::new(tool)
        .arg(id)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        eprintln!("Could not start {tool} {id}: {error}");
    }
}

fn which(tool: &str) -> bool {
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|dir| dir.join(tool).is_file()))
        .unwrap_or(false)
}

struct IconCache {
    dark: bool,
    themes: Vec<String>,
    images: HashMap<String, Image>,
}

impl IconCache {
    fn new(dark: bool) -> Self {
        Self {
            dark,
            themes: icontheme::theme_chain(dark),
            images: HashMap::new(),
        }
    }

    fn set_dark(&mut self, dark: bool) -> bool {
        if self.dark == dark {
            return false;
        }
        self.dark = dark;
        self.themes = icontheme::theme_chain(dark);
        self.images.clear();
        true
    }

    fn get(&mut self, name: &str) -> Image {
        if name.is_empty() {
            return Image::default();
        }
        if let Some(image) = self.images.get(name) {
            return image.clone();
        }
        let contexts = ["preferences", "categories", "apps", "devices", "actions", "status", "places"];
        let image = icontheme::find(name, &contexts, 48, &self.themes)
            .and_then(|path| {
                svgicon::png_for(&path, 24)
                    .and_then(|png| Image::load_from_path(&png).ok())
                    .or_else(|| Image::load_from_path(&path).ok())
            })
            .unwrap_or_default();
        self.images.insert(name.to_owned(), image.clone());
        image
    }
}

struct State {
    model: Model,
    /// Categories entered so far (empty = top level).
    path: Vec<usize>,
    query: String,
    icons: IconCache,
}

impl State {
    fn current(&self) -> usize {
        self.path.last().copied().unwrap_or(self.model.top)
    }

    fn title(&self) -> String {
        if !self.query.trim().is_empty() {
            return "Search".into();
        }
        match self.path.last() {
            Some(&idx) => self.model.nodes[idx].name.clone(),
            None => "Settings".into(),
        }
    }

    fn rows(&mut self) -> Vec<Row> {
        let query = self.query.trim().to_lowercase();
        let mut out = Vec::new();
        let searching = !query.is_empty();
        let list: Vec<usize> = if searching {
            let mut all = Vec::new();
            self.model.leaves(self.model.top, &mut all);
            all.into_iter().filter(|&i| self.model.matches(i, &query)).collect()
        } else {
            self.model.nodes[self.current()].children.clone()
        };
        let mut last_section = String::new();
        for idx in list {
            if searching {
                // Group results under their top-level category, like the original.
                let section = self
                    .model
                    .category_path_of(idx)
                    .first()
                    .map(|&c| self.model.nodes[c].name.clone())
                    .unwrap_or_default();
                if section != last_section {
                    last_section = section.clone();
                    if !section.is_empty() {
                        out.push(Row { kind: 0, title: section.into(), subtitle: "".into(), icon: Image::default(), id: "".into() });
                    }
                }
            }
            let node = &self.model.nodes[idx];
            let icon = self.icons.get(&node.icon);
            out.push(Row {
                kind: match node.kind {
                    Kind::Category => 1,
                    Kind::Module => 2,
                    Kind::Native => 3,
                },
                title: node.name.clone().into(),
                // the original shows titles only; keep descriptions for the native page entry
                subtitle: if node.kind == Kind::Native { node.description.clone().into() } else { "".into() },
                icon,
                id: node.id.clone().into(),
            });
        }
        out
    }
}

/// Shows the current state. `dir` != 0 slides: 1 = deeper (from the right), -1 = back.
fn refresh(window: &Main, state: &RefCell<State>, rows: &VecModel<Row>, prev: &VecModel<Row>, dir: i32) {
    let mut state = state.borrow_mut();
    if dir != 0 {
        prev.set_vec(rows.iter().collect::<Vec<_>>());
        window.set_prev_title(window.get_title_text());
        window.set_prev_is_root(window.get_is_root());
    }
    rows.set_vec(state.rows());
    window.set_title_text(state.title().into());
    window.set_is_root(state.path.is_empty());
    if dir != 0 {
        window.invoke_slide_list(dir);
    }
}

/// Opens a detail page (1 = Shell & display, 2 = About, 3 = About KDE) or closes it (0).
fn show_detail(window: &Main, kind: i32) {
    if window.get_detail() == kind {
        return;
    }
    window.set_prev_detail(window.get_detail());
    window.set_detail(kind);
    window.invoke_slide_detail();
}

fn load_native_page(window: &Main) {
    let settings = window.global::<Settings>();
    settings.set_homescreen(native::HOMESCREEN.current() as i32);
    settings.set_status_height(native::STATUS_HEIGHT.current() as i32);
    settings.set_q_statusbar(native::Q_STATUSBAR.current() as i32);
    settings.set_q_shade(native::Q_SHADE.current() as i32);
    settings.set_q_apps(native::Q_APPS.current() as i32);
    settings.set_q_recents(native::Q_RECENTS.current() as i32);
    settings.set_softness(native::SOFTNESS.current() as i32);
    settings.set_low_memory(native::LOW_MEMORY.current() as i32);
    settings.set_zygote(native::ZYGOTE_ENABLED.current() as i32);
    settings.set_zygote_status(native::preloader_status_text().into());
    settings.set_renderer(native::RENDERER.current() as i32);
    settings.set_wallpaper_size(native::WALLPAPER_SIZE.current() as i32);
    settings.set_guard(native::guard_enabled());
    settings.set_version(format!("Version {}", env!("CARGO_PKG_VERSION")).into());
    pages_wiring::load_about_system_page(window);
}

pub fn run_with_args(args: &[String]) -> i32 {
    match run_inner(args) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("plasma-settings: {err}");
            1
        }
    }
}

fn run_inner(args: &[String]) -> Result<i32, Box<dyn std::error::Error>> {
    snapshot::install_headless_if_requested();
    let mut list = false;
    let mut fullscreen = false;
    let mut self_test = false;
    let mut module: Option<String> = None;
    let mut open_page: Option<String> = None;
    let mut width: Option<f32> = None;
    let mut import_path: Option<String> = None;
    let mut form_factor = config::read_value("Settings", "FormFactor").unwrap_or_else(|| "handset".into());
    let mut iter = args.iter().skip(1);
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-l" | "--list" => list = true,
            "-f" | "--fullscreen" => fullscreen = true,
            "--self-test" => self_test = true,
            "--dump-plugins" => {
                for p in plugins::find_plugins() {
                    println!(
                        "{} | {} | parent={:?} v2={:?} weight={} ff={:?} icon={}",
                        p.id, p.name, p.parent_category, p.parent_category_v2, p.weight, p.form_factors, p.icon
                    );
                }
                return Ok(0);
            }
            "-x" | "--formfactor" => form_factor = iter.next().cloned().unwrap_or(form_factor),
            "-m" | "--module" => module = iter.next().cloned(),
            "--open" => open_page = iter.next().cloned(),
            "--import" => import_path = iter.next().cloned(),
            "--width" => width = iter.next().and_then(|w| w.parse().ok()),
            "-h" | "--help" => {
                print!("{HELP}");
                return Ok(0);
            }
            other => {
                eprintln!("Unknown option {other}\n\n{HELP}");
                return Ok(2);
            }
        }
    }

    if let Some(path) = import_path {
        match themes::import(std::path::Path::new(&path)) {
            Ok(notes) => println!("Imported: {}", notes.join(", ")),
            Err(error) => {
                eprintln!("Import failed: {error}");
                return Ok(1);
            }
        }
        return Ok(0);
    }

    if let Some(id) = module {
        if pages_wiring::module_id_to_detail(&id).is_some() {
            open_page = Some(id);
        } else {
            launch_module(&id);
            return Ok(0);
        }
    }

    let model = model::build(&form_factor, native::nodes());

    if list {
        let mut all = Vec::new();
        model.leaves(model.top, &mut all);
        let width = all.iter().map(|&i| model.nodes[i].id.len()).max().unwrap_or(0);
        for i in all {
            let n = &model.nodes[i];
            println!("{:<width$} .. {}", n.id, n.description, width = width);
        }
        return Ok(0);
    }
    if self_test {
        println!("{} KCM plugins for '{form_factor}', {} nodes", model.plugin_count, model.nodes.len());
        return Ok(0);
    }

    let window = Main::new()?;
    window.window().set_fullscreen(fullscreen);
    if let Some(width) = width {
        window.window().set_size(slint::LogicalSize::new(width, 760.0));
    }
    let active_theme = theme::apply(&window);
    window.global::<Settings>().set_show_all(form_factor == "all");
    load_native_page(&window);

    let state = Rc::new(RefCell::new(State {
        model,
        path: Vec::new(),
        query: String::new(),
        icons: IconCache::new(!active_theme.is_light),
    }));
    let rows: Rc<VecModel<Row>> = Rc::new(VecModel::default());
    let prev: Rc<VecModel<Row>> = Rc::new(VecModel::default());
    window.set_rows(ModelRc::from(rows.clone()));
    window.set_prev_rows(ModelRc::from(prev.clone()));
    refresh(&window, &state, &rows, &prev, 0);

    let on_theme_switched: Rc<dyn Fn(&Main, bool)> = {
        let (state, rows, prev) = (state.clone(), rows.clone(), prev.clone());
        Rc::new(move |win: &Main, is_light: bool| {
            let changed = state.borrow_mut().icons.set_dark(!is_light);
            if changed {
                refresh(win, &state, &rows, &prev, 0);
            }
        })
    };
    let _clock_timer = pages_wiring::wire_all(&window, on_theme_switched);
    theme::watch(&window);

    {
        let (state, rows, prev, weak) = (state.clone(), rows.clone(), prev.clone(), window.as_weak());
        window.on_open(move |id| {
            let Some(window) = weak.upgrade() else { return };
            let id = id.to_string();
            if let Some(kind) = pages_wiring::module_id_to_detail(&id) {
                pages_wiring::load_detail_page(&window, kind);
                show_detail(&window, kind);
                return;
            }
            let target = {
                let s = state.borrow();
                s.model
                    .find_by_id(&id)
                    .map(|i| (s.model.nodes[i].kind, i))
                    .or_else(|| s.model.find_category(&id).map(|i| (Kind::Category, i)))
            };
            match target {
                Some((Kind::Category, idx)) => {
                    {
                        let mut s = state.borrow_mut();
                        // opening a category from search results starts from the top
                        s.query.clear();
                        window.set_search_text(SharedString::new());
                        s.path.push(idx);
                    }
                    refresh(&window, &state, &rows, &prev, 1);
                }
                Some((Kind::Native, _)) => {
                    show_detail(&window, 1);
                }
                Some((Kind::Module, _)) => {
                    launch_module(&id);
                }
                None => {}
            }
        });
    }
    {
        let (state, rows, prev, weak) = (state.clone(), rows.clone(), prev.clone(), window.as_weak());
        window.on_back(move || {
            let Some(window) = weak.upgrade() else { return };
            state.borrow_mut().path.pop();
            refresh(&window, &state, &rows, &prev, -1);
        });
    }
    {
        let (state, rows, prev, weak) = (state.clone(), rows.clone(), prev.clone(), window.as_weak());
        window.on_search_changed(move |text| {
            let Some(window) = weak.upgrade() else { return };
            state.borrow_mut().query = text.to_string();
            refresh(&window, &state, &rows, &prev, 0);
        });
    }
    {
        let weak = window.as_weak();
        window.on_open_detail(move |kind| {
            if let Some(window) = weak.upgrade() {
                show_detail(&window, kind);
            }
        });
    }
    {
        let weak = window.as_weak();
        window.on_close_detail(move || {
            if let Some(window) = weak.upgrade() {
                show_detail(&window, 0);
            }
        });
    }
    {
        // "Show Modules for All Platforms"
        let (state, rows, prev, weak) = (state.clone(), rows.clone(), prev.clone(), window.as_weak());
        let default_factor = form_factor.clone();
        window.global::<Settings>().on_show_all_changed(move |all| {
            let Some(window) = weak.upgrade() else { return };
            let factor = if all { "all" } else { default_factor.as_str() };
            {
                let mut s = state.borrow_mut();
                s.model = model::build(factor, native::nodes());
                s.path.clear();
            }
            refresh(&window, &state, &rows, &prev, 0);
        });
    }
    {
        let weak = window.as_weak();
        window.global::<Settings>().on_choice(move |key, index| {
            if let (Some(choice), true) = (native::choice_for(key.as_str()), index >= 0) {
                if key.as_str() == "zygote" {
                    let _ = native::set_zygote_enabled(index != 0);
                    let status = native::preloader_status_text();
                    if let Some(w) = weak.upgrade() {
                        w.global::<Settings>().set_zygote_status(status.into());
                    }
                } else {
                    choice.store(index as usize);
                }
            }
        });
    }
    window.global::<Settings>().on_guard_changed(native::set_guard);

    if let Some(id) = open_page {
        let weak = window.as_weak();
        let show_vkb = std::env::var_os("PLASMA_SETTINGS_DEBUG_VKB").is_some();
        slint::Timer::single_shot(std::time::Duration::from_millis(200), move || {
            if let Some(window) = weak.upgrade() {
                if let Ok(kind) = id.parse::<i32>() {
                    pages_wiring::load_detail_page(&window, kind);
                    show_detail(&window, kind);
                } else {
                    window.invoke_open(id.clone().into());
                }
                if show_vkb {
                    window.global::<NativeSettings>().set_vkb_open(true);
                }
            }
        });
    } else if std::env::var_os("PLASMA_SETTINGS_DEBUG_VKB").is_some() {
        let weak = window.as_weak();
        slint::Timer::single_shot(std::time::Duration::from_millis(200), move || {
            if let Some(window) = weak.upgrade() {
                window.global::<NativeSettings>().set_vkb_open(true);
            }
        });
    }

    snapshot::arm(&window, "plasma-settings");
    window.run()?;
    Ok(0)
}
