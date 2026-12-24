//! Renderer-agnostic replay sink trait, world-space rect translation/snapping, and inline
//! zero-allocation stack used by [`super`].

use nativeview_abi::ColorRgba;
use nativeview_engine::LayoutRect;
use nativeview_tables::shape::BoxShape;
use nativeview_tables::filter::FilterStages;
use nativeview_tables::tables::{BlendMode, CornerCurve, FadingEdgeExtents, MaskImage};

use crate::chunks::LocalPaintOp;
use crate::hooks::sanitize_scale;
use crate::CompositorScene;

pub(super) const INLINE_DEPTH: usize = 64;

/// Translates a node-local `LayoutRect` by world-space origin `(wx, wy)`.
#[inline]
pub fn translate_rect(local: LayoutRect, wx: f32, wy: f32) -> LayoutRect {
    LayoutRect {
        x: local.x + wx,
        y: local.y + wy,
        width: local.width,
        height: local.height,
    }
}

/// Snaps a world-space caret rect to physical device pixels and clamps horizontally inside
/// `[wx + min_local_x, wx + max_local_x - snapped_w]` (assuming axis-aligned ancestor transforms).
#[inline]
pub fn snap_world_rect(
    local: LayoutRect,
    min_local_x: f32,
    max_local_x: f32,
    wx: f32,
    wy: f32,
    scale: f32,
) -> LayoutRect {
    if !local.x.is_finite()
        || !local.y.is_finite()
        || !local.width.is_finite()
        || !local.height.is_finite()
        || !min_local_x.is_finite()
        || !max_local_x.is_finite()
        || !wx.is_finite()
        || !wy.is_finite()
    {
        return LayoutRect::default();
    }
    let s = sanitize_scale(scale);
    let raw_x = local.x + wx;
    let raw_y = local.y + wy;
    let snapped_w = (local.width.max(0.0) * s).round().max(1.0) / s;
    let min_x = wx + min_local_x;
    let max_x = (wx + max_local_x - snapped_w).max(min_x);
    let snapped_x = ((raw_x * s).round() / s).max(min_x).min(max_x);
    LayoutRect {
        x: snapped_x,
        y: (raw_y * s).round() / s,
        width: snapped_w,
        height: (local.height.max(0.0) * s).round().max(1.0) / s,
    }
}

/// Stack holding its first `N` items inline and the rest on the heap.
pub(super) struct InlineStack<T: Default, const N: usize> {
    inline: [T; N],
    len: usize,
    overflow: Vec<T>,
}

impl<T: Default, const N: usize> InlineStack<T, N> {
    #[inline]
    pub(super) fn new() -> Self {
        Self {
            inline: core::array::from_fn(|_| T::default()),
            len: 0,
            overflow: Vec::new(),
        }
    }

    #[inline]
    pub(super) fn len(&self) -> usize {
        self.len
    }

    /// Removes every item, dropping it and keeping spilled capacity.
    #[inline]
    pub(super) fn clear(&mut self) {
        if core::mem::needs_drop::<T>() {
            let live = self.len.min(N);
            self.inline[..live].fill_with(T::default);
        }
        self.len = 0;
        self.overflow.clear();
    }

    #[inline]
    pub(super) fn push(&mut self, item: T) {
        if self.len < N {
            self.inline[self.len] = item;
        } else {
            self.overflow.push(item);
        }
        self.len += 1;
    }

    #[inline]
    pub(super) fn get(&self, i: usize) -> Option<&T> {
        if i >= self.len {
            None
        } else if i < N {
            Some(&self.inline[i])
        } else {
            self.overflow.get(i - N)
        }
    }

    #[inline]
    pub(super) fn get_mut(&mut self, i: usize) -> Option<&mut T> {
        if i >= self.len {
            None
        } else if i < N {
            Some(&mut self.inline[i])
        } else {
            self.overflow.get_mut(i - N)
        }
    }

    #[inline]
    pub(super) fn top(&self) -> Option<T>
    where
        T: Copy,
    {
        self.get(self.len.checked_sub(1)?).copied()
    }

    #[inline]
    pub(super) fn top_mut(&mut self) -> Option<&mut T> {
        self.get_mut(self.len.checked_sub(1)?)
    }

    /// Removes and returns the top item.
    #[inline]
    pub(super) fn pop(&mut self) -> Option<T>
    where
        T: Copy,
    {
        self.len = self.len.checked_sub(1)?;
        if self.len < N { Some(self.inline[self.len]) } else { self.overflow.pop() }
    }

    /// Removes and drops the top item.
    #[inline]
    pub(super) fn discard_top(&mut self) {
        let Some(len) = self.len.checked_sub(1) else { return };
        self.len = len;
        if len < N {
            self.inline[len] = T::default();
        } else {
            self.overflow.pop();
        }
    }
}

/// Renderer-agnostic 2D paint sink driven by [`super::replay_scene_into`] in exact CSS 2.1 Appendix E
/// stacking order with zero heap allocations.
pub trait ReplaySink {
    /// Pushes a translucent group layer with opacity `alpha` in `[0.0, 1.0]`.
    fn push_opacity(&mut self, alpha: f32);
    /// Pops the most recently pushed opacity group layer.
    fn pop_opacity(&mut self);
    /// Pushes a CSS `mix-blend-mode` compositing group layer (`mode != BlendMode::Normal`).
    #[inline]
    fn push_blend_mode(&mut self, _mode: BlendMode) {}
    /// Pops the most recently pushed `mix-blend-mode` compositing layer.
    #[inline]
    fn pop_blend_mode(&mut self) {}
    /// Begins a CSS `mask-image` / `mask-mode` layer anchored to `rect` in node-local space.
    #[inline]
    fn push_mask_layer(&mut self, _rect: LayoutRect, _mask: &MaskImage) {}
    /// Completes and composites the most recently pushed `mask-image` layer.
    #[inline]
    fn pop_mask_layer(&mut self) {}
    /// Pushes a 2D affine transform matrix (`[a, b, c, d, tx, ty]`).
    fn push_transform(&mut self, matrix: [f32; 6]);
    /// Pushes a 4×4 column-major projective 3D transform matrix (`m[col * 4 + row]`).
    /// Sinks that only support 2D default to extracting the 2D affine submatrix.
    #[inline]
    fn push_transform_3d(&mut self, matrix: [f32; 16]) {
        self.push_transform(nativeview_tables::transform::Mat4(matrix).to_affine_2d());
    }
    /// Pops the most recently pushed 2D or 3D transform matrix.
    fn pop_transform(&mut self);
    /// Pushes a world-space rounded rectangle clip region.
    fn push_clip(&mut self, rect: LayoutRect, radius: f32);
    /// Pushes a world-space rounded rectangle clip region with explicit [`CornerCurve`].
    #[inline]
    fn push_clip_curved(&mut self, rect: LayoutRect, radius: f32, _curve: CornerCurve) {
        self.push_clip(rect, radius);
    }
    /// Pops the most recently pushed clip region.
    fn pop_clip(&mut self);
    /// Pushes a CSS `clip-path` shape clip anchored to `rect`.
    #[inline]
    fn push_clip_path(&mut self, _rect: LayoutRect, _shape: &BoxShape) {}
    /// Pops the most recently pushed `clip-path` clip.
    #[inline]
    fn pop_clip_path(&mut self) {}
    /// Pushes a `Visual::border_shape` overflow clip anchored to `rect` inset by `border_width`.
    #[inline]
    fn push_border_shape_clip(&mut self, _rect: LayoutRect, _shape: &BoxShape, _border_width: f32) {}
    /// Pops the most recently pushed `border_shape` overflow clip.
    #[inline]
    fn pop_border_shape_clip(&mut self) {}
    /// Begins a `filter` group: everything painted until [`Self::pop_filter`] is filtered by
    /// `stages` as one layer, in the current (node-local, transformed) space.
    #[inline]
    fn push_filter(&mut self, _stages: &FilterStages) {}
    /// Completes and composites the most recently pushed `filter` group.
    #[inline]
    fn pop_filter(&mut self) {}
    /// Replaces what is painted behind `rect` (inside its border shape: `shape`, else `radius`
    /// with `curve`) with that backdrop filtered by `stages`, before the node's own background.
    #[inline]
    fn paint_backdrop_filter(
        &mut self,
        _rect: LayoutRect,
        _radius: f32,
        _curve: CornerCurve,
        _shape: Option<&BoxShape>,
        _stages: &FilterStages,
    ) {
    }
    /// Begins a scroll fading-edge alpha-mask layer over `rect`.
    #[inline]
    fn push_fading_edge(&mut self, _rect: LayoutRect, _edges: FadingEdgeExtents) {}
    /// Completes and composites the most recently pushed scroll fading-edge layer.
    #[inline]
    fn pop_fading_edge(&mut self) {}
    /// Paints one node-local [`LocalPaintOp`] anchored at world origin `(wx, wy)` with size `(width, height)`.
    fn paint_local_op(
        &mut self,
        scene: &CompositorScene,
        op: LocalPaintOp,
        wx: f32,
        wy: f32,
        width: f32,
        height: f32,
    );
    /// Paints an overlay scrollbar thumb in world coordinates.
    fn paint_scrollbar_thumb(&mut self, rect: LayoutRect, radius: f32, color: ColorRgba);
    /// Paints a modal top-layer backdrop fill over `rect`.
    fn paint_backdrop(&mut self, rect: LayoutRect, color: ColorRgba);
}
