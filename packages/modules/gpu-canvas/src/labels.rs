//! Instanced GPU text labels (`LabelInstance`, `GlyphQuadInstance`) and greedy O(N)
//! non-overlapping screen-space label placement (`place_labels`).

use core::cmp::Reverse;

use bytemuck::{Pod, Zeroable};

use crate::atlas::GlyphAtlas;
use crate::camera::Camera2D;
use crate::font::{BuiltinSdfFont, GlyphRasterizer};
use crate::lod::LodPolicy;
use crate::primitives::{Aabb2D, ColorRgba32, PrimitiveId};

/// Vertical alignment of a [`LabelInstance`] relative to its `world_pos` anchor.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum LabelAnchor {
    /// Horizontally and vertically centered on `world_pos`.
    #[default]
    Center,
    /// Horizontally centered above `world_pos` by `offset_world` world units + `offset_px` pixels.
    Above {
        /// Upward offset in world units (e.g. a node's radius).
        offset_world: f32,
        /// Additional upward offset in screen pixels.
        offset_px: f32,
    },
    /// Horizontally centered below `world_pos` by `offset_world` world units + `offset_px` pixels.
    Below {
        /// Downward offset in world units (e.g. a node's radius).
        offset_world: f32,
        /// Additional downward offset in screen pixels.
        offset_px: f32,
    },
}

/// Retained CPU label specification anchored in world space.
#[derive(Clone, Debug, PartialEq)]
pub struct LabelInstance {
    /// Associated primitive handle for picking or selection correlation.
    pub id: PrimitiveId,
    /// World-space anchor point `[x, y]`.
    pub world_pos: [f32; 2],
    /// UTF-8 label text to lay out and render.
    pub text: String,
    /// Target screen-space font size in pixels.
    pub font_size_px: f32,
    /// Foreground text color.
    pub color: ColorRgba32,
    /// Higher priority places first (e.g., selected = 1000, hovered = 500, cluster = 100, leaf = 0).
    pub priority: i32,
    /// Vertical anchor alignment relative to `world_pos`.
    pub anchor: LabelAnchor,
    /// Optional per-label minimum zoom override (`<= 0.0` defers to [`LodPolicy::label_zoom_threshold`]).
    pub min_zoom: f32,
}

impl LabelInstance {
    /// Creates a centered world-anchored label with priority `0`.
    #[must_use]
    pub fn new(
        id: PrimitiveId,
        world_pos: [f32; 2],
        text: impl Into<String>,
        font_size_px: f32,
        color: ColorRgba32,
    ) -> Self {
        Self {
            id,
            world_pos,
            text: text.into(),
            font_size_px: font_size_px.max(4.0),
            color,
            priority: 0,
            anchor: LabelAnchor::Center,
            min_zoom: 0.0,
        }
    }

    /// Sets greedy placement priority (higher values win collisions).
    #[inline]
    #[must_use]
    pub fn with_priority(mut self, priority: i32) -> Self {
        self.priority = priority;
        self
    }

    /// Sets vertical anchor placement relative to `world_pos`.
    #[inline]
    #[must_use]
    pub fn with_anchor(mut self, anchor: LabelAnchor) -> Self {
        self.anchor = anchor;
        self
    }

    /// Sets a per-label minimum zoom threshold overriding [`LodPolicy::label_zoom_threshold`].
    #[inline]
    #[must_use]
    pub fn with_min_zoom(mut self, min_zoom: f32) -> Self {
        self.min_zoom = min_zoom;
        self
    }
}

/// 64-byte 16-byte-aligned instanced GPU glyph quad (zero `serde_json`, WebGL2/WebGPU portable).
///
/// Storing `world_anchor` + screen-space `px_offset` / `px_size` lets the GPU vertex shader
/// project the anchor through `CameraUniform` in O(1) during pan while keeping crisp screen-pixel
/// glyph dimensions.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct GlyphQuadInstance {
    /// World-space label anchor projected by the vertex shader.
    pub world_anchor: [f32; 2],
    /// Screen-pixel offset from the projected anchor to the glyph quad's top-left corner.
    pub px_offset: [f32; 2],
    /// Screen-pixel `[width, height]` of the glyph quad.
    pub px_size: [f32; 2],
    /// Top-left normalized atlas UV coordinate.
    pub uv_min: [f32; 2],
    /// Bottom-right normalized atlas UV coordinate.
    pub uv_max: [f32; 2],
    /// `[is_sdf (1.0 or 0.0), sdf_spread_px]` parameters for fragment anti-aliasing.
    pub sdf_params: [f32; 2],
    /// Linear/sRGB RGBA tint color `[r, g, b, a]`.
    pub color: [f32; 4],
}

const _: () = {
    assert!(core::mem::size_of::<GlyphQuadInstance>() == 64);
};

/// Tuning parameters for greedy non-overlapping screen-space label placement.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LabelPlacementConfig {
    /// Hard cap on simultaneously placed labels per frame (keeps draw/CPU budget bounded on 100k nodes).
    pub max_labels: usize,
    /// Minimum separation in screen pixels between any two placed label rectangles.
    pub padding_px: f32,
    /// Screen-space occupancy grid cell dimension in pixels.
    pub cell_size_px: f32,
    /// Minimum `priority` at which a label renders even when `zoom < lod.label_zoom_threshold`
    /// (e.g., always show the selected/hovered node's label).
    pub always_show_priority: i32,
}

impl Default for LabelPlacementConfig {
    fn default() -> Self {
        Self {
            max_labels: 256,
            padding_px: 4.0,
            cell_size_px: 64.0,
            always_show_priority: 500,
        }
    }
}

/// Typed index into a [`crate::GpuScene2D::labels`] slice.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LabelIndex(pub usize);

/// Result entry describing one label accepted by [`place_labels`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacedLabel {
    /// Index of the accepted label inside the input `labels` slice.
    pub label_index: LabelIndex,
    /// Primitive handle copied from the source [`LabelInstance::id`].
    pub id: PrimitiveId,
    /// Screen-space bounding rectangle `[min_x, min_y]..[max_x, max_y]` in pixels.
    pub screen_rect: Aabb2D,
}

/// Runs greedy priority-ordered non-overlapping label placement in O(visible) time using a flat
/// screen-space occupancy grid, emitting packed [`GlyphQuadInstance`]s into `out_quads`.
pub fn place_labels(
    labels: &[LabelInstance],
    camera: &Camera2D,
    lod: &LodPolicy,
    config: &LabelPlacementConfig,
    atlas: &mut GlyphAtlas,
    out_placed: &mut Vec<PlacedLabel>,
    out_quads: &mut Vec<GlyphQuadInstance>,
) {
    place_labels_with_rasterizer(
        labels,
        camera,
        lod,
        config,
        atlas,
        &BuiltinSdfFont,
        (out_placed, out_quads),
    );
}

/// Same as [`place_labels`] using a custom [`GlyphRasterizer`].
pub fn place_labels_with_rasterizer(
    labels: &[LabelInstance],
    camera: &Camera2D,
    lod: &LodPolicy,
    config: &LabelPlacementConfig,
    atlas: &mut GlyphAtlas,
    rasterizer: &dyn GlyphRasterizer,
    outputs: (&mut Vec<PlacedLabel>, &mut Vec<GlyphQuadInstance>),
) {
    let (out_placed, out_quads) = outputs;
    out_placed.clear();
    out_quads.clear();
    if labels.is_empty() || config.max_labels == 0 {
        return;
    }

    let zoom = camera.zoom;
    let show_all = lod.show_labels(zoom);
    let frustum = camera.visible_bounds().expand(64.0 / zoom.max(camera.min_zoom));

    // 1. Collect frustum + LOD eligible label indices.
    let mut candidates: Vec<(i32, usize)> = Vec::new();
    for (idx, lbl) in labels.iter().enumerate() {
        if lbl.text.is_empty() {
            continue;
        }
        let zoom_ok = if lbl.priority >= config.always_show_priority {
            true
        } else if lbl.min_zoom > 0.0 {
            zoom >= lbl.min_zoom
        } else {
            show_all
        };
        if !zoom_ok {
            continue;
        }
        if !frustum.contains_point(lbl.world_pos) {
            continue;
        }
        candidates.push((lbl.priority, idx));
    }
    if candidates.is_empty() {
        return;
    }

    // 2. Priority descending, then deterministic original index ascending.
    candidates.sort_unstable_by_key(|&(prio, idx)| (Reverse(prio), idx));

    // 3. Flat screen-space occupancy grid for O(1) overlap rejection.
    let vw = camera.viewport[0].max(1.0);
    let vh = camera.viewport[1].max(1.0);
    let cell = config.cell_size_px.max(16.0);
    let cols = ((vw / cell).ceil() as usize).clamp(1, 256);
    let rows = ((vh / cell).ceil() as usize).clamp(1, 256);
    let mut grid: Vec<Vec<usize>> = vec![Vec::new(); cols * rows];
    let pad = config.padding_px.max(0.0);
    let line_h = rasterizer.native_line_height().max(1.0);

    for &(_, idx) in &candidates {
        if out_placed.len() >= config.max_labels {
            break;
        }
        let lbl = &labels[idx];
        let [text_w, text_h] = atlas.measure_text_with(&lbl.text, lbl.font_size_px, rasterizer);
        if text_w <= 0.0 || text_h <= 0.0 {
            continue;
        }

        let (anchor_world, base_off_x, base_off_y) = match lbl.anchor {
            LabelAnchor::Center => (lbl.world_pos, -0.5 * text_w, -0.5 * text_h),
            LabelAnchor::Above {
                offset_world,
                offset_px,
            } => (
                [lbl.world_pos[0], lbl.world_pos[1] - offset_world],
                -0.5 * text_w,
                -text_h - offset_px,
            ),
            LabelAnchor::Below {
                offset_world,
                offset_px,
            } => (
                [lbl.world_pos[0], lbl.world_pos[1] + offset_world],
                -0.5 * text_w,
                offset_px,
            ),
        };

        let anchor_scr = camera.world_to_screen(anchor_world);
        let min_x = anchor_scr[0] + base_off_x;
        let min_y = anchor_scr[1] + base_off_y;
        let max_x = min_x + text_w;
        let max_y = min_y + text_h;
        if max_x < 0.0 || min_x > vw || max_y < 0.0 || min_y > vh {
            continue;
        }

        let rect = Aabb2D::new([min_x, min_y], [max_x, max_y]);
        let padded = rect.expand(pad);

        let c0 = ((padded.min[0] / cell).floor() as isize).clamp(0, cols as isize - 1) as usize;
        let c1 = ((padded.max[0] / cell).floor() as isize).clamp(0, cols as isize - 1) as usize;
        let r0 = ((padded.min[1] / cell).floor() as isize).clamp(0, rows as isize - 1) as usize;
        let r1 = ((padded.max[1] / cell).floor() as isize).clamp(0, rows as isize - 1) as usize;

        let mut overlaps = false;
        'check: for r in r0..=r1 {
            for c in c0..=c1 {
                for &existing_i in &grid[r * cols + c] {
                    if out_placed[existing_i].screen_rect.intersects(padded) {
                        overlaps = true;
                        break 'check;
                    }
                }
            }
        }
        if overlaps {
            continue;
        }

        let placed_idx = out_placed.len();
        out_placed.push(PlacedLabel {
            label_index: LabelIndex(idx),
            id: lbl.id,
            screen_rect: rect,
        });
        for r in r0..=r1 {
            for c in c0..=c1 {
                grid[r * cols + c].push(placed_idx);
            }
        }

        // Emit one instanced GPU glyph quad per non-empty character.
        let scale = lbl.font_size_px / line_h;
        let mut pen_x = base_off_x;
        for ch in lbl.text.chars() {
            let m = atlas.ensure_with(ch, rasterizer);
            if m.size[0] > 0.0 && m.size[1] > 0.0 {
                out_quads.push(GlyphQuadInstance {
                    world_anchor: anchor_world,
                    px_offset: [pen_x + m.bearing[0] * scale, base_off_y + m.bearing[1] * scale],
                    px_size: [m.size[0] * scale, m.size[1] * scale],
                    uv_min: m.uv_min,
                    uv_max: m.uv_max,
                    sdf_params: [if m.is_sdf { 1.0 } else { 0.0 }, m.sdf_spread * scale],
                    color: lbl.color.0,
                });
            }
            pen_x += m.advance * scale;
        }
    }
}
