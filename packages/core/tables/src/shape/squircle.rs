//! Zero-allocation G2 continuous corner curves (Apple `kCACornerCurveContinuous` squircles)
//! and rounded-rectangle point-in-shape testing.

/// Maximum corner lead-in extension factor (`p / r`) for a full G2 continuous corner.
/// Matches Apple `UIBezierPath` / `CALayer` `kCACornerCurveContinuous` (`~1.528665`).
pub const CONTINUOUS_CORNER_EXTENSION: f32 = 1.528_665;

/// Maximum clothoid transition angle in radians (`27°`) at full smoothing (`s = 1.0`).
const MAX_CLOTHOID_ANGLE_RAD: f32 = 27.0 * core::f32::consts::PI / 180.0;

/// One path verb emitted by [`emit_continuous_rrect`] in clockwise order around a rounded box.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PathVerb {
    /// Move current point to `(x, y)`.
    MoveTo(f32, f32),
    /// Straight line segment to `(x, y)`.
    LineTo(f32, f32),
    /// Cubic Bézier curve with control points `(c1x, c1y)`, `(c2x, c2y)` and endpoint `(x, y)`.
    CubicTo {
        /// First control point X.
        c1x: f32,
        /// First control point Y.
        c1y: f32,
        /// Second control point X.
        c2x: f32,
        /// Second control point Y.
        c2y: f32,
        /// Segment end X.
        x: f32,
        /// Segment end Y.
        y: f32,
    },
    /// Close the contour.
    Close,
}

/// Normalized G2 continuous corner geometry for one quadrant `(0, 0)` corner, transitioning from
/// incoming straight edge `(p, 0)` to outgoing straight edge `(0, p)` through 3 cubic Bézier
/// segments (entry clothoid → circular core arc → exit clothoid).
///
/// Guarantees exact G0/G1/G2 continuity at straight edges (`κ = 0`) and both clothoid-arc joins
/// (`κ = 1/r`), and smoothly reduces to a circular quarter-arc as `r → min(w/2, h/2)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContinuousCornerParams {
    /// Lead-in distance along each straight edge from the sharp box corner (`>= r`).
    pub p: f32,
    /// First cubic control 1 X (on `y = 0`).
    pub c1a_x: f32,
    /// First cubic control 2 X (on `y = 0`).
    pub c1b_x: f32,
    /// Join point 1 between entry clothoid and central circular arc.
    pub p1: (f32, f32),
    /// Central circular arc cubic control 1.
    pub c2a: (f32, f32),
    /// Central circular arc cubic control 2.
    pub c2b: (f32, f32),
    /// Join point 2 between central circular arc and exit clothoid (`(p1.1, p1.0)`).
    pub p2: (f32, f32),
    /// `true` when smoothing collapsed to a pure single-cubic circular quarter-arc (`s <= 1e-4`).
    pub is_circular: bool,
}

impl ContinuousCornerParams {
    /// Computes G2 continuous corner parameters for clamped radius `r` on a box of size `(w, h)`.
    /// Returns `None` when `r <= 0` or the box is degenerate.
    #[inline]
    pub fn compute(w: f32, h: f32, radius: f32) -> Option<Self> {
        Self::compute_smoothed(w, h, radius, 1.0)
    }

    /// [`Self::compute`] with the smoothing capped at `max_smoothing` (`0` = circular arc, `1` =
    /// full G2 corner): the geometry of [`crate::shape::CornerKind::Smooth`].
    #[inline]
    pub fn compute_smoothed(w: f32, h: f32, radius: f32, max_smoothing: f32) -> Option<Self> {
        if !w.is_finite() || !h.is_finite() || !radius.is_finite() || w <= 0.0 || h <= 0.0 {
            return None;
        }
        let max_p = (w * 0.5).min(h * 0.5);
        let r = radius.max(0.0).min(max_p);
        if r <= 0.0 {
            return None;
        }
        let avail = max_p / r;
        let cap = if max_smoothing.is_finite() { max_smoothing.clamp(0.0, 1.0) } else { 0.0 };
        let s = ((avail - 1.0) / (CONTINUOUS_CORNER_EXTENSION - 1.0)).clamp(0.0, 1.0).min(cap);
        if s <= 1e-4 {
            const KAPPA: f32 = 0.552_284_8;
            let k = r * KAPPA;
            return Some(Self {
                p: r,
                c1a_x: r,
                c1b_x: r,
                p1: (r, 0.0),
                c2a: (r - k, 0.0),
                c2b: (0.0, r - k),
                p2: (0.0, r),
                is_circular: true,
            });
        }
        let alpha = s * MAX_CLOTHOID_ANGLE_RAD;
        let (sin_a, cos_a) = alpha.sin_cos();
        let p1x = 1.0 - sin_a;
        let p1y = 1.0 - cos_a;
        let d = (alpha * 0.5).tan();
        let xb = p1x + d * cos_a;
        let b = 1.5 * d * d / sin_a;
        let xa = xb + b;
        let p_unit = 1.0 + (CONTINUOUS_CORNER_EXTENSION - 1.0) * s;
        let delta = core::f32::consts::FRAC_PI_2 - 2.0 * alpha;
        let arc_k = (4.0 / 3.0) * (delta * 0.25).tan();
        let c2a = ((p1x - arc_k * cos_a) * r, (p1y + arc_k * sin_a) * r);
        let p2 = (p1y * r, p1x * r);
        let c2b = (c2a.1, c2a.0);
        Some(Self {
            p: p_unit * r,
            c1a_x: xa * r,
            c1b_x: xb * r,
            p1: (p1x * r, p1y * r),
            c2a,
            c2b,
            p2,
            is_circular: false,
        })
    }
}

/// Emits a closed clockwise G2 continuous rounded-rectangle contour for `(x, y, width, height)`
/// and uniform corner `radius` into `emit` with **zero heap allocations**.
pub fn emit_continuous_rrect(
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    radius: f32,
    mut emit: impl FnMut(PathVerb),
) {
    if !x.is_finite()
        || !y.is_finite()
        || !width.is_finite()
        || !height.is_finite()
        || width <= 0.0
        || height <= 0.0
    {
        return;
    }
    let Some(c) = ContinuousCornerParams::compute(width, height, radius) else {
        emit(PathVerb::MoveTo(x, y));
        emit(PathVerb::LineTo(x + width, y));
        emit(PathVerb::LineTo(x + width, y + height));
        emit(PathVerb::LineTo(x, y + height));
        emit(PathVerb::Close);
        return;
    };

    let (l, t, r, b) = (x, y, x + width, y + height);
    let emit_corner = |emit: &mut dyn FnMut(PathVerb), map: &dyn Fn(f32, f32) -> (f32, f32)| {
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
    };

    emit(PathVerb::MoveTo(l + c.p, t));
    emit(PathVerb::LineTo(r - c.p, t));
    emit_corner(&mut emit, &|u, v| (r - u, t + v));
    emit(PathVerb::LineTo(r, b - c.p));
    emit_corner(&mut emit, &|u, v| (r - v, b - u));
    emit(PathVerb::LineTo(l + c.p, b));
    emit_corner(&mut emit, &|u, v| (l + u, b - v));
    emit(PathVerb::LineTo(l, t + c.p));
    emit_corner(&mut emit, &|u, v| (l + v, t + u));
    emit(PathVerb::Close);
}

/// Tests whether local point `(px, py)` lies inside an axis-aligned rounded rectangle
/// `[x0, x1] × [y0, y1]` with uniform circular corner radius `radius`.
#[inline]
pub fn rrect_contains_point(
    px: f32,
    py: f32,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    radius: f32,
) -> bool {
    if !px.is_finite() || !py.is_finite() || x1 <= x0 || y1 <= y0 {
        return false;
    }
    if px < x0 || px > x1 || py < y0 || py > y1 {
        return false;
    }
    let r = if radius.is_finite() && radius > 0.0 {
        radius.min((x1 - x0) * 0.5).min((y1 - y0) * 0.5)
    } else {
        return true;
    };
    let dx = if px < x0 + r {
        (x0 + r) - px
    } else if px > x1 - r {
        px - (x1 - r)
    } else {
        0.0
    };
    let dy = if py < y0 + r {
        (y0 + r) - py
    } else if py > y1 - r {
        py - (y1 - r)
    } else {
        0.0
    };
    dx * dx + dy * dy <= r * r
}
