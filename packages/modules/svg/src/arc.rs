//! SVG elliptical arcs (`A`/`a`, `<circle>`, `<ellipse>`, rounded `<rect>`) as cubic Béziers.
//!
//! The wire format carries only `MoveTo/LineTo/QuadTo/CubicTo/Close` (every native path API has
//! those), so arcs are converted once at parse time: SVG 2 implementation notes B.2.4
//! (endpoint → center parameterization, out-of-range radii scaled up per B.2.5), split into
//! segments of at most 90° whose cubic control distance `4/3 · tan(Δ/4)` keeps the radial error
//! below 0.03 % of the radius.

use core::f64::consts::{FRAC_PI_2, TAU};

use super::VectorPathCmd;

/// Appends the cubics of the arc from `from` to `to` (radii `rx`/`ry`, x-axis rotation in
/// degrees, SVG `large-arc` / `sweep` flags). Identical endpoints draw nothing; a zero radius
/// draws a straight line, both as the SVG spec requires.
pub(crate) fn push_arc(
    out: &mut Vec<VectorPathCmd>,
    from: (f32, f32),
    radii: (f32, f32),
    x_axis_rotation_deg: f32,
    large_arc: bool,
    sweep: bool,
    to: (f32, f32),
) {
    if from == to {
        return;
    }
    let (mut rx, mut ry) = (f64::from(radii.0).abs(), f64::from(radii.1).abs());
    if rx < 1e-9 || ry < 1e-9 || !rx.is_finite() || !ry.is_finite() {
        out.push(VectorPathCmd::LineTo(to.0, to.1));
        return;
    }
    let (x0, y0) = (f64::from(from.0), f64::from(from.1));
    let (x1, y1) = (f64::from(to.0), f64::from(to.1));
    let phi = f64::from(x_axis_rotation_deg).to_radians();
    let (sin_phi, cos_phi) = if phi.is_finite() { phi.sin_cos() } else { (0.0, 1.0) };

    // B.2.4 step 1: the midpoint in the ellipse's rotated frame.
    let (dx2, dy2) = ((x0 - x1) * 0.5, (y0 - y1) * 0.5);
    let x1p = cos_phi * dx2 + sin_phi * dy2;
    let y1p = -sin_phi * dx2 + cos_phi * dy2;
    // B.2.5: radii too small to reach both endpoints scale up uniformly.
    let lambda = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
    if lambda > 1.0 {
        let s = lambda.sqrt();
        rx *= s;
        ry *= s;
    }
    // Step 2: the center in the rotated frame.
    let (rx2, ry2) = (rx * rx, ry * ry);
    let den = rx2 * y1p * y1p + ry2 * x1p * x1p;
    let num = (rx2 * ry2 - den).max(0.0);
    let mut coef = if den > 0.0 { (num / den).sqrt() } else { 0.0 };
    if large_arc == sweep {
        coef = -coef;
    }
    let cxp = coef * rx * y1p / ry;
    let cyp = -coef * ry * x1p / rx;
    // Step 3: the center in user space and the start / sweep angles.
    let cx = cos_phi * cxp - sin_phi * cyp + (x0 + x1) * 0.5;
    let cy = sin_phi * cxp + cos_phi * cyp + (y0 + y1) * 0.5;
    let theta1 = ((y1p - cyp) / ry).atan2((x1p - cxp) / rx);
    let theta2 = ((-y1p - cyp) / ry).atan2((-x1p - cxp) / rx);
    let mut delta = theta2 - theta1;
    if sweep && delta < 0.0 {
        delta += TAU;
    } else if !sweep && delta > 0.0 {
        delta -= TAU;
    }

    let segments = (delta.abs() / FRAC_PI_2 - 1e-9).ceil().clamp(1.0, 4.0);
    let step = delta / segments;
    let k = 4.0 / 3.0 * (step * 0.25).tan();
    let map = |ux: f64, uy: f64| -> (f32, f32) {
        let (ex, ey) = (rx * ux, ry * uy);
        ((cx + cos_phi * ex - sin_phi * ey) as f32, (cy + sin_phi * ex + cos_phi * ey) as f32)
    };
    let mut a = theta1;
    for i in 0..segments as u32 {
        let b = a + step;
        let (sa, ca) = a.sin_cos();
        let (sb, cb) = b.sin_cos();
        let c1 = map(ca - k * sa, sa + k * ca);
        let c2 = map(cb + k * sb, sb - k * cb);
        // The final endpoint is the exact requested point, never a recomputed approximation.
        let end = if i + 1 == segments as u32 { to } else { map(cb, sb) };
        out.push(VectorPathCmd::CubicTo(c1.0, c1.1, c2.0, c2.1, end.0, end.1));
        a = b;
    }
}

/// Appends a closed axis-aligned ellipse (`MoveTo` at its rightmost point, two half arcs, `Close`).
#[cfg(feature = "markup")]
pub(crate) fn push_ellipse(out: &mut Vec<VectorPathCmd>, cx: f32, cy: f32, rx: f32, ry: f32) {
    let right = (cx + rx, cy);
    let left = (cx - rx, cy);
    out.push(VectorPathCmd::MoveTo(right.0, right.1));
    push_arc(out, right, (rx, ry), 0.0, false, true, left);
    push_arc(out, left, (rx, ry), 0.0, false, true, right);
    out.push(VectorPathCmd::Close);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Samples every cubic at several `t` and returns the worst distance from the circle.
    fn max_radial_error(cmds: &[VectorPathCmd], start: (f32, f32), c: (f64, f64), r: f64) -> f64 {
        let mut p0 = (f64::from(start.0), f64::from(start.1));
        let mut worst = 0.0f64;
        for cmd in cmds {
            let VectorPathCmd::CubicTo(x1, y1, x2, y2, x, y) = *cmd else { continue };
            let (p1, p2, p3) = (
                (f64::from(x1), f64::from(y1)),
                (f64::from(x2), f64::from(y2)),
                (f64::from(x), f64::from(y)),
            );
            for i in 0..=16 {
                let t = f64::from(i) / 16.0;
                let u = 1.0 - t;
                let bx = u * u * u * p0.0 + 3.0 * u * u * t * p1.0 + 3.0 * u * t * t * p2.0 + t * t * t * p3.0;
                let by = u * u * u * p0.1 + 3.0 * u * u * t * p1.1 + 3.0 * u * t * t * p2.1 + t * t * t * p3.1;
                worst = worst.max(((bx - c.0).hypot(by - c.1) - r).abs());
            }
            p0 = p3;
        }
        worst
    }

    #[test]
    fn quarter_half_and_full_arcs_stay_on_the_circle_and_end_exactly() {
        // Quarter: (10,0) -> (0,10) around the origin, sweep = positive angle direction.
        let mut out = Vec::new();
        push_arc(&mut out, (10.0, 0.0), (10.0, 10.0), 0.0, false, true, (0.0, 10.0));
        assert_eq!(out.len(), 1);
        assert!(matches!(out[0], VectorPathCmd::CubicTo(_, _, _, _, x, y) if x == 0.0 && y == 10.0));
        assert!(max_radial_error(&out, (10.0, 0.0), (0.0, 0.0), 10.0) < 10.0 * 3e-4);

        // Same endpoints, large arc: the 270° way round in 3 segments, same circle.
        out.clear();
        push_arc(&mut out, (10.0, 0.0), (10.0, 10.0), 0.0, true, false, (0.0, 10.0));
        assert_eq!(out.len(), 3);
        assert!(max_radial_error(&out, (10.0, 0.0), (0.0, 0.0), 10.0) < 10.0 * 3e-4);

        // Full ellipse = two half arcs = 4 cubics plus MoveTo/Close.
        out.clear();
        push_ellipse(&mut out, 12.0, 12.0, 10.0, 10.0);
        assert_eq!(out.len(), 6);
        assert_eq!(out[0], VectorPathCmd::MoveTo(22.0, 12.0));
        assert_eq!(out[5], VectorPathCmd::Close);
        assert!(max_radial_error(&out[1..5], (22.0, 12.0), (12.0, 12.0), 10.0) < 10.0 * 3e-4);
    }

    #[test]
    fn sweep_flag_picks_the_side_and_small_radii_scale_up() {
        // Radius 1 cannot span 10 units: scaled to the half-chord (5), center at the midpoint.
        let mut positive = Vec::new();
        push_arc(&mut positive, (0.0, 0.0), (1.0, 1.0), 0.0, false, true, (10.0, 0.0));
        assert_eq!(positive.len(), 2);
        assert!(max_radial_error(&positive, (0.0, 0.0), (5.0, 0.0), 5.0) < 5.0 * 3e-4);
        let mut negative = Vec::new();
        push_arc(&mut negative, (0.0, 0.0), (1.0, 1.0), 0.0, false, false, (10.0, 0.0));
        // y grows downwards: sweep=1 (positive angles) runs clockwise on screen over the top
        // (y = -5), sweep=0 under the bottom (y = +5).
        let mid_y = |c: &[VectorPathCmd]| match c[0] {
            VectorPathCmd::CubicTo(_, _, _, _, _, y) => y,
            _ => f32::NAN,
        };
        assert!(mid_y(&positive) < -4.9 && mid_y(&negative) > 4.9);
    }

    #[test]
    fn rotated_ellipse_and_degenerate_inputs() {
        let mut out = Vec::new();
        push_arc(&mut out, (3.0, 3.0), (5.0, 5.0), 0.0, false, true, (3.0, 3.0));
        assert!(out.is_empty(), "identical endpoints draw nothing");
        push_arc(&mut out, (0.0, 0.0), (0.0, 5.0), 0.0, false, true, (4.0, 4.0));
        assert_eq!(out, [VectorPathCmd::LineTo(4.0, 4.0)], "zero radius is a line");
        out.clear();
        push_arc(&mut out, (0.0, 0.0), (f32::NAN, 5.0), 0.0, false, true, (4.0, 4.0));
        assert_eq!(out, [VectorPathCmd::LineTo(4.0, 4.0)]);
        out.clear();
        // A 90°-rotated 10x5 ellipse is a 5x10 one: the half arc from top to bottom spans y.
        push_arc(&mut out, (0.0, -10.0), (10.0, 5.0), 90.0, false, true, (0.0, 10.0));
        let VectorPathCmd::CubicTo(.., ex, ey) = *out.last().unwrap() else { panic!() };
        assert_eq!((ex, ey), (0.0, 10.0));
        for cmd in &out {
            let VectorPathCmd::CubicTo(_, _, _, _, x, y) = *cmd else { panic!() };
            let (nx, ny) = (f64::from(x) / 5.0, f64::from(y) / 10.0);
            assert!((nx.hypot(ny) - 1.0).abs() < 1e-3, "({x}, {y}) off the rotated ellipse");
        }
    }
}
