//! SVG `<filter>` graphs for lowered stages and `<mask>` alpha gradients for scroll
//! [`FadingEdgeExtents`].

use core::fmt::Write as _;
use core::ops::Range;

use nativeview_abi::ColorRgba;
use nativeview_engine::LayoutRect;
use nativeview_tables::filter::{FilterStage, FilterStages};
use nativeview_tables::tables::{FadingEdgeExtents, fading_edge_mask_stops};
use nativeview_tables::transform::Mat4;

use super::defs::{DefId, DefKind, DefRegistry};
use super::writer::{
    sanitize_coord, sanitize_rect, write_alpha, write_hex_rgb, write_num, write_rect_attrs, write_ref_attr,
    write_scale,
};

/// One Gaussian on a rotated X axis has covariance R diag(σ², 0) Rᵀ. A pair of
/// independent X/Y blurs would lose the off-diagonal term σ² sin(θ) cos(θ).
/// Rotation about any common pivot is equivalent by translation invariance.
fn direction(angle: f32) -> f32 {
    let a = nativeview_abi::num::finite_or_zero(angle) % 180.0;
    let a = if a > 90.0 { a - 180.0 } else if a < -90.0 { a + 180.0 } else { a };
    if a.abs() < 5e-8 { 0.0 } else if (a.abs() - 90.0).abs() < 5e-8 { 90.0 } else { a }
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
        body.push_str("<g");
        write_ref_attr(body, defs.id_prefix(), "filter", id);
        if angle != 0.0 {
            body.push_str(" transform=\"rotate(");
            write_scale(body, angle);
            body.push_str(")\"><g transform=\"rotate(");
            write_scale(body, -angle);
            body.push_str(")\"");
            groups += 1;
        }
        body.push('>');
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
                    write_scale(out, sigma.max(0.0));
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
        write_ref_attr(out, prefix, "fill", grad);
        out.push_str("/></mask>");
    })
}

#[derive(Clone, Copy)]
enum LayerKind { Filter(usize), Transform2D, Transform3D(usize), Clip(LayoutRect) }

/// Filter regions and varying-`w` 3D transforms depend on measured subtree bounds in their own
/// coordinate system; opening tags splice into the body in paint order without a second replay.
#[derive(Default)]
pub(super) struct FilterLayers {
    frames: Vec<(LayoutRect, LayerKind)>,
    openings: Vec<(usize, Range<usize>)>,
    tags: String,
}

impl FilterLayers {
    pub fn clear(&mut self) { self.frames.clear(); self.openings.clear(); self.tags.clear(); }

    pub fn begin(&mut self, offset: usize) {
        self.frames.push((LayoutRect::default(), LayerKind::Filter(self.openings.len())));
        self.openings.push((offset, 0..0));
    }

    pub fn begin_transform(&mut self) {
        if !self.frames.is_empty() { self.frames.push((LayoutRect::default(), LayerKind::Transform2D)); }
    }

    pub fn begin_transform_3d(&mut self, offset: usize) {
        self.frames.push((LayoutRect::default(), LayerKind::Transform3D(self.openings.len())));
        self.openings.push((offset, 0..0));
    }

    /// Content outside of `region` is hidden until [`Self::end_clip`].
    pub fn begin_clip(&mut self, region: LayoutRect) {
        if !self.frames.is_empty() { self.frames.push((LayoutRect::default(), LayerKind::Clip(sanitize_rect(region)))); }
    }

    #[inline]
    pub fn is_active(&self) -> bool { !self.frames.is_empty() }

    pub fn include(&mut self, rect: LayoutRect) {
        let Some((r, _)) = self.frames.last_mut() else { return };
        let (rect_r, rect_b) = (rect.x + rect.width, rect.y + rect.height);
        if !rect.is_finite_non_empty() || !rect_r.is_finite() || !rect_b.is_finite() { return; }
        if !r.is_finite_non_empty() { *r = rect; return; }
        let (x, y) = (r.x.min(rect.x), r.y.min(rect.y));
        let (w, h) = ((r.x + r.width).max(rect_r) - x, (r.y + r.height).max(rect_b) - y);
        if w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0 { *r = LayoutRect { x, y, width: w, height: h }; }
    }

    pub fn end_transform(&mut self, m: [f32; 6]) {
        if matches!(self.frames.last(), Some((_, LayerKind::Transform2D)))
            && let Some((r, _)) = self.frames.pop()
            && r.is_finite_non_empty()
        {
            self.include(mapped(r, m.map(sanitize_coord)));
        }
    }

    /// Hands on the part of the content the clip shows.
    pub fn end_clip(&mut self) {
        let Some(&(r, LayerKind::Clip(clip))) = self.frames.last() else { return };
        self.frames.pop();
        let (x, y) = (r.x.max(clip.x), r.y.max(clip.y));
        let (right, bottom) = ((r.x + r.width).min(clip.x + clip.width), (r.y + r.height).min(clip.y + clip.height));
        self.include(LayoutRect { x, y, width: right - x, height: bottom - y });
    }

    pub fn end_transform_3d(&mut self, matrix: [f32; 16]) -> u8 {
        let Some((r, LayerKind::Transform3D(slot))) = self.frames.pop() else { return 0 };
        let (cx, cy) = if r.is_finite_non_empty() { (r.x + r.width * 0.5, r.y + r.height * 0.5) } else { (0.0, 0.0) };
        let m = super::scope::flatten_at(matrix, cx, cy);
        let start = self.tags.len();
        let count = super::scope::emit_transform_group(&mut self.tags, m);
        if let Some((_, tags)) = self.openings.get_mut(slot) { *tags = start..self.tags.len(); }
        if r.is_finite_non_empty() { self.include(mapped(r, m.map(sanitize_coord))); }
        count
    }

    pub fn end(&mut self, defs: &mut DefRegistry, stages: &FilterStages) -> u8 {
        let Some((r, LayerKind::Filter(slot))) = self.frames.pop() else { return 0 };
        if !r.is_finite_non_empty() { return 0; }
        let bounds = expanded(r, stages.paint_outset() * (4.0 / 3.0) + 1.0);
        let start = self.tags.len();
        let count = open_groups(defs, &mut self.tags, stages.as_slice(), bounds);
        if let Some((_, tags)) = self.openings.get_mut(slot) { *tags = start..self.tags.len(); }
        self.include(bounds);
        count
    }

    pub fn write_body(&self, out: &mut String, body: &str) {
        let mut start = 0;
        for (offset, tags) in &self.openings {
            if let Some(chunk) = body.get(start..*offset) { out.push_str(chunk); start = *offset; }
            if let Some(tag) = self.tags.get(tags.clone()) { out.push_str(tag); }
        }
        if let Some(rest) = body.get(start..) { out.push_str(rest); }
    }
}

fn mapped(r: LayoutRect, m: [f32; 6]) -> LayoutRect {
    let (x0, y0) = (f64::from(r.x), f64::from(r.y));
    let (x1, y1) = (x0 + f64::from(r.width), y0 + f64::from(r.height));
    let [a, b, c, d, tx, ty] = m.map(f64::from);
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for (px, py) in [(x0, y0), (x1, y0), (x1, y1), (x0, y1)] {
        let (mx, my) = (a * px + c * py + tx, b * px + d * py + ty);
        if !mx.is_finite() || !my.is_finite() { return LayoutRect::default(); }
        (min_x, min_y, max_x, max_y) = (min_x.min(mx), min_y.min(my), max_x.max(mx), max_y.max(my));
    }
    let (x, y, w, h) = (min_x as f32, min_y as f32, (max_x - min_x) as f32, (max_y - min_y) as f32);
    if x.is_finite() && y.is_finite() && w.is_finite() && h.is_finite() {
        LayoutRect { x, y, width: w, height: h }
    } else { LayoutRect::default() }
}

pub(super) fn expanded(r: LayoutRect, pad: f32) -> LayoutRect {
    let pad = if pad.is_finite() { pad.clamp(0.0, super::writer::MAX_COORD_ABS) } else { 0.0 };
    let (x, y, width, height) = (r.x - pad, r.y - pad, r.width + 2.0 * pad, r.height + 2.0 * pad);
    if x.is_finite() && y.is_finite() && width.is_finite() && height.is_finite() {
        LayoutRect { x, y, width, height }
    } else { r }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn negative_directional_blur_sigma_never_emits_negative_std_deviation() {
        let mut defs = DefRegistry::default();
        let bounds = LayoutRect { x: 0.0, y: 0.0, width: 20.0, height: 20.0 };
        let stages = [FilterStage::DirectionalBlur { sigma: -4.0, angle_deg: 30.0 }];
        let _ = intern_filter(&mut defs, &stages, bounds);
        assert!(
            !defs.as_str().contains("stdDeviation=\"-"),
            "negative stdDeviation emitted: {}",
            defs.as_str()
        );
        assert!(defs.as_str().contains("stdDeviation=\"0 0\""), "{}", defs.as_str());
    }
}
