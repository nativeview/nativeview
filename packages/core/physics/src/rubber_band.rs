//! Resistance against a pull: [`RubberBandSpec`] approaches a limit (overscroll),
//! [`StretchResistance`] has none (a strap that keeps stretching). Both map forward and back exactly.

use crate::positive_or;

/// Default Apple UIScrollView resistance coefficient (`0.55`).
pub const DEFAULT_RUBBER_BAND_C: f32 = 0.55;
/// Default minimum viewport dimension floor (`200.0` logical px) preventing overly tight clamping
/// on small scroll areas.
pub const DEFAULT_MIN_RUBBER_VIEWPORT: f32 = 200.0;

/// Asymptotic rubber-band drag resistance:
/// `visual = sign(raw) * (c * |raw| * D) / (D + c * |raw|)` where `D = max(viewport, min_viewport)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RubberBandSpec {
    /// Elasticity coefficient (`0.55` on Apple platforms).
    pub c: f32,
    /// Minimum viewport dimension floor (logical px).
    pub min_viewport: f32,
}

impl Default for RubberBandSpec {
    #[inline]
    fn default() -> Self {
        Self::APPLE
    }
}

impl RubberBandSpec {
    /// Canonical Apple UIScrollView rubber-band resistance (`c = 0.55`, `min_viewport = 200.0`).
    pub const APPLE: Self = Self {
        c: DEFAULT_RUBBER_BAND_C,
        min_viewport: DEFAULT_MIN_RUBBER_VIEWPORT,
    };

    /// Creates a sanitized [`RubberBandSpec`].
    #[inline]
    pub fn new(c: f32, min_viewport: f32) -> Self {
        Self {
            c: positive_or(c, DEFAULT_RUBBER_BAND_C),
            min_viewport: positive_or(min_viewport, DEFAULT_MIN_RUBBER_VIEWPORT),
        }
    }

    /// Canonical Apple rubber-band preset.
    #[inline]
    pub const fn apple() -> Self {
        Self::APPLE
    }

    /// Maps raw overscroll pull distance to damped visual overscroll displacement.
    #[inline]
    pub fn forward(self, raw: f32, viewport: f32) -> f32 {
        if !raw.is_finite() || raw == 0.0 {
            return 0.0;
        }
        let c = f64::from(positive_or(self.c, DEFAULT_RUBBER_BAND_C));
        let min_vp = f64::from(positive_or(self.min_viewport, DEFAULT_MIN_RUBBER_VIEWPORT));
        let d = if viewport.is_finite() {
            f64::from(viewport).max(min_vp)
        } else {
            min_vp
        };
        let c_abs = c * f64::from(raw).abs();
        let mag = (c_abs * d) / (d + c_abs);
        let mag = if mag.is_finite() { mag.min(d) } else { d };
        let res = (f64::from(raw.signum()) * mag) as f32;
        if res.is_finite() {
            res
        } else {
            raw.signum() * (d as f32)
        }
    }

    /// Exact inverse of [`Self::forward`] for smooth drag unwinding (clamps visual magnitude to
    /// `0.95 * D` so the asymptote never divides by zero).
    #[inline]
    pub fn inverse(self, visual: f32, viewport: f32) -> f32 {
        if !visual.is_finite() || visual == 0.0 {
            return 0.0;
        }
        let c = f64::from(positive_or(self.c, DEFAULT_RUBBER_BAND_C));
        let min_vp = f64::from(positive_or(self.min_viewport, DEFAULT_MIN_RUBBER_VIEWPORT));
        let d = if viewport.is_finite() {
            f64::from(viewport).max(min_vp)
        } else {
            min_vp
        };
        let v = f64::from(visual).abs().min(d * 0.95);
        let mag = (v * d) / (c * (d - v));
        let res = (f64::from(visual.signum()) * mag) as f32;
        if res.is_finite() {
            res
        } else {
            visual.signum() * f32::MAX
        }
    }
}

/// Resistance that rises with the pull and never reaches a limit:
/// `given = give / exponent * ((1 + pull / give)^exponent - 1)`.
///
/// The first pixel of pull moves by one pixel, every further one by less.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StretchResistance {
    /// Pull in px over which the resistance sets in: the larger, the softer.
    pub give: f32,
    /// How much long pulls still move, between `0` (hardly) and `1` (no resistance).
    pub exponent: f32,
}

impl Default for StretchResistance {
    #[inline]
    fn default() -> Self {
        Self::STRAP
    }
}

impl StretchResistance {
    /// A woven strap.
    pub const STRAP: Self = Self { give: 90.0, exponent: 0.55 };

    /// Creates a sanitized [`StretchResistance`].
    #[inline]
    pub fn new(give: f32, exponent: f32) -> Self {
        Self { give, exponent }.sanitized()
    }

    fn sanitized(self) -> Self {
        Self {
            give: positive_or(self.give, Self::STRAP.give),
            exponent: positive_or(self.exponent, Self::STRAP.exponent).min(1.0),
        }
    }

    /// Maps a pull distance to how far it moves.
    #[inline]
    pub fn forward(self, pull: f32) -> f32 {
        if !pull.is_finite() {
            return 0.0;
        }
        let Self { give, exponent } = self.sanitized();
        let (give, exponent) = (f64::from(give), f64::from(exponent));
        let moved = give / exponent * ((exponent * (f64::from(pull).abs() / give).ln_1p()).exp_m1());
        moved.copysign(f64::from(pull)) as f32
    }

    /// Exact inverse of [`Self::forward`].
    #[inline]
    pub fn inverse(self, moved: f32) -> f32 {
        if !moved.is_finite() {
            return 0.0;
        }
        let Self { give, exponent } = self.sanitized();
        let (give, exponent) = (f64::from(give), f64::from(exponent));
        let pull = give * (((f64::from(moved).abs() * exponent / give).ln_1p() / exponent).exp_m1());
        (pull.min(f64::from(f32::MAX))).copysign(f64::from(moved)) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stretch_has_no_limit_and_every_pixel_gives_less() {
        let strap = StretchResistance::STRAP;
        let (mut before, mut rate) = (0.0, 1.0);
        for pull in [1.0_f32, 100.0, 400.0, 1_600.0, 6_400.0, 25_600.0, 1e6] {
            let moved = strap.forward(pull);
            assert!(moved > before, "{pull} moved {moved}, not past {before}");
            assert!(moved / pull < rate, "{pull} resists less than a shorter pull");
            (before, rate) = (moved, moved / pull);
            assert!((strap.inverse(moved) / pull - 1.0).abs() < 1e-3, "{pull}");
            assert_eq!(strap.forward(-pull), -moved);
        }
        assert!((strap.forward(0.01) - 0.01).abs() < 1e-5);
        assert_eq!(strap.forward(0.0), 0.0);
        assert_eq!(StretchResistance::new(90.0, 1.0).forward(500.0), 500.0);
        for odd in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!((strap.forward(odd), strap.inverse(odd)), (0.0, 0.0));
            assert_eq!(StretchResistance { give: odd, exponent: odd }.forward(50.0), strap.forward(50.0));
        }
    }

    #[test]
    fn forward_and_inverse_roundtrip_and_stay_bounded() {
        let rb = RubberBandSpec::APPLE;
        for vp in [100.0_f32, 400.0, 900.0] {
            for raw in [-500.0_f32, -80.0, -1.0, 0.0, 1.0, 80.0, 500.0] {
                let vis = rb.forward(raw, vp);
                assert!(vis.abs() < vp.max(DEFAULT_MIN_RUBBER_VIEWPORT));
                let back = rb.inverse(vis, vp);
                assert!((back - raw).abs() < 1e-3, "vp={vp} raw={raw} vis={vis} back={back}");
            }
        }
        assert_eq!(rb.forward(f32::NAN, 400.0), 0.0);
        assert_eq!(rb.inverse(f32::INFINITY, 400.0), 0.0);
    }
}
