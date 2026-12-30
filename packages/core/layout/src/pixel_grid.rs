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

/// How far below half a pixel a coordinate still counts as half a pixel, in physical pixels.
/// `f32` coordinates carry errors well below this: at `2.625x`, a box of `16` physical pixels that
/// starts at `4pt` (`10.5` pixels) ends at `26.499999`, not at `26.5`.
const HALF_PIXEL_SLACK: f64 = 1.0 / 256.0;

/// Rounds a logical coordinate to the physical pixel grid at `scale` (DPR), half a pixel away
/// from zero.
///
/// "Half" includes everything within [`HALF_PIXEL_SLACK`] of it. Both edges of a box are rounded,
/// so if one landed on half a pixel and the other a rounding error below, the box would lose a
/// pixel it was measured to need, and its text would no longer fit.
///
/// Arithmetic widens to `f64` to avoid intermediate `value * scale` overflow near `f32::MAX`,
/// falling back to `value.round()` if the rounded result is non-finite.
#[inline(always)]
#[must_use]
pub fn round_to_pixel_grid(value: f32, scale: f32) -> f32 {
    let scale = f64::from(sanitize_scale_factor(scale));
    let physical = f64::from(value) * scale;
    let out = ((physical + HALF_PIXEL_SLACK.copysign(physical)).round() / scale) as f32;
    if out.is_finite() { out } else { value.round() }
}

#[cfg(test)]
mod tests {
    use super::{round_to_pixel_grid, sanitize_scale_factor};

    /// The scales real screens have, whole and uneven.
    const SCALES: [f32; 9] = [1.0, 1.25, 1.5, 2.0, 2.25, 2.625, 2.75, 3.0, 3.5];

    #[test]
    fn a_box_of_whole_pixels_keeps_them_wherever_it_starts() {
        for scale in SCALES {
            for sixteenth in 0..=1600u16 {
                let start = f32::from(sixteenth) / 16.0;
                for pixels in [1u8, 2, 7, 24, 80, 81, 255] {
                    for size in [f32::from(pixels) / scale, (f32::from(pixels) / scale).next_up(), (f32::from(pixels) / scale).next_down()] {
                        for origin in [start, -start] {
                            let kept = round_to_pixel_grid(origin + size, scale) - round_to_pixel_grid(origin, scale);
                            let kept = f64::from(kept) * f64::from(scale);
                            // Half a pixel rounds away from zero, so a box across zero may gain one.
                            let gained = if origin < 0.0 && origin + size > 0.0 { 1.0 } else { 0.0 };
                            assert!(
                                kept > f64::from(pixels) - 0.01 && kept < f64::from(pixels) + gained + 0.01,
                                "{pixels} px at {origin} became {kept} (scale {scale})"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn whole_pixels_stay_where_they_are_and_only_almost_half_a_pixel_rounds_up() {
        for scale in SCALES {
            for pixel in 0..=4096u16 {
                let at = f32::from(pixel) / scale;
                assert_eq!(round_to_pixel_grid(at, scale), at, "pixel {pixel}, scale {scale}");
                assert_eq!(round_to_pixel_grid(-at, scale), -at, "pixel -{pixel}, scale {scale}");
            }
        }
        assert_eq!(round_to_pixel_grid(10.499, 1.0), 11.0);
        assert_eq!(round_to_pixel_grid(10.49, 1.0), 10.0);
        assert_eq!(round_to_pixel_grid(-10.499, 1.0), -11.0);
        assert_eq!(round_to_pixel_grid(-10.49, 1.0), -10.0);
        assert_eq!(round_to_pixel_grid(0.0, 1.0).to_bits(), 0.0_f32.to_bits());
    }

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
