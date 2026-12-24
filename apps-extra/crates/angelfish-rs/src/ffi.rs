// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Direct C FFI bindings to WebKit2GTK 4.1, GTK 3, GDK 3, GObject, GLib, and GIO.

#![allow(non_camel_case_types, non_upper_case_globals, dead_code)]

use libc::{c_char, c_double, c_float, c_int, c_uint, c_ulong, c_void};
use std::ffi::{CStr, CString};
use std::ptr;

pub type gboolean = c_int;
pub type gint = c_int;
pub type gint8 = i8;
pub type gint64 = i64;
pub type guint = c_uint;
pub type guint8 = u8;
pub type guint16 = u16;
pub type guint32 = u32;
pub type guint64 = u64;
pub type gulong = c_ulong;
pub type gsize = usize;
pub type gssize = isize;
pub type gdouble = c_double;
pub type gfloat = c_float;
pub type gpointer = *mut c_void;
pub type GType = usize;
pub type GQuark = guint32;
pub type GTimeSpan = gint64;

pub const G_TRUE: gboolean = 1;
pub const G_FALSE: gboolean = 0;

// GTK enums
pub const GTK_WINDOW_TOPLEVEL: gint = 0;
pub const GTK_WIN_POS_CENTER_ON_PARENT: gint = 4;

pub const GTK_ORIENTATION_HORIZONTAL: gint = 0;
pub const GTK_ORIENTATION_VERTICAL: gint = 1;

pub const GTK_POS_LEFT: gint = 0;
pub const GTK_POS_RIGHT: gint = 1;
pub const GTK_POS_TOP: gint = 2;
pub const GTK_POS_BOTTOM: gint = 3;

pub const GTK_RELIEF_NORMAL: gint = 0;
pub const GTK_RELIEF_NONE: gint = 2;

pub const GTK_ALIGN_FILL: gint = 0;
pub const GTK_ALIGN_START: gint = 1;
pub const GTK_ALIGN_END: gint = 2;
pub const GTK_ALIGN_CENTER: gint = 3;

pub const GTK_POLICY_ALWAYS: gint = 0;
pub const GTK_POLICY_AUTOMATIC: gint = 1;
pub const GTK_POLICY_NEVER: gint = 2;

pub const GTK_STACK_TRANSITION_TYPE_NONE: gint = 0;
pub const GTK_STACK_TRANSITION_TYPE_CROSSFADE: gint = 1;
pub const GTK_STYLE_PROVIDER_PRIORITY_APPLICATION: guint = 600;
pub const GTK_STYLE_PROVIDER_PRIORITY_USER: guint = 800;
pub const GTK_SELECTION_NONE: gint = 0;
pub const PANGO_ELLIPSIZE_END: gint = 3;

pub const GTK_ICON_SIZE_MENU: gint = 1;
pub const GTK_ICON_SIZE_LARGE_TOOLBAR: gint = 3;
pub const GTK_ICON_SIZE_BUTTON: gint = 4;

pub const GTK_INPUT_PURPOSE_URL: gint = 5;

pub const GDK_INTERP_BILINEAR: gint = 2;

pub const WEBKIT_SNAPSHOT_REGION_VISIBLE: gint = 0;
pub const WEBKIT_SNAPSHOT_OPTIONS_NONE: guint = 0;

// GDK modifiers and key symbols
pub const GDK_SHIFT_MASK: guint = 1 << 0;
pub const GDK_CONTROL_MASK: guint = 1 << 2;
pub const GDK_MOD1_MASK: guint = 1 << 3;

pub const GDK_KEY_F5: guint = 0xffc2;
pub const GDK_KEY_Left: guint = 0xff51;
pub const GDK_KEY_Right: guint = 0xff53;
pub const GDK_KEY_Escape: guint = 0xff1b;
pub const GDK_KEY_Return: guint = 0xff0d;
pub const GDK_KEY_KP_Enter: guint = 0xff8d;
pub const GDK_KEY_plus: guint = 0x002b;
pub const GDK_KEY_equal: guint = 0x003d;
pub const GDK_KEY_minus: guint = 0x002d;
pub const GDK_KEY_0: guint = 0x0030;
pub const GDK_KEY_b: guint = 0x0062;
pub const GDK_KEY_B: guint = 0x0042;
pub const GDK_KEY_d: guint = 0x0064;
pub const GDK_KEY_D: guint = 0x0044;
pub const GDK_KEY_f: guint = 0x0066;
pub const GDK_KEY_F: guint = 0x0046;
pub const GDK_KEY_h: guint = 0x0068;
pub const GDK_KEY_H: guint = 0x0048;
pub const GDK_KEY_j: guint = 0x006a;
pub const GDK_KEY_J: guint = 0x004a;
pub const GDK_KEY_l: guint = 0x006c;
pub const GDK_KEY_L: guint = 0x004c;
pub const GDK_KEY_p: guint = 0x0070;
pub const GDK_KEY_P: guint = 0x0050;
pub const GDK_KEY_r: guint = 0x0072;
pub const GDK_KEY_R: guint = 0x0052;
pub const GDK_KEY_t: guint = 0x0074;
pub const GDK_KEY_T: guint = 0x0054;
pub const GDK_KEY_w: guint = 0x0077;
pub const GDK_KEY_W: guint = 0x0057;

// WebKit2GTK enums
pub const WEBKIT_LOAD_STARTED: gint = 0;
pub const WEBKIT_LOAD_REDIRECTED: gint = 1;
pub const WEBKIT_LOAD_COMMITTED: gint = 2;
pub const WEBKIT_LOAD_FINISHED: gint = 3;

pub const WEBKIT_POLICY_DECISION_TYPE_NAVIGATION_ACTION: gint = 0;
pub const WEBKIT_POLICY_DECISION_TYPE_NEW_WINDOW_ACTION: gint = 1;
pub const WEBKIT_POLICY_DECISION_TYPE_RESPONSE: gint = 2;

pub const WEBKIT_USER_CONTENT_INJECT_ALL_FRAMES: gint = 0;
pub const WEBKIT_USER_CONTENT_INJECT_TOP_FRAME: gint = 1;
pub const WEBKIT_USER_STYLE_LEVEL_USER: gint = 0;
pub const WEBKIT_USER_SCRIPT_INJECT_AT_DOCUMENT_START: gint = 0;
pub const WEBKIT_USER_SCRIPT_INJECT_AT_DOCUMENT_END: gint = 1;

pub const WEBKIT_CACHE_MODEL_WEB_BROWSER: gint = 1;
pub const WEBKIT_WEBSITE_DATA_ALL: guint = (1 << 14) - 1;
pub const WEBKIT_NETWORK_ERROR_CANCELLED: gint = 302;
pub const WEBKIT_DOWNLOAD_ERROR_CANCELLED_BY_USER: gint = 400;
pub const WEBKIT_DOWNLOAD_ERROR_DESTINATION: gint = 401;
pub const WEBKIT_DOWNLOAD_ERROR_NETWORK: gint = 499;

pub const WEBKIT_FIND_OPTIONS_NONE: guint32 = 0;
pub const WEBKIT_FIND_OPTIONS_CASE_INSENSITIVE: guint32 = 1 << 0;
pub const WEBKIT_FIND_OPTIONS_AT_WORD_STARTS: guint32 = 1 << 1;
pub const WEBKIT_FIND_OPTIONS_TREAT_MEDIAL_CAPITAL_AS_WORD_START: guint32 = 1 << 2;
pub const WEBKIT_FIND_OPTIONS_BACKWARDS: guint32 = 1 << 3;
pub const WEBKIT_FIND_OPTIONS_WRAP_AROUND: guint32 = 1 << 4;

pub const G_USER_DIRECTORY_DOWNLOAD: gint = 2;

// Opaque C types
#[repr(C)]
pub struct GtkWidget {
    _private: [u8; 0],
}
#[repr(C)]
pub struct GtkWindow {
    _private: [u8; 0],
}
#[repr(C)]
pub struct GtkContainer {
    _private: [u8; 0],
}
#[repr(C)]
pub struct GtkBox {
    _private: [u8; 0],
}
#[repr(C)]
pub struct GtkStack {
    _private: [u8; 0],
}
#[repr(C)]
pub struct GtkButton {
    _private: [u8; 0],
}
#[repr(C)]
pub struct GtkToggleButton {
    _private: [u8; 0],
}
#[repr(C)]
pub struct GtkEntry {
    _private: [u8; 0],
}
#[repr(C)]
pub struct GtkEditable {
    _private: [u8; 0],
}
#[repr(C)]
pub struct GtkLabel {
    _private: [u8; 0],
}
#[repr(C)]
pub struct GtkImage {
    _private: [u8; 0],
}
#[repr(C)]
pub struct GtkFlowBox {
    _private: [u8; 0],
}
#[repr(C)]
pub struct GtkSettings {
    _private: [u8; 0],
}
#[repr(C)]
pub struct GdkPixbuf {
    _private: [u8; 0],
}
#[repr(C)]
pub struct cairo_surface_t {
    _private: [u8; 0],
}
#[repr(C)]
pub struct GtkProgressBar {
    _private: [u8; 0],
}
#[repr(C)]
pub struct GtkPopover {
    _private: [u8; 0],
}
#[repr(C)]
pub struct GtkScrolledWindow {
    _private: [u8; 0],
}
#[repr(C)]
pub struct GtkComboBox {
    _private: [u8; 0],
}
#[repr(C)]
pub struct GtkComboBoxText {
    _private: [u8; 0],
}
#[repr(C)]
pub struct GtkCssProvider {
    _private: [u8; 0],
}
#[repr(C)]
pub struct GtkStyleProvider {
    _private: [u8; 0],
}
#[repr(C)]
pub struct GtkStyleContext {
    _private: [u8; 0],
}
#[repr(C)]
pub struct GdkScreen {
    _private: [u8; 0],
}
#[repr(C)]
pub struct GdkWindow {
    _private: [u8; 0],
}
#[repr(C)]
pub struct GParamSpec {
    _private: [u8; 0],
}
#[repr(C)]
pub struct GCancellable {
    _private: [u8; 0],
}
#[repr(C)]
pub struct GAsyncResult {
    _private: [u8; 0],
}
#[repr(C)]
pub struct WebKitWebView {
    _private: [u8; 0],
}
#[repr(C)]
pub struct WebKitWebContext {
    _private: [u8; 0],
}
#[repr(C)]
pub struct WebKitWebsiteDataManager {
    _private: [u8; 0],
}
#[repr(C)]
pub struct WebKitSettings {
    _private: [u8; 0],
}
#[repr(C)]
pub struct WebKitUserContentManager {
    _private: [u8; 0],
}
#[repr(C)]
pub struct WebKitUserStyleSheet {
    _private: [u8; 0],
}
#[repr(C)]
pub struct WebKitUserScript {
    _private: [u8; 0],
}
#[repr(C)]
pub struct WebKitPolicyDecision {
    _private: [u8; 0],
}
#[repr(C)]
pub struct WebKitNavigationPolicyDecision {
    _private: [u8; 0],
}
#[repr(C)]
pub struct WebKitResponsePolicyDecision {
    _private: [u8; 0],
}
#[repr(C)]
pub struct WebKitNavigationAction {
    _private: [u8; 0],
}
#[repr(C)]
pub struct WebKitURIRequest {
    _private: [u8; 0],
}
#[repr(C)]
pub struct WebKitDownload {
    _private: [u8; 0],
}
#[repr(C)]
pub struct WebKitFindController {
    _private: [u8; 0],
}

// ABI-exact C structs verified from system headers
#[repr(C)]
pub struct GList {
    pub data: gpointer,
    pub next: *mut GList,
    pub prev: *mut GList,
}

#[repr(C)]
pub struct GError {
    pub domain: GQuark,
    pub code: gint,
    pub message: *mut c_char,
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct GdkRGBA {
    pub red: gdouble,
    pub green: gdouble,
    pub blue: gdouble,
    pub alpha: gdouble,
}

#[repr(C)]
#[derive(Copy, Clone)]
pub struct GtkAllocation {
    pub x: gint,
    pub y: gint,
    pub width: gint,
    pub height: gint,
}

#[repr(C)]
pub struct GdkEventKey {
    pub event_type: gint,
    pub window: *mut GdkWindow,
    pub send_event: gint8,
    pub time: guint32,
    pub state: guint,
    pub keyval: guint,
    pub length: gint,
    pub string: *mut c_char,
    pub hardware_keycode: guint16,
    pub group: guint8,
    pub is_modifier: guint,
}

pub type GCallback = Option<unsafe extern "C" fn()>;
pub type GClosureNotify = Option<unsafe extern "C" fn(data: gpointer, closure: gpointer)>;
pub type GSourceFunc = Option<unsafe extern "C" fn(user_data: gpointer) -> gboolean>;
pub type GAsyncReadyCallback = Option<
    unsafe extern "C" fn(source_object: gpointer, res: *mut GAsyncResult, user_data: gpointer),
>;

extern "C" {
    // GLib / GObject
    pub fn g_signal_connect_data(
        instance: gpointer,
        detailed_signal: *const c_char,
        c_handler: GCallback,
        data: gpointer,
        destroy_data: GClosureNotify,
        connect_flags: gint,
    ) -> gulong;
    pub fn g_object_ref(object: gpointer) -> gpointer;
    pub fn g_object_unref(object: gpointer);
    pub fn g_object_set(object: gpointer, first_property_name: *const c_char, ...);
    pub fn g_list_free(list: *mut GList);
    pub fn g_error_free(error: *mut GError);
    pub fn g_idle_add(function: GSourceFunc, data: gpointer) -> guint;
    pub fn g_get_user_special_dir(directory: gint) -> *const c_char;

    // GDK / GdkPixbuf / Cairo
    pub fn gdk_screen_get_default() -> *mut GdkScreen;
    pub fn gdk_pixbuf_get_from_surface(
        surface: *mut cairo_surface_t,
        src_x: gint,
        src_y: gint,
        width: gint,
        height: gint,
    ) -> *mut GdkPixbuf;
    pub fn gdk_pixbuf_new_subpixbuf(
        src_pixbuf: *mut GdkPixbuf,
        src_x: gint,
        src_y: gint,
        width: gint,
        height: gint,
    ) -> *mut GdkPixbuf;
    pub fn gdk_pixbuf_scale_simple(
        src: *const GdkPixbuf,
        dest_width: gint,
        dest_height: gint,
        interp_type: gint,
    ) -> *mut GdkPixbuf;
    pub fn gdk_pixbuf_get_width(pixbuf: *const GdkPixbuf) -> gint;
    pub fn gdk_pixbuf_get_height(pixbuf: *const GdkPixbuf) -> gint;
    pub fn cairo_image_surface_get_width(surface: *mut cairo_surface_t) -> c_int;
    pub fn cairo_image_surface_get_height(surface: *mut cairo_surface_t) -> c_int;
    pub fn cairo_surface_destroy(surface: *mut cairo_surface_t);

    // GTK core
    pub fn gtk_init(argc: *mut c_int, argv: *mut *mut *mut c_char);
    pub fn gtk_main();
    pub fn gtk_main_quit();
    pub fn gtk_settings_get_default() -> *mut GtkSettings;

    // GTK CSS
    pub fn gtk_css_provider_new() -> *mut GtkCssProvider;
    pub fn gtk_css_provider_load_from_data(
        css_provider: *mut GtkCssProvider,
        data: *const c_char,
        length: gssize,
        error: *mut *mut GError,
    ) -> gboolean;
    pub fn gtk_style_context_add_provider_for_screen(
        screen: *mut GdkScreen,
        provider: *mut GtkStyleProvider,
        priority: guint,
    );
    pub fn gtk_widget_get_style_context(widget: *mut GtkWidget) -> *mut GtkStyleContext;
    pub fn gtk_style_context_add_class(context: *mut GtkStyleContext, class_name: *const c_char);
    pub fn gtk_style_context_remove_class(context: *mut GtkStyleContext, class_name: *const c_char);

    // GTK Window
    pub fn gtk_window_new(window_type: gint) -> *mut GtkWidget;
    pub fn gtk_window_set_title(window: *mut GtkWindow, title: *const c_char);
    pub fn gtk_window_set_default_size(window: *mut GtkWindow, width: gint, height: gint);
    pub fn gtk_window_set_transient_for(window: *mut GtkWindow, parent: *mut GtkWindow);
    pub fn gtk_window_set_modal(window: *mut GtkWindow, modal: gboolean);
    pub fn gtk_window_set_position(window: *mut GtkWindow, position: gint);
    pub fn gtk_window_set_icon_name(window: *mut GtkWindow, name: *const c_char);
    pub fn gtk_window_set_icon_from_file(
        window: *mut GtkWindow,
        filename: *const c_char,
        err: *mut *mut GError,
    ) -> gboolean;

    // GTK Widget
    pub fn gtk_widget_show(widget: *mut GtkWidget);
    pub fn gtk_widget_show_all(widget: *mut GtkWidget);
    pub fn gtk_widget_hide(widget: *mut GtkWidget);
    pub fn gtk_widget_get_visible(widget: *mut GtkWidget) -> gboolean;
    pub fn gtk_widget_destroy(widget: *mut GtkWidget);
    pub fn gtk_widget_set_sensitive(widget: *mut GtkWidget, sensitive: gboolean);
    pub fn gtk_widget_grab_focus(widget: *mut GtkWidget);
    pub fn gtk_widget_has_focus(widget: *mut GtkWidget) -> gboolean;
    pub fn gtk_widget_set_hexpand(widget: *mut GtkWidget, expand: gboolean);
    pub fn gtk_widget_set_vexpand(widget: *mut GtkWidget, expand: gboolean);
    pub fn gtk_widget_set_halign(widget: *mut GtkWidget, align: gint);
    pub fn gtk_widget_set_valign(widget: *mut GtkWidget, align: gint);
    pub fn gtk_widget_set_size_request(widget: *mut GtkWidget, width: gint, height: gint);
    pub fn gtk_widget_set_name(widget: *mut GtkWidget, name: *const c_char);
    pub fn gtk_widget_set_tooltip_text(widget: *mut GtkWidget, text: *const c_char);
    pub fn gtk_widget_set_margin_start(widget: *mut GtkWidget, margin: gint);
    pub fn gtk_widget_set_margin_end(widget: *mut GtkWidget, margin: gint);
    pub fn gtk_widget_set_margin_top(widget: *mut GtkWidget, margin: gint);
    pub fn gtk_widget_set_margin_bottom(widget: *mut GtkWidget, margin: gint);

    // GTK Container & Box
    pub fn gtk_container_add(container: *mut GtkContainer, widget: *mut GtkWidget);
    pub fn gtk_container_remove(container: *mut GtkContainer, widget: *mut GtkWidget);
    pub fn gtk_container_get_children(container: *mut GtkContainer) -> *mut GList;
    pub fn gtk_box_new(orientation: gint, spacing: gint) -> *mut GtkWidget;
    pub fn gtk_box_pack_start(
        box_: *mut GtkBox,
        child: *mut GtkWidget,
        expand: gboolean,
        fill: gboolean,
        padding: guint,
    );
    pub fn gtk_box_pack_end(
        box_: *mut GtkBox,
        child: *mut GtkWidget,
        expand: gboolean,
        fill: gboolean,
        padding: guint,
    );
    pub fn gtk_box_reorder_child(box_: *mut GtkBox, child: *mut GtkWidget, position: gint);
    pub fn gtk_box_set_homogeneous(box_: *mut GtkBox, homogeneous: gboolean);

    // GTK Stack
    pub fn gtk_stack_new() -> *mut GtkWidget;
    pub fn gtk_stack_add_named(
        stack: *mut GtkStack,
        child: *mut GtkWidget,
        name: *const c_char,
    );
    pub fn gtk_stack_set_visible_child(stack: *mut GtkStack, child: *mut GtkWidget);
    pub fn gtk_stack_set_visible_child_name(stack: *mut GtkStack, name: *const c_char);
    pub fn gtk_stack_get_visible_child_name(stack: *mut GtkStack) -> *const c_char;
    pub fn gtk_stack_set_transition_type(stack: *mut GtkStack, transition: gint);

    // GTK Buttons, Images, Entry, Label, Separator, ProgressBar, Popover, ScrolledWindow, ComboBox
    pub fn gtk_button_new() -> *mut GtkWidget;
    pub fn gtk_button_new_with_label(label: *const c_char) -> *mut GtkWidget;
    pub fn gtk_button_set_label(button: *mut GtkButton, label: *const c_char);
    pub fn gtk_button_set_image(button: *mut GtkButton, image: *mut GtkWidget);
    pub fn gtk_button_set_always_show_image(button: *mut GtkButton, always_show: gboolean);
    pub fn gtk_button_set_relief(button: *mut GtkButton, relief: gint);
    pub fn gtk_image_new_from_icon_name(icon_name: *const c_char, size: gint) -> *mut GtkWidget;
    pub fn gtk_image_new_from_pixbuf(pixbuf: *mut GdkPixbuf) -> *mut GtkWidget;
    pub fn gtk_image_set_from_icon_name(image: *mut GtkImage, icon_name: *const c_char, size: gint);
    pub fn gtk_image_set_pixel_size(image: *mut GtkImage, pixel_size: gint);

    // GTK FlowBox
    pub fn gtk_flow_box_new() -> *mut GtkWidget;
    pub fn gtk_flow_box_set_selection_mode(flow_box: *mut GtkFlowBox, mode: gint);
    pub fn gtk_flow_box_set_homogeneous(flow_box: *mut GtkFlowBox, homogeneous: gboolean);
    pub fn gtk_flow_box_set_min_children_per_line(flow_box: *mut GtkFlowBox, n_children: guint);
    pub fn gtk_flow_box_set_max_children_per_line(flow_box: *mut GtkFlowBox, n_children: guint);
    pub fn gtk_flow_box_set_column_spacing(flow_box: *mut GtkFlowBox, spacing: guint);
    pub fn gtk_flow_box_set_row_spacing(flow_box: *mut GtkFlowBox, spacing: guint);
    pub fn gtk_flow_box_insert(flow_box: *mut GtkFlowBox, widget: *mut GtkWidget, position: gint);
    pub fn gtk_check_button_new_with_label(label: *const c_char) -> *mut GtkWidget;
    pub fn gtk_toggle_button_set_active(
        toggle_button: *mut GtkToggleButton,
        is_active: gboolean,
    );
    pub fn gtk_toggle_button_get_active(toggle_button: *mut GtkToggleButton) -> gboolean;

    pub fn gtk_entry_new() -> *mut GtkWidget;
    pub fn gtk_entry_get_text(entry: *mut GtkEntry) -> *const c_char;
    pub fn gtk_entry_set_text(entry: *mut GtkEntry, text: *const c_char);
    pub fn gtk_entry_set_placeholder_text(entry: *mut GtkEntry, text: *const c_char);
    pub fn gtk_entry_set_width_chars(entry: *mut GtkEntry, n_chars: gint);
    pub fn gtk_entry_set_input_purpose(entry: *mut GtkEntry, purpose: gint);
    pub fn gtk_editable_select_region(
        editable: *mut GtkEditable,
        start_pos: gint,
        end_pos: gint,
    );

    pub fn gtk_label_new(str_: *const c_char) -> *mut GtkWidget;
    pub fn gtk_label_set_text(label: *mut GtkLabel, str_: *const c_char);
    pub fn gtk_label_set_ellipsize(label: *mut GtkLabel, mode: gint);
    pub fn gtk_label_set_xalign(label: *mut GtkLabel, xalign: gfloat);
    pub fn gtk_label_set_max_width_chars(label: *mut GtkLabel, n_chars: gint);

    pub fn gtk_separator_new(orientation: gint) -> *mut GtkWidget;

    pub fn gtk_progress_bar_new() -> *mut GtkWidget;
    pub fn gtk_progress_bar_set_fraction(pbar: *mut GtkProgressBar, fraction: gdouble);

    pub fn gtk_popover_new(relative_to: *mut GtkWidget) -> *mut GtkWidget;
    pub fn gtk_popover_set_position(popover: *mut GtkPopover, position: gint);
    pub fn gtk_popover_popup(popover: *mut GtkPopover);
    pub fn gtk_popover_popdown(popover: *mut GtkPopover);

    pub fn gtk_scrolled_window_new(hadjustment: gpointer, vadjustment: gpointer) -> *mut GtkWidget;
    pub fn gtk_scrolled_window_set_policy(
        scrolled_window: *mut GtkScrolledWindow,
        hscrollbar_policy: gint,
        vscrollbar_policy: gint,
    );
    pub fn gtk_scrolled_window_set_min_content_height(
        scrolled_window: *mut GtkScrolledWindow,
        height: gint,
    );
    pub fn gtk_scrolled_window_set_max_content_height(
        scrolled_window: *mut GtkScrolledWindow,
        height: gint,
    );
    pub fn gtk_scrolled_window_set_propagate_natural_height(
        scrolled_window: *mut GtkScrolledWindow,
        propagate: gboolean,
    );

    pub fn gtk_combo_box_text_new() -> *mut GtkWidget;
    pub fn gtk_combo_box_text_append(
        combo_box: *mut GtkComboBoxText,
        id: *const c_char,
        text: *const c_char,
    );
    pub fn gtk_combo_box_set_active(combo_box: *mut GtkComboBox, index: gint);
    pub fn gtk_combo_box_get_active(combo_box: *mut GtkComboBox) -> gint;

    // WebKit2GTK 4.1
    pub fn webkit_website_data_manager_new(
        first_option_name: *const c_char,
        ...
    ) -> *mut WebKitWebsiteDataManager;
    pub fn webkit_website_data_manager_clear(
        manager: *mut WebKitWebsiteDataManager,
        types: guint,
        timespan: GTimeSpan,
        cancellable: *mut GCancellable,
        callback: GAsyncReadyCallback,
        user_data: gpointer,
    );
    pub fn webkit_website_data_manager_set_itp_enabled(
        manager: *mut WebKitWebsiteDataManager,
        enabled: gboolean,
    );

    pub fn webkit_web_context_new_with_website_data_manager(
        manager: *mut WebKitWebsiteDataManager,
    ) -> *mut WebKitWebContext;
    pub fn webkit_web_context_new_ephemeral() -> *mut WebKitWebContext;
    pub fn webkit_web_context_set_cache_model(
        context: *mut WebKitWebContext,
        cache_model: gint,
    );
    pub fn webkit_web_context_get_website_data_manager(
        context: *mut WebKitWebContext,
    ) -> *mut WebKitWebsiteDataManager;

    pub fn webkit_web_view_new_with_context(context: *mut WebKitWebContext) -> *mut GtkWidget;
    pub fn webkit_web_view_load_uri(web_view: *mut WebKitWebView, uri: *const c_char);
    pub fn webkit_web_view_load_html(
        web_view: *mut WebKitWebView,
        content: *const c_char,
        base_uri: *const c_char,
    );
    pub fn webkit_web_view_stop_loading(web_view: *mut WebKitWebView);
    pub fn webkit_web_view_reload(web_view: *mut WebKitWebView);
    pub fn webkit_web_view_go_back(web_view: *mut WebKitWebView);
    pub fn webkit_web_view_go_forward(web_view: *mut WebKitWebView);
    pub fn webkit_web_view_can_go_back(web_view: *mut WebKitWebView) -> gboolean;
    pub fn webkit_web_view_can_go_forward(web_view: *mut WebKitWebView) -> gboolean;
    pub fn webkit_web_view_is_loading(web_view: *mut WebKitWebView) -> gboolean;
    pub fn webkit_web_view_get_title(web_view: *mut WebKitWebView) -> *const c_char;
    pub fn webkit_web_view_get_uri(web_view: *mut WebKitWebView) -> *const c_char;
    pub fn webkit_web_view_get_estimated_load_progress(web_view: *mut WebKitWebView) -> gdouble;
    pub fn webkit_web_view_get_settings(web_view: *mut WebKitWebView) -> *mut WebKitSettings;
    pub fn webkit_web_view_set_zoom_level(web_view: *mut WebKitWebView, zoom_level: gdouble);
    pub fn webkit_web_view_get_zoom_level(web_view: *mut WebKitWebView) -> gdouble;
    pub fn webkit_web_view_set_background_color(
        web_view: *mut WebKitWebView,
        rgba: *const GdkRGBA,
    );
    pub fn webkit_web_view_get_user_content_manager(
        web_view: *mut WebKitWebView,
    ) -> *mut WebKitUserContentManager;
    pub fn webkit_web_view_get_find_controller(
        web_view: *mut WebKitWebView,
    ) -> *mut WebKitFindController;
    pub fn webkit_web_view_get_snapshot(
        web_view: *mut WebKitWebView,
        region: gint,
        options: guint,
        cancellable: *mut GCancellable,
        callback: GAsyncReadyCallback,
        user_data: gpointer,
    );
    pub fn webkit_web_view_get_snapshot_finish(
        web_view: *mut WebKitWebView,
        result: *mut GAsyncResult,
        error: *mut *mut GError,
    ) -> *mut cairo_surface_t;

    pub fn webkit_settings_set_user_agent(
        settings: *mut WebKitSettings,
        user_agent: *const c_char,
    );
    pub fn webkit_settings_set_enable_javascript(
        settings: *mut WebKitSettings,
        enabled: gboolean,
    );
    pub fn webkit_settings_set_enable_smooth_scrolling(
        settings: *mut WebKitSettings,
        enabled: gboolean,
    );
    pub fn webkit_settings_set_enable_back_forward_navigation_gestures(
        settings: *mut WebKitSettings,
        enabled: gboolean,
    );
    pub fn webkit_settings_set_enable_developer_extras(
        settings: *mut WebKitSettings,
        enabled: gboolean,
    );
    pub fn webkit_settings_set_enable_html5_local_storage(
        settings: *mut WebKitSettings,
        enabled: gboolean,
    );

    pub fn webkit_user_style_sheet_new(
        source: *const c_char,
        injected_frames: gint,
        level: gint,
        allow_list: *const *const c_char,
        block_list: *const *const c_char,
    ) -> *mut WebKitUserStyleSheet;
    pub fn webkit_user_style_sheet_unref(user_style_sheet: *mut WebKitUserStyleSheet);

    pub fn webkit_user_script_new(
        source: *const c_char,
        injected_frames: gint,
        injection_time: gint,
        allow_list: *const *const c_char,
        block_list: *const *const c_char,
    ) -> *mut WebKitUserScript;
    pub fn webkit_user_script_unref(user_script: *mut WebKitUserScript);

    pub fn webkit_user_content_manager_add_style_sheet(
        manager: *mut WebKitUserContentManager,
        stylesheet: *mut WebKitUserStyleSheet,
    );
    pub fn webkit_user_content_manager_remove_all_style_sheets(
        manager: *mut WebKitUserContentManager,
    );
    pub fn webkit_user_content_manager_add_script(
        manager: *mut WebKitUserContentManager,
        script: *mut WebKitUserScript,
    );
    pub fn webkit_user_content_manager_remove_all_scripts(
        manager: *mut WebKitUserContentManager,
    );

    pub fn webkit_navigation_policy_decision_get_navigation_action(
        decision: *mut WebKitNavigationPolicyDecision,
    ) -> *mut WebKitNavigationAction;
    pub fn webkit_response_policy_decision_is_mime_type_supported(
        decision: *mut WebKitResponsePolicyDecision,
    ) -> gboolean;
    pub fn webkit_navigation_action_get_request(
        navigation: *mut WebKitNavigationAction,
    ) -> *mut WebKitURIRequest;
    pub fn webkit_uri_request_get_uri(request: *mut WebKitURIRequest) -> *const c_char;
    pub fn webkit_policy_decision_use(decision: *mut WebKitPolicyDecision);
    pub fn webkit_policy_decision_ignore(decision: *mut WebKitPolicyDecision);
    pub fn webkit_policy_decision_download(decision: *mut WebKitPolicyDecision);

    // WebKitDownload
    pub fn webkit_download_get_request(download: *mut WebKitDownload) -> *mut WebKitURIRequest;
    pub fn webkit_download_get_destination(download: *mut WebKitDownload) -> *const c_char;
    pub fn webkit_download_set_destination(
        download: *mut WebKitDownload,
        destination: *const c_char,
    );
    pub fn webkit_download_cancel(download: *mut WebKitDownload);
    pub fn webkit_download_get_estimated_progress(download: *mut WebKitDownload) -> gdouble;
    pub fn webkit_download_get_received_data_length(download: *mut WebKitDownload) -> guint64;
    pub fn webkit_download_set_allow_overwrite(
        download: *mut WebKitDownload,
        allowed: gboolean,
    );

    // WebKitFindController
    pub fn webkit_find_controller_search(
        find_controller: *mut WebKitFindController,
        search_text: *const c_char,
        find_options: guint32,
        max_match_count: guint,
    );
    pub fn webkit_find_controller_search_next(find_controller: *mut WebKitFindController);
    pub fn webkit_find_controller_search_previous(find_controller: *mut WebKitFindController);
    pub fn webkit_find_controller_search_finish(find_controller: *mut WebKitFindController);
    pub fn webkit_find_controller_count_matches(
        find_controller: *mut WebKitFindController,
        search_text: *const c_char,
        find_options: guint32,
        max_match_count: guint,
    );
}

/// Converts a Rust string to a NUL-terminated `CString`, replacing interior NULs with spaces.
pub fn to_cstring(s: &str) -> CString {
    CString::new(s).unwrap_or_else(|_| {
        let sanitized = s.replace('\0', " ");
        CString::new(sanitized).expect("sanitized string has no NUL bytes")
    })
}

/// Safely reads a nullable C string pointer into an owned Rust `String`.
pub unsafe fn from_c_str(ptr: *const c_char) -> Option<String> {
    if ptr.is_null() {
        None
    } else {
        Some(CStr::from_ptr(ptr).to_string_lossy().into_owned())
    }
}

/// Destructor callback for `Box<T>` user_data passed to `g_signal_connect_data`.
pub unsafe extern "C" fn drop_boxed<T>(data: gpointer, _closure: gpointer) {
    if !data.is_null() {
        drop(Box::from_raw(data as *mut T));
    }
}

/// Connects a GObject signal with owned `Box<T>` user data freed automatically on disconnect/destroy.
pub unsafe fn connect_signal_owned<T>(
    instance: gpointer,
    signal: &str,
    callback: GCallback,
    data: T,
) -> gulong {
    let sig = to_cstring(signal);
    let boxed = Box::into_raw(Box::new(data)) as gpointer;
    g_signal_connect_data(
        instance,
        sig.as_ptr(),
        callback,
        boxed,
        Some(drop_boxed::<T>),
        0,
    )
}

/// Removes and destroys all children of a `GtkContainer`.
pub unsafe fn clear_container(container: *mut GtkContainer) {
    let children = gtk_container_get_children(container);
    let mut iter = children;
    while !iter.is_null() {
        let widget = (*iter).data as *mut GtkWidget;
        if !widget.is_null() {
            gtk_widget_destroy(widget);
        }
        iter = (*iter).next;
    }
    if !children.is_null() {
        g_list_free(children);
    }
}

/// Returns a null pointer for C optional string arguments.
pub fn null_c_str() -> *const c_char {
    ptr::null()
}
