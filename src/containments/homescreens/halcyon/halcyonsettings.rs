// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2025 Devin Lin &lt;devin@kde.org&gt;
// SPDX-License-Identifier: GPL-2.0-or-later

use std::fmt;

/// The KConfig operations used by HalcyonSettings.
///
/// Implementations should address keys in the named group, with the empty string
/// denoting the applet's root config group. This boundary replaces the Plasma
/// Applet/KConfig dependency without changing the settings module's behavior.
pub trait HalcyonSettingsConfig {
    fn has_key(&self, group: &str, key: &str) -> bool;
    fn read_string(&self, group: &str, key: &str, default: &str) -> String;
    fn read_i32(&self, group: &str, key: &str, default: i32) -> i32;
    fn read_bool(&self, group: &str, key: &str, default: bool) -> bool;
    fn write_string(&mut self, group: &str, key: &str, value: &str);
    fn write_i32(&mut self, group: &str, key: &str, value: i32);
    fn write_bool(&mut self, group: &str, key: &str, value: bool);
    fn delete_entry(&mut self, group: &str, key: &str);
    fn sync(&mut self);
}

/// C++ can carry an enum value outside its declared enumerators when reading a
/// stored integer; `Other` preserves that raw value instead of silently
/// normalizing the user's existing configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WallpaperBlurEffect {
    None,
    Simple,
    Full,
    Other(i32),
}

impl WallpaperBlurEffect {
    pub const fn from_raw(value: i32) -> Self {
        match value {
            0 => Self::None,
            1 => Self::Simple,
            2 => Self::Full,
            value => Self::Other(value),
        }
    }

    pub const fn to_raw(self) -> i32 {
        match self {
            Self::None => 0,
            Self::Simple => 1,
            Self::Full => 2,
            Self::Other(value) => value,
        }
    }
}

impl Default for WallpaperBlurEffect {
    fn default() -> Self {
        Self::Full
    }
}

type ChangedHandler = Box<dyn FnMut()>;

/// Settings exposed by the Halcyon homescreen containment.
pub struct HalcyonSettings {
    wallpaper_blur_effect: WallpaperBlurEffect,
    double_tap_to_lock: bool,
    config: Option<Box<dyn HalcyonSettingsConfig>>,
    wallpaper_blur_effect_changed: Vec<ChangedHandler>,
    double_tap_to_lock_changed: Vec<ChangedHandler>,
}

impl fmt::Debug for HalcyonSettings {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("HalcyonSettings")
            .field("wallpaper_blur_effect", &self.wallpaper_blur_effect)
            .field("double_tap_to_lock", &self.double_tap_to_lock)
            .field("has_config", &self.config.is_some())
            .finish_non_exhaustive()
    }
}

impl Default for HalcyonSettings {
    fn default() -> Self {
        Self::new()
    }
}

impl HalcyonSettings {
    const CONFIG_GROUP: &'static str = "Halcyon";
    const PINNED_KEY: &'static str = "pinned";
    const WALLPAPER_BLUR_KEY: &'static str = "wallpaperBlurEffect";
    const DOUBLE_TAP_TO_LOCK_KEY: &'static str = "doubleTapToLock";
    const LEGACY_PINNED_KEY: &'static str = "Pinned";

    /// Create settings with the source defaults. Without a config adapter the
    /// config group is empty, matching `configGroup()` for a null applet.
    pub fn new() -> Self {
        Self {
            wallpaper_blur_effect: WallpaperBlurEffect::Full,
            double_tap_to_lock: true,
            config: None,
            wallpaper_blur_effect_changed: Vec::new(),
            double_tap_to_lock_changed: Vec::new(),
        }
    }

    /// Construct settings backed by the applet's config storage.
    pub fn with_config<C: HalcyonSettingsConfig + 'static>(config: C) -> Self {
        let mut settings = Self::new();
        settings.config = Some(Box::new(config));
        settings
    }

    pub fn pinned(&self) -> String {
        self.config.as_ref().map_or_else(
            || "{}".to_owned(),
            |config| config.read_string(Self::CONFIG_GROUP, Self::PINNED_KEY, "{}"),
        )
    }

    /// Save pinned applications separately from the other options because the
    /// homescreen changes this value directly.
    pub fn set_pinned(&mut self, pinned_json: impl AsRef<str>) {
        if let Some(config) = self.config.as_mut() {
            config.write_string(Self::CONFIG_GROUP, Self::PINNED_KEY, pinned_json.as_ref());
            config.sync();
        }
    }

    pub fn wallpaper_blur_effect(&self) -> WallpaperBlurEffect {
        self.wallpaper_blur_effect
    }

    pub fn set_wallpaper_blur_effect(&mut self, wallpaper_blur_effect: WallpaperBlurEffect) {
        if self.wallpaper_blur_effect != wallpaper_blur_effect {
            self.wallpaper_blur_effect = wallpaper_blur_effect;
            Self::emit(&mut self.wallpaper_blur_effect_changed);
            self.save();
        }
    }

    pub fn double_tap_to_lock(&self) -> bool {
        self.double_tap_to_lock
    }

    pub fn set_double_tap_to_lock(&mut self, double_tap_to_lock: bool) {
        if self.double_tap_to_lock != double_tap_to_lock {
            self.double_tap_to_lock = double_tap_to_lock;
            Self::emit(&mut self.double_tap_to_lock_changed);
            self.save();
        }
    }

    pub fn on_wallpaper_blur_effect_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.wallpaper_blur_effect_changed.push(Box::new(handler));
    }

    pub fn on_double_tap_to_lock_changed<F>(&mut self, handler: F)
    where
        F: FnMut() + 'static,
    {
        self.double_tap_to_lock_changed.push(Box::new(handler));
    }

    /// Migrate the pre-Plasma 6.5 root-level `Pinned` option, then reload the
    /// current settings and emit both property notifications as the source does.
    pub fn load(&mut self) {
        self.migrate_config_from_plasma6_4();

        if let Some(config) = self.config.as_ref() {
            self.wallpaper_blur_effect = WallpaperBlurEffect::from_raw(config.read_i32(
                Self::CONFIG_GROUP,
                Self::WALLPAPER_BLUR_KEY,
                WallpaperBlurEffect::Full.to_raw(),
            ));
            self.double_tap_to_lock =
                config.read_bool(Self::CONFIG_GROUP, Self::DOUBLE_TAP_TO_LOCK_KEY, true);
        } else {
            self.wallpaper_blur_effect = WallpaperBlurEffect::Full;
            self.double_tap_to_lock = true;
        }

        Self::emit(&mut self.double_tap_to_lock_changed);
        Self::emit(&mut self.wallpaper_blur_effect_changed);
    }

    fn save(&mut self) {
        if let Some(config) = self.config.as_mut() {
            config.write_i32(
                Self::CONFIG_GROUP,
                Self::WALLPAPER_BLUR_KEY,
                self.wallpaper_blur_effect.to_raw(),
            );
            config.write_bool(
                Self::CONFIG_GROUP,
                Self::DOUBLE_TAP_TO_LOCK_KEY,
                self.double_tap_to_lock,
            );
            config.sync();
        }
    }

    fn migrate_config_from_plasma6_4(&mut self) {
        let Some(config) = self.config.as_mut() else {
            return;
        };

        if !config.has_key("", Self::LEGACY_PINNED_KEY)
            || config.has_key(Self::CONFIG_GROUP, Self::PINNED_KEY)
        {
            return;
        }

        let old_pinned = config.read_string("", Self::LEGACY_PINNED_KEY, "{}");
        config.write_string(Self::CONFIG_GROUP, Self::PINNED_KEY, &old_pinned);
        config.delete_entry("", Self::LEGACY_PINNED_KEY);
        config.sync();
    }

    fn emit(handlers: &mut [ChangedHandler]) {
        for handler in handlers {
            handler();
        }
    }
}

// BLOCKED(port): The source's concrete persistence implementation is Plasma::Applet/KConfig.
// This crate has no Rust Plasma applet/KConfig adapter, so callers must provide the real
// storage adapter through `with_config`; the settings logic and group/key migration are
// implemented here and do not substitute in-memory storage for persistent applet config.
