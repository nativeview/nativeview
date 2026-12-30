//! Per-side borders: [`ResolvedBoxBorders`] whose sides differ in width, color, or style.
//!
//! Two independent pieces: a ring between the contour and its inner edge carries the four widths,
//! and one wedge per side, split along the miters, carries the colors and styles.

use core::array::from_fn;

use nativeview_abi::ColorRgba;
use nativeview_engine::shape::box_shape_contains_point;
use nativeview_engine::{LayoutRect, PathVerb, emit_box_shape};
use nativeview_tables::shape::{BoxShape, CornerKind};
use nativeview_tables::tables::{BorderStyle, CornerCurve, DashPattern, ResolvedBoxBorders};

use super::borders::{paint_border_rrect_styled, paint_border_shape_styled, write_dash_attrs};
use super::defs::{DefId, DefKind, DefRegistry};
use super::filter::expanded;
use super::primitives::intern_shape_clip;
use super::writer::{
    box_shape_bounds, open_ref_group, rrect_shape, safe_radius,
    write_box_shape_subpath, write_fill_attrs, write_num, write_path_verb, write_rect_attrs,
    write_rect_subpath, write_rrect_element_open, write_stroke_attrs,
};

type Point = (f32, f32);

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
struct InnerEdge {
    /// Outer corner points, and the way from there to the corner of the padding box.
    corners: [(Point, Point); 4],
    /// How far each corner reaches along its edges: a continuous one further than its radius.
    reach: [Point; 4],
    scale: [Point; 4],
    /// The border covers the whole box.
    solid: bool,
    /// Overlapping inner corners were made smaller, so the edge can leave the outer contour.
    protrudes: bool,
}

impl InnerEdge {
    /// `None` for contours whose corners are not round: polygons, paths, bevels, scoops, notches.
    fn new(rect: LayoutRect, sh: &BoxShape, b: LayoutRect, [wt, wr, wb, wl]: [f32; 4]) -> Option<Self> {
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
            let (sx, sy) = (1.0 - wx.abs() / (rx * fit), 1.0 - wy.abs() / (ry * fit));
            if sx > 0.0 && sy > 0.0 { (sx, sy) } else { (0.0, 0.0) }
        });
        let mut reach = radii;
        emit_corners(rect, sh, |i, verb| {
            if let PathVerb::LineTo(x, y) = verb {
                let (((cx, cy), _), (rx, ry)) = (corners[i], radii[i]);
                let factor = ((x - cx).abs() / rx).max((y - cy).abs() / ry).max(0.0);
                reach[i] = (rx * factor, ry * factor);
            }
        });
        let fit = corner_fit(from_fn(|i| (reach[i].0 * scale[i].0, reach[i].1 * scale[i].1)), iw, ih);
        scale = scale.map(|(x, y)| (x * fit, y * fit));
        let solid = iw <= 0.0 || ih <= 0.0;
        Some(Self { corners, reach, scale, solid, protrudes: !solid && fit < 0.999 })
    }

    /// Writes `<path d="…"`, the outer contour and the inner edge for an even-odd fill. Inside a
    /// clip to the outer contour, which has to antialias it alone, a box around it takes its place.
    fn write_ring(&self, out: &mut String, rect: LayoutRect, sh: &BoxShape) {
        out.push_str("<path d=\"");
        let mut first = true;
        if self.protrudes {
            let [((l, t), _), _, ((r, b), _), _] = self.corners;
            write_rect_subpath(out, l - 1.0, t - 1.0, r + 1.0, b + 1.0, &mut first);
        } else {
            write_box_shape_subpath(out, rect, sh, 0.0, &mut first);
        }
        if !self.solid {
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
                write_path_verb(out, verb, &mut first);
            });
        }
        out.push('"');
    }
}

/// Emits the edges of `sh` as cubics `[start, control, control, end]`, and whether one starts a
/// contour. Curves come in halves, so a quarter turn from one side to the next can be split. The
/// first edge of a closed contour comes again at its end, for the joint between the two.
fn emit_edges(rect: LayoutRect, sh: &BoxShape, mut emit: impl FnMut([Point; 4], bool)) {
    let (mut start, mut cur, mut head) = ((0.0, 0.0), (0.0, 0.0), None);
    emit_box_shape(sh, rect.x, rect.y, rect.width, rect.height, 0.0, |verb| {
        let from = cur;
        let mut edge = |e: [Point; 4]| { emit(e, head.is_none()); head.get_or_insert(e); cur = e[3]; };
        match verb {
            PathVerb::MoveTo(x, y) => (start, cur, head) = ((x, y), (x, y), None),
            PathVerb::LineTo(x, y) => edge([from, from, (x, y), (x, y)]),
            PathVerb::CubicTo { c1x, c1y, c2x, c2y, x, y } => {
                let mid = |a: Point, b: Point| ((a.0 + b.0) * 0.5, (a.1 + b.1) * 0.5);
                let (c1, c2, end) = ((c1x, c1y), (c2x, c2y), (x, y));
                let (a, m, d) = (mid(from, c1), mid(c1, c2), mid(c2, end));
                let (a2, d2) = (mid(a, m), mid(m, d));
                edge([from, a, a2, mid(a2, d2)]);
                edge([mid(a2, d2), d2, d, end]);
            }
            PathVerb::Close => {
                edge([from, from, start, start]);
                if let Some(first) = head.take() { emit(first, false); }
                cur = start;
            }
        }
    });
}

/// Interns the mask that shows the border of a free-form contour: every edge is stroked with the
/// elliptical pen of the two sides it faces, so an edge is as thick as its side, a slanted one
/// blends both, and a side without width leaves no ink. The outer half has to be clipped off.
fn intern_pen_mask(
    defs: &mut DefRegistry,
    rect: LayoutRect,
    sh: &BoxShape,
    b: LayoutRect,
    [wt, wr, wb, wl]: [f32; 4],
) -> DefId {
    // The unit direction of an edge and its normal into the shape.
    let facing = |[p0, c1, c2, p3]: [Point; 4]| -> Option<(Point, Point)> {
        let (tx, ty) = (p3.0 + c2.0 - c1.0 - p0.0, p3.1 + c2.1 - c1.1 - p0.1);
        let len = tx.hypot(ty);
        if len < 1e-4 { return None; }
        let (tx, ty) = (tx / len, ty / len);
        let (mx, my) = ((p0.0 + 3.0 * (c1.0 + c2.0) + p3.0) * 0.125, (p0.1 + 3.0 * (c1.1 + c2.1) + p3.1) * 0.125);
        let inside = box_shape_contains_point(sh, mx - ty * 0.05 - rect.x, my + tx * 0.05 - rect.y, rect.width, rect.height);
        Some(((tx, ty), if inside { (-ty, tx) } else { (ty, -tx) }))
    };
    // Along an axis both sides fit; the thinner one keeps the round cap inside the next edge.
    let side = |n: f32, near: f32, far: f32| if n.abs() < 1e-3 { near.min(far) } else if n > 0.0 { near } else { far };
    let pen_of = |(nx, ny): Point| (side(nx, wl, wr), side(ny, wt, wb));
    let pens = [(wl, wt), (wr, wt), (wr, wb), (wl, wb)];
    defs.intern(DefKind::Mask, "<mask", |out| {
        out.push_str(" maskUnits=\"userSpaceOnUse\"");
        write_rect_attrs(out, expanded(b, 1.0));
        out.push('>');
        for (i, pen) in pens.into_iter().enumerate() {
            if pens[..i].contains(&pen) { continue; }
            let mark = out.len();
            // Relative to the box, and a pen without width not so thin that coordinates overflow.
            let least = (b.width.max(b.height) * 2e-6).max(0.01);
            let (px, py) = (pen.0.max(least), pen.1.max(least));
            let local = |(x, y): Point| ((x - b.x) / px, (y - b.y) / py);
            out.push_str("<path transform=\"translate(");
            write_num(out, b.x);
            out.push(' ');
            write_num(out, b.y);
            out.push_str(") scale(");
            write_num(out, px);
            out.push(' ');
            write_num(out, py);
            out.push_str(")\" d=\"");
            let (mut first, mut down, mut last) = (true, false, None::<Point>);
            emit_edges(rect, sh, |edge, fresh| {
                if fresh { (down, last) = (false, None); }
                let Some((t, n)) = facing(edge) else { return };
                let ([p0, (c1x, c1y), (c2x, c2y), (x, y)], line) = (edge.map(local), edge[0] == edge[1] && edge[2] == edge[3]);
                // The bands of two edges leave a gap at a concave corner. A dot of both sides fills it.
                if let Some(l) = last.replace(n) && l.0 * t.0 + l.1 * t.1 < -0.02 && pen_of((l.0 + n.0, l.1 + n.1)) == pen {
                    write_path_verb(out, PathVerb::MoveTo(p0.0, p0.1), &mut first);
                    write_path_verb(out, PathVerb::LineTo(p0.0 + 0.002, p0.1), &mut first);
                    down = false;
                }
                if pen_of(n) != pen || (pen.0 * n.0).hypot(pen.1 * n.1) < 0.01 { down = false; return; }
                if !down { write_path_verb(out, PathVerb::MoveTo(p0.0, p0.1), &mut first); }
                down = true;
                write_path_verb(out, if line { PathVerb::LineTo(x, y) } else { PathVerb::CubicTo { c1x, c1y, c2x, c2y, x, y } }, &mut first);
            });
            if first { out.truncate(mark); continue; }
            out.push_str("\" fill=\"none\" stroke=\"#fff\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>");
        }
        out.push_str("</mask>");
    })
}

/// The part of the box each side colors. Every corner is split along its miter between its own two
/// sides only, as far as `reach`; between two corners the side reaches as deep as they do.
struct Wedges { b: LayoutRect, widths: [f32; 4], extents: [Point; 4] }

impl Wedges {
    fn new(b: LayoutRect, widths: [f32; 4], reach: [Point; 4]) -> Self {
        let [wt, wr, wb, wl] = widths;
        let extents = if wl + wr >= b.width || wt + wb >= b.height {
            // Nothing but border: all miters end where two opposite sides meet.
            let meet = (b.width / (wl + wr)).min(b.height / (wt + wb));
            [(wl, wt), (wr, wt), (wr, wb), (wl, wb)].map(|(x, y)| (x * meet, y * meet))
        } else {
            let x = |reach: f32, own: f32, other: f32| reach.min(b.width - other).max(own);
            let y = |reach: f32, own: f32, other: f32| reach.min(b.height - other).max(own);
            let [tl, tr, br, bl] = reach;
            [(x(tl.0, wl, wr), y(tl.1, wt, wb)), (x(tr.0, wr, wl), y(tr.1, wt, wb)), (x(br.0, wr, wl), y(br.1, wb, wt)), (x(bl.0, wl, wr), y(bl.1, wb, wt))]
        };
        Self { b, widths, extents }
    }

    /// Writes the wedge of `side`, its outer edge moved out along the miters by `bleed` widths.
    fn write(&self, out: &mut String, side: usize, bleed: f32) {
        let (b, [wt, wr, wb, wl]) = (self.b, self.widths);
        let at = |corner: usize, (x, y): Point| match corner {
            0 => (b.x + x, b.y + y),
            1 => (b.x + b.width - x, b.y + y),
            2 => (b.x + b.width - x, b.y + b.height - y),
            _ => (b.x + x, b.y + b.height - y),
        };
        let corner = |i: usize| {
            let ((w, h), (ex, ey)) = ([(wl, wt), (wr, wt), (wr, wb), (wl, wb)][i], self.extents[i]);
            let miter = (ex / w).min(ey / h);
            [at(i, (-w * bleed, -h * bleed)), at(i, (w * miter, h * miter)), at(i, (ex, ey))]
        };
        let ([a0, a1, a2], [b0, b1, b2]) = (corner(side), corner((side + 1) % 4));
        let mut last = a1;
        for (i, p) in [a0, b0, b1, b2, a2, a1].into_iter().enumerate() {
            if i > 0 && (p == last || (i == 4 && p == a1)) { continue; }
            last = p;
            out.push(if i == 0 { 'M' } else { 'L' });
            write_num(out, p.0);
            out.push(' ');
            write_num(out, p.1);
        }
        out.push('Z');
    }
}

pub(crate) fn paint_box_borders(
    defs: &mut DefRegistry,
    out: &mut String,
    rect: LayoutRect,
    radius: f32,
    borders: &ResolvedBoxBorders,
    shape: Option<&BoxShape>,
    curve: CornerCurve,
) {
    if !rect.is_finite_non_empty() || !borders.has_visible_border() { return; }
    let shape = shape.filter(|s| !s.is_none());
    let sides = &borders.sides;
    let widths = sides.map(|s| if s.style == BorderStyle::None { 0.0 } else { safe_radius(s.width) });
    if borders.is_uniform_border() {
        let (width, color, style) = (widths[0], ColorRgba::from(sides[0].color), sides[0].style);
        if let Some(sh) = shape {
            paint_border_shape_styled(defs, out, rect, sh, width, 0.0, color, style, borders.dash);
        } else {
            paint_border_rrect_styled(out, rect, radius, width, color, curve, style, borders.dash);
        }
        return;
    }
    let r = safe_radius(radius).min(rect.width * 0.5).min(rect.height * 0.5);
    let sharp = shape.is_none() && r <= 0.01;
    let rounded = rrect_shape(r, curve);
    let sh = shape.unwrap_or(&rounded);
    let Some(b) = box_shape_bounds(rect, sh, 0.0).filter(|b| b.is_finite_non_empty()) else { return };
    let solid = |i: usize| widths[i] > 0.0 && (sides[i].style == BorderStyle::Solid || (sides[i].style == BorderStyle::Double && widths[i] < 1.5));
    let Some(lead) = (0..4).find(|&i| widths[i] > 0.0) else { return };
    let one_color = (0..4).all(|i| widths[i] == 0.0 || (solid(i) && sides[i].color == sides[lead].color));

    let (mut groups, mut reach) = (0, None);
    if !sharp {
        let inner = InnerEdge::new(rect, sh, b, widths);
        reach = inner.as_ref().map(|edge| edge.reach);
        if inner.as_ref().is_none_or(|edge| edge.protrudes) {
            let outer = intern_shape_clip(defs, rect, sh, 0.0).0;
            open_ref_group(out, defs.id_prefix(), "clip-path", outer);
            groups += 1;
        }
        match &inner {
            Some(edge) if one_color => {
                edge.write_ring(out, rect, sh);
                out.push_str(" fill-rule=\"evenodd\"");
            }
            Some(edge) => {
                let ring = defs.intern(DefKind::Clip, "<clipPath", |s| {
                    s.push('>');
                    edge.write_ring(s, rect, sh);
                    s.push_str(" clip-rule=\"evenodd\"/></clipPath>");
                });
                open_ref_group(out, defs.id_prefix(), "clip-path", ring);
                groups += 1;
            }
            None => {
                let ring = intern_pen_mask(defs, rect, sh, b, widths);
                open_ref_group(out, defs.id_prefix(), "mask", ring);
                groups += 1;
                if one_color { write_rrect_element_open(out, expanded(b, 1.0), 0.0, curve); }
            }
        }
        if one_color {
            write_fill_attrs(out, sides[lead].color.into());
            out.push_str("/>");
            for _ in 0..groups { out.push_str("</g>"); }
            return;
        }
    }

    // Without a ring to show, the wedges of solid sides are the border itself. Else they cover all
    // of it, up to the middle of the box, or to its far edge if the opposite side has no width.
    let [wt, wr, wb, wl] = widths;
    let half = |own: f32, other: f32, size: f32| if other == 0.0 { size } else if own == 0.0 { 0.0 } else { size * 0.5 };
    let (mx, my) = (half(wl, wr, b.width), half(wt, wb, b.height));
    let middle = [(mx, my), (b.width - mx, my), (b.width - mx, b.height - my), (mx, b.height - my)];
    let wedges = Wedges::new(b, widths, reach.unwrap_or(middle));
    let exact = Wedges::new(b, widths, [(0.0, 0.0); 4]);
    // Inside a group the wedges start outside of the box: the group alone antialiases its edge.
    let bleed = 1.0 / widths.into_iter().filter(|&w| w > 0.0).fold(f32::MAX, f32::min).max(0.05);
    for (i, side) in sides.iter().enumerate() {
        let (width, color) = (widths[i], ColorRgba::from(side.color));
        if width == 0.0 || color.a == 0 { continue; }
        if solid(i) {
            // Sides of one color share a path, which leaves no seam between them.
            let same = |&j: &usize| solid(j) && sides[j].color == side.color;
            if (0..i).any(|j| same(&j)) { continue; }
            out.push_str("<path d=\"");
            for j in (i..4).filter(same) {
                if sharp { exact.write(out, j, 0.0) } else { wedges.write(out, j, bleed) }
            }
            out.push('"');
            write_fill_attrs(out, color);
            out.push_str("/>");
            continue;
        }
        let clip = defs.intern(DefKind::Clip, "<clipPath", |s| {
            s.push_str("><path d=\"");
            wedges.write(s, i, bleed);
            s.push_str("\"/></clipPath>");
        });
        open_ref_group(out, defs.id_prefix(), "clip-path", clip);
        if !sharp {
            paint_border_shape_styled(defs, out, rect, sh, width, 0.0, color, side.style, borders.dash);
        } else if side.style == BorderStyle::Double {
            let band = width / 3.0;
            write_side_line(out, rect, i, band * 0.5, band, color, side.style, None);
            write_side_line(out, rect, i, width - band * 0.5, band, color, side.style, None);
        } else {
            write_side_line(out, rect, i, width * 0.5, width, color, side.style, borders.dash);
        }
        out.push_str("</g>");
    }
    for _ in 0..groups { out.push_str("</g>"); }
}

#[allow(clippy::too_many_arguments)]
fn write_side_line(
    out: &mut String,
    rect: LayoutRect,
    side: usize,
    offset: f32,
    width: f32,
    color: ColorRgba,
    style: BorderStyle,
    dash: Option<DashPattern>,
) {
    let (x0, y0, x1, y1) = (rect.x, rect.y, rect.x + rect.width, rect.y + rect.height);
    let (from, to, len) = match side {
        0 => ((x0, y0 + offset), (x1, y0 + offset), rect.width),
        1 => ((x1 - offset, y0), (x1 - offset, y1), rect.height),
        2 => ((x1, y1 - offset), (x0, y1 - offset), rect.width),
        _ => ((x0 + offset, y1), (x0 + offset, y0), rect.height),
    };
    out.push_str("<line");
    for (name, value) in [(" x1=\"", from.0), (" y1=\"", from.1), (" x2=\"", to.0), (" y2=\"", to.1)] {
        out.push_str(name);
        write_num(out, value);
        out.push('"');
    }
    write_stroke_attrs(out, color);
    out.push_str(" stroke-width=\"");
    write_num(out, width);
    out.push('"');
    write_dash_attrs(out, width, style, len, dash);
    out.push_str("/>");
}
