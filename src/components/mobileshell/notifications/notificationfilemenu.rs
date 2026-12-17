// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-License-Identifier: GPL-2.0-or-later

//! Behavior model for the notification file context menu.
//!
//! The upstream implementation delegates native menu rendering and file operations to
//! Qt/KDE. This module keeps the menu construction and action flow independent of those
//! toolkits; a host supplies the platform operations through `NotificationFileMenuBackend`.

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Url(String);

impl Url {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn is_valid(&self) -> bool {
        let Some((scheme, rest)) = self.0.split_once(':') else {
            return false;
        };
        !scheme.is_empty()
            && scheme.chars().enumerate().all(|(index, character)| {
                character.is_ascii_alphabetic()
                    || (index > 0
                        && (character.is_ascii_digit() || matches!(character, '+' | '-' | '.')))
            })
            && !rest.chars().any(char::is_control)
    }

    pub fn most_local_url(&self) -> Self {
        if let Some(path) = self.local_path() {
            Self::new(format!("file://{path}"))
        } else {
            self.clone()
        }
    }

    pub fn local_path(&self) -> Option<String> {
        let rest = self.0.strip_prefix("file://")?;
        let path = if let Some(path) = rest.strip_prefix("localhost/") {
            format!("/{path}")
        } else if rest.starts_with('/') {
            rest.to_owned()
        } else {
            return None;
        };
        Some(path)
    }

    pub fn display_string(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VisualParent {
    pub id: u64,
    pub has_window: bool,
    pub global_x: f64,
    pub global_y: f64,
    pub width: f64,
    pub height: f64,
    pub right_to_left: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MenuPosition {
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuAction {
    OpenContainingFolder,
    OpenWith(String),
    Copy,
    CopyLocation,
    MoveToTrash,
    Delete,
    ContextAction(String),
    Properties,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuEntry {
    Action(MenuAction),
    Separator,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileCapabilities {
    pub supports_listing: bool,
    pub is_local: bool,
    pub supports_moving: bool,
    pub supports_deleting: bool,
    pub show_delete_command: bool,
    pub open_with_actions: Vec<String>,
    pub context_actions: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NotificationFileMenuModel {
    pub entries: Vec<MenuEntry>,
}

impl NotificationFileMenuModel {
    fn build(capabilities: &FileCapabilities) -> Self {
        let mut entries = Vec::new();

        if capabilities.supports_listing {
            entries.push(MenuEntry::Action(MenuAction::OpenContainingFolder));
        }

        entries.extend(
            capabilities
                .open_with_actions
                .iter()
                .cloned()
                .map(|name| MenuEntry::Action(MenuAction::OpenWith(name))),
        );

        entries.push(MenuEntry::Action(MenuAction::Copy));
        entries.push(MenuEntry::Action(MenuAction::CopyLocation));
        entries.push(MenuEntry::Separator);

        let can_trash = capabilities.is_local && capabilities.supports_moving;
        if can_trash {
            entries.push(MenuEntry::Action(MenuAction::MoveToTrash));
        }

        if capabilities.supports_deleting && (!can_trash || capabilities.show_delete_command) {
            entries.push(MenuEntry::Action(MenuAction::Delete));
        }

        entries.push(MenuEntry::Separator);
        entries.extend(
            capabilities
                .context_actions
                .iter()
                .cloned()
                .map(|name| MenuEntry::Action(MenuAction::ContextAction(name))),
        );
        entries.push(MenuEntry::Separator);
        entries.push(MenuEntry::Action(MenuAction::Properties));

        Self { entries }
    }
}

/// Platform operations required by the original KDE-backed menu.
///
/// Implementations provide file-item metadata, menu presentation, clipboard integration,
/// file operations, and the native properties dialog. Keeping these operations behind a
/// trait avoids introducing Qt/QML or assuming a particular Slint host integration.
pub trait NotificationFileMenuBackend {
    fn file_capabilities(&mut self, url: &Url) -> FileCapabilities;
    fn menu_size(&mut self, menu: &NotificationFileMenuModel) -> (f64, f64);
    fn present_menu(
        &mut self,
        parent: VisualParent,
        position: MenuPosition,
        menu: NotificationFileMenuModel,
    );
    fn ungrab_mouse(&mut self, parent: VisualParent);
    fn highlight_in_file_manager(&mut self, url: &Url);
    fn trigger_open_with_action(&mut self, url: &Url, action: &str);
    fn copy_urls_to_clipboard(&mut self, url: &Url, most_local_url: &Url);
    fn set_clipboard_text(&mut self, text: &str);
    fn move_to_trash(&mut self, url: &Url);
    fn delete_file(&mut self, url: &Url);
    fn trigger_context_action(&mut self, url: &Url, action: &str);
    fn show_properties(&mut self, url: &Url);
}

#[derive(Default)]
pub struct NotificationFileMenu {
    url: Url,
    visual_parent: Option<VisualParent>,
    visible: bool,
    url_changed_handlers: Vec<Box<dyn FnMut()>>,
    visual_parent_changed_handlers: Vec<Box<dyn FnMut()>>,
    visible_changed_handlers: Vec<Box<dyn FnMut()>>,
    action_triggered_handlers: Vec<Box<dyn FnMut(MenuAction)>>,
}

impl NotificationFileMenu {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn url(&self) -> &Url {
        &self.url
    }

    pub fn set_url(&mut self, url: Url) {
        if self.url != url {
            self.url = url;
            for handler in &mut self.url_changed_handlers {
                handler();
            }
        }
    }

    pub fn visual_parent(&self) -> Option<VisualParent> {
        self.visual_parent
    }

    pub fn set_visual_parent(&mut self, visual_parent: Option<VisualParent>) {
        if self.visual_parent == visual_parent {
            return;
        }
        self.visual_parent = visual_parent;
        for handler in &mut self.visual_parent_changed_handlers {
            handler();
        }
    }

    /// Call when the parent item is destroyed. This mirrors QPointer's nulling and
    /// the `destroyed` connection in the original implementation.
    pub fn visual_parent_destroyed(&mut self) {
        if self.visual_parent.take().is_some() {
            for handler in &mut self.visual_parent_changed_handlers {
                handler();
            }
        }
    }

    pub fn visible(&self) -> bool {
        self.visible
    }

    /// As in the original class, setting visibility to false does not close the menu;
    /// setting it to true asks `open` to display it at the default coordinate.
    pub fn set_visible<B: NotificationFileMenuBackend>(&mut self, visible: bool, backend: &mut B) {
        if self.visible == visible {
            return;
        }
        if visible {
            self.open(0, 0, backend);
        }
    }

    pub fn on_url_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.url_changed_handlers.push(Box::new(handler));
    }

    pub fn on_visual_parent_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.visual_parent_changed_handlers.push(Box::new(handler));
    }

    pub fn on_visible_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.visible_changed_handlers.push(Box::new(handler));
    }

    pub fn on_action_triggered<F>(&mut self, handler: F)
    where
        F: FnMut(MenuAction) + 'static,
    {
        self.action_triggered_handlers.push(Box::new(handler));
    }

    /// Build and present the menu. The `(-1, -1)` coordinate convention aligns its
    /// bottom-left corner to the visual parent's bottom-left, matching the source.
    pub fn open<B: NotificationFileMenuBackend>(&mut self, x: i32, y: i32, backend: &mut B) {
        let Some(parent) = self.visual_parent else {
            return;
        };
        if !parent.has_window || !self.url.is_valid() {
            return;
        }

        let capabilities = backend.file_capabilities(&self.url);
        let menu = NotificationFileMenuModel::build(&capabilities);

        // Equivalent to the zero-delay mouse-ungrab workaround before popup.
        backend.ungrab_mouse(parent);

        let position = if x == -1 && y == -1 {
            let (menu_width, _) = backend.menu_size(&menu);
            let mut global_x = parent.global_x;
            if !parent.right_to_left {
                global_x += parent.width - menu_width;
            }
            MenuPosition {
                x: global_x,
                y: parent.global_y + parent.height,
            }
        } else {
            MenuPosition {
                x: parent.global_x + f64::from(x),
                y: parent.global_y + f64::from(y),
            }
        };

        backend.present_menu(parent, position, menu);
        self.visible = true;
        for handler in &mut self.visible_changed_handlers {
            handler();
        }
    }

    /// Handle a selected action and forward the source `QMenu::triggered` signal.
    pub fn trigger_action<B: NotificationFileMenuBackend>(
        &mut self,
        action: MenuAction,
        backend: &mut B,
    ) {
        match &action {
            MenuAction::OpenContainingFolder => backend.highlight_in_file_manager(&self.url),
            MenuAction::OpenWith(name) => backend.trigger_open_with_action(&self.url, name),
            MenuAction::Copy => {
                let most_local_url = self.url.most_local_url();
                backend.copy_urls_to_clipboard(&self.url, &most_local_url);
            }
            MenuAction::CopyLocation => {
                let path = self
                    .url
                    .local_path()
                    .filter(|path| !path.is_empty())
                    .unwrap_or_else(|| self.url.display_string().to_owned());
                backend.set_clipboard_text(&path);
            }
            MenuAction::MoveToTrash => backend.move_to_trash(&self.url),
            MenuAction::Delete => backend.delete_file(&self.url),
            MenuAction::ContextAction(name) => {
                backend.trigger_context_action(&self.url, name);
            }
            MenuAction::Properties => backend.show_properties(&self.url),
        }

        for handler in &mut self.action_triggered_handlers {
            handler(action.clone());
        }
    }

    /// Called by the host when the presented menu hides.
    pub fn menu_hidden(&mut self) {
        self.visible = false;
        for handler in &mut self.visible_changed_handlers {
            handler();
        }
    }
}
