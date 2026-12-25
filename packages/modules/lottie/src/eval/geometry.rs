//! 2D affine transforms, cubic-bezier easing solver, fit-box mapping, and vector path builders
//! (rounded rect, ellipse, polystar, morphed bezier path) with zero heap allocations.

use crate::types::LottieFit;

/// Kappa constant `4 * (sqrt(2) - 1) / 3` for cubic-bezier circle/ellipse approximation.
pub const KAPPA: f32 = 0.552_284_8;

/// 2D affine transform matrix `[a, b, c, d, tx, ty]`:
/// `x' = a * x + c * y + tx`, `y' = b * x + d * y + ty`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Affine2D {
    /// Column 0 X (`m00`).
    pub a: f32,
    /// Column 0 Y (`m10`).
    pub b: f32,
    /// Column 1 X (`m01`).
    pub c: f32,
    /// Column 1 Y (`m11`).
    pub d: f32,
    /// Translation X.
    pub tx: f32,
    /// Translation Y.
    pub ty: f32,
}

impl Default for Affine2D {
    #[inline]
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Affine2D {
    /// Identity 2D affine matrix.
    pub const IDENTITY: Self = Self {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        tx: 0.0,
        ty: 0.0,
    };

    /// Builds a Lottie layer/group transform: `T(pos) * R(rot_deg) * S(scale/100) * T(-anchor)`.
    #[inline]
    #[must_use]
    pub fn from_lottie_transform(
        anchor: [f32; 2],
        pos: [f32; 2],
        scale_pct: [f32; 2],
        rot_deg: f32,
    ) -> Self {
        let sx = scale_pct[0] * 0.01;
        let sy = scale_pct[1] * 0.01;
        let rad = rot_deg.to_radians();
        let (sin, cos) = rad.sin_cos();
        let a = cos * sx;
        let b = sin * sx;
        let c = -sin * sy;
        let d = cos * sy;
        let tx = pos[0] - (a * anchor[0] + c * anchor[1]);
        let ty = pos[1] - (b * anchor[0] + d * anchor[1]);
        Self { a, b, c, d, tx, ty }
    }

    /// Concatenates `self * rhs` (applies `rhs` first, then `self`).
    #[allow(clippy::should_implement_trait)]
    #[inline]
    #[must_use]
    pub fn mul(self, rhs: Self) -> Self {
        Self {
            a: self.a * rhs.a + self.c * rhs.b,
            b: self.b * rhs.a + self.d * rhs.b,
            c: self.a * rhs.c + self.c * rhs.d,
            d: self.b * rhs.c + self.d * rhs.d,
            tx: self.a * rhs.tx + self.c * rhs.ty + self.tx,
            ty: self.b * rhs.tx + self.d * rhs.ty + self.ty,
        }
    }

    /// Transforms a 2D point `(x, y)`.
    #[inline]
    #[must_use]
    pub fn transform_point(self, x: f32, y: f32) -> [f32; 2] {
        [
            self.a * x + self.c * y + self.tx,
            self.b * x + self.d * y + self.ty,
        ]
    }

    /// Average linear scale factor (used to scale stroke widths accurately under non-identity transforms).
    #[inline]
    #[must_use]
    pub fn approx_scale(self) -> f32 {
        let sx = (self.a * self.a + self.b * self.b).sqrt();
        let sy = (self.c * self.c + self.d * self.d).sqrt();
        0.5 * (sx + sy)
    }
}

/// Computes the composition-to-viewport transform `(sx, sy, tx, ty)` for a [`LottieFit`] mode.
#[inline]
#[must_use]
pub fn compute_fit_transform(
    comp_w: f32,
    comp_h: f32,
    dst_w: f32,
    dst_h: f32,
    fit: LottieFit,
) -> Affine2D {
    if !comp_w.is_finite()
        || !comp_h.is_finite()
        || !dst_w.is_finite()
        || !dst_h.is_finite()
        || comp_w <= 0.0
        || comp_h <= 0.0
        || dst_w <= 0.0
        || dst_h <= 0.0
    {
        return Affine2D::IDENTITY;
    }
    let rx = dst_w / comp_w;
    let ry = dst_h / comp_h;
    match fit {
        LottieFit::Contain => {
            let s = rx.min(ry);
            Affine2D {
                a: s,
                b: 0.0,
                c: 0.0,
                d: s,
                tx: (dst_w - comp_w * s) * 0.5,
                ty: (dst_h - comp_h * s) * 0.5,
            }
        }
        LottieFit::Cover => {
            let s = rx.max(ry);
            Affine2D {
                a: s,
                b: 0.0,
                c: 0.0,
                d: s,
                tx: (dst_w - comp_w * s) * 0.5,
                ty: (dst_h - comp_h * s) * 0.5,
            }
        }
        LottieFit::Fill => Affine2D {
            a: rx,
            b: 0.0,
            c: 0.0,
            d: ry,
            tx: 0.0,
            ty: 0.0,
        },
    }
}

/// Evaluates cubic-bezier easing `Y(t)` where `X(t) = u` for control points
/// `(0,0) -> (ox,oy) -> (ix,iy) -> (1,1)`. Uses Newton-Raphson with bisection fallback (0 alloc).
#[inline]
#[must_use]
pub fn solve_cubic_bezier_easing(u: f32, ox: f32, oy: f32, ix: f32, iy: f32) -> f32 {
    if u <= 0.0 {
        return 0.0;
    }
    if u >= 1.0 {
        return 1.0;
    }
    if (ox - oy).abs() < 1e-5 && (ix - iy).abs() < 1e-5 {
        return u;
    }
    let x1 = ox.clamp(0.0, 1.0);
    let x2 = ix.clamp(0.0, 1.0);

    let ax = 3.0 * x1 - 3.0 * x2 + 1.0;
    let bx = 3.0 * x2 - 6.0 * x1;
    let cx = 3.0 * x1;

    let sample_x = |t: f32| ((ax * t + bx) * t + cx) * t;
    let sample_dx = |t: f32| (3.0 * ax * t + 2.0 * bx) * t + cx;

    let mut t = u;
    let mut lo = 0.0f32;
    let mut hi = 1.0f32;
    for _ in 0..8 {
        let x = sample_x(t) - u;
        if x.abs() < 1e-5 {
            break;
        }
        if x < 0.0 {
            lo = t;
        } else {
            hi = t;
        }
        let dx = sample_dx(t);
        if dx.abs() > 1e-5 {
            let next = t - x / dx;
            if next > lo && next < hi {
                t = next;
                continue;
            }
        }
        t = 0.5 * (lo + hi);
    }

    let ay = 3.0 * oy - 3.0 * iy + 1.0;
    let by = 3.0 * iy - 6.0 * oy;
    let cy = 3.0 * oy;
    ((ay * t + by) * t + cy) * t
}

/// One evaluated 2D vector path command in composition coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PathCmd {
    /// Start a new subpath at `(x, y)`.
    MoveTo(f32, f32),
    /// Straight line segment to `(x, y)`.
    LineTo(f32, f32),
    /// Cubic bezier curve with control points `(c1x, c1y)`, `(c2x, c2y)` and endpoint `(x, y)`.
    CubicTo(f32, f32, f32, f32, f32, f32),
    /// Close the active subpath back to its initial point.
    Close,
}

/// Appends a transformed rounded rectangle (`rc`) into `out`.
pub fn emit_rect_cmds(
    pos: [f32; 2],
    size: [f32; 2],
    radius: f32,
    ccw: bool,
    xf: Affine2D,
    out: &mut Vec<PathCmd>,
) {
    let hw = size[0].abs() * 0.5;
    let hh = size[1].abs() * 0.5;
    if hw <= 1e-5 || hh <= 1e-5 {
        return;
    }
    let cx = pos[0];
    let cy = pos[1];
    let r = radius.max(0.0).min(hw).min(hh);
    let left = cx - hw;
    let right = cx + hw;
    let top = cy - hh;
    let bottom = cy + hh;

    let push_move = |x: f32, y: f32, buf: &mut Vec<PathCmd>| {
        let p = xf.transform_point(x, y);
        buf.push(PathCmd::MoveTo(p[0], p[1]));
    };
    let push_line = |x: f32, y: f32, buf: &mut Vec<PathCmd>| {
        let p = xf.transform_point(x, y);
        buf.push(PathCmd::LineTo(p[0], p[1]));
    };
    let push_cubic = |x1: f32, y1: f32, x2: f32, y2: f32, x3: f32, y3: f32, buf: &mut Vec<PathCmd>| {
        let p1 = xf.transform_point(x1, y1);
        let p2 = xf.transform_point(x2, y2);
        let p3 = xf.transform_point(x3, y3);
        buf.push(PathCmd::CubicTo(p1[0], p1[1], p2[0], p2[1], p3[0], p3[1]));
    };

    if r <= 1e-4 {
        if ccw {
            push_move(right, top, out);
            push_line(left, top, out);
            push_line(left, bottom, out);
            push_line(right, bottom, out);
        } else {
            push_move(right, top, out);
            push_line(right, bottom, out);
            push_line(left, bottom, out);
            push_line(left, top, out);
        }
        out.push(PathCmd::Close);
        return;
    }

    let k = r * (1.0 - KAPPA);
    if ccw {
        push_move(right - r, top, out);
        push_line(left + r, top, out);
        push_cubic(left + k, top, left, top + k, left, top + r, out);
        push_line(left, bottom - r, out);
        push_cubic(left, bottom - k, left + k, bottom, left + r, bottom, out);
        push_line(right - r, bottom, out);
        push_cubic(right - k, bottom, right, bottom - k, right, bottom - r, out);
        push_line(right, top + r, out);
        push_cubic(right, top + k, right - k, top, right - r, top, out);
    } else {
        push_move(right, top + r, out);
        push_line(right, bottom - r, out);
        push_cubic(right, bottom - k, right - k, bottom, right - r, bottom, out);
        push_line(left + r, bottom, out);
        push_cubic(left + k, bottom, left, bottom - k, left, bottom - r, out);
        push_line(left, top + r, out);
        push_cubic(left, top + k, left + k, top, left + r, top, out);
        push_line(right - r, top, out);
        push_cubic(right - k, top, right, top + k, right, top + r, out);
    }
    out.push(PathCmd::Close);
}

/// Appends a transformed ellipse (`el`) approximated by 4 cubic bezier arcs into `out`.
pub fn emit_ellipse_cmds(
    pos: [f32; 2],
    size: [f32; 2],
    ccw: bool,
    xf: Affine2D,
    out: &mut Vec<PathCmd>,
) {
    let rx = size[0].abs() * 0.5;
    let ry = size[1].abs() * 0.5;
    if rx <= 1e-5 || ry <= 1e-5 {
        return;
    }
    let cx = pos[0];
    let cy = pos[1];
    let kx = rx * KAPPA;
    let ky = ry * KAPPA;

    let p0 = xf.transform_point(cx, cy - ry);
    out.push(PathCmd::MoveTo(p0[0], p0[1]));
    let mut cubic = |x1: f32, y1: f32, x2: f32, y2: f32, x3: f32, y3: f32| {
        let p1 = xf.transform_point(x1, y1);
        let p2 = xf.transform_point(x2, y2);
        let p3 = xf.transform_point(x3, y3);
        out.push(PathCmd::CubicTo(p1[0], p1[1], p2[0], p2[1], p3[0], p3[1]));
    };
    if ccw {
        cubic(cx - kx, cy - ry, cx - rx, cy - ky, cx - rx, cy);
        cubic(cx - rx, cy + ky, cx - kx, cy + ry, cx, cy + ry);
        cubic(cx + kx, cy + ry, cx + rx, cy + ky, cx + rx, cy);
        cubic(cx + rx, cy - ky, cx + kx, cy - ry, cx, cy - ry);
    } else {
        cubic(cx + kx, cy - ry, cx + rx, cy - ky, cx + rx, cy);
        cubic(cx + rx, cy + ky, cx + kx, cy + ry, cx, cy + ry);
        cubic(cx - kx, cy + ry, cx - rx, cy + ky, cx - rx, cy);
        cubic(cx - rx, cy - ky, cx - kx, cy - ry, cx, cy - ry);
    }
    out.push(PathCmd::Close);
}

/// Appends a transformed polystar (`sr`: star or regular polygon) into `out`.
#[allow(clippy::too_many_arguments)]
pub fn emit_polystar_cmds(
    is_star: bool,
    pos: [f32; 2],
    points: f32,
    rot_deg: f32,
    inner_r: f32,
    outer_r: f32,
    inner_round_pct: f32,
    outer_round_pct: f32,
    xf: Affine2D,
    out: &mut Vec<PathCmd>,
) {
    let n = points.floor().clamp(3.0, 128.0) as usize;
    let total_verts = if is_star { n * 2 } else { n };
    let step = core::f32::consts::TAU / (total_verts as f32);
    let base_angle = (rot_deg - 90.0).to_radians();
    let ir = inner_r.max(0.0);
    let or = outer_r.max(0.0);
    if or <= 1e-5 && ir <= 1e-5 {
        return;
    }

    let has_round = inner_round_pct.abs() > 1e-3 || outer_round_pct.abs() > 1e-3;
    let vertex_at = |idx: usize| -> (f32, f32, f32, f32) {
        let ang = base_angle + (idx as f32) * step;
        let is_outer = !is_star || (idx % 2 == 0);
        let r = if is_outer { or } else { ir };
        let round = if is_outer {
            outer_round_pct * 0.01
        } else {
            inner_round_pct * 0.01
        };
        let (s, c) = ang.sin_cos();
        (pos[0] + c * r, pos[1] + s * r, ang, round * r * 0.47829)
    };

    let (x0, y0, a0, rd0) = vertex_at(0);
    let p0 = xf.transform_point(x0, y0);
    out.push(PathCmd::MoveTo(p0[0], p0[1]));

    let (mut px, mut py, mut pa, mut prd) = (x0, y0, a0, rd0);
    for i in 1..=total_verts {
        let (nx, ny, na, nrd) = vertex_at(i % total_verts);
        if has_round && (prd.abs() > 1e-4 || nrd.abs() > 1e-4) {
            let cp1x = px - pa.sin() * prd;
            let cp1y = py + pa.cos() * prd;
            let cp2x = nx + na.sin() * nrd;
            let cp2y = ny - na.cos() * nrd;
            let c1 = xf.transform_point(cp1x, cp1y);
            let c2 = xf.transform_point(cp2x, cp2y);
            let p = xf.transform_point(nx, ny);
            out.push(PathCmd::CubicTo(c1[0], c1[1], c2[0], c2[1], p[0], p[1]));
        } else {
            let p = xf.transform_point(nx, ny);
            out.push(PathCmd::LineTo(p[0], p[1]));
        }
        px = nx;
        py = ny;
        pa = na;
        prd = nrd;
    }
    out.push(PathCmd::Close);
}
