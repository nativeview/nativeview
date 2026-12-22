//! Deferred Skia `Canvas` scope stack (`Opacity`, `Transform`, `Clip`, `ShapeClip`,
//! `FadingEdge`) shared by retained `CompositorScene` replay and
//! flat `DisplayList` rendering, avoiding offscreen layer allocation for empty/culled subtrees.

use nativeview_engine::LayoutRect;
use nativeview_tables::BoxShape;
use nativeview_tables::tables::{BlendMode, CornerCurve, FadingEdgeExtents, MaskImage};
use skia_safe::canvas::SaveLayerRec;
use skia_safe::{Canvas, M44, Matrix, Paint, Rect};

use crate::gpu::skia::graphics::GradientScratch;
use crate::gpu::skia::mask::{blend_mode_layer_paint, draw_mask_layer, MaskSlotPool};
use crate::gpu::skia::shapes::{apply_box_shape_clip, apply_clip_curved, draw_fading_edge_mask};

const INLINE_SCOPE_DEPTH: usize = 64;
const INLINE_SHAPE_DEPTH: usize = 16;

#[derive(Clone, Copy)]
pub(crate) enum DeferredScope {
    Opacity(f32),
    Transform([f32; 6]),
    Transform3D([f32; 16]),
    Clip(LayoutRect, f32, CornerCurve),
    /// `clip-path` / `border-shape` clip: `(rect, shape stack index, inset_px)`.
    ShapeClip(LayoutRect, u32, f32),
    FadingEdge(LayoutRect, FadingEdgeExtents),
    /// `filter` group: index into the filter layer paints.
    Filter(u32),
    /// `mix-blend-mode` group: composites the node subtree with the given CSS blend mode.
    BlendMode(BlendMode),
    /// `mask-image` group: `(world_rect, index into MaskSlotPool)`.
    MaskImage(LayoutRect, u32),
}

pub(crate) struct ScopeStack {
    inline: [DeferredScope; INLINE_SCOPE_DEPTH],
    len: usize,
    flushed: usize,
    overflow: Vec<DeferredScope>,
    shapes_inline: [BoxShape; INLINE_SHAPE_DEPTH],
    shapes_len: usize,
    shapes_overflow: Vec<BoxShape>,
    /// Layer paints of pushed [`DeferredScope::Filter`] scopes (stack order).
    filters: Vec<Paint>,
}

impl ScopeStack {
    #[inline]
    pub(crate) fn new() -> Self {
        Self {
            inline: [DeferredScope::Opacity(1.0); INLINE_SCOPE_DEPTH],
            len: 0,
            flushed: 0,
            overflow: Vec::new(),
            shapes_inline: [const { BoxShape::None }; INLINE_SHAPE_DEPTH],
            shapes_len: 0,
            shapes_overflow: Vec::new(),
            filters: Vec::new(),
        }
    }

    /// Pushes a [`DeferredScope::MaskImage`] storing `mask` into `pool` with zero warm allocs.
    #[inline]
    pub(crate) fn push_mask_layer(
        &mut self,
        rect: LayoutRect,
        mask: &MaskImage,
        pool: &mut MaskSlotPool,
    ) {
        let idx = pool.push(mask);
        self.push(DeferredScope::MaskImage(rect, idx));
    }

    /// Pushes a [`DeferredScope::Filter`] grouping everything until its pop under `paint`'s
    /// image filter.
    #[inline]
    pub(crate) fn push_filter(&mut self, paint: Paint) {
        let idx = self.filters.len() as u32;
        self.filters.push(paint);
        self.push(DeferredScope::Filter(idx));
    }

    #[inline]
    pub(crate) fn push(&mut self, scope: DeferredScope) {
        if self.len < INLINE_SCOPE_DEPTH {
            self.inline[self.len] = scope;
        } else {
            self.overflow.push(scope);
        }
        self.len += 1;
    }

    /// Pushes a [`DeferredScope::ShapeClip`] clipping to `shape` anchored at `rect`, inset along its
    /// normals by `inset_px` (`0` for `clip-path`, `border_width` for a `border-shape` overflow clip).
    #[inline]
    pub(crate) fn push_shape_clip(&mut self, rect: LayoutRect, shape: &BoxShape, inset_px: f32) {
        let idx = self.shapes_len;
        if idx < INLINE_SHAPE_DEPTH {
            self.shapes_inline[idx] = shape.clone();
        } else {
            self.shapes_overflow.push(shape.clone());
        }
        self.shapes_len += 1;
        self.push(DeferredScope::ShapeClip(rect, idx as u32, inset_px));
    }

    #[inline]
    fn shape(&self, idx: u32) -> &BoxShape {
        let i = idx as usize;
        if i < INLINE_SHAPE_DEPTH {
            &self.shapes_inline[i]
        } else {
            &self.shapes_overflow[i - INLINE_SHAPE_DEPTH]
        }
    }

    #[inline]
    fn pop_shape(&mut self) {
        if self.shapes_len == 0 {
            return;
        }
        self.shapes_len -= 1;
        if self.shapes_len < INLINE_SHAPE_DEPTH {
            self.shapes_inline[self.shapes_len] = BoxShape::None;
        } else {
            self.shapes_overflow.pop();
        }
    }

    #[inline]
    fn get(&self, idx: usize) -> DeferredScope {
        if idx < INLINE_SCOPE_DEPTH {
            self.inline[idx]
        } else {
            self.overflow[idx - INLINE_SCOPE_DEPTH]
        }
    }

    #[inline]
    fn flush_range(&mut self, canvas: &Canvas, end: usize) {
        while self.flushed < end {
            match self.get(self.flushed) {
                DeferredScope::Opacity(alpha) => {
                    if alpha >= 0.999 {
                        canvas.save();
                    } else {
                        canvas.save_layer_alpha_f(None, alpha);
                    }
                }
                DeferredScope::Transform(matrix) => {
                    canvas.save();
                    if matrix.iter().all(|v| v.is_finite()) {
                        let m = Matrix::new_all(
                            matrix[0], matrix[2], matrix[4], matrix[1], matrix[3], matrix[5], 0.0,
                            0.0, 1.0,
                        );
                        canvas.concat(&m);
                    }
                }
                DeferredScope::Transform3D(matrix) => {
                    canvas.save();
                    if matrix.iter().all(|v| v.is_finite()) {
                        canvas.concat_44(&M44::col_major(&matrix));
                    }
                }
                DeferredScope::Clip(rect, radius, curve) => {
                    canvas.save();
                    apply_clip_curved(canvas, rect, radius, curve);
                }
                DeferredScope::ShapeClip(rect, shape_idx, inset_px) => {
                    canvas.save();
                    apply_box_shape_clip(canvas, rect, self.shape(shape_idx), inset_px);
                }
                DeferredScope::FadingEdge(rect, _) => {
                    let b = Rect::from_xywh(
                        rect.x,
                        rect.y,
                        rect.width.max(0.0),
                        rect.height.max(0.0),
                    );
                    canvas.save_layer(&SaveLayerRec::default().bounds(&b));
                }
                DeferredScope::Filter(idx) => {
                    canvas.save_layer(&SaveLayerRec::default().paint(&self.filters[idx as usize]));
                }
                DeferredScope::BlendMode(mode) => {
                    if mode.is_normal() {
                        canvas.save();
                    } else {
                        let paint = blend_mode_layer_paint(mode);
                        canvas.save_layer(&SaveLayerRec::default().paint(&paint));
                    }
                }
                DeferredScope::MaskImage(rect, _) => {
                    let b = Rect::from_xywh(
                        rect.x,
                        rect.y,
                        rect.width.max(0.0),
                        rect.height.max(0.0),
                    );
                    canvas.save_layer(&SaveLayerRec::default().bounds(&b));
                }
            }
            self.flushed += 1;
        }
    }

    #[inline]
    pub(crate) fn flush_to_canvas(&mut self, canvas: &Canvas) {
        self.flush_range(canvas, self.len);
    }

    /// Prepares `canvas` for a [`nativeview_compositor::PluginPaintPhase::BeforeBackground`] draw
    /// (such as backdrop blur). When an unflushed translucent `Opacity` scope is pending on the
    /// node itself, flushes scopes before it, temporarily applies any nested transforms/clips
    /// without pushing an isolated empty opacity layer, and returns `Some((opacity, save_count))`
    /// so the plugin can sample the live parent backdrop and composite at `opacity`.
    #[inline]
    pub(crate) fn flush_for_before_background(&mut self, canvas: &Canvas) -> Option<(f32, usize)> {
        let mut first_translucent = None;
        for i in self.flushed..self.len {
            if let DeferredScope::Opacity(a) = self.get(i)
                && a < 0.999
            {
                first_translucent = Some(i);
                break;
            }
        }
        let Some(first) = first_translucent else {
            self.flush_to_canvas(canvas);
            return None;
        };
        for i in first..self.len {
            if matches!(
                self.get(i),
                DeferredScope::FadingEdge(_, _)
                    | DeferredScope::Filter(_)
                    | DeferredScope::BlendMode(_)
                    | DeferredScope::MaskImage(_, _)
            ) {
                self.flush_to_canvas(canvas);
                return None;
            }
        }
        self.flush_range(canvas, first);
        let saved = canvas.save();
        let mut alpha = 1.0f32;
        for i in self.flushed..self.len {
            match self.get(i) {
                DeferredScope::Opacity(a) => alpha *= a,
                DeferredScope::Transform(matrix) => {
                    if matrix.iter().all(|v| v.is_finite()) {
                        let m = Matrix::new_all(
                            matrix[0], matrix[2], matrix[4], matrix[1], matrix[3], matrix[5], 0.0,
                            0.0, 1.0,
                        );
                        canvas.concat(&m);
                    }
                }
                DeferredScope::Transform3D(matrix) => {
                    if matrix.iter().all(|v| v.is_finite()) {
                        canvas.concat_44(&M44::col_major(&matrix));
                    }
                }
                DeferredScope::Clip(rect, radius, curve) => {
                    apply_clip_curved(canvas, rect, radius, curve);
                }
                DeferredScope::ShapeClip(rect, shape_idx, inset_px) => {
                    apply_box_shape_clip(canvas, rect, self.shape(shape_idx), inset_px);
                }
                DeferredScope::FadingEdge(_, _)
                | DeferredScope::Filter(_)
                | DeferredScope::BlendMode(_)
                | DeferredScope::MaskImage(_, _) => {}
            }
        }
        Some((alpha.clamp(0.0, 1.0), saved))
    }

    #[inline]
    pub(crate) fn pop(
        &mut self,
        canvas: &Canvas,
        mask_paint: &mut Paint,
        grad_scratch: &mut GradientScratch,
        masks: &mut MaskSlotPool,
    ) {
        if self.len == 0 {
            return;
        }
        let popped = self.get(self.len - 1);
        self.len -= 1;
        if self.len >= INLINE_SCOPE_DEPTH {
            self.overflow.pop();
        }
        if matches!(popped, DeferredScope::ShapeClip(..)) {
            self.pop_shape();
        }
        if matches!(popped, DeferredScope::Filter(_)) {
            self.filters.pop();
        }
        let was_flushed = self.flushed > self.len;
        if was_flushed {
            match popped {
                DeferredScope::FadingEdge(rect, edges) => {
                    draw_fading_edge_mask(canvas, rect, edges, mask_paint);
                }
                DeferredScope::MaskImage(rect, idx) => {
                    if let Some(mask) = masks.get(idx) {
                        draw_mask_layer(canvas, rect, mask, mask_paint, grad_scratch);
                    }
                }
                _ => {}
            }
            canvas.restore();
            self.flushed = self.len;
        }
        if matches!(popped, DeferredScope::MaskImage(..)) {
            masks.pop();
        }
    }
}
