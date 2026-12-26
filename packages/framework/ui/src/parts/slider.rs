//! Feature-encapsulating [`crate::Slider`] helpers published via `nativeview_ui::parts`.
//!
//! Encapsulating optional `feature = "slider"` math and `NativeSlider` leaf switching here lets
//! copied `slider` components preserve full OS-native presentation (`PresentationPolicy::Native` /
//! `Adaptive`) and tick snapping whenever `nativeview-ui/slider` is enabled, while still compiling
//! cleanly under default `nativeview-ui` features with zero `#[cfg(feature = "slider")]` gates in
//! copied user source.

use nativeview_reactive::{Callback, CopyProp, LocalSignal};
use nativeview_tables::LayoutDirection;
use nativeview_view::{AnyView, ModifierFn, View};

use crate::components::inputs::field_text::{FieldText, OptText};
use crate::focus::Orientation;
use crate::presentation::PresentationPolicy;

#[cfg(feature = "slider")]
pub use nativeview_slider::SliderStyle;

/// Visual and interaction style of [`crate::Slider`].
#[cfg(not(feature = "slider"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SliderStyle {
    /// Standard slider with a thumb handle.
    #[default]
    Default,
    /// Thumbless fluid capsule track that expands on press and rubber-band stretches at bounds.
    Fluid,
}

#[cfg(not(feature = "slider"))]
nativeview_abi::impl_variant_cases!(SliderStyle => Default, Fluid);

/// Quantizes `raw` against discrete ticks (or continuous step) matching `nativeview-slider`.
#[inline]
pub fn slider_quantize_ticks(
    raw: f32,
    min: f32,
    max: f32,
    step: f32,
    tick_count: u16,
    snap_to_ticks: bool,
) -> f32 {
    #[cfg(feature = "slider")]
    {
        nativeview_slider::quantize_slider_ticks(raw, min, max, step, tick_count, snap_to_ticks)
    }
    #[cfg(not(feature = "slider"))]
    {
        let _ = step;
        let span = max - min;
        if !raw.is_finite() || !min.is_finite() || !max.is_finite() || span <= 0.0 {
            return min;
        }
        let clamped = raw.clamp(min, max);
        if snap_to_ticks && tick_count >= 2 {
            let intervals = f32::from(tick_count - 1);
            let idx = (((clamped - min) / span) * intervals).round().clamp(0.0, intervals);
            return (min + (idx / intervals) * span).clamp(min, max);
        }
        clamped
    }
}

/// Returns the neutral anchor normalized fraction inside `[0.0, 1.0]` when `neutral` lies in
/// `[min, max]`.
#[inline]
pub fn slider_neutral_fraction(neutral: Option<f32>, min: f32, max: f32) -> Option<f32> {
    #[cfg(feature = "slider")]
    {
        nativeview_slider::slider_neutral_fraction(neutral, min, max)
    }
    #[cfg(not(feature = "slider"))]
    {
        let nv = neutral?;
        let span = max - min;
        if span > 0.0 && nv.is_finite() && nv >= min && nv <= max {
            Some(((nv - min) / span).clamp(0.0, 1.0))
        } else {
            None
        }
    }
}

/// Returns the normalized `(start, end)` active fill span for a slider value `frac` and optional
/// `neutral_frac`.
#[inline]
pub fn slider_fill_span(frac: f32, neutral_frac: Option<f32>) -> (f32, f32) {
    #[cfg(feature = "slider")]
    {
        nativeview_slider::slider_fill_span(frac, neutral_frac)
    }
    #[cfg(not(feature = "slider"))]
    {
        let f = frac.clamp(0.0, 1.0);
        match neutral_frac {
            Some(n) => {
                let n = n.clamp(0.0, 1.0);
                if f >= n { (n, f) } else { (f, n) }
            }
            None => (0.0, f),
        }
    }
}

/// Normalized position `[0.0, 1.0]` of discrete tick index `i` out of `count >= 2`.
#[inline]
pub fn slider_tick_fraction(i: u16, count: u16) -> f32 {
    #[cfg(feature = "slider")]
    {
        nativeview_slider::slider_tick_fraction(i, count)
    }
    #[cfg(not(feature = "slider"))]
    {
        if count < 2 { 0.0 } else { f32::from(i) / f32::from(count - 1) }
    }
}

/// Maximum number of rendered discrete tick dots and logical tick diameter.
#[inline]
pub fn slider_tick_metrics() -> (u16, f32) {
    #[cfg(feature = "slider")]
    {
        (
            nativeview_slider::policy::slider_max_rendered_ticks(),
            nativeview_slider::policy::slider_tick_diameter(),
        )
    }
    #[cfg(not(feature = "slider"))]
    {
        (51, 4.0)
    }
}

/// Rubber-band overscroll stretch in logical pixels for a fluid slider overscroll fraction `over`.
#[inline]
pub fn slider_fluid_stretch(over: f32) -> f32 {
    #[cfg(feature = "slider")]
    {
        use nativeview_slider::policy::{slider_default_length, slider_fluid_stretch_limit};
        nativeview_slider::rubber_band_stretch(
            over * slider_default_length(),
            slider_fluid_stretch_limit(),
        )
    }
    #[cfg(not(feature = "slider"))]
    {
        if !over.is_finite() || over == 0.0 {
            return 0.0;
        }
        let lim = 17.0f64;
        let abs_x = f64::from((over * 160.0).abs());
        let mag = (abs_x * lim * 0.55) / (lim + 0.55 * abs_x);
        (if over < 0.0 { -mag } else { mag }) as f32
    }
}

/// Fluid capsule rail thickness in logical pixels for `(dragging, stretch)`.
#[inline]
pub fn slider_fluid_track_thickness(dragging: bool, stretch: f32) -> f32 {
    #[cfg(feature = "slider")]
    {
        use nativeview_slider::policy::{
            slider_fluid_expanded_thickness, slider_fluid_rest_thickness,
            slider_fluid_stretch_limit,
        };
        let lim = slider_fluid_stretch_limit();
        nativeview_slider::fluid_track_thickness(
            slider_fluid_rest_thickness(),
            slider_fluid_expanded_thickness(),
            if dragging { 1.0 } else { 0.0 },
            stretch / lim,
        )
    }
    #[cfg(not(feature = "slider"))]
    {
        let lim = 17.0f32;
        let base = if dragging { 14.0 } else { 7.0 };
        let sr = (stretch.abs() / lim).clamp(0.0, 1.0);
        (base * (1.0 - 0.14 * sr)).max(1.0)
    }
}

/// Returns `(nudge_px, max_nudge_px)` for flanking leading/trailing icons on a stretched fluid
/// slider.
#[inline]
pub fn slider_fluid_icon_nudge(stretch: f32, active: bool) -> (f32, f32) {
    #[cfg(feature = "slider")]
    {
        let max_nudge = nativeview_slider::policy::slider_fluid_icon_nudge();
        let nudge = if active {
            nativeview_slider::fluid_icon_nudge(
                stretch,
                nativeview_slider::policy::slider_fluid_stretch_limit(),
                max_nudge,
            )
        } else {
            0.0
        };
        (nudge, max_nudge)
    }
    #[cfg(not(feature = "slider"))]
    {
        let max_nudge = 8.0f32;
        let nudge = if active {
            (stretch / 17.0).clamp(-1.0, 1.0) * max_nudge
        } else {
            0.0
        };
        (nudge, max_nudge)
    }
}

/// Props forwarded from [`crate::Slider`] when mounting an OS-native `nv.slider` leaf.
pub struct NativeSliderMount {
    /// Current slider value.
    pub value: CopyProp<f64>,
    /// Minimum bound.
    pub min: CopyProp<f64>,
    /// Maximum bound.
    pub max: CopyProp<f64>,
    /// Step size.
    pub step: CopyProp<f64>,
    /// Page step multiplier.
    pub page_steps: CopyProp<i32>,
    /// Slider orientation.
    pub orientation: CopyProp<Orientation>,
    /// Optional explicit layout direction.
    pub direction: CopyProp<Option<LayoutDirection>>,
    /// Disabled flag.
    pub disabled: CopyProp<bool>,
    /// Visible label.
    pub label: OptText,
    /// Formatted value text.
    pub value_text: OptText,
    /// Visual style (`Default` or `Fluid`).
    pub style: CopyProp<SliderStyle>,
    /// Optional neutral anchor value.
    pub neutral_value: CopyProp<Option<f64>>,
    /// Discrete tick count.
    pub tick_count: CopyProp<u16>,
    /// Whether dragging snaps to discrete ticks.
    pub snap_to_ticks: CopyProp<bool>,
    /// Optional DOM/a11y id.
    pub id: OptText,
    /// Optional `aria-describedby`.
    pub aria_describedby: OptText,
    /// Optional accessibility label.
    pub accessibility_label: OptText,
    /// Optional test id.
    pub test_id: OptText,
    /// Optional form field name.
    pub name: Option<String>,
    /// Live value-change callback.
    pub on_change: Option<Callback<f64>>,
    /// Commit callback on interaction end.
    pub on_commit: Option<Callback<f64>>,
    /// Overscroll stretch callback.
    pub on_stretch: Option<Callback<f64>>,
    /// Whether flanking leading/trailing views need stretch updates.
    pub has_flanking: bool,
    /// Local signal receiving stretch updates.
    pub stretch_sig: LocalSignal<f32>,
    /// Caller modifier factory.
    pub with: ModifierFn,
}

/// Switches between OS-native `NativeSlider` (`nv.slider`) and `drawn()` according to
/// `presentation`, returning `(is_native, control_view)`.
pub fn slider_native_or_drawn<F, D>(
    presentation: CopyProp<Option<PresentationPolicy>>,
    field_text: F,
    native_props: NativeSliderMount,
    drawn: impl Fn() -> D + 'static,
) -> (CopyProp<bool>, AnyView)
where
    F: Fn() -> FieldText + Clone + 'static,
    D: View + 'static,
{
    #[cfg(feature = "slider")]
    {
        let is_native = CopyProp::from_derived(
            crate::presentation::native_leaf_when::<nativeview_slider::Slider>(presentation),
        );
        let native = move || {
            let field = field_text();
            let mut mods = native_props.with.call();
            mods.push(field.labelled_by_aria());
            let orientation_copy = native_props.orientation;
            let mut leaf = crate::components::native_slider::NativeSlider::builder()
                .value(native_props.value)
                .min(native_props.min)
                .max(native_props.max)
                .step(native_props.step)
                .page_steps(native_props.page_steps)
                .orientation(orientation_copy)
                .direction(native_props.direction)
                .disabled(native_props.disabled)
                .label(native_props.label)
                .value_text(native_props.value_text)
                .style(native_props.style)
                .neutral_value(native_props.neutral_value)
                .tick_count(native_props.tick_count)
                .snap_to_ticks(native_props.snap_to_ticks)
                .id(native_props.id)
                .aria_describedby(field.described_by(Some(native_props.aria_describedby), None))
                .accessibility_label(native_props.accessibility_label)
                .test_id(native_props.test_id)
                .nv_style(move || {
                    (orientation_copy.get() == Orientation::Horizontal)
                        .then(|| nativeview_style::TypedStyle::new().width_pct(100.0))
                })
                .with(mods);
            if let Some(n) = native_props.name.clone() {
                leaf = leaf.name(n);
            }
            if let Some(cb) = native_props.on_change {
                leaf = leaf.on_change(cb);
            }
            if let Some(cb) = native_props.on_commit {
                leaf = leaf.on_commit(cb);
            }
            if native_props.has_flanking || native_props.on_stretch.is_some() {
                let stretch_sig = native_props.stretch_sig;
                let on_stretch = native_props.on_stretch;
                leaf = leaf.on_stretch(Callback::new(move |s: f64| {
                    stretch_sig.set(s as f32);
                    if let Some(cb) = on_stretch {
                        let _ = cb.try_call(s);
                    }
                }));
            }
            leaf.build()
        };
        let view = AnyView::new(crate::presentation::leaf_presentation::<
            nativeview_slider::Slider,
            _,
            _,
        >(presentation, native, drawn));
        (is_native, view)
    }
    #[cfg(not(feature = "slider"))]
    {
        let _ = (presentation, field_text, native_props);
        (CopyProp::from_static(false), AnyView::new(drawn()))
    }
}
