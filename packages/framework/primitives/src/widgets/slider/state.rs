//! Pure `f64` zero-allocation slider math: one validated [`SliderRange`] (bounds normalized,
//! step validated and decimal precision computed once at ingress) drives quantization, grid
//! bounds, keyboard steps, pointer mapping, fill percentages, detent tracking, and value
//! formatting across `nativeview-primitives` and `nativeview-ui`.

use nativeview_tables::tables::TouchAction;

use crate::focus::Orientation;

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
pub(crate) fn decimal_places(v: f64) -> Option<u8> {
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
    pub(crate) places: Option<u8>,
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
        let bound_places = decimal_places(min)
            .zip(decimal_places(max))
            .map(|(a, b)| a.max(b));
        let places = step.and_then(|s| {
            let p = decimal_places(s)?.max(bound_places?);
            let scale = POW10[p as usize];
            let in_range = |v: f64| (v.abs() * scale) < MAX_EXACT_SCALED;
            (in_range(min) && in_range(max) && in_range(s)).then_some(p)
        });
        Self {
            min,
            max,
            step,
            places,
        }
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
            return if n == f64::INFINITY {
                self.max
            } else {
                self.min
            };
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
    pub(crate) fn grid_coord(&self, v: f64, step: f64) -> f64 {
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

    /// Largest stop `<= v` (`max` counts as a stop; `min` when `v` is below the range or `NaN`).
    #[inline]
    pub fn grid_floor(&self, v: f64) -> f64 {
        if !v.is_finite() {
            return if v == f64::INFINITY {
                self.max
            } else {
                self.min
            };
        }
        if v >= self.max {
            return self.max;
        }
        if v <= self.min {
            return self.min;
        }
        match self.step {
            Some(s) => {
                let k = self.grid_coord(v, s);
                self.grid_value((k + GRID_EPS * k.abs().max(1.0)).floor(), s)
            }
            None => self.round(v.max(self.min)),
        }
    }

    /// Smallest stop `>= v` (`max` when `v` is past the last grid stop; `min` when `v` is `NaN`).
    #[inline]
    pub fn grid_ceil(&self, v: f64) -> f64 {
        if !v.is_finite() {
            return if v == f64::INFINITY {
                self.max
            } else {
                self.min
            };
        }
        if v <= self.min {
            return self.min;
        }
        if v >= self.max {
            return self.max;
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

    /// Normalized position of `value` along the track in `0.0..=1.0`.
    #[inline]
    pub fn ratio(&self, value: f64) -> f32 {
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
        frac.clamp(0.0, 1.0) as f32
    }

    /// Position of `value` along the track in `0.0..=100.0`.
    #[inline]
    pub fn percent(&self, value: f64) -> f32 {
        self.ratio(value) * 100.0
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
pub fn parse_slider_key(
    key: &str,
    is_vertical: bool,
    is_rtl: bool,
    page_steps: i32,
) -> Option<SliderKeyStep> {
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

/// Returns whether pointer/fill coordinates along the slider's travel axis are inverted
/// (`true` for bottom-to-top vertical sliders and right-to-left horizontal sliders).
#[inline]
pub const fn slider_invert_axis(orientation: Orientation, is_rtl: bool) -> bool {
    matches!(orientation, Orientation::Vertical) || is_rtl
}

/// Returns the default `TouchAction` for a slider track: `TouchAction::NONE` when active so
/// press-to-jump and 1:1 pointer dragging are never stolen by browser scrolling mid-gesture,
/// and `TouchAction::AUTO` when disabled.
#[inline]
pub const fn slider_touch_action(disabled: bool) -> TouchAction {
    if disabled {
        TouchAction::AUTO
    } else {
        TouchAction::NONE
    }
}

/// Resolves an unclamped normalized coordinate along the slider's travel axis from a pointer
/// event, preferring host-supplied `TARGET_LOCAL_NORM` and falling back to the observed
/// `LayoutEvent::Layout` rect or `fallback_length`.
#[inline]
pub fn slider_axis_norm(
    orientation: Orientation,
    norm_x: Option<f32>,
    norm_y: Option<f32>,
    x: f32,
    y: f32,
    rect: Option<(f32, f32, f32, f32)>,
    fallback_length: f32,
) -> Option<f32> {
    let (norm, coord, origin_len) = match orientation {
        Orientation::Horizontal => (norm_x, x, rect.map(|(rx, _, rw, _)| (rx, rw))),
        Orientation::Vertical => (norm_y, y, rect.map(|(_, ry, _, rh)| (ry, rh))),
    };
    if let Some(n) = norm
        && n.is_finite()
    {
        return Some(n);
    }
    if !coord.is_finite() {
        return None;
    }
    if let Some((origin, len)) = origin_len
        && origin.is_finite()
        && len.is_finite()
        && len > 0.0
    {
        return Some((coord - origin) / len);
    }
    if fallback_length.is_finite() && fallback_length > 0.0 {
        return Some(coord / fallback_length);
    }
    None
}

/// Computes the discrete detent index for `value` within `range`:
/// - When `detent_count` is `Some(n)` (`n > 0`), quantizes `ratio` into `0..=n`.
/// - Otherwise, when `range.step()` is `Some(step)`, returns the nearest step index from `min`.
/// - Otherwise returns `None` (continuous slider without explicit detents).
#[inline]
pub fn slider_detent_index(
    range: SliderRange,
    value: f64,
    detent_count: Option<u32>,
) -> Option<i32> {
    if !value.is_finite() {
        return None;
    }
    if let Some(n) = detent_count.filter(|&n| n > 0) {
        let ratio = f64::from(range.ratio(value));
        let idx = (ratio * f64::from(n))
            .round()
            .clamp(0.0, f64::from(n));
        return Some(idx as i32);
    }
    let step = range.step()?;
    let k = range.grid_coord(value.clamp(range.min(), range.max()), step);
    k.is_finite()
        .then(|| k.round().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32)
}

/// Reactive state snapshot exposed to descendants of [`super::Root`] via [`super::use_slider`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SliderSnapshot {
    /// Current quantized numeric value within `[min, max]`.
    pub value: f64,
    /// Clamped normalized progress ratio in `0.0..=1.0`.
    pub ratio: f32,
    /// Normalized lower bound.
    pub min: f64,
    /// Normalized upper bound.
    pub max: f64,
    /// `true` while an active primary pointer drag is in progress.
    pub dragging: bool,
    /// `true` when interaction is disabled.
    pub disabled: bool,
    /// Travel axis orientation (`Horizontal` or `Vertical`).
    pub orientation: Orientation,
    /// Current discrete detent/step index, if stepped or configured with `detent_count`.
    pub detent_index: Option<i32>,
}

impl Default for SliderSnapshot {
    #[inline]
    fn default() -> Self {
        Self {
            value: 0.0,
            ratio: 0.0,
            min: 0.0,
            max: 100.0,
            dragging: false,
            disabled: false,
            orientation: Orientation::Horizontal,
            detent_index: None,
        }
    }
}

impl SliderSnapshot {
    /// Constructs a snapshot from the current validated range, value, and interaction state.
    #[inline]
    pub fn from_state(
        range: SliderRange,
        value: f64,
        dragging: bool,
        disabled: bool,
        orientation: Orientation,
        detent_count: Option<u32>,
    ) -> Self {
        let quantized = range.quantize(value);
        Self {
            value: quantized,
            ratio: range.ratio(quantized),
            min: range.min(),
            max: range.max(),
            dragging,
            disabled,
            orientation,
            detent_index: slider_detent_index(range, quantized, detent_count),
        }
    }
}
