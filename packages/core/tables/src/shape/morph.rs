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

use crate::shape::types::{BoxShape, CornerKind, CornerSpec, DimCoord};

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

impl CornerKind {
    /// G2 smoothing of a continuous corner (`Round` `0`, `Smooth(s)` `s`, `Squircle` `1`); `None`
    /// for the other superellipse kinds.
    #[inline]
    fn smoothing(self) -> Option<f32> {
        match self {
            Self::Round => Some(0.0),
            Self::Smooth(s) => Some(if s.is_finite() { s.clamp(0.0, 1.0) } else { 0.0 }),
            Self::Squircle => Some(1.0),
            _ => None,
        }
    }

    /// The CSS `superellipse()` parameter `self` corresponds to: the keyword's parameter, `2` for
    /// `Squircle`, and for `Smooth(s)` the parameter `s` of the way from `round` to `squircle` in
    /// normalized half-corner units.
    #[inline]
    pub fn superellipse_param(self) -> f32 {
        match self {
            Self::Round => 1.0,
            Self::Squircle => 2.0,
            Self::Bevel => 0.0,
            Self::Scoop => -1.0,
            Self::Notch => f32::NEG_INFINITY,
            Self::Superellipse(k) => k,
            Self::Smooth(_) => {
                superellipse_from_half_corner(ROUND_HALF + self.smoothing().unwrap_or(0.0) * SMOOTH_BRANCH)
            }
        }
    }

    /// The corner shape `t` of the way from `self` to `to` (`t` clamped to `0..=1`; `0` gives
    /// `self`, `1` gives `to`, both exactly). See the [module docs](self) for the path taken.
    pub fn lerp(self, to: Self, t: f32) -> Self {
        let t = if t.is_nan() { 0.0 } else { t.clamp(0.0, 1.0) };
        let (from, to) = (self.canonical(), to.canonical());
        if t <= 0.0 || from == to {
            return from;
        }
        if t >= 1.0 {
            return to;
        }
        match (from.smoothing(), to.smoothing()) {
            (Some(a), Some(b)) => Self::Smooth(a + (b - a) * t).canonical(),
            (Some(s), None) => Self::smooth_to_axis(s, to, t),
            (None, Some(s)) => Self::smooth_to_axis(s, from, 1.0 - t),
            (None, None) => {
                let (a, b) = (from.half_corner(), to.half_corner());
                Self::Superellipse(superellipse_from_half_corner(a + (b - a) * t)).canonical()
            }
        }
    }

    #[inline]
    fn half_corner(self) -> f32 {
        superellipse_half_corner(self.superellipse_param())
    }

    /// `t` of the way from the G2 corner of smoothing `s` to the superellipse `axis` kind, through
    /// `Round`.
    fn smooth_to_axis(s: f32, axis: Self, t: f32) -> Self {
        let smooth_len = s * SMOOTH_BRANCH;
        let axis_delta = axis.half_corner() - ROUND_HALF;
        let travelled = t * (smooth_len + axis_delta.abs());
        if travelled < smooth_len {
            return Self::Smooth(s * (1.0 - travelled / smooth_len)).canonical();
        }
        let along = if axis_delta == 0.0 { 1.0 } else { (travelled - smooth_len) / axis_delta.abs() };
        Self::Superellipse(superellipse_from_half_corner(ROUND_HALF + axis_delta * along)).canonical()
    }
}

impl DimCoord {
    /// `self + (to - self) * t` per component (CSS `calc()` interpolation; `t` may overshoot).
    #[inline]
    pub fn lerp(self, to: Self, t: f32) -> Self {
        Self::new(self.pct + (to.pct - self.pct) * t, self.px + (to.px - self.px) * t)
    }
}

impl CornerSpec {
    /// The corner `t` of the way from `self` to `to`: the radius interpolates linearly (a spring
    /// overshooting `t` past `0..=1` extrapolates it, never below zero) and the kind per
    /// [`CornerKind::lerp`].
    #[inline]
    pub fn lerp(self, to: Self, t: f32) -> Self {
        let r = self.radius.lerp(to.radius, t);
        Self { radius: DimCoord::new(r.pct.max(0.0), r.px.max(0.0)), kind: self.kind.lerp(to.kind, t) }
    }
}

/// Edge insets `[top, right, bottom, left]` and corners of a rect-like shape: `Rect`, `Inset`,
/// and `Capsule` (round corners of half the shorter side).
fn rect_parts(shape: &BoxShape) -> Option<([DimCoord; 4], [CornerSpec; 4])> {
    match *shape {
        BoxShape::Rect { corners } => Some(([DimCoord::ZERO; 4], corners)),
        BoxShape::Inset { top, right, bottom, left, corners } => Some(([top, right, bottom, left], corners)),
        BoxShape::Capsule => Some(([DimCoord::ZERO; 4], [CornerSpec::round(DimCoord::frac(0.5)); 4])),
        _ => None,
    }
}

impl BoxShape {
    /// The shape `t` of the way from `self` to `to`, `None` when the two cannot interpolate
    /// (a transition then switches at its end).
    ///
    /// Rect-like shapes (`Rect`, `Inset`, `Capsule`) interpolate edge insets and every corner
    /// ([`CornerSpec::lerp`]); the result is a `Rect` when both ends have no insets, else an
    /// `Inset`. Circles and ellipses interpolate center and radii. `t = 0` and `t = 1` reproduce
    /// the geometry of the ends exactly. Never allocates.
    pub fn lerp(&self, to: &Self, t: f32) -> Option<Self> {
        let t = if t.is_nan() { 0.0 } else { t };
        if let (Some((ia, ca)), Some((ib, cb))) = (rect_parts(self), rect_parts(to)) {
            let corners = core::array::from_fn(|i| ca[i].lerp(cb[i], t));
            let no_insets = |s: &Self| !matches!(s, Self::Inset { .. });
            return Some(if no_insets(self) && no_insets(to) {
                Self::Rect { corners }
            } else {
                let [top, right, bottom, left] = core::array::from_fn(|i| ia[i].lerp(ib[i], t));
                Self::Inset { top, right, bottom, left, corners }
            });
        }
        match (self, to) {
            (&Self::Circle { cx, cy, radius }, &Self::Circle { cx: cx2, cy: cy2, radius: r2 }) => Some(Self::Circle {
                cx: cx.lerp(cx2, t),
                cy: cy.lerp(cy2, t),
                radius: non_neg(radius.lerp(r2, t)),
            }),
            (&Self::Ellipse { cx, cy, rx, ry }, &Self::Ellipse { cx: cx2, cy: cy2, rx: rx2, ry: ry2 }) => {
                Some(Self::Ellipse {
                    cx: cx.lerp(cx2, t),
                    cy: cy.lerp(cy2, t),
                    rx: non_neg(rx.lerp(rx2, t)),
                    ry: non_neg(ry.lerp(ry2, t)),
                })
            }
            _ => None,
        }
    }
}

#[inline]
fn non_neg(c: DimCoord) -> DimCoord {
    DimCoord::new(c.pct.max(0.0), c.px.max(0.0))
}
