// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! GTK3 + WebKit2GTK 4.1 multi-tab browser UI for RustFish.

use crate::adblock;
use crate::ffi::*;
use crate::storage::{
    extract_host_or_url, render_error_page, render_home_page, resolve_input_to_url, BrowserStorage,
    SearchEngine, HOME_URL, MAX_ZOOM, MIN_ZOOM,
};
use libc::{c_char, c_int};
use std::cell::RefCell;
use std::fs;
use std::ptr;
use std::rc::Rc;

const MOBILE_BREAKPOINT_PX: gint = 700;

const BREEZE_DARK_CSS: &str = r#"
window, popover, dialog {
    background-color: #1b1e23;
    color: #eff0f1;
    font-family: "Noto Sans", sans-serif;
}

#nav-bar {
    background-color: #232629;
    border-top: 1px solid #31363b;
    border-bottom: 1px solid #31363b;
    padding: 6px;
}

#nav-bar.private-mode {
    background-color: #281d33;
    border-top-color: #6c3483;
    border-bottom-color: #6c3483;
}

#url-entry {
    background-color: #1b1e23;
    color: #eff0f1;
    border: 1px solid #3b424c;
    border-radius: 10px;
    padding: 6px 12px;
    min-height: 26px;
    font-size: 14px;
    caret-color: #3daee9;
}

#url-entry:focus {
    border-color: #3daee9;
    box-shadow: 0 0 0 1px #3daee9;
}

#url-entry.private-mode {
    background-color: #1c1424;
    border-color: #8e44ad;
}

#url-entry.private-mode:focus {
    border-color: #af7ac5;
    box-shadow: 0 0 0 1px #af7ac5;
}

button.nav-btn {
    background: transparent;
    color: #eff0f1;
    border: 1px solid transparent;
    border-radius: 9px;
    min-width: 36px;
    min-height: 36px;
    padding: 0 8px;
    font-size: 16px;
    font-weight: 600;
    box-shadow: none;
    text-shadow: none;
}

button.nav-btn:hover {
    background-color: #31363b;
}

button.nav-btn:active {
    background-color: #3daee9;
    color: #ffffff;
}

button.nav-btn:disabled {
    color: #5b626c;
}

button.tabs-btn {
    background-color: #2c3138;
    color: #eff0f1;
    border: 2px solid #9ca3af;
    border-radius: 8px;
    min-width: 34px;
    min-height: 32px;
    padding: 0 6px;
    font-size: 13px;
    font-weight: 700;
    box-shadow: none;
    text-shadow: none;
}

button.tabs-btn:hover {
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
    background-color: #1b1e23;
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
    background-color: #232629;
    border: 1px solid #3b424c;
    border-radius: 12px;
    padding: 8px;
}

button.menu-item-btn {
    background: transparent;
    color: #eff0f1;
    border: none;
    border-radius: 8px;
    padding: 8px 12px;
    min-height: 34px;
    font-size: 14px;
    box-shadow: none;
    text-shadow: none;
}

button.menu-item-btn:hover {
    background-color: #31363b;
}

button.accent-btn {
    background-color: #3daee9;
    color: #ffffff;
    border: none;
    border-radius: 8px;
    padding: 7px 12px;
    min-height: 34px;
    font-weight: 600;
    box-shadow: none;
    text-shadow: none;
}

button.accent-btn:hover {
    background-color: #4db8f0;
}

button.private-btn {
    background-color: #7d3c98;
    color: #ffffff;
    border: none;
    border-radius: 8px;
    padding: 7px 12px;
    min-height: 34px;
    font-weight: 600;
    box-shadow: none;
    text-shadow: none;
}

button.private-btn:hover {
    background-color: #8e44ad;
}

button.danger-btn {
    background-color: #3b2427;
    color: #f1948a;
    border: 1px solid #6e2c2f;
    border-radius: 8px;
    padding: 7px 12px;
    min-height: 34px;
    font-weight: 600;
    box-shadow: none;
    text-shadow: none;
}

button.danger-btn:hover {
    background-color: #542d32;
}

.tab-row, .drawer-row {
    background-color: #1b1e23;
    border: 1px solid #31363b;
    border-radius: 10px;
    padding: 6px;
}

.tab-row-active {
    background-color: #213442;
    border: 1px solid #3daee9;
    border-radius: 10px;
    padding: 6px;
}

.tab-row-private {
    background-color: #24192e;
    border: 1px solid #8e44ad;
    border-radius: 10px;
    padding: 6px;
}

.muted-label {
    color: #9ca3af;
    font-size: 11px;
}

.section-title {
    color: #eff0f1;
    font-size: 16px;
    font-weight: 700;
}

checkbutton {
    color: #eff0f1;
    padding: 6px 8px;
    font-size: 14px;
}

combobox button {
    background-color: #1b1e23;
    color: #eff0f1;
    border: 1px solid #3b424c;
    border-radius: 8px;
    padding: 4px 10px;
    min-height: 32px;
}

separator {
    background-color: #31363b;
    min-height: 1px;
}
"#;

struct Tab {
    id: u64,
    web_view: *mut GtkWidget,
    ucm: *mut WebKitUserContentManager,
    title: String,
    url: String,
    progress: f64,
    is_loading: bool,
    is_private: bool,
    is_home: bool,
    loading_home_html: bool,
    zoom_level: f64,
}

struct BrowserState {
    storage: BrowserStorage,
    normal_context: *mut WebKitWebContext,
    private_context: *mut WebKitWebContext,
    data_manager: *mut WebKitWebsiteDataManager,

    window: *mut GtkWidget,
    root_vbox: *mut GtkWidget,
    stack: *mut GtkWidget,
    progress_bar: *mut GtkWidget,
    nav_bar: *mut GtkWidget,

    back_btn: *mut GtkWidget,
    forward_btn: *mut GtkWidget,
    reload_btn: *mut GtkWidget,
    url_entry: *mut GtkWidget,
    tabs_btn: *mut GtkWidget,

    tabs_popover: *mut GtkWidget,
    tabs_list_box: *mut GtkWidget,
    menu_popover: *mut GtkWidget,
    menu_box: *mut GtkWidget,

    tabs: Vec<Tab>,
    active_tab_id: u64,
    next_tab_id: u64,
    is_bottom_bar: bool,
    updating_ui: bool,
}

type SharedState = Rc<RefCell<BrowserState>>;

struct TabCallbackCtx {
    state: SharedState,
    tab_id: u64,
}

struct DrawerItemCtx {
    state: SharedState,
    dialog: *mut GtkWidget,
    url: String,
}

struct DrawerDeleteCtx {
    state: SharedState,
    dialog: *mut GtkWidget,
    list_box: *mut GtkWidget,
    search_entry: *mut GtkWidget,
    url: String,
}

struct DrawerSearchCtx {
    state: SharedState,
    dialog: *mut GtkWidget,
    list_box: *mut GtkWidget,
    is_history: bool,
}

struct IdleHomeCtx {
    state: SharedState,
    tab_id: u64,
}

/// Launches the RustFish GTK3/WebKit2GTK browser window and enters the GTK main loop.
pub fn run_browser(initial_url: Option<String>) {
    unsafe {
        let mut argc: c_int = 0;
        let mut argv: *mut *mut c_char = ptr::null_mut();
        gtk_init(&mut argc, &mut argv);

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

        // Main window
        let window = gtk_window_new(GTK_WINDOW_TOPLEVEL);
        let title = to_cstring("RustFish");
        let icon = to_cstring("org.kde.angelfish");
        gtk_window_set_title(window as *mut GtkWindow, title.as_ptr());
        gtk_window_set_icon_name(window as *mut GtkWindow, icon.as_ptr());
        gtk_window_set_default_size(window as *mut GtkWindow, 480, 820);

        let root_vbox = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
        gtk_container_add(window as *mut GtkContainer, root_vbox);

        // WebView stack
        let stack = gtk_stack_new();
        gtk_stack_set_transition_type(stack as *mut GtkStack, GTK_STACK_TRANSITION_TYPE_NONE);
        gtk_widget_set_hexpand(stack, G_TRUE);
        gtk_widget_set_vexpand(stack, G_TRUE);

        // Progress bar
        let progress_bar = gtk_progress_bar_new();
        let pb_name = to_cstring("load-progress");
        gtk_widget_set_name(progress_bar, pb_name.as_ptr());
        gtk_widget_set_hexpand(progress_bar, G_TRUE);

        // Navigation bar
        let nav_bar = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 4);
        let nav_name = to_cstring("nav-bar");
        gtk_widget_set_name(nav_bar, nav_name.as_ptr());

        let back_btn = make_nav_button("←", "Back (Alt+Left)");
        let forward_btn = make_nav_button("→", "Forward (Alt+Right)");
        let reload_btn = make_nav_button("↻", "Reload (Ctrl+R)");

        let url_entry = gtk_entry_new();
        let url_name = to_cstring("url-entry");
        let placeholder = to_cstring("Search or enter address");
        gtk_widget_set_name(url_entry, url_name.as_ptr());
        gtk_entry_set_placeholder_text(url_entry as *mut GtkEntry, placeholder.as_ptr());
        gtk_widget_set_hexpand(url_entry, G_TRUE);

        let tabs_lbl = to_cstring("1");
        let tabs_btn = gtk_button_new_with_label(tabs_lbl.as_ptr());
        gtk_button_set_relief(tabs_btn as *mut GtkButton, GTK_RELIEF_NONE);
        add_css_class(tabs_btn, "tabs-btn");
        let tabs_tip = to_cstring("Tabs (Ctrl+T for new tab)");
        gtk_widget_set_tooltip_text(tabs_btn, tabs_tip.as_ptr());

        let menu_btn = make_nav_button("⋮", "Menu");

        gtk_box_pack_start(nav_bar as *mut GtkBox, back_btn, G_FALSE, G_FALSE, 0);
        gtk_box_pack_start(nav_bar as *mut GtkBox, forward_btn, G_FALSE, G_FALSE, 0);
        gtk_box_pack_start(nav_bar as *mut GtkBox, reload_btn, G_FALSE, G_FALSE, 0);
        gtk_box_pack_start(nav_bar as *mut GtkBox, url_entry, G_TRUE, G_TRUE, 2);
        gtk_box_pack_start(nav_bar as *mut GtkBox, tabs_btn, G_FALSE, G_FALSE, 0);
        gtk_box_pack_start(nav_bar as *mut GtkBox, menu_btn, G_FALSE, G_FALSE, 0);

        // Start in mobile bottom-bar layout (reordered automatically on wide windows)
        gtk_box_pack_start(root_vbox as *mut GtkBox, stack, G_TRUE, G_TRUE, 0);
        gtk_box_pack_start(root_vbox as *mut GtkBox, progress_bar, G_FALSE, G_FALSE, 0);
        gtk_box_pack_start(root_vbox as *mut GtkBox, nav_bar, G_FALSE, G_FALSE, 0);

        // Tabs popover
        let tabs_popover = gtk_popover_new(tabs_btn);
        gtk_popover_set_position(tabs_popover as *mut GtkPopover, GTK_POS_TOP);
        let tabs_list_box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
        gtk_widget_set_size_request(tabs_list_box, 300, -1);
        gtk_container_add(tabs_popover as *mut GtkContainer, tabs_list_box);

        // Menu popover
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
            root_vbox,
            stack,
            progress_bar,
            nav_bar,
            back_btn,
            forward_btn,
            reload_btn,
            url_entry,
            tabs_btn,
            tabs_popover,
            tabs_list_box,
            menu_popover,
            menu_box,
            tabs: Vec::new(),
            active_tab_id: 0,
            next_tab_id: 1,
            is_bottom_bar: true,
            updating_ui: false,
        }));

        // Connect window signals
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

        // Connect toolbar signals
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

        // Open initial tab
        let start_url = initial_url
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| state.borrow().storage.settings.homepage.clone());
        create_tab(&state, &start_url, false, true);

        gtk_widget_show_all(window);
        gtk_widget_hide(progress_bar);

        gtk_main();

        // Clean up WebKit contexts after GTK loop exits
        let st = state.borrow();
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
            GTK_STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
    g_object_unref(provider as gpointer);
}

unsafe fn make_nav_button(label: &str, tooltip: &str) -> *mut GtkWidget {
    let lbl = to_cstring(label);
    let tip = to_cstring(tooltip);
    let btn = gtk_button_new_with_label(lbl.as_ptr());
    gtk_button_set_relief(btn as *mut GtkButton, GTK_RELIEF_NONE);
    gtk_widget_set_tooltip_text(btn, tip.as_ptr());
    add_css_class(btn, "nav-btn");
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

unsafe fn create_tab(state_rc: &SharedState, raw_url: &str, is_private: bool, activate: bool) -> u64 {
    let (tab_id, web_view, ucm, resolved_url) = {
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

        // Dark Breeze background prevents white flash on new tab load
        let bg = GdkRGBA {
            red: 0.106,
            green: 0.118,
            blue: 0.137,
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
        gtk_stack_add_named(st.stack as *mut GtkStack, web_view, name.as_ptr());
        gtk_widget_show(web_view);

        let resolved_url = resolve_input_to_url(raw_url, st.storage.settings.search_engine);

        st.tabs.push(Tab {
            id: tab_id,
            web_view,
            ucm,
            title: if resolved_url == HOME_URL {
                "New Tab".to_string()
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
            gtk_stack_set_visible_child(st.stack as *mut GtkStack, web_view);
        }

        (tab_id, web_view, ucm, resolved_url)
    };
    let _ = ucm;

    // Connect WebKitWebView signals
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
    {
        let mut st = state_rc.borrow_mut();
        if let Some(tab) = st.tabs.iter().find(|t| t.id == tab_id) {
            let wv = tab.web_view;
            st.active_tab_id = tab_id;
            gtk_stack_set_visible_child(st.stack as *mut GtkStack, wv);
        }
    }
    sync_toolbar(state_rc, true);
}

unsafe fn close_tab(state_rc: &SharedState, tab_id: u64) {
    let need_new_tab = {
        let mut st = state_rc.borrow_mut();
        if let Some(pos) = st.tabs.iter().position(|t| t.id == tab_id) {
            let removed = st.tabs.remove(pos);
            gtk_container_remove(st.stack as *mut GtkContainer, removed.web_view);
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
                    gtk_stack_set_visible_child(st.stack as *mut GtkStack, next_wv);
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

        let reload_lbl = to_cstring(if loading { "×" } else { "↻" });
        gtk_button_set_label(st.reload_btn as *mut GtkButton, reload_lbl.as_ptr());

        // Update URL bar only when forced or when the user is not actively typing in it
        let entry_focused = gtk_widget_has_focus(st.url_entry) != 0;
        if force_url_update || !entry_focused {
            let display_url = if tab.is_home { "" } else { tab.url.as_str() };
            let c_url = to_cstring(display_url);
            gtk_entry_set_text(st.url_entry as *mut GtkEntry, c_url.as_ptr());
        }

        // Private mode chrome styling
        set_css_class(st.nav_bar, "private-mode", tab.is_private);
        set_css_class(st.url_entry, "private-mode", tab.is_private);
        set_css_class(st.tabs_btn, "private-mode", tab.is_private);

        // Progress bar
        if loading && tab.progress > 0.0 && tab.progress < 1.0 {
            gtk_progress_bar_set_fraction(st.progress_bar as *mut GtkProgressBar, tab.progress);
            gtk_widget_show(st.progress_bar);
        } else {
            gtk_progress_bar_set_fraction(st.progress_bar as *mut GtkProgressBar, 0.0);
            gtk_widget_hide(st.progress_bar);
        }

        // Window title
        let win_title = if tab.is_private {
            format!("{} [Private] — RustFish", tab.title)
        } else if tab.title.is_empty() {
            "RustFish".to_string()
        } else {
            format!("{} — RustFish", tab.title)
        };
        let c_title = to_cstring(&win_title);
        gtk_window_set_title(st.window as *mut GtkWindow, c_title.as_ptr());
    }

    st.updating_ui = false;
}

unsafe fn rebuild_tabs_popover(state_rc: &SharedState) {
    let (list_box, tabs_snapshot, active_id) = {
        let st = state_rc.borrow();
        let snap: Vec<(u64, String, String, bool)> = st
            .tabs
            .iter()
            .map(|t| (t.id, t.title.clone(), t.url.clone(), t.is_private))
            .collect();
        (st.tabs_list_box, snap, st.active_tab_id)
    };

    clear_container(list_box as *mut GtkContainer);

    // Header actions: + New Tab / + Private
    let actions_row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 6);
    let new_tab_lbl = to_cstring("+ New Tab");
    let new_tab_btn = gtk_button_new_with_label(new_tab_lbl.as_ptr());
    add_css_class(new_tab_btn, "accent-btn");
    gtk_widget_set_hexpand(new_tab_btn, G_TRUE);
    connect_signal_owned(
        new_tab_btn as gpointer,
        "clicked",
        Some(std::mem::transmute::<
            unsafe extern "C" fn(*mut GtkButton, gpointer),
            unsafe extern "C" fn(),
        >(on_new_tab_clicked)),
        Rc::clone(state_rc),
    );

    let new_priv_lbl = to_cstring("+ Private");
    let new_priv_btn = gtk_button_new_with_label(new_priv_lbl.as_ptr());
    add_css_class(new_priv_btn, "private-btn");
    gtk_widget_set_hexpand(new_priv_btn, G_TRUE);
    connect_signal_owned(
        new_priv_btn as gpointer,
        "clicked",
        Some(std::mem::transmute::<
            unsafe extern "C" fn(*mut GtkButton, gpointer),
            unsafe extern "C" fn(),
        >(on_new_private_tab_clicked)),
        Rc::clone(state_rc),
    );

    gtk_box_pack_start(actions_row as *mut GtkBox, new_tab_btn, G_TRUE, G_TRUE, 0);
    gtk_box_pack_start(actions_row as *mut GtkBox, new_priv_btn, G_TRUE, G_TRUE, 0);
    gtk_box_pack_start(list_box as *mut GtkBox, actions_row, G_FALSE, G_FALSE, 0);

    let sep = gtk_separator_new(GTK_ORIENTATION_HORIZONTAL);
    gtk_box_pack_start(list_box as *mut GtkBox, sep, G_FALSE, G_FALSE, 2);

    // Scrollable tabs list
    let scroll = gtk_scrolled_window_new(ptr::null_mut(), ptr::null_mut());
    gtk_scrolled_window_set_policy(
        scroll as *mut GtkScrolledWindow,
        GTK_POLICY_NEVER,
        GTK_POLICY_AUTOMATIC,
    );
    gtk_scrolled_window_set_propagate_natural_height(scroll as *mut GtkScrolledWindow, G_TRUE);
    gtk_scrolled_window_set_max_content_height(scroll as *mut GtkScrolledWindow, 340);

    let rows_vbox = gtk_box_new(GTK_ORIENTATION_VERTICAL, 6);
    gtk_container_add(scroll as *mut GtkContainer, rows_vbox);

    for (tab_id, title, url, is_private) in tabs_snapshot {
        let row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 4);
        if tab_id == active_id {
            add_css_class(row, if is_private { "tab-row-private" } else { "tab-row-active" });
        } else {
            add_css_class(row, "tab-row");
        }

        let display_title = if is_private {
            format!("[Private] {}", if title.is_empty() { "New Tab" } else { &title })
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

        let select_btn = gtk_button_new_with_label(to_cstring("").as_ptr());
        gtk_button_set_relief(select_btn as *mut GtkButton, GTK_RELIEF_NONE);
        gtk_widget_set_hexpand(select_btn, G_TRUE);

        // Replace default label inside button with a two-line VBox (title + host)
        clear_container(select_btn as *mut GtkContainer);
        let text_vbox = gtk_box_new(GTK_ORIENTATION_VERTICAL, 2);
        let title_lbl = gtk_label_new(to_cstring(&display_title).as_ptr());
        gtk_label_set_xalign(title_lbl as *mut GtkLabel, 0.0);
        gtk_label_set_ellipsize(title_lbl as *mut GtkLabel, PANGO_ELLIPSIZE_END);
        gtk_label_set_max_width_chars(title_lbl as *mut GtkLabel, 26);

        let url_lbl = gtk_label_new(to_cstring(&host).as_ptr());
        gtk_label_set_xalign(url_lbl as *mut GtkLabel, 0.0);
        gtk_label_set_ellipsize(url_lbl as *mut GtkLabel, PANGO_ELLIPSIZE_END);
        gtk_label_set_max_width_chars(url_lbl as *mut GtkLabel, 28);
        add_css_class(url_lbl, "muted-label");

        gtk_box_pack_start(text_vbox as *mut GtkBox, title_lbl, G_FALSE, G_FALSE, 0);
        gtk_box_pack_start(text_vbox as *mut GtkBox, url_lbl, G_FALSE, G_FALSE, 0);
        gtk_container_add(select_btn as *mut GtkContainer, text_vbox);

        connect_signal_owned(
            select_btn as gpointer,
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

        let close_btn = make_nav_button("×", "Close tab");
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

        gtk_box_pack_start(row as *mut GtkBox, select_btn, G_TRUE, G_TRUE, 0);
        gtk_box_pack_end(row as *mut GtkBox, close_btn, G_FALSE, G_FALSE, 0);
        gtk_box_pack_start(rows_vbox as *mut GtkBox, row, G_FALSE, G_FALSE, 0);
    }

    gtk_box_pack_start(list_box as *mut GtkBox, scroll, G_TRUE, G_TRUE, 0);
    gtk_widget_show_all(list_box);
}

unsafe fn rebuild_menu_popover(state_rc: &SharedState) {
    let (
        menu_box,
        is_bookmarked,
        can_bookmark,
        adblock_enabled,
        desktop_mode,
        search_engine,
        zoom_pct,
    ) = {
        let st = state_rc.borrow();
        let active = st.tabs.iter().find(|t| t.id == st.active_tab_id);
        let (url, can_bm, zoom) = match active {
            Some(t) => (t.url.clone(), !t.is_home && !t.url.is_empty(), t.zoom_level),
            None => (String::new(), false, st.storage.settings.clamped_zoom()),
        };
        let bookmarked = can_bm && st.storage.is_bookmarked(&url);
        (
            st.menu_box,
            bookmarked,
            can_bm,
            st.storage.settings.adblock_enabled,
            st.storage.settings.desktop_mode,
            st.storage.settings.search_engine,
            (zoom * 100.0).round() as i32,
        )
    };

    clear_container(menu_box as *mut GtkContainer);

    // Bookmark toggle
    let bm_label = if is_bookmarked {
        "★  Remove Bookmark"
    } else {
        "☆  Bookmark Page"
    };
    let bm_btn = make_menu_button(bm_label);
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
    gtk_box_pack_start(menu_box as *mut GtkBox, bm_btn, G_FALSE, G_FALSE, 0);

    // Bookmarks drawer
    let bms_btn = make_menu_button("Bookmarks…");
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

    // History drawer
    let hist_btn = make_menu_button("History…");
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

    // Home page shortcut
    let home_btn = make_menu_button("Home (about:home)");
    connect_signal_owned(
        home_btn as gpointer,
        "clicked",
        Some(std::mem::transmute::<
            unsafe extern "C" fn(*mut GtkButton, gpointer),
            unsafe extern "C" fn(),
        >(on_home_clicked)),
        Rc::clone(state_rc),
    );
    gtk_box_pack_start(menu_box as *mut GtkBox, home_btn, G_FALSE, G_FALSE, 0);

    gtk_box_pack_start(
        menu_box as *mut GtkBox,
        gtk_separator_new(GTK_ORIENTATION_HORIZONTAL),
        G_FALSE,
        G_FALSE,
        4,
    );

    // Ad & Tracker Blocker toggle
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

    // Desktop Site toggle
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

    // Search Engine selector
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

    // Zoom controls row
    let zoom_row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 6);
    gtk_widget_set_margin_start(zoom_row, 8);
    gtk_widget_set_margin_end(zoom_row, 4);
    gtk_widget_set_margin_top(zoom_row, 2);
    gtk_widget_set_margin_bottom(zoom_row, 2);
    let zoom_lbl = gtk_label_new(to_cstring("Zoom").as_ptr());
    gtk_label_set_xalign(zoom_lbl as *mut GtkLabel, 0.0);
    gtk_widget_set_hexpand(zoom_lbl, G_TRUE);

    let zoom_out = make_nav_button("−", "Zoom Out (Ctrl+-)");
    let zoom_reset = make_nav_button(&format!("{zoom_pct}%"), "Reset Zoom (Ctrl+0)");
    let zoom_in = make_nav_button("+", "Zoom In (Ctrl++)");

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

    // Clear browsing data
    let clear_btn = gtk_button_new_with_label(to_cstring("Clear Browsing Data").as_ptr());
    add_css_class(clear_btn, "danger-btn");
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

unsafe fn make_menu_button(label: &str) -> *mut GtkWidget {
    let btn = gtk_button_new_with_label(to_cstring("").as_ptr());
    gtk_button_set_relief(btn as *mut GtkButton, GTK_RELIEF_NONE);
    add_css_class(btn, "menu-item-btn");
    clear_container(btn as *mut GtkContainer);
    let lbl = gtk_label_new(to_cstring(label).as_ptr());
    gtk_label_set_xalign(lbl as *mut GtkLabel, 0.0);
    gtk_container_add(btn as *mut GtkContainer, lbl);
    btn
}

unsafe fn open_drawer_dialog(state_rc: &SharedState, is_history: bool) {
    let parent = state_rc.borrow().window;
    let dialog = gtk_window_new(GTK_WINDOW_TOPLEVEL);
    let title = if is_history { "History — RustFish" } else { "Bookmarks — RustFish" };
    gtk_window_set_title(dialog as *mut GtkWindow, to_cstring(title).as_ptr());
    gtk_window_set_default_size(dialog as *mut GtkWindow, 440, 560);
    gtk_window_set_transient_for(dialog as *mut GtkWindow, parent as *mut GtkWindow);
    gtk_window_set_modal(dialog as *mut GtkWindow, G_TRUE);
    gtk_window_set_position(dialog as *mut GtkWindow, GTK_WIN_POS_CENTER_ON_PARENT);

    let vbox = gtk_box_new(GTK_ORIENTATION_VERTICAL, 8);
    gtk_widget_set_margin_start(vbox, 12);
    gtk_widget_set_margin_end(vbox, 12);
    gtk_widget_set_margin_top(vbox, 12);
    gtk_widget_set_margin_bottom(vbox, 12);
    gtk_container_add(dialog as *mut GtkContainer, vbox);

    // Header
    let header = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 8);
    let heading = gtk_label_new(to_cstring(if is_history { "History" } else { "Bookmarks" }).as_ptr());
    gtk_label_set_xalign(heading as *mut GtkLabel, 0.0);
    add_css_class(heading, "section-title");
    gtk_widget_set_hexpand(heading, G_TRUE);
    gtk_box_pack_start(header as *mut GtkBox, heading, G_TRUE, G_TRUE, 0);

    // Search entry
    let search_entry = gtk_entry_new();
    let placeholder = if is_history {
        "Search history..."
    } else {
        "Search bookmarks..."
    };
    gtk_entry_set_placeholder_text(search_entry as *mut GtkEntry, to_cstring(placeholder).as_ptr());
    gtk_widget_set_name(search_entry, to_cstring("url-entry").as_ptr());

    // Scrollable list container
    let scroll = gtk_scrolled_window_new(ptr::null_mut(), ptr::null_mut());
    gtk_scrolled_window_set_policy(
        scroll as *mut GtkScrolledWindow,
        GTK_POLICY_NEVER,
        GTK_POLICY_AUTOMATIC,
    );
    gtk_widget_set_vexpand(scroll, G_TRUE);
    let list_box = gtk_box_new(GTK_ORIENTATION_VERTICAL, 6);
    gtk_container_add(scroll as *mut GtkContainer, list_box);

    if is_history {
        let clear_btn = gtk_button_new_with_label(to_cstring("Clear History").as_ptr());
        add_css_class(clear_btn, "danger-btn");
        connect_signal_owned(
            clear_btn as gpointer,
            "clicked",
            Some(std::mem::transmute::<
                unsafe extern "C" fn(*mut GtkButton, gpointer),
                unsafe extern "C" fn(),
            >(on_drawer_clear_history)),
            DrawerSearchCtx {
                state: Rc::clone(state_rc),
                dialog,
                list_box,
                is_history: true,
            },
        );
        gtk_box_pack_end(header as *mut GtkBox, clear_btn, G_FALSE, G_FALSE, 0);
    }

    let close_btn = make_nav_button("×", "Close");
    connect_signal_owned(
        close_btn as gpointer,
        "clicked",
        Some(std::mem::transmute::<
            unsafe extern "C" fn(*mut GtkButton, gpointer),
            unsafe extern "C" fn(),
        >(on_close_dialog_clicked)),
        dialog as usize,
    );
    gtk_box_pack_end(header as *mut GtkBox, close_btn, G_FALSE, G_FALSE, 0);

    gtk_box_pack_start(vbox as *mut GtkBox, header, G_FALSE, G_FALSE, 0);
    gtk_box_pack_start(vbox as *mut GtkBox, search_entry, G_FALSE, G_FALSE, 0);
    gtk_box_pack_start(vbox as *mut GtkBox, scroll, G_TRUE, G_TRUE, 0);

    connect_signal_owned(
        search_entry as gpointer,
        "changed",
        Some(std::mem::transmute::<
            unsafe extern "C" fn(*mut GtkEditable, gpointer),
            unsafe extern "C" fn(),
        >(on_drawer_search_changed)),
        DrawerSearchCtx {
            state: Rc::clone(state_rc),
            dialog,
            list_box,
            is_history,
        },
    );

    populate_drawer_list(state_rc, dialog, list_box, search_entry, is_history, "");
    gtk_widget_show_all(dialog);
}

unsafe fn populate_drawer_list(
    state_rc: &SharedState,
    dialog: *mut GtkWidget,
    list_box: *mut GtkWidget,
    search_entry: *mut GtkWidget,
    is_history: bool,
    query: &str,
) {
    clear_container(list_box as *mut GtkContainer);

    let items: Vec<(String, String, Option<u64>)> = {
        let st = state_rc.borrow();
        if is_history {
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
        }
    };

    if items.is_empty() {
        let msg = if is_history {
            "No history entries found."
        } else {
            "No bookmarks yet. Open the menu and select Bookmark Page."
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

        let open_btn = gtk_button_new_with_label(to_cstring("").as_ptr());
        gtk_button_set_relief(open_btn as *mut GtkButton, GTK_RELIEF_NONE);
        gtk_widget_set_hexpand(open_btn, G_TRUE);
        clear_container(open_btn as *mut GtkContainer);

        let text_vbox = gtk_box_new(GTK_ORIENTATION_VERTICAL, 2);
        let t_lbl = gtk_label_new(to_cstring(&title).as_ptr());
        gtk_label_set_xalign(t_lbl as *mut GtkLabel, 0.0);
        gtk_label_set_ellipsize(t_lbl as *mut GtkLabel, PANGO_ELLIPSIZE_END);
        gtk_label_set_max_width_chars(t_lbl as *mut GtkLabel, 34);

        let subtitle = match visits {
            Some(c) if c > 1 => format!("{}  ({} visits)", url, c),
            _ => url.clone(),
        };
        let u_lbl = gtk_label_new(to_cstring(&subtitle).as_ptr());
        gtk_label_set_xalign(u_lbl as *mut GtkLabel, 0.0);
        gtk_label_set_ellipsize(u_lbl as *mut GtkLabel, PANGO_ELLIPSIZE_END);
        gtk_label_set_max_width_chars(u_lbl as *mut GtkLabel, 36);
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
                dialog,
                url: url.clone(),
            },
        );

        let newtab_btn = make_nav_button("+", "Open in new tab");
        connect_signal_owned(
            newtab_btn as gpointer,
            "clicked",
            Some(std::mem::transmute::<
                unsafe extern "C" fn(*mut GtkButton, gpointer),
                unsafe extern "C" fn(),
            >(on_drawer_open_new_tab)),
            DrawerItemCtx {
                state: Rc::clone(state_rc),
                dialog,
                url: url.clone(),
            },
        );

        gtk_box_pack_start(row as *mut GtkBox, open_btn, G_TRUE, G_TRUE, 0);
        gtk_box_pack_end(row as *mut GtkBox, newtab_btn, G_FALSE, G_FALSE, 0);

        if !is_history {
            let del_btn = make_nav_button("×", "Remove bookmark");
            connect_signal_owned(
                del_btn as gpointer,
                "clicked",
                Some(std::mem::transmute::<
                    unsafe extern "C" fn(*mut GtkButton, gpointer),
                    unsafe extern "C" fn(),
                >(on_drawer_delete_bookmark)),
                DrawerDeleteCtx {
                    state: Rc::clone(state_rc),
                    dialog,
                    list_box,
                    search_entry,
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
    let want_bottom = width < MOBILE_BREAKPOINT_PX;
    if want_bottom == st.is_bottom_bar {
        return;
    }
    st.is_bottom_bar = want_bottom;
    let vbox = st.root_vbox as *mut GtkBox;
    if want_bottom {
        gtk_box_reorder_child(vbox, st.stack, 0);
        gtk_box_reorder_child(vbox, st.progress_bar, 1);
        gtk_box_reorder_child(vbox, st.nav_bar, 2);
        gtk_popover_set_position(st.tabs_popover as *mut GtkPopover, GTK_POS_TOP);
        gtk_popover_set_position(st.menu_popover as *mut GtkPopover, GTK_POS_TOP);
    } else {
        gtk_box_reorder_child(vbox, st.nav_bar, 0);
        gtk_box_reorder_child(vbox, st.progress_bar, 1);
        gtk_box_reorder_child(vbox, st.stack, 2);
        gtk_popover_set_position(st.tabs_popover as *mut GtkPopover, GTK_POS_BOTTOM);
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

    if ctrl && (key == GDK_KEY_l || key == GDK_KEY_L) {
        let entry = state_rc.borrow().url_entry;
        gtk_widget_grab_focus(entry);
        gtk_editable_select_region(entry as *mut GtkEditable, 0, -1);
        return G_TRUE;
    }
    if ctrl && shift && (key == GDK_KEY_p || key == GDK_KEY_P) {
        create_tab(state_rc, HOME_URL, true, true);
        return G_TRUE;
    }
    if ctrl && (key == GDK_KEY_t || key == GDK_KEY_T) {
        create_tab(state_rc, HOME_URL, false, true);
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
        open_drawer_dialog(state_rc, false);
        return G_TRUE;
    }
    if ctrl && (key == GDK_KEY_h || key == GDK_KEY_H) {
        open_drawer_dialog(state_rc, true);
        return G_TRUE;
    }
    if key == GDK_KEY_Escape {
        let st = state_rc.borrow();
        if let Some(tab) = st.tabs.iter().find(|t| t.id == st.active_tab_id) {
            webkit_web_view_stop_loading(tab.web_view as *mut WebKitWebView);
        }
        return G_TRUE;
    }

    G_FALSE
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
    rebuild_tabs_popover(state_rc);
    let popover = state_rc.borrow().tabs_popover;
    gtk_popover_popup(popover as *mut GtkPopover);
}

unsafe extern "C" fn on_menu_clicked(_btn: *mut GtkButton, data: gpointer) {
    let state_rc = &*(data as *const SharedState);
    rebuild_menu_popover(state_rc);
    let popover = state_rc.borrow().menu_popover;
    gtk_popover_popup(popover as *mut GtkPopover);
}

unsafe extern "C" fn on_new_tab_clicked(_btn: *mut GtkButton, data: gpointer) {
    let state_rc = &*(data as *const SharedState);
    let popover = state_rc.borrow().tabs_popover;
    gtk_popover_popdown(popover as *mut GtkPopover);
    create_tab(state_rc, HOME_URL, false, true);
}

unsafe extern "C" fn on_new_private_tab_clicked(_btn: *mut GtkButton, data: gpointer) {
    let state_rc = &*(data as *const SharedState);
    let popover = state_rc.borrow().tabs_popover;
    gtk_popover_popdown(popover as *mut GtkPopover);
    create_tab(state_rc, HOME_URL, true, true);
}

unsafe extern "C" fn on_tab_select_clicked(_btn: *mut GtkButton, data: gpointer) {
    let ctx = &*(data as *const TabCallbackCtx);
    let popover = ctx.state.borrow().tabs_popover;
    gtk_popover_popdown(popover as *mut GtkPopover);
    switch_to_tab(&ctx.state, ctx.tab_id);
}

unsafe extern "C" fn on_tab_close_clicked(_btn: *mut GtkButton, data: gpointer) {
    let ctx = &*(data as *const TabCallbackCtx);
    let state = Rc::clone(&ctx.state);
    let tab_id = ctx.tab_id;
    close_tab(&state, tab_id);
    rebuild_tabs_popover(&state);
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
    open_drawer_dialog(state_rc, false);
}

unsafe extern "C" fn on_open_history_clicked(_btn: *mut GtkButton, data: gpointer) {
    let state_rc = &*(data as *const SharedState);
    let popover = state_rc.borrow().menu_popover;
    gtk_popover_popdown(popover as *mut GtkPopover);
    open_drawer_dialog(state_rc, true);
}

unsafe extern "C" fn on_home_clicked(_btn: *mut GtkButton, data: gpointer) {
    let state_rc = &*(data as *const SharedState);
    let (popover, active_id) = {
        let st = state_rc.borrow();
        (st.menu_popover, st.active_tab_id)
    };
    gtk_popover_popdown(popover as *mut GtkPopover);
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

unsafe extern "C" fn on_close_dialog_clicked(_btn: *mut GtkButton, data: gpointer) {
    let dialog = *(data as *const usize) as *mut GtkWidget;
    if !dialog.is_null() {
        gtk_widget_destroy(dialog);
    }
}

unsafe extern "C" fn on_drawer_open_current(_btn: *mut GtkButton, data: gpointer) {
    let ctx = &*(data as *const DrawerItemCtx);
    let state = Rc::clone(&ctx.state);
    let url = ctx.url.clone();
    let dialog = ctx.dialog;
    let active_id = state.borrow().active_tab_id;
    gtk_widget_destroy(dialog);
    navigate_tab(&state, active_id, &url);
}

unsafe extern "C" fn on_drawer_open_new_tab(_btn: *mut GtkButton, data: gpointer) {
    let ctx = &*(data as *const DrawerItemCtx);
    let state = Rc::clone(&ctx.state);
    let url = ctx.url.clone();
    let dialog = ctx.dialog;
    gtk_widget_destroy(dialog);
    create_tab(&state, &url, false, true);
}

unsafe extern "C" fn on_drawer_delete_bookmark(_btn: *mut GtkButton, data: gpointer) {
    let ctx = &*(data as *const DrawerDeleteCtx);
    let state = Rc::clone(&ctx.state);
    let dialog = ctx.dialog;
    let list_box = ctx.list_box;
    let search_entry = ctx.search_entry;
    let url = ctx.url.clone();

    state.borrow_mut().storage.remove_bookmark(&url);
    let query = from_c_str(gtk_entry_get_text(search_entry as *mut GtkEntry)).unwrap_or_default();
    populate_drawer_list(&state, dialog, list_box, search_entry, false, &query);
    refresh_home_tabs(&state);
}

unsafe extern "C" fn on_drawer_search_changed(editable: *mut GtkEditable, data: gpointer) {
    let ctx = &*(data as *const DrawerSearchCtx);
    let query = from_c_str(gtk_entry_get_text(editable as *mut GtkEntry)).unwrap_or_default();
    populate_drawer_list(
        &ctx.state,
        ctx.dialog,
        ctx.list_box,
        editable as *mut GtkWidget,
        ctx.is_history,
        &query,
    );
}

unsafe extern "C" fn on_drawer_clear_history(_btn: *mut GtkButton, data: gpointer) {
    let ctx = &*(data as *const DrawerSearchCtx);
    let state = Rc::clone(&ctx.state);
    let dialog = ctx.dialog;
    let list_box = ctx.list_box;
    state.borrow_mut().storage.clear_history();
    populate_drawer_list(&state, dialog, list_box, ptr::null_mut(), true, "");
    refresh_home_tabs(&state);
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

        // Internal HTML pages (about:home / error page) load via rustfish:// base URIs
        // directly without re-entering navigate_tab, avoiding any reload loop.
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
