//! SVG elliptical arcs (`A`/`a`, `<circle>`, `<ellipse>`, rounded `<rect>`) as cubic Béziers.
//!
//! The wire format carries only `MoveTo/LineTo/QuadTo/CubicTo/Close` (every native path API has
//! those), so arcs are converted once at parse time: SVG 2 implementation notes B.2.4
//! (endpoint → center parameterization, out-of-range radii scaled up per B.2.5), split into
//! segments of at most 90° whose cubic control distance `4/3 · tan(Δ/4)` keeps the radial error
//! below 0.03 % of the radius.
//!
//! [`CircularArc`] is the same construction for code that draws rings: gauges, dials, progress.

use core::f64::consts::{FRAC_PI_2, TAU};

use nativeview_abi::ColorRgba;

use super::{
    Affine2D, GradientStop, LinearGradient, Paint, SpreadMethod, StrokeCap, VectorPathCmd, VectorShape, MAX_SVG_GRADIENT_STOPS,
};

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

    let map = |ux: f64, uy: f64| -> (f32, f32) {
        let (ex, ey) = (rx * ux, ry * uy);
        ((cx + cos_phi * ex - sin_phi * ey) as f32, (cy + sin_phi * ex + cos_phi * ey) as f32)
    };
    push_sweep(out, theta1, delta, map, Some(to));
}

/// Appends the cubics of the unit-circle sweep `delta` from angle `theta`, mapped by `map`. `end`
/// replaces the recomputed last point with the exact requested one.
fn push_sweep(
    out: &mut Vec<VectorPathCmd>,
    theta: f64,
    delta: f64,
    map: impl Fn(f64, f64) -> (f32, f32),
    end: Option<(f32, f32)>,
) {
    let segments = (delta.abs() / FRAC_PI_2 - 1e-9).ceil().clamp(1.0, 4.0);
    let step = delta / segments;
    let k = 4.0 / 3.0 * (step * 0.25).tan();
    let mut a = theta;
    for i in 0..segments as u32 {
        let b = a + step;
        let (sa, ca) = a.sin_cos();
        let (sb, cb) = b.sin_cos();
        let c1 = map(ca - k * sa, sa + k * ca);
        let c2 = map(cb + k * sb, sb - k * cb);
        let last = i + 1 == segments as u32;
        let to = end.filter(|_| last).unwrap_or_else(|| map(cb, sb));
        out.push(VectorPathCmd::CubicTo(c1.0, c1.1, c2.0, c2.1, to.0, to.1));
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

/// Largest angle one shape of [`CircularArc::stroke_gradient`] covers: a linear gradient along the
/// chord follows the arc this far.
const GRADIENT_SLICE_RAD: f32 = core::f32::consts::PI / 9.0;
/// Color samples along one slice besides the authored stops.
const GRADIENT_SAMPLES: u32 = 4;
/// Length that keeps a round-capped stroke segment visible as a dot on every host.
const DOT_LENGTH: f32 = 0.01;

/// Part of a circle, as vector shapes with round caps.
///
/// Angles are radians in screen polar coordinates: `0` points to 3 o'clock and positive angles
/// run clockwise. Positions along the arc are fractions of its sweep.
///
/// ```rust
/// use nativeview_svg::{CircularArc, ColorRgba, SvgPicture};
///
/// // The 270° track of a gauge, open at the bottom, and its first 72 %.
/// let track = CircularArc::new((32.0, 32.0), 28.0, 135f32.to_radians(), 270f32.to_radians());
/// let picture = SvgPicture::new(
///     (0.0, 0.0, 64.0, 64.0),
///     vec![
///         track.stroke(8.0, ColorRgba::rgb(229, 229, 234)),
///         track.slice(0.0, 0.72).stroke(8.0, ColorRgba::rgb(52, 199, 89)),
///     ],
/// );
/// assert_eq!(picture.shape_count(), 2);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CircularArc {
    /// Center of the circle.
    pub center: (f32, f32),
    /// Radius of the circle (a stroke is centered on it).
    pub radius: f32,
    /// Angle the arc starts at.
    pub start_rad: f32,
    /// Signed angle the arc covers, clockwise when positive.
    pub sweep_rad: f32,
}

impl CircularArc {
    /// An arc around `center`. The sweep is limited to one turn; a non-finite or negative
    /// dimension makes an arc that draws nothing.
    pub fn new(center: (f32, f32), radius: f32, start_rad: f32, sweep_rad: f32) -> Self {
        const TURN: f32 = core::f32::consts::TAU;
        let finite = [center.0, center.1, radius, start_rad, sweep_rad].iter().all(|v| v.is_finite());
        Self {
            center: if finite { center } else { (0.0, 0.0) },
            radius: if finite { radius.max(0.0) } else { 0.0 },
            start_rad: if finite { start_rad } else { 0.0 },
            sweep_rad: if finite { sweep_rad.clamp(-TURN, TURN) } else { 0.0 },
        }
    }

    /// Whether the arc is a whole circle.
    #[inline]
    pub fn is_closed(&self) -> bool {
        self.sweep_rad.abs() >= core::f32::consts::TAU - 1e-4
    }

    /// Angle at fraction `t`.
    #[inline]
    pub fn angle_at(&self, t: f32) -> f32 {
        self.start_rad + self.sweep_rad * t
    }

    /// Point at fraction `t`, `outset` further from the center than the arc.
    pub fn point_at(&self, t: f32, outset: f32) -> (f32, f32) {
        let (sin, cos) = self.angle_at(t).sin_cos();
        let r = self.radius + outset;
        (self.center.0 + r * cos, self.center.1 + r * sin)
    }

    /// The part from fraction `from` to fraction `to` (counterclockwise when `to < from`).
    pub fn slice(&self, from: f32, to: f32) -> Self {
        Self::new(self.center, self.radius, self.angle_at(from), self.sweep_rad * (to - from))
    }

    /// The arc as a path: one `MoveTo` and at most four cubics, closed for a whole circle. Empty
    /// without a radius; a dot-sized line without a sweep.
    pub fn path(&self) -> Vec<VectorPathCmd> {
        if self.radius <= 0.0 {
            return Vec::new();
        }
        let start = self.point_at(0.0, 0.0);
        let mut out = Vec::with_capacity(6);
        out.push(VectorPathCmd::MoveTo(start.0, start.1));
        if self.sweep_rad.abs() * self.radius < DOT_LENGTH {
            out.push(VectorPathCmd::LineTo(start.0 + DOT_LENGTH, start.1));
            return out;
        }
        let (r, (cx, cy)) = (f64::from(self.radius), self.center);
        let map = |ux: f64, uy: f64| ((f64::from(cx) + r * ux) as f32, (f64::from(cy) + r * uy) as f32);
        push_sweep(&mut out, f64::from(self.start_rad), f64::from(self.sweep_rad), map, None);
        if self.is_closed() {
            out.push(VectorPathCmd::Close);
        }
        out
    }

    /// The arc stroked with round caps.
    pub fn stroke(&self, width: f32, paint: impl Into<Paint>) -> VectorShape {
        VectorShape::stroked(self.path(), paint, width)
    }

    /// The part `from..to` stroked in the colors `stops` has there, `stops` spanning the whole
    /// arc. Neighboring shapes overlap by the stroke's width, so the colors are drawn opaque. A
    /// whole circle meets itself in a straight seam.
    pub fn stroke_gradient(&self, width: f32, stops: &[GradientStop], from: f32, to: f32) -> Vec<VectorShape> {
        let part = self.slice(from, to);
        if stops.is_empty() || part.radius <= 0.0 {
            return Vec::new();
        }
        let slices = (part.sweep_rad.abs() / GRADIENT_SLICE_RAD).ceil().max(1.0);
        // A round cap paints half the width past a slice, in the colors its neighbor has there.
        let reach = if self.sweep_rad == 0.0 { 0.0 } else { width * 0.5 / (part.radius * self.sweep_rad.abs()) };
        let dir = if to < from { -1.0 } else { 1.0 };
        (0..slices as u32)
            .map(|i| {
                let at = |k: f32| from + (to - from) * k / slices;
                let (a, b) = (at(i as f32), at((i + 1) as f32));
                let shape = self.slice_gradient(width, stops, (a, b), reach * dir);
                let seam = part.is_closed() && (i == 0 || i + 1 == slices as u32);
                if seam { shape.with_stroke_cap(StrokeCap::Butt) } else { shape }
            })
            .collect()
    }

    /// One slice of [`Self::stroke_gradient`]: a linear gradient along its chord, longer by
    /// `reach` at both ends, with every color where the arc has it.
    fn slice_gradient(&self, width: f32, stops: &[GradientStop], (a, b): (f32, f32), reach: f32) -> VectorShape {
        let opaque = |color: ColorRgba| ColorRgba { a: 255, ..color };
        let path = self.slice(a, b).path();
        let (lo, hi) = (a - reach, b + reach);
        let (p0, p1) = (self.point_at(lo, 0.0), self.point_at(hi, 0.0));
        let (dx, dy) = (p1.0 - p0.0, p1.1 - p0.1);
        let len2 = dx * dx + dy * dy;
        if len2 < 1e-6 {
            return VectorShape::stroked(path, opaque(GradientStop::sample(stops, (a + b) * 0.5)), width);
        }
        let on_chord = |t: f32| {
            let p = self.point_at(t, 0.0);
            (((p.0 - p0.0) * dx + (p.1 - p0.1) * dy) / len2).clamp(0.0, 1.0)
        };
        let (min, max) = (lo.min(hi), lo.max(hi));
        let mut ramp: Vec<GradientStop> = (0..=GRADIENT_SAMPLES)
            .map(|k| lo + (hi - lo) * k as f32 / GRADIENT_SAMPLES as f32)
            .map(|t| GradientStop::new(on_chord(t), opaque(GradientStop::sample(stops, t))))
            .collect();
        let inside = stops.iter().enumerate().filter(|(i, s)| {
            s.offset > min && s.offset < max && (*i == 0 || stops[i - 1].offset != s.offset)
        });
        for (_, stop) in inside.take(MAX_SVG_GRADIENT_STOPS / 4) {
            // Both sides of the stop, so a jump between two stops at one place stays sharp.
            let before = stop.color;
            let after = stops.iter().rev().find(|s| s.offset == stop.offset).map_or(stop.color, |s| s.color);
            let (first, second) = if hi >= lo { (before, after) } else { (after, before) };
            ramp.push(GradientStop::new(on_chord(stop.offset), opaque(first)));
            ramp.push(GradientStop::new(on_chord(stop.offset), opaque(second)));
        }
        ramp.sort_by(|a, b| a.offset.total_cmp(&b.offset));
        let gradient = LinearGradient {
            x1: p0.0,
            y1: p0.1,
            x2: p1.0,
            y2: p1.1,
            stops: ramp.into(),
            spread: SpreadMethod::Pad,
            transform: Affine2D::IDENTITY,
        };
        VectorShape::stroked_gradient(path, gradient, width)
    }

    /// Fractions of `count` evenly spaced marks. An open arc has one at both ends; a whole
    /// circle's last mark stops short of its first.
    pub fn marks(&self, count: u32) -> impl Iterator<Item = f32> + use<> {
        let gaps = if self.is_closed() { count } else { count.saturating_sub(1) }.max(1) as f32;
        (0..count).map(move |i| i as f32 / gaps)
    }

    /// Appends the radial line at fraction `t` from `inner` to `outer` (outsets from the arc). An
    /// empty line is a dot of the stroke's width.
    pub fn push_tick(&self, out: &mut Vec<VectorPathCmd>, t: f32, inner: f32, outer: f32) {
        let (a, b) = (self.point_at(t, inner), self.point_at(t, if outer == inner { inner + DOT_LENGTH } else { outer }));
        out.push(VectorPathCmd::MoveTo(a.0, a.1));
        out.push(VectorPathCmd::LineTo(b.0, b.1));
    }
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

    const RED: ColorRgba = ColorRgba::rgb(255, 0, 0);
    const BLUE: ColorRgba = ColorRgba::rgb(0, 0, 255);

    fn near(a: (f32, f32), b: (f32, f32)) -> bool {
        (a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3
    }

    fn end(path: &[VectorPathCmd]) -> (f32, f32) {
        path.iter()
            .rev()
            .find_map(|c| match *c {
                VectorPathCmd::MoveTo(x, y) | VectorPathCmd::LineTo(x, y) | VectorPathCmd::CubicTo(.., x, y) => Some((x, y)),
                _ => None,
            })
            .expect("a point")
    }

    #[test]
    fn circular_arcs_run_clockwise_and_stay_on_the_circle() {
        use core::f32::consts::{PI, TAU};
        let half = CircularArc::new((50.0, 50.0), 40.0, 0.0, PI);
        assert!(near(half.point_at(0.0, 0.0), (90.0, 50.0)));
        assert!(near(half.point_at(0.5, 0.0), (50.0, 90.0)), "down is clockwise on screen");
        assert!(near(half.point_at(1.0, -10.0), (20.0, 50.0)));
        for sweep in [0.01, -1.0, PI * 1.5, TAU, -TAU] {
            let arc = CircularArc::new((50.0, 50.0), 40.0, 0.7, sweep);
            let path = arc.path();
            assert!(near(end(&path), arc.point_at(1.0, 0.0)), "sweep {sweep}");
            assert!(max_radial_error(&path[1..], arc.point_at(0.0, 0.0), (50.0, 50.0), 40.0) < 40.0 * 3e-4);
            assert_eq!(path.last() == Some(&VectorPathCmd::Close), arc.is_closed(), "sweep {sweep}");
        }
        assert_eq!(CircularArc::new((0.0, 0.0), 1.0, 0.0, 20.0).sweep_rad, TAU);
    }

    #[test]
    fn circular_arcs_without_size_are_dots_or_nothing() {
        let dot = CircularArc::new((10.0, 10.0), 5.0, 0.0, 0.0).path();
        assert_eq!(dot.len(), 2);
        assert!((end(&dot).0 - 15.0).abs() <= DOT_LENGTH * 1.1);
        for (r, start, sweep) in [
            (0.0, 0.0, 1.0),
            (-3.0, 0.0, 1.0),
            (f32::NAN, 0.0, 1.0),
            (f32::INFINITY, 0.0, 1.0),
            (5.0, f32::NAN, 1.0),
            (5.0, 0.0, f32::NEG_INFINITY),
        ] {
            let arc = CircularArc::new((0.0, 0.0), r, start, sweep);
            assert!(arc.path().is_empty(), "{arc:?}");
            assert!(arc.stroke_gradient(2.0, &[GradientStop::new(0.0, RED)], 0.0, 1.0).is_empty());
        }
    }

    #[test]
    fn slices_run_both_ways() {
        let arc = CircularArc::new((0.0, 0.0), 10.0, 1.0, 3.0);
        let back = arc.slice(0.5, 0.25);
        assert!(back.sweep_rad < 0.0);
        assert!(near(back.point_at(0.0, 0.0), arc.point_at(0.5, 0.0)));
        assert!(near(end(&back.path()), arc.point_at(0.25, 0.0)));
    }

    #[test]
    fn stops_interpolate_hold_and_jump() {
        let stops = [GradientStop::new(0.25, RED), GradientStop::new(0.75, BLUE)];
        assert_eq!((GradientStop::sample(&stops, 0.0), GradientStop::sample(&stops, 1.0)), (RED, BLUE));
        let mid = GradientStop::sample(&stops, 0.5);
        assert!(mid.r.abs_diff(128) <= 1 && mid.b.abs_diff(128) <= 1, "{mid:?}");
        assert!(GradientStop::sample(&stops, 0.3).r > 200, "near the first stop");
        assert_eq!(GradientStop::sample(&[], 0.5), ColorRgba::TRANSPARENT);
        let hard = [GradientStop::new(0.0, RED), GradientStop::new(0.5, RED), GradientStop::new(0.5, BLUE)];
        assert_eq!((GradientStop::sample(&hard, 0.49), GradientStop::sample(&hard, 0.5)), (RED, BLUE));
    }

    fn ramp(shape: &VectorShape) -> &[GradientStop] {
        shape.stroke_gradient.as_ref().expect("a gradient").stops()
    }

    #[test]
    fn a_gradient_part_keeps_the_colors_of_the_whole_arc() {
        let arc = CircularArc::new((0.0, 0.0), 50.0, 0.0, 3.0);
        let stops = [GradientStop::new(0.0, RED), GradientStop::new(1.0, BLUE)];
        for (from, to) in [(0.0, 1.0), (0.5, 1.0), (0.9, 0.2)] {
            let shapes = arc.stroke_gradient(4.0, &stops, from, to);
            assert!(shapes.len() <= 9, "{} shapes", shapes.len());
            for shape in &shapes {
                let ramp = ramp(shape);
                assert!(ramp.windows(2).all(|w| w[0].offset <= w[1].offset));
                assert!((2..=MAX_SVG_GRADIENT_STOPS).contains(&ramp.len()));
                assert!(ramp.iter().all(|s| s.color.a == 255));
                // The middle of the slice has the color of its place on the whole arc.
                let mid = GradientStop::sample(ramp, 0.5);
                assert!(mid.r > 0 || to == 1.0);
            }
            let first = GradientStop::sample(ramp(&shapes[0]), 0.0);
            let want = GradientStop::sample(&stops, from);
            assert!(first.r.abs_diff(want.r) < 12, "from {from}: {first:?} {want:?}");
        }
    }

    #[test]
    fn neighboring_gradient_shapes_agree_where_they_overlap() {
        let arc = CircularArc::new((0.0, 0.0), 40.0, 0.0, 4.7);
        let stops = [GradientStop::new(0.0, RED), GradientStop::new(1.0, BLUE)];
        let shapes = arc.stroke_gradient(10.0, &stops, 0.0, 1.0);
        let n = shapes.len() as f32;
        for (i, pair) in shapes.windows(2).enumerate() {
            let p = arc.point_at((i + 1) as f32 / n, 0.0);
            let at = |s: &VectorShape| {
                let Some(crate::Gradient::Linear(g)) = &s.stroke_gradient else { panic!() };
                let (dx, dy) = (g.x2 - g.x1, g.y2 - g.y1);
                GradientStop::sample(&g.stops, ((p.0 - g.x1) * dx + (p.1 - g.y1) * dy) / (dx * dx + dy * dy))
            };
            let (a, b) = (at(&pair[0]), at(&pair[1]));
            assert!(a.r.abs_diff(b.r) <= 3 && a.b.abs_diff(b.b) <= 3, "joint {i}: {a:?} {b:?}");
        }
    }

    #[test]
    fn a_closed_gradient_ring_ends_in_a_straight_seam_and_stops_stay_sharp() {
        let ring = CircularArc::new((0.0, 0.0), 40.0, 0.0, core::f32::consts::TAU);
        let stops = [GradientStop::new(0.0, RED), GradientStop::new(0.5, RED), GradientStop::new(0.5, BLUE)];
        let shapes = ring.stroke_gradient(10.0, &stops, 0.0, 1.0);
        let caps: Vec<_> = shapes.iter().map(|s| s.stroke_cap).collect();
        assert_eq!((caps[0], caps[caps.len() - 1]), (StrokeCap::Butt, StrokeCap::Butt));
        assert!(caps[1..caps.len() - 1].iter().all(|c| *c == StrokeCap::Round));
        let jumps = shapes.iter().flat_map(|s| ramp(s).windows(2)).filter(|w| w[0].offset == w[1].offset && w[0].color != w[1].color);
        assert!(jumps.count() >= 1);
        let open = ring.stroke_gradient(10.0, &stops, 0.0, 0.4);
        assert!(open.iter().all(|s| s.stroke_cap == StrokeCap::Round));
    }

    #[test]
    fn marks_reach_both_ends_of_an_open_arc_and_never_double_on_a_circle() {
        let open = CircularArc::new((0.0, 0.0), 10.0, 0.0, 3.0);
        assert_eq!(open.marks(5).collect::<Vec<_>>(), [0.0, 0.25, 0.5, 0.75, 1.0]);
        assert_eq!(open.marks(1).collect::<Vec<_>>(), [0.0]);
        assert_eq!(open.marks(0).count(), 0);
        let ring = CircularArc::new((0.0, 0.0), 10.0, 0.0, core::f32::consts::TAU);
        assert_eq!(ring.marks(4).collect::<Vec<_>>(), [0.0, 0.25, 0.5, 0.75]);
        let mut tick = Vec::new();
        open.push_tick(&mut tick, 0.0, -2.0, 2.0);
        assert_eq!(tick, [VectorPathCmd::MoveTo(8.0, 0.0), VectorPathCmd::LineTo(12.0, 0.0)]);
    }
}
