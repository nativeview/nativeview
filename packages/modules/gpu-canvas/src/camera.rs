//! O(1) 2D pan/zoom camera and 32-byte GPU uniform representation.

use bytemuck::{Pod, Zeroable};

use crate::primitives::Aabb2D;

/// Interactive 2D orthographic camera (`pan` in world units at the viewport center, `zoom` in
/// screen pixels per world unit, `viewport` in logical or physical pixels).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera2D {
    /// World-space coordinate positioned at the center of the viewport.
    pub pan: [f32; 2],
    /// Scale factor in pixels per world unit (strictly positive).
    pub zoom: f32,
    /// Viewport dimensions `[width, height]` in pixels.
    pub viewport: [f32; 2],
    /// Minimum allowed zoom when calling [`Self::set_zoom`] or [`Self::zoom_at`].
    pub min_zoom: f32,
    /// Maximum allowed zoom when calling [`Self::set_zoom`] or [`Self::zoom_at`].
    pub max_zoom: f32,
}

impl Default for Camera2D {
    fn default() -> Self {
        Self::new([800.0, 600.0])
    }
}

impl Camera2D {
    /// Creates a camera centered at `(0, 0)` with zoom `1.0` for `viewport` pixels.
    #[must_use]
    pub fn new(viewport: [f32; 2]) -> Self {
        Self {
            pan: [0.0, 0.0],
            zoom: 1.0,
            viewport: [viewport[0].max(1.0), viewport[1].max(1.0)],
            min_zoom: 1e-4,
            max_zoom: 1e4,
        }
    }

    /// Updates viewport dimensions in pixels (clamped to `>= 1.0`).
    #[inline]
    pub fn set_viewport(&mut self, width: f32, height: f32) {
        self.viewport = [width.max(1.0), height.max(1.0)];
    }

    /// Sets zoom clamped to `[min_zoom, max_zoom]`, ignoring non-finite inputs.
    #[inline]
    pub fn set_zoom(&mut self, zoom: f32) {
        if zoom.is_finite() {
            self.zoom = zoom.clamp(self.min_zoom, self.max_zoom);
        }
    }

    /// Pans the camera by a screen-space pointer drag delta `[dx_px, dy_px]`.
    #[inline]
    pub fn pan_by_screen(&mut self, delta_px: [f32; 2]) {
        if delta_px[0].is_finite() && delta_px[1].is_finite() && self.zoom > 0.0 {
            self.pan[0] -= delta_px[0] / self.zoom;
            self.pan[1] -= delta_px[1] / self.zoom;
        }
    }

    /// Multiplies zoom by `factor` while keeping the world point under `screen_pt` stationary.
    pub fn zoom_at(&mut self, screen_pt: [f32; 2], factor: f32) {
        if !factor.is_finite() || factor <= 0.0 {
            return;
        }
        let before = self.screen_to_world(screen_pt);
        self.set_zoom(self.zoom * factor);
        let after = self.screen_to_world(screen_pt);
        self.pan[0] += before[0] - after[0];
        self.pan[1] += before[1] - after[1];
    }

    /// Centers and zooms the camera so `bounds` fits inside `viewport` with `padding_px` margin.
    pub fn fit_bounds(&mut self, bounds: Aabb2D, padding_px: f32) {
        let pad = padding_px.max(0.0);
        let avail_w = (self.viewport[0] - 2.0 * pad).max(1.0);
        let avail_h = (self.viewport[1] - 2.0 * pad).max(1.0);
        let bw = bounds.width().max(1e-4);
        let bh = bounds.height().max(1e-4);
        self.pan = bounds.center();
        self.set_zoom((avail_w / bw).min(avail_h / bh));
    }

    /// Projects a world-space point into top-left screen pixel coordinates.
    #[inline]
    #[must_use]
    pub fn world_to_screen(&self, world: [f32; 2]) -> [f32; 2] {
        [
            (world[0] - self.pan[0]) * self.zoom + 0.5 * self.viewport[0],
            (world[1] - self.pan[1]) * self.zoom + 0.5 * self.viewport[1],
        ]
    }

    /// Unprojects a top-left screen pixel coordinate into world-space coordinates.
    #[inline]
    #[must_use]
    pub fn screen_to_world(&self, screen: [f32; 2]) -> [f32; 2] {
        let inv_z = 1.0 / self.zoom.max(self.min_zoom);
        [
            (screen[0] - 0.5 * self.viewport[0]) * inv_z + self.pan[0],
            (screen[1] - 0.5 * self.viewport[1]) * inv_z + self.pan[1],
        ]
    }

    /// Projects a world-space point directly into WebGPU clip space (`[-1, 1]`, Y-up).
    #[inline]
    #[must_use]
    pub fn world_to_ndc(&self, world: [f32; 2]) -> [f32; 2] {
        let sx = (world[0] - self.pan[0]) * self.zoom;
        let sy = (world[1] - self.pan[1]) * self.zoom;
        [
            (2.0 * sx) / self.viewport[0].max(1.0),
            -(2.0 * sy) / self.viewport[1].max(1.0),
        ]
    }

    /// Returns the currently visible world-space frustum AABB.
    #[inline]
    #[must_use]
    pub fn visible_bounds(&self) -> Aabb2D {
        let inv_z = 1.0 / self.zoom.max(self.min_zoom);
        let half_w = 0.5 * self.viewport[0] * inv_z;
        let half_h = 0.5 * self.viewport[1] * inv_z;
        Aabb2D::new(
            [self.pan[0] - half_w, self.pan[1] - half_h],
            [self.pan[0] + half_w, self.pan[1] + half_h],
        )
    }

    /// Packs the camera into a 32-byte GPU uniform payload (O(1) upload on pan/zoom).
    #[inline]
    #[must_use]
    pub fn to_uniform(&self) -> CameraUniform {
        let w = self.viewport[0].max(1.0);
        let h = self.viewport[1].max(1.0);
        let z = self.zoom.max(self.min_zoom);
        CameraUniform {
            pan_zoom_inv: [self.pan[0], self.pan[1], z, 1.0 / z],
            viewport_inv: [w, h, 2.0 / w, 2.0 / h],
        }
    }
}

/// 32-byte 16-byte-aligned WGSL uniform buffer layout for [`Camera2D`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct CameraUniform {
    /// `[pan.x, pan.y, zoom, 1.0 / zoom]`
    pub pan_zoom_inv: [f32; 4],
    /// `[viewport.x, viewport.y, 2.0 / viewport.x, 2.0 / viewport.y]`
    pub viewport_inv: [f32; 4],
}

const _: () = {
    assert!(core::mem::size_of::<CameraUniform>() == 32);
};
