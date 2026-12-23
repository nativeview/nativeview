//! Deferred `<g>` scope stack for `SvgReplaySink`.
//!
//! Delays emitting `<g opacity/transform/clip-path/filter/mask>` elements and interning their
//! `<defs>` entries until the first actual paint operation executes inside the scope, so empty or
//! culled subtrees emit zero markup and allocate zero memory.

use nativeview_engine::LayoutRect;
use nativeview_tables::filter::FilterStages;
use nativeview_tables::paint::GradientStop;
use nativeview_tables::shape::BoxShape;
use nativeview_tables::tables::{BlendMode, CornerCurve, FadingEdgeExtents, MaskImage};
use nativeview_tables::transform::Mat4;

use super::defs::{DefKind, DefRegistry};
use super::filter::{intern_fading_edge_masks, intern_filter_stages};
use super::mask::intern_mask_def;
use super::writer::{
    write_alpha, write_box_shape_subpath, write_rrect_element_open, write_transform_attr,
};

const INLINE_SCOPE_DEPTH: usize = 64;
const INLINE_SHAPE_DEPTH: usize = 16;

#[derive(Clone, Copy)]
pub(crate) enum DeferredScope {
    Opacity(f32),
    Transform([f32; 6]),
    /// 4×4 projective transform; SVG 1.1/2 `<g transform>` supports 2D affine matrices, so
    /// flushing extracts the 2D affine submatrix via `Mat4::to_affine_2d()`.
    Transform3D([f32; 16]),
    Clip(LayoutRect, f32, CornerCurve),
    ShapeClip(LayoutRect, u32, f32),
    FadingEdge(LayoutRect, FadingEdgeExtents),
    Filter(FilterStages),
    BlendMode(BlendMode),
    MaskImage(LayoutRect, u32),
}

pub(crate) struct ScopeStack {
    inline: [DeferredScope; INLINE_SCOPE_DEPTH],
    /// Number of `<g>` tags actually opened for each flushed slot (`0`, `1`, or `2` for
    /// dual-axis fading edges).
    opened_inline: [u8; INLINE_SCOPE_DEPTH],
    len: usize,
    flushed: usize,
    overflow: Vec<DeferredScope>,
    opened_overflow: Vec<u8>,
    shapes_inline: [BoxShape; INLINE_SHAPE_DEPTH],
    shapes_len: usize,
    shapes_overflow: Vec<BoxShape>,
    masks: Vec<MaskImage>,
    masks_len: usize,
}

impl Default for ScopeStack {
    fn default() -> Self {
        Self::new()
    }
}

impl ScopeStack {
    pub(crate) fn new() -> Self {
        Self {
            inline: [DeferredScope::Opacity(1.0); INLINE_SCOPE_DEPTH],
            opened_inline: [0; INLINE_SCOPE_DEPTH],
            len: 0,
            flushed: 0,
            overflow: Vec::new(),
            opened_overflow: Vec::new(),
            shapes_inline: [const { BoxShape::None }; INLINE_SHAPE_DEPTH],
            shapes_len: 0,
            shapes_overflow: Vec::new(),
            masks: Vec::new(),
            masks_len: 0,
        }
    }

    /// Resets stack state in place while preserving any overflow capacities.
    pub(crate) fn clear(&mut self) {
        self.len = 0;
        self.flushed = 0;
        self.overflow.clear();
        self.opened_overflow.clear();
        for i in 0..self.shapes_len.min(INLINE_SHAPE_DEPTH) {
            self.shapes_inline[i] = BoxShape::None;
        }
        self.shapes_len = 0;
        self.shapes_overflow.clear();
        self.masks_len = 0;
    }

    #[inline]
    pub(crate) fn push(&mut self, scope: DeferredScope) {
        if self.len < INLINE_SCOPE_DEPTH {
            self.inline[self.len] = scope;
            self.opened_inline[self.len] = 0;
        } else {
            self.overflow.push(scope);
            self.opened_overflow.push(0);
        }
        self.len += 1;
    }

    #[inline]
    pub(crate) fn push_mask_layer(&mut self, rect: LayoutRect, src: &MaskImage) {
        let idx = self.masks_len;
        if idx < self.masks.len() {
            self.masks[idx] = src.clone();
        } else {
            self.masks.push(src.clone());
        }
        self.masks_len += 1;
        self.push(DeferredScope::MaskImage(rect, idx as u32));
    }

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
    fn get(&self, idx: usize) -> DeferredScope {
        if idx < INLINE_SCOPE_DEPTH {
            self.inline[idx]
        } else {
            self.overflow[idx - INLINE_SCOPE_DEPTH]
        }
    }

    #[inline]
    fn set_opened(&mut self, idx: usize, count: u8) {
        if idx < INLINE_SCOPE_DEPTH {
            self.opened_inline[idx] = count;
        } else {
            self.opened_overflow[idx - INLINE_SCOPE_DEPTH] = count;
        }
    }

    #[inline]
    fn get_opened(&self, idx: usize) -> u8 {
        if idx < INLINE_SCOPE_DEPTH {
            self.opened_inline[idx]
        } else {
            self.opened_overflow[idx - INLINE_SCOPE_DEPTH]
        }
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

    /// Opens `<g ...>` wrappers for all pending scopes before a paint operation executes.
    pub(crate) fn flush(
        &mut self,
        defs: &mut DefRegistry,
        stop_scratch: &mut Vec<GradientStop>,
        body: &mut String,
    ) {
        while self.flushed < self.len {
            let idx = self.flushed;
            let scope = self.get(idx);
            let opened: u8 = match scope {
                DeferredScope::Opacity(alpha) => {
                    if alpha >= 0.9999 {
                        0
                    } else {
                        body.push_str("<g opacity=\"");
                        write_alpha(body, alpha);
                        body.push_str("\">");
                        1
                    }
                }
                DeferredScope::Transform(m) => emit_transform_group(body, m),
                DeferredScope::Transform3D(m) => {
                    let affine = Mat4(m).to_affine_2d();
                    emit_transform_group(body, affine)
                }
                DeferredScope::Clip(rect, radius, curve) => {
                    let clip_id = defs.intern(DefKind::Clip, "<clipPath", |out| {
                        out.push('>');
                        if rect.is_finite_non_empty() {
                            write_rrect_element_open(out, rect, radius, curve);
                            out.push_str("/>");
                        } else {
                            out.push_str("<rect width=\"0\" height=\"0\"/>");
                        }
                        out.push_str("</clipPath>");
                    });
                    body.push_str("<g clip-path=\"");
                    clip_id.write_url(defs.id_prefix(), body);
                    body.push_str("\">");
                    1
                }
                DeferredScope::ShapeClip(rect, shape_idx, inset_px) => {
                    let shape = self.shape(shape_idx);
                    if shape.is_none() {
                        0
                    } else {
                        let inset = if inset_px.is_finite() {
                            inset_px.max(0.0)
                        } else {
                            0.0
                        };
                        let clip_id = defs.intern(DefKind::Clip, "<clipPath", |out| {
                            out.push_str("><path d=\"");
                            let mut first = true;
                            let non_empty =
                                write_box_shape_subpath(out, rect, shape, inset, &mut first);
                            if non_empty {
                                out.push_str("\" clip-rule=\"evenodd\"/>");
                            } else {
                                out.push_str("M0 0\"/>");
                            }
                            out.push_str("</clipPath>");
                        });
                        body.push_str("<g clip-path=\"");
                        clip_id.write_url(defs.id_prefix(), body);
                        body.push_str("\">");
                        1
                    }
                }
                DeferredScope::FadingEdge(rect, edges) => {
                    let (v, h) = intern_fading_edge_masks(defs, rect, edges);
                    let mut n = 0u8;
                    if let Some(m) = v {
                        body.push_str("<g mask=\"");
                        m.write_url(defs.id_prefix(), body);
                        body.push_str("\">");
                        n += 1;
                    }
                    if let Some(m) = h {
                        body.push_str("<g mask=\"");
                        m.write_url(defs.id_prefix(), body);
                        body.push_str("\">");
                        n += 1;
                    }
                    n
                }
                DeferredScope::Filter(stages) => {
                    if let Some(fid) = intern_filter_stages(defs, &stages) {
                        body.push_str("<g filter=\"");
                        fid.write_url(defs.id_prefix(), body);
                        body.push_str("\">");
                        1
                    } else {
                        0
                    }
                }
                DeferredScope::BlendMode(mode) => {
                    if mode.is_normal() {
                        0
                    } else {
                        const BLEND_MODE_NAMES: [&str; 17] = [
                            "normal",
                            "multiply",
                            "screen",
                            "overlay",
                            "darken",
                            "lighten",
                            "color-dodge",
                            "color-burn",
                            "hard-light",
                            "soft-light",
                            "difference",
                            "exclusion",
                            "hue",
                            "saturation",
                            "color",
                            "luminosity",
                            "plus-lighter",
                        ];
                        body.push_str("<g style=\"mix-blend-mode:");
                        body.push_str(BLEND_MODE_NAMES[mode as usize]);
                        body.push_str("\">");
                        1
                    }
                }
                DeferredScope::MaskImage(rect, midx) => {
                    if let Some(mask) = self.masks.get(midx as usize)
                        && let Some(mid) = intern_mask_def(defs, stop_scratch, rect, mask)
                    {
                        body.push_str("<g mask=\"");
                        mid.write_url(defs.id_prefix(), body);
                        body.push_str("\">");
                        1
                    } else {
                        0
                    }
                }
            };
            self.set_opened(idx, opened);
            self.flushed += 1;
        }
    }

    /// Pops the top scope and closes any `<g>` elements that were flushed for it.
    pub(crate) fn pop(&mut self, body: &mut String) {
        if self.len == 0 {
            return;
        }
        let idx = self.len - 1;
        let popped = self.get(idx);
        let opened = if self.flushed > idx {
            self.flushed = idx;
            self.get_opened(idx)
        } else {
            0
        };
        self.len = idx;
        if idx >= INLINE_SCOPE_DEPTH {
            self.overflow.pop();
            self.opened_overflow.pop();
        }
        if matches!(popped, DeferredScope::ShapeClip(..)) {
            self.pop_shape();
        }
        if matches!(popped, DeferredScope::MaskImage(..)) {
            self.masks_len = self.masks_len.saturating_sub(1);
        }
        for _ in 0..opened {
            body.push_str("</g>");
        }
    }

    /// Closes any still-open flushed groups (safety net at end of document).
    pub(crate) fn close_all(&mut self, body: &mut String) {
        while self.len > 0 {
            self.pop(body);
        }
    }
}

fn emit_transform_group(body: &mut String, m: [f32; 6]) -> u8 {
    let mark = body.len();
    body.push_str("<g");
    let before_attr = body.len();
    write_transform_attr(body, m);
    if body.len() == before_attr {
        body.truncate(mark);
        0
    } else {
        body.push('>');
        1
    }
}
