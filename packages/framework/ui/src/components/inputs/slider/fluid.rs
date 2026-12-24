//! Fluid slider helpers: unconditional [`SliderStyle`] re-export, flanking leading/trailing icon
//! nudge wrapper, and drawn fluid capsule rail style helpers.

use nativeview_abi::{ColorRgba, Dimension};
use nativeview_reactive::{CopyProp, LocalSignal, ReadSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::{AlignItems, FlexDirection, Overflow};
use nativeview_view::{AnyView, For, Node, Prop, Show};

use crate::components::control_chrome::use_is_rtl;
use crate::components::inputs::slider::state::SliderRange;
use crate::focus::Orientation;
use crate::surface::{SurfaceStyleExt, TypedSurfaceStyle};
use crate::theme::{Theme, use_theme};

#[cfg(feature = "slider")]
pub use nativeview_slider::SliderStyle;

/// Visual and interaction style of a [`super::Slider`].
#[cfg(not(feature = "slider"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SliderStyle {
    /// Standard slider with a thumb handle.
    #[default]
    Default,
    /// Thumbless fluid capsule track that expands on press and rubber-band stretches at bounds.
    Fluid,
}

/// Steps `cur` by `delta` discrete tick indices within `[lo, hi]` for `tick_count >= 2`,
/// clamping to `0..=tick_count - 1`.
#[inline]
pub(crate) fn step_by_ticks(cur: f64, lo: f64, hi: f64, tick_count: u16, delta: i32) -> f64 {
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

#[inline]
pub(crate) fn fluid_stretch_for_norm(norm: f32, invert_axis: bool) -> f32 {
    let signed_norm = if invert_axis { 1.0 - norm } else { norm };
    let over = if signed_norm < 0.0 {
        signed_norm
    } else if signed_norm > 1.0 {
        signed_norm - 1.0
    } else {
        0.0
    };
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

/// Applies the rubber-band overscroll transform along the slider's travel axis.
///
/// Caps the scale factor (`<= 3.5%`) so wide desktop sliders stretch by roughly `stretch` pixels
/// while keeping the anchored end stationary and avoiding collisions with adjacent columns/icons.
#[inline]
pub(crate) fn apply_fluid_stretch_transform(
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
        s.translate_x(dx * 0.5)
            .scale_xy(1.0 + scale_delta, 1.0)
    }
}

#[inline]
pub(crate) fn apply_fluid_rail_style(
    mut s: TypedStyle,
    theme: &Theme,
    is_vertical: bool,
    is_rtl: bool,
    dragging: bool,
    stretch: f32,
) -> TypedStyle {
    #[cfg(feature = "slider")]
    let thick = {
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
    };
    #[cfg(not(feature = "slider"))]
    let thick = {
        let lim = 17.0f32;
        let base = if dragging { 14.0 } else { 7.0 };
        let sr = (stretch.abs() / lim).clamp(0.0, 1.0);
        (base * (1.0 - 0.14 * sr)).max(1.0)
    };
    // Crisp borderless filled capsule: always keep `theme.radius.full` + `overflow(Overflow::Hidden)`
    // so corners stay perfectly semicircular across 7px <-> 14px expansion without radius lag.
    s = s
        .overflow(Overflow::Hidden)
        .surface(TypedSurfaceStyle {
            background: theme.border.default,
            border_width: 0.0,
            border_color: ColorRgba::TRANSPARENT,
            border_radius: theme.radius.full,
            opacity: 1.0,
            box_shadow: None,
        })
        .transition_transform();
    s = if is_vertical {
        s.width_px(thick)
    } else {
        s.height_px(thick)
    };
    apply_fluid_stretch_transform(s, is_vertical, is_rtl, stretch)
}

/// Renders evenly spaced tick dots inside `slider-rail` when `tick_count >= 2`.
pub(crate) fn slider_ticks_layer(
    tick_count: CopyProp<u16>,
    range: CopyProp<SliderRange>,
    current: CopyProp<f64>,
    #[cfg_attr(not(feature = "slider"), expect(unused_variables, reason = "the fill span is a `slider` policy"))]
    neutral: CopyProp<Option<f64>>,
    orientation: CopyProp<Orientation>,
    direction: CopyProp<Option<LayoutDirection>>,
) -> impl nativeview_view::View {
    #[cfg(feature = "slider")]
    let (max_ticks, tick_d) = (
        nativeview_slider::policy::slider_max_rendered_ticks(),
        nativeview_slider::policy::slider_tick_diameter(),
    );
    #[cfg(not(feature = "slider"))]
    let (max_ticks, tick_d) = (51u16, 4.0f32);

    Show::new(
        CopyProp::from_derived(move || tick_count.get() >= 2),
        move || {
            let tick_indices = Prop::Derived(Box::new(move || {
                let tc = tick_count.get();
                if tc < 2 {
                    Vec::new()
                } else {
                    (0..tc.min(max_ticks)).collect::<Vec<u16>>()
                }
            }));
            // Inset by 3.5px along the travel axis so edge ticks (0% and 100%) center inside the
            // capsule endcaps, matching `SliderSkiaSystem`.
            Node::new()
                .data_slot("slider-ticks")
                .style(move || {
                    let is_vertical = orientation.get() == Orientation::Vertical;
                    let base = TypedStyle::new().position_absolute().pointer_events_none();
                    if is_vertical {
                        base.inset_left_px(0.0)
                            .inset_right_px(0.0)
                            .inset_top_px(3.5)
                            .inset_bottom_px(3.5)
                    } else {
                        base.inset_top_px(0.0)
                            .inset_bottom_px(0.0)
                            .inset_left_px(3.5)
                            .inset_right_px(3.5)
                    }
                })
                .child(For::new(
                    tick_indices,
                    |&i| i,
                    move |idx_sig: ReadSignal<u16>| {
                        Node::new().data_slot("slider-tick").style(move || {
                            let i = idx_sig.get();
                            let count = tick_count.get().min(max_ticks).max(2);
                            #[cfg(feature = "slider")]
                            let tf = nativeview_slider::slider_tick_fraction(i, count);
                            #[cfg(not(feature = "slider"))]
                            let tf = f32::from(i) / f32::from(count - 1);

                            let r = range.get();
                            let frac = r.percent(current.get()) / 100.0;
                            #[cfg(feature = "slider")]
                            let (fill_start, fill_end) = {
                                let nf = nativeview_slider::slider_neutral_fraction(
                                    neutral.get().map(|v| v as f32),
                                    r.min() as f32,
                                    r.max() as f32,
                                );
                                nativeview_slider::slider_fill_span(frac, nf)
                            };
                            #[cfg(not(feature = "slider"))]
                            let (fill_start, fill_end) = (0.0f32, frac);

                            let on_active = fill_end > fill_start
                                && tf >= fill_start - 1e-4
                                && tf <= fill_end + 1e-4;
                            let theme = use_theme();
                            let bg = if on_active {
                                ColorRgba::rgba(0xFF, 0xFF, 0xFF, 0xCC)
                            } else if theme.is_dark() {
                                ColorRgba::rgba(0x94, 0xA3, 0xB8, 0xB0)
                            } else {
                                ColorRgba::rgba(0x64, 0x74, 0x8B, 0xB0)
                            };

                            let is_vertical = orientation.get() == Orientation::Vertical;
                            let is_rtl = use_is_rtl(direction.get());
                            let pct = Dimension::Percent(tf * 100.0);
                            let half = tick_d * 0.5;
                            let base = TypedStyle::new()
                                .position_absolute()
                                .pointer_events_none()
                                .width_px(tick_d)
                                .height_px(tick_d)
                                .surface(TypedSurfaceStyle {
                                    background: bg,
                                    border_width: 0.0,
                                    border_color: ColorRgba::TRANSPARENT,
                                    border_radius: theme.radius.full,
                                    opacity: 1.0,
                                    box_shadow: None,
                                });
                            if is_vertical {
                                base.inset_left(Dimension::Percent(50.0))
                                    .inset_bottom(pct)
                                    .translate(-half, half)
                            } else if is_rtl {
                                base.inset_top(Dimension::Percent(50.0))
                                    .inset_right(pct)
                                    .translate(half, -half)
                            } else {
                                base.inset_top(Dimension::Percent(50.0))
                                    .inset_left(pct)
                                    .translate(-half, -half)
                            }
                        })
                    },
                ))
        },
    )
}

/// Renders the neutral anchor marker inside `slider-rail` when `neutral_value` is within `[min, max]`.
pub(crate) fn slider_neutral_marker_layer(
    range: CopyProp<SliderRange>,
    neutral: CopyProp<Option<f64>>,
    orientation: CopyProp<Orientation>,
    direction: CopyProp<Option<LayoutDirection>>,
) -> impl nativeview_view::View {
    let neutral_frac = move || -> Option<f32> {
        let nv = neutral.get()?;
        let r = range.get();
        #[cfg(feature = "slider")]
        {
            nativeview_slider::slider_neutral_fraction(Some(nv as f32), r.min() as f32, r.max() as f32)
        }
        #[cfg(not(feature = "slider"))]
        {
            let span = r.max() - r.min();
            if span > 0.0 && nv >= r.min() && nv <= r.max() {
                Some(((nv - r.min()) / span) as f32)
            } else {
                None
            }
        }
    };

    Show::new(
        CopyProp::from_derived(move || neutral_frac().is_some()),
        move || {
            Node::new()
                .data_slot("slider-neutral-marker")
                .style(move || {
                    let nf = neutral_frac().unwrap_or(0.5);
                    let theme = use_theme();
                    let bg = if theme.is_dark() {
                        ColorRgba::rgba(0xCB, 0xD5, 0xE1, 0xCC)
                    } else {
                        ColorRgba::rgba(0x47, 0x55, 0x69, 0xB0)
                    };
                    let is_vertical = orientation.get() == Orientation::Vertical;
                    let is_rtl = use_is_rtl(direction.get());
                    let pct = Dimension::Percent(nf * 100.0);
                    let base = TypedStyle::new()
                        .position_absolute()
                        .pointer_events_none()
                        .surface(TypedSurfaceStyle {
                            background: bg,
                            border_width: 0.0,
                            border_color: ColorRgba::TRANSPARENT,
                            border_radius: 1.0,
                            opacity: 1.0,
                            box_shadow: None,
                        });
                    if is_vertical {
                        base.inset_left_px(0.0)
                            .inset_right_px(0.0)
                            .height_px(2.0)
                            .inset_bottom(pct)
                            .translate_y(1.0)
                    } else if is_rtl {
                        base.inset_top_px(0.0)
                            .inset_bottom_px(0.0)
                            .width_px(2.0)
                            .inset_right(pct)
                            .translate_x(1.0)
                    } else {
                        base.inset_top_px(0.0)
                            .inset_bottom_px(0.0)
                            .width_px(2.0)
                            .inset_left(pct)
                            .translate_x(-1.0)
                    }
                })
        },
    )
}

#[inline]
fn nudge_style(stretch: f32, is_leading: bool, is_vertical: bool, is_rtl: bool) -> TypedStyle {
    #[cfg(feature = "slider")]
    let max_nudge = nativeview_slider::policy::slider_fluid_icon_nudge();
    #[cfg(not(feature = "slider"))]
    let max_nudge = 8.0f32;

    let active = if is_leading { stretch < 0.0 } else { stretch > 0.0 };
    let nudge = if active {
        #[cfg(feature = "slider")]
        {
            nativeview_slider::fluid_icon_nudge(
                stretch,
                nativeview_slider::policy::slider_fluid_stretch_limit(),
                max_nudge,
            )
        }
        #[cfg(not(feature = "slider"))]
        {
            (stretch / 17.0).clamp(-1.0, 1.0) * max_nudge
        }
    } else {
        0.0
    };
    let mut s = TypedStyle::new().flex_shrink(0.0).transition_transform();
    if nudge.abs() > 1e-3 {
        let ratio = (nudge.abs() / max_nudge.max(1.0)).clamp(0.0, 1.0);
        s = if is_vertical {
            s.translate_y(-nudge).scale(1.0 + 0.08 * ratio)
        } else {
            let dx = if is_rtl { -nudge } else { nudge };
            s.translate_x(dx).scale(1.0 + 0.08 * ratio)
        };
    }
    s
}

/// Wraps a slider control with optional `leading` and `trailing` sibling slots that smoothly nudge
/// and scale in sync with `stretch_sig` during fluid edge overscroll.
pub(crate) fn wrap_flanking_slots(
    control: AnyView,
    leading: Option<AnyView>,
    trailing: Option<AnyView>,
    stretch_sig: LocalSignal<f32>,
    orientation_copy: CopyProp<Orientation>,
    direction_copy: CopyProp<Option<LayoutDirection>>,
) -> AnyView {
    if leading.is_none() && trailing.is_none() {
        return control;
    }
    let mut row = Node::new().data_slot("slider-flank-row").style(move || {
        let is_vertical = orientation_copy.get() == Orientation::Vertical;
        let mut s = TypedStyle::new()
            .flex_direction(if is_vertical {
                FlexDirection::ColumnReverse
            } else {
                FlexDirection::Row
            })
            .align_items(AlignItems::Center)
            .gap(10.0);
        if !is_vertical {
            s = s.width_pct(100.0);
        }
        s
    });
    if let Some(lead) = leading {
        row = row.child(
            Node::new()
                .data_slot("slider-leading")
                .style(move || {
                    nudge_style(
                        stretch_sig.get(),
                        true,
                        orientation_copy.get() == Orientation::Vertical,
                        use_is_rtl(direction_copy.get()),
                    )
                })
                .child(lead),
        );
    }
    row = row.child(
        Node::new()
            .style(move || {
                let is_vertical = orientation_copy.get() == Orientation::Vertical;
                let mut s = TypedStyle::new().flex_grow(1.0);
                if !is_vertical {
                    s = s.min_width(nativeview_abi::Dimension::Points(0.0));
                }
                s
            })
            .child(control),
    );
    if let Some(trail) = trailing {
        row = row.child(
            Node::new()
                .data_slot("slider-trailing")
                .style(move || {
                    nudge_style(
                        stretch_sig.get(),
                        false,
                        orientation_copy.get() == Orientation::Vertical,
                        use_is_rtl(direction_copy.get()),
                    )
                })
                .child(trail),
        );
    }
    AnyView::new(row)
}
