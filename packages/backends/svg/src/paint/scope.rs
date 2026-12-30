//! Deferred `<g>` scope stack for `SvgReplaySink`.
//!
//! Delays emitting `<g opacity/transform/clip-path/filter/mask>` elements and interning their
//! `<defs>` entries until the first actual paint operation executes inside the scope, so empty or
//! culled subtrees emit zero markup and allocate zero memory.

use nativeview_compositor::{DeferredScopes, PoppedScope};
use nativeview_engine::LayoutRect;
use nativeview_tables::filter::FilterStages;
use nativeview_tables::paint::GradientStop;
use nativeview_tables::shape::BoxShape;
use nativeview_tables::tables::MaskImage;
use nativeview_tables::transform::Mat4;

use super::defs::{DefKind, DefRegistry};
use super::filter::intern_fading_edge_masks;
use super::filter::FilterLayers;
use super::mask::{intern_cutout_mask_def, intern_mask_def};
use super::writer::{
    fill_rule_str, open_clip_group, write_alpha, write_box_shape_subpath,
    write_rrect_element_open, write_transform_attr,
};

/// A scope whose filter payload is the stage list itself.
pub(crate) type DeferredScope = nativeview_compositor::DeferredScope<FilterStages>;

/// [`DeferredScopes`] plus the masks its [`DeferredScope::MaskImage`] scopes index. The value each
/// scope opens with is its number of `<g>` tags, except filters resolved at pop time.
#[derive(Default)]
pub(crate) struct ScopeStack {
    scopes: DeferredScopes<FilterStages>,
    pub(super) filters: FilterLayers,
    masks: Vec<MaskImage>,
    masks_len: usize,
}

impl ScopeStack {
    /// Resets stack state in place while preserving any overflow capacities.
    pub(crate) fn clear(&mut self) {
        self.scopes.clear();
        self.filters.clear();
        self.masks_len = 0;
    }

    #[inline]
    pub(crate) fn push(&mut self, scope: DeferredScope) {
        let scope = match scope {
            DeferredScope::Transform3D(m)
                if !m.iter().all(|v| v.is_finite()) || (m[3] == 0.0 && m[7] == 0.0) =>
            {
                DeferredScope::Transform(flatten_at(m, 0.0, 0.0))
            }
            other => other,
        };
        self.scopes.push(scope);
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

    /// See [`DeferredScopes::push_shape_clip`].
    #[inline]
    pub(crate) fn push_shape_clip(&mut self, rect: LayoutRect, shape: &BoxShape, inset_px: f32) {
        self.scopes.push_shape_clip(rect, shape, inset_px);
    }

    /// Opens `<g ...>` wrappers for all pending scopes before a paint operation executes.
    pub(crate) fn flush(
        &mut self,
        defs: &mut DefRegistry,
        stop_scratch: &mut Vec<GradientStop>,
        body: &mut String,
    ) {
        let masks = &self.masks;
        self.scopes.flush_to(self.scopes.len(), |scope, scopes| {
            match scope {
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
                DeferredScope::Transform(m) => {
                    let opened = emit_transform_group(body, m);
                    if opened != 0 {
                        self.filters.begin_transform();
                    }
                    opened
                }
                DeferredScope::Transform3D(_) => {
                    self.filters.begin_transform_3d(body.len());
                    0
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
                    open_clip_group(body, defs.id_prefix(), clip_id);
                    1
                }
                DeferredScope::ShapeClip(rect, shape_idx, inset_px) => {
                    let shape = scopes.shape(shape_idx);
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
                                out.push_str("\" clip-rule=\"");
                                out.push_str(fill_rule_str(shape));
                                out.push_str("\"/>");
                            } else {
                                out.push_str("M0 0\"/>");
                            }
                            out.push_str("</clipPath>");
                        });
                        open_clip_group(body, defs.id_prefix(), clip_id);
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
                    if !stages.is_empty() {
                        self.filters.begin(body.len());
                    }
                    0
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
                    if let Some(mask) = masks.get(midx as usize)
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
                DeferredScope::CutoutClip(rect, start, count) => {
                    if let Some(mid) = intern_cutout_mask_def(
                        defs,
                        rect,
                        false,
                        (0..count).map(|i| scopes.cutout_shape(start, i)),
                    ) {
                        body.push_str("<g mask=\"");
                        mid.write_url(defs.id_prefix(), body);
                        body.push_str("\">");
                        1
                    } else {
                        0
                    }
                }
            }
        });
    }

    /// Pops the top scope and closes any `<g>` elements that were flushed for it.
    pub(crate) fn pop(&mut self, defs: &mut DefRegistry, body: &mut String) {
        let Some(PoppedScope { scope, opened }) = self.scopes.pop() else { return };
        if matches!(scope, DeferredScope::MaskImage(..)) {
            self.masks_len = self.masks_len.saturating_sub(1);
        }
        let Some(mut count) = opened else { return };
        match scope {
            DeferredScope::Filter(stages) if !stages.is_empty() => {
                count = self.filters.end(defs, &stages);
            }
            DeferredScope::Transform(m) if count > 0 => self.filters.end_transform(m),
            DeferredScope::Transform3D(m) => {
                count = self.filters.end_transform_3d(m);
            }
            _ => {}
        }
        for _ in 0..count {
            body.push_str("</g>");
        }
    }

    /// Closes any still-open flushed groups (safety net at end of document).
    pub(crate) fn close_all(&mut self, defs: &mut DefRegistry, body: &mut String) {
        while !self.scopes.is_empty() {
            self.pop(defs, body);
        }
    }
}

pub(super) fn emit_transform_group(body: &mut String, m: [f32; 6]) -> u8 {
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

/// Keeps exact homogeneous division when `w` is constant (`p == 0 && q == 0`). For varying `w`,
/// returns the first-order Taylor expansion of `(x'/w, y'/w)` at `(cx, cy)`, culling to `[0.; 6]`
/// whenever `w <= W_EPS` or any output entry overflows to non-finite.
pub(super) fn flatten_at(matrix: [f32; 16], cx: f32, cy: f32) -> [f32; 6] {
    const W_EPS: f64 = 1e-6;
    if !matrix.iter().all(|v| v.is_finite()) { return Mat4::IDENTITY.to_affine_2d(); }
    let [a, b, c, d, e, f] = [matrix[0], matrix[1], matrix[4], matrix[5], matrix[12], matrix[13]].map(f64::from);
    let [p, q, w0] = [matrix[3], matrix[7], matrix[15]].map(f64::from);
    if p == 0.0 && q == 0.0 {
        if w0 <= W_EPS { return [0.0; 6]; }
        let out = [a / w0, b / w0, c / w0, d / w0, e / w0, f / w0].map(|v| v as f32);
        return if out.iter().all(|v| v.is_finite()) { out } else { [0.0; 6] };
    }
    if !cx.is_finite() || !cy.is_finite() { return [0.0; 6]; }
    let (cx, cy) = (f64::from(cx), f64::from(cy));
    let wc = p * cx + q * cy + w0;
    if !wc.is_finite() || wc <= W_EPS { return [0.0; 6]; }
    let (tx_c, ty_c) = ((a * cx + c * cy + e) / wc, (b * cx + d * cy + f) / wc);
    let (j00, j10, j01, j11) = ((a - tx_c * p) / wc, (b - ty_c * p) / wc, (c - tx_c * q) / wc, (d - ty_c * q) / wc);
    let out = [j00, j10, j01, j11, tx_c - j00 * cx - j01 * cy, ty_c - j10 * cx - j11 * cy].map(|v| v as f32);
    if out.iter().all(|v| v.is_finite()) { out } else { [0.0; 6] }
}
