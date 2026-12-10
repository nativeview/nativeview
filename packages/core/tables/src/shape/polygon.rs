//! Rounded-polygon solver for [`crate::shape::types::BoxShape::RoundedPolygon`]:
//! responsive vertex resolution, signed normal offsetting (`inset_px`), water-filling edge-budget
//! fillet clamping, and circular / G2-smoothed cubic Bézier emission with zero heap allocations
//! for `<= 64` vertices.

use core::f32::consts::{FRAC_PI_2, PI};

use crate::shape::squircle::{CONTINUOUS_CORNER_EXTENSION, PathVerb};
use crate::shape::resource::PolyVerticesView;
use crate::shape::types::PolyVertex;

/// Stack fast-path capacity for polygon vertices (zero heap allocations for `<= 64` vertices).
const STACK_POLY_CAP: usize = 64;

#[derive(Clone, Copy, Default)]
struct ResolvedVert {
    x: f32,
    y: f32,
    radius: f32,
    smoothing: f32,
}

#[derive(Clone, Copy, Default)]
struct FilletGeom {
    cut: f32,
    eff_r: f32,
    u_in: (f32, f32),
    u_out: (f32, f32),
    sweep: f32,
    turn_sign: f32,
    lead_ext: f32,
}

pub(crate) fn emit_rounded_polygon_view(
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    inset_px: f32,
    verts: PolyVerticesView<'_>,
    emit: impl FnMut(PathVerb),
) {
    emit_rounded_polygon_iter(
        x,
        y,
        w,
        h,
        inset_px,
        verts.len(),
        |i| verts.get(i).unwrap_or_default(),
        emit,
    );
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_rounded_polygon_iter(
    ox: f32,
    oy: f32,
    w: f32,
    h: f32,
    inset_px: f32,
    len: usize,
    get: impl Fn(usize) -> PolyVertex,
    emit: impl FnMut(PathVerb),
) {
    if len < 3 {
        return;
    }
    if len <= STACK_POLY_CAP {
        let mut pts = [ResolvedVert::default(); STACK_POLY_CAP];
        let mut fillets = [FilletGeom::default(); STACK_POLY_CAP];
        let n = resolve_poly_vertices(&mut pts[..len], ox, oy, w, h, inset_px, len, &get);
        if n >= 3 {
            emit_resolved_polygon(&pts[..n], &mut fillets[..n], emit);
        }
    } else {
        let mut pts = vec![ResolvedVert::default(); len];
        let mut fillets = vec![FilletGeom::default(); len];
        let n = resolve_poly_vertices(&mut pts, ox, oy, w, h, inset_px, len, &get);
        if n >= 3 {
            emit_resolved_polygon(&pts[..n], &mut fillets[..n], emit);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn resolve_poly_vertices(
    out: &mut [ResolvedVert],
    ox: f32,
    oy: f32,
    w: f32,
    h: f32,
    inset_px: f32,
    len: usize,
    get: &impl Fn(usize) -> PolyVertex,
) -> usize {
    let mut n = 0usize;
    for i in 0..len {
        let v = get(i);
        let vx = ox + v.x.resolve(w);
        let vy = oy + v.y.resolve(h);
        if n > 0 {
            let prev = out[n - 1];
            if (vx - prev.x).hypot(vy - prev.y) < 1e-4 {
                continue;
            }
        }
        out[n] = ResolvedVert { x: vx, y: vy, radius: v.radius, smoothing: v.smoothing };
        n += 1;
    }
    while n > 1 && (out[n - 1].x - out[0].x).hypot(out[n - 1].y - out[0].y) < 1e-4 {
        n -= 1;
    }
    if n < 3 || inset_px.abs() < 1e-5 {
        return n;
    }

    // Determine signed polygon orientation (shoelace area: > 0 is clockwise in Y-down screen space).
    let area2 = signed_area2(&out[..n]);
    let orient = if area2 >= 0.0 { 1.0f32 } else { -1.0f32 };

    let offset_one = |i: usize, pts: &[ResolvedVert]| -> ResolvedVert {
        let prev = pts[(i + n - 1) % n];
        let cur = pts[i];
        let next = pts[(i + 1) % n];
        let (e1x, e1y) = (cur.x - prev.x, cur.y - prev.y);
        let (e2x, e2y) = (next.x - cur.x, next.y - cur.y);
        let l1 = e1x.hypot(e1y);
        let l2 = e2x.hypot(e2y);
        if l1 < 1e-5 || l2 < 1e-5 {
            return cur;
        }
        let (n1x, n1y) = (-e1y / l1 * orient, e1x / l1 * orient);
        let (n2x, n2y) = (-e2y / l2 * orient, e2x / l2 * orient);
        let p1 = (cur.x + n1x * inset_px, cur.y + n1y * inset_px);
        let p2 = (cur.x + n2x * inset_px, cur.y + n2y * inset_px);

        let (d1x, d1y) = (e1x / l1, e1y / l1);
        let (d2x, d2y) = (e2x / l2, e2y / l2);
        let det = d1x * d2y - d1y * d2x;

        let new_r = if cur.radius > 0.0 {
            if det * orient >= 0.0 {
                (cur.radius - inset_px).max(0.0)
            } else {
                (cur.radius + inset_px).max(0.0)
            }
        } else {
            0.0
        };

        if det.abs() < 1e-4 {
            return ResolvedVert {
                x: cur.x + (n1x + n2x) * 0.5 * inset_px,
                y: cur.y + (n1y + n2y) * 0.5 * inset_px,
                radius: new_r,
                smoothing: cur.smoothing,
            };
        }
        let (rx, ry) = (p2.0 - p1.0, p2.1 - p1.1);
        let t = (rx * d2y - ry * d2x) / det;
        let miter_cap = inset_px.abs() * 4.0;
        let t_clamped = t.clamp(-miter_cap, miter_cap);
        ResolvedVert {
            x: p1.0 + d1x * t_clamped,
            y: p1.1 + d1y * t_clamped,
            radius: new_r,
            smoothing: cur.smoothing,
        }
    };

    let collapsed = if n <= STACK_POLY_CAP {
        let mut shifted = [ResolvedVert::default(); STACK_POLY_CAP];
        for (i, dst) in shifted.iter_mut().enumerate().take(n) {
            *dst = offset_one(i, &out[..n]);
        }
        let collapsed = inset_collapsed(&out[..n], &shifted[..n], area2, inset_px);
        out[..n].copy_from_slice(&shifted[..n]);
        collapsed
    } else {
        let shifted: Vec<ResolvedVert> = (0..n).map(|i| offset_one(i, &out[..n])).collect();
        let collapsed = inset_collapsed(&out[..n], &shifted, area2, inset_px);
        out[..n].copy_from_slice(&shifted);
        collapsed
    };
    if collapsed { 0 } else { n }
}

/// Twice the signed shoelace area of a closed polygon (`> 0` clockwise in Y-down space).
fn signed_area2(pts: &[ResolvedVert]) -> f32 {
    let n = pts.len();
    (0..n)
        .map(|i| {
            let (a, b) = (pts[i], pts[(i + 1) % n]);
            a.x * b.y - b.x * a.y
        })
        .sum()
}

/// `true` when an inward offset (`inset_px > 0`) turned the polygon inside out: its orientation
/// flipped or vanished, or its edges run net-backwards (a point-reflected contour keeps its
/// orientation but reverses every edge, e.g. a square inset past half its side).
fn inset_collapsed(orig: &[ResolvedVert], shifted: &[ResolvedVert], area2: f32, inset_px: f32) -> bool {
    if inset_px <= 0.0 {
        return false;
    }
    if signed_area2(shifted) * area2 <= 1e-4 {
        return true;
    }
    let n = orig.len();
    let forward: f32 = (0..n)
        .map(|i| {
            let j = (i + 1) % n;
            let (ox, oy) = (orig[j].x - orig[i].x, orig[j].y - orig[i].y);
            let (sx, sy) = (shifted[j].x - shifted[i].x, shifted[j].y - shifted[i].y);
            (ox * sx + oy * sy) / ox.hypot(oy).max(1e-5)
        })
        .sum();
    forward <= 0.0
}

fn emit_resolved_polygon(
    pts: &[ResolvedVert],
    fillets: &mut [FilletGeom],
    mut emit: impl FnMut(PathVerb),
) {
    let n = pts.len();
    debug_assert!(n >= 3);

    for i in 0..n {
        let prev = pts[(i + n - 1) % n];
        let cur = pts[i];
        let next = pts[(i + 1) % n];
        let (vx_in, vy_in) = (prev.x - cur.x, prev.y - cur.y);
        let (vx_out, vy_out) = (next.x - cur.x, next.y - cur.y);
        let l_in = vx_in.hypot(vy_in);
        let l_out = vx_out.hypot(vy_out);
        if l_in < 1e-5 || l_out < 1e-5 || cur.radius <= 1e-4 {
            fillets[i] = FilletGeom::default();
            continue;
        }
        let u_in = (vx_in / l_in, vy_in / l_in);
        let u_out = (vx_out / l_out, vy_out / l_out);
        let dot = (u_in.0 * u_out.0 + u_in.1 * u_out.1).clamp(-1.0, 1.0);
        let interior = dot.acos();
        let sweep = PI - interior;
        if sweep < 1e-4 || interior < 1e-4 {
            fillets[i] = FilletGeom::default();
            continue;
        }
        let tan_half = (interior * 0.5).tan();
        let base_cut = cur.radius / tan_half;
        let lead_ext = 1.0 + (CONTINUOUS_CORNER_EXTENSION - 1.0) * cur.smoothing.clamp(0.0, 1.0);
        let cross = (-u_in.0) * u_out.1 - (-u_in.1) * u_out.0;
        let turn_sign = if cross >= 0.0 { 1.0 } else { -1.0 };

        fillets[i] = FilletGeom {
            cut: base_cut * lead_ext,
            eff_r: cur.radius,
            u_in,
            u_out,
            sweep,
            turn_sign,
            lead_ext,
        };
    }

    // Water-filling edge-budget clamping on every edge `(i, j)`:
    // preserves exact full radius on 90° inner corners next to acute 45° outer vertices
    // (matching CSS `polygon(round r, ...)`), while preventing any tangent overlap.
    for i in 0..n {
        let j = (i + 1) % n;
        let edge_len = (pts[j].x - pts[i].x).hypot(pts[j].y - pts[i].y);
        let di = fillets[i].cut;
        let dj = fillets[j].cut;
        if di + dj > edge_len {
            let half = edge_len * 0.5;
            let (bi, bj) = if di <= half {
                (di, (edge_len - di).max(0.0))
            } else if dj <= half {
                ((edge_len - dj).max(0.0), dj)
            } else {
                (half, half)
            };
            fillets[i].cut = fillets[i].cut.min(bi);
            fillets[j].cut = fillets[j].cut.min(bj);
        }
    }

    for i in 0..n {
        let f = &mut fillets[i];
        if f.cut <= 1e-4 {
            f.cut = 0.0;
            f.eff_r = 0.0;
            continue;
        }
        let tan_half = ((PI - f.sweep) * 0.5).tan();
        let circular_cut = pts[i].radius / tan_half;
        if f.cut <= circular_cut {
            f.eff_r = f.cut * tan_half;
            f.lead_ext = 1.0;
        } else {
            f.eff_r = pts[i].radius;
            f.lead_ext = (f.cut / circular_cut).clamp(1.0, CONTINUOUS_CORNER_EXTENSION);
        }
    }

    let start_pt = if fillets[0].cut > 0.0 {
        (pts[0].x + fillets[0].u_in.0 * fillets[0].cut, pts[0].y + fillets[0].u_in.1 * fillets[0].cut)
    } else {
        (pts[0].x, pts[0].y)
    };
    emit(PathVerb::MoveTo(start_pt.0, start_pt.1));
    let mut cur_pt = start_pt;

    for i in 0..n {
        let v = pts[i];
        let f = fillets[i];
        if f.cut <= 0.0 || f.eff_r <= 1e-4 {
            if i > 0 && (v.x - cur_pt.0).hypot(v.y - cur_pt.1) > 1e-4 {
                emit(PathVerb::LineTo(v.x, v.y));
                cur_pt = (v.x, v.y);
            }
            continue;
        }
        let p_start = (v.x + f.u_in.0 * f.cut, v.y + f.u_in.1 * f.cut);
        let p_end = (v.x + f.u_out.0 * f.cut, v.y + f.u_out.1 * f.cut);
        if (p_start.0 - cur_pt.0).hypot(p_start.1 - cur_pt.1) > 1e-4 {
            emit(PathVerb::LineTo(p_start.0, p_start.1));
        }

        if f.lead_ext > 1.001 {
            emit_smoothed_fillet(v, f, p_start, p_end, &mut emit);
        } else {
            emit_circular_fillet(v, f, p_start, p_end, &mut emit);
        }
        cur_pt = p_end;
    }
    emit(PathVerb::Close);
}

fn emit_circular_fillet(
    v: ResolvedVert,
    f: FilletGeom,
    p_start: (f32, f32),
    p_end: (f32, f32),
    emit: &mut impl FnMut(PathVerb),
) {
    let t_in = (-f.u_in.0, -f.u_in.1);
    let t_out = f.u_out;

    if f.sweep <= FRAC_PI_2 + 1e-3 {
        let handle = (4.0 / 3.0) * (f.sweep * 0.25).tan() * f.eff_r;
        emit(PathVerb::CubicTo {
            c1x: p_start.0 + t_in.0 * handle,
            c1y: p_start.1 + t_in.1 * handle,
            c2x: p_end.0 - t_out.0 * handle,
            c2y: p_end.1 - t_out.1 * handle,
            x: p_end.0,
            y: p_end.1,
        });
    } else {
        let bis_x = f.u_in.0 + f.u_out.0;
        let bis_y = f.u_in.1 + f.u_out.1;
        let bis_len = bis_x.hypot(bis_y);
        if bis_len < 1e-5 {
            emit(PathVerb::LineTo(p_end.0, p_end.1));
            return;
        }
        let (bx, by) = (bis_x / bis_len, bis_y / bis_len);
        let sin_half = ((PI - f.sweep) * 0.5).sin().max(1e-5);
        let (cx, cy) = (v.x + bx * (f.eff_r / sin_half), v.y + by * (f.eff_r / sin_half));

        let mid = (cx - bx * f.eff_r, cy - by * f.eff_r);
        let (rx, ry) = (-bx, -by);
        let t_mid = (-ry * f.turn_sign, rx * f.turn_sign);

        let handle = (4.0 / 3.0) * (f.sweep * 0.125).tan() * f.eff_r;
        emit(PathVerb::CubicTo {
            c1x: p_start.0 + t_in.0 * handle,
            c1y: p_start.1 + t_in.1 * handle,
            c2x: mid.0 - t_mid.0 * handle,
            c2y: mid.1 - t_mid.1 * handle,
            x: mid.0,
            y: mid.1,
        });
        emit(PathVerb::CubicTo {
            c1x: mid.0 + t_mid.0 * handle,
            c1y: mid.1 + t_mid.1 * handle,
            c2x: p_end.0 - t_out.0 * handle,
            c2y: p_end.1 - t_out.1 * handle,
            x: p_end.0,
            y: p_end.1,
        });
    }
}

fn emit_smoothed_fillet(
    v: ResolvedVert,
    f: FilletGeom,
    p_start: (f32, f32),
    p_end: (f32, f32),
    emit: &mut impl FnMut(PathVerb),
) {
    let tan_half = ((PI - f.sweep) * 0.5).tan();
    let circular_cut = f.eff_r / tan_half;
    let extra = (f.cut - circular_cut).max(0.0);
    let s = ((f.lead_ext - 1.0) / (CONTINUOUS_CORNER_EXTENSION - 1.0)).clamp(0.0, 1.0);
    let alpha = (f.sweep * 0.30) * s;
    let core_sweep = (f.sweep - 2.0 * alpha).max(1e-3);

    let bis_x = f.u_in.0 + f.u_out.0;
    let bis_y = f.u_in.1 + f.u_out.1;
    let bis_len = bis_x.hypot(bis_y);
    if bis_len < 1e-5 || alpha < 1e-4 {
        emit_circular_fillet(v, f, p_start, p_end, emit);
        return;
    }
    let (bx, by) = (bis_x / bis_len, bis_y / bis_len);
    let sin_half = ((PI - f.sweep) * 0.5).sin().max(1e-5);
    let (cx, cy) = (v.x + bx * (f.eff_r / sin_half), v.y + by * (f.eff_r / sin_half));

    let rot = |rx: f32, ry: f32, ang: f32| -> (f32, f32) {
        let (sa, ca) = ang.sin_cos();
        (rx * ca - ry * sa, rx * sa + ry * ca)
    };
    let half_core = core_sweep * 0.5;
    let rad1 = rot(-bx, -by, -half_core * f.turn_sign);
    let rad2 = rot(-bx, -by, half_core * f.turn_sign);
    let p1 = (cx + rad1.0 * f.eff_r, cy + rad1.1 * f.eff_r);
    let p2 = (cx + rad2.0 * f.eff_r, cy + rad2.1 * f.eff_r);
    let t1 = (-rad1.1 * f.turn_sign, rad1.0 * f.turn_sign);
    let t2 = (-rad2.1 * f.turn_sign, rad2.0 * f.turn_sign);

    let t_in = (-f.u_in.0, -f.u_in.1);
    let t_out = f.u_out;

    let c1_len = extra * 0.55;
    let c2_len = (p1.0 - p_start.0).hypot(p1.1 - p_start.1) * 0.35;
    emit(PathVerb::CubicTo {
        c1x: p_start.0 + t_in.0 * c1_len,
        c1y: p_start.1 + t_in.1 * c1_len,
        c2x: p1.0 - t1.0 * c2_len,
        c2y: p1.1 - t1.1 * c2_len,
        x: p1.0,
        y: p1.1,
    });

    // Central circular arc: one cubic per <= 90° piece (a single cubic over 180° is ~2% off radius;
    // two halves stay within ~0.03%).
    let pieces = if core_sweep > FRAC_PI_2 { 2 } else { 1 };
    let piece_sweep = core_sweep / pieces as f32;
    let arc_h = (4.0 / 3.0) * (piece_sweep * 0.25).tan() * f.eff_r;
    let (mut pa, mut ta) = (p1, t1);
    for k in 1..=pieces {
        let rad = rot(-bx, -by, (-half_core + piece_sweep * k as f32) * f.turn_sign);
        let (pb, tb) = if k == pieces {
            (p2, t2)
        } else {
            ((cx + rad.0 * f.eff_r, cy + rad.1 * f.eff_r), (-rad.1 * f.turn_sign, rad.0 * f.turn_sign))
        };
        emit(PathVerb::CubicTo {
            c1x: pa.0 + ta.0 * arc_h,
            c1y: pa.1 + ta.1 * arc_h,
            c2x: pb.0 - tb.0 * arc_h,
            c2y: pb.1 - tb.1 * arc_h,
            x: pb.0,
            y: pb.1,
        });
        (pa, ta) = (pb, tb);
    }

    let c3_len = (p_end.0 - p2.0).hypot(p_end.1 - p2.1) * 0.35;
    emit(PathVerb::CubicTo {
        c1x: p2.0 + t2.0 * c3_len,
        c1y: p2.1 + t2.1 * c3_len,
        c2x: p_end.0 - t_out.0 * c1_len,
        c2y: p_end.1 - t_out.1 * c1_len,
        x: p_end.0,
        y: p_end.1,
    });
}
