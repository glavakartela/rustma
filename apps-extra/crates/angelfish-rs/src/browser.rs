// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! GTK3 + WebKit2GTK 4.1 smartphone-first multi-tab browser UI for RustFish.

use crate::adblock;
use crate::ffi::*;
use crate::storage::{
    extract_host_or_url, render_error_page, render_home_page, resolve_input_to_url, BrowserStorage,
    SearchEngine, HOME_URL, MAX_ZOOM, MIN_ZOOM,
};
use libc::{c_char, c_int};
use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::ptr;
use std::rc::Rc;
use std::time::{Duration, Instant};

const MOBILE_BREAKPOINT_PX: gint = 700;
const FIND_OPTIONS: guint32 =
    WEBKIT_FIND_OPTIONS_CASE_INSENSITIVE | WEBKIT_FIND_OPTIONS_WRAP_AROUND;
const MAX_FIND_MATCHES: guint = 1000;
const DOWNLOAD_UI_THROTTLE: Duration = Duration::from_millis(120);

const BREEZE_DARK_CSS: &str = r#"
window, dialog, popover, stack, viewport, scrolledwindow, .background {
    background-color: #14171c;
    background-image: none;
    color: #eef1f5;
    font-family: "Noto Sans", sans-serif;
}

scrolledwindow, viewport, flowbox, flowboxchild, flowboxchild:hover, flowboxchild:selected, flowboxchild:focus {
    background-color: transparent;
    background-image: none;
    border: none;
    outline: none;
    box-shadow: none;
}

button, button:hover, button:active, button:focus, button:checked {
    background-image: none;
    box-shadow: none;
    text-shadow: none;
    outline: none;
}

#nav-bar, .page-header {
    background-color: #1d2128;
    background-image: none;
    border-top: 1px solid #2c333e;
    border-bottom: 1px solid #2c333e;
    padding: 5px 6px;
}

#nav-bar.private-mode {
    background-color: #261b30;
    border-top-color: #6c3483;
    border-bottom-color: #6c3483;
}

#url-entry, .search-entry {
    background-color: #14171c;
    background-image: none;
    color: #eef1f5;
    border: 1px solid #353d49;
    border-radius: 11px;
    padding: 6px 12px;
    min-height: 28px;
    font-size: 14px;
    caret-color: #3daee9;
}

#url-entry:focus, .search-entry:focus {
    background-color: #14171c;
    border-color: #3daee9;
    box-shadow: 0 0 0 1px #3daee9;
}

#url-entry.private-mode {
    background-color: #1a1222;
    border-color: #8e44ad;
}

#url-entry.private-mode:focus {
    background-color: #1a1222;
    border-color: #af7ac5;
    box-shadow: 0 0 0 1px #af7ac5;
}

button.nav-btn {
    background-color: transparent;
    color: #eef1f5;
    border: 1px solid transparent;
    border-radius: 10px;
    min-width: 38px;
    min-height: 38px;
    padding: 0 6px;
}

button.nav-btn:hover, button.nav-btn:focus {
    background-color: #2b313c;
    color: #eef1f5;
}

button.nav-btn:active {
    background-color: #3daee9;
    color: #ffffff;
}

button.nav-btn:disabled {
    background-color: transparent;
    color: #eef1f5;
    opacity: 0.36;
}

button.quick-action-btn {
    background-color: #14171c;
    color: #eef1f5;
    border: 1px solid #2c333e;
    border-radius: 10px;
    min-width: 44px;
    min-height: 42px;
    padding: 0 6px;
}

button.quick-action-btn:hover, button.quick-action-btn:focus {
    background-color: #2b313c;
    color: #eef1f5;
}

button.quick-action-btn.bookmarked {
    border-color: #3daee9;
    color: #3daee9;
}

button.quick-action-btn:disabled {
    opacity: 0.36;
}

button.tabs-btn {
    background-color: #252b34;
    color: #eef1f5;
    border: 2px solid #93a0b0;
    border-radius: 9px;
    min-width: 34px;
    min-height: 34px;
    padding: 0 6px;
    font-size: 13px;
    font-weight: 700;
}

button.tabs-btn:hover, button.tabs-btn:focus {
    background-color: #2b313c;
    border-color: #3daee9;
    color: #3daee9;
}

button.tabs-btn.private-mode {
    border-color: #af7ac5;
    color: #d7bde2;
}

progressbar#load-progress {
    min-height: 3px;
}

progressbar#load-progress trough {
    background-color: #14171c;
    border: none;
    border-radius: 0;
    min-height: 3px;
}

progressbar#load-progress progress {
    background-color: #3daee9;
    border: none;
    border-radius: 0;
    min-height: 3px;
}

popover {
    background-color: #1d2128;
    border: 1px solid #353d49;
    border-radius: 14px;
    padding: 10px;
}

button.menu-item-btn, button.drawer-open-btn {
    background-color: transparent;
    color: #eef1f5;
    border: none;
    border-radius: 10px;
    padding: 9px 10px;
    min-height: 42px;
    font-size: 14px;
}

button.menu-item-btn:hover, button.menu-item-btn:focus,
button.drawer-open-btn:hover, button.drawer-open-btn:focus {
    background-color: #2b313c;
    color: #eef1f5;
}

button.menu-item-btn:active, button.drawer-open-btn:active {
    background-color: #343c49;
    color: #ffffff;
}

button.accent-btn {
    background-color: #3daee9;
    color: #ffffff;
    border: none;
    border-radius: 10px;
    padding: 8px 12px;
    min-height: 40px;
    font-size: 13.5px;
    font-weight: 600;
}

button.accent-btn:hover, button.accent-btn:focus {
    background-color: #4db8f0;
    color: #ffffff;
}

button.private-btn {
    background-color: #7d3c98;
    color: #ffffff;
    border: none;
    border-radius: 10px;
    padding: 8px 12px;
    min-height: 40px;
    font-size: 13.5px;
    font-weight: 600;
}

button.private-btn:hover, button.private-btn:focus {
    background-color: #8e44ad;
    color: #ffffff;
}

button.danger-btn {
    background-color: #382024;
    color: #f1948a;
    border: 1px solid #6e2c2f;
    border-radius: 10px;
    padding: 8px 12px;
    min-height: 40px;
    font-size: 13.5px;
    font-weight: 600;
}

button.danger-btn:hover, button.danger-btn:focus {
    background-color: #4d292f;
    color: #f5b7b1;
}

.tab-card {
    background-color: #1d2128;
    border: 1px solid #2c333e;
    border-radius: 14px;
    padding: 0;
}

.tab-card-active {
    background-color: #1d2128;
    border: 2px solid #3daee9;
    border-radius: 14px;
    padding: 0;
}

.tab-card-private {
    background-color: #24192e;
    border: 2px solid #8e44ad;
    border-radius: 14px;
    padding: 0;
}

.tab-card-header {
    background-color: #232831;
    border-top-left-radius: 12px;
    border-top-right-radius: 12px;
    border-bottom: 1px solid #2c333e;
    padding: 4px 4px 4px 10px;
}

.tab-card-private .tab-card-header {
    background-color: #2d1e3b;
    border-bottom-color: #5b2c6f;
}

button.tab-preview-btn {
    background-color: #14171c;
    color: #eef1f5;
    border: none;
    border-bottom-left-radius: 12px;
    border-bottom-right-radius: 12px;
    padding: 0;
    min-height: 170px;
}

button.tab-preview-btn:hover, button.tab-preview-btn:focus {
    background-color: #1c222b;
    color: #eef1f5;
}

button.tab-preview-btn:active {
    background-color: #242c38;
}

button.tab-close-btn {
    background-color: transparent;
    color: #93a0b0;
    border: none;
    border-radius: 8px;
    min-width: 30px;
    min-height: 30px;
    padding: 0;
}

button.tab-close-btn:hover, button.tab-close-btn:focus {
    background-color: #363d4a;
    color: #ffffff;
}

.drawer-row {
    background-color: #1d2128;
    border: 1px solid #2c333e;
    border-radius: 12px;
    padding: 6px;
}

.row-title {
    color: #eef1f5;
    font-size: 13.5px;
    font-weight: 600;
}

.muted-label {
    color: #93a0b0;
    font-size: 11.5px;
}

.section-title {
    color: #eef1f5;
    font-size: 16px;
    font-weight: 700;
}

checkbutton, checkbutton:hover, checkbutton:focus {
    background-color: transparent;
    color: #eef1f5;
    padding: 8px 8px;
    min-height: 40px;
    font-size: 14px;
    border-radius: 8px;
}

checkbutton:hover {
    background-color: #2b313c;
}

combobox button, combobox button:hover, combobox button:focus {
    background-color: #14171c;
    color: #eef1f5;
    border: 1px solid #353d49;
    border-radius: 9px;
    padding: 4px 10px;
    min-height: 36px;
}

combobox button:hover {
    background-color: #252b34;
}

menu, .menu {
    background-color: #1d2128;
    border: 1px solid #353d49;
    color: #eef1f5;
}

menuitem {
    background-color: #1d2128;
    color: #eef1f5;
    padding: 8px 12px;
}

menuitem:hover {
    background-color: #2b313c;
    color: #ffffff;
}

scrollbar, scrollbar trough {
    background-color: transparent;
    border: none;
}

scrollbar slider {
    background-color: #3b4452;
    border-radius: 4px;
    min-width: 5px;
    min-height: 24px;
}

separator {
    background-color: #2c333e;
    min-height: 1px;
}

#find-bar {
    background-color: #1d2128;
    background-image: none;
    border-top: 1px solid #2c333e;
    border-bottom: 1px solid #2c333e;
    padding: 5px 6px;
}

button.find-btn {
    background-color: transparent;
    color: #eef1f5;
    border: 1px solid transparent;
    border-radius: 8px;
    min-width: 30px;
    min-height: 30px;
    padding: 0 4px;
}

button.find-btn:hover, button.find-btn:focus {
    background-color: #2b313c;
    color: #eef1f5;
}

button.find-btn:active {
    background-color: #3daee9;
    color: #ffffff;
}

.find-status {
    color: #93a0b0;
    font-size: 11.5px;
    padding: 0 4px;
}

.find-no-match {
    color: #f1948a;
}

.download-card {
    background-color: #1d2128;
    border: 1px solid #2c333e;
    border-radius: 12px;
    padding: 10px 10px;
}

progressbar.download-progress {
    min-height: 5px;
}

progressbar.download-progress trough {
    background-color: #14171c;
    border: none;
    border-radius: 3px;
    min-height: 5px;
}

progressbar.download-progress progress {
    background-color: #3daee9;
    border: none;
    border-radius: 3px;
    min-height: 5px;
}
"#;

const TAB_THUMB_W: gint = 172;
const TAB_THUMB_H: gint = 200;

struct Tab {
    id: u64,
    web_view: *mut GtkWidget,
    ucm: *mut WebKitUserContentManager,
    snapshot: *mut GdkPixbuf,
    title: String,
    url: String,
    progress: f64,
    is_loading: bool,
    is_private: bool,
    is_home: bool,
    loading_home_html: bool,
    zoom_level: f64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum DownloadStatus {
    Active,
    Finished,
    Failed(String),
    Cancelled,
}

struct DownloadItem {
    id: u64,
    download: *mut WebKitDownload,
    filename: String,
    dest_path: PathBuf,
    url: String,
    progress: f64,
    received_bytes: u64,
    status: DownloadStatus,
}

struct BrowserState {
    storage: BrowserStorage,
    normal_context: *mut WebKitWebContext,
    private_context: *mut WebKitWebContext,
    data_manager: *mut WebKitWebsiteDataManager,

    window: *mut GtkWidget,
    main_stack: *mut GtkWidget,
    root_vbox: *mut GtkWidget,
    web_stack: *mut GtkWidget,
    find_bar: *mut GtkWidget,
    find_entry: *mut GtkWidget,
    find_status_lbl: *mut GtkWidget,
    progress_bar: *mut GtkWidget,
    nav_bar: *mut GtkWidget,

    back_btn: *mut GtkWidget,
    forward_btn: *mut GtkWidget,
    reload_btn: *mut GtkWidget,
    reload_icon: *mut GtkWidget,
    url_entry: *mut GtkWidget,
    tabs_btn: *mut GtkWidget,

    tabs_title_lbl: *mut GtkWidget,
    tabs_list_box: *mut GtkWidget,

    drawer_title_lbl: *mut GtkWidget,
    drawer_clear_btn: *mut GtkWidget,
    drawer_search_entry: *mut GtkWidget,
    drawer_list_box: *mut GtkWidget,
    drawer_is_history: bool,

    downloads_title_lbl: *mut GtkWidget,
    downloads_clear_btn: *mut GtkWidget,
    downloads_list_box: *mut GtkWidget,

    menu_popover: *mut GtkWidget,
    menu_box: *mut GtkWidget,

    tabs: Vec<Tab>,
    downloads: Vec<DownloadItem>,
    active_tab_id: u64,
    next_tab_id: u64,
    next_download_id: u64,
    last_downloads_ui_refresh: Option<Instant>,
    is_bottom_bar: bool,
    window_width: gint,
    updating_ui: bool,
}

type SharedState = Rc<RefCell<BrowserState>>;

struct TabCallbackCtx {
    state: SharedState,
    tab_id: u64,
}

struct DownloadCallbackCtx {
    state: SharedState,
    download_id: u64,
}

struct DownloadPathCtx {
    path: PathBuf,
}

struct DrawerItemCtx {
    state: SharedState,
    url: String,
}

struct IdleHomeCtx {
    state: SharedState,
    tab_id: u64,
}

fn find_rustfish_icon_path() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(home) = std::env::var("HOME") {
        let h = PathBuf::from(home);
        candidates.push(h.join(".local/share/icons/hicolor/256x256/apps/org.rustma.angelfish.png"));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("../../assets/icons/org.rustma.angelfish.png"));
        }
    }
    candidates.push(PathBuf::from(
        "/usr/share/icons/hicolor/256x256/apps/org.rustma.angelfish.png",
    ));
    candidates.into_iter().find(|p| p.is_file())
}

/// Launches the RustFish GTK3/WebKit2GTK browser window and enters the GTK main loop.
pub fn run_browser(initial_url: Option<String>) {
    unsafe {
        let mut argc: c_int = 0;
        let mut argv: *mut *mut c_char = ptr::null_mut();
        gtk_init(&mut argc, &mut argv);

        // Force GTK3 dark theme preference so Breeze/Adwaita light never bleeds into hovers or popups
        let gtk_settings = gtk_settings_get_default();
        if !gtk_settings.is_null() {
            let prop = to_cstring("gtk-application-prefer-dark-theme");
            g_object_set(gtk_settings as gpointer, prop.as_ptr(), G_TRUE, null_c_str());
        }

        apply_breeze_css();

        let storage = BrowserStorage::open_default();
        let webkit_data_dir = storage.data_dir().join("webkit-data");
        let webkit_cache_dir = BrowserStorage::default_cache_dir();
        let _ = fs::create_dir_all(&webkit_data_dir);
        let _ = fs::create_dir_all(&webkit_cache_dir);

        let opt_data = to_cstring("base-data-directory");
        let opt_cache = to_cstring("base-cache-directory");
        let val_data = to_cstring(&webkit_data_dir.to_string_lossy());
        let val_cache = to_cstring(&webkit_cache_dir.to_string_lossy());

        let data_manager = webkit_website_data_manager_new(
            opt_data.as_ptr(),
            val_data.as_ptr(),
            opt_cache.as_ptr(),
            val_cache.as_ptr(),
            null_c_str(),
        );
        if !data_manager.is_null() {
            webkit_website_data_manager_set_itp_enabled(data_manager, G_TRUE);
        }

        let normal_context = webkit_web_context_new_with_website_data_manager(data_manager);
        webkit_web_context_set_cache_model(normal_context, WEBKIT_CACHE_MODEL_WEB_BROWSER);
        let private_context = webkit_web_context_new_ephemeral();

        // Main window sized cleanly for smartphones, shrinks smoothly to 320px width
        let window = gtk_window_new(GTK_WINDOW_TOPLEVEL);
        gtk_window_set_title(window as *mut GtkWindow, to_cstring("RustFish").as_ptr());
        gtk_window_set_icon_name(
            window as *mut GtkWindow,
            to_cstring("org.rustma.angelfish").as_ptr(),
        );
        if let Some(icon_path) = find_rustfish_icon_path() {
            let mut err: *mut GError = ptr::null_mut();
            gtk_window_set_icon_from_file(
                window as *mut GtkWindow,
                to_cstring(&icon_path.to_string_lossy()).as_ptr(),
                &mut err,
            );
            if !err.is_null() {
                g_error_free(err);
            }
        }
        gtk_window_set_default_size(window as *mut GtkWindow, 390, 780);
        gtk_widget_set_size_request(window, 320, 480);

        // Top-level stack: "browser", "tabs", "drawer" (in-window pages, no clipped desktop dialogs)
        let main_stack = gtk_stack_new();
        gtk_stack_set_transition_type(
            main_stack as *mut GtkStack,
            GTK_STACK_TRANSITION_TYPE_CROSSFADE,
        );
        gtk_container_add(window as *mut GtkContainer, main_stack);

        // ---- Page 1: Browser view ----
        let root_vbox = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);

        let web_stack = gtk_stack_new();
        gtk_stack_set_transition_type(web_stack as *mut GtkStack, GTK_STACK_TRANSITION_TYPE_NONE);
        gtk_widget_set_hexpand(web_stack, G_TRUE);
        gtk_widget_set_vexpand(web_stack, G_TRUE);

        let progress_bar = gtk_progress_bar_new();
        gtk_widget_set_name(progress_bar, to_cstring("load-progress").as_ptr());
        gtk_widget_set_hexpand(progress_bar, G_TRUE);

        // Compact Find-in-Page bar (hidden by default; smartphone-friendly down to 320px)
        let find_bar = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 4);
        gtk_widget_set_name(find_bar, to_cstring("find-bar").as_ptr());

        let find_entry = gtk_entry_new();
        add_css_class(find_entry, "search-entry");
        gtk_entry_set_placeholder_text(
            find_entry as *mut GtkEntry,
            to_cstring("Find in page").as_ptr(),
        );
        gtk_entry_set_width_chars(find_entry as *mut GtkEntry, 6);
        gtk_widget_set_hexpand(find_entry, G_TRUE);

        let find_status_lbl = gtk_label_new(to_cstring("").as_ptr());
        add_css_class(find_status_lbl, "find-status");

        let (find_prev_btn, _) =
            make_icon_button("go-up-symbolic", "Previous match (Shift+Enter)", 16);
        remove_css_class(find_prev_btn, "nav-btn");
        add_css_class(find_prev_btn, "find-btn");

        let (find_next_btn, _) = make_icon_button("go-down-symbolic", "Next match (Enter)", 16);
        remove_css_class(find_next_btn, "nav-btn");
        add_css_class(find_next_btn, "find-btn");

        let (find_close_btn, _) =
            make_icon_button("window-close-symbolic", "Close Find (Escape)", 16);
        remove_css_class(find_close_btn, "nav-btn");
        add_css_class(find_close_btn, "find-btn");

        gtk_box_pack_start(find_bar as *mut GtkBox, find_entry, G_TRUE, G_TRUE, 0);
        gtk_box_pack_start(find_bar as *mut GtkBox, find_status_lbl, G_FALSE, G_FALSE, 2);
        gtk_box_pack_start(find_bar as *mut GtkBox, find_prev_btn, G_FALSE, G_FALSE, 0);
        gtk_box_pack_start(find_bar as *mut GtkBox, find_next_btn, G_FALSE, G_FALSE, 0);
        gtk_box_pack_start(find_bar as *mut GtkBox, find_close_btn, G_FALSE, G_FALSE, 0);

        let nav_bar = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 4);
        gtk_widget_set_name(nav_bar, to_cstring("nav-bar").as_ptr());

        let (back_btn, _) = make_icon_button("go-previous-symbolic", "Back (Alt+Left)", 18);
        let (forward_btn, _) = make_icon_button("go-next-symbolic", "Forward (Alt+Right)", 18);
        let (reload_btn, reload_icon) =
            make_icon_button("view-refresh-symbolic", "Reload (Ctrl+R)", 18);

        let url_entry = gtk_entry_new();
        gtk_widget_set_name(url_entry, to_cstring("url-entry").as_ptr());
        gtk_entry_set_placeholder_text(
            url_entry as *mut GtkEntry,
            to_cstring("Search or enter URL").as_ptr(),
        );
        gtk_entry_set_width_chars(url_entry as *mut GtkEntry, 6);
        gtk_entry_set_input_purpose(url_entry as *mut GtkEntry, GTK_INPUT_PURPOSE_URL);
        gtk_widget_set_hexpand(url_entry, G_TRUE);

        let tabs_btn = gtk_button_new_with_label(to_cstring("1").as_ptr());
        gtk_button_set_relief(tabs_btn as *mut GtkButton, GTK_RELIEF_NONE);
        add_css_class(tabs_btn, "tabs-btn");
        gtk_widget_set_tooltip_text(tabs_btn, to_cstring("Tabs (Ctrl+T for new tab)").as_ptr());

        let (menu_btn, _) = make_icon_button("open-menu-symbolic", "Menu", 18);

        gtk_box_pack_start(nav_bar as *mut GtkBox, back_btn, G_FALSE, G_FALSE, 0);
        gtk_box_pack_start(nav_bar as *mut GtkBox, forward_btn, G_FALSE, G_FALSE, 0);
        gtk_box_pack_start(nav_bar as *mut GtkBox, reload_btn, G_FALSE, G_FALSE, 0);
        gtk_box_pack_start(nav_bar as *mut GtkBox, url_entry, G_TRUE, G_TRUE, 2);
        gtk_box_pack_start(nav_bar as *mut GtkBox, tabs_btn, G_FALSE, G_FALSE, 0);
        gtk_box_pack_start(nav_bar as *mut GtkBox, menu_btn, G_FALSE, G_FALSE, 0);

        // Mobile-first bottom navigation bar (reorders to top automatically on >= 700px)
        gtk_box_pack_start(root_vbox as *mut GtkBox, web_stack, G_TRUE, G_TRUE, 0);
        gtk_box_pack_start(root_vbox as *mut GtkBox, find_bar, G_FALSE, G_FALSE, 0);
        gtk_box_pack_start(root_vbox as *mut GtkBox, progress_bar, G_FALSE, G_FALSE, 0);
        gtk_box_pack_start(root_vbox as *mut GtkBox, nav_bar, G_FALSE, G_FALSE, 0);

        gtk_stack_add_named(
            main_stack as *mut GtkStack,
            root_vbox,
            to_cstring("browser").as_ptr(),
        );

        // ---- Page 2: Full-window mobile-friendly Tabs Switcher ----
        let tabs_page = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
        let tabs_header = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 6);
        add_css_class(tabs_header, "page-header");
        let (tabs_back_btn, _) = make_icon_button("go-previous-symbolic", "Back to page", 18);
        let tabs_title_lbl = gtk_label_new(to_cstring("Tabs").as_ptr());
        gtk_label_set_xalign(tabs_title_lbl as *mut GtkLabel, 0.0);
        add_css_class(tabs_title_lbl, "section-title");
        gtk_widget_set_hexpand(tabs_title_lbl, G_TRUE);
        gtk_box_pack_start(tabs_header as *mut GtkBox, tabs_back_btn, G_FALSE, G_FALSE, 0);
        gtk_box_pack_start(tabs_header as *mut GtkBox, tabs_title_lbl, G_TRUE, G_TRUE, 4);

        let tabs_body = gtk_box_new(GTK_ORIENTATION_VERTICAL, 10);
        gtk_widget_set_margin_start(tabs_body, 12);
        gtk_widget_set_margin_end(tabs_body, 12);
        gtk_widget_set_margin_top(tabs_body, 12);
        gtk_widget_set_margin_bottom(tabs_body, 12);

        let tabs_actions = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
        gtk_box_set_homogeneous(tabs_actions as *mut GtkBox, G_TRUE);
        let new_tab_btn = make_labeled_icon_button("tab-new-symbolic", "New Tab", "accent-btn");
        let new_priv_btn =
            make_labeled_icon_button("security-high-symbolic", "Private", "private-btn");
        gtk_box_pack_start(tabs_actions as *mut GtkBox, new_tab_btn, G_TRUE, G_TRUE, 0);
        gtk_box_pack_start(tabs_actions as *mut GtkBox, new_priv_btn, G_TRUE, G_TRUE, 0);

        let tabs_scroll = gtk_scrolled_window_new(ptr::null_mut(), ptr::null_mut());
        gtk_scrolled_window_set_policy(
            tabs_scroll as *mut GtkScrolledWindow,
            GTK_POLICY_NEVER,
            GTK_POLICY_AUTOMATIC,
        );
        gtk_widget_set_vexpand(tabs_scroll, G_TRUE);
        let tabs_list_box = gtk_flow_box_new();
        gtk_flow_box_set_selection_mode(tabs_list_box as *mut GtkFlowBox, GTK_SELECTION_NONE);
        gtk_flow_box_set_homogeneous(tabs_list_box as *mut GtkFlowBox, G_TRUE);
        gtk_flow_box_set_min_children_per_line(tabs_list_box as *mut GtkFlowBox, 2);
        gtk_flow_box_set_max_children_per_line(tabs_list_box as *mut GtkFlowBox, 4);
        gtk_flow_box_set_column_spacing(tabs_list_box as *mut GtkFlowBox, 10);
        gtk_flow_box_set_row_spacing(tabs_list_box as *mut GtkFlowBox, 10);
        gtk_widget_set_valign(tabs_list_box, GTK_ALIGN_START);
        gtk_container_add(tabs_scroll as *mut GtkContainer, tabs_list_box);

        gtk_box_pack_start(tabs_body as *mut GtkBox, tabs_actions, G_FALSE, G_FALSE, 0);
        gtk_box_pack_start(tabs_body as *mut GtkBox, tabs_scroll, G_TRUE, G_TRUE, 0);

        gtk_box_pack_start(tabs_page as *mut GtkBox, tabs_header, G_FALSE, G_FALSE, 0);
        gtk_box_pack_start(tabs_page as *mut GtkBox, tabs_body, G_TRUE, G_TRUE, 0);

        gtk_stack_add_named(
            main_stack as *mut GtkStack,
            tabs_page,
            to_cstring("tabs").as_ptr(),
        );

        // ---- Page 3: Full-window mobile-friendly Bookmarks & History view ----
        let drawer_page = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
        let drawer_header = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 6);
        add_css_class(drawer_header, "page-header");
        let (drawer_back_btn, _) = make_icon_button("go-previous-symbolic", "Back to page", 18);
        let drawer_title_lbl = gtk_label_new(to_cstring("Bookmarks").as_ptr());
        gtk_label_set_xalign(drawer_title_lbl as *mut GtkLabel, 0.0);
        add_css_class(drawer_title_lbl, "section-title");
        gtk_widget_set_hexpand(drawer_title_lbl, G_TRUE);
        let drawer_clear_btn = make_labeled_icon_button("edit-delete-symbolic", "Clear", "danger-btn");

        gtk_box_pack_start(drawer_header as *mut GtkBox, drawer_back_btn, G_FALSE, G_FALSE, 0);
        gtk_box_pack_start(drawer_header as *mut GtkBox, drawer_title_lbl, G_TRUE, G_TRUE, 4);
        gtk_box_pack_end(drawer_header as *mut GtkBox, drawer_clear_btn, G_FALSE, G_FALSE, 0);

        let drawer_body = gtk_box_new(GTK_ORIENTATION_VERTICAL, 10);
        gtk_widget_set_margin_start(drawer_body, 12);
        gtk_widget_set_margin_end(drawer_body, 12);
        gtk_widget_set_margin_top(drawer_body, 12);
        gtk_widget_set_margin_bottom(drawer_body, 12);

        let drawer_search_entry = gtk_entry_new();
        add_css_class(drawer_search_entry, "search-entry");
        gtk_entry_set_width_chars(drawer_search_entry as *mut GtkEntry, 6);

        let drawer_scroll = gtk_scrolled_window_new(ptr::null_mut(), ptr::null_mut());
        gtk_scrolled_window_set_policy(
            drawer_scroll as *mut GtkScrolledWindow,
            GTK_POLICY_NEVER,
            GTK_POLICY_AUTOMATIC,
        );
        gtk_widget_set_vexpand(drawer_scroll, G_TRUE);
        let drawer_list_box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
        gtk_container_add(drawer_scroll as *mut GtkContainer, drawer_list_box);

        gtk_box_pack_start(
            drawer_body as *mut GtkBox,
            drawer_search_entry,
            G_FALSE,
            G_FALSE,
            0,
        );
        gtk_box_pack_start(drawer_body as *mut GtkBox, drawer_scroll, G_TRUE, G_TRUE, 0);

        gtk_box_pack_start(drawer_page as *mut GtkBox, drawer_header, G_FALSE, G_FALSE, 0);
        gtk_box_pack_start(drawer_page as *mut GtkBox, drawer_body, G_TRUE, G_TRUE, 0);

        gtk_stack_add_named(
            main_stack as *mut GtkStack,
            drawer_page,
            to_cstring("drawer").as_ptr(),
        );

        // ---- Page 4: Full-window mobile-friendly Downloads Manager ----
        let downloads_page = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
        let downloads_header = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 6);
        add_css_class(downloads_header, "page-header");
        let (downloads_back_btn, _) = make_icon_button("go-previous-symbolic", "Back to page", 18);
        let downloads_title_lbl = gtk_label_new(to_cstring("Downloads").as_ptr());
        gtk_label_set_xalign(downloads_title_lbl as *mut GtkLabel, 0.0);
        add_css_class(downloads_title_lbl, "section-title");
        gtk_widget_set_hexpand(downloads_title_lbl, G_TRUE);
        let downloads_clear_btn =
            make_labeled_icon_button("edit-delete-symbolic", "Clear", "danger-btn");

        gtk_box_pack_start(
            downloads_header as *mut GtkBox,
            downloads_back_btn,
            G_FALSE,
            G_FALSE,
            0,
        );
        gtk_box_pack_start(
            downloads_header as *mut GtkBox,
            downloads_title_lbl,
            G_TRUE,
            G_TRUE,
            4,
        );
        gtk_box_pack_end(
            downloads_header as *mut GtkBox,
            downloads_clear_btn,
            G_FALSE,
            G_FALSE,
            0,
        );

        let downloads_body = gtk_box_new(GTK_ORIENTATION_VERTICAL, 10);
        gtk_widget_set_margin_start(downloads_body, 12);
        gtk_widget_set_margin_end(downloads_body, 12);
        gtk_widget_set_margin_top(downloads_body, 12);
        gtk_widget_set_margin_bottom(downloads_body, 12);

        let downloads_scroll = gtk_scrolled_window_new(ptr::null_mut(), ptr::null_mut());
        gtk_scrolled_window_set_policy(
            downloads_scroll as *mut GtkScrolledWindow,
            GTK_POLICY_NEVER,
            GTK_POLICY_AUTOMATIC,
        );
        gtk_widget_set_vexpand(downloads_scroll, G_TRUE);
        let downloads_list_box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
        gtk_container_add(downloads_scroll as *mut GtkContainer, downloads_list_box);

        gtk_box_pack_start(
            downloads_body as *mut GtkBox,
            downloads_scroll,
            G_TRUE,
            G_TRUE,
            0,
        );
        gtk_box_pack_start(
            downloads_page as *mut GtkBox,
            downloads_header,
            G_FALSE,
            G_FALSE,
            0,
        );
        gtk_box_pack_start(
            downloads_page as *mut GtkBox,
            downloads_body,
            G_TRUE,
            G_TRUE,
            0,
        );

        gtk_stack_add_named(
            main_stack as *mut GtkStack,
            downloads_page,
            to_cstring("downloads").as_ptr(),
        );

        // Compact responsive Menu popover
        let menu_popover = gtk_popover_new(menu_btn);
        gtk_popover_set_position(menu_popover as *mut GtkPopover, GTK_POS_TOP);
        let menu_box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 4);
        gtk_widget_set_size_request(menu_box, 260, -1);
        gtk_container_add(menu_popover as *mut GtkContainer, menu_box);

        let state: SharedState = Rc::new(RefCell::new(BrowserState {
            storage,
            normal_context,
            private_context,
            data_manager,
            window,
            main_stack,
            root_vbox,
            web_stack,
            find_bar,
            find_entry,
            find_status_lbl,
            progress_bar,
            nav_bar,
            back_btn,
            forward_btn,
            reload_btn,
            reload_icon,
            url_entry,
            tabs_btn,
            tabs_title_lbl,
            tabs_list_box,
            drawer_title_lbl,
            drawer_clear_btn,
            drawer_search_entry,
            drawer_list_box,
            drawer_is_history: false,
            downloads_title_lbl,
            downloads_clear_btn,
            downloads_list_box,
            menu_popover,
            menu_box,
            tabs: Vec::new(),
            downloads: Vec::new(),
            active_tab_id: 0,
            next_tab_id: 1,
            next_download_id: 1,
            last_downloads_ui_refresh: None,
            is_bottom_bar: true,
            window_width: 390,
            updating_ui: false,
        }));

        // Download signals on both normal and private WebKit contexts
        connect_signal_owned(
            normal_context as gpointer,
            "download-started",
            Some(std::mem::transmute::<
                unsafe extern "C" fn(*mut WebKitWebContext, *mut WebKitDownload, gpointer),
                unsafe extern "C" fn(),
            >(on_download_started)),
            Rc::clone(&state),
        );
        connect_signal_owned(
            private_context as gpointer,
            "download-started",
            Some(std::mem::transmute::<
                unsafe extern "C" fn(*mut WebKitWebContext, *mut WebKitDownload, gpointer),
                unsafe extern "C" fn(),
            >(on_download_started)),
            Rc::clone(&state),
        );

        // Window signals
        connect_signal_owned(
            window as gpointer,
            "destroy",
            Some(std::mem::transmute::<
                unsafe extern "C" fn(*mut GtkWidget, gpointer),
                unsafe extern "C" fn(),
            >(on_window_destroy)),
            Rc::clone(&state),
        );
        connect_signal_owned(
            window as gpointer,
            "size-allocate",
            Some(std::mem::transmute::<
                unsafe extern "C" fn(*mut GtkWidget, *mut GtkAllocation, gpointer),
                unsafe extern "C" fn(),
            >(on_window_size_allocate)),
            Rc::clone(&state),
        );
        connect_signal_owned(
            window as gpointer,
            "key-press-event",
            Some(std::mem::transmute::<
                unsafe extern "C" fn(*mut GtkWidget, *mut GdkEventKey, gpointer) -> gboolean,
                unsafe extern "C" fn(),
            >(on_window_key_press)),
            Rc::clone(&state),
        );

        // Toolbar signals
        connect_signal_owned(
            back_btn as gpointer,
            "clicked",
            Some(std::mem::transmute::<
                unsafe extern "C" fn(*mut GtkButton, gpointer),
                unsafe extern "C" fn(),
            >(on_back_clicked)),
            Rc::clone(&state),
        );
        connect_signal_owned(
            forward_btn as gpointer,
            "clicked",
            Some(std::mem::transmute::<
                unsafe extern "C" fn(*mut GtkButton, gpointer),
                unsafe extern "C" fn(),
            >(on_forward_clicked)),
            Rc::clone(&state),
        );
        connect_signal_owned(
            reload_btn as gpointer,
            "clicked",
            Some(std::mem::transmute::<
                unsafe extern "C" fn(*mut GtkButton, gpointer),
                unsafe extern "C" fn(),
            >(on_reload_clicked)),
            Rc::clone(&state),
        );
        connect_signal_owned(
            url_entry as gpointer,
            "activate",
            Some(std::mem::transmute::<
                unsafe extern "C" fn(*mut GtkEntry, gpointer),
                unsafe extern "C" fn(),
            >(on_url_activate)),
            Rc::clone(&state),
        );
        connect_signal_owned(
            tabs_btn as gpointer,
            "clicked",
            Some(std::mem::transmute::<
                unsafe extern "C" fn(*mut GtkButton, gpointer),
                unsafe extern "C" fn(),
            >(on_tabs_clicked)),
            Rc::clone(&state),
        );
        connect_signal_owned(
            menu_btn as gpointer,
            "clicked",
            Some(std::mem::transmute::<
                unsafe extern "C" fn(*mut GtkButton, gpointer),
                unsafe extern "C" fn(),
            >(on_menu_clicked)),
            Rc::clone(&state),
        );

        // Tabs page signals
        connect_signal_owned(
            tabs_back_btn as gpointer,
            "clicked",
            Some(std::mem::transmute::<
                unsafe extern "C" fn(*mut GtkButton, gpointer),
                unsafe extern "C" fn(),
            >(on_return_to_browser)),
            Rc::clone(&state),
        );
        connect_signal_owned(
            new_tab_btn as gpointer,
            "clicked",
            Some(std::mem::transmute::<
                unsafe extern "C" fn(*mut GtkButton, gpointer),
                unsafe extern "C" fn(),
            >(on_new_tab_clicked)),
            Rc::clone(&state),
        );
        connect_signal_owned(
            new_priv_btn as gpointer,
            "clicked",
            Some(std::mem::transmute::<
                unsafe extern "C" fn(*mut GtkButton, gpointer),
                unsafe extern "C" fn(),
            >(on_new_private_tab_clicked)),
            Rc::clone(&state),
        );

        // Drawer page signals
        connect_signal_owned(
            drawer_back_btn as gpointer,
            "clicked",
            Some(std::mem::transmute::<
                unsafe extern "C" fn(*mut GtkButton, gpointer),
                unsafe extern "C" fn(),
            >(on_return_to_browser)),
            Rc::clone(&state),
        );
        connect_signal_owned(
            drawer_clear_btn as gpointer,
            "clicked",
            Some(std::mem::transmute::<
                unsafe extern "C" fn(*mut GtkButton, gpointer),
                unsafe extern "C" fn(),
            >(on_drawer_clear_history)),
            Rc::clone(&state),
        );
        connect_signal_owned(
            drawer_search_entry as gpointer,
            "changed",
            Some(std::mem::transmute::<
                unsafe extern "C" fn(*mut GtkEditable, gpointer),
                unsafe extern "C" fn(),
            >(on_drawer_search_changed)),
            Rc::clone(&state),
        );

        // Downloads page signals
        connect_signal_owned(
            downloads_back_btn as gpointer,
            "clicked",
            Some(std::mem::transmute::<
                unsafe extern "C" fn(*mut GtkButton, gpointer),
                unsafe extern "C" fn(),
            >(on_return_to_browser)),
            Rc::clone(&state),
        );
        connect_signal_owned(
            downloads_clear_btn as gpointer,
            "clicked",
            Some(std::mem::transmute::<
                unsafe extern "C" fn(*mut GtkButton, gpointer),
                unsafe extern "C" fn(),
            >(on_downloads_clear_clicked)),
            Rc::clone(&state),
        );

        // Find-in-Page bar signals
        connect_signal_owned(
            find_entry as gpointer,
            "changed",
            Some(std::mem::transmute::<
                unsafe extern "C" fn(*mut GtkEditable, gpointer),
                unsafe extern "C" fn(),
            >(on_find_entry_changed)),
            Rc::clone(&state),
        );
        connect_signal_owned(
            find_entry as gpointer,
            "activate",
            Some(std::mem::transmute::<
                unsafe extern "C" fn(*mut GtkEntry, gpointer),
                unsafe extern "C" fn(),
            >(on_find_entry_activate)),
            Rc::clone(&state),
        );
        connect_signal_owned(
            find_prev_btn as gpointer,
            "clicked",
            Some(std::mem::transmute::<
                unsafe extern "C" fn(*mut GtkButton, gpointer),
                unsafe extern "C" fn(),
            >(on_find_prev_clicked)),
            Rc::clone(&state),
        );
        connect_signal_owned(
            find_next_btn as gpointer,
            "clicked",
            Some(std::mem::transmute::<
                unsafe extern "C" fn(*mut GtkButton, gpointer),
                unsafe extern "C" fn(),
            >(on_find_next_clicked)),
            Rc::clone(&state),
        );
        connect_signal_owned(
            find_close_btn as gpointer,
            "clicked",
            Some(std::mem::transmute::<
                unsafe extern "C" fn(*mut GtkButton, gpointer),
                unsafe extern "C" fn(),
            >(on_find_close_clicked)),
            Rc::clone(&state),
        );

        // Open initial tab
        let start_url = initial_url
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| state.borrow().storage.settings.homepage.clone());
        create_tab(&state, &start_url, false, true);

        gtk_widget_show_all(window);
        gtk_widget_hide(progress_bar);
        gtk_widget_hide(find_bar);
        // Mobile layout by default: hide forward & reload from bottom bar so URL bar has room
        gtk_widget_hide(forward_btn);
        gtk_widget_hide(reload_btn);
        gtk_stack_set_visible_child_name(
            main_stack as *mut GtkStack,
            to_cstring("browser").as_ptr(),
        );

        gtk_main();

        let mut st = state.borrow_mut();
        for dl in &mut st.downloads {
            if !dl.download.is_null() {
                g_object_unref(dl.download as gpointer);
                dl.download = ptr::null_mut();
            }
        }
        for tab in &mut st.tabs {
            if !tab.snapshot.is_null() {
                g_object_unref(tab.snapshot as gpointer);
                tab.snapshot = ptr::null_mut();
            }
        }
        if !st.normal_context.is_null() {
            g_object_unref(st.normal_context as gpointer);
        }
        if !st.private_context.is_null() {
            g_object_unref(st.private_context as gpointer);
        }
        if !st.data_manager.is_null() {
            g_object_unref(st.data_manager as gpointer);
        }
    }
}

unsafe fn apply_breeze_css() {
    let provider = gtk_css_provider_new();
    let css = to_cstring(BREEZE_DARK_CSS);
    let mut err: *mut GError = ptr::null_mut();
    gtk_css_provider_load_from_data(provider, css.as_ptr(), -1, &mut err);
    if !err.is_null() {
        g_error_free(err);
    }
    let screen = gdk_screen_get_default();
    if !screen.is_null() {
        gtk_style_context_add_provider_for_screen(
            screen,
            provider as *mut GtkStyleProvider,
            GTK_STYLE_PROVIDER_PRIORITY_USER,
        );
    }
    g_object_unref(provider as gpointer);
}

unsafe fn make_icon_button(
    icon_name: &str,
    tooltip: &str,
    pixel_size: gint,
) -> (*mut GtkWidget, *mut GtkWidget) {
    let btn = gtk_button_new();
    let img = gtk_image_new_from_icon_name(to_cstring(icon_name).as_ptr(), GTK_ICON_SIZE_BUTTON);
    gtk_image_set_pixel_size(img as *mut GtkImage, pixel_size);
    gtk_button_set_image(btn as *mut GtkButton, img);
    gtk_button_set_always_show_image(btn as *mut GtkButton, G_TRUE);
    gtk_button_set_relief(btn as *mut GtkButton, GTK_RELIEF_NONE);
    gtk_widget_set_tooltip_text(btn, to_cstring(tooltip).as_ptr());
    add_css_class(btn, "nav-btn");
    (btn, img)
}

unsafe fn make_labeled_icon_button(
    icon_name: &str,
    label: &str,
    css_class: &str,
) -> *mut GtkWidget {
    let btn = gtk_button_new();
    add_css_class(btn, css_class);
    let hbox = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 6);
    gtk_widget_set_halign(hbox, GTK_ALIGN_CENTER);
    let img = gtk_image_new_from_icon_name(to_cstring(icon_name).as_ptr(), GTK_ICON_SIZE_BUTTON);
    gtk_image_set_pixel_size(img as *mut GtkImage, 16);
    let lbl = gtk_label_new(to_cstring(label).as_ptr());
    gtk_box_pack_start(hbox as *mut GtkBox, img, G_FALSE, G_FALSE, 0);
    gtk_box_pack_start(hbox as *mut GtkBox, lbl, G_FALSE, G_FALSE, 0);
    gtk_container_add(btn as *mut GtkContainer, hbox);
    btn
}

unsafe fn make_menu_row_button(icon_name: &str, label: &str) -> *mut GtkWidget {
    let btn = gtk_button_new();
    gtk_button_set_relief(btn as *mut GtkButton, GTK_RELIEF_NONE);
    add_css_class(btn, "menu-item-btn");
    let hbox = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 10);
    let img = gtk_image_new_from_icon_name(to_cstring(icon_name).as_ptr(), GTK_ICON_SIZE_MENU);
    gtk_image_set_pixel_size(img as *mut GtkImage, 18);
    let lbl = gtk_label_new(to_cstring(label).as_ptr());
    gtk_label_set_xalign(lbl as *mut GtkLabel, 0.0);
    gtk_widget_set_hexpand(lbl, G_TRUE);
    gtk_box_pack_start(hbox as *mut GtkBox, img, G_FALSE, G_FALSE, 0);
    gtk_box_pack_start(hbox as *mut GtkBox, lbl, G_TRUE, G_TRUE, 0);
    gtk_container_add(btn as *mut GtkContainer, hbox);
    btn
}

unsafe fn add_css_class(widget: *mut GtkWidget, class: &str) {
    let ctx = gtk_widget_get_style_context(widget);
    let cls = to_cstring(class);
    gtk_style_context_add_class(ctx, cls.as_ptr());
}

unsafe fn remove_css_class(widget: *mut GtkWidget, class: &str) {
    let ctx = gtk_widget_get_style_context(widget);
    let cls = to_cstring(class);
    gtk_style_context_remove_class(ctx, cls.as_ptr());
}

unsafe fn set_css_class(widget: *mut GtkWidget, class: &str, enabled: bool) {
    if enabled {
        add_css_class(widget, class);
    } else {
        remove_css_class(widget, class);
    }
}

unsafe fn show_main_page(state_rc: &SharedState, name: &str) {
    let stack = state_rc.borrow().main_stack;
    gtk_stack_set_visible_child_name(stack as *mut GtkStack, to_cstring(name).as_ptr());
}

unsafe fn create_tab(state_rc: &SharedState, raw_url: &str, is_private: bool, activate: bool) -> u64 {
    let (tab_id, web_view, resolved_url) = {
        let mut st = state_rc.borrow_mut();
        let tab_id = st.next_tab_id;
        st.next_tab_id += 1;

        let ctx = if is_private {
            st.private_context
        } else {
            st.normal_context
        };
        let web_view = webkit_web_view_new_with_context(ctx);
        let wv = web_view as *mut WebKitWebView;
        let ucm = webkit_web_view_get_user_content_manager(wv);

        let bg = GdkRGBA {
            red: 0.078,
            green: 0.090,
            blue: 0.110,
            alpha: 1.0,
        };
        webkit_web_view_set_background_color(wv, &bg);

        let settings = webkit_web_view_get_settings(wv);
        if !settings.is_null() {
            webkit_settings_set_enable_javascript(settings, G_TRUE);
            webkit_settings_set_enable_smooth_scrolling(settings, G_TRUE);
            webkit_settings_set_enable_back_forward_navigation_gestures(settings, G_TRUE);
            webkit_settings_set_enable_developer_extras(settings, G_TRUE);
            webkit_settings_set_enable_html5_local_storage(
                settings,
                if is_private { G_FALSE } else { G_TRUE },
            );
            let ua = to_cstring(st.storage.settings.active_user_agent());
            webkit_settings_set_user_agent(settings, ua.as_ptr());
        }

        adblock::apply_to_user_content_manager(ucm, st.storage.settings.adblock_enabled);
        let zoom = st.storage.settings.clamped_zoom();
        webkit_web_view_set_zoom_level(wv, zoom);

        let name = to_cstring(&format!("tab-{tab_id}"));
        gtk_stack_add_named(st.web_stack as *mut GtkStack, web_view, name.as_ptr());
        gtk_widget_show(web_view);

        let resolved_url = resolve_input_to_url(raw_url, st.storage.settings.search_engine);

        st.tabs.push(Tab {
            id: tab_id,
            web_view,
            ucm,
            snapshot: ptr::null_mut(),
            title: if resolved_url == HOME_URL {
                if is_private {
                    "Private Tab".to_string()
                } else {
                    "New Tab".to_string()
                }
            } else {
                extract_host_or_url(&resolved_url)
            },
            url: resolved_url.clone(),
            progress: 0.0,
            is_loading: false,
            is_private,
            is_home: resolved_url == HOME_URL,
            loading_home_html: false,
            zoom_level: zoom,
        });

        if activate || st.tabs.len() == 1 {
            st.active_tab_id = tab_id;
            gtk_stack_set_visible_child(st.web_stack as *mut GtkStack, web_view);
        }

        (tab_id, web_view, resolved_url)
    };

    connect_signal_owned(
        web_view as gpointer,
        "load-changed",
        Some(std::mem::transmute::<
            unsafe extern "C" fn(*mut WebKitWebView, gint, gpointer),
            unsafe extern "C" fn(),
        >(on_webview_load_changed)),
        TabCallbackCtx {
            state: Rc::clone(state_rc),
            tab_id,
        },
    );
    connect_signal_owned(
        web_view as gpointer,
        "notify::title",
        Some(std::mem::transmute::<
            unsafe extern "C" fn(*mut WebKitWebView, *mut GParamSpec, gpointer),
            unsafe extern "C" fn(),
        >(on_webview_title_changed)),
        TabCallbackCtx {
            state: Rc::clone(state_rc),
            tab_id,
        },
    );
    connect_signal_owned(
        web_view as gpointer,
        "notify::uri",
        Some(std::mem::transmute::<
            unsafe extern "C" fn(*mut WebKitWebView, *mut GParamSpec, gpointer),
            unsafe extern "C" fn(),
        >(on_webview_uri_changed)),
        TabCallbackCtx {
            state: Rc::clone(state_rc),
            tab_id,
        },
    );
    connect_signal_owned(
        web_view as gpointer,
        "notify::estimated-load-progress",
        Some(std::mem::transmute::<
            unsafe extern "C" fn(*mut WebKitWebView, *mut GParamSpec, gpointer),
            unsafe extern "C" fn(),
        >(on_webview_progress_changed)),
        TabCallbackCtx {
            state: Rc::clone(state_rc),
            tab_id,
        },
    );
    connect_signal_owned(
        web_view as gpointer,
        "decide-policy",
        Some(std::mem::transmute::<
            unsafe extern "C" fn(
                *mut WebKitWebView,
                *mut WebKitPolicyDecision,
                gint,
                gpointer,
            ) -> gboolean,
            unsafe extern "C" fn(),
        >(on_webview_decide_policy)),
        TabCallbackCtx {
            state: Rc::clone(state_rc),
            tab_id,
        },
    );
    connect_signal_owned(
        web_view as gpointer,
        "create",
        Some(std::mem::transmute::<
            unsafe extern "C" fn(
                *mut WebKitWebView,
                *mut WebKitNavigationAction,
                gpointer,
            ) -> *mut GtkWidget,
            unsafe extern "C" fn(),
        >(on_webview_create)),
        TabCallbackCtx {
            state: Rc::clone(state_rc),
            tab_id,
        },
    );
    connect_signal_owned(
        web_view as gpointer,
        "load-failed",
        Some(std::mem::transmute::<
            unsafe extern "C" fn(
                *mut WebKitWebView,
                gint,
                *const c_char,
                *mut GError,
                gpointer,
            ) -> gboolean,
            unsafe extern "C" fn(),
        >(on_webview_load_failed)),
        TabCallbackCtx {
            state: Rc::clone(state_rc),
            tab_id,
        },
    );

    let find_ctrl = webkit_web_view_get_find_controller(web_view as *mut WebKitWebView);
    if !find_ctrl.is_null() {
        connect_signal_owned(
            find_ctrl as gpointer,
            "counted-matches",
            Some(std::mem::transmute::<
                unsafe extern "C" fn(*mut WebKitFindController, guint, gpointer),
                unsafe extern "C" fn(),
            >(on_find_counted_matches)),
            TabCallbackCtx {
                state: Rc::clone(state_rc),
                tab_id,
            },
        );
        connect_signal_owned(
            find_ctrl as gpointer,
            "found-text",
            Some(std::mem::transmute::<
                unsafe extern "C" fn(*mut WebKitFindController, guint, gpointer),
                unsafe extern "C" fn(),
            >(on_find_found_text)),
            TabCallbackCtx {
                state: Rc::clone(state_rc),
                tab_id,
            },
        );
        connect_signal_owned(
            find_ctrl as gpointer,
            "failed-to-find-text",
            Some(std::mem::transmute::<
                unsafe extern "C" fn(*mut WebKitFindController, gpointer),
                unsafe extern "C" fn(),
            >(on_find_failed)),
            TabCallbackCtx {
                state: Rc::clone(state_rc),
                tab_id,
            },
        );
    }

    navigate_tab(state_rc, tab_id, &resolved_url);
    sync_toolbar(state_rc, true);
    tab_id
}

const HOME_BASE_URI: &str = "rustfish://home/";
const ERROR_BASE_URI: &str = "rustfish://error/";

fn is_internal_home_uri(uri: &str) -> bool {
    uri == HOME_URL || uri == HOME_BASE_URI || uri == "rustfish://home"
}

fn is_internal_uri(uri: &str) -> bool {
    uri.starts_with("rustfish://") || uri.starts_with("about:")
}

unsafe fn navigate_tab(state_rc: &SharedState, tab_id: u64, raw_input: &str) {
    let action: Option<(*mut WebKitWebView, String, Option<String>)> = {
        let mut st = state_rc.borrow_mut();
        let resolved = resolve_input_to_url(raw_input, st.storage.settings.search_engine);
        let is_home = resolved == HOME_URL;
        let bookmarks = st.storage.bookmarks.clone();
        let history = st.storage.history.clone();
        let settings = st.storage.settings.clone();

        if let Some(tab) = st.tabs.iter_mut().find(|t| t.id == tab_id) {
            tab.url = resolved.clone();
            tab.is_home = is_home;
            if is_home {
                tab.title = if tab.is_private {
                    "Private Tab".to_string()
                } else {
                    "New Tab".to_string()
                };
                tab.loading_home_html = true;
                let html = render_home_page(&bookmarks, &history, &settings, tab.is_private);
                Some((tab.web_view as *mut WebKitWebView, resolved, Some(html)))
            } else {
                tab.loading_home_html = false;
                Some((tab.web_view as *mut WebKitWebView, resolved, None))
            }
        } else {
            None
        }
    };

    if let Some((wv, url, maybe_html)) = action {
        if let Some(html) = maybe_html {
            let c_html = to_cstring(&html);
            let c_base = to_cstring(HOME_BASE_URI);
            webkit_web_view_load_html(wv, c_html.as_ptr(), c_base.as_ptr());
        } else {
            let c_uri = to_cstring(&url);
            webkit_web_view_load_uri(wv, c_uri.as_ptr());
        }
    }
    sync_toolbar(state_rc, true);
}

unsafe fn switch_to_tab(state_rc: &SharedState, tab_id: u64) {
    let changing = state_rc.borrow().active_tab_id != tab_id;
    if changing {
        capture_active_tab_snapshot(state_rc);
    }
    {
        let mut st = state_rc.borrow_mut();
        if let Some(tab) = st.tabs.iter().find(|t| t.id == tab_id) {
            let wv = tab.web_view;
            st.active_tab_id = tab_id;
            gtk_stack_set_visible_child(st.web_stack as *mut GtkStack, wv);
        }
    }
    show_main_page(state_rc, "browser");
    sync_toolbar(state_rc, true);
    let find_visible = gtk_widget_get_visible(state_rc.borrow().find_bar) != 0;
    if find_visible {
        trigger_find_in_active_tab(state_rc);
    }
}

unsafe fn close_tab(state_rc: &SharedState, tab_id: u64) {
    let need_new_tab = {
        let mut st = state_rc.borrow_mut();
        if let Some(pos) = st.tabs.iter().position(|t| t.id == tab_id) {
            let removed = st.tabs.remove(pos);
            if !removed.snapshot.is_null() {
                g_object_unref(removed.snapshot as gpointer);
            }
            gtk_container_remove(st.web_stack as *mut GtkContainer, removed.web_view);
            gtk_widget_destroy(removed.web_view);

            if st.tabs.is_empty() {
                st.active_tab_id = 0;
                true
            } else {
                if st.active_tab_id == tab_id {
                    let next_idx = pos.min(st.tabs.len() - 1);
                    let next_id = st.tabs[next_idx].id;
                    let next_wv = st.tabs[next_idx].web_view;
                    st.active_tab_id = next_id;
                    gtk_stack_set_visible_child(st.web_stack as *mut GtkStack, next_wv);
                }
                false
            }
        } else {
            false
        }
    };

    if need_new_tab {
        create_tab(state_rc, HOME_URL, false, true);
    } else {
        sync_toolbar(state_rc, true);
    }
}

unsafe fn sync_toolbar(state_rc: &SharedState, force_url_update: bool) {
    let Ok(mut st) = state_rc.try_borrow_mut() else {
        return;
    };
    if st.updating_ui {
        return;
    }
    st.updating_ui = true;

    let tab_count = st.tabs.len();
    let count_str = to_cstring(&tab_count.to_string());
    gtk_button_set_label(st.tabs_btn as *mut GtkButton, count_str.as_ptr());

    if let Some(tab) = st.tabs.iter().find(|t| t.id == st.active_tab_id) {
        let wv = tab.web_view as *mut WebKitWebView;
        let can_back = webkit_web_view_can_go_back(wv) != 0;
        let can_fwd = webkit_web_view_can_go_forward(wv) != 0;
        let loading = tab.is_loading || webkit_web_view_is_loading(wv) != 0;

        gtk_widget_set_sensitive(st.back_btn, if can_back { G_TRUE } else { G_FALSE });
        gtk_widget_set_sensitive(st.forward_btn, if can_fwd { G_TRUE } else { G_FALSE });

        let reload_name = if loading {
            "process-stop-symbolic"
        } else {
            "view-refresh-symbolic"
        };
        gtk_image_set_from_icon_name(
            st.reload_icon as *mut GtkImage,
            to_cstring(reload_name).as_ptr(),
            GTK_ICON_SIZE_BUTTON,
        );
        gtk_image_set_pixel_size(st.reload_icon as *mut GtkImage, 18);

        let entry_focused = gtk_widget_has_focus(st.url_entry) != 0;
        if force_url_update || !entry_focused {
            let display_url = if tab.is_home { "" } else { tab.url.as_str() };
            gtk_entry_set_text(st.url_entry as *mut GtkEntry, to_cstring(display_url).as_ptr());
        }

        set_css_class(st.nav_bar, "private-mode", tab.is_private);
        set_css_class(st.url_entry, "private-mode", tab.is_private);
        set_css_class(st.tabs_btn, "private-mode", tab.is_private);

        if loading && tab.progress > 0.0 && tab.progress < 1.0 {
            gtk_progress_bar_set_fraction(st.progress_bar as *mut GtkProgressBar, tab.progress);
            gtk_widget_show(st.progress_bar);
        } else {
            gtk_progress_bar_set_fraction(st.progress_bar as *mut GtkProgressBar, 0.0);
            gtk_widget_hide(st.progress_bar);
        }

        let win_title = if tab.is_private {
            format!("{} [Private] - RustFish", tab.title)
        } else if tab.title.is_empty() {
            "RustFish".to_string()
        } else {
            format!("{} - RustFish", tab.title)
        };
        gtk_window_set_title(st.window as *mut GtkWindow, to_cstring(&win_title).as_ptr());
    }

    st.updating_ui = false;
}

unsafe fn capture_active_tab_snapshot(state_rc: &SharedState) {
    let target = {
        let Ok(st) = state_rc.try_borrow() else {
            return;
        };
        st.tabs
            .iter()
            .find(|t| t.id == st.active_tab_id)
            .map(|t| (t.id, t.web_view as *mut WebKitWebView))
    };
    let Some((tab_id, wv)) = target else {
        return;
    };
    let ctx = Box::into_raw(Box::new(TabCallbackCtx {
        state: Rc::clone(state_rc),
        tab_id,
    })) as gpointer;
    webkit_web_view_get_snapshot(
        wv,
        WEBKIT_SNAPSHOT_REGION_VISIBLE,
        WEBKIT_SNAPSHOT_OPTIONS_NONE,
        ptr::null_mut(),
        Some(on_tab_snapshot_ready),
        ctx,
    );
}

unsafe extern "C" fn on_tab_snapshot_ready(
    source_object: gpointer,
    res: *mut GAsyncResult,
    user_data: gpointer,
) {
    if user_data.is_null() {
        return;
    }
    let ctx = Box::from_raw(user_data as *mut TabCallbackCtx);
    if source_object.is_null() || res.is_null() {
        return;
    }
    let mut err: *mut GError = ptr::null_mut();
    let surface = webkit_web_view_get_snapshot_finish(
        source_object as *mut WebKitWebView,
        res,
        &mut err,
    );
    if !err.is_null() {
        g_error_free(err);
    }
    if surface.is_null() {
        return;
    }

    let sw = cairo_image_surface_get_width(surface);
    let sh = cairo_image_surface_get_height(surface);
    let mut scaled: *mut GdkPixbuf = ptr::null_mut();
    if sw > 0 && sh > 0 {
        let full = gdk_pixbuf_get_from_surface(surface, 0, 0, sw, sh);
        if !full.is_null() {
            // Top-aligned aspect-preserving crop so page headers & content stay crisp
            let pw = gdk_pixbuf_get_width(full);
            let ph = gdk_pixbuf_get_height(full);
            let target_ratio = TAB_THUMB_W as f64 / TAB_THUMB_H as f64;
            let src_ratio = pw as f64 / ph as f64;
            let (cx, cy, cw, ch) = if src_ratio > target_ratio {
                let cw = ((ph as f64) * target_ratio).round().max(1.0) as gint;
                let cx = ((pw - cw) / 2).max(0);
                (cx, 0, cw.min(pw), ph)
            } else {
                let ch = ((pw as f64) / target_ratio).round().max(1.0) as gint;
                (0, 0, pw, ch.min(ph))
            };
            let cropped = gdk_pixbuf_new_subpixbuf(full, cx, cy, cw, ch);
            if !cropped.is_null() {
                scaled = gdk_pixbuf_scale_simple(
                    cropped as *const GdkPixbuf,
                    TAB_THUMB_W,
                    TAB_THUMB_H,
                    GDK_INTERP_BILINEAR,
                );
                g_object_unref(cropped as gpointer);
            }
            g_object_unref(full as gpointer);
        }
    }
    cairo_surface_destroy(surface);

    if scaled.is_null() {
        return;
    }

    let tabs_visible = {
        let Ok(mut st) = ctx.state.try_borrow_mut() else {
            g_object_unref(scaled as gpointer);
            return;
        };
        if let Some(tab) = st.tabs.iter_mut().find(|t| t.id == ctx.tab_id) {
            if !tab.snapshot.is_null() {
                g_object_unref(tab.snapshot as gpointer);
            }
            tab.snapshot = scaled;
        } else {
            g_object_unref(scaled as gpointer);
            return;
        }
        from_c_str(gtk_stack_get_visible_child_name(st.main_stack as *mut GtkStack))
            .as_deref()
            == Some("tabs")
    };

    if tabs_visible {
        rebuild_tabs_page(&ctx.state);
    }
}

unsafe fn rebuild_tabs_page(state_rc: &SharedState) {
    let (title_lbl, list_box, tabs_snapshot, active_id) = {
        let st = state_rc.borrow();
        let snap: Vec<(u64, String, String, bool, *mut GdkPixbuf)> = st
            .tabs
            .iter()
            .map(|t| (t.id, t.title.clone(), t.url.clone(), t.is_private, t.snapshot))
            .collect();
        (st.tabs_title_lbl, st.tabs_list_box, snap, st.active_tab_id)
    };

    gtk_label_set_text(
        title_lbl as *mut GtkLabel,
        to_cstring(&format!("Tabs ({})", tabs_snapshot.len())).as_ptr(),
    );
    clear_container(list_box as *mut GtkContainer);

    for (tab_id, title, url, is_private, snapshot) in tabs_snapshot {
        let card = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
        if tab_id == active_id {
            add_css_class(
                card,
                if is_private {
                    "tab-card-private"
                } else {
                    "tab-card-active"
                },
            );
        } else if is_private {
            add_css_class(card, "tab-card-private");
        } else {
            add_css_class(card, "tab-card");
        }

        let display_title = if is_private {
            format!(
                "[Private] {}",
                if title.is_empty() { "New Tab" } else { &title }
            )
        } else if title.is_empty() {
            "New Tab".to_string()
        } else {
            title
        };
        let host = if url == HOME_URL {
            "about:home".to_string()
        } else {
            extract_host_or_url(&url)
        };

        // Top dark card header: title + close button
        let header = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 4);
        add_css_class(header, "tab-card-header");
        let t_lbl = gtk_label_new(to_cstring(&display_title).as_ptr());
        gtk_label_set_xalign(t_lbl as *mut GtkLabel, 0.0);
        gtk_label_set_ellipsize(t_lbl as *mut GtkLabel, PANGO_ELLIPSIZE_END);
        gtk_widget_set_hexpand(t_lbl, G_TRUE);
        add_css_class(t_lbl, "row-title");

        let (close_btn, _) = make_icon_button("window-close-symbolic", "Close tab", 14);
        remove_css_class(close_btn, "nav-btn");
        add_css_class(close_btn, "tab-close-btn");
        connect_signal_owned(
            close_btn as gpointer,
            "clicked",
            Some(std::mem::transmute::<
                unsafe extern "C" fn(*mut GtkButton, gpointer),
                unsafe extern "C" fn(),
            >(on_tab_close_clicked)),
            TabCallbackCtx {
                state: Rc::clone(state_rc),
                tab_id,
            },
        );

        gtk_box_pack_start(header as *mut GtkBox, t_lbl, G_TRUE, G_TRUE, 0);
        gtk_box_pack_end(header as *mut GtkBox, close_btn, G_FALSE, G_FALSE, 0);

        // Preview body button (real WebKit screenshot thumbnail, never turns white on hover)
        let preview_btn = gtk_button_new();
        gtk_button_set_relief(preview_btn as *mut GtkButton, GTK_RELIEF_NONE);
        add_css_class(preview_btn, "tab-preview-btn");
        gtk_widget_set_hexpand(preview_btn, G_TRUE);
        gtk_widget_set_vexpand(preview_btn, G_TRUE);

        if !snapshot.is_null() {
            let img = gtk_image_new_from_pixbuf(snapshot);
            gtk_widget_set_halign(img, GTK_ALIGN_CENTER);
            gtk_widget_set_valign(img, GTK_ALIGN_CENTER);
            gtk_container_add(preview_btn as *mut GtkContainer, img);
        } else {
            let ph_box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 6);
            gtk_widget_set_halign(ph_box, GTK_ALIGN_CENTER);
            gtk_widget_set_valign(ph_box, GTK_ALIGN_CENTER);
            let icon = gtk_image_new_from_icon_name(
                to_cstring("web-browser-symbolic").as_ptr(),
                GTK_ICON_SIZE_LARGE_TOOLBAR,
            );
            gtk_image_set_pixel_size(icon as *mut GtkImage, 32);
            let host_lbl = gtk_label_new(to_cstring(&host).as_ptr());
            gtk_label_set_ellipsize(host_lbl as *mut GtkLabel, PANGO_ELLIPSIZE_END);
            add_css_class(host_lbl, "muted-label");
            gtk_box_pack_start(ph_box as *mut GtkBox, icon, G_FALSE, G_FALSE, 0);
            gtk_box_pack_start(ph_box as *mut GtkBox, host_lbl, G_FALSE, G_FALSE, 0);
            gtk_container_add(preview_btn as *mut GtkContainer, ph_box);
        }

        connect_signal_owned(
            preview_btn as gpointer,
            "clicked",
            Some(std::mem::transmute::<
                unsafe extern "C" fn(*mut GtkButton, gpointer),
                unsafe extern "C" fn(),
            >(on_tab_select_clicked)),
            TabCallbackCtx {
                state: Rc::clone(state_rc),
                tab_id,
            },
        );

        gtk_box_pack_start(card as *mut GtkBox, header, G_FALSE, G_FALSE, 0);
        gtk_box_pack_start(card as *mut GtkBox, preview_btn, G_TRUE, G_TRUE, 0);
        gtk_flow_box_insert(list_box as *mut GtkFlowBox, card, -1);
    }

    gtk_widget_show_all(list_box);
}

unsafe fn rebuild_menu_popover(state_rc: &SharedState) {
    let (
        menu_box,
        window_width,
        can_forward,
        is_loading,
        is_bookmarked,
        can_bookmark,
        adblock_enabled,
        desktop_mode,
        search_engine,
        zoom_pct,
        active_downloads,
    ) = {
        let st = state_rc.borrow();
        let active = st.tabs.iter().find(|t| t.id == st.active_tab_id);
        let (can_fwd, loading, url, can_bm, zoom) = match active {
            Some(t) => {
                let wv = t.web_view as *mut WebKitWebView;
                (
                    webkit_web_view_can_go_forward(wv) != 0,
                    t.is_loading || webkit_web_view_is_loading(wv) != 0,
                    t.url.clone(),
                    !t.is_home && !t.url.is_empty(),
                    t.zoom_level,
                )
            }
            None => (
                false,
                false,
                String::new(),
                false,
                st.storage.settings.clamped_zoom(),
            ),
        };
        let bookmarked = can_bm && st.storage.is_bookmarked(&url);
        let active_dls = st
            .downloads
            .iter()
            .filter(|d| d.status == DownloadStatus::Active)
            .count();
        (
            st.menu_box,
            st.window_width,
            can_fwd,
            loading,
            bookmarked,
            can_bm,
            st.storage.settings.adblock_enabled,
            st.storage.settings.desktop_mode,
            st.storage.settings.search_engine,
            (zoom * 100.0).round() as i32,
            active_dls,
        )
    };

    let pop_w = (window_width - 28).clamp(240, 296);
    gtk_widget_set_size_request(menu_box, pop_w, -1);
    clear_container(menu_box as *mut GtkContainer);

    // Compact 4-icon quick action bar (keeps Forward & Reload 1 tap away on phones)
    let quick_row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 6);
    gtk_box_set_homogeneous(quick_row as *mut GtkBox, G_TRUE);

    let (fwd_btn, _) = make_icon_button("go-next-symbolic", "Forward", 18);
    remove_css_class(fwd_btn, "nav-btn");
    add_css_class(fwd_btn, "quick-action-btn");
    gtk_widget_set_sensitive(fwd_btn, if can_forward { G_TRUE } else { G_FALSE });
    connect_signal_owned(
        fwd_btn as gpointer,
        "clicked",
        Some(std::mem::transmute::<
            unsafe extern "C" fn(*mut GtkButton, gpointer),
            unsafe extern "C" fn(),
        >(on_menu_forward_clicked)),
        Rc::clone(state_rc),
    );

    let reload_icon = if is_loading {
        "process-stop-symbolic"
    } else {
        "view-refresh-symbolic"
    };
    let (rel_btn, _) = make_icon_button(reload_icon, "Reload", 18);
    remove_css_class(rel_btn, "nav-btn");
    add_css_class(rel_btn, "quick-action-btn");
    connect_signal_owned(
        rel_btn as gpointer,
        "clicked",
        Some(std::mem::transmute::<
            unsafe extern "C" fn(*mut GtkButton, gpointer),
            unsafe extern "C" fn(),
        >(on_menu_reload_clicked)),
        Rc::clone(state_rc),
    );

    let star_icon = if is_bookmarked {
        "starred-symbolic"
    } else {
        "non-starred-symbolic"
    };
    let star_tip = if is_bookmarked {
        "Remove Bookmark"
    } else {
        "Bookmark Page"
    };
    let (bm_btn, _) = make_icon_button(star_icon, star_tip, 18);
    remove_css_class(bm_btn, "nav-btn");
    add_css_class(bm_btn, "quick-action-btn");
    if is_bookmarked {
        add_css_class(bm_btn, "bookmarked");
    }
    gtk_widget_set_sensitive(bm_btn, if can_bookmark { G_TRUE } else { G_FALSE });
    connect_signal_owned(
        bm_btn as gpointer,
        "clicked",
        Some(std::mem::transmute::<
            unsafe extern "C" fn(*mut GtkButton, gpointer),
            unsafe extern "C" fn(),
        >(on_toggle_bookmark_clicked)),
        Rc::clone(state_rc),
    );

    let (home_btn, _) = make_icon_button("go-home-symbolic", "Home", 18);
    remove_css_class(home_btn, "nav-btn");
    add_css_class(home_btn, "quick-action-btn");
    connect_signal_owned(
        home_btn as gpointer,
        "clicked",
        Some(std::mem::transmute::<
            unsafe extern "C" fn(*mut GtkButton, gpointer),
            unsafe extern "C" fn(),
        >(on_home_clicked)),
        Rc::clone(state_rc),
    );

    gtk_box_pack_start(quick_row as *mut GtkBox, fwd_btn, G_TRUE, G_TRUE, 0);
    gtk_box_pack_start(quick_row as *mut GtkBox, rel_btn, G_TRUE, G_TRUE, 0);
    gtk_box_pack_start(quick_row as *mut GtkBox, bm_btn, G_TRUE, G_TRUE, 0);
    gtk_box_pack_start(quick_row as *mut GtkBox, home_btn, G_TRUE, G_TRUE, 0);
    gtk_box_pack_start(menu_box as *mut GtkBox, quick_row, G_FALSE, G_FALSE, 2);

    gtk_box_pack_start(
        menu_box as *mut GtkBox,
        gtk_separator_new(GTK_ORIENTATION_HORIZONTAL),
        G_FALSE,
        G_FALSE,
        4,
    );

    let new_tab_row = make_menu_row_button("tab-new-symbolic", "New Tab");
    connect_signal_owned(
        new_tab_row as gpointer,
        "clicked",
        Some(std::mem::transmute::<
            unsafe extern "C" fn(*mut GtkButton, gpointer),
            unsafe extern "C" fn(),
        >(on_menu_new_tab_clicked)),
        Rc::clone(state_rc),
    );
    gtk_box_pack_start(menu_box as *mut GtkBox, new_tab_row, G_FALSE, G_FALSE, 0);

    let new_priv_row = make_menu_row_button("security-high-symbolic", "New Private Tab");
    connect_signal_owned(
        new_priv_row as gpointer,
        "clicked",
        Some(std::mem::transmute::<
            unsafe extern "C" fn(*mut GtkButton, gpointer),
            unsafe extern "C" fn(),
        >(on_menu_new_private_tab_clicked)),
        Rc::clone(state_rc),
    );
    gtk_box_pack_start(menu_box as *mut GtkBox, new_priv_row, G_FALSE, G_FALSE, 0);

    let bms_btn = make_menu_row_button("user-bookmarks-symbolic", "Bookmarks");
    connect_signal_owned(
        bms_btn as gpointer,
        "clicked",
        Some(std::mem::transmute::<
            unsafe extern "C" fn(*mut GtkButton, gpointer),
            unsafe extern "C" fn(),
        >(on_open_bookmarks_clicked)),
        Rc::clone(state_rc),
    );
    gtk_box_pack_start(menu_box as *mut GtkBox, bms_btn, G_FALSE, G_FALSE, 0);

    let hist_btn = make_menu_row_button("document-open-recent-symbolic", "History");
    connect_signal_owned(
        hist_btn as gpointer,
        "clicked",
        Some(std::mem::transmute::<
            unsafe extern "C" fn(*mut GtkButton, gpointer),
            unsafe extern "C" fn(),
        >(on_open_history_clicked)),
        Rc::clone(state_rc),
    );
    gtk_box_pack_start(menu_box as *mut GtkBox, hist_btn, G_FALSE, G_FALSE, 0);

    let dl_label = format_downloads_menu_label(active_downloads);
    let dl_btn = make_menu_row_button("folder-download-symbolic", &dl_label);
    connect_signal_owned(
        dl_btn as gpointer,
        "clicked",
        Some(std::mem::transmute::<
            unsafe extern "C" fn(*mut GtkButton, gpointer),
            unsafe extern "C" fn(),
        >(on_open_downloads_clicked)),
        Rc::clone(state_rc),
    );
    gtk_box_pack_start(menu_box as *mut GtkBox, dl_btn, G_FALSE, G_FALSE, 0);

    let find_btn = make_menu_row_button("edit-find-symbolic", "Find in Page");
    connect_signal_owned(
        find_btn as gpointer,
        "clicked",
        Some(std::mem::transmute::<
            unsafe extern "C" fn(*mut GtkButton, gpointer),
            unsafe extern "C" fn(),
        >(on_menu_find_clicked)),
        Rc::clone(state_rc),
    );
    gtk_box_pack_start(menu_box as *mut GtkBox, find_btn, G_FALSE, G_FALSE, 0);

    gtk_box_pack_start(
        menu_box as *mut GtkBox,
        gtk_separator_new(GTK_ORIENTATION_HORIZONTAL),
        G_FALSE,
        G_FALSE,
        4,
    );

    let adblock_chk = gtk_check_button_new_with_label(to_cstring("Ad & Tracker Blocker").as_ptr());
    gtk_toggle_button_set_active(
        adblock_chk as *mut GtkToggleButton,
        if adblock_enabled { G_TRUE } else { G_FALSE },
    );
    connect_signal_owned(
        adblock_chk as gpointer,
        "toggled",
        Some(std::mem::transmute::<
            unsafe extern "C" fn(*mut GtkToggleButton, gpointer),
            unsafe extern "C" fn(),
        >(on_adblock_toggled)),
        Rc::clone(state_rc),
    );
    gtk_box_pack_start(menu_box as *mut GtkBox, adblock_chk, G_FALSE, G_FALSE, 0);

    let desktop_chk = gtk_check_button_new_with_label(to_cstring("Desktop Site").as_ptr());
    gtk_toggle_button_set_active(
        desktop_chk as *mut GtkToggleButton,
        if desktop_mode { G_TRUE } else { G_FALSE },
    );
    connect_signal_owned(
        desktop_chk as gpointer,
        "toggled",
        Some(std::mem::transmute::<
            unsafe extern "C" fn(*mut GtkToggleButton, gpointer),
            unsafe extern "C" fn(),
        >(on_desktop_mode_toggled)),
        Rc::clone(state_rc),
    );
    gtk_box_pack_start(menu_box as *mut GtkBox, desktop_chk, G_FALSE, G_FALSE, 0);

    let search_row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    gtk_widget_set_margin_start(search_row, 8);
    gtk_widget_set_margin_end(search_row, 4);
    gtk_widget_set_margin_top(search_row, 4);
    gtk_widget_set_margin_bottom(search_row, 4);
    let search_lbl = gtk_label_new(to_cstring("Search").as_ptr());
    gtk_label_set_xalign(search_lbl as *mut GtkLabel, 0.0);
    let combo = gtk_combo_box_text_new();
    for engine in SearchEngine::ALL {
        let name = to_cstring(engine.display_name());
        gtk_combo_box_text_append(combo as *mut GtkComboBoxText, null_c_str(), name.as_ptr());
    }
    gtk_combo_box_set_active(combo as *mut GtkComboBox, search_engine.index() as gint);
    gtk_widget_set_hexpand(combo, G_TRUE);
    connect_signal_owned(
        combo as gpointer,
        "changed",
        Some(std::mem::transmute::<
            unsafe extern "C" fn(*mut GtkComboBox, gpointer),
            unsafe extern "C" fn(),
        >(on_search_engine_changed)),
        Rc::clone(state_rc),
    );
    gtk_box_pack_start(search_row as *mut GtkBox, search_lbl, G_FALSE, G_FALSE, 0);
    gtk_box_pack_start(search_row as *mut GtkBox, combo, G_TRUE, G_TRUE, 0);
    gtk_box_pack_start(menu_box as *mut GtkBox, search_row, G_FALSE, G_FALSE, 0);

    let zoom_row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 4);
    gtk_widget_set_margin_start(zoom_row, 8);
    gtk_widget_set_margin_end(zoom_row, 4);
    gtk_widget_set_margin_top(zoom_row, 2);
    gtk_widget_set_margin_bottom(zoom_row, 2);
    let zoom_lbl = gtk_label_new(to_cstring("Zoom").as_ptr());
    gtk_label_set_xalign(zoom_lbl as *mut GtkLabel, 0.0);
    gtk_widget_set_hexpand(zoom_lbl, G_TRUE);

    let (zoom_out, _) = make_icon_button("zoom-out-symbolic", "Zoom Out (Ctrl+-)", 16);
    let zoom_reset = gtk_button_new_with_label(to_cstring(&format!("{zoom_pct}%")).as_ptr());
    gtk_button_set_relief(zoom_reset as *mut GtkButton, GTK_RELIEF_NONE);
    add_css_class(zoom_reset, "nav-btn");
    gtk_widget_set_tooltip_text(zoom_reset, to_cstring("Reset Zoom (Ctrl+0)").as_ptr());
    let (zoom_in, _) = make_icon_button("zoom-in-symbolic", "Zoom In (Ctrl++)", 16);

    connect_signal_owned(
        zoom_out as gpointer,
        "clicked",
        Some(std::mem::transmute::<
            unsafe extern "C" fn(*mut GtkButton, gpointer),
            unsafe extern "C" fn(),
        >(on_zoom_out_clicked)),
        Rc::clone(state_rc),
    );
    connect_signal_owned(
        zoom_reset as gpointer,
        "clicked",
        Some(std::mem::transmute::<
            unsafe extern "C" fn(*mut GtkButton, gpointer),
            unsafe extern "C" fn(),
        >(on_zoom_reset_clicked)),
        Rc::clone(state_rc),
    );
    connect_signal_owned(
        zoom_in as gpointer,
        "clicked",
        Some(std::mem::transmute::<
            unsafe extern "C" fn(*mut GtkButton, gpointer),
            unsafe extern "C" fn(),
        >(on_zoom_in_clicked)),
        Rc::clone(state_rc),
    );

    gtk_box_pack_start(zoom_row as *mut GtkBox, zoom_lbl, G_TRUE, G_TRUE, 0);
    gtk_box_pack_start(zoom_row as *mut GtkBox, zoom_out, G_FALSE, G_FALSE, 0);
    gtk_box_pack_start(zoom_row as *mut GtkBox, zoom_reset, G_FALSE, G_FALSE, 0);
    gtk_box_pack_start(zoom_row as *mut GtkBox, zoom_in, G_FALSE, G_FALSE, 0);
    gtk_box_pack_start(menu_box as *mut GtkBox, zoom_row, G_FALSE, G_FALSE, 0);

    gtk_box_pack_start(
        menu_box as *mut GtkBox,
        gtk_separator_new(GTK_ORIENTATION_HORIZONTAL),
        G_FALSE,
        G_FALSE,
        4,
    );

    let clear_btn = make_labeled_icon_button(
        "edit-delete-symbolic",
        "Clear Browsing Data",
        "danger-btn",
    );
    connect_signal_owned(
        clear_btn as gpointer,
        "clicked",
        Some(std::mem::transmute::<
            unsafe extern "C" fn(*mut GtkButton, gpointer),
            unsafe extern "C" fn(),
        >(on_clear_data_clicked)),
        Rc::clone(state_rc),
    );
    gtk_box_pack_start(menu_box as *mut GtkBox, clear_btn, G_FALSE, G_FALSE, 2);

    gtk_widget_show_all(menu_box);
}

unsafe fn open_drawer_page(state_rc: &SharedState, is_history: bool) {
    let (title_lbl, clear_btn, search_entry) = {
        let mut st = state_rc.borrow_mut();
        st.drawer_is_history = is_history;
        (st.drawer_title_lbl, st.drawer_clear_btn, st.drawer_search_entry)
    };

    gtk_label_set_text(
        title_lbl as *mut GtkLabel,
        to_cstring(if is_history { "History" } else { "Bookmarks" }).as_ptr(),
    );
    if is_history {
        gtk_widget_show(clear_btn);
    } else {
        gtk_widget_hide(clear_btn);
    }
    gtk_entry_set_placeholder_text(
        search_entry as *mut GtkEntry,
        to_cstring(if is_history {
            "Search history"
        } else {
            "Search bookmarks"
        })
        .as_ptr(),
    );
    gtk_entry_set_text(search_entry as *mut GtkEntry, to_cstring("").as_ptr());

    populate_drawer_list(state_rc, "");
    show_main_page(state_rc, "drawer");
}

unsafe fn populate_drawer_list(state_rc: &SharedState, query: &str) {
    let (list_box, is_history, items) = {
        let st = state_rc.borrow();
        let rows: Vec<(String, String, Option<u64>)> = if st.drawer_is_history {
            st.storage
                .search_history(query)
                .into_iter()
                .map(|h| (h.title.clone(), h.url.clone(), Some(h.visit_count)))
                .collect()
        } else {
            st.storage
                .search_bookmarks(query)
                .into_iter()
                .map(|b| (b.title.clone(), b.url.clone(), None))
                .collect()
        };
        (st.drawer_list_box, st.drawer_is_history, rows)
    };

    clear_container(list_box as *mut GtkContainer);

    if items.is_empty() {
        let msg = if is_history {
            "No history entries found."
        } else {
            "No bookmarks yet. Open the menu and tap the star icon."
        };
        let empty_lbl = gtk_label_new(to_cstring(msg).as_ptr());
        add_css_class(empty_lbl, "muted-label");
        gtk_widget_set_margin_top(empty_lbl, 24);
        gtk_box_pack_start(list_box as *mut GtkBox, empty_lbl, G_FALSE, G_FALSE, 0);
        gtk_widget_show_all(list_box);
        return;
    }

    for (title, url, visits) in items {
        let row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 4);
        add_css_class(row, "drawer-row");

        let open_btn = gtk_button_new();
        gtk_button_set_relief(open_btn as *mut GtkButton, GTK_RELIEF_NONE);
        add_css_class(open_btn, "drawer-open-btn");
        gtk_widget_set_hexpand(open_btn, G_TRUE);

        let text_vbox = gtk_box_new(GTK_ORIENTATION_VERTICAL, 2);
        let t_lbl = gtk_label_new(to_cstring(&title).as_ptr());
        gtk_label_set_xalign(t_lbl as *mut GtkLabel, 0.0);
        gtk_label_set_ellipsize(t_lbl as *mut GtkLabel, PANGO_ELLIPSIZE_END);
        add_css_class(t_lbl, "row-title");

        let host = extract_host_or_url(&url);
        let subtitle = match visits {
            Some(c) if c > 1 => format!("{host} ({c} visits)"),
            _ => host,
        };
        let u_lbl = gtk_label_new(to_cstring(&subtitle).as_ptr());
        gtk_label_set_xalign(u_lbl as *mut GtkLabel, 0.0);
        gtk_label_set_ellipsize(u_lbl as *mut GtkLabel, PANGO_ELLIPSIZE_END);
        add_css_class(u_lbl, "muted-label");

        gtk_box_pack_start(text_vbox as *mut GtkBox, t_lbl, G_FALSE, G_FALSE, 0);
        gtk_box_pack_start(text_vbox as *mut GtkBox, u_lbl, G_FALSE, G_FALSE, 0);
        gtk_container_add(open_btn as *mut GtkContainer, text_vbox);

        connect_signal_owned(
            open_btn as gpointer,
            "clicked",
            Some(std::mem::transmute::<
                unsafe extern "C" fn(*mut GtkButton, gpointer),
                unsafe extern "C" fn(),
            >(on_drawer_open_current)),
            DrawerItemCtx {
                state: Rc::clone(state_rc),
                url: url.clone(),
            },
        );

        let (newtab_btn, _) = make_icon_button("list-add-symbolic", "Open in new tab", 16);
        connect_signal_owned(
            newtab_btn as gpointer,
            "clicked",
            Some(std::mem::transmute::<
                unsafe extern "C" fn(*mut GtkButton, gpointer),
                unsafe extern "C" fn(),
            >(on_drawer_open_new_tab)),
            DrawerItemCtx {
                state: Rc::clone(state_rc),
                url: url.clone(),
            },
        );

        gtk_box_pack_start(row as *mut GtkBox, open_btn, G_TRUE, G_TRUE, 0);
        gtk_box_pack_end(row as *mut GtkBox, newtab_btn, G_FALSE, G_FALSE, 0);

        if !is_history {
            let (del_btn, _) = make_icon_button("window-close-symbolic", "Remove bookmark", 16);
            connect_signal_owned(
                del_btn as gpointer,
                "clicked",
                Some(std::mem::transmute::<
                    unsafe extern "C" fn(*mut GtkButton, gpointer),
                    unsafe extern "C" fn(),
                >(on_drawer_delete_bookmark)),
                DrawerItemCtx {
                    state: Rc::clone(state_rc),
                    url,
                },
            );
            gtk_box_pack_end(row as *mut GtkBox, del_btn, G_FALSE, G_FALSE, 0);
        }

        gtk_box_pack_start(list_box as *mut GtkBox, row, G_FALSE, G_FALSE, 0);
    }

    gtk_widget_show_all(list_box);
}

unsafe fn set_active_zoom(state_rc: &SharedState, delta: Option<f64>) {
    let mut st = state_rc.borrow_mut();
    let active_id = st.active_tab_id;
    let new_zoom = if let Some(d) = delta {
        let cur = st
            .tabs
            .iter()
            .find(|t| t.id == active_id)
            .map(|t| t.zoom_level)
            .unwrap_or(st.storage.settings.zoom_level);
        ((cur + d) * 100.0).round() / 100.0
    } else {
        1.0
    }
    .clamp(MIN_ZOOM, MAX_ZOOM);

    if let Some(tab) = st.tabs.iter_mut().find(|t| t.id == active_id) {
        tab.zoom_level = new_zoom;
        webkit_web_view_set_zoom_level(tab.web_view as *mut WebKitWebView, new_zoom);
    }
    st.storage.settings.zoom_level = new_zoom;
    let _ = st.storage.save_settings();
}

unsafe fn refresh_home_tabs(state_rc: &SharedState) {
    let home_ids: Vec<u64> = {
        let st = state_rc.borrow();
        st.tabs
            .iter()
            .filter(|t| t.is_home)
            .map(|t| t.id)
            .collect()
    };
    for id in home_ids {
        navigate_tab(state_rc, id, HOME_URL);
    }
}

// ============================================================================
// GTK & WebKit C signal callbacks
// ============================================================================

unsafe extern "C" fn on_window_destroy(_widget: *mut GtkWidget, _data: gpointer) {
    gtk_main_quit();
}

unsafe extern "C" fn on_window_size_allocate(
    _widget: *mut GtkWidget,
    allocation: *mut GtkAllocation,
    data: gpointer,
) {
    if allocation.is_null() || data.is_null() {
        return;
    }
    let state_rc = &*(data as *const SharedState);
    let Ok(mut st) = state_rc.try_borrow_mut() else {
        return;
    };
    let width = (*allocation).width;
    st.window_width = width;
    let want_bottom = width < MOBILE_BREAKPOINT_PX;
    if want_bottom == st.is_bottom_bar {
        return;
    }
    st.is_bottom_bar = want_bottom;
    let vbox = st.root_vbox as *mut GtkBox;
    if want_bottom {
        gtk_box_reorder_child(vbox, st.web_stack, 0);
        gtk_box_reorder_child(vbox, st.find_bar, 1);
        gtk_box_reorder_child(vbox, st.progress_bar, 2);
        gtk_box_reorder_child(vbox, st.nav_bar, 3);
        gtk_widget_hide(st.forward_btn);
        gtk_widget_hide(st.reload_btn);
        gtk_popover_set_position(st.menu_popover as *mut GtkPopover, GTK_POS_TOP);
    } else {
        gtk_box_reorder_child(vbox, st.nav_bar, 0);
        gtk_box_reorder_child(vbox, st.progress_bar, 1);
        gtk_box_reorder_child(vbox, st.find_bar, 2);
        gtk_box_reorder_child(vbox, st.web_stack, 3);
        gtk_widget_show(st.forward_btn);
        gtk_widget_show(st.reload_btn);
        gtk_popover_set_position(st.menu_popover as *mut GtkPopover, GTK_POS_BOTTOM);
    }
}

unsafe extern "C" fn on_window_key_press(
    _widget: *mut GtkWidget,
    event: *mut GdkEventKey,
    data: gpointer,
) -> gboolean {
    if event.is_null() || data.is_null() {
        return G_FALSE;
    }
    let state_rc = &*(data as *const SharedState);
    let key = (*event).keyval;
    let mods = (*event).state;
    let ctrl = (mods & GDK_CONTROL_MASK) != 0;
    let shift = (mods & GDK_SHIFT_MASK) != 0;
    let alt = (mods & GDK_MOD1_MASK) != 0;

    if key == GDK_KEY_Escape {
        let (cur_page, find_visible) = {
            let st = state_rc.borrow();
            let page =
                from_c_str(gtk_stack_get_visible_child_name(st.main_stack as *mut GtkStack))
                    .unwrap_or_default();
            let fv = gtk_widget_get_visible(st.find_bar) != 0;
            (page, fv)
        };
        if cur_page != "browser" {
            show_main_page(state_rc, "browser");
            return G_TRUE;
        }
        if find_visible {
            close_find_bar(state_rc);
            return G_TRUE;
        }
        let st = state_rc.borrow();
        if let Some(tab) = st.tabs.iter().find(|t| t.id == st.active_tab_id) {
            webkit_web_view_stop_loading(tab.web_view as *mut WebKitWebView);
        }
        return G_TRUE;
    }

    if shift && (key == GDK_KEY_Return || key == GDK_KEY_KP_Enter) {
        let find_focused = gtk_widget_has_focus(state_rc.borrow().find_entry) != 0;
        if find_focused {
            find_prev_in_active_tab(state_rc);
            return G_TRUE;
        }
    }

    if ctrl && (key == GDK_KEY_f || key == GDK_KEY_F) {
        open_find_bar(state_rc);
        return G_TRUE;
    }
    if ctrl && (key == GDK_KEY_j || key == GDK_KEY_J) {
        open_downloads_page(state_rc);
        return G_TRUE;
    }

    if ctrl && (key == GDK_KEY_l || key == GDK_KEY_L) {
        show_main_page(state_rc, "browser");
        let entry = state_rc.borrow().url_entry;
        gtk_widget_grab_focus(entry);
        gtk_editable_select_region(entry as *mut GtkEditable, 0, -1);
        return G_TRUE;
    }
    if ctrl && shift && (key == GDK_KEY_p || key == GDK_KEY_P) {
        create_tab(state_rc, HOME_URL, true, true);
        show_main_page(state_rc, "browser");
        return G_TRUE;
    }
    if ctrl && (key == GDK_KEY_t || key == GDK_KEY_T) {
        create_tab(state_rc, HOME_URL, false, true);
        show_main_page(state_rc, "browser");
        return G_TRUE;
    }
    if ctrl && (key == GDK_KEY_w || key == GDK_KEY_W) {
        let active_id = state_rc.borrow().active_tab_id;
        close_tab(state_rc, active_id);
        return G_TRUE;
    }
    if (ctrl && (key == GDK_KEY_r || key == GDK_KEY_R)) || key == GDK_KEY_F5 {
        let st = state_rc.borrow();
        if let Some(tab) = st.tabs.iter().find(|t| t.id == st.active_tab_id) {
            if !tab.is_home {
                webkit_web_view_reload(tab.web_view as *mut WebKitWebView);
            }
        }
        return G_TRUE;
    }
    if alt && key == GDK_KEY_Left {
        let st = state_rc.borrow();
        if let Some(tab) = st.tabs.iter().find(|t| t.id == st.active_tab_id) {
            webkit_web_view_go_back(tab.web_view as *mut WebKitWebView);
        }
        return G_TRUE;
    }
    if alt && key == GDK_KEY_Right {
        let st = state_rc.borrow();
        if let Some(tab) = st.tabs.iter().find(|t| t.id == st.active_tab_id) {
            webkit_web_view_go_forward(tab.web_view as *mut WebKitWebView);
        }
        return G_TRUE;
    }
    if ctrl && (key == GDK_KEY_plus || key == GDK_KEY_equal) {
        set_active_zoom(state_rc, Some(0.1));
        return G_TRUE;
    }
    if ctrl && key == GDK_KEY_minus {
        set_active_zoom(state_rc, Some(-0.1));
        return G_TRUE;
    }
    if ctrl && key == GDK_KEY_0 {
        set_active_zoom(state_rc, None);
        return G_TRUE;
    }
    if ctrl && (key == GDK_KEY_d || key == GDK_KEY_D) {
        toggle_active_bookmark(state_rc);
        return G_TRUE;
    }
    if ctrl && (key == GDK_KEY_b || key == GDK_KEY_B) {
        open_drawer_page(state_rc, false);
        return G_TRUE;
    }
    if ctrl && (key == GDK_KEY_h || key == GDK_KEY_H) {
        open_drawer_page(state_rc, true);
        return G_TRUE;
    }

    G_FALSE
}

unsafe extern "C" fn on_return_to_browser(_btn: *mut GtkButton, data: gpointer) {
    let state_rc = &*(data as *const SharedState);
    show_main_page(state_rc, "browser");
}

unsafe extern "C" fn on_back_clicked(_btn: *mut GtkButton, data: gpointer) {
    let state_rc = &*(data as *const SharedState);
    let st = state_rc.borrow();
    if let Some(tab) = st.tabs.iter().find(|t| t.id == st.active_tab_id) {
        webkit_web_view_go_back(tab.web_view as *mut WebKitWebView);
    }
}

unsafe extern "C" fn on_forward_clicked(_btn: *mut GtkButton, data: gpointer) {
    let state_rc = &*(data as *const SharedState);
    let st = state_rc.borrow();
    if let Some(tab) = st.tabs.iter().find(|t| t.id == st.active_tab_id) {
        webkit_web_view_go_forward(tab.web_view as *mut WebKitWebView);
    }
}

unsafe extern "C" fn on_menu_forward_clicked(btn: *mut GtkButton, data: gpointer) {
    let state_rc = &*(data as *const SharedState);
    let popover = state_rc.borrow().menu_popover;
    gtk_popover_popdown(popover as *mut GtkPopover);
    on_forward_clicked(btn, data);
}

unsafe extern "C" fn on_reload_clicked(_btn: *mut GtkButton, data: gpointer) {
    let state_rc = &*(data as *const SharedState);
    let (active_id, is_home, is_loading, wv) = {
        let st = state_rc.borrow();
        match st.tabs.iter().find(|t| t.id == st.active_tab_id) {
            Some(t) => (t.id, t.is_home, t.is_loading, t.web_view as *mut WebKitWebView),
            None => return,
        }
    };
    if is_loading {
        webkit_web_view_stop_loading(wv);
    } else if is_home {
        navigate_tab(state_rc, active_id, HOME_URL);
    } else {
        webkit_web_view_reload(wv);
    }
}

unsafe extern "C" fn on_menu_reload_clicked(btn: *mut GtkButton, data: gpointer) {
    let state_rc = &*(data as *const SharedState);
    let popover = state_rc.borrow().menu_popover;
    gtk_popover_popdown(popover as *mut GtkPopover);
    on_reload_clicked(btn, data);
}

unsafe extern "C" fn on_url_activate(entry: *mut GtkEntry, data: gpointer) {
    let state_rc = &*(data as *const SharedState);
    let text = from_c_str(gtk_entry_get_text(entry)).unwrap_or_default();
    let (active_id, wv) = {
        let st = state_rc.borrow();
        let wv = st
            .tabs
            .iter()
            .find(|t| t.id == st.active_tab_id)
            .map(|t| t.web_view);
        (st.active_tab_id, wv)
    };
    navigate_tab(state_rc, active_id, &text);
    if let Some(widget) = wv {
        gtk_widget_grab_focus(widget);
    }
}

unsafe extern "C" fn on_tabs_clicked(_btn: *mut GtkButton, data: gpointer) {
    let state_rc = &*(data as *const SharedState);
    capture_active_tab_snapshot(state_rc);
    rebuild_tabs_page(state_rc);
    show_main_page(state_rc, "tabs");
}

unsafe extern "C" fn on_menu_clicked(_btn: *mut GtkButton, data: gpointer) {
    let state_rc = &*(data as *const SharedState);
    rebuild_menu_popover(state_rc);
    let popover = state_rc.borrow().menu_popover;
    gtk_popover_popup(popover as *mut GtkPopover);
}

unsafe extern "C" fn on_new_tab_clicked(_btn: *mut GtkButton, data: gpointer) {
    let state_rc = &*(data as *const SharedState);
    capture_active_tab_snapshot(state_rc);
    create_tab(state_rc, HOME_URL, false, true);
    show_main_page(state_rc, "browser");
}

unsafe extern "C" fn on_new_private_tab_clicked(_btn: *mut GtkButton, data: gpointer) {
    let state_rc = &*(data as *const SharedState);
    capture_active_tab_snapshot(state_rc);
    create_tab(state_rc, HOME_URL, true, true);
    show_main_page(state_rc, "browser");
}

unsafe extern "C" fn on_menu_new_tab_clicked(_btn: *mut GtkButton, data: gpointer) {
    let state_rc = &*(data as *const SharedState);
    let popover = state_rc.borrow().menu_popover;
    gtk_popover_popdown(popover as *mut GtkPopover);
    capture_active_tab_snapshot(state_rc);
    create_tab(state_rc, HOME_URL, false, true);
    show_main_page(state_rc, "browser");
}

unsafe extern "C" fn on_menu_new_private_tab_clicked(_btn: *mut GtkButton, data: gpointer) {
    let state_rc = &*(data as *const SharedState);
    let popover = state_rc.borrow().menu_popover;
    gtk_popover_popdown(popover as *mut GtkPopover);
    capture_active_tab_snapshot(state_rc);
    create_tab(state_rc, HOME_URL, true, true);
    show_main_page(state_rc, "browser");
}

unsafe extern "C" fn on_tab_select_clicked(_btn: *mut GtkButton, data: gpointer) {
    let ctx = &*(data as *const TabCallbackCtx);
    switch_to_tab(&ctx.state, ctx.tab_id);
}

unsafe extern "C" fn on_tab_close_clicked(_btn: *mut GtkButton, data: gpointer) {
    let ctx = &*(data as *const TabCallbackCtx);
    let state = Rc::clone(&ctx.state);
    let tab_id = ctx.tab_id;
    close_tab(&state, tab_id);
    rebuild_tabs_page(&state);
}

unsafe fn toggle_active_bookmark(state_rc: &SharedState) {
    {
        let mut st = state_rc.borrow_mut();
        let active_id = st.active_tab_id;
        let active_info = st
            .tabs
            .iter()
            .find(|t| t.id == active_id && !t.is_home && !t.url.is_empty())
            .map(|t| (t.url.clone(), t.title.clone()));
        if let Some((url, title)) = active_info {
            st.storage.toggle_bookmark(&url, &title);
        }
    }
    refresh_home_tabs(state_rc);
}

unsafe extern "C" fn on_toggle_bookmark_clicked(_btn: *mut GtkButton, data: gpointer) {
    let state_rc = &*(data as *const SharedState);
    let popover = state_rc.borrow().menu_popover;
    gtk_popover_popdown(popover as *mut GtkPopover);
    toggle_active_bookmark(state_rc);
}

unsafe extern "C" fn on_open_bookmarks_clicked(_btn: *mut GtkButton, data: gpointer) {
    let state_rc = &*(data as *const SharedState);
    let popover = state_rc.borrow().menu_popover;
    gtk_popover_popdown(popover as *mut GtkPopover);
    open_drawer_page(state_rc, false);
}

unsafe extern "C" fn on_open_history_clicked(_btn: *mut GtkButton, data: gpointer) {
    let state_rc = &*(data as *const SharedState);
    let popover = state_rc.borrow().menu_popover;
    gtk_popover_popdown(popover as *mut GtkPopover);
    open_drawer_page(state_rc, true);
}

unsafe extern "C" fn on_home_clicked(_btn: *mut GtkButton, data: gpointer) {
    let state_rc = &*(data as *const SharedState);
    let (popover, active_id) = {
        let st = state_rc.borrow();
        (st.menu_popover, st.active_tab_id)
    };
    gtk_popover_popdown(popover as *mut GtkPopover);
    show_main_page(state_rc, "browser");
    navigate_tab(state_rc, active_id, HOME_URL);
}

unsafe extern "C" fn on_adblock_toggled(toggle: *mut GtkToggleButton, data: gpointer) {
    let state_rc = &*(data as *const SharedState);
    let enabled = gtk_toggle_button_get_active(toggle) != 0;
    {
        let mut st = state_rc.borrow_mut();
        st.storage.settings.adblock_enabled = enabled;
        let _ = st.storage.save_settings();
        for tab in &st.tabs {
            adblock::apply_to_user_content_manager(tab.ucm, enabled);
        }
    }
    refresh_home_tabs(state_rc);
}

unsafe extern "C" fn on_desktop_mode_toggled(toggle: *mut GtkToggleButton, data: gpointer) {
    let state_rc = &*(data as *const SharedState);
    let desktop = gtk_toggle_button_get_active(toggle) != 0;
    let reload_target: Option<*mut WebKitWebView> = {
        let mut st = state_rc.borrow_mut();
        st.storage.settings.desktop_mode = desktop;
        let _ = st.storage.save_settings();
        let ua = to_cstring(st.storage.settings.active_user_agent());
        let active_id = st.active_tab_id;
        let mut active_wv = None;
        for tab in &st.tabs {
            let wv = tab.web_view as *mut WebKitWebView;
            let settings = webkit_web_view_get_settings(wv);
            if !settings.is_null() {
                webkit_settings_set_user_agent(settings, ua.as_ptr());
            }
            if tab.id == active_id && !tab.is_home {
                active_wv = Some(wv);
            }
        }
        active_wv
    };
    if let Some(wv) = reload_target {
        webkit_web_view_reload(wv);
    }
}

unsafe extern "C" fn on_search_engine_changed(combo: *mut GtkComboBox, data: gpointer) {
    let state_rc = &*(data as *const SharedState);
    let idx = gtk_combo_box_get_active(combo);
    if idx < 0 {
        return;
    }
    let engine = SearchEngine::from_index(idx as usize);
    {
        let mut st = state_rc.borrow_mut();
        if st.storage.settings.search_engine == engine {
            return;
        }
        st.storage.settings.search_engine = engine;
        let _ = st.storage.save_settings();
    }
    refresh_home_tabs(state_rc);
}

unsafe extern "C" fn on_zoom_out_clicked(_btn: *mut GtkButton, data: gpointer) {
    let state_rc = &*(data as *const SharedState);
    set_active_zoom(state_rc, Some(-0.1));
    rebuild_menu_popover(state_rc);
}

unsafe extern "C" fn on_zoom_reset_clicked(_btn: *mut GtkButton, data: gpointer) {
    let state_rc = &*(data as *const SharedState);
    set_active_zoom(state_rc, None);
    rebuild_menu_popover(state_rc);
}

unsafe extern "C" fn on_zoom_in_clicked(_btn: *mut GtkButton, data: gpointer) {
    let state_rc = &*(data as *const SharedState);
    set_active_zoom(state_rc, Some(0.1));
    rebuild_menu_popover(state_rc);
}

unsafe extern "C" fn on_clear_data_clicked(_btn: *mut GtkButton, data: gpointer) {
    let state_rc = &*(data as *const SharedState);
    let (popover, dm) = {
        let mut st = state_rc.borrow_mut();
        st.storage.clear_history();
        (st.menu_popover, st.data_manager)
    };
    if !dm.is_null() {
        webkit_website_data_manager_clear(
            dm,
            WEBKIT_WEBSITE_DATA_ALL,
            0,
            ptr::null_mut(),
            None,
            ptr::null_mut(),
        );
    }
    gtk_popover_popdown(popover as *mut GtkPopover);
    refresh_home_tabs(state_rc);
}

unsafe extern "C" fn on_drawer_open_current(_btn: *mut GtkButton, data: gpointer) {
    let ctx = &*(data as *const DrawerItemCtx);
    let state = Rc::clone(&ctx.state);
    let url = ctx.url.clone();
    let active_id = state.borrow().active_tab_id;
    show_main_page(&state, "browser");
    navigate_tab(&state, active_id, &url);
}

unsafe extern "C" fn on_drawer_open_new_tab(_btn: *mut GtkButton, data: gpointer) {
    let ctx = &*(data as *const DrawerItemCtx);
    let state = Rc::clone(&ctx.state);
    let url = ctx.url.clone();
    create_tab(&state, &url, false, true);
    show_main_page(&state, "browser");
}

unsafe extern "C" fn on_drawer_delete_bookmark(_btn: *mut GtkButton, data: gpointer) {
    let ctx = &*(data as *const DrawerItemCtx);
    let state = Rc::clone(&ctx.state);
    let url = ctx.url.clone();
    let search_entry = state.borrow().drawer_search_entry;
    state.borrow_mut().storage.remove_bookmark(&url);
    let query = from_c_str(gtk_entry_get_text(search_entry as *mut GtkEntry)).unwrap_or_default();
    populate_drawer_list(&state, &query);
    refresh_home_tabs(&state);
}

unsafe extern "C" fn on_drawer_search_changed(editable: *mut GtkEditable, data: gpointer) {
    let state_rc = &*(data as *const SharedState);
    let query = from_c_str(gtk_entry_get_text(editable as *mut GtkEntry)).unwrap_or_default();
    populate_drawer_list(state_rc, &query);
}

unsafe extern "C" fn on_drawer_clear_history(_btn: *mut GtkButton, data: gpointer) {
    let state_rc = &*(data as *const SharedState);
    state_rc.borrow_mut().storage.clear_history();
    populate_drawer_list(state_rc, "");
    refresh_home_tabs(state_rc);
}

unsafe extern "C" fn on_webview_load_changed(
    web_view: *mut WebKitWebView,
    load_event: gint,
    data: gpointer,
) {
    let ctx = &*(data as *const TabCallbackCtx);
    let uri = from_c_str(webkit_web_view_get_uri(web_view)).unwrap_or_default();
    let title = from_c_str(webkit_web_view_get_title(web_view)).unwrap_or_default();

    let mut is_active = false;
    {
        let Ok(mut st) = ctx.state.try_borrow_mut() else {
            return;
        };
        let active_id = st.active_tab_id;
        let mut record_history: Option<(String, String)> = None;

        if let Some(tab) = st.tabs.iter_mut().find(|t| t.id == ctx.tab_id) {
            is_active = tab.id == active_id;
            let internal_home = is_internal_home_uri(&uri);
            let internal_err = uri == ERROR_BASE_URI;
            match load_event {
                WEBKIT_LOAD_STARTED => {
                    tab.is_loading = true;
                    tab.progress = 0.08;
                    if !uri.is_empty() && !internal_home && !internal_err && uri != "about:blank" {
                        tab.is_home = false;
                        tab.url = uri.clone();
                    }
                }
                WEBKIT_LOAD_REDIRECTED | WEBKIT_LOAD_COMMITTED => {
                    if !uri.is_empty() && !internal_err {
                        if internal_home {
                            tab.is_home = true;
                            tab.url = HOME_URL.to_string();
                        } else if uri != "about:blank" {
                            tab.is_home = false;
                            tab.url = uri.clone();
                            if !tab.is_private && load_event == WEBKIT_LOAD_COMMITTED {
                                record_history = Some((uri.clone(), title.clone()));
                            }
                        }
                    }
                }
                WEBKIT_LOAD_FINISHED => {
                    tab.is_loading = false;
                    tab.loading_home_html = false;
                    tab.progress = 1.0;
                    if !uri.is_empty() && !internal_err {
                        if internal_home {
                            tab.is_home = true;
                            tab.url = HOME_URL.to_string();
                        } else if uri != "about:blank" {
                            tab.is_home = false;
                            tab.url = uri.clone();
                        }
                    }
                    if !title.is_empty() && !internal_err {
                        tab.title = title.clone();
                        if !tab.is_private && !tab.is_home && !is_internal_uri(&tab.url) {
                            record_history = Some((tab.url.clone(), title.clone()));
                        }
                    }
                }
                _ => {}
            }
        }

        if let Some((h_url, h_title)) = record_history {
            if load_event == WEBKIT_LOAD_COMMITTED {
                st.storage.record_visit(&h_url, &h_title);
            } else {
                st.storage.update_history_title(&h_url, &h_title);
            }
        }
    }

    if is_active {
        sync_toolbar(&ctx.state, load_event == WEBKIT_LOAD_COMMITTED);
        if load_event == WEBKIT_LOAD_FINISHED {
            capture_active_tab_snapshot(&ctx.state);
        }
    }
}

unsafe extern "C" fn on_webview_title_changed(
    web_view: *mut WebKitWebView,
    _pspec: *mut GParamSpec,
    data: gpointer,
) {
    let ctx = &*(data as *const TabCallbackCtx);
    let title = from_c_str(webkit_web_view_get_title(web_view)).unwrap_or_default();
    if title.is_empty() {
        return;
    }
    let mut is_active = false;
    {
        let Ok(mut st) = ctx.state.try_borrow_mut() else {
            return;
        };
        let active_id = st.active_tab_id;
        let mut update_hist: Option<String> = None;
        if let Some(tab) = st.tabs.iter_mut().find(|t| t.id == ctx.tab_id) {
            tab.title = title.clone();
            is_active = tab.id == active_id;
            if !tab.is_private && !tab.is_home {
                update_hist = Some(tab.url.clone());
            }
        }
        if let Some(url) = update_hist {
            st.storage.update_history_title(&url, &title);
        }
    }
    if is_active {
        sync_toolbar(&ctx.state, false);
    }
}

unsafe extern "C" fn on_webview_uri_changed(
    web_view: *mut WebKitWebView,
    _pspec: *mut GParamSpec,
    data: gpointer,
) {
    let ctx = &*(data as *const TabCallbackCtx);
    let uri = from_c_str(webkit_web_view_get_uri(web_view)).unwrap_or_default();
    if uri.is_empty() || uri == ERROR_BASE_URI || uri == "about:blank" {
        return;
    }
    let mut is_active = false;
    {
        let Ok(mut st) = ctx.state.try_borrow_mut() else {
            return;
        };
        let active_id = st.active_tab_id;
        if let Some(tab) = st.tabs.iter_mut().find(|t| t.id == ctx.tab_id) {
            if is_internal_home_uri(&uri) {
                tab.is_home = true;
                tab.url = HOME_URL.to_string();
            } else {
                tab.is_home = false;
                tab.url = uri;
            }
            is_active = tab.id == active_id;
        }
    }
    if is_active {
        sync_toolbar(&ctx.state, false);
    }
}

unsafe extern "C" fn on_webview_progress_changed(
    web_view: *mut WebKitWebView,
    _pspec: *mut GParamSpec,
    data: gpointer,
) {
    let ctx = &*(data as *const TabCallbackCtx);
    let progress = webkit_web_view_get_estimated_load_progress(web_view);
    let mut is_active = false;
    {
        let Ok(mut st) = ctx.state.try_borrow_mut() else {
            return;
        };
        let active_id = st.active_tab_id;
        if let Some(tab) = st.tabs.iter_mut().find(|t| t.id == ctx.tab_id) {
            tab.progress = progress;
            is_active = tab.id == active_id;
        }
    }
    if is_active {
        sync_toolbar(&ctx.state, false);
    }
}

unsafe extern "C" fn on_idle_load_home(user_data: gpointer) -> gboolean {
    let ctx = Box::from_raw(user_data as *mut IdleHomeCtx);
    navigate_tab(&ctx.state, ctx.tab_id, HOME_URL);
    G_FALSE
}

unsafe extern "C" fn on_webview_decide_policy(
    _web_view: *mut WebKitWebView,
    decision: *mut WebKitPolicyDecision,
    decision_type: gint,
    data: gpointer,
) -> gboolean {
    if decision.is_null() || data.is_null() {
        return G_FALSE;
    }
    let ctx = &*(data as *const TabCallbackCtx);

    if decision_type == WEBKIT_POLICY_DECISION_TYPE_RESPONSE {
        let resp = decision as *mut WebKitResponsePolicyDecision;
        if webkit_response_policy_decision_is_mime_type_supported(resp) == 0 {
            webkit_policy_decision_download(decision);
            return G_TRUE;
        }
        return G_FALSE;
    }

    if decision_type == WEBKIT_POLICY_DECISION_TYPE_NEW_WINDOW_ACTION {
        let nav = webkit_navigation_policy_decision_get_navigation_action(
            decision as *mut WebKitNavigationPolicyDecision,
        );
        if !nav.is_null() {
            let req = webkit_navigation_action_get_request(nav);
            if !req.is_null() {
                if let Some(uri) = from_c_str(webkit_uri_request_get_uri(req)) {
                    let is_private = ctx
                        .state
                        .borrow()
                        .tabs
                        .iter()
                        .find(|t| t.id == ctx.tab_id)
                        .map(|t| t.is_private)
                        .unwrap_or(false);
                    create_tab(&ctx.state, &uri, is_private, true);
                    webkit_policy_decision_ignore(decision);
                    return G_TRUE;
                }
            }
        }
        return G_FALSE;
    }

    if decision_type == WEBKIT_POLICY_DECISION_TYPE_NAVIGATION_ACTION {
        let nav = webkit_navigation_policy_decision_get_navigation_action(
            decision as *mut WebKitNavigationPolicyDecision,
        );
        if nav.is_null() {
            return G_FALSE;
        }
        let req = webkit_navigation_action_get_request(nav);
        if req.is_null() {
            return G_FALSE;
        }
        let Some(uri) = from_c_str(webkit_uri_request_get_uri(req)) else {
            return G_FALSE;
        };

        if uri == HOME_BASE_URI || uri == ERROR_BASE_URI || uri == "about:blank" {
            return G_FALSE;
        }

        if uri == HOME_URL {
            let already_home = ctx
                .state
                .borrow()
                .tabs
                .iter()
                .find(|t| t.id == ctx.tab_id)
                .map(|t| t.loading_home_html)
                .unwrap_or(false);
            if already_home {
                return G_FALSE;
            }
            webkit_policy_decision_ignore(decision);
            let idle = Box::into_raw(Box::new(IdleHomeCtx {
                state: Rc::clone(&ctx.state),
                tab_id: ctx.tab_id,
            })) as gpointer;
            g_idle_add(Some(on_idle_load_home), idle);
            return G_TRUE;
        }

        let adblock_on = ctx.state.borrow().storage.settings.adblock_enabled;
        if adblock_on && !is_internal_uri(&uri) && adblock::is_blocked_url(&uri) {
            webkit_policy_decision_ignore(decision);
            return G_TRUE;
        }
    }

    G_FALSE
}

unsafe extern "C" fn on_webview_create(
    _web_view: *mut WebKitWebView,
    nav_action: *mut WebKitNavigationAction,
    data: gpointer,
) -> *mut GtkWidget {
    if !nav_action.is_null() && !data.is_null() {
        let ctx = &*(data as *const TabCallbackCtx);
        let req = webkit_navigation_action_get_request(nav_action);
        if !req.is_null() {
            if let Some(uri) = from_c_str(webkit_uri_request_get_uri(req)) {
                let is_private = ctx
                    .state
                    .borrow()
                    .tabs
                    .iter()
                    .find(|t| t.id == ctx.tab_id)
                    .map(|t| t.is_private)
                    .unwrap_or(false);
                create_tab(&ctx.state, &uri, is_private, true);
            }
        }
    }
    ptr::null_mut()
}

const WEBKIT_POLICY_ERROR_FRAME_LOAD_INTERRUPTED: gint = 102;
const WEBKIT_PLUGIN_ERROR_WILL_HANDLE_LOAD: gint = 204;

unsafe extern "C" fn on_webview_load_failed(
    web_view: *mut WebKitWebView,
    _load_event: gint,
    failing_uri: *const c_char,
    error: *mut GError,
    _data: gpointer,
) -> gboolean {
    if !error.is_null() {
        let code = (*error).code;
        if code == WEBKIT_NETWORK_ERROR_CANCELLED
            || code == WEBKIT_POLICY_ERROR_FRAME_LOAD_INTERRUPTED
            || code == WEBKIT_PLUGIN_ERROR_WILL_HANDLE_LOAD
        {
            return G_TRUE;
        }
    }
    let uri = from_c_str(failing_uri).unwrap_or_default();
    if uri.is_empty() || is_internal_uri(&uri) {
        return G_TRUE;
    }
    let msg = if !error.is_null() {
        from_c_str((*error).message).unwrap_or_else(|| "Network or load error".to_string())
    } else {
        "Unable to load page".to_string()
    };

    let html = render_error_page(&uri, &msg);
    let c_html = to_cstring(&html);
    let c_base = to_cstring(ERROR_BASE_URI);
    webkit_web_view_load_html(web_view, c_html.as_ptr(), c_base.as_ptr());
    G_TRUE
}

// ============================================================================
// Find in Page (WebKitFindController)
// ============================================================================

fn format_find_match_label(count: u32, max_matches: u32) -> String {
    if count == 0 {
        "No matches".to_string()
    } else if count >= max_matches {
        format!("{max_matches}+ found")
    } else {
        format!("{count} found")
    }
}

unsafe fn active_find_controller(state_rc: &SharedState) -> Option<*mut WebKitFindController> {
    let st = state_rc.borrow();
    let wv = st
        .tabs
        .iter()
        .find(|t| t.id == st.active_tab_id)
        .map(|t| t.web_view as *mut WebKitWebView)?;
    let ctrl = webkit_web_view_get_find_controller(wv);
    if ctrl.is_null() {
        None
    } else {
        Some(ctrl)
    }
}

unsafe fn set_find_status(state_rc: &SharedState, text: &str, no_match: bool) {
    let lbl = state_rc.borrow().find_status_lbl;
    gtk_label_set_text(lbl as *mut GtkLabel, to_cstring(text).as_ptr());
    set_css_class(lbl, "find-no-match", no_match);
}

unsafe fn open_find_bar(state_rc: &SharedState) {
    show_main_page(state_rc, "browser");
    let (find_bar, find_entry) = {
        let st = state_rc.borrow();
        (st.find_bar, st.find_entry)
    };
    gtk_widget_show(find_bar);
    gtk_widget_grab_focus(find_entry);
    gtk_editable_select_region(find_entry as *mut GtkEditable, 0, -1);
    let current = from_c_str(gtk_entry_get_text(find_entry as *mut GtkEntry)).unwrap_or_default();
    if !current.is_empty() {
        trigger_find_in_active_tab(state_rc);
    } else {
        set_find_status(state_rc, "", false);
    }
}

unsafe fn close_find_bar(state_rc: &SharedState) {
    let (find_bar, active_wv, web_views) = {
        let st = state_rc.borrow();
        let active_wv = st
            .tabs
            .iter()
            .find(|t| t.id == st.active_tab_id)
            .map(|t| t.web_view);
        let wvs: Vec<*mut WebKitWebView> = st
            .tabs
            .iter()
            .map(|t| t.web_view as *mut WebKitWebView)
            .collect();
        (st.find_bar, active_wv, wvs)
    };
    for wv in web_views {
        let ctrl = webkit_web_view_get_find_controller(wv);
        if !ctrl.is_null() {
            webkit_find_controller_search_finish(ctrl);
        }
    }
    gtk_widget_hide(find_bar);
    set_find_status(state_rc, "", false);
    if let Some(wv) = active_wv {
        gtk_widget_grab_focus(wv);
    }
}

unsafe fn trigger_find_in_active_tab(state_rc: &SharedState) {
    let query = {
        let entry = state_rc.borrow().find_entry;
        from_c_str(gtk_entry_get_text(entry as *mut GtkEntry)).unwrap_or_default()
    };
    let Some(ctrl) = active_find_controller(state_rc) else {
        return;
    };
    if query.is_empty() {
        webkit_find_controller_search_finish(ctrl);
        set_find_status(state_rc, "", false);
        return;
    }
    set_find_status(state_rc, "0", false);
    let c_query = to_cstring(&query);
    webkit_find_controller_search(ctrl, c_query.as_ptr(), FIND_OPTIONS, MAX_FIND_MATCHES);
    webkit_find_controller_count_matches(ctrl, c_query.as_ptr(), FIND_OPTIONS, MAX_FIND_MATCHES);
}

unsafe fn find_next_in_active_tab(state_rc: &SharedState) {
    let query = {
        let entry = state_rc.borrow().find_entry;
        from_c_str(gtk_entry_get_text(entry as *mut GtkEntry)).unwrap_or_default()
    };
    if query.is_empty() {
        return;
    }
    if let Some(ctrl) = active_find_controller(state_rc) {
        webkit_find_controller_search_next(ctrl);
    }
}

unsafe fn find_prev_in_active_tab(state_rc: &SharedState) {
    let query = {
        let entry = state_rc.borrow().find_entry;
        from_c_str(gtk_entry_get_text(entry as *mut GtkEntry)).unwrap_or_default()
    };
    if query.is_empty() {
        return;
    }
    if let Some(ctrl) = active_find_controller(state_rc) {
        webkit_find_controller_search_previous(ctrl);
    }
}

unsafe extern "C" fn on_menu_find_clicked(_btn: *mut GtkButton, data: gpointer) {
    let state_rc = &*(data as *const SharedState);
    let popover = state_rc.borrow().menu_popover;
    gtk_popover_popdown(popover as *mut GtkPopover);
    open_find_bar(state_rc);
}

unsafe extern "C" fn on_find_entry_changed(_editable: *mut GtkEditable, data: gpointer) {
    let state_rc = &*(data as *const SharedState);
    trigger_find_in_active_tab(state_rc);
}

unsafe extern "C" fn on_find_entry_activate(_entry: *mut GtkEntry, data: gpointer) {
    let state_rc = &*(data as *const SharedState);
    find_next_in_active_tab(state_rc);
}

unsafe extern "C" fn on_find_next_clicked(_btn: *mut GtkButton, data: gpointer) {
    let state_rc = &*(data as *const SharedState);
    find_next_in_active_tab(state_rc);
}

unsafe extern "C" fn on_find_prev_clicked(_btn: *mut GtkButton, data: gpointer) {
    let state_rc = &*(data as *const SharedState);
    find_prev_in_active_tab(state_rc);
}

unsafe extern "C" fn on_find_close_clicked(_btn: *mut GtkButton, data: gpointer) {
    let state_rc = &*(data as *const SharedState);
    close_find_bar(state_rc);
}

unsafe extern "C" fn on_find_counted_matches(
    _ctrl: *mut WebKitFindController,
    match_count: guint,
    data: gpointer,
) {
    if data.is_null() {
        return;
    }
    let ctx = &*(data as *const TabCallbackCtx);
    let is_active = ctx
        .state
        .try_borrow()
        .map(|st| st.active_tab_id == ctx.tab_id)
        .unwrap_or(false);
    if !is_active {
        return;
    }
    let label = format_find_match_label(match_count, MAX_FIND_MATCHES);
    set_find_status(&ctx.state, &label, match_count == 0);
}

unsafe extern "C" fn on_find_found_text(
    _ctrl: *mut WebKitFindController,
    match_count: guint,
    data: gpointer,
) {
    if data.is_null() {
        return;
    }
    let ctx = &*(data as *const TabCallbackCtx);
    let is_active = ctx
        .state
        .try_borrow()
        .map(|st| st.active_tab_id == ctx.tab_id)
        .unwrap_or(false);
    if !is_active {
        return;
    }
    if match_count > 0 {
        let label = format_find_match_label(match_count, MAX_FIND_MATCHES);
        set_find_status(&ctx.state, &label, false);
    }
}

unsafe extern "C" fn on_find_failed(_ctrl: *mut WebKitFindController, data: gpointer) {
    if data.is_null() {
        return;
    }
    let ctx = &*(data as *const TabCallbackCtx);
    let is_active = ctx
        .state
        .try_borrow()
        .map(|st| st.active_tab_id == ctx.tab_id)
        .unwrap_or(false);
    if !is_active {
        return;
    }
    set_find_status(&ctx.state, "No matches", true);
}

// ============================================================================
// Downloads Manager (WebKitDownload)
// ============================================================================

fn format_downloads_menu_label(active_count: usize) -> String {
    if active_count > 0 {
        format!("Downloads ({active_count} active)")
    } else {
        "Downloads".to_string()
    }
}

fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

fn sanitize_download_filename(suggested: &str, fallback_url: &str) -> String {
    let extract_leaf = |raw: &str| -> String {
        let without_query = raw.split(['?', '#']).next().unwrap_or(raw);
        let leaf = without_query.rsplit(['/', '\\']).next().unwrap_or("");
        leaf.chars()
            .filter(|c| !c.is_control() && *c != '/' && *c != '\\')
            .collect::<String>()
            .trim()
            .to_string()
    };

    let candidate = extract_leaf(suggested);
    if !candidate.is_empty() && candidate != "." && candidate != ".." {
        return candidate;
    }

    let from_url = extract_leaf(fallback_url);
    if !from_url.is_empty() && from_url != "." && from_url != ".." {
        return from_url;
    }

    "download".to_string()
}

fn split_filename_stem_ext(filename: &str) -> (&str, &str) {
    if let Some(dot) = filename.rfind('.') {
        if dot > 0 && dot + 1 < filename.len() {
            return (&filename[..dot], &filename[dot..]);
        }
    }
    (filename, "")
}

fn pick_unique_download_path(
    dir: &Path,
    filename: &str,
    reserved: &[PathBuf],
) -> (String, PathBuf) {
    let initial = dir.join(filename);
    if !initial.exists() && !reserved.iter().any(|p| p == &initial) {
        return (filename.to_string(), initial);
    }

    let (stem, ext) = split_filename_stem_ext(filename);
    for idx in 1..10_000u32 {
        let candidate_name = format!("{stem} ({idx}){ext}");
        let candidate_path = dir.join(&candidate_name);
        if !candidate_path.exists() && !reserved.iter().any(|p| p == &candidate_path) {
            return (candidate_name, candidate_path);
        }
    }

    (filename.to_string(), initial)
}

unsafe fn resolve_downloads_dir() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_DOWNLOAD_DIR") {
        let trimmed = xdg.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            let _ = fs::create_dir_all(&p);
            return p;
        }
    }
    if let Some(glib_dir) = from_c_str(g_get_user_special_dir(G_USER_DIRECTORY_DOWNLOAD)) {
        let trimmed = glib_dir.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            let _ = fs::create_dir_all(&p);
            return p;
        }
    }
    let fallback = std::env::var("HOME")
        .map(|h| PathBuf::from(h).join("Downloads"))
        .unwrap_or_else(|_| PathBuf::from("/tmp/Downloads"));
    let _ = fs::create_dir_all(&fallback);
    fallback
}

fn spawn_xdg_open(path: &Path) {
    let _ = Command::new("xdg-open")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

unsafe fn open_downloads_page(state_rc: &SharedState) {
    rebuild_downloads_page(state_rc);
    show_main_page(state_rc, "downloads");
}

unsafe fn refresh_downloads_if_visible(state_rc: &SharedState, throttle: bool) {
    let should_rebuild = {
        let Ok(mut st) = state_rc.try_borrow_mut() else {
            return;
        };
        let visible = from_c_str(gtk_stack_get_visible_child_name(
            st.main_stack as *mut GtkStack,
        ))
        .as_deref()
            == Some("downloads");
        if !visible {
            return;
        }
        let now = Instant::now();
        if throttle {
            if let Some(last) = st.last_downloads_ui_refresh {
                if now.duration_since(last) < DOWNLOAD_UI_THROTTLE {
                    return;
                }
            }
        }
        st.last_downloads_ui_refresh = Some(now);
        true
    };
    if should_rebuild {
        rebuild_downloads_page(state_rc);
    }
}

unsafe fn rebuild_downloads_page(state_rc: &SharedState) {
    let (title_lbl, clear_btn, list_box, items) = {
        let st = state_rc.borrow();
        let snapshot: Vec<(u64, String, PathBuf, String, f64, u64, DownloadStatus)> = st
            .downloads
            .iter()
            .rev()
            .map(|d| {
                (
                    d.id,
                    d.filename.clone(),
                    d.dest_path.clone(),
                    d.url.clone(),
                    d.progress,
                    d.received_bytes,
                    d.status.clone(),
                )
            })
            .collect();
        (
            st.downloads_title_lbl,
            st.downloads_clear_btn,
            st.downloads_list_box,
            snapshot,
        )
    };

    let active_count = items
        .iter()
        .filter(|(_, _, _, _, _, _, s)| *s == DownloadStatus::Active)
        .count();
    let has_clearable = items
        .iter()
        .any(|(_, _, _, _, _, _, s)| *s != DownloadStatus::Active);

    let title_text = if active_count > 0 {
        format!("Downloads ({active_count} active)")
    } else if !items.is_empty() {
        format!("Downloads ({})", items.len())
    } else {
        "Downloads".to_string()
    };
    gtk_label_set_text(title_lbl as *mut GtkLabel, to_cstring(&title_text).as_ptr());
    gtk_widget_set_sensitive(clear_btn, if has_clearable { G_TRUE } else { G_FALSE });

    clear_container(list_box as *mut GtkContainer);

    if items.is_empty() {
        let empty_lbl = gtk_label_new(to_cstring("No downloads yet.").as_ptr());
        add_css_class(empty_lbl, "muted-label");
        gtk_widget_set_margin_top(empty_lbl, 24);
        gtk_box_pack_start(list_box as *mut GtkBox, empty_lbl, G_FALSE, G_FALSE, 0);
        gtk_widget_show_all(list_box);
        return;
    }

    for (download_id, filename, dest_path, url, progress, received_bytes, status) in items {
        let card = gtk_box_new(GTK_ORIENTATION_VERTICAL, 6);
        add_css_class(card, "download-card");

        // Top row: filename + action buttons
        let top_row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 4);
        let name_lbl = gtk_label_new(to_cstring(&filename).as_ptr());
        gtk_label_set_xalign(name_lbl as *mut GtkLabel, 0.0);
        gtk_label_set_ellipsize(name_lbl as *mut GtkLabel, PANGO_ELLIPSIZE_END);
        gtk_widget_set_hexpand(name_lbl, G_TRUE);
        add_css_class(name_lbl, "row-title");
        gtk_box_pack_start(top_row as *mut GtkBox, name_lbl, G_TRUE, G_TRUE, 0);

        match &status {
            DownloadStatus::Active => {
                let (cancel_btn, _) =
                    make_icon_button("process-stop-symbolic", "Cancel download", 16);
                connect_signal_owned(
                    cancel_btn as gpointer,
                    "clicked",
                    Some(std::mem::transmute::<
                        unsafe extern "C" fn(*mut GtkButton, gpointer),
                        unsafe extern "C" fn(),
                    >(on_download_cancel_clicked)),
                    DownloadCallbackCtx {
                        state: Rc::clone(state_rc),
                        download_id,
                    },
                );
                gtk_box_pack_end(top_row as *mut GtkBox, cancel_btn, G_FALSE, G_FALSE, 0);
            }
            DownloadStatus::Finished => {
                let (remove_btn, _) =
                    make_icon_button("window-close-symbolic", "Remove from list", 16);
                connect_signal_owned(
                    remove_btn as gpointer,
                    "clicked",
                    Some(std::mem::transmute::<
                        unsafe extern "C" fn(*mut GtkButton, gpointer),
                        unsafe extern "C" fn(),
                    >(on_download_remove_clicked)),
                    DownloadCallbackCtx {
                        state: Rc::clone(state_rc),
                        download_id,
                    },
                );

                let folder_path = dest_path
                    .parent()
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| dest_path.clone());
                let (folder_btn, _) =
                    make_icon_button("folder-open-symbolic", "Open folder", 16);
                connect_signal_owned(
                    folder_btn as gpointer,
                    "clicked",
                    Some(std::mem::transmute::<
                        unsafe extern "C" fn(*mut GtkButton, gpointer),
                        unsafe extern "C" fn(),
                    >(on_download_open_path_clicked)),
                    DownloadPathCtx { path: folder_path },
                );

                let (open_btn, _) =
                    make_icon_button("document-open-symbolic", "Open file", 16);
                connect_signal_owned(
                    open_btn as gpointer,
                    "clicked",
                    Some(std::mem::transmute::<
                        unsafe extern "C" fn(*mut GtkButton, gpointer),
                        unsafe extern "C" fn(),
                    >(on_download_open_path_clicked)),
                    DownloadPathCtx {
                        path: dest_path.clone(),
                    },
                );

                gtk_box_pack_end(top_row as *mut GtkBox, remove_btn, G_FALSE, G_FALSE, 0);
                gtk_box_pack_end(top_row as *mut GtkBox, folder_btn, G_FALSE, G_FALSE, 0);
                gtk_box_pack_end(top_row as *mut GtkBox, open_btn, G_FALSE, G_FALSE, 0);
            }
            DownloadStatus::Failed(_) | DownloadStatus::Cancelled => {
                let (remove_btn, _) =
                    make_icon_button("window-close-symbolic", "Remove from list", 16);
                connect_signal_owned(
                    remove_btn as gpointer,
                    "clicked",
                    Some(std::mem::transmute::<
                        unsafe extern "C" fn(*mut GtkButton, gpointer),
                        unsafe extern "C" fn(),
                    >(on_download_remove_clicked)),
                    DownloadCallbackCtx {
                        state: Rc::clone(state_rc),
                        download_id,
                    },
                );
                gtk_box_pack_end(top_row as *mut GtkBox, remove_btn, G_FALSE, G_FALSE, 0);
            }
        }

        gtk_box_pack_start(card as *mut GtkBox, top_row, G_FALSE, G_FALSE, 0);

        if status == DownloadStatus::Active {
            let pbar = gtk_progress_bar_new();
            add_css_class(pbar, "download-progress");
            gtk_widget_set_hexpand(pbar, G_TRUE);
            gtk_progress_bar_set_fraction(pbar as *mut GtkProgressBar, progress.clamp(0.0, 1.0));
            gtk_box_pack_start(card as *mut GtkBox, pbar, G_FALSE, G_FALSE, 0);
        }

        let size_text = format_bytes(received_bytes);
        let status_line = match &status {
            DownloadStatus::Active => {
                let pct = (progress.clamp(0.0, 1.0) * 100.0).round() as u32;
                if pct > 0 {
                    format!("{size_text} - {pct}%")
                } else {
                    format!("{size_text} - Downloading")
                }
            }
            DownloadStatus::Finished => format!("{size_text} - Completed"),
            DownloadStatus::Cancelled => "Cancelled".to_string(),
            DownloadStatus::Failed(err) => {
                if err.is_empty() {
                    "Failed".to_string()
                } else {
                    format!("Failed: {err}")
                }
            }
        };

        let host = if url.is_empty() {
            String::new()
        } else {
            extract_host_or_url(&url)
        };
        let detail_text = if host.is_empty() {
            status_line
        } else {
            format!("{status_line} - {host}")
        };

        let status_lbl = gtk_label_new(to_cstring(&detail_text).as_ptr());
        gtk_label_set_xalign(status_lbl as *mut GtkLabel, 0.0);
        gtk_label_set_ellipsize(status_lbl as *mut GtkLabel, PANGO_ELLIPSIZE_END);
        add_css_class(status_lbl, "muted-label");
        gtk_box_pack_start(card as *mut GtkBox, status_lbl, G_FALSE, G_FALSE, 0);

        gtk_box_pack_start(list_box as *mut GtkBox, card, G_FALSE, G_FALSE, 0);
    }

    gtk_widget_show_all(list_box);
}

unsafe extern "C" fn on_open_downloads_clicked(_btn: *mut GtkButton, data: gpointer) {
    let state_rc = &*(data as *const SharedState);
    let popover = state_rc.borrow().menu_popover;
    gtk_popover_popdown(popover as *mut GtkPopover);
    open_downloads_page(state_rc);
}

unsafe extern "C" fn on_downloads_clear_clicked(_btn: *mut GtkButton, data: gpointer) {
    let state_rc = &*(data as *const SharedState);
    {
        let mut st = state_rc.borrow_mut();
        st.downloads.retain_mut(|d| {
            if d.status == DownloadStatus::Active {
                true
            } else {
                if !d.download.is_null() {
                    g_object_unref(d.download as gpointer);
                    d.download = ptr::null_mut();
                }
                false
            }
        });
    }
    rebuild_downloads_page(state_rc);
}

unsafe extern "C" fn on_download_cancel_clicked(_btn: *mut GtkButton, data: gpointer) {
    let ctx = &*(data as *const DownloadCallbackCtx);
    let dl_ptr = {
        let st = ctx.state.borrow();
        st.downloads
            .iter()
            .find(|d| d.id == ctx.download_id && d.status == DownloadStatus::Active)
            .map(|d| d.download)
            .unwrap_or(ptr::null_mut())
    };
    if !dl_ptr.is_null() {
        webkit_download_cancel(dl_ptr);
    }
}

unsafe extern "C" fn on_download_remove_clicked(_btn: *mut GtkButton, data: gpointer) {
    let ctx = &*(data as *const DownloadCallbackCtx);
    let state = Rc::clone(&ctx.state);
    let download_id = ctx.download_id;
    {
        let mut st = state.borrow_mut();
        if let Some(pos) = st.downloads.iter().position(|d| d.id == download_id) {
            let mut removed = st.downloads.remove(pos);
            if !removed.download.is_null() {
                g_object_unref(removed.download as gpointer);
                removed.download = ptr::null_mut();
            }
        }
    }
    rebuild_downloads_page(&state);
}

unsafe extern "C" fn on_download_open_path_clicked(_btn: *mut GtkButton, data: gpointer) {
    let ctx = &*(data as *const DownloadPathCtx);
    spawn_xdg_open(&ctx.path);
}

unsafe extern "C" fn on_download_started(
    _context: *mut WebKitWebContext,
    download: *mut WebKitDownload,
    data: gpointer,
) {
    if download.is_null() || data.is_null() {
        return;
    }
    let state_rc = &*(data as *const SharedState);

    let req = webkit_download_get_request(download);
    let url = if req.is_null() {
        String::new()
    } else {
        from_c_str(webkit_uri_request_get_uri(req)).unwrap_or_default()
    };
    let initial_name = sanitize_download_filename("", &url);
    let initial_dest = from_c_str(webkit_download_get_destination(download))
        .map(PathBuf::from)
        .unwrap_or_default();

    g_object_ref(download as gpointer);

    let download_id = {
        let mut st = state_rc.borrow_mut();
        let id = st.next_download_id;
        st.next_download_id += 1;
        st.downloads.push(DownloadItem {
            id,
            download,
            filename: initial_name,
            dest_path: initial_dest,
            url,
            progress: 0.0,
            received_bytes: 0,
            status: DownloadStatus::Active,
        });
        id
    };

    connect_signal_owned(
        download as gpointer,
        "decide-destination",
        Some(std::mem::transmute::<
            unsafe extern "C" fn(*mut WebKitDownload, *const c_char, gpointer) -> gboolean,
            unsafe extern "C" fn(),
        >(on_download_decide_destination)),
        DownloadCallbackCtx {
            state: Rc::clone(state_rc),
            download_id,
        },
    );
    connect_signal_owned(
        download as gpointer,
        "received-data",
        Some(std::mem::transmute::<
            unsafe extern "C" fn(*mut WebKitDownload, guint64, gpointer),
            unsafe extern "C" fn(),
        >(on_download_received_data)),
        DownloadCallbackCtx {
            state: Rc::clone(state_rc),
            download_id,
        },
    );
    connect_signal_owned(
        download as gpointer,
        "failed",
        Some(std::mem::transmute::<
            unsafe extern "C" fn(*mut WebKitDownload, *mut GError, gpointer),
            unsafe extern "C" fn(),
        >(on_download_failed)),
        DownloadCallbackCtx {
            state: Rc::clone(state_rc),
            download_id,
        },
    );
    connect_signal_owned(
        download as gpointer,
        "finished",
        Some(std::mem::transmute::<
            unsafe extern "C" fn(*mut WebKitDownload, gpointer),
            unsafe extern "C" fn(),
        >(on_download_finished)),
        DownloadCallbackCtx {
            state: Rc::clone(state_rc),
            download_id,
        },
    );

    refresh_downloads_if_visible(state_rc, false);
}

unsafe extern "C" fn on_download_decide_destination(
    download: *mut WebKitDownload,
    suggested_filename: *const c_char,
    data: gpointer,
) -> gboolean {
    if download.is_null() || data.is_null() {
        return G_FALSE;
    }
    let ctx = &*(data as *const DownloadCallbackCtx);
    let suggested = from_c_str(suggested_filename).unwrap_or_default();
    let dir = resolve_downloads_dir();

    let dest_path = {
        let Ok(mut st) = ctx.state.try_borrow_mut() else {
            return G_FALSE;
        };
        let fallback_url = st
            .downloads
            .iter()
            .find(|d| d.id == ctx.download_id)
            .map(|d| d.url.clone())
            .unwrap_or_default();
        let reserved: Vec<PathBuf> = st
            .downloads
            .iter()
            .filter(|d| d.id != ctx.download_id && !d.dest_path.as_os_str().is_empty())
            .map(|d| d.dest_path.clone())
            .collect();
        let clean_name = sanitize_download_filename(&suggested, &fallback_url);
        let (final_name, final_path) = pick_unique_download_path(&dir, &clean_name, &reserved);
        if let Some(item) = st.downloads.iter_mut().find(|d| d.id == ctx.download_id) {
            item.filename = final_name;
            item.dest_path = final_path.clone();
        }
        final_path
    };

    webkit_download_set_allow_overwrite(download, G_FALSE);
    let c_dest = to_cstring(&dest_path.to_string_lossy());
    webkit_download_set_destination(download, c_dest.as_ptr());

    refresh_downloads_if_visible(&ctx.state, false);
    G_TRUE
}

unsafe extern "C" fn on_download_received_data(
    download: *mut WebKitDownload,
    _data_length: guint64,
    data: gpointer,
) {
    if download.is_null() || data.is_null() {
        return;
    }
    let ctx = &*(data as *const DownloadCallbackCtx);
    let progress = webkit_download_get_estimated_progress(download);
    let received = webkit_download_get_received_data_length(download);
    let dest = from_c_str(webkit_download_get_destination(download));

    {
        let Ok(mut st) = ctx.state.try_borrow_mut() else {
            return;
        };
        if let Some(item) = st.downloads.iter_mut().find(|d| d.id == ctx.download_id) {
            item.progress = progress;
            item.received_bytes = received;
            if item.dest_path.as_os_str().is_empty() {
                if let Some(d) = dest {
                    item.dest_path = PathBuf::from(d);
                }
            }
        }
    }

    refresh_downloads_if_visible(&ctx.state, true);
}

unsafe extern "C" fn on_download_failed(
    _download: *mut WebKitDownload,
    error: *mut GError,
    data: gpointer,
) {
    if data.is_null() {
        return;
    }
    let ctx = &*(data as *const DownloadCallbackCtx);
    let status = if !error.is_null() && (*error).code == WEBKIT_DOWNLOAD_ERROR_CANCELLED_BY_USER {
        DownloadStatus::Cancelled
    } else if !error.is_null() {
        let msg = from_c_str((*error).message).unwrap_or_else(|| "Download error".to_string());
        DownloadStatus::Failed(msg)
    } else {
        DownloadStatus::Failed("Download error".to_string())
    };

    {
        let Ok(mut st) = ctx.state.try_borrow_mut() else {
            return;
        };
        if let Some(item) = st.downloads.iter_mut().find(|d| d.id == ctx.download_id) {
            item.status = status;
        }
    }

    refresh_downloads_if_visible(&ctx.state, false);
}

unsafe extern "C" fn on_download_finished(download: *mut WebKitDownload, data: gpointer) {
    if data.is_null() {
        return;
    }
    let ctx = &*(data as *const DownloadCallbackCtx);
    let received = if download.is_null() {
        0
    } else {
        webkit_download_get_received_data_length(download)
    };

    {
        let Ok(mut st) = ctx.state.try_borrow_mut() else {
            return;
        };
        if let Some(item) = st.downloads.iter_mut().find(|d| d.id == ctx.download_id) {
            if received > 0 {
                item.received_bytes = received;
            }
            if item.status == DownloadStatus::Active {
                item.progress = 1.0;
                item.status = DownloadStatus::Finished;
            }
            if !item.download.is_null() {
                g_object_unref(item.download as gpointer);
                item.download = ptr::null_mut();
            }
        }
    }

    refresh_downloads_if_visible(&ctx.state, false);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn sanitize_filename_strips_paths_and_falls_back() {
        assert_eq!(
            sanitize_download_filename("../evil/report.pdf", "https://example.com/x"),
            "report.pdf"
        );
        assert_eq!(
            sanitize_download_filename("", "https://example.com/files/archive.tar.gz?token=1"),
            "archive.tar.gz"
        );
        assert_eq!(sanitize_download_filename("..", "https://example.com/"), "download");
    }

    #[test]
    fn pick_unique_download_path_deduplicates_files_and_reserved() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("rustfish_dl_test_{nanos}"));
        fs::create_dir_all(&dir).unwrap();

        let (name0, path0) = pick_unique_download_path(&dir, "notes.txt", &[]);
        assert_eq!(name0, "notes.txt");
        assert_eq!(path0, dir.join("notes.txt"));

        fs::write(&path0, b"hello").unwrap();
        let (name1, path1) = pick_unique_download_path(&dir, "notes.txt", &[]);
        assert_eq!(name1, "notes (1).txt");
        assert_eq!(path1, dir.join("notes (1).txt"));

        let (name2, path2) =
            pick_unique_download_path(&dir, "notes.txt", std::slice::from_ref(&path1));
        assert_eq!(name2, "notes (2).txt");
        assert_eq!(path2, dir.join("notes (2).txt"));

        // Extensionless file
        let readme = dir.join("README");
        fs::write(&readme, b"doc").unwrap();
        let (rname, rpath) = pick_unique_download_path(&dir, "README", &[]);
        assert_eq!(rname, "README (1)");
        assert_eq!(rpath, dir.join("README (1)"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn format_bytes_human_readable() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1536), "1.5 KB");
        assert_eq!(format_bytes(5 * 1024 * 1024), "5.0 MB");
        assert_eq!(format_bytes(2 * 1024 * 1024 * 1024), "2.00 GB");
    }

    #[test]
    fn format_find_and_download_labels() {
        assert_eq!(format_find_match_label(0, 1000), "No matches");
        assert_eq!(format_find_match_label(12, 1000), "12 found");
        assert_eq!(format_find_match_label(1000, 1000), "1000+ found");
        assert_eq!(format_downloads_menu_label(0), "Downloads");
        assert_eq!(format_downloads_menu_label(2), "Downloads (2 active)");
    }
}
