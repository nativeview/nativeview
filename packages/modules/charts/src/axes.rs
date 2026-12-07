//! Nice-tick axis layout (Wilkinson/Heckbert linear & `log10`), explicit unit formatters,
//! non-overlapping X-axis tick thinning, and shared plot-frame geometry.

use core::fmt::Write as _;

/// Axis numeric scale.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, nativeview_abi::ReprEnum)]
#[repr_enum(fallback = Linear)]
pub enum AxisScale {
    /// Standard linear coordinate mapping.
    #[default]
    Linear = 0,
    /// Base-10 logarithmic coordinate mapping for strictly positive values.
    Log10 = 1,
}

/// Axis tick label unit formatter.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, nativeview_abi::ReprEnum)]
#[repr_enum(fallback = Auto)]
pub enum AxisFormat {
    /// Compact automatic formatting (`k`/`M`/`B` suffixes when large).
    #[default]
    Auto = 0,
    /// Plain numeric decimal formatting.
    Number = 1,
    /// Percentage suffix (`%`).
    Percent = 2,
    /// Nanosecond duration formatting (`ns`, `µs`, `ms`, `s`).
    DurationNs = 3,
    /// Binary byte size formatting (`B`, `KiB`, `MiB`, `GiB`).
    Bytes = 4,
}

/// One positioned tick along an axis (`position` in `[0.0, 1.0]` from min to max).
#[derive(Debug, Clone, PartialEq)]
pub struct AxisTick {
    /// Numeric value at this tick.
    pub value: f32,
    /// Normalized position along the axis in `[0.0, 1.0]`.
    pub position: f32,
    /// Formatted human-readable tick label.
    pub label: String,
}

/// Resolved axis domain and formatted nice ticks.
#[derive(Debug, Clone, PartialEq)]
pub struct AxisLayout {
    /// Resolved lower domain bound.
    pub min: f32,
    /// Resolved upper domain bound.
    pub max: f32,
    /// Scale used to map data values into `[0.0, 1.0]`.
    pub scale: AxisScale,
    /// Ordered ticks spanning `[min, max]`.
    pub ticks: Vec<AxisTick>,
}

impl AxisLayout {
    /// Maps a data `value` into `[0.0, 1.0]` along this axis (clamped safely on non-finite inputs).
    #[inline]
    pub fn map(&self, value: f32) -> f32 {
        if !value.is_finite() {
            return 0.0;
        }
        match self.scale {
            AxisScale::Linear => {
                let span = f64::from(self.max) - f64::from(self.min);
                if !span.is_finite() || span <= 0.0 {
                    return 0.0;
                }
                (((f64::from(value) - f64::from(self.min)) / span).clamp(0.0, 1.0)) as f32
            }
            AxisScale::Log10 => {
                let lo = f64::from(self.min).max(1e-12).log10();
                let hi = f64::from(self.max).max(1e-12).log10();
                let span = hi - lo;
                if !span.is_finite() || span <= 0.0 {
                    return 0.0;
                }
                let lv = f64::from(value).max(f64::from(self.min).max(1e-12)).log10();
                (((lv - lo) / span).clamp(0.0, 1.0)) as f32
            }
        }
    }
}

/// Heckbert (1990) nice number (`1, 2, 5 × 10^k`).
pub fn nice_number(range: f64, round: bool) -> f64 {
    if !range.is_finite() || range <= 0.0 {
        return 1.0;
    }
    let exp = range.log10().floor();
    let pow10 = 10f64.powf(exp);
    let frac = range / pow10;
    let nice = if round {
        if frac < 1.5 {
            1.0
        } else if frac < 3.0 {
            2.0
        } else if frac < 7.0 {
            5.0
        } else {
            10.0
        }
    } else if frac <= 1.0 {
        1.0
    } else if frac <= 2.0 {
        2.0
    } else if frac <= 5.0 {
        5.0
    } else {
        10.0
    };
    nice * pow10
}

fn format_compact_decimal(value: f64, max_decimals: usize, out: &mut String) {
    let v = if value.abs() < 1e-15 { 0.0 } else { value };
    if v.abs() >= 9.0e18 {
        let _ = write!(out, "{v:.2e}");
        return;
    }
    if max_decimals == 0 || (v - v.round()).abs() < 1e-6 {
        let _ = write!(out, "{}", v.round() as i64);
        return;
    }
    let start = out.len();
    match max_decimals {
        1 => {
            let _ = write!(out, "{v:.1}");
        }
        2 => {
            let _ = write!(out, "{v:.2}");
        }
        _ => {
            let _ = write!(out, "{v:.3}");
        }
    }
    while out.len() > start && out.ends_with('0') {
        out.pop();
    }
    if out.len() > start && out.ends_with('.') {
        out.pop();
    }
}

/// Formats `value` according to `format` (`0%..100%`, `ns`/`µs`/`ms`/`s`, `B`/`KB`/`MB`/`GB`, compact numbers).
pub fn format_axis_value(value: f64, format: AxisFormat) -> String {
    if !value.is_finite() {
        return "0".to_owned();
    }
    let v = if value.abs() < 1e-15 { 0.0 } else { value };
    let mut out = String::with_capacity(16);
    match format {
        AxisFormat::Percent => {
            format_compact_decimal(v, 1, &mut out);
            out.push('%');
        }
        AxisFormat::DurationNs => {
            let av = v.abs();
            if av > 0.0 && av < 1.0 {
                format_compact_decimal(v, 2, &mut out);
                out.push_str("ns");
            } else if av < 1_000.0 {
                format_compact_decimal(v, 0, &mut out);
                out.push_str("ns");
            } else if av < 1_000_000.0 {
                format_compact_decimal(v / 1_000.0, 1, &mut out);
                out.push_str("µs");
            } else if av < 1_000_000_000.0 {
                format_compact_decimal(v / 1_000_000.0, 1, &mut out);
                out.push_str("ms");
            } else {
                format_compact_decimal(v / 1_000_000_000.0, 2, &mut out);
                out.push('s');
            }
        }
        AxisFormat::Bytes => {
            let av = v.abs();
            if av < 1_024.0 {
                format_compact_decimal(v, 0, &mut out);
                out.push('B');
            } else if av < 1_048_576.0 {
                format_compact_decimal(v / 1_024.0, 1, &mut out);
                out.push_str("KB");
            } else if av < 1_073_741_824.0 {
                format_compact_decimal(v / 1_048_576.0, 1, &mut out);
                out.push_str("MB");
            } else {
                format_compact_decimal(v / 1_073_741_824.0, 2, &mut out);
                out.push_str("GB");
            }
        }
        AxisFormat::Number | AxisFormat::Auto => {
            let av = v.abs();
            if av >= 1.0e15 {
                let _ = write!(out, "{v:.2e}");
            } else if av >= 1_000_000.0 {
                format_compact_decimal(v / 1_000_000.0, 1, &mut out);
                out.push('M');
            } else if av >= 10_000.0 {
                format_compact_decimal(v / 1_000.0, 1, &mut out);
                out.push('k');
            } else if av > 0.0 && av < 1.0e-3 {
                let _ = write!(out, "{v:.0e}");
            } else if av > 0.0 && av < 1.0e-2 {
                format_compact_decimal(v, 3, &mut out);
            } else {
                format_compact_decimal(v, 2, &mut out);
            }
        }
    }
    out
}

#[inline]
fn clamp_finite_f32(v: f64) -> f32 {
    v.clamp(f64::from(f32::MIN), f64::from(f32::MAX)) as f32
}

/// Computes Wilkinson/Heckbert nice ticks for linear or `log10` axes.
pub fn compute_nice_axis(
    data_min: f32,
    data_max: f32,
    scale: AxisScale,
    format: AxisFormat,
    max_ticks: usize,
    forced_min: Option<f32>,
    forced_max: Option<f32>,
) -> AxisLayout {
    let target_ticks = max_ticks.clamp(2, 12);
    let mut lo = f64::from(
        forced_min
            .filter(|v| v.is_finite())
            .unwrap_or_else(|| if data_min.is_finite() { data_min } else { 0.0 }),
    );
    let mut hi = f64::from(
        forced_max
            .filter(|v| v.is_finite())
            .unwrap_or_else(|| if data_max.is_finite() { data_max } else { 1.0 }),
    );

    if hi < lo {
        core::mem::swap(&mut lo, &mut hi);
    }

    if scale == AxisScale::Log10 {
        return compute_log10_axis(lo, hi, format, target_ticks);
    }

    if forced_min.is_none() && lo > 0.0 {
        lo = 0.0;
    }
    if (hi - lo).abs() < 1e-9 {
        if hi == 0.0 {
            hi = if format == AxisFormat::Percent { 100.0 } else { 1.0 };
        } else {
            let pad = hi.abs() * 0.2;
            lo -= pad;
            hi += pad;
        }
    }

    let raw_range = hi - lo;
    let nice_range = nice_number(raw_range, false);
    let step = nice_number(nice_range / (target_ticks - 1) as f64, true).max(1e-9);
    let nice_min = if forced_min.is_some() {
        lo
    } else {
        (lo / step).floor() * step
    }
    .clamp(f64::from(f32::MIN), f64::from(f32::MAX));
    let nice_max = if forced_max.is_some() {
        hi
    } else {
        (hi / step).ceil() * step
    }
    .clamp(f64::from(f32::MIN), f64::from(f32::MAX));
    let span = (nice_max - nice_min).max(1e-9);

    let mut ticks = Vec::with_capacity(target_ticks + 2);
    let start_idx = (nice_min / step).ceil() as i64;
    let end_idx = (nice_max / step).floor() as i64;
    let raw_count = end_idx.saturating_sub(start_idx).saturating_add(1);
    if raw_count <= 1 {
        ticks.push(AxisTick {
            value: clamp_finite_f32(nice_min),
            position: 0.0,
            label: format_axis_value(nice_min, format),
        });
        ticks.push(AxisTick {
            value: clamp_finite_f32(nice_max),
            position: 1.0,
            label: format_axis_value(nice_max, format),
        });
    } else {
        let stride = if raw_count > 24 {
            ((raw_count - 1) as u64).div_ceil(23).max(1) as i64
        } else {
            1
        };
        let push_tick = |idx: i64, ticks: &mut Vec<AxisTick>| {
            let val = idx as f64 * step;
            let val = if val.abs() < step * 1e-6 { 0.0 } else { val };
            let pos = ((val - nice_min) / span).clamp(0.0, 1.0) as f32;
            ticks.push(AxisTick {
                value: clamp_finite_f32(val),
                position: pos,
                label: format_axis_value(val, format),
            });
        };
        let mut idx = start_idx;
        let mut last_emitted = start_idx;
        while idx <= end_idx {
            push_tick(idx, &mut ticks);
            last_emitted = idx;
            match idx.checked_add(stride) {
                Some(next) => idx = next,
                None => break,
            }
        }
        if stride > 1 && last_emitted < end_idx {
            push_tick(end_idx, &mut ticks);
        }
    }

    AxisLayout {
        min: clamp_finite_f32(nice_min),
        max: clamp_finite_f32(nice_max),
        scale: AxisScale::Linear,
        ticks,
    }
}

fn compute_log10_axis(lo: f64, hi: f64, format: AxisFormat, max_ticks: usize) -> AxisLayout {
    const MIN_LOG: f64 = 1e-12;
    const MIN_EXP: i32 = -12;
    const MAX_EXP: i32 = 38;

    let min_pos = if lo > 0.0 {
        lo.max(MIN_LOG)
    } else if hi > 0.0 {
        (hi.max(MIN_LOG) / 10.0).max(MIN_LOG)
    } else {
        1.0
    };
    let max_pos = hi.max(min_pos * 10.0);
    let exp_lo = ((min_pos.log10() + 1e-6).floor() as i32).clamp(MIN_EXP, MAX_EXP - 1);
    let exp_hi = ((max_pos.log10() - 1e-6).ceil() as i32).clamp(exp_lo + 1, MAX_EXP);
    let nice_min = 10f64.powi(exp_lo);
    let nice_max = 10f64.powi(exp_hi);
    let span = f64::from(exp_hi - exp_lo).max(1.0);
    let total_decades = (exp_hi - exp_lo + 1) as usize;
    let stride = total_decades.div_ceil(max_ticks).max(1);

    let mut ticks = Vec::with_capacity(total_decades);
    let mut e = exp_lo;
    while e <= exp_hi {
        let val = 10f64.powi(e);
        let pos = (f64::from(e - exp_lo) / span).clamp(0.0, 1.0) as f32;
        ticks.push(AxisTick {
            value: val as f32,
            position: pos,
            label: format_axis_value(val, format),
        });
        e += stride as i32;
    }
    if ticks.last().is_none_or(|t| (t.position - 1.0).abs() > 1e-3) {
        ticks.push(AxisTick {
            value: nice_max as f32,
            position: 1.0,
            label: format_axis_value(nice_max, format),
        });
    }

    AxisLayout {
        min: nice_min as f32,
        max: nice_max as f32,
        scale: AxisScale::Log10,
        ticks,
    }
}

/// Selects non-overlapping X-axis tick indices given `count` categories, `available_width` px,
/// and a minimum spacing of `min_slot_px` per tick label.
pub fn select_x_tick_indices(count: usize, available_width: f32, min_slot_px: f32) -> Vec<usize> {
    if count == 0 {
        return Vec::new();
    }
    if count == 1 {
        return vec![0];
    }
    let min_slot = if min_slot_px.is_finite() && min_slot_px > 1.0 {
        min_slot_px
    } else {
        56.0
    };
    let width = if available_width.is_finite() && available_width > 0.0 {
        available_width
    } else {
        min_slot
    };
    let max_labels = ((width / min_slot).floor() as usize).clamp(2, count);
    if max_labels >= count {
        return (0..count).collect();
    }
    let stride = (count - 1).div_ceil(max_labels - 1).max(1);
    let mut out = Vec::with_capacity(max_labels);
    let mut i = 0;
    while i < count {
        out.push(i);
        i += stride;
    }
    if let Some(&last) = out.last()
        && last != count - 1
    {
        // Replace the penultimate tick if keeping both would crowd the right edge.
        let gap = (count - 1 - last) as f32 * (width / (count - 1) as f32);
        if gap < min_slot * 0.9 && out.len() > 1 {
            out.pop();
        }
        out.push(count - 1);
    }
    out
}

/// Shared axis-aligned rectangle in logical pixels used by both SVG and Skia renderers.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PlotRect {
    /// Left X origin in logical pixels.
    pub x: f32,
    /// Top Y origin in logical pixels.
    pub y: f32,
    /// Plot width in logical pixels.
    pub w: f32,
    /// Plot height in logical pixels.
    pub h: f32,
}

impl PlotRect {
    /// Creates a plot rectangle at `(x, y)` with size `(w, h)`.
    #[inline]
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    /// Right edge coordinate (`x + w`).
    #[inline]
    pub fn right(self) -> f32 {
        self.x + self.w
    }

    /// Bottom edge coordinate (`y + h`).
    #[inline]
    pub fn bottom(self) -> f32 {
        self.y + self.h
    }
}

/// Truncates `text` to at most `max_chars` Unicode scalar values, appending `…` if truncated.
pub fn truncate_label(text: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let char_count = text.chars().count();
    if char_count <= max_chars {
        return text.to_owned();
    }
    if max_chars == 1 {
        return "…".to_owned();
    }
    let mut out: String = text.chars().take(max_chars - 1).collect();
    out.push('…');
    out
}
