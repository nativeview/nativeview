//! SVG `<filter>` graphs for lowered stages and `<mask>` alpha gradients for scroll
//! [`FadingEdgeExtents`].

use core::fmt::Write as _;
use core::ops::Range;

use nativeview_abi::ColorRgba;
use nativeview_engine::LayoutRect;
use nativeview_tables::filter::{FilterStage, FilterStages};
use nativeview_tables::tables::{FadingEdgeExtents, fading_edge_mask_stops};
use nativeview_tables::transform::{Mat4, affine_map_aabb};

use super::defs::{DefId, DefKind, DefRegistry};
use super::writer::{write_alpha, write_hex_rgb, write_num, write_rect_attrs, write_scale};

/// One Gaussian on a rotated X axis has covariance R diag(σ², 0) Rᵀ. A pair of
/// independent X/Y blurs would lose the off-diagonal term σ² sin(θ) cos(θ).
/// Rotation about any common pivot is equivalent by translation invariance.
fn direction(angle: f32) -> f32 {
    let a = nativeview_abi::num::finite_or_zero(angle) % 180.0;
    if a > 90.0 {
        a - 180.0
    } else if a < -90.0 {
        a + 180.0
    } else {
        a
    }
}

fn rotation(stage: &FilterStage) -> f32 {
    if let FilterStage::DirectionalBlur { angle_deg, .. } = *stage {
        let a = direction(angle_deg);
        if a.abs() != 90.0 {
            return a;
        }
    }
    0.0
}

/// Open the last stage first. Only changes of basis split a graph. Earlier results
/// become SourceGraphic for the enclosing graph, including for shadow merges.
fn open_groups(
    defs: &mut DefRegistry,
    body: &mut String,
    mut stages: &[FilterStage],
    bounds: LayoutRect,
) -> u8 {
    let mut groups = 0;
    while let Some(last) = stages.last() {
        let angle = rotation(last);
        let start =
            stages[..stages.len() - 1].iter().rposition(|s| rotation(s) != angle).map_or(0, |i| i + 1);
        let region =
            if angle == 0.0 { bounds } else { mapped(bounds, Mat4::rotate_z(-angle).to_affine_2d()) };
        let id = intern_filter(defs, &stages[start..], region);
        body.push_str("<g filter=\"");
        id.write_url(defs.id_prefix(), body);
        if angle != 0.0 {
            body.push_str("\" transform=\"rotate(");
            write_scale(body, angle);
            body.push_str(")\"><g transform=\"rotate(");
            write_scale(body, -angle);
            body.push(')');
            groups += 1;
        }
        body.push_str("\">");
        groups += 1;
        stages = &stages[..start];
    }
    groups
}

fn intern_filter(defs: &mut DefRegistry, slice: &[FilterStage], bounds: LayoutRect) -> DefId {
    defs.intern(DefKind::Filter, "<filter", |out| {
        out.push_str(" filterUnits=\"userSpaceOnUse\"");
        super::writer::write_region(out, bounds);
        out.push_str(" color-interpolation-filters=\"sRGB\">");
        for (i, stage) in slice.iter().enumerate() {
            let prev_res = i.checked_sub(1);
            let write_in = |out: &mut String| {
                out.push_str(" in=\"");
                match prev_res {
                    Some(idx) => {
                        let _ = write!(out, "s{idx}");
                    }
                    None => out.push_str("SourceGraphic"),
                }
                out.push('"');
            };
            match *stage {
                FilterStage::Blur { sigma } => {
                    out.push_str("<feGaussianBlur");
                    write_in(out);
                    out.push_str(" stdDeviation=\"");
                    write_num(out, sigma.max(0.0));
                    let _ = write!(out, "\" result=\"s{i}\"/>");
                }
                FilterStage::Matrix(m) => {
                    out.push_str("<feColorMatrix");
                    write_in(out);
                    out.push_str(" type=\"matrix\" values=\"");
                    for (k, &v) in m.0.iter().enumerate() {
                        if k > 0 {
                            out.push(' ');
                        }
                        write_scale(out, v);
                    }
                    let _ = write!(out, "\" result=\"s{i}\"/>");
                }
                FilterStage::DropShadow { dx, dy, sigma, spread, color } => {
                    let c = ColorRgba::from(color);
                    let src_name = prev_res;
                    if spread != 0.0 {
                        let r = spread.abs();
                        out.push_str("<feMorphology");
                        write_in(out);
                        out.push_str(" operator=\"");
                        out.push_str(if spread > 0.0 { "dilate" } else { "erode" });
                        out.push_str("\" radius=\"");
                        write_num(out, r);
                        let _ = write!(out, "\" result=\"sh_m{i}\"/>");
                    }
                    out.push_str("<feGaussianBlur in=\"");
                    if spread != 0.0 {
                        let _ = write!(out, "sh_m{i}");
                    } else if let Some(p) = src_name {
                        let _ = write!(out, "s{p}");
                    } else {
                        out.push_str("SourceAlpha");
                    }
                    out.push_str("\" stdDeviation=\"");
                    write_num(out, sigma.max(0.0));
                    let _ = write!(out, "\" result=\"sh_b{i}\"/>");
                    out.push_str("<feOffset in=\"sh_b");
                    let _ = write!(out, "{i}\" dx=\"");
                    write_num(out, dx);
                    out.push_str("\" dy=\"");
                    write_num(out, dy);
                    let _ = write!(out, "\" result=\"sh_o{i}\"/>");
                    out.push_str("<feFlood flood-color=\"");
                    write_hex_rgb(out, c);
                    out.push('"');
                    if c.a < 255 {
                        out.push_str(" flood-opacity=\"");
                        write_alpha(out, f32::from(c.a) / 255.0);
                        out.push('"');
                    }
                    let _ = write!(out, " result=\"sh_c{i}\"/>");
                    let _ = write!(
                        out,
                        "<feComposite in=\"sh_c{i}\" in2=\"sh_o{i}\" operator=\"in\" result=\"sh_s{i}\"/>"
                    );
                    out.push_str("<feMerge result=\"s");
                    let _ = write!(out, "{i}\"><feMergeNode in=\"sh_s{i}\"/><feMergeNode in=\"");
                    match src_name {
                        Some(p) => {
                            let _ = write!(out, "s{p}");
                        }
                        None => out.push_str("SourceGraphic"),
                    }
                    out.push_str("\"/></feMerge>");
                }
                FilterStage::Morphology { erode, rx, ry } => {
                    out.push_str("<feMorphology");
                    write_in(out);
                    out.push_str(" operator=\"");
                    out.push_str(if erode { "erode" } else { "dilate" });
                    out.push_str("\" radius=\"");
                    write_num(out, rx.max(0.0));
                    out.push(' ');
                    write_num(out, ry.max(0.0));
                    let _ = write!(out, "\" result=\"s{i}\"/>");
                }
                FilterStage::DirectionalBlur { sigma, angle_deg } => {
                    let vertical = direction(angle_deg).abs() == 90.0;
                    out.push_str("<feGaussianBlur");
                    write_in(out);
                    out.push_str(" stdDeviation=\"");
                    if vertical {
                        out.push_str("0 ");
                    }
                    write_scale(out, sigma);
                    if !vertical {
                        out.push_str(" 0");
                    }
                    let _ = write!(out, "\" result=\"s{i}\"/>");
                }
            }
        }
        out.push_str("</filter>");
    })
}

/// Interns up to two `<mask>` definitions (vertical and/or horizontal) implementing
/// [`FadingEdgeExtents`] over `rect` via [`fading_edge_mask_stops`].
pub(crate) fn intern_fading_edge_masks(
    defs: &mut DefRegistry,
    rect: LayoutRect,
    edges: FadingEdgeExtents,
) -> (Option<DefId>, Option<DefId>) {
    if !rect.is_finite_non_empty() || !edges.is_active() {
        return (None, None);
    }
    let vert = fading_edge_mask_stops(edges.top, edges.bottom, rect.height)
        .map(|(pos, alphas)| intern_axis_mask(defs, rect, false, pos, alphas));
    let horiz = fading_edge_mask_stops(edges.left, edges.right, rect.width)
        .map(|(pos, alphas)| intern_axis_mask(defs, rect, true, pos, alphas));
    (vert, horiz)
}

fn intern_axis_mask(
    defs: &mut DefRegistry,
    rect: LayoutRect,
    horizontal: bool,
    pos: [f32; 4],
    alphas: [f32; 4],
) -> DefId {
    let grad = defs.intern(DefKind::Gradient, "<linearGradient", |out| {
        if horizontal {
            out.push_str(" x1=\"0\" y1=\"0\" x2=\"1\" y2=\"0\">");
        } else {
            out.push_str(" x1=\"0\" y1=\"0\" x2=\"0\" y2=\"1\">");
        }
        for i in 0..4 {
            out.push_str("<stop offset=\"");
            write_alpha(out, pos[i]);
            out.push_str("\" stop-color=\"#ffffff\"");
            if alphas[i] < 0.9999 {
                out.push_str(" stop-opacity=\"");
                write_alpha(out, alphas[i]);
                out.push('"');
            }
            out.push_str("/>");
        }
        out.push_str("</linearGradient>");
    });
    defs.intern_with_prefix(DefKind::Mask, "<mask", |out, prefix| {
        out.push_str(" maskUnits=\"userSpaceOnUse\"");
        write_rect_attrs(out, rect);
        out.push_str("><rect");
        write_rect_attrs(out, rect);
        out.push_str(" fill=\"");
        grad.write_url(prefix, out);
        out.push_str("\"/></mask>");
    })
}

/// Filter regions are hard clips. Measure the painted subtree in its own coordinate system
/// before interning each filter. Splice opening tags into the final output in paint order,
/// so neither a second replay nor shifting the whole body at each nested pop is necessary.
#[derive(Default)]
pub(super) struct FilterLayers {
    frames: Vec<(LayoutRect, usize)>,
    openings: Vec<(usize, Range<usize>)>,
    tags: String,
}

impl FilterLayers {
    pub fn clear(&mut self) {
        self.frames.clear();
        self.openings.clear();
        self.tags.clear();
    }

    pub fn begin(&mut self, offset: usize) {
        self.frames.push((LayoutRect::default(), self.openings.len()));
        self.openings.push((offset, 0..0));
    }

    pub fn begin_transform(&mut self) {
        if !self.frames.is_empty() {
            self.frames.push((LayoutRect::default(), 0));
        }
    }

    #[inline]
    pub fn is_active(&self) -> bool {
        !self.frames.is_empty()
    }

    pub fn include(&mut self, rect: LayoutRect) {
        let Some((r, _)) = self.frames.last_mut() else { return };
        if !rect.is_finite_non_empty()
            || !(rect.x + rect.width).is_finite()
            || !(rect.y + rect.height).is_finite()
        {
            return;
        }
        if !r.is_finite_non_empty() {
            *r = rect;
            return;
        }
        let x = r.x.min(rect.x);
        let y = r.y.min(rect.y);
        r.width = (r.x + r.width).max(rect.x + rect.width) - x;
        r.height = (r.y + r.height).max(rect.y + rect.height) - y;
        r.x = x;
        r.y = y;
    }

    pub fn end_transform(&mut self, m: [f32; 6]) {
        if let Some((r, _)) = self.frames.pop()
            && r.is_finite_non_empty()
        {
            self.include(mapped(r, m));
        }
    }

    pub fn end(&mut self, defs: &mut DefRegistry, stages: &FilterStages) -> u8 {
        let Some((r, slot)) = self.frames.pop() else { return 0 };
        if !r.is_finite_non_empty() {
            return 0;
        }
        // The compositor budgets 3 sigma per kernel. Allow a fourth for tails and a pixel
        // for the two resampling steps when changing basis. Include prior stages' outsets
        // even in outer graphs: SVG object bounding boxes exclude all filter effects.
        let bounds = expanded(r, stages.paint_outset() * (4.0 / 3.0) + 1.0);
        let start = self.tags.len();
        let count = open_groups(defs, &mut self.tags, stages.as_slice(), bounds);
        if let Some((_, tags)) = self.openings.get_mut(slot) {
            *tags = start..self.tags.len();
        }
        self.include(bounds);
        count
    }

    pub fn write_body(&self, out: &mut String, body: &str) {
        let mut start = 0;
        for (offset, tags) in &self.openings {
            if let Some(chunk) = body.get(start..*offset) {
                out.push_str(chunk);
                start = *offset;
            }
            if let Some(tag) = self.tags.get(tags.clone()) {
                out.push_str(tag);
            }
        }
        if let Some(rest) = body.get(start..) {
            out.push_str(rest);
        }
    }
}

fn mapped(r: LayoutRect, m: [f32; 6]) -> LayoutRect {
    let (x, y, right, bottom) = affine_map_aabb(&m, r.x, r.y, r.x + r.width, r.y + r.height);
    LayoutRect { x, y, width: right - x, height: bottom - y }
}

pub(super) fn expanded(r: LayoutRect, pad: f32) -> LayoutRect {
    let pad = pad.min(super::writer::MAX_COORD_ABS);
    LayoutRect { x: r.x - pad, y: r.y - pad, width: r.width + 2.0 * pad, height: r.height + 2.0 * pad }
}
