//! SVG elliptical arcs (`A`/`a`, `<circle>`, `<ellipse>`, rounded `<rect>`) as cubic Béziers.
//!
//! The wire format carries only `MoveTo/LineTo/QuadTo/CubicTo/Close` (every native path API has
//! those), so arcs are converted once at parse time: SVG 2 implementation notes B.2.4
//! (endpoint → center parameterization, out-of-range radii scaled up per B.2.5), split into
//! segments of at most 90° whose cubic control distance `4/3 · tan(Δ/4)` keeps the radial error
//! below 0.03 % of the radius.
//!
//! [`CircularArc`] is the same construction for code that draws rings: gauges, dials, progress.

use core::f64::consts::{FRAC_PI_2, PI, TAU};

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

    /// An annular sector (or pie wedge when `inner_radius <= 0`) spanning this arc between
    /// `inner_radius` and `outer_radius`. Empty when radii or sweep are degenerate.
    pub fn sector(&self, inner_radius: f32, outer_radius: f32) -> Vec<VectorPathCmd> {
        if !inner_radius.is_finite() || !outer_radius.is_finite() || self.sweep_rad.abs() < 1e-6 {
            return Vec::new();
        }
        let inner = inner_radius.max(0.0);
        let outer = outer_radius.max(0.0);
        if outer <= inner + 1e-6 {
            return Vec::new();
        }
        let (cx, cy) = self.center;
        let map_r = |r: f32| move |ux: f64, uy: f64| {
            ((f64::from(cx) + f64::from(r) * ux) as f32, (f64::from(cy) + f64::from(r) * uy) as f32)
        };
        let pt = |r: f32, angle: f32| {
            let (s, c) = angle.sin_cos();
            (cx + r * c, cy + r * s)
        };
        if inner <= 1e-6 {
            if self.is_closed() {
                return Self::new(self.center, outer, self.start_rad, self.sweep_rad).path();
            }
            let mut out = Vec::with_capacity(8);
            let start = pt(outer, self.start_rad);
            out.push(VectorPathCmd::MoveTo(cx, cy));
            out.push(VectorPathCmd::LineTo(start.0, start.1));
            push_sweep(&mut out, f64::from(self.start_rad), f64::from(self.sweep_rad), map_r(outer), None);
            out.push(VectorPathCmd::Close);
            return out;
        }
        if self.is_closed() {
            let mut out = Self::new(self.center, outer, self.start_rad, self.sweep_rad).path();
            out.extend(Self::new(self.center, inner, self.start_rad, -self.sweep_rad).path());
            return out;
        }
        let end_rad = self.start_rad + self.sweep_rad;
        let mut out = Vec::with_capacity(12);
        let o_start = pt(outer, self.start_rad);
        let i_end = pt(inner, end_rad);
        out.push(VectorPathCmd::MoveTo(o_start.0, o_start.1));
        push_sweep(&mut out, f64::from(self.start_rad), f64::from(self.sweep_rad), map_r(outer), None);
        out.push(VectorPathCmd::LineTo(i_end.0, i_end.1));
        push_sweep(&mut out, f64::from(end_rad), f64::from(-self.sweep_rad), map_r(inner), None);
        out.push(VectorPathCmd::Close);
        out
    }

    /// The arc stroked with round caps.
    pub fn stroke(&self, width: f32, paint: impl Into<Paint>) -> VectorShape {
        VectorShape::stroked(self.path(), paint, width)
    }

    /// The part `from..to` stroked in the colors `stops` has there, `stops` spanning the whole
    /// arc. Opaque gradients use overlapping round-cap slices; translucent gradients preserve
    /// stop alpha without double-blending (a single stroked chord gradient for sweeps `<= 126°`,
    /// or non-overlapping butt-capped slices with flush semicircular endcaps for wider sweeps).
    pub fn stroke_gradient(&self, width: f32, stops: &[GradientStop], from: f32, to: f32) -> Vec<VectorShape> {
        let part = self.slice(from, to);
        if stops.is_empty() || part.radius <= 0.0 {
            return Vec::new();
        }
        let has_alpha = stops.iter().any(|s| s.color.a < 255);
        if has_alpha {
            return self.stroke_gradient_alpha(width, stops, from, to, &part);
        }
        let slices = (part.sweep_rad.abs() / GRADIENT_SLICE_RAD).ceil().max(1.0);
        // A round cap paints half the width past a slice, in the colors its neighbor has there.
        let reach = if self.sweep_rad == 0.0 { 0.0 } else { width * 0.5 / (part.radius * self.sweep_rad.abs()) };
        let dir = if to < from { -1.0 } else { 1.0 };
        (0..slices as u32)
            .map(|i| {
                let at = |k: f32| from + (to - from) * k / slices;
                let (a, b) = (at(i as f32), at((i + 1) as f32));
                let shape = self.slice_gradient(width, stops, (a, b), reach * dir, false);
                let seam = part.is_closed() && (i == 0 || i + 1 == slices as u32);
                if seam { shape.with_stroke_cap(StrokeCap::Butt) } else { shape }
            })
            .collect()
    }

    fn stroke_gradient_alpha(&self, width: f32, stops: &[GradientStop], from: f32, to: f32, part: &Self) -> Vec<VectorShape> {
        const SINGLE_SLICE_MAX_RAD: f32 = 2.2;
        let dir = if part.sweep_rad < 0.0 { -1.0 } else { 1.0 };
        if !part.is_closed() && part.sweep_rad.abs() <= SINGLE_SLICE_MAX_RAD {
            let reach = if self.sweep_rad == 0.0 { 0.0 } else { width * 0.5 / (part.radius * self.sweep_rad.abs()) };
            let dir_t = if to < from { -1.0 } else { 1.0 };
            return vec![self.slice_gradient(width, stops, (from, to), reach * dir_t, true)];
        }
        let slices = (part.sweep_rad.abs() / (FRAC_PI_2 as f32)).ceil().max(2.0);
        let mut out = Vec::with_capacity(slices as usize + 2);
        for i in 0..slices as u32 {
            let at = |k: f32| from + (to - from) * k / slices;
            let (a, b) = (at(i as f32), at((i + 1) as f32));
            out.push(self.slice_gradient(width, stops, (a, b), 0.0, true).with_stroke_cap(StrokeCap::Butt));
        }
        if !part.is_closed() {
            let cap_r = width * 0.5;
            for (t, sweep_sign) in [(from, -dir), (to, dir)] {
                let c = GradientStop::sample(stops, t);
                if c.a > 0 {
                    let cap = Self::new(self.point_at(t, 0.0), cap_r, self.angle_at(t), sweep_sign * (PI as f32))
                        .sector(0.0, cap_r);
                    out.push(VectorShape::filled(cap, c));
                }
            }
        }
        out
    }

    /// One slice of [`Self::stroke_gradient`]: a linear gradient along its chord, longer by
    /// `reach` at both ends, with every color where the arc has it.
    fn slice_gradient(&self, width: f32, stops: &[GradientStop], (a, b): (f32, f32), reach: f32, keep_alpha: bool) -> VectorShape {
        let map_color = |color: ColorRgba| if keep_alpha { color } else { ColorRgba { a: 255, ..color } };
        let path = self.slice(a, b).path();
        let (lo, hi) = (a - reach, b + reach);
        let (p0, p1) = (self.point_at(lo, 0.0), self.point_at(hi, 0.0));
        let (dx, dy) = (p1.0 - p0.0, p1.1 - p0.1);
        let len2 = dx * dx + dy * dy;
        if len2 < 1e-6 {
            return VectorShape::stroked(path, map_color(GradientStop::sample(stops, (a + b) * 0.5)), width);
        }
        let on_chord = |t: f32| {
            let p = self.point_at(t, 0.0);
            (((p.0 - p0.0) * dx + (p.1 - p0.1) * dy) / len2).clamp(0.0, 1.0)
        };
        let (min, max) = (lo.min(hi), lo.max(hi));
        let samples = if keep_alpha { 8 } else { GRADIENT_SAMPLES };
        let mut ramp: Vec<GradientStop> = (0..=samples)
            .map(|k| lo + (hi - lo) * k as f32 / samples as f32)
            .map(|t| GradientStop::new(on_chord(t), map_color(GradientStop::sample(stops, t))))
            .collect();
        let inside = stops.iter().enumerate().filter(|(i, s)| {
            s.offset > min && s.offset < max && (*i == 0 || stops[i - 1].offset != s.offset)
        });
        for (_, stop) in inside.take(MAX_SVG_GRADIENT_STOPS / 4) {
            // Both sides of the stop, so a jump between two stops at one place stays sharp.
            let before = stop.color;
            let after = stops.iter().rev().find(|s| s.offset == stop.offset).map_or(stop.color, |s| s.color);
            let (first, second) = if hi >= lo { (before, after) } else { (after, before) };
            ramp.push(GradientStop::new(on_chord(stop.offset), map_color(first)));
            ramp.push(GradientStop::new(on_chord(stop.offset), map_color(second)));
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
mod tests;
