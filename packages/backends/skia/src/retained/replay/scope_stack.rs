//! Skia side of the deferred scope stack shared by retained `CompositorScene` replay and flat
//! `DisplayList` rendering: [`DeferredScopes`] tracks what is pending, this module opens and closes
//! the `Canvas` layers.

use nativeview_compositor::{DeferredScopes, PoppedScope};
use nativeview_engine::LayoutRect;
use nativeview_tables::BoxShape;
use nativeview_tables::tables::MaskImage;
use skia_safe::canvas::SaveLayerRec;
use skia_safe::{Canvas, M44, Matrix, Paint, Rect};

use crate::gpu::skia::graphics::GradientScratch;
use crate::gpu::skia::mask::{blend_mode_layer_paint, MaskSlotPool};
use crate::gpu::skia::shapes::{apply_box_shape_clip, apply_clip_curved, draw_fading_edge_mask};

/// A scope whose filter payload indexes the stack's filter layer paints.
pub(crate) type DeferredScope = nativeview_compositor::DeferredScope<u32>;

pub(crate) struct ScopeStack {
    scopes: DeferredScopes<u32>,
    /// Layer paints of pushed [`DeferredScope::Filter`] scopes (stack order).
    filters: Vec<Paint>,
}

/// Applies a transform or clip scope to the current canvas state; `false` for scopes that need a
/// layer of their own.
fn apply_in_place(canvas: &Canvas, scope: DeferredScope, scopes: &DeferredScopes<u32>) -> bool {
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
        _ => return false,
    }
    true
}

impl ScopeStack {
    #[inline]
    pub(crate) fn new() -> Self {
        Self { scopes: DeferredScopes::new(), filters: Vec::new() }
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
        self.scopes.push(scope);
    }

    /// See [`DeferredScopes::push_shape_clip`].
    #[inline]
    pub(crate) fn push_shape_clip(&mut self, rect: LayoutRect, shape: &BoxShape, inset_px: f32) {
        self.scopes.push_shape_clip(rect, shape, inset_px);
    }

    #[inline]
    fn flush_range(&mut self, canvas: &Canvas, end: usize) {
        let filters = &self.filters;
        self.scopes.flush_to(end, |scope, scopes| {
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
                    canvas.save();
                    apply_in_place(canvas, scope, scopes);
                }
            }
            1
        });
    }

    #[inline]
    pub(crate) fn flush_to_canvas(&mut self, canvas: &Canvas) {
        self.flush_range(canvas, self.scopes.len());
    }

    /// Prepares `canvas` for a [`nativeview_compositor::PluginPaintPhase::BeforeBackground`] draw
    /// (such as backdrop blur). When an unflushed translucent `Opacity` scope is pending on the
    /// node itself, flushes scopes before it, temporarily applies any nested transforms/clips
    /// without pushing an isolated empty opacity layer, and returns `Some((opacity, save_count))`
    /// so the plugin can sample the live parent backdrop and composite at `opacity`.
    #[inline]
    pub(crate) fn flush_for_before_background(&mut self, canvas: &Canvas) -> Option<(f32, usize)> {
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
            self.flush_to_canvas(canvas);
            return None;
        };
        self.flush_range(canvas, first);
        let saved = canvas.save();
        let mut alpha = 1.0f32;
        for (_, scope) in self.scopes.pending() {
            if let DeferredScope::Opacity(a) = scope {
                alpha *= a;
            } else {
                apply_in_place(canvas, scope, &self.scopes);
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
        let Some(PoppedScope { scope, opened }) = self.scopes.pop() else { return };
        if opened.is_some() {
            match scope {
                DeferredScope::FadingEdge(rect, edges) => {
                    draw_fading_edge_mask(canvas, rect, edges, mask_paint);
                }
                DeferredScope::MaskImage(rect, idx) => {
                    masks.draw_slot(idx, canvas, rect, mask_paint, grad_scratch);
                }
                _ => {}
            }
            canvas.restore();
        }
        match scope {
            DeferredScope::Filter(_) => {
                self.filters.pop();
            }
            DeferredScope::MaskImage(..) => masks.pop(),
            _ => {}
        }
    }
}
