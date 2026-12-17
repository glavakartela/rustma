// SPDX-FileCopyrightText: 2026 Kulesha Evgeniy <voovdop@gmail.com>
// SPDX-FileCopyrightText: 2025 Micah Stanley <stanleymicah@proton.me>
// SPDX-License-Identifier: GPL-2.0-or-later

use crate::components_mobileshell_masklayer_masklayer::{MaskLayer, SourceItem};

/// Rust-side state for the QQuickItem MaskManager.
///
/// The source owns a child MaskLayer and applies geometry to it when the
/// component completes. Width and height changes are forwarded afterward.
/// NOTE(port): The Rust MaskLayer API has no QQuickItem geometry interface, so
/// the child layer's position, size, and z value are represented as state here.
pub struct MaskManager {
    mask_layer: MaskLayer,
    width: f64,
    height: f64,
    z: f64,
    mask_layer_x: f64,
    mask_layer_y: f64,
    mask_layer_width: f64,
    mask_layer_height: f64,
    mask_layer_z: f64,
    component_completed: bool,
}

impl MaskManager {
    /// Creates the manager and its owned mask layer.
    pub fn new() -> Self {
        Self {
            mask_layer: MaskLayer::new(),
            width: 0.0,
            height: 0.0,
            z: 0.0,
            mask_layer_x: 0.0,
            mask_layer_y: 0.0,
            mask_layer_width: 0.0,
            mask_layer_height: 0.0,
            mask_layer_z: 0.0,
            component_completed: false,
        }
    }

    /// Applies the manager's current geometry to its child layer, matching
    /// `MaskManager::componentComplete`.
    pub fn component_complete(&mut self) {
        self.mask_layer_x = 0.0;
        self.mask_layer_y = 0.0;
        self.mask_layer_width = self.width;
        self.mask_layer_height = self.height;
        self.mask_layer_z = self.z;
        self.component_completed = true;
    }

    /// Returns the manager-owned mask layer.
    pub fn mask_layer(&self) -> &MaskLayer {
        &self.mask_layer
    }

    /// Returns mutable access to the manager-owned mask layer.
    pub fn mask_layer_mut(&mut self) -> &mut MaskLayer {
        &mut self.mask_layer
    }

    /// Adds a source item to the mask. `None` represents a null source pointer.
    pub fn assign_to_mask(&mut self, item: Option<SourceItem>) {
        match item {
            Some(item) => self.mask_layer.add_item(item),
            None => eprintln!("Cannot assign a null item to a mask."),
        }
    }

    /// Updates manager width and forwards the change after component completion.
    pub fn set_width(&mut self, width: f64) {
        self.width = width;
        if self.component_completed {
            self.mask_layer_width = width;
        }
    }

    /// Updates manager height and forwards the change after component completion.
    pub fn set_height(&mut self, height: f64) {
        self.height = height;
        if self.component_completed {
            self.mask_layer_height = height;
        }
    }

    /// Sets manager z. The source copies z to the layer during component completion.
    pub fn set_z(&mut self, z: f64) {
        self.z = z;
    }

    pub fn width(&self) -> f64 {
        self.width
    }

    pub fn height(&self) -> f64 {
        self.height
    }

    pub fn mask_layer_x(&self) -> f64 {
        self.mask_layer_x
    }

    pub fn mask_layer_y(&self) -> f64 {
        self.mask_layer_y
    }

    pub fn mask_layer_width(&self) -> f64 {
        self.mask_layer_width
    }

    pub fn mask_layer_height(&self) -> f64 {
        self.mask_layer_height
    }

    pub fn mask_layer_z(&self) -> f64 {
        self.mask_layer_z
    }
}

impl Default for MaskManager {
    fn default() -> Self {
        Self::new()
    }
}
