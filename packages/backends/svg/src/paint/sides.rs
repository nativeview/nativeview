//! Per-side borders: [`ResolvedBoxBorders`] whose sides differ in width, color, or style.
//!
//! Two independent pieces: a ring between the contour and its inner edge carries the four widths,
//! and one wedge per side, split along the miters, carries the colors and styles.

use core::array::from_fn;

use nativeview_abi::ColorRgba;
use nativeview_engine::{LayoutRect, PathVerb, emit_box_shape};
use nativeview_tables::shape::{BoxShape, CornerKind, ShapeFillRule};
use nativeview_tables::tables::{BorderStyle, CornerCurve, ResolvedBoxBorders};

use super::borders::{paint_border_rrect_styled, paint_border_shape_styled, write_styled_stroke};
use super::defs::{DefId, DefKind, DefRegistry};
use super::filter::expanded;
use super::primitives::{intern_path_clip, intern_shape_clip};
use super::writer::{
    Contour, Point, open_ref_group, roundoff, rrect_shape, safe_radius, sanitize_coord, write_pair,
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
    fn reverse(&mut self) {
        (self.a, self.b) = (self.b, self.a);
        self.normal = (-self.normal.0, -self.normal.1);
    }

    fn new(a: Point, b: Point, first: bool, paint: bool) -> Self {
        let (x, y) = (a.1 - b.1, b.0 - a.0);
        let len = x.hypot(y);
        Self { a, b, normal: (x / len, y / len), joint: None, first, paint, split: false }
    }

    fn meet(&mut self, (x, y): Point) {
        if self.normal.0 * y > self.normal.1 * x { self.joint = Some((x, y)); }
    }
}

/// Strictly monotone polar angle through exactly one revolution proves that a polygon
/// is simple. A pentagram has consistent turns too, but crosses the axis four times.
fn polygon_facing(ring: &[Edge]) -> Option<bool> {
    let last = ring.last()?;
    if !last.paint || last.b != ring[0].a { return None; }
    let points = ring.iter().map(|e| (f64::from(e.a.0), f64::from(e.a.1)));
    let (x, y) = points.clone().fold((0., 0.), |(x, y), (a, b)| (x + a, y + b));
    let n = points.len() as f64;
    let relative = |(a, b): (f64, f64)| (a - x / n, b - y / n);
    let mut prev = relative(points.clone().next_back()?);
    let (mut crossings, mut direction) = (0, None);
    for next in points.map(relative) {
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
    spans.clear();
    let overlaps = |[l, t, r, b]: Bounds, [x, y, u, v]: Bounds| l <= u && t <= v && r >= x && b >= y;
    let visit = |nodes: &[SpanNode], query, f: &mut dyn FnMut(usize)| {
        let mut i = 0;
        while let Some(node) = nodes.get(i) {
            i += 1;
            if !overlaps(query, node.bounds) { i = node.end; }
            else if node.end == i { f(node.edge); }
        }
    };
    edges.reserve(src.len());
    // Emit in contour order. Reuse the adjacent face through ordinary vertices,
    // but re-probe after a cut and wherever another chord could touch the vertex.
    let (mut cuts, mut face) = (Vec::new(), None);
    for (i, edge) in src.iter().enumerate().filter(|(_, e)| e.paint) {
        let [x, y, u, v] = coords(edge);
        let (dx, dy) = (u - x, v - y);
        if edge.first { face = None; }
        cuts.clear();
        // A rounded endpoint can miss a shared slanted chord by a few ulps.
        // Cut at its projection as well as at any true intersection.
        let (len, pad) = (dx.hypot(dy), f64::from(roundoff(edge.a).max(roundoff(edge.b))).max(1e-3));
        let [l, top, r, bottom] = bounds([x, y, u, v]);
        visit(&nodes, [l - pad, top - pad, r + pad, bottom + pad], &mut |j| {
            if i == j { return; }
            let [a, b, c, d] = coords(&src[j]);
            if j + 1 != i && overlaps([x - pad, y - pad, x + pad, y + pad], bounds([a, b, c, d])) { face = None; }
            let det = dx * (d - b) - dy * (c - a);
            let cross = |p: f64, q: f64| (p - x) * dy - (q - y) * dx;
            let mut project = |t| if t > EPS && t < 1. - EPS { cuts.push((t, false)) };
            for (p, q) in [(a, b), (c, d)] {
                if cross(p, q).abs() <= pad * len { project(((p - x) * dx + (q - y) * dy) / (len * len)); }
            }
            if det != 0. && (0.0..=1.0).contains(&(cross(a, b) / det)) {
                // Even a crossing within EPS of an endpoint can round to a distinct vertex.
                let t = ((a - x) * (d - b) - (b - y) * (c - a)) / det;
                if t > 0. && t < 1. { cuts.push((t, true)); }
            }
        });
        // Preserve the shared intersection when a projection would round to a different vertex.
        cuts.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        cuts.dedup_by(|later, first| {
            if later.0 - first.0 > EPS || (later.1 && first.1) { return false; }
            if later.1 { *first = *later; }
            true
        });
        let (mut prev, mut a) = (0., edge.a);
        for t in cuts.iter().map(|cut| cut.0).chain([1.]) {
            if t == prev { continue; }
            // Coincident chords can change winding by any amount, including zero.
            // Compare the two faces of this span independently of its neighbors.
            let [right, left] = *face.get_or_insert_with(|| {
                let mid = (t + prev) * 0.5;
                let shift = (EPS / len).min((t - prev) * 0.01);
                let (px, py, sx, sy) = (x + mid * dx, y + mid * dy, shift * dy, shift * dx);
                let mut winding = [0; 2];
                // Traverse the union of the two rays once, counting each hit independently.
                visit(&nodes, [px - sx.abs(), py - sy.abs(), px + sx.abs(), f64::INFINITY], &mut |j| {
                    let [l, top, r, bottom] = coords(&src[j]);
                    let hit = |x, y| i32::from((l > x) != (r > x) && y < top + (bottom - top) * ((x - l) / (r - l)));
                    let sign = if r > l { 1 } else { -1 };
                    winding[0] += sign * hit(px - sx, py + sy);
                    winding[1] += sign * hit(px + sx, py - sy);
                });
                winding.map(|w| if rule == ShapeFillRule::EvenOdd { w & 1 } else { w.abs() })
            });
            let b = if t == 1. { edge.b } else { face = None; ((x + t * dx) as f32, (y + t * dy) as f32) };
            // Equal depth on both sides is a canceled or internal seam with no inward pen.
            if a != b && left != right {
                let mut part = Edge { a, b, split: !cuts.is_empty(), ..*edge };
                if left > right { part.reverse(); }
                if right == 0 || left == 0 {
                    for (end, (x, y)) in [part.a, part.b].into_iter().enumerate() {
                        spans.push(([x, y, x, y].map(f64::from), 2 * edges.len() + end));
                    }
                }
                edges.push(part);
            }
            (prev, a) = (t, b);
        }
    }
    // Cluster exposed endpoints in the same index. Only rays share a vertex, leaving strips intact.
    nodes.clear();
    index_spans(&mut nodes, &mut spans);
    let mut ends = vec![[None; 2]; edges.len()];
    for ([x, y, ..], i) in spans {
        if ends[i / 2][i % 2].is_some() { continue; }
        let p = (x as f32, y as f32);
        let e = f64::from(roundoff(p));
        visit(&nodes, [x - e, y - e, x + e, y + e], &mut |j| { ends[j / 2][j % 2].get_or_insert(p); });
    }
    let mut rays = Vec::new();
    for (i, pair) in ends.into_iter().enumerate() {
        let [Some(a), Some(b)] = pair else { continue };
        if a == b { continue; }
        // Coincident rays must sort at the same angle even when the source normals differ by an ulp.
        let angle = |p: Point, q: Point| (q.1 - p.1).atan2(q.0 - p.0);
        rays.extend([(a, angle(a, b), true, i), (b, angle(b, a), false, i)]);
    }
    // With fill on the right, a filled sector runs clockwise from an outgoing
    // ray to the next incoming one. Only a sector wider than π needs a join.
    rays.sort_unstable_by(|a, b| a.partial_cmp(b).unwrap_or(core::cmp::Ordering::Equal));
    for vertex in rays.chunk_by(|a, b| a.0 == b.0) {
        for (&(_, _, out, i), &(_, _, next, j)) in vertex.iter().zip(vertex.iter().cycle().skip(1)) {
            if out && !next { let normal = edges[j].normal; edges[i].meet(normal); }
        }
    }
    // A cut with no change of pen or join needs no extra strip in the mask.
    edges.dedup_by(|e, prev| {
        if e.normal != prev.normal { return false; }
        if prev.b == e.a && e.joint.is_none() { prev.b = e.b; }
        else if e.b == prev.a && prev.joint.is_none() { prev.a = e.a; prev.joint = e.joint; }
        else { return false; }
        true
    });
    edges.shrink_to_fit();
}

fn classify_edges(edges: &mut Vec<Edge>, path: Contour<'_>) {
    let free = matches!(path.shape, BoxShape::RoundedPolygon(_) | BoxShape::Path(_));
    edges.clear();
    // A fill implicitly closes every open subpath. Only authored segments get pens.
    let (mut first, mut start, mut cur) = (true, (0., 0.), (0., 0.));
    let close = |edges: &mut Vec<Edge>, a, b| {
        if free && a != b { edges.push(Edge::new(a, b, false, false)); }
    };
    path.pieces(|verb, [_, _, _, b]| {
        if matches!(verb, PathVerb::MoveTo(..)) {
            close(edges, cur, start);
            (first, start, cur) = (true, b, b);
        } else if (cur.0 - b.0).hypot(cur.1 - b.1) >= 1e-4 {
            edges.push(Edge::new(cur, b, first, true));
            (first, cur) = (false, b);
        }
        if matches!(verb, PathVerb::Close) { first = true; }
    });
    close(edges, cur, start);
    // Overlapping simple rings of one orientation agree on the inward
    // side everywhere under nonzero fill. Even-odd only admits a single ring.
    let mut direction = None;
    if free {
        let rule = path.shape.fill_rule();
        let simple = edges.chunk_by(|_, e| !e.first).all(|ring| {
            let Some(right) = polygon_facing(ring) else { return false };
            direction.replace(right).is_none_or(|old| old == right && rule == ShapeFillRule::NonZero)
        });
        if !simple { return split_crossings(edges, rule); }
    }
    for ring in edges.chunk_by_mut(|_, e| !e.first) {
        if direction == Some(false) { ring.reverse(); ring.iter_mut().for_each(Edge::reverse); }
        for i in 0..ring.len() {
            let prev = ring[(i + ring.len() - 1) % ring.len()];
            if prev.b == ring[i].a { ring[i].meet(prev.normal); }
        }
    }
}

/// Ellipse support point in the inward normal direction. A single nonzero
/// radius reduces the same construction to a translation along that axis.
fn offset((x, y): Point, (rx, ry): Point) -> Point {
    let (u, v) = (x * rx, y * ry);
    let len = u.hypot(v);
    if len > 0. { (rx * (u / len), ry * (v / len)) } else { (0., 0.) }
}

fn radii([t, r, b, l]: [f32; 4], (x, y): Point) -> Point {
    let side = |n: f32, near: f32, far: f32| if n.abs() < 1e-3 { near.min(far) } else if n > 0. { near } else { far };
    (side(x, l, r), side(y, t, b))
}

// Use the writer's thousandth-pixel grid. Integer deltas between rounded
// endpoints preserve the original corners without accumulating rounding error.
fn grid(v: f32) -> i64 { (f64::from(sanitize_coord(v)) * 1000.).round() as i64 }

fn pen_point(out: &mut String, op: char, x: i64, y: i64) {
    out.push(op);
    nativeview_abi::num::write_i64(out, x);
    if y >= 0 { out.push(' '); }
    nativeview_abi::num::write_i64(out, y);
}

/// Only the inward sector bridges a reflex corner. Split at quadrant
/// boundaries because each quadrant may have different elliptical radii.
fn join(out: &mut String, p: Point, a: Point, b: Point, widths: [f32; 4]) {
    let axis = if a.0 * b.0 < 0. { Some((0., a.0.signum())) }
        else if a.1 * b.1 < 0. { Some((-a.1.signum(), 0.)) } else { None };
    if let Some(mid) = axis {
        join(out, p, a, mid, widths);
        join(out, p, mid, b, widths);
        return;
    }
    let pen = radii(widths, (a.0 + b.0, a.1 + b.1));
    if pen.0.min(pen.1) == 0. { return; }
    let ((x, y), (u, v)) = (offset(a, pen), offset(b, pen));
    pen_point(out, 'M', grid(p.0), grid(p.1));
    pen_point(out, 'L', grid(p.0 + x), grid(p.1 + y));
    pen_point(out, 'A', grid(pen.0), grid(pen.1));
    out.push_str(" 0 0 1");
    pen_point(out, ' ', grid(p.0 + u), grid(p.1 + v));
}

/// Wind every strip and join the same way, so one nonzero fill unites them.
fn sweep(out: &mut String, e: &Edge, widths: [f32; 4], coverage: f32) {
    let (a, b, n) = (e.a, e.b, e.normal);
    if let Some(prev) = e.joint { join(out, a, n, prev, widths); }
    let d = offset(n, radii(widths, n));
    if d == (0., 0.) { return; }
    // Cover the antialias fringe once, bounded by the thinnest opposing
    // border. At a crossing a zero-width side must remain entirely clear.
    let aa = if coverage > 0. || e.split { coverage } else { 0.25 };
    let scale = -aa / d.0.hypot(d.1);
    let outer = (d.0 * scale, d.1 * scale);
    let mut last = (0, 0);
    for (op, p, v) in [('M', a, outer), ('l', b, outer), ('l', b, d), ('l', a, d)] {
        let q = (grid(p.0 + v.0), grid(p.1 + v.1));
        pen_point(out, op, q.0 - last.0, q.1 - last.1);
        last = q;
    }
}

fn intern_pen_mask(
    defs: &mut DefRegistry, scratch: &mut Vec<Edge>, path: Contour<'_>, b: LayoutRect, widths: [f32; 4],
) -> DefId {
    let widths = widths.map(|w| (grid(w) as f64 / 1000.) as f32);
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
    defs.intern(DefKind::Mask, "<mask", |out| {
        out.push_str(" maskUnits=\"userSpaceOnUse\"");
        write_rect_attrs(out, expanded(b, 1.0));
        out.push_str("><path fill=\"#fff\" transform=\"scale(.001)\" d=\"");
        let coverage = widths.into_iter().fold(0.75, f32::min);
        for edge in edges { sweep(out, edge, widths, coverage); }
        out.push_str("\"/></mask>");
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
    rect: LayoutRect, radius: f32, borders: &ResolvedBoxBorders,
    shape: Option<&BoxShape>, curve: CornerCurve,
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
        } else {
            let mut line = |offset, width, dash| {
                let (x0, y0, x1, y1) = (rect.x, rect.y, rect.x + rect.width, rect.y + rect.height);
                let (from, to, len) = match i {
                    0 => ((x0, y0 + offset), (x1, y0 + offset), rect.width),
                    1 => ((x1 - offset, y0), (x1 - offset, y1), rect.height),
                    2 => ((x1, y1 - offset), (x0, y1 - offset), rect.width),
                    _ => ((x0 + offset, y1), (x0 + offset, y0), rect.height),
                };
                out.push_str("<line");
                let coords = [(" x1", from.0), (" y1", from.1), (" x2", to.0), (" y2", to.1)];
                write_values(out, coords.map(|(key, v)| (key, sanitize_coord(v))));
                write_styled_stroke(out, color, width, side.style, len, dash);
                out.push_str("/>");
            };
            if side.style == BorderStyle::Double {
                let band = width / 3.0;
                line(band * 0.5, band, None);
                line(width - band * 0.5, band, None);
            } else {
                line(width * 0.5, width, borders.dash);
            }
        }
        buffers.body.push_str("</g>");
    }
    for _ in 0..groups { buffers.body.push_str("</g>"); }
}

#[cfg(test)]
mod tests;
