//! Pure `f64` zero-allocation slider math: one validated [`SliderRange`] (bounds normalized,
//! step validated and decimal precision computed once at ingress) drives quantization, grid
//! bounds, keyboard steps, pointer mapping, fill percentages and value formatting for
//! [`super::Slider`] and [`crate::components::range_slider::RangeSlider`], so every consumer agrees on
//! the same grid and the same precision.

/// Most decimal places a step grid is rounded to (`f64` carries ~15.9 significant digits).
const MAX_PLACES: u8 = 15;

const POW10: [f64; MAX_PLACES as usize + 1] = [
    1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15,
];

/// Steps finer than this fraction of the span are treated as continuous (no grid).
const MIN_STEP_FRACTION: f64 = 1e-12;

/// Relative tolerance for "lies on the grid" / "is a whole number at this scale" checks.
const GRID_EPS: f64 = 1e-9;

/// Relative error a decimal literal picks up when parsed into `f64` and scaled by `10^p`
/// (`0.05 * 100 = 5.000000000000001`). Unlike [`GRID_EPS`] it is far below the fractional part
/// of a non-terminating value (`1/3 * 10^p` stays `≈ .33` off a whole number).
const DECIMAL_EPS: f64 = 4.0 * f64::EPSILON;

/// Upper bound on scaled integer magnitude (`1e15 < 2^53 ≈ 9e15`) so `round()` never loses exact
/// integer precision and `scaled * DECIMAL_EPS` never reaches `0.5`.
const MAX_EXACT_SCALED: f64 = 1e15;

#[inline]
fn positive_zero(v: f64) -> f64 {
    if v == 0.0 { 0.0 } else { v }
}

/// Smallest number of decimal places (`0..=15`) that represents `v` exactly up to a relative
/// tolerance inside the exact `f64` integer range, or `None` when `v` needs more (e.g. `2.0 / 3.0`,
/// `PI`) or overflows exact integer representation.
#[inline]
fn decimal_places(v: f64) -> Option<u8> {
    if v == 0.0 {
        return Some(0);
    }
    let a = v.abs();
    (0..=MAX_PLACES).find(|&p| {
        let scaled = a * POW10[p as usize];
        let whole = scaled.round();
        whole != 0.0
            && whole < MAX_EXACT_SCALED
            && (scaled - whole).abs() <= (scaled * DECIMAL_EPS).min(1e-3)
    })
}

/// A validated slider domain: `min <= max`, finite bounds, an optional step grid anchored at
/// `min`, and the decimal precision shared by quantization and formatting.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SliderRange {
    min: f64,
    max: f64,
    step: Option<f64>,
    places: Option<u8>,
}

impl SliderRange {
    /// Normalizes raw props: swaps reversed bounds, maps non-finite bounds to `0..0`, and treats
    /// non-finite, non-positive or sub-`1e-12 * span` steps as a continuous (grid-free) range.
    pub fn new(min: f64, max: f64, step: f64) -> Self {
        let (min, max) = if min.is_finite() && max.is_finite() {
            (positive_zero(min.min(max)), positive_zero(min.max(max)))
        } else {
            (0.0, 0.0)
        };
        let span = max - min;
        let min_step = if span.is_finite() {
            span * MIN_STEP_FRACTION
        } else {
            (max * 0.5 - min * 0.5) * (2.0 * MIN_STEP_FRACTION)
        };
        let step = (step.is_finite() && step > 0.0 && max > min && step >= min_step)
            .then_some(step);
        let bound_places = decimal_places(min).zip(decimal_places(max)).map(|(a, b)| a.max(b));
        let places = step.and_then(|s| {
            let p = decimal_places(s)?.max(bound_places?);
            let scale = POW10[p as usize];
            let in_range = |v: f64| (v.abs() * scale) < MAX_EXACT_SCALED;
            (in_range(min) && in_range(max) && in_range(s)).then_some(p)
        });
        Self { min, max, step, places }
    }

    /// Returns the normalized lower bound of the slider domain.
    #[inline]
    pub fn min(&self) -> f64 {
        self.min
    }

    /// Returns the normalized upper bound of the slider domain.
    #[inline]
    pub fn max(&self) -> f64 {
        self.max
    }

    /// Returns the validated positive step size, or `None` for continuous sliders.
    #[inline]
    pub fn step(&self) -> Option<f64> {
        self.step
    }

    #[inline]
    fn span(&self) -> f64 {
        self.max - self.min
    }

    /// Returns `(max - min) * factor` without overflowing when `max - min` exceeds `f64::MAX`.
    #[inline]
    pub fn scaled_span(&self, factor: f64) -> f64 {
        let span = self.span();
        if span.is_finite() {
            span * factor
        } else {
            (self.max * 0.5 - self.min * 0.5) * (2.0 * factor)
        }
    }

    /// Rounds `v` to the shared precision (drift-free `0.1 + 0.2`), normalizing `-0.0`.
    #[inline]
    fn round(&self, v: f64) -> f64 {
        match self.places {
            Some(p) => {
                let scale = POW10[p as usize];
                positive_zero((v * scale).round() / scale)
            }
            None => positive_zero(v),
        }
    }

    /// Grid value `min + n * step`, clamped into the range (the top stop is `max` itself).
    #[inline]
    fn grid_value(&self, n: f64, step: f64) -> f64 {
        if !n.is_finite() {
            return if n.is_sign_positive() { self.max } else { self.min };
        }
        if n <= 0.0 {
            return self.min;
        }
        let delta = n * step;
        let v = if delta.is_finite() {
            self.min + delta
        } else {
            let half = (n * 0.5) * step;
            if half.is_finite() {
                (self.min + half) + half
            } else {
                self.max
            }
        };
        if v >= self.max {
            self.max
        } else if v <= self.min {
            self.min
        } else {
            self.round(v).clamp(self.min, self.max)
        }
    }

    /// `(v - min) / step` grid coordinate (overflow-safe when `v - min` exceeds `f64::MAX`).
    #[inline]
    fn grid_coord(&self, v: f64, step: f64) -> f64 {
        let diff = v - self.min;
        if diff.is_finite() {
            diff / step
        } else {
            v / step - self.min / step
        }
    }

    /// Clamps `raw` into the range and snaps it to the nearest grid stop (`max` is always a stop,
    /// so non-dividing steps like `step=3` on `0..10` still reach `10`).
    #[inline]
    pub fn quantize(&self, raw: f64) -> f64 {
        if !raw.is_finite() {
            return self.min;
        }
        let c = raw.clamp(self.min, self.max);
        match self.step {
            Some(s) if c < self.max => {
                let grid = self.grid_value(self.grid_coord(c, s).round(), s);
                if grid < self.max && (self.max - c) < (c - grid).abs() {
                    self.max
                } else {
                    grid
                }
            }
            _ => self.round(c),
        }
    }

    /// Largest stop `<= v` (`max` counts as a stop; `min` when `v` is below the range).
    #[inline]
    pub fn grid_floor(&self, v: f64) -> f64 {
        if v >= self.max {
            return self.max;
        }
        match self.step {
            Some(s) => {
                let k = self.grid_coord(v, s);
                self.grid_value((k + GRID_EPS * k.abs().max(1.0)).floor(), s)
            }
            None => self.round(v.max(self.min)),
        }
    }

    /// Smallest stop `>= v` (`max` when `v` is past the last grid stop).
    #[inline]
    pub fn grid_ceil(&self, v: f64) -> f64 {
        if v <= self.min {
            return self.min;
        }
        match self.step {
            Some(s) => {
                let k = self.grid_coord(v, s);
                self.grid_value((k - GRID_EPS * k.abs().max(1.0)).ceil(), s)
            }
            None => self.round(v.min(self.max)),
        }
    }

    /// Moves `current` by `delta` stops like `<input type=range>.stepUp/stepDown`: an off-grid
    /// value (an off-grid `max`, or a prop) first snaps toward the direction of travel, so
    /// `step=3` on `0..10` walks `10 -2-> 6` and `9 -> 10 -> 9`. Continuous ranges step by 1 %.
    #[inline]
    pub fn step_by(&self, current: f64, delta: i32) -> f64 {
        let cur = if current.is_finite() {
            current.clamp(self.min, self.max)
        } else {
            self.min
        };
        let d = f64::from(delta);
        let Some(s) = self.step else {
            if delta == 0 || self.max <= self.min {
                return self.round(cur);
            }
            let frac = d / 100.0;
            let span = self.span();
            let next = if span.is_finite() {
                cur + frac * span
            } else {
                let half = (self.max * 0.5 - self.min * 0.5) * frac;
                (cur + half) + half
            };
            return self.round(next.clamp(self.min, self.max));
        };
        let k = self.grid_coord(cur, s);
        let nearest = k.round();
        let base = if (k - nearest).abs() <= GRID_EPS * k.abs().max(1.0) {
            nearest
        } else if delta > 0 {
            k.floor()
        } else {
            k.ceil()
        };
        self.grid_value(base + d, s)
    }

    /// Maps a capture-owner normalized coordinate (may lie outside `0..=1` while dragging
    /// outside the track) to a quantized value; `invert_axis` flips RTL / bottom-up axes.
    #[inline]
    pub fn value_from_norm(&self, norm: f32, invert_axis: bool) -> f64 {
        if !norm.is_finite() {
            return self.min;
        }
        let raw = f64::from(norm);
        let frac = if invert_axis { 1.0 - raw } else { raw };
        if frac <= 0.0 {
            self.min
        } else if frac >= 1.0 {
            self.max
        } else {
            let span = self.span();
            let v = if span.is_finite() {
                self.min + frac * span
            } else {
                self.min * (1.0 - frac) + self.max * frac
            };
            self.quantize(v)
        }
    }

    /// Position of `value` along the track in `0.0..=100.0`.
    #[inline]
    pub fn percent(&self, value: f64) -> f32 {
        if self.max <= self.min || !value.is_finite() {
            return 0.0;
        }
        let span = self.span();
        let frac = if span.is_finite() {
            (value - self.min) / span
        } else {
            let half_span = self.max * 0.5 - self.min * 0.5;
            (value * 0.5 - self.min * 0.5) / half_span
        };
        (frac.clamp(0.0, 1.0) * 100.0) as f32
    }

    /// Formats `value` with exactly the precision quantization uses (`min=0.25, step=0.5` shows
    /// `"2.25"`, `max=10.5, step=1` shows `"10.5"`), trimming trailing zeros.
    pub fn format(&self, value: f64) -> String {
        let v = self.round(value);
        let s = match self.places {
            Some(0) => format!("{v:.0}"),
            Some(p) => {
                let p = usize::from(p);
                let s = format!("{v:.p$}");
                s.trim_end_matches('0').trim_end_matches('.').to_owned()
            }
            None => format!("{v}"),
        };
        if s == "-0" { "0".to_owned() } else { s }
    }

    /// Formats `value` for human-readable UI display (`show_value`).
    ///
    /// Stepped sliders (`step > 0`) delegate to [`Self::format`]. Continuous sliders (`step == 0`)
    /// round to a span-appropriate precision (`0` decimals for `span >= 100`, `1` for `10..100`,
    /// `2` for `1..10`, up to `6` for tiny spans) with trailing fractional zeros trimmed, avoiding
    /// 13-digit floating-point noise like `-31.6339111328125` on continuous drags.
    pub fn format_display(&self, value: f64) -> String {
        if self.step.is_some() || !value.is_finite() {
            return self.format(value);
        }
        let span = self.span();
        let places = if !span.is_finite() || span >= 100.0 || span <= 0.0 {
            0usize
        } else {
            ((-span.log10()).ceil() as i32 + 2).clamp(0, 6) as usize
        };
        let v = positive_zero(value);
        let s = if places == 0 {
            format!("{v:.0}")
        } else {
            let s = format!("{v:.places$}");
            s.trim_end_matches('0').trim_end_matches('.').to_owned()
        };
        if s == "-0" { "0".to_owned() } else { s }
    }
}

/// Picks which thumb (`0 = low`, `1 = high`) of a range slider a press at `target` grabs.
///
/// Stacked thumbs (`low == high`): a press strictly above picks high, strictly below picks low,
/// and a press exactly on them returns `None` so the first directional move decides. Otherwise
/// the nearer thumb wins, the low thumb on a tie.
#[inline]
pub fn pick_range_thumb(low: f64, high: f64, target: f64, eps: f64) -> Option<usize> {
    let eps = eps.max(1e-9);
    if (high - low).abs() <= eps {
        if (target - high).abs() <= eps {
            return None;
        }
        return Some(usize::from(target >= high));
    }
    let d_low = (target - low).abs();
    let d_high = (target - high).abs();
    Some(usize::from(d_high < d_low - eps))
}

/// Keyboard intent of a slider key press (`Arrow*`, `PageUp`, `PageDown`, `Home`, `End`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SliderKeyStep {
    /// Relative movement by the given signed number of steps.
    Steps(i32),
    /// Jump directly to the minimum value (`Home`).
    ToMin,
    /// Jump directly to the maximum value (`End`).
    ToMax,
}

/// APG slider key map; horizontal arrows mirror in RTL, vertical arrows never do.
#[inline]
pub fn parse_slider_key(key: &str, is_vertical: bool, is_rtl: bool, page_steps: i32) -> Option<SliderKeyStep> {
    let page = page_steps.max(1);
    let mirror = !is_vertical && is_rtl;
    match key {
        "ArrowUp" => Some(SliderKeyStep::Steps(1)),
        "ArrowDown" => Some(SliderKeyStep::Steps(-1)),
        "ArrowRight" => Some(SliderKeyStep::Steps(if mirror { -1 } else { 1 })),
        "ArrowLeft" => Some(SliderKeyStep::Steps(if mirror { 1 } else { -1 })),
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
    fn quantize_is_drift_free_and_reaches_non_dividing_max() {
        let r = SliderRange::new(0.0, 1.0, 0.1);
        for i in 0..=10 {
            let expected = f64::from(i) / 10.0;
            assert_eq!(r.quantize(expected + 1e-12), expected);
        }
        assert_eq!(r.format(0.300_000_000_000_000_04), "0.3");

        let r = SliderRange::new(0.0, 10.0, 3.0);
        assert_eq!(r.value_from_norm(0.0, false), 0.0);
        assert_eq!(r.value_from_norm(0.3, false), 3.0);
        assert_eq!(r.value_from_norm(0.9, false), 9.0);
        assert_eq!(r.quantize(9.4), 9.0);
        assert_eq!(r.quantize(9.6), 10.0);
        assert_eq!(r.quantize(9.99), 10.0);
        assert_eq!(r.value_from_norm(1.0, false), 10.0);
        assert_eq!(r.value_from_norm(1.25, false), 10.0);
        assert_eq!(r.value_from_norm(0.25, true), 9.0);
        assert_eq!(r.step_by(9.0, 1), 10.0);
        assert_eq!(r.step_by(10.0, -1), 9.0);
        assert_eq!(r.step_by(10.0, -2), 6.0);
        assert_eq!(r.step_by(9.0, -1), 6.0);
        assert_eq!(r.step_by(0.0, -1), 0.0);
        assert_eq!(r.step_by(1.5, 1), 3.0);
        assert_eq!(r.step_by(1.5, -1), 0.0);
    }

    #[test]
    fn format_uses_the_quantization_precision() {
        let r = SliderRange::new(0.25, 10.25, 0.5);
        assert_eq!(r.quantize(2.3), 2.25);
        assert_eq!(r.format(2.25), "2.25");
        let r = SliderRange::new(0.05, 1.05, 0.1);
        assert_eq!(r.format(r.quantize(0.05)), "0.05");
        let r = SliderRange::new(0.0, 10.5, 1.0);
        assert_eq!(r.quantize(f64::INFINITY), 0.0);
        assert_eq!(r.quantize(11.0), 10.5);
        assert_eq!(r.format(r.step_by(10.0, 5)), "10.5");
        assert_eq!(r.format(-0.0), "0");
        // A step without a finite decimal expansion is never truncated to a fake precision.
        let r = SliderRange::new(0.0, 1.0, 1.0 / 3.0);
        assert_eq!(r.format(r.quantize(0.34)), (1.0_f64 / 3.0).to_string());
        assert_eq!(r.format(r.quantize(0.99)), "1");
        // Exponent-sized steps keep every significant decimal.
        let r = SliderRange::new(0.0, 1e-3, 1e-5);
        assert_eq!(r.format(r.quantize(2.4e-5)), "0.00002");
    }

    #[test]
    fn tiny_reversed_and_degenerate_ranges_are_normalized_at_ingress() {
        let r = SliderRange::new(0.0, 1e-9, 1e-12);
        assert_eq!(r.step(), Some(1e-12));
        assert_eq!(r.quantize(5e-10), 5e-10);
        let fine = SliderRange::new(0.0, 1.0, 1e-15);
        assert_eq!(fine.step(), None, "steps under 1e-12 of the span are continuous");

        let rev = SliderRange::new(100.0, 0.0, 10.0);
        assert_eq!((rev.min(), rev.max()), (0.0, 100.0));
        assert_eq!(rev.percent(25.0), 25.0);
        assert_eq!(rev.value_from_norm(0.25, false), 30.0);

        let nan = SliderRange::new(f64::NAN, 5.0, 1.0);
        assert_eq!((nan.min(), nan.max()), (0.0, 0.0));
        assert_eq!(nan.percent(3.0), 0.0);
        assert_eq!(nan.quantize(3.0), 0.0);

        let third = SliderRange::new(0.0, 1.0, 1.0 / 3.0);
        assert!((third.quantize(0.3) - 1.0 / 3.0).abs() < 1e-15);
    }

    #[test]
    fn grid_bounds_stay_on_the_min_grid() {
        let r = SliderRange::new(0.0, 100.0, 10.0);
        assert_eq!(r.grid_ceil(20.0 + 15.0), 40.0);
        assert_eq!(r.grid_floor(100.0 - 15.0), 80.0);
        assert_eq!(r.grid_floor(80.0), 80.0);
        assert_eq!(r.grid_ceil(80.0), 80.0);
        assert_eq!(r.grid_floor(-5.0), 0.0);
        assert_eq!(r.grid_ceil(105.0), 100.0);
        let odd = SliderRange::new(0.0, 10.0, 3.0);
        assert_eq!(odd.grid_ceil(9.5), 10.0);
        assert_eq!(odd.grid_floor(9.5), 9.0);
    }

    #[test]
    fn stacked_range_thumbs_resolve_both_directions_without_deadlock() {
        assert_eq!(pick_range_thumb(50.0, 50.0, 60.0, 1e-6), Some(1));
        assert_eq!(pick_range_thumb(50.0, 50.0, 40.0, 1e-6), Some(0));
        assert_eq!(pick_range_thumb(50.0, 50.0, 50.0, 1e-6), None);
        assert_eq!(pick_range_thumb(100.0, 100.0, 95.0, 1e-6), Some(0));
        assert_eq!(pick_range_thumb(0.0, 0.0, 5.0, 1e-6), Some(1));
        assert_eq!(pick_range_thumb(20.0, 80.0, 70.0, 1e-6), Some(1));
        assert_eq!(pick_range_thumb(20.0, 80.0, 50.0, 1e-6), Some(0), "equidistant picks low");
    }

    #[test]
    fn non_terminating_and_large_bound_steps_do_not_pick_fake_decimal_places() {
        assert_eq!(decimal_places(2.0 / 3.0), None);
        assert_eq!(decimal_places(10.0 / 3.0), None);
        assert_eq!(decimal_places(std::f64::consts::PI), None);
        assert_eq!(decimal_places(1e15), None);

        let two_thirds = SliderRange::new(0.0, 10.0, 2.0 / 3.0);
        assert_eq!(two_thirds.places, None);
        assert_eq!(two_thirds.format(two_thirds.quantize(0.67)), (2.0_f64 / 3.0).to_string());

        let ten_thirds = SliderRange::new(0.0, 20.0, 10.0 / 3.0);
        assert_eq!(ten_thirds.places, None);

        let pi = SliderRange::new(0.0, 10.0, std::f64::consts::PI);
        assert_eq!(pi.places, None);
        assert_eq!(pi.format(pi.quantize(3.1)), std::f64::consts::PI.to_string());

        // Large bounds where `max * 10^p` exceeds exact f64 integer range fall back to `places = None`.
        let large_decimal = SliderRange::new(0.0, 1e14, 0.1);
        assert_eq!(large_decimal.places, None);
        let large_irrational = SliderRange::new(0.0, 1e14, 2.0 / 3.0);
        assert_eq!(large_irrational.places, None);
    }

    #[test]
    fn continuous_format_display_bounds_float_noise() {
        let balance = SliderRange::new(-50.0, 50.0, 0.0);
        assert_eq!(balance.format_display(-31.6339111328125), "-32");
        assert_eq!(balance.format_display(-0.0001), "0");
        assert_eq!(balance.format_display(15.0), "15");

        let vol = SliderRange::new(0.0, 100.0, 0.0);
        assert_eq!(vol.format_display(64.28571428571429), "64");

        let unit = SliderRange::new(0.0, 1.0, 0.0);
        assert_eq!(unit.format_display(0.654321), "0.65");
        assert_eq!(unit.format_display(0.5), "0.5");
        assert_eq!(unit.format_display(1.0), "1");

        let ten = SliderRange::new(0.0, 10.0, 0.0);
        assert_eq!(ten.format_display(3.456), "3.5");
        assert_eq!(ten.format_display(4.0), "4");

        let stepped = SliderRange::new(0.0, 10.0, 0.25);
        assert_eq!(stepped.format_display(2.25), "2.25");
    }

    #[test]
    fn overflowing_span_stays_finite_and_accurate() {
        // Continuous range with non-finite `max - min` (2e308 overflows f64::MAX).
        let cont = SliderRange::new(-1e308, 1e308, 0.0);
        assert_eq!(cont.step(), None);
        assert_eq!(cont.percent(-1e308), 0.0);
        assert_eq!(cont.percent(0.0), 50.0);
        assert_eq!(cont.percent(1e308), 100.0);
        assert_eq!(cont.percent(0.5e308), 75.0);
        assert_eq!(cont.value_from_norm(0.5, false), 0.0);
        assert!((cont.value_from_norm(0.75, false) - 0.5e308).abs() < 1e295);
        assert!((cont.value_from_norm(0.25, true) - 0.5e308).abs() < 1e295);
        assert_eq!(cont.step_by(0.0, 0), 0.0);
        let up = cont.step_by(0.0, 1);
        assert!(up.is_finite() && (up - 2e306).abs() < 1e294, "up={up}");
        let mid = cont.step_by(-1e308, 50);
        assert!(mid.is_finite() && mid.abs() < 1e295, "mid={mid}");

        // Stepped range with non-finite `max - min`.
        let stepped = SliderRange::new(-1e308, 1e308, 1e307);
        assert_eq!(stepped.step(), Some(1e307));
        let s1 = stepped.step_by(0.0, 1);
        assert!(s1.is_finite() && (s1 - 1e307).abs() < 1e294, "s1={s1}");
        let near_max = stepped.step_by(1e308, -1);
        assert!(near_max.is_finite() && (near_max - 9e307).abs() < 1e294, "near_max={near_max}");
        let q = stepped.quantize(0.9e308);
        assert!(q.is_finite() && (q - 0.9e308).abs() < 1e294, "q={q}");
        let norm = stepped.value_from_norm(0.75, false);
        assert!(norm.is_finite() && (norm - 0.5e308).abs() < 1e294, "norm={norm}");
    }
}
