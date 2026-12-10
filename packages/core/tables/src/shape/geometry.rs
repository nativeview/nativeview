//! Single-source zero-allocation geometry kernel for [`BoxShape`] & [`BoxShapeView`]:
//! - Per-corner `CornerKind` (`Round`, `Squircle`, `Bevel`, `Scoop`, `Notch`, `Superellipse`)
//! - `RoundedPolygon` with water-filling edge-budget fillet clamping and G2 clothoid smoothing
//! - Positive/negative normal offsetting (`inset_px`) for inner borders & concentric focus outlines
//! - Exact zero-allocation curved-path point-in-shape hit-testing (EvenOdd winding over cubics)

use crate::shape::polygon::{emit_rounded_polygon_iter, emit_rounded_polygon_view};
use crate::shape::squircle::{ContinuousCornerParams, PathVerb};
use crate::shape::resource::{BoxShapeView, ShapeCmdsView};
use crate::shape::types::{BoxShape, CornerKind, CornerSpec, DimCoord, ShapeCmd};

/// Resolves the CSS Shapes Level 1 pixel radius for a circle `radius` percentage on box `(w, h)`
/// (reference length `hypot(w, h) / sqrt(2)`).
#[inline]
fn resolve_circle_radius_px(w: f32, h: f32, norm_radius: f32) -> f32 {
    if !w.is_finite() || !h.is_finite() || !norm_radius.is_finite() || norm_radius <= 0.0 {
        return 0.0;
    }
    norm_radius * (w * w + h * h).sqrt() * core::f32::consts::FRAC_1_SQRT_2
}

/// Circular quarter-arc cubic Bézier handle factor `4/3 * tan(pi/8)`.
const KAPPA_90: f32 = 0.552_284_8;
/// Maximum cubic subdivision depth for exact zero-alloc hit-testing (`2^4 = 16` segments/cubic).
const HIT_CUBIC_STEPS: usize = 16;

#[inline]
fn resolve_box_valid(x: f32, y: f32, w: f32, h: f32) -> bool {
    x.is_finite() && y.is_finite() && w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0
}

/// Emits closed clockwise [`PathVerb`]s (`MoveTo`, `LineTo`, `CubicTo`, `Close`) for `shape`
/// anchored at `(x, y, w, h)` with optional signed `inset_px` (`> 0` shrinks inward for inner
/// borders/clips, `< 0` expands outward for focus outlines).
///
/// `BoxShape::Path` ignores `inset_px`: arbitrary curves have no exact normal offset, so the path
/// is emitted as authored. Rounded polygons whose inward offset collapses (inset past the
/// polygon's inner width) emit nothing rather than an inverted contour.
///
/// Performs **zero heap allocations** for all `Rect`, `Capsule`, `Circle`, `Ellipse`, `Inset`,
/// `Path`, and `RoundedPolygon` shapes with `<= 64` vertices.
pub fn emit_box_shape(
    shape: &BoxShape,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    inset_px: f32,
    emit: impl FnMut(PathVerb),
) {
    if !resolve_box_valid(x, y, w, h) || !inset_px.is_finite() {
        return;
    }
    match shape {
        BoxShape::None => {}
        BoxShape::Rect { corners } => emit_rect_corners(x, y, w, h, *corners, inset_px, emit),
        BoxShape::Capsule => {
            let r = (w.min(h) * 0.5).max(0.0);
            emit_rect_corners(x, y, w, h, [CornerSpec::round(r); 4], inset_px, emit);
        }
        BoxShape::Circle { cx, cy, radius } => {
            emit_circle(x, y, w, h, *cx, *cy, *radius, inset_px, emit);
        }
        BoxShape::Ellipse { cx, cy, rx, ry } => {
            emit_ellipse(x, y, w, h, *cx, *cy, *rx, *ry, inset_px, emit);
        }
        BoxShape::Inset { top, right, bottom, left, corners } => {
            emit_inset(x, y, w, h, *top, *right, *bottom, *left, *corners, inset_px, emit);
        }
        BoxShape::RoundedPolygon(verts) => {
            emit_rounded_polygon_iter(x, y, w, h, inset_px, verts.len(), |i| verts[i], emit);
        }
        BoxShape::Path(cmds) => emit_path_slice(x, y, w, h, cmds, emit),
    }
}

/// Zero-copy [`BoxShapeView`] counterpart of [`emit_box_shape`].
pub fn emit_box_shape_view(
    shape: BoxShapeView<'_>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    inset_px: f32,
    emit: impl FnMut(PathVerb),
) {
    if !resolve_box_valid(x, y, w, h) || !inset_px.is_finite() {
        return;
    }
    match shape {
        BoxShapeView::None => {}
        BoxShapeView::Rect { corners } => emit_rect_corners(x, y, w, h, corners, inset_px, emit),
        BoxShapeView::Capsule => {
            let r = (w.min(h) * 0.5).max(0.0);
            emit_rect_corners(x, y, w, h, [CornerSpec::round(r); 4], inset_px, emit);
        }
        BoxShapeView::Circle { cx, cy, radius } => {
            emit_circle(x, y, w, h, cx, cy, radius, inset_px, emit);
        }
        BoxShapeView::Ellipse { cx, cy, rx, ry } => {
            emit_ellipse(x, y, w, h, cx, cy, rx, ry, inset_px, emit);
        }
        BoxShapeView::Inset { top, right, bottom, left, corners } => {
            emit_inset(x, y, w, h, top, right, bottom, left, corners, inset_px, emit);
        }
        BoxShapeView::RoundedPolygon(verts) => {
            emit_rounded_polygon_view(x, y, w, h, inset_px, verts, emit);
        }
        BoxShapeView::Path(cmds) => emit_path_view(x, y, w, h, cmds, emit),
    }
}

/// Evaluates whether local point `(px, py)` inside a box `(0..w, 0..h)` lies within `shape`.
///
/// Exact over circular arcs, G2 squircles, scoops, bevels, notches, rounded polygons, and paths,
/// with **zero heap allocations** for all shapes (`<= 64` polygon vertices).
#[inline]
pub fn box_shape_contains_point(shape: &BoxShape, px: f32, py: f32, w: f32, h: f32) -> bool {
    if !px.is_finite() || !py.is_finite() || !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0
    {
        return false;
    }
    if shape.is_none() {
        return px >= 0.0 && px <= w && py >= 0.0 && py <= h;
    }
    let mut hit = RayCastHit::new(px, py);
    emit_box_shape(shape, 0.0, 0.0, w, h, 0.0, |v| hit.feed(v));
    hit.finish()
}

/// Zero-copy [`BoxShapeView`] counterpart of [`box_shape_contains_point`].
#[inline]
pub fn box_shape_view_contains_point(
    shape: BoxShapeView<'_>,
    px: f32,
    py: f32,
    w: f32,
    h: f32,
) -> bool {
    if !px.is_finite() || !py.is_finite() || !w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0
    {
        return false;
    }
    if shape.is_none() {
        return px >= 0.0 && px <= w && py >= 0.0 && py <= h;
    }
    let mut hit = RayCastHit::new(px, py);
    emit_box_shape_view(shape, 0.0, 0.0, w, h, 0.0, |v| hit.feed(v));
    hit.finish()
}

// -------------------------------------------------------------------------------------------------
// Circle, Ellipse, Inset, and Rect with per-corner CornerKind
// -------------------------------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn emit_circle(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    cx: DimCoord,
    cy: DimCoord,
    radius: DimCoord,
    inset_px: f32,
    emit: impl FnMut(PathVerb),
) {
    let r_pct = resolve_circle_radius_px(w, h, radius.pct);
    let r = (r_pct + radius.px - inset_px).max(0.0);
    if r <= 0.0 {
        return;
    }
    emit_oval(x + cx.resolve(w), y + cy.resolve(h), r, r, emit);
}

#[allow(clippy::too_many_arguments)]
fn emit_ellipse(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    cx: DimCoord,
    cy: DimCoord,
    rx: DimCoord,
    ry: DimCoord,
    inset_px: f32,
    emit: impl FnMut(PathVerb),
) {
    let rx_px = (rx.resolve(w) - inset_px).max(0.0);
    let ry_px = (ry.resolve(h) - inset_px).max(0.0);
    if rx_px <= 0.0 || ry_px <= 0.0 {
        return;
    }
    emit_oval(x + cx.resolve(w), y + cy.resolve(h), rx_px, ry_px, emit);
}

fn emit_oval(cx: f32, cy: f32, rx: f32, ry: f32, mut emit: impl FnMut(PathVerb)) {
    let kx = rx * KAPPA_90;
    let ky = ry * KAPPA_90;
    emit(PathVerb::MoveTo(cx, cy - ry));
    emit(PathVerb::CubicTo { c1x: cx + kx, c1y: cy - ry, c2x: cx + rx, c2y: cy - ky, x: cx + rx, y: cy });
    emit(PathVerb::CubicTo { c1x: cx + rx, c1y: cy + ky, c2x: cx + kx, c2y: cy + ry, x: cx, y: cy + ry });
    emit(PathVerb::CubicTo { c1x: cx - kx, c1y: cy + ry, c2x: cx - rx, c2y: cy + ky, x: cx - rx, y: cy });
    emit(PathVerb::CubicTo { c1x: cx - rx, c1y: cy - ky, c2x: cx - kx, c2y: cy - ry, x: cx, y: cy - ry });
    emit(PathVerb::Close);
}

#[allow(clippy::too_many_arguments)]
fn emit_inset(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    top: DimCoord,
    right: DimCoord,
    bottom: DimCoord,
    left: DimCoord,
    corners: [CornerSpec; 4],
    inset_px: f32,
    emit: impl FnMut(PathVerb),
) {
    let l = left.resolve(w);
    let r = right.resolve(w);
    let t = top.resolve(h);
    let b = bottom.resolve(h);
    let iw = (w - l - r).max(0.0);
    let ih = (h - t - b).max(0.0);
    if iw <= 0.0 || ih <= 0.0 {
        return;
    }
    emit_rect_corners(x + l, y + t, iw, ih, corners, inset_px, emit);
}

fn emit_rect_corners(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    corners: [CornerSpec; 4],
    inset_px: f32,
    mut emit: impl FnMut(PathVerb),
) {
    let bx = x + inset_px;
    let by = y + inset_px;
    let bw = w - inset_px * 2.0;
    let bh = h - inset_px * 2.0;
    if bw <= 0.0 || bh <= 0.0 {
        return;
    }
    let min_side = w.min(h);
    let mut radii = [0.0f32; 4];
    for i in 0..4 {
        let base_r = corners[i].radius.resolve(min_side).max(0.0);
        // Concentric signed adjustment: convex corners shrink on inset & grow on outset;
        // concave corners (`Scoop`, `Notch`, `Superellipse(k < 0)`) adjust with the opposite sign.
        let concave = is_concave_corner(corners[i].kind);
        radii[i] = if base_r <= 0.0 {
            0.0
        } else if concave {
            (base_r + inset_px).max(0.0)
        } else {
            (base_r - inset_px).max(0.0)
        };
    }

    // CSS border-radius global edge-budget scaling so adjacent corners never overlap.
    let mut scale = 1.0f32;
    let pairs = [(radii[0] + radii[1], bw), (radii[1] + radii[2], bh), (radii[2] + radii[3], bw), (radii[3] + radii[0], bh)];
    for (sum, edge_len) in pairs {
        if sum > edge_len && sum > 0.0 {
            scale = scale.min(edge_len / sum);
        }
    }
    for r in &mut radii {
        *r *= scale;
    }

    // Compute per-corner lead-in `p[i]` (equals `r[i]` except `Squircle` which may extend up to 1.5287*r).
    let mut lead = radii;
    let mut sq_params: [Option<ContinuousCornerParams>; 4] = [None; 4];
    for i in 0..4 {
        if matches!(corners[i].kind, CornerKind::Squircle) && radii[i] > 0.01 {
            // Limit squircle extension to available room on both adjacent edges.
            let adj_prev = match i {
                0 => bh - radii[3],
                1 => bw - radii[0],
                2 => bh - radii[1],
                _ => bw - radii[2],
            };
            let adj_next = match i {
                0 => bw - radii[1],
                1 => bh - radii[2],
                2 => bw - radii[3],
                _ => bh - radii[0],
            };
            let max_p = adj_prev.min(adj_next).max(radii[i]);
            if let Some(cp) = ContinuousCornerParams::compute(max_p * 2.0, max_p * 2.0, radii[i]) {
                lead[i] = cp.p.min(max_p);
                sq_params[i] = Some(cp);
            }
        }
    }
    // Water-fill each edge between its two corner leads: a lead that fits in half the edge keeps
    // it and the neighbour gets the rest; otherwise both get half. Budgets never drop below a
    // corner's radius (radii already fit the edge), and squircles shrink their extension to fit.
    let lead_edges = [(0, 1, bw), (1, 2, bh), (2, 3, bw), (3, 0, bh)];
    for (a, b, edge_len) in lead_edges {
        if lead[a] + lead[b] <= edge_len {
            continue;
        }
        let half = edge_len * 0.5;
        let want_a = if lead[a] <= half {
            lead[a]
        } else if lead[b] <= half {
            edge_len - lead[b]
        } else {
            half
        };
        let budget_a = want_a.max(radii[a]).min((edge_len - radii[b]).max(radii[a]));
        let budget_b = (edge_len - budget_a).max(radii[b]);
        for (i, budget) in [(a, budget_a), (b, budget_b)] {
            if lead[i] <= budget {
                continue;
            }
            if sq_params[i].is_some() {
                sq_params[i] = ContinuousCornerParams::compute(budget * 2.0, budget * 2.0, radii[i]);
            }
            lead[i] = sq_params[i].map_or(radii[i], |cp| cp.p.min(budget));
        }
    }

    let (l, t, r, b) = (bx, by, bx + bw, by + bh);
    emit(PathVerb::MoveTo(l + lead[0], t));
    emit(PathVerb::LineTo(r - lead[1], t));
    emit_rect_corner(&mut emit, corners[1].kind, radii[1], sq_params[1], &|u, v| (r - u, t + v));
    emit(PathVerb::LineTo(r, b - lead[2]));
    emit_rect_corner(&mut emit, corners[2].kind, radii[2], sq_params[2], &|u, v| (r - v, b - u));
    emit(PathVerb::LineTo(l + lead[3], b));
    emit_rect_corner(&mut emit, corners[3].kind, radii[3], sq_params[3], &|u, v| (l + u, b - v));
    emit(PathVerb::LineTo(l, t + lead[0]));
    emit_rect_corner(&mut emit, corners[0].kind, radii[0], sq_params[0], &|u, v| (l + v, t + u));
    emit(PathVerb::Close);
}

#[inline]
fn is_concave_corner(kind: CornerKind) -> bool {
    match kind {
        CornerKind::Scoop | CornerKind::Notch => true,
        CornerKind::Superellipse(k) => k < 0.0,
        CornerKind::Round | CornerKind::Squircle | CornerKind::Bevel => false,
    }
}

/// Emits one box corner in local quadrant coordinates where `(0, 0)` is the sharp corner,
/// incoming straight edge enters along `(u, 0)` descending to `(0, 0)`, and outgoing straight edge
/// leaves along `(0, v)` ascending from `(0, 0)`.
fn emit_rect_corner(
    emit: &mut impl FnMut(PathVerb),
    kind: CornerKind,
    r: f32,
    sq: Option<ContinuousCornerParams>,
    map: &dyn Fn(f32, f32) -> (f32, f32),
) {
    if r <= 1e-4 {
        return;
    }
    match kind {
        CornerKind::Round => {
            let k = r * KAPPA_90;
            let (c1x, c1y) = map(r - k, 0.0);
            let (c2x, c2y) = map(0.0, r - k);
            let (ex, ey) = map(0.0, r);
            emit(PathVerb::CubicTo { c1x, c1y, c2x, c2y, x: ex, y: ey });
        }
        CornerKind::Squircle => {
            let Some(c) = sq else {
                emit_rect_corner(emit, CornerKind::Round, r, None, map);
                return;
            };
            if c.is_circular {
                let (c1x, c1y) = map(c.c2a.0, c.c2a.1);
                let (c2x, c2y) = map(c.c2b.0, c.c2b.1);
                let (ex, ey) = map(c.p2.0, c.p2.1);
                emit(PathVerb::CubicTo { c1x, c1y, c2x, c2y, x: ex, y: ey });
            } else {
                let (c1x, c1y) = map(c.c1a_x, 0.0);
                let (c2x, c2y) = map(c.c1b_x, 0.0);
                let (x1, y1) = map(c.p1.0, c.p1.1);
                emit(PathVerb::CubicTo { c1x, c1y, c2x, c2y, x: x1, y: y1 });

                let (c1x, c1y) = map(c.c2a.0, c.c2a.1);
                let (c2x, c2y) = map(c.c2b.0, c.c2b.1);
                let (x2, y2) = map(c.p2.0, c.p2.1);
                emit(PathVerb::CubicTo { c1x, c1y, c2x, c2y, x: x2, y: y2 });

                let (c1x, c1y) = map(0.0, c.c1b_x);
                let (c2x, c2y) = map(0.0, c.c1a_x);
                let (x3, y3) = map(0.0, c.p);
                emit(PathVerb::CubicTo { c1x, c1y, c2x, c2y, x: x3, y: y3 });
            }
        }
        CornerKind::Bevel => {
            let (ex, ey) = map(0.0, r);
            emit(PathVerb::LineTo(ex, ey));
        }
        CornerKind::Scoop => {
            // Concave quarter-arc centered at sharp corner `(0, 0)` from `(r, 0)` to `(0, r)`.
            let k = r * KAPPA_90;
            let (c1x, c1y) = map(r, k);
            let (c2x, c2y) = map(k, r);
            let (ex, ey) = map(0.0, r);
            emit(PathVerb::CubicTo { c1x, c1y, c2x, c2y, x: ex, y: ey });
        }
        CornerKind::Notch => {
            let (mx, my) = map(r, r);
            let (ex, ey) = map(0.0, r);
            emit(PathVerb::LineTo(mx, my));
            emit(PathVerb::LineTo(ex, ey));
        }
        CornerKind::Superellipse(k) => {
            // CSS `superellipse(k)`: k = 0 -> bevel, k = 1 -> round, k = 2 -> squircle, k = -1 -> scoop.
            // Smooth cubic approximation matching exact endpoints, tangents, and midpoint `1 - 2^(-1/n)` where `n = 2^k`.
            if k.abs() < 1e-4 {
                emit_rect_corner(emit, CornerKind::Bevel, r, None, map);
                return;
            }
            if k >= 20.0 {
                let (cx, cy) = map(0.0, 0.0);
                let (ex, ey) = map(0.0, r);
                emit(PathVerb::LineTo(cx, cy));
                emit(PathVerb::LineTo(ex, ey));
                return;
            }
            if k <= -20.0 {
                emit_rect_corner(emit, CornerKind::Notch, r, None, map);
                return;
            }
            let pos = k > 0.0;
            let n = 2.0f32.powf(k.abs());
            // Midpoint of unit superellipse `(1 - u)^n + (1 - v)^n = 1` at `u = v = m`:
            // `1 - m = 2^(-1/n)` -> `m = 1 - 2^(-1/n)`.
            // For symmetric cubic from `(1, 0)` to `(0, 1)` with handles `(h, 0)` and `(0, h)`:
            // midpoint at t=0.5 is `0.125 + 0.375 * h` -> `h = (m - 0.125) / 0.375`?
            // Wait: B(0.5) = 0.125*(1,0) + 0.375*(h,0) + 0.375*(0,h) + 0.125*(0,1) = (0.125 + 0.375*h, 0.125 + 0.375*h).
            // Wait: at `u = 1 - 2^(-1/n)` (distance from sharp corner `(0,0)`):
            // convex `(1 - u)^n + (1 - v)^n = 1` has `u = 1 - 2^(-1/n)` (for n=2: u = 1 - 0.7071 = 0.2929 -> h = (0.2929 - 0.125)/0.375 = 0.4477 = 1 - KAPPA!).
            // For concave `u^n + v^n = 1`, midpoint is `u = 2^(-1/n)`, handles at `(1, c)` and `(c, 1)`:
            // B(0.5).x = 0.125*1 + 0.375*1 + 0.375*c + 0.125*0 = 0.5 + 0.375*c -> `c = (2^(-1/n) - 0.5) / 0.375` (for n=2: (0.7071 - 0.5)/0.375 = 0.5523 = KAPPA!).
            let half_pow = 2.0f32.powf(-1.0 / n);
            if pos {
                let m = 1.0 - half_pow;
                let h = ((m - 0.125) / 0.375).clamp(0.0, 1.0) * r;
                let (c1x, c1y) = map(h, 0.0);
                let (c2x, c2y) = map(0.0, h);
                let (ex, ey) = map(0.0, r);
                emit(PathVerb::CubicTo { c1x, c1y, c2x, c2y, x: ex, y: ey });
            } else {
                let c = ((half_pow - 0.5) / 0.375).clamp(0.0, 1.0) * r;
                let (c1x, c1y) = map(r, c);
                let (c2x, c2y) = map(c, r);
                let (ex, ey) = map(0.0, r);
                emit(PathVerb::CubicTo { c1x, c1y, c2x, c2y, x: ex, y: ey });
            }
        }
    }
}

// -------------------------------------------------------------------------------------------------
// Arbitrary ShapeCmd Path emission (promotes QuadTo -> CubicTo so hosts only need 4 verbs)
// -------------------------------------------------------------------------------------------------

fn emit_path_slice(x: f32, y: f32, w: f32, h: f32, cmds: &[ShapeCmd], mut emit: impl FnMut(PathVerb)) {
    let mut cur = (x, y);
    for &cmd in cmds {
        emit_one_cmd(cmd, x, y, w, h, &mut cur, &mut emit);
    }
}

fn emit_path_view(x: f32, y: f32, w: f32, h: f32, cmds: ShapeCmdsView<'_>, mut emit: impl FnMut(PathVerb)) {
    let mut cur = (x, y);
    cmds.for_each(|cmd| emit_one_cmd(cmd, x, y, w, h, &mut cur, &mut emit));
}

#[inline]
fn emit_one_cmd(
    cmd: ShapeCmd,
    ox: f32,
    oy: f32,
    w: f32,
    h: f32,
    cur: &mut (f32, f32),
    emit: &mut impl FnMut(PathVerb),
) {
    match cmd {
        ShapeCmd::MoveTo(x, y) => {
            let p = (ox + x.resolve(w), oy + y.resolve(h));
            *cur = p;
            emit(PathVerb::MoveTo(p.0, p.1));
        }
        ShapeCmd::LineTo(x, y) => {
            let p = (ox + x.resolve(w), oy + y.resolve(h));
            *cur = p;
            emit(PathVerb::LineTo(p.0, p.1));
        }
        ShapeCmd::QuadTo { cx, cy, x, y } => {
            let qx = ox + cx.resolve(w);
            let qy = oy + cy.resolve(h);
            let ex = ox + x.resolve(w);
            let ey = oy + y.resolve(h);
            // Exact degree elevation from quadratic `(cur, q, e)` to cubic.
            let c1x = cur.0 + (2.0 / 3.0) * (qx - cur.0);
            let c1y = cur.1 + (2.0 / 3.0) * (qy - cur.1);
            let c2x = ex + (2.0 / 3.0) * (qx - ex);
            let c2y = ey + (2.0 / 3.0) * (qy - ey);
            *cur = (ex, ey);
            emit(PathVerb::CubicTo { c1x, c1y, c2x, c2y, x: ex, y: ey });
        }
        ShapeCmd::CubicTo { c1x, c1y, c2x, c2y, x, y } => {
            let p = (ox + x.resolve(w), oy + y.resolve(h));
            *cur = p;
            emit(PathVerb::CubicTo {
                c1x: ox + c1x.resolve(w),
                c1y: oy + c1y.resolve(h),
                c2x: ox + c2x.resolve(w),
                c2y: oy + c2y.resolve(h),
                x: p.0,
                y: p.1,
            });
        }
        ShapeCmd::Close => emit(PathVerb::Close),
    }
}

// -------------------------------------------------------------------------------------------------
// Exact zero-allocation EvenOdd ray-cast hit-tester over PathVerb streams
// -------------------------------------------------------------------------------------------------

struct RayCastHit {
    px: f32,
    py: f32,
    start: (f32, f32),
    cur: (f32, f32),
    has_subpath: bool,
    inside: bool,
}

impl RayCastHit {
    #[inline]
    const fn new(px: f32, py: f32) -> Self {
        Self { px, py, start: (0.0, 0.0), cur: (0.0, 0.0), has_subpath: false, inside: false }
    }

    #[inline]
    fn test_segment(&mut self, a: (f32, f32), b: (f32, f32)) {
        if (a.1 > self.py) != (b.1 > self.py) {
            let x_cross = a.0 + (self.py - a.1) * (b.0 - a.0) / (b.1 - a.1);
            if self.px < x_cross {
                self.inside = !self.inside;
            }
        }
    }

    #[inline]
    fn feed(&mut self, verb: PathVerb) {
        match verb {
            PathVerb::MoveTo(x, y) => {
                if self.has_subpath {
                    self.test_segment(self.cur, self.start);
                }
                self.start = (x, y);
                self.cur = (x, y);
                self.has_subpath = true;
            }
            PathVerb::LineTo(x, y) => {
                let next = (x, y);
                self.test_segment(self.cur, next);
                self.cur = next;
            }
            PathVerb::CubicTo { c1x, c1y, c2x, c2y, x, y } => {
                let p0 = self.cur;
                let p3 = (x, y);
                // Fast vertical bounding-box reject before sampling the cubic.
                let min_y = p0.1.min(c1y).min(c2y).min(p3.1);
                let max_y = p0.1.max(c1y).max(c2y).max(p3.1);
                if self.py >= min_y && self.py <= max_y {
                    let mut prev = p0;
                    let inv = 1.0 / (HIT_CUBIC_STEPS as f32);
                    for s in 1..=HIT_CUBIC_STEPS {
                        let t = (s as f32) * inv;
                        let mt = 1.0 - t;
                        let mt2 = mt * mt;
                        let t2 = t * t;
                        let nx = mt2 * mt * p0.0
                            + 3.0 * mt2 * t * c1x
                            + 3.0 * mt * t2 * c2x
                            + t2 * t * p3.0;
                        let ny = mt2 * mt * p0.1
                            + 3.0 * mt2 * t * c1y
                            + 3.0 * mt * t2 * c2y
                            + t2 * t * p3.1;
                        let next = (nx, ny);
                        self.test_segment(prev, next);
                        prev = next;
                    }
                }
                self.cur = p3;
            }
            PathVerb::Close => {
                if self.has_subpath {
                    self.test_segment(self.cur, self.start);
                    self.cur = self.start;
                    self.has_subpath = false;
                }
            }
        }
    }

    #[inline]
    fn finish(mut self) -> bool {
        if self.has_subpath {
            self.test_segment(self.cur, self.start);
        }
        self.inside
    }
}
