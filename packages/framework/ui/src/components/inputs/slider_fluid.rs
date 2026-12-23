//! Fluid slider helpers: unconditional [`SliderStyle`] re-export, flanking leading/trailing icon
//! nudge wrapper, and drawn fluid capsule rail style helpers.

use nativeview_reactive::{CopyProp, LocalSignal};
use nativeview_style::TypedStyle;
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::{AlignItems, FlexDirection};
use nativeview_view::{AnyView, Node};

use crate::components::control_chrome::use_is_rtl;
use crate::focus::Orientation;

#[cfg(feature = "slider")]
pub use nativeview_slider::SliderStyle;

/// Visual and interaction style of a [`super::slider::Slider`].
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

#[inline]
pub(crate) fn apply_fluid_rail_style(
    mut s: TypedStyle,
    is_vertical: bool,
    is_rtl: bool,
    dragging: bool,
    stretch: f32,
) -> TypedStyle {
    #[cfg(feature = "slider")]
    let (thick, default_len) = {
        use nativeview_slider::policy::{
            slider_default_length, slider_fluid_expanded_thickness, slider_fluid_rest_thickness,
            slider_fluid_stretch_limit,
        };
        let lim = slider_fluid_stretch_limit();
        let thick = nativeview_slider::fluid_track_thickness(
            slider_fluid_rest_thickness(),
            slider_fluid_expanded_thickness(),
            if dragging { 1.0 } else { 0.0 },
            stretch / lim,
        );
        (thick, slider_default_length())
    };
    #[cfg(not(feature = "slider"))]
    let (thick, default_len) = {
        let lim = 17.0f32;
        let base = if dragging { 14.0 } else { 7.0 };
        let sr = (stretch.abs() / lim).clamp(0.0, 1.0);
        ((base * (1.0 - 0.14 * sr)).max(1.0), 160.0f32)
    };
    s = s.border_radius(thick * 0.5).transition_all();
    if is_vertical {
        s = s.width_px(thick);
        if stretch.abs() > 1e-3 {
            s = s
                .translate_y(-stretch * 0.5)
                .scale_xy(1.0, 1.0 + stretch.abs() / default_len);
        }
    } else {
        s = s.height_px(thick);
        if stretch.abs() > 1e-3 {
            let dx = if is_rtl { -stretch } else { stretch };
            s = s
                .translate_x(dx * 0.5)
                .scale_xy(1.0 + stretch.abs() / default_len, 1.0);
        }
    }
    s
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
