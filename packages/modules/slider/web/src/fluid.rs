//! Fluid capsule slider (`SliderStyle::Fluid`) CSS, SSR/DOM inner HTML, pointer rubber-band
//! physics, and APG keyboard stepping for `nativeview-slider-web`.

use nativeview_abi::num::{format_f64, format_f64_fixed};
use nativeview_slider::policy::{
    SLIDER_DEFAULT_LENGTH_PX, SLIDER_FLUID_EXPANDED_THICKNESS_PX, SLIDER_FLUID_REST_THICKNESS_PX,
    SLIDER_THICKNESS_PX, SLIDER_TICK_DIAMETER_PX, slider_fluid_expanded_thickness,
    slider_fluid_rest_thickness, slider_fluid_stretch_limit, slider_max_rendered_ticks,
};
use nativeview_slider::{
    SliderRef, fluid_track_thickness, normalize_slider_bounds, quantize_slider_ticks,
    rubber_band_stretch, slider_fill_span, slider_fraction, slider_neutral_fraction,
    slider_tick_fraction,
};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::is_node_rtl;

// Keep static `@layer nv-base` CSS constants lockstep with single-source `SLIDER_POLICY`.
const _: () = {
    assert!(SLIDER_DEFAULT_LENGTH_PX == 160);
    assert!(SLIDER_THICKNESS_PX == 28);
    assert!(SLIDER_FLUID_REST_THICKNESS_PX == 7);
    assert!(SLIDER_FLUID_EXPANDED_THICKNESS_PX == 14);
    assert!(SLIDER_TICK_DIAMETER_PX == 4);
};

/// Static `@layer nv-base` class name for standalone fluid capsule sliders.
pub const SLIDER_FLUID_BASE_CLASS: &str = "nv-slider-fluid";
/// Static `@layer nv-base` CSS declarations for standalone fluid capsule sliders.
pub const SLIDER_FLUID_BASE_CSS: &str = "position:relative;display:inline-flex;align-items:center;justify-content:center;box-sizing:border-box;margin:0;touch-action:none;user-select:none;cursor:pointer;outline:none;";
/// Static `@layer nv-base` class name for horizontal standalone fluid sliders.
pub const SLIDER_FLUID_HORIZONTAL_CLASS: &str = "nv-slider-fluid-h";
/// Static `@layer nv-base` CSS declarations for horizontal standalone fluid sliders.
pub const SLIDER_FLUID_HORIZONTAL_CSS: &str = "width:160px;height:28px;";
/// Static `@layer nv-base` class name for vertical standalone fluid sliders.
pub const SLIDER_FLUID_VERTICAL_CLASS: &str = "nv-slider-fluid-v";
/// Static `@layer nv-base` CSS declarations for vertical standalone fluid sliders.
pub const SLIDER_FLUID_VERTICAL_CSS: &str = "width:28px;height:160px;";
/// Deduplication key for `@layer nv-base` fluid slider inner-part CSS rules.
pub const SLIDER_FLUID_PARTS_RULE_KEY: &str = "nv-slider-fluid-parts";
/// `@layer nv-base` CSS rules styling the fluid capsule track, active fill, tick dots, neutral
/// marker, press-expansion spring transition, and focus ring (strictly below `@layer nv-s`).
pub const SLIDER_FLUID_PARTS_CSS: &str = "@layer nv-base{\
.nv-slider-fluid>.nv-slf-track{position:relative;overflow:hidden;border-radius:9999px;background:color-mix(in srgb,CanvasText 14%,transparent);pointer-events:none;transform:var(--nv-sf-transform,none);transition:height 220ms cubic-bezier(0.22,1.2,0.36,1),width 220ms cubic-bezier(0.22,1.2,0.36,1),transform 220ms cubic-bezier(0.22,1.2,0.36,1);will-change:transform;}\
.nv-slider-fluid-h>.nv-slf-track{width:100%;height:var(--nv-sf-thick,7px);}\
.nv-slider-fluid-h[data-nv-slider-active=\"true\"]>.nv-slf-track,.nv-slider-fluid-h:active:not([data-nv-slider-disabled=\"true\"])>.nv-slf-track{height:var(--nv-sf-thick,14px);}\
.nv-slider-fluid-v>.nv-slf-track{height:100%;width:var(--nv-sf-thick,7px);}\
.nv-slider-fluid-v[data-nv-slider-active=\"true\"]>.nv-slf-track,.nv-slider-fluid-v:active:not([data-nv-slider-disabled=\"true\"])>.nv-slf-track{width:var(--nv-sf-thick,14px);}\
.nv-slider-fluid[data-nv-slider-dragging=\"true\"]>.nv-slf-track{transition:height 140ms cubic-bezier(0.22,1.2,0.36,1),width 140ms cubic-bezier(0.22,1.2,0.36,1);}\
.nv-slider-fluid:focus-visible>.nv-slf-track{outline:2px solid var(--nv-slider-tint,AccentColor);outline-offset:3px;}\
.nv-slider-fluid .nv-slf-fill{position:absolute;inset-block:0;background:var(--nv-slider-tint,#2563eb);pointer-events:none;}\
.nv-slider-fluid-v .nv-slf-fill{inset-inline:0;inset-block:auto;}\
.nv-slider-fluid .nv-slf-tick{position:absolute;width:4px;height:4px;border-radius:9999px;top:50%;transform:translate(-50%,-50%);background:color-mix(in srgb,CanvasText 38%,transparent);pointer-events:none;}\
.nv-slider-fluid:dir(rtl) .nv-slf-tick{transform:translate(50%,-50%);}\
.nv-slider-fluid-v .nv-slf-tick{left:50%;top:auto;transform:translate(-50%,50%);}\
.nv-slider-fluid .nv-slf-tick[data-active=\"true\"]{background:rgba(255,255,255,0.82);}\
.nv-slider-fluid .nv-slf-neutral{position:absolute;top:0;bottom:0;width:2px;transform:translateX(-50%);background:color-mix(in srgb,CanvasText 45%,transparent);pointer-events:none;}\
.nv-slider-fluid:dir(rtl) .nv-slf-neutral{transform:translateX(50%);}\
.nv-slider-fluid-v .nv-slf-neutral{left:0;right:0;top:auto;bottom:auto;height:2px;width:auto;transform:translateY(50%);}\
}";

/// Tracked Rust-committed state for a standalone fluid slider node (`SliderStyle::Fluid`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FluidSliderState {
    /// Current clamped slider value.
    pub value: f32,
    /// Normalized minimum bound.
    pub min: f32,
    /// Normalized maximum bound.
    pub max: f32,
    /// Step increment (`<= 0` means continuous).
    pub step: f32,
    /// Optional neutral anchor value for bidirectional fill.
    pub neutral_value: Option<f32>,
    /// Number of evenly spaced track tick marks (`< 2` means none).
    pub tick_count: u16,
    /// Whether interaction snaps strictly to tick positions.
    pub snap_to_ticks: bool,
    /// Whether the slider is vertically oriented.
    pub vertical: bool,
    /// Whether horizontal layout direction is RTL.
    pub is_rtl: bool,
    /// Effective disabled state (`Slider::disabled || Interaction::disabled`).
    pub disabled: bool,
}

/// Writes the inner HTML for a standalone fluid capsule slider (`<div class="nv-slf-track">…</div>`).
pub fn write_fluid_inner_html(state: FluidSliderState, out: &mut String) {
    let frac = slider_fraction(state.value, state.min, state.max);
    let neutral_frac = slider_neutral_fraction(state.neutral_value, state.min, state.max);
    let (fill_start, fill_end) = slider_fill_span(frac, neutral_frac);
    let span = (fill_end - fill_start).max(0.0);

    let mut num = [0u8; 24];
    out.push_str("<div class=\"nv-slf-track\"><div class=\"nv-slf-fill\" style=\"");
    if state.vertical {
        out.push_str("bottom:");
        out.push_str(format_f64(&mut num, f64::from(fill_start) * 100.0));
        out.push_str("%;height:");
        out.push_str(format_f64(&mut num, f64::from(span) * 100.0));
        out.push_str("%;");
    } else {
        out.push_str("inset-inline-start:");
        out.push_str(format_f64(&mut num, f64::from(fill_start) * 100.0));
        out.push_str("%;width:");
        out.push_str(format_f64(&mut num, f64::from(span) * 100.0));
        out.push_str("%;");
    }
    out.push_str("\"></div>");

    if state.tick_count >= 2 {
        let count = state.tick_count.min(slider_max_rendered_ticks());
        for i in 0..count {
            let tf = slider_tick_fraction(i, count);
            let on_active = span > 0.0 && tf >= fill_start - 1e-4 && tf <= fill_end + 1e-4;
            out.push_str("<span class=\"nv-slf-tick\" data-active=\"");
            out.push_str(if on_active { "true" } else { "false" });
            out.push_str("\" style=\"");
            if state.vertical {
                out.push_str("bottom:");
            } else {
                out.push_str("inset-inline-start:");
            }
            out.push_str(format_f64(&mut num, f64::from(tf) * 100.0));
            out.push_str("%;\"></span>");
        }
    }

    if let Some(nf) = neutral_frac {
        out.push_str("<span class=\"nv-slf-neutral\" style=\"");
        if state.vertical {
            out.push_str("bottom:");
        } else {
            out.push_str("inset-inline-start:");
        }
        out.push_str(format_f64(&mut num, f64::from(nf) * 100.0));
        out.push_str("%;\"></span>");
    }

    out.push_str("</div>");
}

/// Computes `(quantized_value, stretch_px, track_thickness_px)` from a pointer coordinate against
/// a fluid slider's bounding rect.
pub fn fluid_pointer_sample(
    state: FluidSliderState,
    client_x: f64,
    client_y: f64,
    rect_left: f64,
    rect_top: f64,
    rect_w: f64,
    rect_h: f64,
) -> (f32, f32, f32) {
    let (len, signed_px) = if state.vertical {
        let len = rect_h.max(1.0);
        (len, rect_top + len - client_y)
    } else {
        let len = rect_w.max(1.0);
        let raw = client_x - rect_left;
        (len, if state.is_rtl { len - raw } else { raw })
    };

    let overscroll_px = if signed_px < 0.0 {
        signed_px as f32
    } else if signed_px > len {
        (signed_px - len) as f32
    } else {
        0.0
    };

    let frac = (signed_px / len).clamp(0.0, 1.0);
    let raw_val = (f64::from(state.min) + (f64::from(state.max) - f64::from(state.min)) * frac) as f32;
    let value = quantize_slider_ticks(
        raw_val,
        state.min,
        state.max,
        state.step,
        state.tick_count,
        state.snap_to_ticks,
    );

    let limit = slider_fluid_stretch_limit();
    let stretch = rubber_band_stretch(overscroll_px, limit);
    let thick = fluid_track_thickness(
        slider_fluid_rest_thickness(),
        slider_fluid_expanded_thickness(),
        1.0,
        stretch / limit,
    );
    (value, stretch, thick)
}

/// Formats the CSS `transform` value for a rubber-banding fluid capsule track into a caller-owned
/// stack buffer with zero heap allocation (empty slice when settled).
pub(crate) fn format_fluid_track_transform_css<'a>(
    buf: &'a mut [u8; 64],
    state: FluidSliderState,
    stretch_px: f32,
    track_len_px: f32,
) -> &'a str {
    if !stretch_px.is_finite() || stretch_px.abs() <= 1e-3 {
        return "";
    }
    let len = track_len_px.max(1.0);
    let scale = 1.0 + stretch_px.abs() / len;
    let mut n1 = [0u8; 24];
    let mut n2 = [0u8; 24];
    let (prefix, mid, delta) = if state.vertical {
        (&b"translateY("[..], &b"px) scaleY("[..], -stretch_px * 0.5)
    } else {
        let dx = if state.is_rtl { -stretch_px } else { stretch_px } * 0.5;
        (&b"translateX("[..], &b"px) scaleX("[..], dx)
    };
    let d_str = format_f64_fixed(&mut n1, f64::from(delta), 2);
    let s_str = format_f64_fixed(&mut n2, f64::from(scale), 4);
    let mut pos = 0usize;
    for chunk in [prefix, d_str.as_bytes(), mid, s_str.as_bytes(), b")"] {
        let end = pos + chunk.len();
        if end > buf.len() {
            return "";
        }
        buf[pos..end].copy_from_slice(chunk);
        pos = end;
    }
    // SAFETY: all written chunks are pure ASCII.
    unsafe { core::str::from_utf8_unchecked(&buf[..pos]) }
}

/// Computes the CSS `transform` value for a rubber-banding fluid capsule track (empty when settled).
pub fn fluid_track_transform_css(state: FluidSliderState, stretch_px: f32, track_len_px: f32) -> String {
    let mut buf = [0u8; 64];
    format_fluid_track_transform_css(&mut buf, state, stretch_px, track_len_px).to_owned()
}

/// Computes the next quantized value for an APG slider keyboard navigation key on a fluid slider.
pub fn fluid_step_for_key(state: FluidSliderState, key: &str) -> Option<f32> {
    if state.disabled || state.max <= state.min {
        return None;
    }
    let span = f64::from(state.max) - f64::from(state.min);
    let base_step = if state.snap_to_ticks && state.tick_count >= 2 {
        span / f64::from(state.tick_count - 1)
    } else if state.step.is_finite() && state.step > 0.0 {
        f64::from(state.step)
    } else {
        span * 0.01
    };

    let raw = match key {
        "Home" => state.min,
        "End" => state.max,
        "PageUp" => (f64::from(state.value) + base_step * 10.0) as f32,
        "PageDown" => (f64::from(state.value) - base_step * 10.0) as f32,
        "ArrowUp" => (f64::from(state.value) + base_step) as f32,
        "ArrowDown" => (f64::from(state.value) - base_step) as f32,
        "ArrowRight" => {
            let delta = if !state.vertical && state.is_rtl { -base_step } else { base_step };
            (f64::from(state.value) + delta) as f32
        }
        "ArrowLeft" => {
            let delta = if !state.vertical && state.is_rtl { base_step } else { -base_step };
            (f64::from(state.value) + delta) as f32
        }
        _ => return None,
    };

    Some(quantize_slider_ticks(
        raw,
        state.min,
        state.max,
        state.step,
        state.tick_count,
        state.snap_to_ticks,
    ))
}

#[inline]
pub(crate) fn resolve_range(row: &SliderRef<'_>) -> (f32, f32, Option<f32>, f32) {
    let (lo, hi) = normalize_slider_bounds(row.min(), row.max());
    let raw_val = row.value();
    let val = if raw_val.is_finite() {
        let c = raw_val.clamp(lo, hi);
        if c == 0.0 { 0.0 } else { c }
    } else {
        lo
    };
    let span = f64::from(hi) - f64::from(lo);
    let raw_step = if row.snap_to_ticks() && row.tick_count() >= 2 && hi > lo {
        let intervals = f64::from(row.tick_count() - 1);
        let ts = (span / intervals) as f32;
        if ts.is_finite() && ts > 0.0 {
            let rounded = (f64::from(ts) * 10_000.0).round() / 10_000.0;
            if (rounded * intervals - span).abs() <= 1e-7 * span.abs().max(1.0) {
                ts
            } else {
                0.0
            }
        } else {
            0.0
        }
    } else {
        row.step()
    };
    // Emit `step="any"` when continuous OR when `step` does not evenly divide `hi - lo` so
    // `max` remains reachable on HTML `<input type="range">` (matching `quantize_slider_value`).
    let step = (raw_step.is_finite() && raw_step > 0.0 && hi > lo)
        .then_some(raw_step)
        .filter(|&s| {
            let count = span / f64::from(s);
            count.is_finite() && (count - count.round()).abs() <= 1e-4 * count.abs().max(1.0)
        });
    (lo, hi, step, val)
}

#[inline]
pub(crate) fn resolve_fluid_state(
    store: &NodeStore,
    node: NodeId,
    row: &SliderRef<'_>,
    core_disabled: bool,
) -> FluidSliderState {
    let (min, max, _, value) = resolve_range(row);
    FluidSliderState {
        value,
        min,
        max,
        step: row.step(),
        neutral_value: row.neutral_value().filter(|v| v.is_finite()),
        tick_count: row.tick_count(),
        snap_to_ticks: row.snap_to_ticks(),
        vertical: row.vertical(),
        is_rtl: !row.vertical() && is_node_rtl(store, node),
        disabled: row.disabled() || core_disabled,
    }
}

#[inline]
pub(crate) fn format_u16(buf: &mut [u8; 8], mut v: u16) -> &str {
    let mut i = buf.len();
    if v == 0 {
        i -= 1;
        buf[i] = b'0';
    } else {
        while v > 0 {
            i -= 1;
            buf[i] = b'0' + (v % 10) as u8;
            v /= 10;
        }
    }
    // SAFETY: only ASCII digits were written.
    unsafe { core::str::from_utf8_unchecked(&buf[i..]) }
}
