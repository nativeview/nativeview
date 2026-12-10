//! Deferred Skia `Canvas` scope stack (`Opacity`, `Transform`, `Clip`, `ClipPath`,
//! `BorderShapeClip`, `FadingEdge`) shared by retained `CompositorScene` replay and
//! flat `DisplayList` rendering, avoiding offscreen layer allocation for empty/culled subtrees.

use nativeview_engine::LayoutRect;
use nativeview_tables::clip::ClipShape;
use nativeview_tables::shape::BoxShape;
use nativeview_tables::tables::{CornerCurve, FadingEdgeExtents};
use skia_safe::canvas::SaveLayerRec;
use skia_safe::{Canvas, Matrix, Paint, Rect};

use crate::gpu::skia::shapes::{
    apply_border_shape_clip, apply_clip_curved, apply_clip_path, draw_fading_edge_mask,
};

const INLINE_SCOPE_DEPTH: usize = 64;
const INLINE_CLIP_PATH_DEPTH: usize = 16;

#[derive(Clone, Copy)]
pub(crate) enum DeferredScope {
    Opacity(f32),
    Transform([f32; 6]),
    Clip(LayoutRect, f32, CornerCurve),
    ClipPath(LayoutRect, u32),
    BorderShapeClip(LayoutRect, u32, f32),
    FadingEdge(LayoutRect, FadingEdgeExtents),
}

pub(crate) struct ScopeStack {
    inline: [DeferredScope; INLINE_SCOPE_DEPTH],
    len: usize,
    flushed: usize,
    overflow: Vec<DeferredScope>,
    clip_paths_inline: [ClipShape; INLINE_CLIP_PATH_DEPTH],
    clip_paths_len: usize,
    clip_paths_overflow: Vec<ClipShape>,
    border_shapes_inline: [BoxShape; INLINE_CLIP_PATH_DEPTH],
    border_shapes_len: usize,
    border_shapes_overflow: Vec<BoxShape>,
}

impl ScopeStack {
    #[inline]
    pub(crate) fn new() -> Self {
        Self {
            inline: [DeferredScope::Opacity(1.0); INLINE_SCOPE_DEPTH],
            len: 0,
            flushed: 0,
            overflow: Vec::new(),
            clip_paths_inline: [const { ClipShape::None }; INLINE_CLIP_PATH_DEPTH],
            clip_paths_len: 0,
            clip_paths_overflow: Vec::new(),
            border_shapes_inline: [const { BoxShape::None }; INLINE_CLIP_PATH_DEPTH],
            border_shapes_len: 0,
            border_shapes_overflow: Vec::new(),
        }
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

    #[inline]
    pub(crate) fn push_clip_path_shape(&mut self, shape: &ClipShape) -> u32 {
        let idx = self.clip_paths_len;
        if idx < INLINE_CLIP_PATH_DEPTH {
            self.clip_paths_inline[idx] = shape.clone();
        } else {
            self.clip_paths_overflow.push(shape.clone());
        }
        self.clip_paths_len += 1;
        idx as u32
    }

    #[inline]
    fn get_clip_path_shape(&self, idx: u32) -> &ClipShape {
        let i = idx as usize;
        if i < INLINE_CLIP_PATH_DEPTH {
            &self.clip_paths_inline[i]
        } else {
            &self.clip_paths_overflow[i - INLINE_CLIP_PATH_DEPTH]
        }
    }

    #[inline]
    fn pop_clip_path_shape(&mut self) {
        if self.clip_paths_len == 0 {
            return;
        }
        self.clip_paths_len -= 1;
        if self.clip_paths_len < INLINE_CLIP_PATH_DEPTH {
            self.clip_paths_inline[self.clip_paths_len] = ClipShape::None;
        } else {
            self.clip_paths_overflow.pop();
        }
    }

    #[inline]
    pub(crate) fn push_border_shape(&mut self, shape: &BoxShape) -> u32 {
        let idx = self.border_shapes_len;
        if idx < INLINE_CLIP_PATH_DEPTH {
            self.border_shapes_inline[idx] = shape.clone();
        } else {
            self.border_shapes_overflow.push(shape.clone());
        }
        self.border_shapes_len += 1;
        idx as u32
    }

    #[inline]
    fn get_border_shape(&self, idx: u32) -> &BoxShape {
        let i = idx as usize;
        if i < INLINE_CLIP_PATH_DEPTH {
            &self.border_shapes_inline[i]
        } else {
            &self.border_shapes_overflow[i - INLINE_CLIP_PATH_DEPTH]
        }
    }

    #[inline]
    fn pop_border_shape(&mut self) {
        if self.border_shapes_len == 0 {
            return;
        }
        self.border_shapes_len -= 1;
        if self.border_shapes_len < INLINE_CLIP_PATH_DEPTH {
            self.border_shapes_inline[self.border_shapes_len] = BoxShape::None;
        } else {
            self.border_shapes_overflow.pop();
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
                DeferredScope::Clip(rect, radius, curve) => {
                    canvas.save();
                    apply_clip_curved(canvas, rect, radius, curve);
                }
                DeferredScope::ClipPath(rect, shape_idx) => {
                    canvas.save();
                    apply_clip_path(canvas, rect, self.get_clip_path_shape(shape_idx));
                }
                DeferredScope::BorderShapeClip(rect, shape_idx, border_width) => {
                    canvas.save();
                    apply_border_shape_clip(
                        canvas,
                        rect,
                        self.get_border_shape(shape_idx),
                        border_width,
                    );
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
            if matches!(self.get(i), DeferredScope::FadingEdge(_, _)) {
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
                DeferredScope::Clip(rect, radius, curve) => {
                    apply_clip_curved(canvas, rect, radius, curve);
                }
                DeferredScope::ClipPath(rect, shape_idx) => {
                    apply_clip_path(canvas, rect, self.get_clip_path_shape(shape_idx));
                }
                DeferredScope::BorderShapeClip(rect, shape_idx, border_width) => {
                    apply_border_shape_clip(
                        canvas,
                        rect,
                        self.get_border_shape(shape_idx),
                        border_width,
                    );
                }
                DeferredScope::FadingEdge(_, _) => {}
            }
        }
        Some((alpha.clamp(0.0, 1.0), saved))
    }

    #[inline]
    pub(crate) fn pop(&mut self, canvas: &Canvas, mask_paint: &mut Paint) {
        if self.len == 0 {
            return;
        }
        let popped = self.get(self.len - 1);
        self.len -= 1;
        if self.len >= INLINE_SCOPE_DEPTH {
            self.overflow.pop();
        }
        if matches!(popped, DeferredScope::ClipPath(_, _)) {
            self.pop_clip_path_shape();
        } else if matches!(popped, DeferredScope::BorderShapeClip(_, _, _)) {
            self.pop_border_shape();
        }
        if self.flushed > self.len {
            if let DeferredScope::FadingEdge(rect, edges) = popped {
                draw_fading_edge_mask(canvas, rect, edges, mask_paint);
            }
            canvas.restore();
            self.flushed = self.len;
        }
    }
}
