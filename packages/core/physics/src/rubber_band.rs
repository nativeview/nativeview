//! Apple-style asymptotic rubber-band overscroll resistance ([`RubberBandSpec`]) with exact
//! forward and inverse mappings for smooth drag unwinding.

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
        let c = positive_or(self.c, DEFAULT_RUBBER_BAND_C);
        let min_vp = positive_or(self.min_viewport, DEFAULT_MIN_RUBBER_VIEWPORT);
        let d = if viewport.is_finite() {
            viewport.max(min_vp)
        } else {
            min_vp
        };
        let c_abs = c * raw.abs();
        raw.signum() * (c_abs * d) / (d + c_abs)
    }

    /// Exact inverse of [`Self::forward`] for smooth drag unwinding (clamps visual magnitude to
    /// `0.95 * D` so the asymptote never divides by zero).
    #[inline]
    pub fn inverse(self, visual: f32, viewport: f32) -> f32 {
        if !visual.is_finite() || visual == 0.0 {
            return 0.0;
        }
        let c = positive_or(self.c, DEFAULT_RUBBER_BAND_C);
        let min_vp = positive_or(self.min_viewport, DEFAULT_MIN_RUBBER_VIEWPORT);
        let d = if viewport.is_finite() {
            viewport.max(min_vp)
        } else {
            min_vp
        };
        let v = visual.abs().min(d * 0.95);
        visual.signum() * (v * d) / (c * (d - v))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
