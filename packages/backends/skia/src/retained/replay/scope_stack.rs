//! Skia side of the deferred scope stack shared by retained `CompositorScene` replay and flat
//! `DisplayList` rendering: [`DeferredScopes`] tracks what is pending, this module opens and closes
//! the `Canvas` layers.

use nativeview_compositor::{DeferredScopes, PoppedScope};
use nativeview_engine::LayoutRect;
use nativeview_tables::BoxShape;
use nativeview_tables::filter::FilterStages;
use nativeview_tables::tables::{CornerCurve, MaskImage, MaskImageKind};
use skia_safe::canvas::SaveLayerRec;
use skia_safe::{Canvas, ClipOp, M44, Matrix, Paint, Rect, TileMode};

use crate::gpu::renderer_cache::SkiaRendererCaches;
use crate::gpu::skia::filters::{draw_backdrop_filter_cached, get_or_build_filter_chain};
use crate::gpu::skia::graphics::GradientScratch;
use crate::gpu::skia::mask::{blend_mode_layer_paint, MaskSlotPool};
use crate::gpu::skia::shapes::{
    apply_box_shape_clip, apply_clip_curved, build_box_shape_path, draw_fading_edge_mask,
};

/// A scope whose filter payload indexes the stack's filter layer paints.
pub(crate) type DeferredScope = nativeview_compositor::DeferredScope<u32>;

pub(crate) struct ScopeStack {
    scopes: DeferredScopes<u32>,
    /// Bit `i` is set when stack entry `i` is a `DeferredScope::CutoutClip` with `clip_to_box: true`.
    /// Depths `>= 64` fall back to `DeferredScope::MaskImage` (`save_layer` + `DstIn`/`DstOut`).
    cutout_clip_to_box: u64,
    /// Bit `i` is set when a `DeferredScope::MaskImage` at stack index `i` is fused into the
    /// backdrop-filter `Opacity` layer directly below it (applies `DstIn` on pop with 0 restores).
    fused_mask_bits: u128,
    /// Overflow indices (`>= 128`) of fused `MaskImage` scopes so deep stacks also mask both
    /// backdrop and foreground atomically (empty/0-alloc for normal stacks `< 128`).
    fused_mask_overflow: Vec<usize>,
    /// Mirror of `scopes.flushed` so `flush_range` knows each flushed scope's stack index.
    flushed: usize,
}

/// Applies a transform or clip scope to the current canvas state; `false` for scopes that need a
/// layer of their own.
fn apply_in_place(
    canvas: &Canvas,
    scope: DeferredScope,
    scopes: &DeferredScopes<u32>,
    clip_to_box: bool,
) -> bool {
    match scope {
        DeferredScope::Transform(m) => {
            if m.iter().all(|v| v.is_finite()) {
                canvas.concat(&Matrix::new_all(m[0], m[2], m[4], m[1], m[3], m[5], 0.0, 0.0, 1.0));
            }
        }
        DeferredScope::Transform3D(m) => {
            if m.iter().all(|v| v.is_finite()) {
                canvas.concat_44(&M44::col_major(&m));
            }
        }
        DeferredScope::Clip(rect, radius, curve) => apply_clip_curved(canvas, rect, radius, curve),
        DeferredScope::ShapeClip(rect, slot, inset_px) => {
            apply_box_shape_clip(canvas, rect, scopes.shape(slot), inset_px);
        }
        DeferredScope::CutoutClip(rect, start, count) => {
            if clip_to_box {
                let clip_r = if rect.x.is_finite()
                    && rect.y.is_finite()
                    && rect.width.is_finite()
                    && rect.height.is_finite()
                {
                    Rect::from_xywh(rect.x, rect.y, rect.width.max(0.0), rect.height.max(0.0))
                } else {
                    Rect::new_empty()
                };
                canvas.clip_rect(clip_r, ClipOp::Intersect, true);
            }
            for i in 0..count {
                let path = build_box_shape_path(rect, scopes.cutout_shape(start, i), 0.0);
                if !path.is_empty() {
                    canvas.clip_path(&path, ClipOp::Difference, true);
                }
            }
        }
        _ => return false,
    }
    true
}

impl ScopeStack {
    #[inline]
    pub(crate) fn new() -> Self {
        Self {
            scopes: DeferredScopes::new(),
            cutout_clip_to_box: 0,
            fused_mask_bits: 0,
            fused_mask_overflow: Vec::new(),
            flushed: 0,
        }
    }

    /// Pushes a zero-`saveLayer` [`DeferredScope::CutoutClip`] for `MaskImageKind::Cutout` masks
    /// (both `clip_to_box: false` and `clip_to_box: true` up to stack depth 64), or a
    /// [`DeferredScope::MaskImage`] storing `mask` into `pool` with zero warm allocs.
    #[inline]
    pub(crate) fn push_mask_layer(
        &mut self,
        rect: LayoutRect,
        mask: &MaskImage,
        pool: &mut MaskSlotPool,
    ) {
        if let MaskImageKind::Cutout { shapes, clip_to_box } = &mask.kind
            && (!*clip_to_box || self.scopes.len() < 64)
        {
            let idx = self.scopes.len();
            if idx < 64 {
                if *clip_to_box {
                    self.cutout_clip_to_box |= 1u64 << idx;
                } else {
                    self.cutout_clip_to_box &= !(1u64 << idx);
                }
            }
            self.scopes.push_cutout_clip(rect, shapes);
            return;
        }
        let idx = pool.push(mask);
        self.push(DeferredScope::MaskImage(rect, idx));
    }

    /// Pushes a [`DeferredScope::Filter`] grouping everything until its pop under `paint`'s
    /// image filter, reusing `filters` scratch capacity so warm frames allocate nothing.
    #[inline]
    pub(crate) fn push_filter(&mut self, paint: Paint, filters: &mut Vec<Paint>) {
        let idx = filters.len() as u32;
        filters.push(paint);
        self.push(DeferredScope::Filter(idx));
    }

    #[inline]
    pub(crate) fn push(&mut self, scope: DeferredScope) {
        self.scopes.push(scope);
    }

    /// See [`DeferredScopes::push_shape_clip`].
    #[inline]
    pub(crate) fn push_shape_clip(&mut self, rect: LayoutRect, shape: &BoxShape, inset_px: f32) {
        self.scopes.push_shape_clip(rect, shape, inset_px);
    }

    #[inline]
    fn flush_range(&mut self, canvas: &Canvas, filters: &[Paint], end: usize) {
        let cutout_clip_to_box = self.cutout_clip_to_box;
        let mut cur_idx = self.flushed;
        self.scopes.flush_to(end, |scope, scopes| {
            let idx = cur_idx;
            cur_idx += 1;
            let layer = SaveLayerRec::default();
            match scope {
                DeferredScope::Opacity(alpha) if alpha < 0.999 => {
                    canvas.save_layer_alpha_f(None, alpha);
                }
                DeferredScope::BlendMode(mode) if !mode.is_normal() => {
                    canvas.save_layer(&layer.paint(&blend_mode_layer_paint(mode)));
                }
                DeferredScope::Filter(idx) => {
                    canvas.save_layer(&layer.paint(&filters[idx as usize]));
                }
                DeferredScope::FadingEdge(rect, _) | DeferredScope::MaskImage(rect, _) => {
                    let (w, h) = (rect.width.max(0.0), rect.height.max(0.0));
                    canvas.save_layer(&layer.bounds(&Rect::from_xywh(rect.x, rect.y, w, h)));
                }
                _ => {
                    let clip_to_box = idx < 64 && (cutout_clip_to_box & (1u64 << idx)) != 0;
                    canvas.save();
                    apply_in_place(canvas, scope, scopes, clip_to_box);
                }
            }
            1
        });
        self.flushed = cur_idx;
    }

    #[inline]
    pub(crate) fn flush_to_canvas(&mut self, canvas: &Canvas, filters: &[Paint]) {
        self.flush_range(canvas, filters, self.scopes.len());
    }

    /// Prepares `canvas` for a [`nativeview_compositor::PluginPaintPhase::BeforeBackground`] draw
    /// (such as backdrop blur). When an unflushed translucent `Opacity` scope is pending on the
    /// node itself, flushes scopes before it, temporarily applies any nested transforms/clips
    /// without pushing an isolated empty opacity layer, and returns `Some((opacity, save_count))`
    /// so the plugin can sample the live parent backdrop and composite at `opacity`.
    #[inline]
    pub(crate) fn flush_for_before_background(
        &mut self,
        canvas: &Canvas,
        filters: &[Paint],
    ) -> Option<(f32, usize)> {
        let first = self
            .scopes
            .pending()
            .find_map(|(i, s)| matches!(s, DeferredScope::Opacity(a) if a < 0.999).then_some(i));
        let needs_layer = |s: DeferredScope| {
            matches!(
                s,
                DeferredScope::FadingEdge(..)
                    | DeferredScope::Filter(_)
                    | DeferredScope::BlendMode(_)
                    | DeferredScope::MaskImage(..)
            )
        };
        let Some(first) = first.filter(|&first| {
            !self.scopes.pending().any(|(i, s)| i >= first && needs_layer(s))
        }) else {
            self.flush_to_canvas(canvas, filters);
            return None;
        };
        self.flush_range(canvas, filters, first);
        let saved = canvas.save();
        let mut alpha = 1.0f32;
        for (idx, scope) in self.scopes.pending() {
            if let DeferredScope::Opacity(a) = scope {
                alpha *= a;
            } else {
                let clip_to_box = idx < 64 && (self.cutout_clip_to_box & (1u64 << idx)) != 0;
                apply_in_place(canvas, scope, &self.scopes, clip_to_box);
            }
        }
        Some((alpha.clamp(0.0, 1.0), saved))
    }

    /// Paints a node's `backdrop-filter` uniformly across retained and DisplayList replay:
    /// flushes all ancestor isolation scopes (preserving ancestor Backdrop Roots), then fuses the
    /// node's own trailing `(BlendMode?, Opacity, MaskImage|CutoutClip?)` with Skia's
    /// `SaveLayerRec::backdrop`. Filtered backdrop pixels outside `(shape / radius)` are erased
    /// via `ClipOp::Difference` + `BlendMode::Clear` inside the unclipped layer so `overflow:
    /// visible` children and outer shadows are never clipped by backdrop fusion.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn paint_backdrop_filter(
        &mut self,
        canvas: &Canvas,
        caches: &mut SkiaRendererCaches,
        rect: LayoutRect,
        radius: f32,
        curve: CornerCurve,
        shape: Option<&BoxShape>,
        stages: &FilterStages,
    ) {
        let len = self.scopes.len();
        let mut split = len;
        let mut has_mask = false;
        let mut has_cutout = false;
        let mut opacity_idx: Option<(usize, f32)> = None;
        let mut blend_mode: Option<nativeview_tables::tables::BlendMode> = None;
        if let Some((i, scope)) = self.scopes.pending().last()
            && i + 1 == split
        {
            match scope {
                DeferredScope::MaskImage(..) => { has_mask = true; split = i; }
                DeferredScope::CutoutClip(..) => { has_cutout = true; split = i; }
                _ => {}
            }
        }
        if split > 0
            && let Some((i, DeferredScope::Opacity(a))) =
                self.scopes.pending().filter(|&(idx, _)| idx < split).last()
            && i + 1 == split
        {
            opacity_idx = Some((i, a.clamp(0.0, 1.0)));
            split = i;
        }
        if split > 0
            && let Some((i, DeferredScope::BlendMode(mode))) =
                self.scopes.pending().filter(|&(idx, _)| idx < split).last()
            && i + 1 == split
        {
            blend_mode = Some(mode);
            split = i;
        }
        self.flush_range(canvas, &caches.filter_scratch, split);

        let alpha = opacity_idx.map_or(1.0, |(_, a)| a);
        let needs_blend = blend_mode.is_some_and(|m| !m.is_normal());
        if alpha >= 0.999 && !has_mask && !needs_blend {
            if has_cutout {
                // Flush the trailing `Opacity(1.0)` + `CutoutClip` BEFORE drawing the backdrop so
                // the cutout punches through both the backdrop and foreground cleanly.
                self.flush_range(canvas, &caches.filter_scratch, len);
                draw_backdrop_filter_cached(canvas, caches, rect, radius, curve, shape, stages, 1.0);
            } else {
                draw_backdrop_filter_cached(canvas, caches, rect, radius, curve, shape, stages, 1.0);
                self.flush_range(canvas, &caches.filter_scratch, len);
            }
            return;
        }
        if !(rect.width > 0.0 && rect.height > 0.0) || alpha <= 0.001 {
            self.flush_range(canvas, &caches.filter_scratch, len);
            return;
        }
        let Some(filter) = get_or_build_filter_chain(caches, stages, TileMode::Clamp) else {
            self.flush_range(canvas, &caches.filter_scratch, len);
            return;
        };
        let mut cur_idx = self.flushed;
        let mut fused_mask_bits = self.fused_mask_bits;
        let fused_mask_overflow = &mut self.fused_mask_overflow;
        let cutout_clip_to_box = self.cutout_clip_to_box;
        let mut backdrop_opened = false;
        let open_layer = |canvas: &Canvas| {
            let mut paint = if let Some(m) = blend_mode.filter(|m| !m.is_normal()) {
                blend_mode_layer_paint(m)
            } else {
                Paint::default()
            };
            if alpha < 0.999 {
                paint.set_alpha_f(alpha);
            }
            // Unclipped layer initialized with filtered backdrop; erase outside `(shape/radius)`
            // so `overflow: visible` children paint unclipped while compositing under ONE layer.
            canvas.save_layer(&SaveLayerRec::default().paint(&paint).backdrop(&filter));
            let clear_saved = canvas.save();
            match shape {
                Some(s) => {
                    let p = build_box_shape_path(rect, s, 0.0);
                    if !p.is_empty() {
                        canvas.clip_path(&p, ClipOp::Difference, true);
                    }
                }
                None => {
                    let r = radius.max(0.0);
                    let rrect_shape = if r > 0.0 {
                        if matches!(curve, CornerCurve::Continuous) {
                            BoxShape::squircle(r)
                        } else {
                            BoxShape::rect(r)
                        }
                    } else {
                        BoxShape::rect(0.0)
                    };
                    let p = build_box_shape_path(rect, &rrect_shape, 0.0);
                    if !p.is_empty() {
                        canvas.clip_path(&p, ClipOp::Difference, true);
                    }
                }
            }
            let mut clear_paint = Paint::default();
            clear_paint.set_blend_mode(skia_safe::BlendMode::Clear);
            canvas.draw_paint(&clear_paint);
            canvas.restore_to_count(clear_saved);
        };
        self.scopes.flush_to(len, |scope, scopes| {
            let idx = cur_idx;
            cur_idx += 1;
            match scope {
                DeferredScope::BlendMode(_) if !backdrop_opened => {
                    open_layer(canvas);
                    backdrop_opened = true;
                    1
                }
                DeferredScope::Opacity(_) if !backdrop_opened => {
                    open_layer(canvas);
                    backdrop_opened = true;
                    1
                }
                DeferredScope::Opacity(_) => 0,
                DeferredScope::MaskImage(..) if backdrop_opened => {
                    if idx < 128 {
                        fused_mask_bits |= 1u128 << idx;
                    } else {
                        fused_mask_overflow.push(idx);
                    }
                    0
                }
                DeferredScope::MaskImage(mr, _) => {
                    let (w, h) = (mr.width.max(0.0), mr.height.max(0.0));
                    canvas.save_layer(&SaveLayerRec::default().bounds(&Rect::from_xywh(mr.x, mr.y, w, h)));
                    1
                }
                DeferredScope::CutoutClip(mr, start, count) => {
                    let clip_to_box = idx < 64 && (cutout_clip_to_box & (1u64 << idx)) != 0;
                    if backdrop_opened {
                        // Erase already-captured filtered backdrop pixels inside every cutout hole
                        // (and outside `mr` if `clip_to_box`) so translucent cutout masks leave
                        // zero leaked backdrop pixels inside holes.
                        let mut clear_paint = Paint::default();
                        clear_paint.set_blend_mode(skia_safe::BlendMode::Clear);
                        if clip_to_box && mr.x.is_finite() && mr.y.is_finite() && mr.width.is_finite() && mr.height.is_finite() {
                            let s = canvas.save();
                            canvas.clip_rect(Rect::from_xywh(mr.x, mr.y, mr.width.max(0.0), mr.height.max(0.0)), ClipOp::Difference, true);
                            canvas.draw_paint(&clear_paint);
                            canvas.restore_to_count(s);
                        }
                        for ci in 0..count {
                            let path = build_box_shape_path(mr, scopes.cutout_shape(start, ci), 0.0);
                            if !path.is_empty() {
                                let s = canvas.save();
                                canvas.clip_path(&path, ClipOp::Intersect, true);
                                canvas.draw_paint(&clear_paint);
                                canvas.restore_to_count(s);
                            }
                        }
                    }
                    canvas.save();
                    apply_in_place(canvas, scope, scopes, clip_to_box);
                    1
                }
                _ => {
                    canvas.save();
                    1
                }
            }
        });
        self.fused_mask_bits = fused_mask_bits;
        self.flushed = cur_idx;
    }

    #[inline]
    pub(crate) fn pop(
        &mut self,
        canvas: &Canvas,
        mask_paint: &mut Paint,
        grad_scratch: &mut GradientScratch,
        masks: &mut MaskSlotPool,
        filters: &mut Vec<Paint>,
    ) {
        let Some(PoppedScope { scope, opened }) = self.scopes.pop() else { return };
        let new_len = self.scopes.len();
        let was_fused_mask = if new_len < 128 {
            (self.fused_mask_bits & (1u128 << new_len)) != 0
        } else if self.fused_mask_overflow.last() == Some(&new_len) {
            self.fused_mask_overflow.pop();
            true
        } else {
            false
        };
        if new_len < 64 {
            self.cutout_clip_to_box &= !(1u64 << new_len);
        }
        if new_len < 128 {
            self.fused_mask_bits &= !(1u128 << new_len);
        }
        self.flushed = self.flushed.min(new_len);
        if was_fused_mask {
            if let DeferredScope::MaskImage(rect, idx) = scope {
                masks.draw_slot(idx, canvas, rect, mask_paint, grad_scratch);
            }
        } else if let Some(n) = opened {
            match scope {
                DeferredScope::FadingEdge(rect, edges) => {
                    draw_fading_edge_mask(canvas, rect, edges, mask_paint);
                }
                DeferredScope::MaskImage(rect, idx) => {
                    masks.draw_slot(idx, canvas, rect, mask_paint, grad_scratch);
                }
                _ => {}
            }
            for _ in 0..n {
                canvas.restore();
            }
        }
        match scope {
            DeferredScope::Filter(_) => {
                filters.pop();
            }
            DeferredScope::MaskImage(..) => masks.pop(),
            _ => {}
        }
    }
}
