//! [`Dial`]: a value on a circular scale, composed from a track, a fill, a marker, and whatever
//! the caller puts into the middle.

pub mod paint;
#[cfg(test)]
mod tests;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_gauge::Gauge;
use nativeview_interop::traits::{HighContrast, use_trait};
use nativeview_motion::value::{use_animated_signal, with_spring, with_timing};
use nativeview_motion::{EasingCurve, SpringSpec};
use nativeview_reactive::{Memo, untrack};
use nativeview_store::Rgba;
use nativeview_style::TypedStyle;
use nativeview_svg::{Paint, SvgPicture, SvgValue};
use nativeview_tables::tables::AriaRole;
use nativeview_tables::transform::Transform2D;
use nativeview_view::{
    AnyView, AriaProps, LeafNode, ModifierList, Node, OptProp, OptTextProp, Prop, View, component,
    table_value,
};

pub use nativeview_svg::GradientStop;
pub use paint::{DialPaint, DialScale, DialShape};

use crate::theme::use_theme;
use paint::{DialGap, DialGeometry, DialLayerRole, GAP_RADIUS};

/// What marks a dial's value on its scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DialMarker {
    /// Nothing; the end of the fill shows the value.
    #[default]
    None,
    /// A dot in the color of the scale at the value, in a gap cut out of the scale.
    Dot,
}

/// Square layer over the whole dial that takes no input.
fn layer() -> TypedStyle {
    TypedStyle::new()
        .position_absolute()
        .inset_left_px(0.0)
        .inset_top_px(0.0)
        .inset_right_px(0.0)
        .inset_bottom_px(0.0)
        .pointer_events_none()
}

/// A read-only value on a circular scale.
///
/// The scale runs from `min` to `max` along `shape`. `fill` covers it from `origin` (`min` when
/// unset) to the value; `fill_below` replaces it while the value is below `origin`. `children`
/// sit in the middle and `caption` in the gap at the bottom. `marker_view` rides the scale at the
/// value; with `marker_turns`, a view drawn pointing up points along the scale.
///
/// `size_px` and `thickness_px` hold at the default text size; with larger system text the dial grows,
/// so that what is in the middle keeps fitting.
///
/// A changed value moves the fill and the marker with `spring`; reduced motion moves them at
/// once. The scale always runs clockwise, also in right-to-left layouts.
///
/// Assistive technology reads one meter with `label` and `value_text`; everything inside of it
/// is decoration, so put no controls there.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Dial(
    value: Prop<f32>,
    #[prop(default = 0.0)] min: Prop<f32>,
    #[prop(default = 1.0)] max: Prop<f32>,
    #[prop(default)] origin: OptProp<f32>,
    #[prop(default = 64.0)] size_px: Prop<f32>,
    #[prop(default)] thickness_px: OptProp<f32>,
    #[prop(default)] shape: Prop<DialShape>,
    #[prop(default)] scale: Prop<DialScale>,
    #[prop(default)] track: OptProp<DialPaint>,
    #[prop(default)] major_track: OptProp<DialPaint>,
    #[prop(default)] fill: OptProp<DialPaint>,
    #[prop(default)] fill_below: OptProp<DialPaint>,
    #[prop(default)] marker: Prop<DialMarker>,
    #[prop(optional, strip_option)] marker_view: Option<AnyView>,
    #[prop(default = false)] marker_turns: Prop<bool>,
    #[prop(default)] marker_gap_px: OptProp<f32>,
    #[prop(optional, strip_option)] caption: Option<AnyView>,
    /// How a changed value is approached; `None` shows it at once (it already moves on its own).
    #[prop(default = Some(SpringSpec::gentle()))]
    spring: Option<SpringSpec>,
    #[prop(default)] label: OptTextProp,
    #[prop(default)] value_text: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(optional, strip_option)] children: Option<AnyView>,
) -> impl View {
    let (value, min, max, origin) = (
        value.into_copy(),
        min.into_copy(),
        max.into_copy(),
        origin.into_copy(),
    );
    let (size_px, thickness_px) = (size_px.into_copy(), thickness_px.into_copy());
    let (shape, scale) = (shape.into_copy(), scale.into_copy());
    let (track, major_track, fill, fill_below) = (
        track.into_copy(),
        major_track.into_copy(),
        fill.into_copy(),
        fill_below.into_copy(),
    );
    let (marker, marker_turns, marker_gap_px) = (
        marker.into_copy(),
        marker_turns.into_copy(),
        marker_gap_px.into_copy(),
    );
    let nv_style = nv_style.into_copy();

    let geometry = Memo::new(move || {
        // Grows with the text in its middle (Dynamic Type).
        let theme = use_theme();
        let scaled =
            |px: f32| theme.scaled_control_px(if px.is_finite() { px.max(0.0) } else { 0.0 });
        let size = scaled(size_px.get());
        let thickness = thickness_px.get().map_or(size * 0.1, scaled);
        DialGeometry {
            size,
            thickness: thickness.clamp(0.0, size * 0.5),
            shape: shape.get(),
            scale: scale.get(),
        }
    });
    // Range as assistive technology may read it: finite, in order, with the value inside.
    let range = Memo::new(move || {
        let (min, max) = (min.get(), max.get());
        if !(min.is_finite() && max.is_finite() && min < max) {
            return (0.0, 1.0, 0.0);
        }
        let value = value.get();
        (
            min,
            max,
            if value.is_finite() {
                value.clamp(min, max)
            } else {
                min
            },
        )
    });
    let approach = move |to: f32| match spring {
        Some(spec) => with_spring(to, spec),
        None => with_timing(to, 0, EasingCurve::Linear),
    };
    let glide = move |target: Memo<f32>| {
        let shown = use_animated_signal(untrack(|| target.get()), move || approach(target.get()));
        // A bouncy spring overshoots; the scale has no room past its ends.
        move || shown.get().clamp(0.0, 1.0)
    };
    let at = glide(Memo::new(move || {
        let (min, max, value) = range.get();
        Gauge::normalize(value, min, max)
    }));
    let origin_at = glide(Memo::new(move || {
        let (min, max, _) = range.get();
        origin.get().map_or(0.0, |o| Gauge::normalize(o, min, max))
    }));

    let high_contrast =
        Memo::new(move || use_theme().is_high_contrast() || use_trait::<HighContrast>());
    let track_paint = Memo::new(move || {
        track
            .get()
            .unwrap_or_else(|| use_theme().border.default.into())
    });
    let major_track_paint = Memo::new(move || {
        major_track
            .get()
            .unwrap_or_else(|| use_theme().text.primary.into())
    });
    let fill_paint = Memo::new(move || {
        let below = if at() < origin_at() {
            fill_below.get()
        } else {
            None
        };
        below
            .or_else(|| fill.get())
            .unwrap_or_else(|| crate::components::roles::accent_indicator(&use_theme()).into())
    });
    let has_fill = Memo::new(move || fill_paint.with(|p| *p != DialPaint::None));
    let track_shapes = Memo::new(move || {
        let role = if high_contrast.get() {
            if has_fill.get() {
                DialLayerRole::HighContrastRail
            } else {
                DialLayerRole::HighContrastSolid
            }
        } else {
            DialLayerRole::Normal
        };
        track_paint.with(|p| {
            major_track_paint.with(|mp| geometry.get().track_with_role(p, Some(mp), role))
        })
    });
    let gap = move || {
        let geom = geometry.get();
        let radius = match marker_gap_px.get() {
            Some(px) if px.is_finite() && px > 0.0 => use_theme().scaled_control_px(px),
            Some(_) => 0.0,
            None if marker.get() == DialMarker::Dot => geom.thickness * GAP_RADIUS,
            None => 0.0,
        };
        (radius > 0.0).then(|| DialGap {
            at: at(),
            radius,
            dot_paint: None,
        })
    };
    let picture_leaf =
        move |slot: &'static str, build: Box<dyn Fn() -> (SvgPicture, Option<Rgba>)>| {
            LeafNode::new()
                .data_slot(slot)
                .aria(AriaProps::new().hidden(true))
                .with(table_value::<SvgValue, _>(Prop::Derived(Box::new(
                    move || {
                        let (picture, tint) = build();
                        SvgValue {
                            picture: Some(picture),
                            tint,
                            mirror_directional: false,
                        }
                    },
                ))))
                .style(layer)
        };
    let track_layer = picture_leaf(
        "dial-track",
        Box::new(move || {
            let hc = high_contrast.get();
            let tint = hc.then(|| {
                let theme = use_theme();
                let color: ColorRgba = if track.get().is_none() {
                    theme.border.strong
                } else {
                    track_paint.with(|p| match *p {
                        DialPaint::Solid(c) => c,
                        DialPaint::Gradient(_) => theme.border.strong,
                        DialPaint::None => ColorRgba::TRANSPARENT,
                    })
                };
                color.into()
            });
            (geometry.get().picture(track_shapes.get(), gap()), tint)
        }),
    );
    let value_layer = picture_leaf(
        "dial-value",
        Box::new(move || {
            let geometry = geometry.get();
            let value = at();
            let hc = high_contrast.get();
            let role = if hc {
                DialLayerRole::HighContrastSolid
            } else {
                DialLayerRole::Normal
            };
            fill_paint.with(|fill| {
                let show_dot = marker.get() == DialMarker::Dot;
                let dot = gap().map(|gap| DialGap {
                    dot_paint: show_dot.then(|| {
                        if hc {
                            Paint::CURRENT_COLOR
                        } else {
                            match fill {
                                DialPaint::None => {
                                    track_paint.with(|track| track.color_at(value)).into()
                                }
                                fill => fill.color_at(value).into(),
                            }
                        }
                    }),
                    ..gap
                });
                let tint = hc.then(|| {
                    let theme = use_theme();
                    let color = match *fill {
                        DialPaint::Solid(c) => c,
                        DialPaint::Gradient(_) => {
                            crate::components::roles::accent_indicator(&theme)
                        }
                        DialPaint::None => theme.text.primary,
                    };
                    color.into()
                });
                (
                    geometry.picture(geometry.fill_with_role(fill, origin_at(), value, role), dot),
                    tint,
                )
            })
        }),
    );
    let rider = marker_view.map(|view| {
        Node::new()
            .data_slot("dial-marker")
            .aria(AriaProps::new().hidden(true))
            .style(move || {
                let geometry = geometry.get();
                let arc = geometry.arc();
                let (value, half) = (at(), geometry.size * 0.5);
                let (x, y) = arc.point_at(value, 0.0);
                let heading = if arc.sweep_rad < 0.0 { 180.0 } else { 0.0 };
                let turn = if marker_turns.get() {
                    arc.angle_at(value).to_degrees() + 180.0 + heading
                } else {
                    0.0
                };
                layer()
                    .flex_col()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::Center)
                    .transform(Transform2D::translate(x - half, y - half).with_rotate(turn))
            })
            .child(view)
    });
    let bottom = caption.map(|view| {
        Node::new()
            .data_slot("dial-caption")
            .aria(AriaProps::new().hidden(true))
            .style(move || {
                layer()
                    .flex_col()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::FlexEnd)
            })
            .child(view)
    });
    let middle = children.map(|view| {
        Node::new()
            .data_slot("dial-center")
            .aria(AriaProps::new().hidden(true))
            .style(move || {
                layer()
                    .flex_col()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::Center)
            })
            .child(view)
    });

    Node::new()
        .test_id(test_id)
        .data_slot("dial")
        .aria(
            AriaProps::new()
                .role(AriaRole::Meter)
                .label(label)
                .value_text(value_text)
                .value_min(move || Some(range.get().0))
                .value_max(move || Some(range.get().1))
                .value_now(move || Some(range.get().2)),
        )
        .style(move || {
            let size = geometry.get().size;
            TypedStyle::new()
                .position_relative()
                .width_px(size)
                .min_height_px(size)
                .flex_shrink(0.0)
                .merge_opt(nv_style.get().as_ref())
        })
        .with(with)
        .child((track_layer, value_layer, middle, bottom, rider))
}
