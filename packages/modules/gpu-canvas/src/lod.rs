//! Pure-Rust level-of-detail (LOD) threshold helpers for 10k–100k primitive scenes.

/// Screen-space pixel and zoom thresholds driving progressive detail.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LodPolicy {
    /// Minimum diameter in pixels below which circles/nodes are culled.
    pub min_circle_diameter_px: f32,
    /// Minimum extent (max(w, h)) in pixels below which rounded rects are culled.
    pub min_rect_extent_px: f32,
    /// Screen-space stroke width (px) below which edges begin fading out.
    pub edge_fade_start_px: f32,
    /// Screen-space stroke width (px) at or below which edges are completely hidden.
    pub edge_fade_end_px: f32,
    /// Zoom below which callers should prefer aggregated edge bundles over individual edges.
    pub bundle_zoom_threshold: f32,
    /// Zoom at or above which node/container labels become readable.
    pub label_zoom_threshold: f32,
}

impl Default for LodPolicy {
    fn default() -> Self {
        Self {
            min_circle_diameter_px: 0.75,
            min_rect_extent_px: 1.0,
            edge_fade_start_px: 0.65,
            edge_fade_end_px: 0.15,
            bundle_zoom_threshold: 0.35,
            label_zoom_threshold: 0.85,
        }
    }
}

/// Hermite smoothstep interpolation clamped to `[0.0, 1.0]`.
#[inline]
#[must_use]
pub fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    if (edge1 - edge0).abs() <= 1e-12 {
        return if x >= edge1 { 1.0 } else { 0.0 };
    }
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl LodPolicy {
    /// Returns whether a circle with world `radius` and per-primitive `lod_min_px` should render.
    #[inline]
    #[must_use]
    pub fn circle_visible(&self, radius_world: f32, lod_min_px: f32, zoom: f32) -> bool {
        let diam_px = 2.0 * radius_world.max(0.0) * zoom;
        diam_px >= self.min_circle_diameter_px.max(lod_min_px)
    }

    /// Returns whether a rounded rect with world `size` should render at `zoom`.
    #[inline]
    #[must_use]
    pub fn rect_visible(&self, size_world: [f32; 2], zoom: f32) -> bool {
        size_world[0].max(size_world[1]) * zoom >= self.min_rect_extent_px
    }

    /// Computes effective edge opacity `[0.0, 1.0]` for an edge of world `width` at `zoom`.
    #[inline]
    #[must_use]
    pub fn edge_opacity(&self, base_opacity: f32, width_world: f32, lod_min_px: f32, zoom: f32) -> f32 {
        let px = width_world.max(0.0) * zoom;
        if px < lod_min_px {
            return 0.0;
        }
        let fade = smoothstep(self.edge_fade_end_px, self.edge_fade_start_px, px);
        (base_opacity * fade).clamp(0.0, 1.0)
    }

    /// Returns `true` when zoomed out far enough that cluster edge bundles should replace raw edges.
    #[inline]
    #[must_use]
    pub fn use_edge_bundles(&self, zoom: f32) -> bool {
        zoom < self.bundle_zoom_threshold
    }

    /// Returns `true` when zoomed in far enough to render crisp text labels.
    #[inline]
    #[must_use]
    pub fn show_labels(&self, zoom: f32) -> bool {
        zoom >= self.label_zoom_threshold
    }
}
