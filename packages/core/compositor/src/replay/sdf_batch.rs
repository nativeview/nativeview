//! Renderer-agnostic zero-allocation instanced SDF quad batch sink ([`SdfBatchSink`]).
//!
//! Compiles a [`CompositorScene`] via [`super::replay_scene_into`] or
//! [`super::replay_scene_into_clipped`] into a contiguous slice of 96-byte [`SdfQuadInstance`]
//! records. Per-instance `clip_rect` carries the active intersected clip stack so clipped and
//! unclipped UI boxes batch into a single instanced GPU draw call with zero scissor state breaks.

use nativeview_abi::ColorRgba;
use nativeview_engine::LayoutRect;
use nativeview_tables::shape::BoxShape;
use nativeview_tables::tables::FadingEdgeExtents;

use super::sink::{INLINE_DEPTH, InlineStack, ReplaySink, snap_world_rect, translate_rect};
use crate::CompositorScene;
use crate::chunks::LocalPaintOp;
use crate::hooks::sanitize_scale;

/// [`SdfQuadInstance::params`] kind discriminator (`params[2]`) for filled/bordered rounded rects.
pub const SDF_KIND_RECT: f32 = 0.0;

/// [`SdfQuadInstance::params`] kind discriminator (`params[2]`) for analytical Gaussian
/// rounded-rectangle drop shadows.
pub const SDF_KIND_SHADOW: f32 = 1.0;

/// Finite sentinel clip rectangle representing an unclipped viewport (`[-1e9, -1e9, 1e9, 1e9]`).
pub const UNCLIPPED_RECT: [f32; 4] = [-1.0e9, -1.0e9, 1.0e9, 1.0e9];

/// Flat 96-byte GPU-ready instanced SDF quad primitive emitted by [`SdfBatchSink`].
///
/// Designed for direct zero-copy upload (`bytemuck::cast_slice`) into a single instanced vertex
/// buffer across `wgpu` (Metal, Vulkan, D3D12, GLES, WebGPU/WebGL2) or custom GPU backends.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct SdfQuadInstance {
    /// Logical-pixel bounding box `[x, y, width, height]`.
    pub bounds: [f32; 4],
    /// Per-instance logical-pixel clip rectangle `[min_x, min_y, max_x, max_y]`.
    pub clip_rect: [f32; 4],
    /// Per-corner border radii `[top_left, top_right, bottom_right, bottom_left]` in logical pixels.
    pub radii: [f32; 4],
    /// Fill color `[r, g, b, a]` in `0.0..=1.0`, with inherited opacity folded into `a`.
    pub fill_rgba: [f32; 4],
    /// Border/stroke color `[r, g, b, a]` in `0.0..=1.0`, with inherited opacity folded into `a`.
    pub border_rgba: [f32; 4],
    /// `[border_width, shadow_blur, kind_bits, reserved]`.
    /// `kind_bits`: [`SDF_KIND_RECT`] (`0.0`) = rect/border, [`SDF_KIND_SHADOW`] (`1.0`) = shadow.
    pub params: [f32; 4],
}

const _: () = assert!(core::mem::size_of::<SdfQuadInstance>() == 96);

#[derive(Clone, Copy, Default)]
struct TransformEntry {
    tx: f32,
    ty: f32,
}

/// Zero-allocation [`ReplaySink`] that flattens a [`CompositorScene`] into a single batch of
/// [`SdfQuadInstance`] quads.
///
/// Retains its backing `Vec<SdfQuadInstance>` capacity across frames (`clear()` resets length to 0
/// without freeing) and tracks clip, opacity, and translation stacks inline up to depth 64.
pub struct SdfBatchSink {
    instances: Vec<SdfQuadInstance>,
    clip_stack: InlineStack<[f32; 4], INLINE_DEPTH>,
    opacity_stack: InlineStack<f32, INLINE_DEPTH>,
    transform_stack: InlineStack<TransformEntry, INLINE_DEPTH>,
    scale: f32,
    unsupported_ops: u32,
}

impl Default for SdfBatchSink {
    fn default() -> Self {
        Self::new()
    }
}

impl SdfBatchSink {
    /// Creates an empty [`SdfBatchSink`] with default logical scale `1.0`.
    #[must_use]
    pub fn new() -> Self {
        Self::with_capacity(0)
    }

    /// Creates an empty [`SdfBatchSink`] pre-sized for `capacity` quad instances.
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            instances: Vec::with_capacity(capacity),
            clip_stack: InlineStack::new(),
            opacity_stack: InlineStack::new(),
            transform_stack: InlineStack::new(),
            scale: 1.0,
            unsupported_ops: 0,
        }
    }

    /// Sets the display scale factor used for pixel-snapped caret rectangles.
    #[inline]
    pub fn set_scale(&mut self, scale: f32) {
        self.scale = sanitize_scale(scale);
    }

    /// Clears all emitted instances, stacks, and counters while retaining allocated capacity.
    #[inline]
    pub fn clear(&mut self) {
        self.instances.clear();
        self.clip_stack.clear();
        self.opacity_stack.clear();
        self.transform_stack.clear();
        self.unsupported_ops = 0;
    }

    /// Returns the compiled slice of [`SdfQuadInstance`] primitives in CSS paint order.
    #[inline]
    #[must_use]
    pub fn instances(&self) -> &[SdfQuadInstance] {
        &self.instances
    }

    /// Returns the number of ops or non-axis-aligned transforms skipped during the last replay.
    #[inline]
    #[must_use]
    pub const fn unsupported_ops(&self) -> u32 {
        self.unsupported_ops
    }

    #[inline]
    fn current_clip(&self) -> [f32; 4] {
        self.clip_stack.top().unwrap_or(UNCLIPPED_RECT)
    }

    #[inline]
    fn current_opacity(&self) -> f32 {
        self.opacity_stack.top().unwrap_or(1.0)
    }

    #[inline]
    fn current_translation(&self) -> (f32, f32) {
        match self.transform_stack.top() {
            Some(entry) => (entry.tx, entry.ty),
            None => (0.0, 0.0),
        }
    }

    #[inline]
    fn color_with_opacity(&self, color: ColorRgba) -> [f32; 4] {
        const INV_255: f32 = 1.0 / 255.0;
        let alpha = (f32::from(color.a) * INV_255) * self.current_opacity();
        [
            f32::from(color.r) * INV_255,
            f32::from(color.g) * INV_255,
            f32::from(color.b) * INV_255,
            alpha,
        ]
    }

    #[inline]
    fn push_quad(&mut self, quad: SdfQuadInstance) {
        let c = quad.clip_rect;
        if !c[0].is_finite()
            || !c[1].is_finite()
            || !c[2].is_finite()
            || !c[3].is_finite()
            || c[2] <= c[0]
            || c[3] <= c[1]
        {
            return;
        }
        let b = quad.bounds;
        if !b[0].is_finite()
            || !b[1].is_finite()
            || !b[2].is_finite()
            || !b[3].is_finite()
            || b[2] <= 0.0
            || b[3] <= 0.0
        {
            return;
        }
        self.instances.push(quad);
    }

    #[inline]
    fn push_fill_rect(&mut self, rect: LayoutRect, radius: f32, color: ColorRgba) {
        let fill = self.color_with_opacity(color);
        if !fill[3].is_finite() || fill[3] <= 0.0 {
            return;
        }
        let r = if radius.is_finite() { radius.max(0.0) } else { 0.0 };
        let clip_rect = self.current_clip();
        self.push_quad(SdfQuadInstance {
            bounds: [rect.x, rect.y, rect.width, rect.height],
            clip_rect,
            radii: [r, r, r, r],
            fill_rgba: fill,
            border_rgba: [0.0; 4],
            params: [0.0, 0.0, SDF_KIND_RECT, 0.0],
        });
    }
}

impl ReplaySink for SdfBatchSink {
    #[inline]
    fn push_opacity(&mut self, alpha: f32) {
        let clamped = if alpha.is_finite() {
            alpha.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let next = self.current_opacity() * clamped;
        self.opacity_stack.push(next);
    }

    #[inline]
    fn pop_opacity(&mut self) {
        self.opacity_stack.pop();
    }

    #[inline]
    fn push_transform(&mut self, matrix: [f32; 6]) {
        let [a, b, c, d, tx, ty] = matrix;
        let (cur_tx, cur_ty) = self.current_translation();
        let is_translation_only = (a - 1.0).abs() <= 1e-5
            && b.abs() <= 1e-5
            && c.abs() <= 1e-5
            && (d - 1.0).abs() <= 1e-5
            && tx.is_finite()
            && ty.is_finite();
        if is_translation_only {
            self.transform_stack.push(TransformEntry {
                tx: cur_tx + tx,
                ty: cur_ty + ty,
            });
        } else {
            self.unsupported_ops = self.unsupported_ops.saturating_add(1);
            self.transform_stack.push(TransformEntry {
                tx: cur_tx,
                ty: cur_ty,
            });
        }
    }

    #[inline]
    fn push_transform_3d(&mut self, _matrix: [f32; 16]) {
        let (cur_tx, cur_ty) = self.current_translation();
        self.unsupported_ops = self.unsupported_ops.saturating_add(1);
        self.transform_stack.push(TransformEntry { tx: cur_tx, ty: cur_ty });
    }

    #[inline]
    fn pop_transform(&mut self) {
        self.transform_stack.pop();
    }

    #[inline]
    fn push_clip(&mut self, rect: LayoutRect, radius: f32) {
        if !radius.is_finite() || radius > 0.0 {
            self.unsupported_ops = self.unsupported_ops.saturating_add(1);
        }
        let (tx, ty) = self.current_translation();
        let cur = self.current_clip();
        if !rect.x.is_finite()
            || !rect.y.is_finite()
            || !rect.width.is_finite()
            || !rect.height.is_finite()
        {
            self.clip_stack.push([0.0, 0.0, 0.0, 0.0]);
            return;
        }
        let min_x = (rect.x + tx).max(cur[0]);
        let min_y = (rect.y + ty).max(cur[1]);
        let max_x = (rect.x + tx + rect.width.max(0.0)).min(cur[2]);
        let max_y = (rect.y + ty + rect.height.max(0.0)).min(cur[3]);
        self.clip_stack.push([min_x, min_y, max_x, max_y]);
    }

    #[inline]
    fn pop_clip(&mut self) {
        self.clip_stack.pop();
    }

    #[inline]
    fn push_clip_path(&mut self, _rect: LayoutRect, _shape: &BoxShape) {
        self.unsupported_ops = self.unsupported_ops.saturating_add(1);
    }

    #[inline]
    fn push_border_shape_clip(&mut self, _rect: LayoutRect, _shape: &BoxShape, _border_width: f32) {
        self.unsupported_ops = self.unsupported_ops.saturating_add(1);
    }

    #[inline]
    fn push_fading_edge(&mut self, _rect: LayoutRect, _edges: FadingEdgeExtents) {
        self.unsupported_ops = self.unsupported_ops.saturating_add(1);
    }

    #[inline]
    fn paint_local_op(
        &mut self,
        _scene: &CompositorScene,
        op: LocalPaintOp,
        wx: f32,
        wy: f32,
        width: f32,
        height: f32,
    ) {
        let (tx, ty) = self.current_translation();
        let ox = wx + tx;
        let oy = wy + ty;

        match op {
            LocalPaintOp::FillRoundedRect {
                local_rect,
                radius,
                corner_curve,
                color,
            } => {
                if corner_curve == nativeview_tables::tables::CornerCurve::Continuous && radius > 0.0 {
                    self.unsupported_ops = self.unsupported_ops.saturating_add(1);
                }
                let rect = translate_rect(local_rect, ox, oy);
                self.push_fill_rect(rect, radius, color);
            }
            LocalPaintOp::FillSnappedRect {
                local_rect,
                min_local_x,
                max_local_x,
                color,
            } => {
                let rect = snap_world_rect(local_rect, min_local_x, max_local_x, ox, oy, self.scale);
                self.push_fill_rect(rect, 0.0, color);
            }
            LocalPaintOp::StrokeRoundedRect {
                local_rect,
                radius,
                corner_curve,
                width: stroke_w,
                color,
                border_style,
            } => {
                if border_style != nativeview_tables::tables::BorderStyle::Solid {
                    self.unsupported_ops = self.unsupported_ops.saturating_add(1);
                    return;
                }
                if corner_curve == nativeview_tables::tables::CornerCurve::Continuous && radius > 0.0 {
                    self.unsupported_ops = self.unsupported_ops.saturating_add(1);
                }
                let border = self.color_with_opacity(color);
                if !border[3].is_finite() || border[3] <= 0.0 || !stroke_w.is_finite() || stroke_w <= 0.0 {
                    return;
                }
                let rect = translate_rect(local_rect, ox, oy);
                let r = if radius.is_finite() { radius.max(0.0) } else { 0.0 };
                let clip_rect = self.current_clip();
                self.push_quad(SdfQuadInstance {
                    bounds: [rect.x, rect.y, rect.width, rect.height],
                    clip_rect,
                    radii: [r, r, r, r],
                    fill_rgba: [0.0; 4],
                    border_rgba: border,
                    params: [stroke_w, 0.0, SDF_KIND_RECT, 0.0],
                });
            }
            LocalPaintOp::DrawShadow {
                radius,
                offset_x,
                offset_y,
                blur_radius,
                spread_radius,
                color,
                inset,
                ..
            } => {
                if inset {
                    self.unsupported_ops = self.unsupported_ops.saturating_add(1);
                    return;
                }
                let fill = self.color_with_opacity(color);
                if fill[3] <= 0.0 {
                    return;
                }
                let sx = ox + offset_x - spread_radius;
                let sy = oy + offset_y - spread_radius;
                let sw = (width + spread_radius * 2.0).max(0.0);
                let sh = (height + spread_radius * 2.0).max(0.0);
                let r = if radius > 0.0 {
                    (radius + spread_radius).max(0.0)
                } else {
                    0.0
                };
                let clip_rect = self.current_clip();
                self.push_quad(SdfQuadInstance {
                    bounds: [sx, sy, sw, sh],
                    clip_rect,
                    radii: [r, r, r, r],
                    fill_rgba: fill,
                    border_rgba: [0.0; 4],
                    params: [0.0, blur_radius.max(0.0), SDF_KIND_SHADOW, 0.0],
                });
            }
            LocalPaintOp::PushLocalClip {
                local_rect, radius, ..
            } => {
                self.push_clip(translate_rect(local_rect, wx, wy), radius);
            }
            LocalPaintOp::PopLocalClip => {
                self.pop_clip();
            }
            LocalPaintOp::FillRoundedRectGradient { .. }
            | LocalPaintOp::FillShape { .. }
            | LocalPaintOp::FillShapeGradient { .. }
            | LocalPaintOp::StrokeShape { .. }
            | LocalPaintOp::StrokeBoxBorders { .. }
            | LocalPaintOp::DrawFocusRing { .. }
            | LocalPaintOp::DrawShapeShadow { .. }
            | LocalPaintOp::DrawText { .. }
            | LocalPaintOp::DrawParagraph { .. }
            | LocalPaintOp::Plugin { .. } => {
                self.unsupported_ops = self.unsupported_ops.saturating_add(1);
            }
        }
    }

    #[inline]
    fn paint_scrollbar_thumb(&mut self, rect: LayoutRect, radius: f32, color: ColorRgba) {
        let (tx, ty) = self.current_translation();
        self.push_fill_rect(translate_rect(rect, tx, ty), radius, color);
    }

    #[inline]
    fn paint_backdrop(&mut self, rect: LayoutRect, color: ColorRgba) {
        self.push_fill_rect(rect, 0.0, color);
    }
}
