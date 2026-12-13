//! Physical pixel-grid rounding and display scale-factor sanitization.

/// Sanitizes a viewport display scale factor (`viewport.scale_factor`) for physical pixel-grid
/// rounding.
///
/// Rejects `NaN`, infinities, non-positive values, subnormals, and degenerate tiny scales
/// (`< 1e-3`) by falling back to `1.0`.
#[inline(always)]
#[must_use]
pub fn sanitize_scale_factor(scale: f32) -> f32 {
    if scale.is_normal() && scale >= 1e-3 {
        scale
    } else {
        1.0
    }
}

/// Rounds a logical coordinate to the physical pixel grid at `scale` (DPR).
///
/// Preserves Rust `f32::round` / `f64::round` half-away-from-zero semantics at both `1.0x` and
/// `Nx` DPR. Arithmetic widens to `f64` to avoid intermediate `value * scale` overflow near
/// `f32::MAX` and preserve precision across non-power-of-two DPRs (e.g. `1.5x`, `3.0x`), falling
/// back to `value.round()` if the rounded result is non-finite.
#[inline(always)]
#[must_use]
pub fn round_to_pixel_grid(value: f32, scale: f32) -> f32 {
    let scale = sanitize_scale_factor(scale);
    if scale == 1.0 {
        value.round()
    } else {
        let s = f64::from(scale);
        let out = ((f64::from(value) * s).round() / s) as f32;
        if out.is_finite() { out } else { value.round() }
    }
}

#[cfg(test)]
mod tests {
    use super::{round_to_pixel_grid, sanitize_scale_factor};

    #[test]
    fn round_to_pixel_grid_handles_overflow_extremes_negatives_and_non_pow2_dprs() {
        // Large finite values must not overflow intermediate `value * scale` to infinity.
        for val in [f32::MAX, -f32::MAX, 1e38, -1e38] {
            for scale in [1.0, 1.5, 2.0, 3.0, 1e38] {
                let r = round_to_pixel_grid(val, scale);
                assert!(r.is_finite(), "non-finite for val={val} scale={scale}: {r}");
            }
        }

        // Subnormal and tiny (< 1e-3) scales sanitize to 1.0.
        for bad in [0.0, -1.0, f32::NAN, f32::INFINITY, 1e-38, f32::from_bits(1)] {
            assert_eq!(sanitize_scale_factor(bad), 1.0);
            assert_eq!(round_to_pixel_grid(84.375, bad), 84.0);
            assert_eq!(round_to_pixel_grid(-84.375, bad), -84.0);
        }

        // Half-away-from-zero semantics on positive and negative coordinates.
        assert_eq!(round_to_pixel_grid(0.5, 1.0), 1.0);
        assert_eq!(round_to_pixel_grid(-0.5, 1.0), -1.0);
        assert_eq!(round_to_pixel_grid(0.25, 2.0), 0.5);
        assert_eq!(round_to_pixel_grid(-0.25, 2.0), -0.5);
        assert_eq!(round_to_pixel_grid(-84.375, 2.0), -84.5);

        // Non-power-of-two DPRs (`1.5x`, `3.0x`) round in `f64` precision.
        let r_15_pos = round_to_pixel_grid(84.375, 1.5);
        assert!((r_15_pos - (127.0_f64 / 1.5) as f32).abs() < 1e-5);
        let r_15_neg = round_to_pixel_grid(-84.375, 1.5);
        assert!((r_15_neg + (127.0_f64 / 1.5) as f32).abs() < 1e-5);
        let r_3_pos = round_to_pixel_grid(84.375, 3.0);
        assert!((r_3_pos - (253.0_f64 / 3.0) as f32).abs() < 1e-5);
        let r_3_neg = round_to_pixel_grid(-0.2, 3.0);
        assert!((r_3_neg + (1.0_f64 / 3.0) as f32).abs() < 1e-5);
    }
}
