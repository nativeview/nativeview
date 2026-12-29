//! Pure zero-allocation tick-stepping and fluid rubber-band stretch transform helpers shared by
//! headless and native sliders.

use nativeview_style::TypedStyle;

/// Steps `cur` by `delta` discrete tick indices within `[lo, hi]` for `tick_count >= 2`,
/// clamping to `0..=tick_count - 1`.
#[inline]
pub fn step_by_ticks(cur: f64, lo: f64, hi: f64, tick_count: u16, delta: i32) -> f64 {
    if !lo.is_finite() || !hi.is_finite() || hi <= lo || tick_count < 2 {
        return lo;
    }
    let max_idx = i64::from(tick_count - 1);
    let intervals = max_idx as f64;
    let cur_frac = if cur.is_finite() {
        ((cur - lo) / (hi - lo)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let cur_idx = (cur_frac * intervals).round() as i64;
    let next_idx = (cur_idx + i64::from(delta)).clamp(0, max_idx);
    if next_idx <= 0 {
        if lo == 0.0 { 0.0 } else { lo }
    } else if next_idx >= max_idx {
        if hi == 0.0 { 0.0 } else { hi }
    } else {
        let v = lo + (hi - lo) * (next_idx as f64 / intervals);
        if v == 0.0 { 0.0 } else { v }
    }
}

/// Applies the rubber-band overscroll transform along the slider's travel axis.
///
/// Caps the scale factor (`<= 3.5%`) so wide desktop sliders stretch by roughly `stretch` pixels
/// while keeping the anchored end stationary and avoiding collisions with adjacent columns/icons.
#[inline]
pub fn apply_fluid_stretch_transform(
    s: TypedStyle,
    is_vertical: bool,
    is_rtl: bool,
    stretch: f32,
) -> TypedStyle {
    if stretch.abs() <= 1e-3 {
        return s;
    }
    let scale_delta = (stretch.abs() / 480.0).min(0.035);
    if is_vertical {
        s.translate_y(-stretch * 0.5)
            .scale_xy(1.0, 1.0 + scale_delta)
    } else {
        let dx = if is_rtl { -stretch } else { stretch };
        s.translate_x(dx * 0.5).scale_xy(1.0 + scale_delta, 1.0)
    }
}
