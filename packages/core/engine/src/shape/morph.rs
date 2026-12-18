//! Interpolation of corner shapes and rect-like [`BoxShape`]s for transitions and keyframes.
//!
//! Corner kinds interpolate like CSS Borders 4 `corner-shape`: every superellipse keyword is a
//! point on one parameter axis (`notch` `-inf`, `scoop` `-1`, `bevel` `0`, `round` `1`,
//! `squircle` `2`, square `+inf`), and the parameter is interpolated through its *normalized half
//! corner* ([`superellipse_half_corner`]) so the motion looks even across the whole range.
//!
//! The native G2 [`CornerKind::Squircle`] is not a superellipse: it sits on its own branch that
//! meets the axis at `Round`, parametrized by the G2 smoothing ([`CornerKind::Smooth`]). A
//! transition between two G2 corners (`Round` ↔ `Squircle`, the `Circular` ↔ `Continuous` corner
//! curve) blends the smoothing; a transition from a G2 corner to another superellipse first
//! un-smooths to `Round`, then moves along the axis, splitting the time by path length (the
//! smoothing branch counts as long as the `round` → `squircle` stretch of the axis).

use nativeview_tables::shape::{BoxShape, CornerKind, CornerSpec, DimCoord, RectShape};

/// Normalized half corner of CSS `superellipse(k)` (CSS Borders 4 "superellipse interpolation"):
/// `0` for `-inf` (notch), `0.5` for `0` (bevel), `1` for `+inf` (square), otherwise
/// `0.5^(1 / 2^|k|)`, mirrored to `1 - x` for negative `k`. NaN maps to `round` (`k = 1`).
#[inline]
pub fn superellipse_half_corner(k: f32) -> f32 {
    if k.is_nan() {
        return superellipse_half_corner(1.0);
    }
    if k == f32::NEG_INFINITY {
        return 0.0;
    }
    if k == f32::INFINITY {
        return 1.0;
    }
    let convex = 0.5f32.powf(1.0 / 2.0f32.powf(k.abs()));
    if k < 0.0 { 1.0 - convex } else { convex }
}

/// Inverse of [`superellipse_half_corner`]: the superellipse parameter of a normalized half
/// corner `v` (clamped to `0..=1`; `0` gives `-inf`, `0.5` gives `0`, `1` gives `+inf`).
#[inline]
pub fn superellipse_from_half_corner(v: f32) -> f32 {
    let v = if v.is_nan() { 0.5 } else { v.clamp(0.0, 1.0) };
    if v <= 0.0 {
        return f32::NEG_INFINITY;
    }
    if v >= 1.0 {
        return f32::INFINITY;
    }
    if v == 0.5 {
        return 0.0;
    }
    let convex = if v < 0.5 { 1.0 - v } else { v };
    let k = (0.5f32.ln() / convex.ln()).log2();
    if v < 0.5 { -k } else { k }
}

/// Normalized half corner of `round` (`superellipse(1)`, `sqrt(0.5)`).
const ROUND_HALF: f32 = core::f32::consts::FRAC_1_SQRT_2;
/// Length of the G2 smoothing branch in half-corner units: the `round` → `squircle` stretch of
/// the superellipse axis (`0.5^(1/4) - sqrt(0.5)`).
const SMOOTH_BRANCH: f32 = 0.840_896_4 - ROUND_HALF;

#[inline]
fn corner_smoothing(kind: CornerKind) -> Option<f32> {
    match kind {
        CornerKind::Round => Some(0.0),
        CornerKind::Smooth(s) => Some(if s.is_finite() { s.clamp(0.0, 1.0) } else { 0.0 }),
        CornerKind::Squircle => Some(1.0),
        _ => None,
    }
}

#[inline]
fn half_corner_of(kind: CornerKind) -> f32 {
    superellipse_half_corner(kind.superellipse_param())
}

fn smooth_to_axis(s: f32, axis: CornerKind, t: f32) -> CornerKind {
    let smooth_len = s * SMOOTH_BRANCH;
    let axis_delta = half_corner_of(axis) - ROUND_HALF;
    let travelled = t * (smooth_len + axis_delta.abs());
    if travelled < smooth_len {
        return CornerKind::Smooth(s * (1.0 - travelled / smooth_len)).canonical();
    }
    let along = if axis_delta == 0.0 { 1.0 } else { (travelled - smooth_len) / axis_delta.abs() };
    CornerKind::Superellipse(superellipse_from_half_corner(ROUND_HALF + axis_delta * along)).canonical()
}

/// Superellipse parameter query extension on [`CornerKind`].
pub trait CornerKindExt {
    /// The CSS `superellipse()` parameter `self` corresponds to: the keyword's parameter, `2` for
    /// `Squircle`, and for `Smooth(s)` the parameter `s` of the way from `round` to `squircle` in
    /// normalized half-corner units.
    fn superellipse_param(self) -> f32;
}

impl CornerKindExt for CornerKind {
    #[inline]
    fn superellipse_param(self) -> f32 {
        match self {
            Self::Round => 1.0,
            Self::Squircle => 2.0,
            Self::Bevel => 0.0,
            Self::Scoop => -1.0,
            Self::Notch => f32::NEG_INFINITY,
            Self::Superellipse(k) => k,
            Self::Smooth(_) => {
                superellipse_from_half_corner(ROUND_HALF + corner_smoothing(self).unwrap_or(0.0) * SMOOTH_BRANCH)
            }
        }
    }
}

/// Linear / superellipse-axis interpolation for corner and rect-shape value types.
pub trait ShapeLerp: Sized {
    /// Interpolates `self` toward `to` by progress `t`.
    fn lerp(self, to: Self, t: f32) -> Self;
}

impl ShapeLerp for CornerKind {
    fn lerp(self, to: Self, t: f32) -> Self {
        let t = if t.is_nan() { 0.0 } else { t.clamp(0.0, 1.0) };
        let (from, to) = (self.canonical(), to.canonical());
        if t <= 0.0 || from == to {
            return from;
        }
        if t >= 1.0 {
            return to;
        }
        match (corner_smoothing(from), corner_smoothing(to)) {
            (Some(a), Some(b)) => Self::Smooth(a + (b - a) * t).canonical(),
            (Some(s), None) => smooth_to_axis(s, to, t),
            (None, Some(s)) => smooth_to_axis(s, from, 1.0 - t),
            (None, None) => {
                let (a, b) = (half_corner_of(from), half_corner_of(to));
                Self::Superellipse(superellipse_from_half_corner(a + (b - a) * t)).canonical()
            }
        }
    }
}

impl ShapeLerp for DimCoord {
    #[inline]
    fn lerp(self, to: Self, t: f32) -> Self {
        Self::new(self.pct + (to.pct - self.pct) * t, self.px + (to.px - self.px) * t)
    }
}

impl ShapeLerp for CornerSpec {
    #[inline]
    fn lerp(self, to: Self, t: f32) -> Self {
        let r = self.radius.lerp(to.radius, t);
        Self { radius: DimCoord::new(r.pct.max(0.0), r.px.max(0.0)), kind: self.kind.lerp(to.kind, t) }
    }
}

impl ShapeLerp for RectShape {
    #[inline]
    fn lerp(self, to: Self, t: f32) -> Self {
        let t = if t.is_nan() { 0.0 } else { t };
        let corners = core::array::from_fn(|i| self.corners[i].lerp(to.corners[i], t));
        let insets = match (self.insets, to.insets) {
            (None, None) => None,
            (a, b) => {
                let (a, b) = (a.unwrap_or([DimCoord::ZERO; 4]), b.unwrap_or([DimCoord::ZERO; 4]));
                Some(core::array::from_fn(|i| a[i].lerp(b[i], t)))
            }
        };
        Self { insets, corners }
    }
}

/// The shape `t` of the way from `from` to `to`, `None` when the two cannot interpolate
/// (a transition then switches at its end).
///
/// Rect-like shapes (`Rect`, `Inset`, `Capsule`) interpolate as [`RectShape`]. Circles and
/// ellipses interpolate center and radii. `t = 0` and `t = 1` reproduce the geometry of the ends
/// exactly. Never allocates.
pub fn lerp_box_shape(from: &BoxShape, to: &BoxShape, t: f32) -> Option<BoxShape> {
    let t = if t.is_nan() { 0.0 } else { t };
    if let (Some(a), Some(b)) = (RectShape::of(from), RectShape::of(to)) {
        return Some(a.lerp(b, t).to_box_shape());
    }
    match (from, to) {
        (&BoxShape::Circle { cx, cy, radius }, &BoxShape::Circle { cx: cx2, cy: cy2, radius: r2 }) => {
            Some(BoxShape::Circle {
                cx: cx.lerp(cx2, t),
                cy: cy.lerp(cy2, t),
                radius: non_neg(radius.lerp(r2, t)),
            })
        }
        (
            &BoxShape::Ellipse { cx, cy, rx, ry },
            &BoxShape::Ellipse { cx: cx2, cy: cy2, rx: rx2, ry: ry2 },
        ) => Some(BoxShape::Ellipse {
            cx: cx.lerp(cx2, t),
            cy: cy.lerp(cy2, t),
            rx: non_neg(rx.lerp(rx2, t)),
            ry: non_neg(ry.lerp(ry2, t)),
        }),
        _ => None,
    }
}

#[inline]
fn non_neg(c: DimCoord) -> DimCoord {
    DimCoord::new(c.pct.max(0.0), c.px.max(0.0))
}
