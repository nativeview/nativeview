//! Flat-clipped isolated solid borders (`BorderCornerJoin::FlatClip`) and padding-box clipped
//! accent [`ResolvedEdgeStripe`] emission for standalone SVG documents.

use core::array::from_fn;

use nativeview_abi::ColorRgba;
use nativeview_engine::{LayoutRect, PathVerb, emit_box_shape};
use nativeview_tables::shape::{BoxShape, CornerKind};
use nativeview_tables::tables::{CornerCurve, ResolvedBoxBorders, ResolvedEdgeStripe};

use super::super::SvgDocumentBuffers;
use super::super::defs::DefKind;
use super::super::filter::expanded;
use super::super::primitives::{intern_rrect_clip, intern_shape_clip};
use super::super::writer::{
    Point, open_ref_group, safe_radius, write_box_shape_subpath, write_fill_attrs, write_path_verb,
    write_rect_attrs, write_rect_subpath,
};

/// CSS Backgrounds 3 §5.5: the factor (`<= 1`) that keeps the extents of the corners
/// `[TL, TR, BR, BL]` from overlapping on any edge of a `w` × `h` box.
fn corner_fit(e: [Point; 4], w: f32, h: f32) -> f32 {
    [(e[0].0 + e[1].0, w), (e[1].1 + e[2].1, h), (e[2].0 + e[3].0, w), (e[3].1 + e[0].1, h)]
        .into_iter()
        .fold(1.0, |fit, (sum, len)| if sum > len { fit.min(len / sum) } else { fit })
}

/// Emits `sh` with the corner (`[TL, TR, BR, BL]`) each verb belongs to. A line leads into the next
/// corner and curves stay in it. An oval, whose corners touch, gets lines without a length.
fn emit_corners(rect: LayoutRect, sh: &BoxShape, mut emit: impl FnMut(usize, PathVerb)) {
    let oval = matches!(sh, BoxShape::Circle { .. } | BoxShape::Ellipse { .. });
    let (mut corner, mut at) = (0, (0.0, 0.0));
    emit_box_shape(sh, rect.x, rect.y, rect.width, rect.height, 0.0, |verb| {
        if oval && matches!(verb, PathVerb::CubicTo { .. }) {
            corner = (corner + 1) % 4;
            emit(corner, PathVerb::LineTo(at.0, at.1));
        }
        match verb {
            PathVerb::LineTo(..) => corner = (corner + 1) % 4,
            PathVerb::MoveTo(x, y) | PathVerb::CubicTo { x, y, .. } => at = (x, y),
            PathVerb::Close => {}
        }
        emit(corner, verb);
    });
}

/// The inner border edge of a contour made of four round corners. Each corner keeps its curve and
/// shrinks from `(r, r)` to `(r - wx, r - wy)`.
pub(super) struct InnerEdge {
    /// Outer corner points, and the way from there to the corner of the padding box.
    corners: [(Point, Point); 4],
    /// How far each corner reaches along its edges: a continuous one further than its radius.
    pub(super) reach: [Point; 4],
    scale: [Point; 4],
    /// The border covers the whole box.
    pub(super) solid: bool,
    /// Overlapping inner corners were made smaller, so the edge can leave the outer contour.
    pub(super) protrudes: bool,
}

impl InnerEdge {
    /// `None` for contours whose corners are not round: polygons, paths, bevels, scoops, notches.
    pub(super) fn new(rect: LayoutRect, sh: &BoxShape, b: LayoutRect, [wt, wr, wb, wl]: [f32; 4]) -> Option<Self> {
        let min = b.width.min(b.height);
        let radii = match sh {
            BoxShape::Capsule => [(min * 0.5, min * 0.5); 4],
            BoxShape::Circle { .. } | BoxShape::Ellipse { .. } => [(b.width * 0.5, b.height * 0.5); 4],
            BoxShape::Rect { corners } | BoxShape::Inset { corners, .. } => {
                let radii = corners.map(|c| c.radius.resolve(min).max(0.0));
                let round = |k: CornerKind| matches!(k.canonical(), CornerKind::Round | CornerKind::Squircle | CornerKind::Smooth(_));
                if (0..4).any(|i| radii[i] > 0.0 && !round(corners[i].kind)) { return None; }
                radii.map(|r| (r, r))
            }
            _ => return None,
        };
        let (x1, y1, iw, ih) = (b.x + b.width, b.y + b.height, b.width - wl - wr, b.height - wt - wb);
        let corners = [((b.x, b.y), (wl, wt)), ((x1, b.y), (-wr, wt)), ((x1, y1), (-wr, -wb)), ((b.x, y1), (wl, -wb))];
        let fit = corner_fit(radii, b.width, b.height);
        let mut scale = from_fn(|i| {
            let ((rx, ry), (_, (wx, wy))) = (radii[i], corners[i]);
            if rx <= 0.0 || ry <= 0.0 { return (0.0, 0.0); }
            let (sx, sy) = (1.0 - wx.abs() / (rx * fit), 1.0 - wy.abs() / (ry * fit));
            if sx > 0.0 && sy > 0.0 { (sx, sy) } else { (0.0, 0.0) }
        });
        let mut reach = radii;
        emit_corners(rect, sh, |i, verb| {
            let (((cx, cy), _), (rx, ry)) = (corners[i], radii[i]);
            if let PathVerb::LineTo(x, y) = verb && rx > 0.0 && ry > 0.0 {
                let factor = ((x - cx).abs() / rx).max((y - cy).abs() / ry);
                reach[i] = (rx * factor, ry * factor);
            }
        });
        let fit = corner_fit(from_fn(|i| (reach[i].0 * scale[i].0, reach[i].1 * scale[i].1)), iw, ih);
        scale = scale.map(|(x, y)| (x * fit, y * fit));
        let solid = iw <= 0.0 || ih <= 0.0;
        Some(Self { corners, reach, scale, solid, protrudes: !solid && fit < 0.999 })
    }

    /// Writes the inner padding-box subpath verbs into an open SVG `d="..."` attribute.
    pub(super) fn write_inner_subpath(&self, out: &mut String, rect: LayoutRect, sh: &BoxShape, first: &mut bool) {
        emit_corners(rect, sh, |i, verb| {
            let ((cx, cy), (wx, wy)) = self.corners[i];
            let (sx, sy) = self.scale[i];
            let map = |x: f32, y: f32| (cx + wx + (x - cx) * sx, cy + wy + (y - cy) * sy);
            let verb = match verb {
                PathVerb::MoveTo(x, y) => { let p = map(x, y); PathVerb::MoveTo(p.0, p.1) }
                PathVerb::LineTo(x, y) => { let p = map(x, y); PathVerb::LineTo(p.0, p.1) }
                PathVerb::CubicTo { .. } if sx == 0.0 => return,
                PathVerb::CubicTo { c1x, c1y, c2x, c2y, x, y } => {
                    let ((c1x, c1y), (c2x, c2y), (x, y)) = (map(c1x, c1y), map(c2x, c2y), map(x, y));
                    PathVerb::CubicTo { c1x, c1y, c2x, c2y, x, y }
                }
                PathVerb::Close => verb,
            };
            write_path_verb(out, verb, first);
        });
    }

    /// Writes `<path d="…"`, the outer contour and the inner edge for an even-odd fill. Inside a
    /// clip to the outer contour, which has to antialias it alone, a box around it takes its place.
    pub(super) fn write_ring(&self, out: &mut String, rect: LayoutRect, sh: &BoxShape) {
        out.push_str("<path d=\"");
        let mut first = true;
        if self.protrudes {
            let [((l, t), _), _, ((r, b), _), _] = self.corners;
            write_rect_subpath(out, l - 1.0, t - 1.0, r + 1.0, b + 1.0, &mut first);
        } else {
            write_box_shape_subpath(out, rect, sh, 0.0, &mut first);
        }
        if !self.solid {
            self.write_inner_subpath(out, rect, sh, &mut first);
        }
        out.push('"');
    }
}

/// Axis-aligned strip rectangle anchored to `b` for physical side `side` (`0=Top, 1=Right,
/// 2=Bottom, 3=Left`) and thickness `width`.
///
/// When `bleed_outer` is `true` (emitted inside a `<clipPath>`), outer edges extend `1.0` px past
/// `b` (and the far edge too when `width` spans the full box) so only the clip contour antialiases
/// outer boundaries while the inner cut edge stays exact.
#[inline]
pub(super) fn edge_strip_rect(
    b: LayoutRect,
    side: usize,
    width: f32,
    bleed_outer: bool,
) -> LayoutRect {
    let w = safe_radius(width);
    let pad = if bleed_outer { 1.0 } else { 0.0 };
    match side {
        0 => {
            let t = w.min(b.height);
            let far = if w >= b.height { pad } else { 0.0 };
            LayoutRect { x: b.x - pad, y: b.y - pad, width: b.width + 2.0 * pad, height: t + pad + far }
        }
        1 => {
            let t = w.min(b.width);
            let far = if w >= b.width { pad } else { 0.0 };
            LayoutRect { x: b.x + b.width - t - far, y: b.y - pad, width: t + pad + far, height: b.height + 2.0 * pad }
        }
        2 => {
            let t = w.min(b.height);
            let far = if w >= b.height { pad } else { 0.0 };
            LayoutRect { x: b.x - pad, y: b.y + b.height - t - far, width: b.width + 2.0 * pad, height: t + pad + far }
        }
        _ => {
            let t = w.min(b.width);
            let far = if w >= b.width { pad } else { 0.0 };
            LayoutRect { x: b.x - pad, y: b.y - pad, width: t + pad + far, height: b.height + 2.0 * pad }
        }
    }
}

#[inline]
fn write_rect_fill(out: &mut String, rect: LayoutRect, color: ColorRgba) {
    out.push_str("<rect");
    write_rect_attrs(out, rect);
    write_fill_attrs(out, color);
    out.push_str("/>");
}

#[inline]
fn intern_outer_clip(
    buffers: &mut SvgDocumentBuffers,
    rect: LayoutRect,
    r: f32,
    curve: CornerCurve,
    shape: Option<&BoxShape>,
    sh: &BoxShape,
) -> Option<super::super::defs::DefId> {
    if shape.is_none() {
        Some(intern_rrect_clip(&mut buffers.defs, rect, r, curve))
    } else {
        let path = buffers.contours.contour(rect, sh, 0.0);
        let (id, has) = intern_shape_clip(&mut buffers.defs, path);
        has.then_some(id)
    }
}

/// Emits the layout-neutral accent [`ResolvedEdgeStripe`] clipped to the padding-box contour
/// (inset by active border widths, or flush to the outer contour when borderless), BEFORE borders.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_edge_stripe(
    buffers: &mut SvgDocumentBuffers,
    rect: LayoutRect,
    r: f32,
    curve: CornerCurve,
    shape: Option<&BoxShape>,
    sh: &BoxShape,
    b: LayoutRect,
    widths: [f32; 4],
    sharp: bool,
    stripe: ResolvedEdgeStripe,
) {
    let sw = safe_radius(stripe.width);
    if sw <= 0.0 {
        return;
    }
    let [bt, br, bb, bl] = widths;
    let pw = b.width - bl - br;
    let ph = b.height - bt - bb;
    if !pw.is_finite() || !ph.is_finite() || pw <= 0.0 || ph <= 0.0 {
        return;
    }
    let pad_rect = LayoutRect { x: b.x + bl, y: b.y + bt, width: pw, height: ph };
    let color = ColorRgba::from(stripe.color);
    let side = stripe.side as usize;

    if sharp {
        write_rect_fill(&mut buffers.body, edge_strip_rect(pad_rect, side, sw, false), color);
        return;
    }

    let has_border = bt > 0.0 || br > 0.0 || bb > 0.0 || bl > 0.0;
    if !has_border {
        let Some(outer_clip) = intern_outer_clip(buffers, rect, r, curve, shape, sh) else { return };
        open_ref_group(&mut buffers.body, buffers.defs.id_prefix(), "clip-path", outer_clip);
        write_rect_fill(&mut buffers.body, edge_strip_rect(b, side, sw, true), color);
        buffers.body.push_str("</g>");
        return;
    }

    let uniform_border = bt == br && bt == bb && bt == bl;
    if let Some(edge) = InnerEdge::new(rect, sh, b, widths) {
        if edge.solid {
            return;
        }
        let mut groups = 0usize;
        if (edge.protrudes || (curve == CornerCurve::Continuous && !uniform_border))
            && let Some(outer_clip) = intern_outer_clip(buffers, rect, r, curve, shape, sh)
        {
            open_ref_group(&mut buffers.body, buffers.defs.id_prefix(), "clip-path", outer_clip);
            groups += 1;
        }
        let pad_clip = buffers.defs.intern(DefKind::Clip, "<clipPath", |s| {
            s.push_str("><path d=\"");
            let mut first = true;
            edge.write_inner_subpath(s, rect, sh, &mut first);
            s.push_str("\"/></clipPath>");
        });
        open_ref_group(&mut buffers.body, buffers.defs.id_prefix(), "clip-path", pad_clip);
        groups += 1;
        write_rect_fill(&mut buffers.body, edge_strip_rect(pad_rect, side, sw, true), color);
        for _ in 0..groups {
            buffers.body.push_str("</g>");
        }
        return;
    }

    if uniform_border && !matches!(sh, BoxShape::Path(_)) {
        let inner = buffers.contours.contour(rect, sh, bt);
        let Some(inner_b) = inner.bounds().filter(|r| r.is_finite_non_empty()) else { return };
        let (clip_id, true) = intern_shape_clip(&mut buffers.defs, inner) else { return };
        open_ref_group(&mut buffers.body, buffers.defs.id_prefix(), "clip-path", clip_id);
        write_rect_fill(&mut buffers.body, edge_strip_rect(inner_b, side, sw, true), color);
        buffers.body.push_str("</g>");
        return;
    }

    let min_b = bt.min(br).min(bb).min(bl);
    let clip_id = if min_b > 0.0 && !matches!(sh, BoxShape::Path(_)) {
        let inset_path = buffers.contours.contour(rect, sh, min_b);
        let (id, has) = intern_shape_clip(&mut buffers.defs, inset_path);
        has.then_some(id)
    } else {
        intern_outer_clip(buffers, rect, r, curve, shape, sh)
    };
    let Some(clip_id) = clip_id else { return };
    open_ref_group(&mut buffers.body, buffers.defs.id_prefix(), "clip-path", clip_id);
    write_rect_fill(&mut buffers.body, edge_strip_rect(pad_rect, side, sw, false), color);
    buffers.body.push_str("</g>");
}

/// Emits isolated flat-clipped solid border sides (`borders.is_flat_clipped_side(i)`) as
/// axis-aligned `<rect>` strips anchored to outer contour bounds `b`, clipped to the outer contour
/// when `!sharp`.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_flat_clipped_sides(
    buffers: &mut SvgDocumentBuffers,
    rect: LayoutRect,
    r: f32,
    curve: CornerCurve,
    shape: Option<&BoxShape>,
    sh: &BoxShape,
    b: LayoutRect,
    borders: &ResolvedBoxBorders,
    widths: [f32; 4],
    sharp: bool,
) {
    let fw: [f32; 4] = from_fn(|i| if borders.is_flat_clipped_side(i) { widths[i] } else { 0.0 });
    let fsx = if fw[3] + fw[1] > b.width && fw[3] + fw[1] > 0.0 {
        b.width / (fw[3] + fw[1])
    } else {
        1.0
    };
    let fsy = if fw[0] + fw[2] > b.height && fw[0] + fw[2] > 0.0 {
        b.height / (fw[0] + fw[2])
    } else {
        1.0
    };

    if !sharp {
        let Some(outer_clip) = intern_outer_clip(buffers, rect, r, curve, shape, sh) else { return };
        open_ref_group(&mut buffers.body, buffers.defs.id_prefix(), "clip-path", outer_clip);
    }

    let merged_color = if borders.is_flat_clipped_side(0)
        && borders.is_flat_clipped_side(2)
        && fw[0] + fw[2] >= b.height
        && borders.sides[0].color == borders.sides[2].color
    {
        Some(borders.sides[0].color)
    } else if borders.is_flat_clipped_side(1)
        && borders.is_flat_clipped_side(3)
        && fw[1] + fw[3] >= b.width
        && borders.sides[1].color == borders.sides[3].color
    {
        Some(borders.sides[1].color)
    } else {
        None
    };

    if let Some(col) = merged_color {
        let fill_rect = if sharp { b } else { expanded(b, 1.0) };
        write_rect_fill(&mut buffers.body, fill_rect, ColorRgba::from(col));
    } else {
        for i in 0..4 {
            if !borders.is_flat_clipped_side(i) {
                continue;
            }
            let w = if i == 0 || i == 2 { fw[i] * fsy } else { fw[i] * fsx };
            let strip = edge_strip_rect(b, i, w, !sharp);
            write_rect_fill(&mut buffers.body, strip, ColorRgba::from(borders.sides[i].color));
        }
    }

    if !sharp {
        buffers.body.push_str("</g>");
    }
}
