//! Rectangle corner emission for [`BoxShape::Rect`](crate::shape::BoxShape::Rect) /
//! `Inset`: CSS edge-budget radius scaling, G2 continuous corners (`Squircle`, `Smooth(s)`) and
//! the CSS Borders 4 superellipse family (`Round`, `Bevel`, `Scoop`, `Notch`, `Superellipse(k)`).
//!
//! Every superellipse parameter emits two cubics fitted to the exact curve at its midpoint and
//! quarter points, so the outline moves continuously in `k` from `notch` (`-inf`) through
//! `scoop`, `bevel`, `round`, `squircle` to a square corner (`+inf`). That continuity is what
//! lets [`CornerKind::lerp`] animate between corner shapes.

use nativeview_tables::shape::{CornerKind, CornerSpec};

use crate::shape::squircle::{ContinuousCornerParams, PathVerb};

/// Circular quarter-arc cubic Bézier handle factor `4/3 * tan(pi/8)`.
pub(crate) const KAPPA_90: f32 = 0.552_284_8;

/// `sin(pi/8)` and `cos(pi/8)`: the superellipse parameter angle of each half-corner's midpoint.
const SIN_PI_8: f32 = 0.382_683_43;
const COS_PI_8: f32 = 0.923_879_5;

/// The G2 smoothing cap of a continuous corner kind; `None` for the superellipse family.
#[inline]
fn smoothing_cap(kind: CornerKind) -> Option<f32> {
    match kind {
        CornerKind::Squircle => Some(1.0),
        CornerKind::Smooth(s) => Some(s),
        _ => None,
    }
}

pub(crate) fn emit_rect_corners(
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
    let kinds = corners.map(|c| c.kind.canonical());
    let min_side = w.min(h);
    let mut radii = [0.0f32; 4];
    for i in 0..4 {
        let base_r = corners[i].radius.resolve(min_side).max(0.0);
        // Concentric signed adjustment: convex corners shrink on inset & grow on outset;
        // concave corners (`Scoop`, `Notch`, `Superellipse(k < 0)`) adjust with the opposite sign.
        radii[i] = if base_r <= 0.0 {
            0.0
        } else if is_concave_corner(kinds[i]) {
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

    // Per-corner lead-in `p[i]` (equals `r[i]` except G2 corners, which extend up to 1.5287*r).
    let mut lead = radii;
    let mut sq_params: [Option<ContinuousCornerParams>; 4] = [None; 4];
    for i in 0..4 {
        let Some(cap) = smoothing_cap(kinds[i]).filter(|_| radii[i] > 0.01) else { continue };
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
        if let Some(cp) = ContinuousCornerParams::compute_smoothed(max_p * 2.0, max_p * 2.0, radii[i], cap) {
            lead[i] = cp.p.min(max_p);
            sq_params[i] = Some(cp);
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
                let cap = smoothing_cap(kinds[i]).unwrap_or(1.0);
                sq_params[i] = ContinuousCornerParams::compute_smoothed(budget * 2.0, budget * 2.0, radii[i], cap);
            }
            lead[i] = sq_params[i].map_or(radii[i], |cp| cp.p.min(budget));
        }
    }

    let (l, t, r, b) = (bx, by, bx + bw, by + bh);
    emit(PathVerb::MoveTo(l + lead[0], t));
    emit(PathVerb::LineTo(r - lead[1], t));
    emit_rect_corner(&mut emit, kinds[1], radii[1], sq_params[1], &|u, v| (r - u, t + v));
    emit(PathVerb::LineTo(r, b - lead[2]));
    emit_rect_corner(&mut emit, kinds[2], radii[2], sq_params[2], &|u, v| (r - v, b - u));
    emit(PathVerb::LineTo(l + lead[3], b));
    emit_rect_corner(&mut emit, kinds[3], radii[3], sq_params[3], &|u, v| (l + u, b - v));
    emit(PathVerb::LineTo(l, t + lead[0]));
    emit_rect_corner(&mut emit, kinds[0], radii[0], sq_params[0], &|u, v| (l + v, t + u));
    emit(PathVerb::Close);
}

#[inline]
fn is_concave_corner(kind: CornerKind) -> bool {
    match kind {
        CornerKind::Scoop | CornerKind::Notch => true,
        CornerKind::Superellipse(k) => k < 0.0,
        CornerKind::Round | CornerKind::Squircle | CornerKind::Bevel | CornerKind::Smooth(_) => false,
    }
}

/// Emits one box corner in local quadrant coordinates where `(0, 0)` is the sharp corner,
/// incoming straight edge enters along `(u, 0)` descending to `(0, 0)`, and outgoing straight edge
/// leaves along `(0, v)` ascending from `(0, 0)`. `kind` is canonical ([`CornerKind::canonical`]).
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
    let mut cubic = |c1: (f32, f32), c2: (f32, f32), e: (f32, f32)| {
        let ((c1x, c1y), (c2x, c2y), (x, y)) = (map(c1.0, c1.1), map(c2.0, c2.1), map(e.0, e.1));
        emit(PathVerb::CubicTo { c1x, c1y, c2x, c2y, x, y });
    };
    match kind {
        CornerKind::Round => {
            let k = r * KAPPA_90;
            cubic((r - k, 0.0), (0.0, r - k), (0.0, r));
        }
        CornerKind::Squircle | CornerKind::Smooth(_) => {
            let Some(c) = sq else {
                emit_rect_corner(emit, CornerKind::Round, r, None, map);
                return;
            };
            if c.is_circular {
                cubic(c.c2a, c.c2b, c.p2);
            } else {
                cubic((c.c1a_x, 0.0), (c.c1b_x, 0.0), c.p1);
                cubic(c.c2a, c.c2b, c.p2);
                cubic((0.0, c.c1b_x), (0.0, c.c1a_x), (0.0, c.p));
            }
        }
        CornerKind::Bevel => {
            let (ex, ey) = map(0.0, r);
            emit(PathVerb::LineTo(ex, ey));
        }
        CornerKind::Scoop => {
            // Concave quarter-arc centered at sharp corner `(0, 0)` from `(r, 0)` to `(0, r)`.
            let k = r * KAPPA_90;
            cubic((r, k), (k, r), (0.0, r));
        }
        CornerKind::Notch => {
            let (mx, my) = map(r, r);
            let (ex, ey) = map(0.0, r);
            emit(PathVerb::LineTo(mx, my));
            emit(PathVerb::LineTo(ex, ey));
        }
        CornerKind::Superellipse(k) => {
            let [c1, c2, m, c3, c4] = superellipse_corner_cubics(k);
            let s = |p: (f32, f32)| (p.0 * r, p.1 * r);
            cubic(s(c1), s(c2), s(m));
            cubic(s(c3), s(c4), (0.0, r));
        }
    }
}

/// Control points of the two cubics approximating the unit CSS `superellipse(k)` corner from
/// `(1, 0)` to `(0, 1)` (sharp corner at the origin): `[c1, c2, mid, c3, c4]`, the first cubic
/// being `(1, 0) c1 c2 mid` and the second `mid c3 c4 (0, 1)`.
///
/// The convex curve (`k > 0`) is `(1 - u)^n + (1 - v)^n = 1` with `n = 2^k`, parametrized as
/// `u = 1 - sin(θ)^(2/n)`, `v = 1 - cos(θ)^(2/n)`; a concave one (`k < 0`) is the convex curve of
/// `|k|` mirrored across the chord `u + v = 1`. Each cubic keeps the exact end points and end
/// tangents (along the edge, and perpendicular to the diagonal at the midpoint) and solves its
/// two handle lengths so it passes through the curve at `θ = π/8`. Handles are clamped to the
/// corner, which makes the outline converge to the polyline of a square (`k → inf`) or notch
/// (`k → -inf`) corner. `k = 1` reproduces the circular quarter arc to within `1e-4 * r`.
pub fn superellipse_corner_cubics(k: f32) -> [(f32, f32); 5] {
    let n = 2.0f32.powf(k.abs());
    let e = 2.0 / n;
    let m = 1.0 - 0.5f32.powf(1.0 / n);
    let (qu, qv) = (1.0 - SIN_PI_8.powf(e), 1.0 - COS_PI_8.powf(e));
    // `B(1/2) = (P0 + 3 C1 + 3 C2 + M) / 8` with `C1 = P0 + a (-1, 0)` and
    // `C2 = M + b (1, -1) / sqrt(2)` solved for `(a, b)`.
    let b_diag = ((4.0 * m - 8.0 * qv) / 3.0).clamp(0.0, m);
    let a = ((3.0 * b_diag - 8.0 * qu + 4.0 + 4.0 * m) / 3.0).clamp(0.0, 1.0);
    let convex = [(1.0 - a, 0.0), (m + b_diag, m - b_diag), (m, m), (m - b_diag, m + b_diag), (0.0, 1.0 - a)];
    if k >= 0.0 {
        convex
    } else {
        // Mirror across the chord: `(u, v) -> (1 - v, 1 - u)`; the curve then runs from `(1, 0)`
        // to `(0, 1)` in the same direction.
        convex.map(|(u, v)| (1.0 - v, 1.0 - u))
    }
}
