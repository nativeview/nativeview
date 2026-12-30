//! Per-side borders: [`ResolvedBoxBorders`] whose sides differ in width, color, or style.
//!
//! Two independent pieces: a ring between the contour and its inner edge carries the four widths,
//! and one wedge per side, split along the miters, carries the colors and styles.

use core::array::from_fn;

use nativeview_abi::ColorRgba;
use nativeview_engine::{LayoutRect, PathVerb, emit_box_shape};
use nativeview_tables::shape::{BoxShape, CornerKind, PolyVertex, ShapeFillRule};
use nativeview_tables::tables::{BorderStyle, CornerCurve, DashPattern, ResolvedBoxBorders};

use super::borders::{paint_border_rrect_styled, paint_border_shape_styled, write_styled_stroke};
use super::defs::{DefId, DefKind, DefRegistry};
use super::filter::expanded;
use super::primitives::{intern_path_clip, intern_shape_clip};
use super::writer::{
    Contour, Point, open_ref_group, rrect_shape, safe_radius, sanitize_coord, write_pair, write_position,
    write_box_shape_subpath, write_fill_attrs, write_path_verb, write_rect_attrs,
    write_rect_subpath, write_rrect_element_open, write_values,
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
            if rx <= 0.0 || ry <= 0.0 { return (0.0, 0.0); }
            let (sx, sy) = (1.0 - wx.abs() / (rx * fit), 1.0 - wy.abs() / (ry * fit));
            if sx > 0.0 && sy > 0.0 { (sx, sy) } else { (0.0, 0.0) }
        });
        let mut reach = radii;
        emit_corners(rect, sh, |i, verb| {
            if let PathVerb::LineTo(x, y) = verb {
                let (((cx, cy), _), (rx, ry)) = (corners[i], radii[i]);
                if rx > 0.0 && ry > 0.0 {
                    let factor = ((x - cx).abs() / rx).max((y - cy).abs() / ry);
                    reach[i] = (rx * factor, ry * factor);
                }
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

/// A crossing-free chord of the clip. Store normals, so widths can change
/// without invalidating the geometry or replaying the winding calculation.
#[derive(Clone, Copy)]
pub(super) struct Edge {
    a: Point,
    b: Point,
    normal: Point,
    joint: Option<Point>,
    first: bool,
    paint: bool,
    split: bool,
}

impl Edge {
    fn new(a: Point, b: Point, right: bool, first: bool) -> Self {
        let (x, y) = (a.1 - b.1, b.0 - a.0);
        let length = if right { x.hypot(y) } else { -x.hypot(y) };
        Self { a, b, normal: (x / length, y / length), joint: None, first, paint: true, split: false }
    }
}

/// Strictly monotone polar angle through exactly one revolution proves that a polygon
/// is simple. A pentagram has consistent turns too, but crosses the axis four times.
fn polygon_facing(vertices: &[PolyVertex], rect: LayoutRect) -> Option<bool> {
    let at = |p: &PolyVertex| (f64::from(p.x.resolve(rect.width)), f64::from(p.y.resolve(rect.height)));
    let (x, y) = vertices.iter().map(at).fold((0., 0.), |(x, y), (a, b)| (x + a, y + b));
    let n = vertices.len() as f64;
    let relative = |(a, b): (f64, f64)| (a - x / n, b - y / n);
    let mut prev = relative(at(vertices.last()?));
    let (mut crossings, mut direction) = (0, None);
    for next in vertices.iter().map(at).map(relative) {
        let cross = prev.0 * next.1 - prev.1 * next.0;
        if cross == 0.0 || *direction.get_or_insert(cross > 0.0) != (cross > 0.0) { return None; }
        crossings += usize::from((prev.1 > 0.0) != (next.1 > 0.0));
        prev = next;
    }
    direction.filter(|_| crossings == 2)
}

/// A packed bounding volume hierarchy. Each internal node points past both
/// children, so a failed overlap test skips the subtree without a query stack.
type Bounds = [f64; 4];
struct SpanNode { bounds: Bounds, end: usize, edge: usize }

fn index_spans(nodes: &mut Vec<SpanNode>, spans: &mut [(Bounds, usize)]) {
    let Some(&(mut bounds, id)) = spans.first() else { return };
    for &([l, t, r, b], _) in &spans[1..] {
        bounds = [bounds[0].min(l), bounds[1].min(t), bounds[2].max(r), bounds[3].max(b)];
    }
    let pos = nodes.len();
    nodes.push(SpanNode { bounds, end: pos + 1, edge: id });
    if spans.len() == 1 { return; }
    let axis = usize::from(bounds[3] - bounds[1] > bounds[2] - bounds[0]);
    let center = |(b, _): &(Bounds, usize)| b[axis] + b[axis + 2];
    let mid = spans.len() / 2;
    spans.select_nth_unstable_by(mid, |a, b| center(a).total_cmp(&center(b)));
    index_spans(nodes, &mut spans[..mid]);
    index_spans(nodes, &mut spans[mid..]);
    nodes[pos].end = nodes.len();
}

fn split_crossings(edges: &mut Vec<Edge>, rule: ShapeFillRule) {
    const EPS: f64 = 1e-7;
    let coords = |e: &Edge| [e.a.0, e.a.1, e.b.0, e.b.1].map(f64::from);
    let bounds = |[x, y, u, v]: Bounds| [x.min(u), y.min(v), x.max(u), y.max(v)];
    let src = core::mem::take(edges);
    let mut nodes = Vec::with_capacity(src.len() * 2);
    let mut spans: Vec<_> = src.iter().enumerate().map(|(i, e)| (bounds(coords(e)), i)).collect();
    index_spans(&mut nodes, &mut spans);
    drop(spans);
    let visit = |[l, t, r, b]: Bounds, f: &mut dyn FnMut(usize, Bounds)| {
        let mut i = 0;
        while let Some(node) = nodes.get(i) {
            let [x, y, u, v] = node.bounds;
            i += 1;
            if l > u || t > v || r < x || b < y { i = node.end; }
            else if node.end == i { f(node.edge, coords(&src[node.edge])); }
        }
    };
    edges.reserve(src.len());
    // Emit in contour order. Reuse the adjacent face through ordinary vertices,
    // but re-probe after a cut and wherever another chord could touch the vertex.
    let (mut cuts, mut facing) = (Vec::new(), None);
    for (i, edge) in src.iter().enumerate().filter(|(_, e)| e.paint) {
        let [x, y, u, v] = coords(edge);
        let (dx, dy) = (u - x, v - y);
        if edge.first { facing = None; }
        cuts.clear();
        visit(bounds([x, y, u, v]), &mut |j, [a, b, c, d]| {
            if i == j { return; }
            if j + 1 != i && (a.min(c)..=a.max(c)).contains(&x) && (b.min(d)..=b.max(d)).contains(&y) {
                facing = None;
            }
            let det = dx * (d - b) - dy * (c - a);
            let s = ((a - x) * dy - (b - y) * dx) / det;
            let t = ((a - x) * (d - b) - (b - y) * (c - a)) / det;
            if (0.0..=1.0).contains(&s) && t > EPS && t < 1. - EPS { cuts.push(t); }
        });
        cuts.sort_unstable_by(f64::total_cmp);
        let (mut prev, mut a) = (0., edge.a);
        for t in cuts.iter().copied().chain([1.]) {
            if t - prev <= EPS { continue; }
            let right = *facing.get_or_insert_with(|| {
                let mid = (t + prev) * 0.5;
                let shift = (EPS / dx.hypot(dy)).min((t - prev) * 0.01);
                let (px, py) = (x + mid * dx - shift * dy, y + mid * dy + shift * dx);
                let mut winding = 0;
                visit([px, py, px, f64::INFINITY], &mut |_, [l, top, r, bottom]| {
                    if (l > px) != (r > px) && py < top + (bottom - top) * ((px - l) / (r - l)) {
                        winding += if r > l { 1 } else { -1 };
                    }
                });
                if rule == ShapeFillRule::EvenOdd { winding & 1 != 0 } else { winding != 0 }
            });
            let b = if t == 1. { edge.b } else { facing = None; ((x + t * dx) as f32, (y + t * dy) as f32) };
            if a != b {
                edges.push(Edge { split: !cuts.is_empty(), ..Edge::new(a, b, right, edge.first && a == edge.a) });
            }
            (prev, a) = (t, b);
        }
    }
}

fn classify_edges(edges: &mut Vec<Edge>, path: Contour<'_>) {
    let clockwise = match path.shape {
        BoxShape::RoundedPolygon(v) => polygon_facing(v, path.rect),
        BoxShape::Path(_) => None,
        _ => Some(true),
    };
    edges.clear();
    // A fill implicitly closes every open subpath. Only authored segments get pens.
    let (mut first, mut start, mut cur) = (true, (0., 0.), (0., 0.));
    let close = |edges: &mut Vec<Edge>, a, b| {
        if clockwise.is_none() && a != b { edges.push(Edge { paint: false, ..Edge::new(a, b, true, false) }); }
    };
    // Snap before looking for intersections. A relative endpoint just past the
    // start can cross the first chord, leaving a round cap on a microscopic cut.
    let near = |a: Point, b: Point| (a.0 - b.0).hypot(a.1 - b.1) < 1e-4;
    path.pieces(|verb, [_, _, _, b]| {
        if matches!(verb, PathVerb::MoveTo(..)) {
            close(edges, cur, start);
            (first, start, cur) = (true, b, b);
        } else {
            let b = if near(start, b) { start } else { b };
            if !near(cur, b) {
                edges.push(Edge::new(cur, b, clockwise.unwrap_or(true), first));
                (first, cur) = (false, b);
            }
            if matches!(verb, PathVerb::Close) { first = true; }
        }
    });
    close(edges, cur, start);
    if clockwise.is_none() { split_crossings(edges, path.shape.fill_rule()); }
    // A concave corner needs a round joint using both adjacent widths.
    let mut head = 0;
    for i in 0..edges.len() {
        let e = edges[i];
        if e.first { head = i; }
        let j = if i + 1 == edges.len() || edges[i + 1].first { head } else { i + 1 };
        let next = &mut edges[j];
        let (dx, dy) = (next.b.0 - next.a.0, next.b.1 - next.a.1);
        let (x, y) = e.normal;
        if e.b == next.a && x * dx + y * dy < -0.02 * dx.hypot(dy) {
            next.joint = Some((x + next.normal.0, y + next.normal.1));
        }
    }
}

/// A zero-radius axis degenerates the elliptical pen to a segment. Consistent
/// winding unites overlapping strips. Only the outer shape clips their reach.
fn sweep(out: &mut String, edge: &Edge, pen: Point) {
    let axes = |(x, y): Point| if pen.0 == 0. { (x, y) } else { (y, x) };
    let radius = pen.0.max(pen.1);
    let (a, b) = (axes(edge.a), axes(edge.b));
    let (l, r) = if a.0 <= b.0 { (a, b) } else { (b, a) };
    if l.0 == r.0 { return; }
    // Give the clip the outer AA coverage, except at crossings where even
    // subpixel overshoot lands in the opposite lobe.
    let bleed = if edge.split { 0. } else { 0.25 };
    let (lo, hi) = if axes(edge.normal).1 > 0. { (-bleed, radius) } else { (-radius, bleed) };
    for (verb, (u, v), offset) in [('M', l, lo), ('L', r, lo), ('L', r, hi), ('L', l, hi)] {
        let (x, y) = axes((u, v + offset));
        out.push(verb);
        write_pair(out, x, y);
    }
    out.push('Z');
}

fn intern_pen_mask(
    defs: &mut DefRegistry,
    scratch: &mut Vec<Edge>,
    path: Contour<'_>,
    b: LayoutRect,
    widths: [f32; 4],
) -> DefId {
    // Match the exact three decimals written by write_pair before changing units.
    let [wt, wr, wb, wl] = widths.map(|w| ((f64::from(sanitize_coord(w)) * 1000.).round() / 1000.) as f32);
    let edges = if let Some(slot) = path.facing() {
        slot.get_or_init(|| {
            let mut edges = Vec::new();
            classify_edges(&mut edges, path);
            edges
        })
    } else {
        classify_edges(scratch, path);
        &*scratch
    };
    let side = |n: f32, near: f32, far: f32| if n.abs() < 1e-3 { near.min(far) } else if n > 0. { near } else { far };
    let pen_of = |(x, y): Point| (side(x, wl, wr), side(y, wt, wb));
    let pens = [(wl, wt), (wr, wt), (wr, wb), (wl, wb)];
    defs.intern(DefKind::Mask, "<mask", |out| {
        out.push_str(" maskUnits=\"userSpaceOnUse\"");
        write_rect_attrs(out, expanded(b, 1.0));
        out.push('>');
        for (i, pen) in pens.into_iter().enumerate() {
            if pen == (0., 0.) || pens[..i].contains(&pen) { continue; }
            let mark = out.len();
            if pen.0.min(pen.1) == 0.0 {
                out.push_str("<path fill=\"#fff\" d=\"");
                let start = out.len();
                for e in edges.iter().filter(|e| pen_of(e.normal) == pen) { sweep(out, e, pen); }
                if out.len() == start { out.truncate(mark); } else { out.push_str("\"/>"); }
                continue;
            }
            // Keep the origin near the visible end, even when the box spans
            // the entire coordinate range. Clip before converting to pen units.
            let (ox, oy) = (b.x.max(0.), b.y.max(0.));
            let local = |(x, y): Point| ((sanitize_coord(x) - ox) / pen.0, (sanitize_coord(y) - oy) / pen.1);
            out.push_str("<path transform=\"translate(");
            write_pair(out, ox, oy);
            out.push_str(") scale(");
            write_pair(out, pen.0, pen.1);
            out.push_str(")\" d=\"");
            let start = out.len();
            let mut last = None;
            let point = |out: &mut String, op, (x, y)| { out.push(op); write_position(out, x, y); };
            for e in edges {
                if e.joint.map(pen_of) == Some(pen) {
                    let (x, y) = local(e.a);
                    point(out, 'M', (x, y));
                    point(out, 'L', (x + 0.002, y));
                    last = None;
                }
                if pen_of(e.normal) != pen { last = None; continue; }
                if e.first || last != Some(e.a) { point(out, 'M', local(e.a)); }
                point(out, 'L', local(e.b));
                last = Some(e.b);
            }
            if out.len() == start { out.truncate(mark); continue; }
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
            // With no neighbor the entire cut, including its inner end, lies outside the
            // clip. Unclipped sharp wedges (bleed == 0) must end exactly on the box.
            let extend = |width: f32, pos: f32| if width == 0.0 && bleed > 0.0 { -1.0 } else { pos };
            let miter = if w == 0.0 { ey / h } else if h == 0.0 { ex / w } else { (ex / w).min(ey / h) };
            let edge = |t| at(i, (extend(w, w * t), extend(h, h * t)));
            [edge(-bleed), edge(miter), at(i, (ex, ey))]
        };
        let ([a0, a1, a2], [b0, b1, b2]) = (corner(side), corner((side + 1) % 4));
        let mut last = a1;
        for (i, p) in [a0, b0, b1, b2, a2, a1].into_iter().enumerate() {
            if i > 0 && (p == last || (i == 4 && p == a1)) { continue; }
            last = p;
            out.push(if i == 0 { 'M' } else { 'L' });
            write_pair(out, p.0, p.1);
        }
        out.push('Z');
    }
}

pub(crate) fn paint_box_borders(
    buffers: &mut super::SvgDocumentBuffers,
    rect: LayoutRect,
    radius: f32,
    borders: &ResolvedBoxBorders,
    shape: Option<&BoxShape>,
    curve: CornerCurve,
) {
    if !rect.is_finite_non_empty() || !borders.has_visible_border() { return; }
    let shape = shape.filter(|s| !s.is_none());
    let (defs, out) = (&mut buffers.defs, &mut buffers.body);
    let sides = &borders.sides;
    let widths = sides.map(|s| if s.style == BorderStyle::None { 0.0 } else { safe_radius(s.width) });
    let r = safe_radius(radius).min(rect.width * 0.5).min(rect.height * 0.5);
    let sharp = shape.is_none() && r <= 0.01;
    let rounded = rrect_shape(r, curve);
    let sh = shape.unwrap_or(&rounded);
    let path = buffers.contours.contour(rect, sh, 0.0);
    let Some(b) = path.bounds().filter(|b| b.is_finite_non_empty()) else { return };
    let pad = if matches!(sh, BoxShape::Path(_)) { widths.into_iter().fold(0.0, f32::max) * 0.5 } else { 0.0 };
    buffers.scopes.filters.include(expanded(super::writer::sanitize_rect(b), pad));
    if borders.is_uniform_border() {
        let (width, color, style) = (widths[0], ColorRgba::from(sides[0].color), sides[0].style);
        if let Some(sh) = shape {
            paint_border_shape_styled(buffers, rect, sh, width, 0.0, color, style, borders.dash);
        } else {
            paint_border_rrect_styled(out, rect, radius, width, color, curve, style, borders.dash);
        }
        return;
    }
    let solid = |i: usize| widths[i] > 0.0 && (sides[i].style == BorderStyle::Solid || (sides[i].style == BorderStyle::Double && widths[i] < 1.5));
    let Some(lead) = (0..4).find(|&i| widths[i] > 0.0) else { return };
    let one_color = (0..4).all(|i| widths[i] == 0.0 || (solid(i) && sides[i].color == sides[lead].color));

    let (mut groups, mut reach) = (0, None);
    if !sharp {
        let inner = InnerEdge::new(rect, sh, b, widths);
        reach = inner.as_ref().map(|edge| edge.reach);
        if inner.as_ref().is_none_or(|edge| edge.protrudes) {
            let outer = if inner.is_some() {
                intern_shape_clip(defs, path)
            } else {
                intern_path_clip(defs, sh, |out| {
                    let mut first = true;
                    path.pieces(|v, _| write_path_verb(out, v, &mut first));
                })
            }.0;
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
                let ring = intern_pen_mask(defs, &mut buffers.edges, path, b, widths);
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
        let (defs, out) = (&mut buffers.defs, &mut buffers.body);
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
            paint_border_shape_styled(buffers, rect, sh, width, 0.0, color, side.style, borders.dash);
        } else if side.style == BorderStyle::Double {
            let band = width / 3.0;
            write_side_line(out, rect, i, band * 0.5, band, color, side.style, None);
            write_side_line(out, rect, i, width - band * 0.5, band, color, side.style, None);
        } else {
            write_side_line(out, rect, i, width * 0.5, width, color, side.style, borders.dash);
        }
        buffers.body.push_str("</g>");
    }
    for _ in 0..groups { buffers.body.push_str("</g>"); }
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
    let coords = [(" x1", from.0), (" y1", from.1), (" x2", to.0), (" y2", to.1)];
    write_values(out, coords.map(|(key, v)| (key, sanitize_coord(v))));
    write_styled_stroke(out, color, width, style, len, dash);
    out.push_str("/>");
}
