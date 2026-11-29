//! Pure `f64` zero-allocation quantization, step arithmetic, normalized pointer mapping, and
//! stacked-thumb disambiguation for [`super::slider::Slider`] and [`super::slider::RangeSlider`].

const POW10: [f64; 11] = [
    1.0,
    10.0,
    100.0,
    1_000.0,
    10_000.0,
    100_000.0,
    1_000_000.0,
    10_000_000.0,
    100_000_000.0,
    1_000_000_000.0,
    10_000_000_000.0,
];

/// Pure numeric math helpers for [`super::slider::Slider`] and [`super::slider::RangeSlider`].
pub struct SliderMath;

impl SliderMath {
    /// Counts decimal digits of `step` (`0..=10`) with zero heap allocations.
    #[inline]
    pub fn step_decimal_places(step: f64) -> usize {
        if !step.is_finite() || step <= 0.0 {
            return 0;
        }
        let s = step.abs();
        for (places, &scale) in POW10.iter().enumerate() {
            let scaled = s * scale;
            if (scaled - scaled.round()).abs() <= 1e-9 * scaled.max(1.0) {
                return places;
            }
        }
        10
    }

    /// Rounds `v` to `places` decimal digits with zero heap allocations, normalizing `-0.0` to `0.0`.
    #[inline]
    pub fn round_to_places(v: f64, places: usize) -> f64 {
        let scale = POW10[places.min(POW10.len() - 1)];
        let r = (v * scale).round() / scale;
        if r == 0.0 { 0.0 } else { r }
    }

    /// Quantizes `raw` onto `[min, max]` with increment `step` rounded to `step`'s decimal
    /// precision (zero IEEE-754 drift like `0.30000000000000004`, zero heap allocations).
    #[inline]
    pub fn quantize_value(raw: f64, min: f64, max: f64, step: f64) -> f64 {
        if !min.is_finite() || !max.is_finite() {
            return 0.0;
        }
        let (lo, hi) = if min <= max { (min, max) } else { (max, min) };
        if (hi - lo).abs() <= f64::EPSILON || !raw.is_finite() {
            return if lo == 0.0 { 0.0 } else { lo };
        }
        let clamped = raw.clamp(lo, hi);
        if !step.is_finite() || step <= 0.0 {
            return if clamped == 0.0 { 0.0 } else { clamped };
        }
        if clamped <= lo {
            return if lo == 0.0 { 0.0 } else { lo };
        }
        if clamped >= hi {
            return if hi == 0.0 { 0.0 } else { hi };
        }
        let steps = ((clamped - lo) / step).round();
        let snapped = lo + steps * step;
        let places = Self::step_decimal_places(step)
            .max(Self::step_decimal_places(lo))
            .max(Self::step_decimal_places(hi));
        let rounded = Self::round_to_places(snapped, places);
        let bounded = rounded.clamp(lo, hi);
        if bounded == 0.0 { 0.0 } else { bounded }
    }

    /// Maps a capture-owner normalized coordinate `norm` (which may lie outside `[0.0, 1.0]`
    /// during outside-track drags) to a quantized slider value.
    ///
    /// Snaps `frac <= 0.0` directly to `min` and `frac >= 1.0` directly to `max` so non-dividing
    /// steps like `step=3` on `0..10` reach exact `max` cleanly.
    #[inline]
    pub fn value_from_norm(
        norm: f32,
        min: f64,
        max: f64,
        step: f64,
        invert_axis: bool,
    ) -> f64 {
        if !min.is_finite() || !max.is_finite() {
            return 0.0;
        }
        let (lo, hi) = if min <= max { (min, max) } else { (max, min) };
        if !norm.is_finite() {
            return if lo == 0.0 { 0.0 } else { lo };
        }
        let raw_frac = f64::from(norm);
        let frac = if invert_axis { 1.0 - raw_frac } else { raw_frac };
        if frac <= 0.0 {
            return if lo == 0.0 { 0.0 } else { lo };
        }
        if frac >= 1.0 {
            return if hi == 0.0 { 0.0 } else { hi };
        }
        Self::quantize_value(lo + frac * (hi - lo), lo, hi, step)
    }

    /// Steps a slider by `delta_steps` (`+1`, `-1`, `+10`, `-10`, etc.), handling non-dividing
    /// upper bounds symmetrically (`9 -> 10 -> 9` for `step=3` on `0..10`).
    #[inline]
    pub fn step_value(current: f64, delta_steps: i32, min: f64, max: f64, step: f64) -> f64 {
        if !min.is_finite() || !max.is_finite() {
            return 0.0;
        }
        let (lo, hi) = if min <= max { (min, max) } else { (max, min) };
        let eff_step = if step.is_finite() && step > 0.0 {
            step
        } else {
            ((hi - lo) / 100.0).max(1e-6)
        };
        let cur = current.clamp(lo, hi);
        if delta_steps < 0 && (cur - hi).abs() <= 1e-9 {
            let max_grid_steps = ((hi - lo) / eff_step).floor();
            let top_grid = lo + max_grid_steps * eff_step;
            let places = Self::step_decimal_places(eff_step)
                .max(Self::step_decimal_places(lo))
                .max(Self::step_decimal_places(hi));
            let top_grid_rounded = Self::round_to_places(top_grid, places);
            if top_grid_rounded < hi - 1e-9 && delta_steps == -1 {
                return top_grid_rounded.clamp(lo, hi);
            }
        }
        let raw = cur + f64::from(delta_steps) * eff_step;
        if raw >= hi {
            return if hi == 0.0 { 0.0 } else { hi };
        }
        if raw <= lo {
            return if lo == 0.0 { 0.0 } else { lo };
        }
        Self::quantize_value(raw, lo, hi, eff_step)
    }

    /// Normalizes `value` into `[0.0, 100.0]` percentage along `[min, max]`.
    #[inline]
    pub fn percent_of(value: f64, min: f64, max: f64) -> f32 {
        if !min.is_finite() || !max.is_finite() || !value.is_finite() {
            return 0.0;
        }
        let span = max - min;
        if span.abs() <= f64::EPSILON {
            return 0.0;
        }
        (((value - min) / span).clamp(0.0, 1.0) * 100.0) as f32
    }

    /// Picks which thumb (`0 = low`, `1 = high`) of a [`super::slider::RangeSlider`] to grab.
    ///
    /// When thumbs are stacked (`low == high`):
    /// - Clicking strictly above or below (`target != high`) picks `if target >= high { 1 } else { 0 }`.
    /// - Clicking directly on the stacked thumbs (`(target - high).abs() <= eps`) returns `None`
    ///   so the first directional `PointerMove` resolves the tie without deadlocking either side.
    #[inline]
    pub fn pick_range_thumb(low: f64, high: f64, target: f64, eps: f64) -> Option<usize> {
        let eps = eps.max(1e-9);
        if (high - low).abs() <= eps {
            if (target - high).abs() <= eps {
                return None;
            }
            return Some(if target >= high { 1 } else { 0 });
        }
        let d_low = (target - low).abs();
        let d_high = (target - high).abs();
        if (d_low - d_high).abs() <= eps {
            Some(if target >= high { 1 } else { 0 })
        } else if d_high < d_low {
            Some(1)
        } else {
            Some(0)
        }
    }

    /// Formats a quantized slider value cleanly without trailing float noise.
    pub fn format_value(value: f64, step: f64) -> String {
        let places = Self::step_decimal_places(step);
        let rounded = Self::round_to_places(value, places);
        if places == 0 {
            format!("{}", rounded.round() as i64)
        } else {
            let s = format!("{rounded:.places$}");
            let trimmed = s.trim_end_matches('0').trim_end_matches('.');
            if trimmed == "-0" || trimmed.is_empty() {
                "0".to_owned()
            } else {
                trimmed.to_owned()
            }
        }
    }
}

/// Computes keyboard delta for a slider key press (`Arrow*`, `PageUp`, `PageDown`, `Home`, `End`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SliderKeyStep {
    Steps(i32),
    ToMin,
    ToMax,
}

#[inline]
pub fn parse_slider_key(key: &str, is_vertical: bool, is_rtl: bool, page_steps: i32) -> Option<SliderKeyStep> {
    let page = page_steps.max(1);
    match key {
        "ArrowUp" => Some(SliderKeyStep::Steps(1)),
        "ArrowDown" => Some(SliderKeyStep::Steps(-1)),
        "ArrowRight" => Some(SliderKeyStep::Steps(if !is_vertical && is_rtl { -1 } else { 1 })),
        "ArrowLeft" => Some(SliderKeyStep::Steps(if !is_vertical && is_rtl { 1 } else { -1 })),
        "PageUp" => Some(SliderKeyStep::Steps(page)),
        "PageDown" => Some(SliderKeyStep::Steps(-page)),
        "Home" => Some(SliderKeyStep::ToMin),
        "End" => Some(SliderKeyStep::ToMax),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantize_eliminates_float_drift_and_snaps_non_dividing_endpoints() {
        // step=0.1 across 0..1 has zero 0.30000001 drift.
        for i in 0..=10 {
            let expected = (i as f64) / 10.0;
            let q = SliderMath::quantize_value(expected + 1e-12, 0.0, 1.0, 0.1);
            assert_eq!(q, expected);
        }
        assert_eq!(SliderMath::format_value(0.30000000000000004, 0.1), "0.3");

        // step=3 on 0..10 reaches exact max=10 on norm==1.0 and steps back symmetrically.
        assert_eq!(SliderMath::value_from_norm(0.0, 0.0, 10.0, 3.0, false), 0.0);
        assert_eq!(SliderMath::value_from_norm(0.3, 0.0, 10.0, 3.0, false), 3.0);
        assert_eq!(SliderMath::value_from_norm(0.9, 0.0, 10.0, 3.0, false), 9.0);
        assert_eq!(SliderMath::value_from_norm(1.0, 0.0, 10.0, 3.0, false), 10.0);
        assert_eq!(SliderMath::value_from_norm(1.25, 0.0, 10.0, 3.0, false), 10.0);
        assert_eq!(SliderMath::step_value(9.0, 1, 0.0, 10.0, 3.0), 10.0);
        assert_eq!(SliderMath::step_value(10.0, -1, 0.0, 10.0, 3.0), 9.0);
        assert_eq!(SliderMath::step_value(9.0, -1, 0.0, 10.0, 3.0), 6.0);
    }

    #[test]
    fn stacked_range_thumbs_resolve_both_directions_without_deadlock() {
        // Stacked at 50..50: clicking above picks high (1), clicking below picks low (0),
        // clicking directly on 50 defers lock (None) until first move!
        assert_eq!(SliderMath::pick_range_thumb(50.0, 50.0, 60.0, 1e-6), Some(1));
        assert_eq!(SliderMath::pick_range_thumb(50.0, 50.0, 40.0, 1e-6), Some(0));
        assert_eq!(SliderMath::pick_range_thumb(50.0, 50.0, 50.0, 1e-6), None);
        // Stacked at max 100..100: dragging left grabs low (0).
        assert_eq!(SliderMath::pick_range_thumb(100.0, 100.0, 95.0, 1e-6), Some(0));
        // Stacked at min 0..0: dragging right grabs high (1).
        assert_eq!(SliderMath::pick_range_thumb(0.0, 0.0, 5.0, 1e-6), Some(1));
    }
}
