//! Styled, accessible [`RotaryDial`] component composing
//! `nativeview_primitives::rotary_dial::Root` with a vector arc track, active fill sweep, radial
//! detent ticks, center readout, optional needle indicator, and `Surface` / `Glass`
//! (`ChromeMaterial`) thumb and center knob styling.

#[cfg(feature = "svg")]
pub mod paint;
#[cfg(test)]
mod tests;

use std::borrow::Cow;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
#[cfg(feature = "svg")]
use nativeview_primitives::rotary_dial::RotaryDialMapping;
use nativeview_primitives::rotary_dial::{
    AngularDragSample, DEFAULT_DIAL_START_ANGLE_RAD, DEFAULT_DIAL_SWEEP_ANGLE_RAD,
    Root as PrimitiveRotaryDialRoot, use_rotary_dial,
};
use nativeview_reactive::{Callback, LocalSignal, untrack};
use nativeview_store::Rgba;
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::{BoxShadow, CursorKind};
use nativeview_view::{
    AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, Text, View, component,
};

use crate::parts::{FieldText, field_base_id, field_root};
use crate::theme::use_theme;
use nativeview_primitives::slider::SliderRange;

/// Visual material variant for [`RotaryDial`]'s circular thumb and center knob.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RotaryDialVariant {
    /// Standard elevated surface thumb and knob (automatically upgrades to Liquid Glass when
    /// `Theme::prefers_glass_chrome()` is `true` via [`crate::ChromeMaterial`]).
    #[default]
    Surface,
    /// Explicit translucent Liquid Glass (`nv.glass`) thumb and center knob.
    Glass,
}

nativeview_abi::impl_variant_cases!(RotaryDialVariant => Surface, Glass);

/// Accessible, tactile rotary dial / circular slider / inertial spinner.
///
/// Supports both **bounded** rotary dials (`min..=max`, arc sweep, optional detents, and
/// Apple-style rubber-band overscroll) and **unbounded** multi-turn inertial spinners
/// (`unbounded: true`).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn RotaryDial(
    #[prop(default)] value: OptProp<f64>,
    #[prop(default = 0.0)] default_value: f64,
    #[prop(default = 0.0)] min: Prop<f64>,
    #[prop(default = 100.0)] max: Prop<f64>,
    #[prop(default = 1.0)] step: Prop<f64>,
    #[prop(default = 10)] page_steps: Prop<i32>,
    #[prop(default = false)] unbounded: Prop<bool>,
    #[prop(default = 360.0)] value_per_turn: Prop<f64>,
    #[prop(default = DEFAULT_DIAL_START_ANGLE_RAD)] start_angle_rad: Prop<f32>,
    #[prop(default = DEFAULT_DIAL_SWEEP_ANGLE_RAD)] sweep_angle_rad: Prop<f32>,
    #[prop(default)] detent_count: OptProp<u32>,
    #[prop(default = true)] rubber_band: Prop<bool>,
    #[prop(default = true)] inertia: Prop<bool>,
    #[prop(default = 12.0)] min_radius: Prop<f32>,
    #[prop(default = false)] jump_on_press: Prop<bool>,
    #[prop(default)] reduced_motion: OptProp<bool>,
    #[prop(default)] direction: OptProp<LayoutDirection>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default = 168.0)] size_px: Prop<f32>,
    #[prop(default = 10.0)] track_width_px: Prop<f32>,
    #[prop(default)] show_ticks: OptProp<bool>,
    #[prop(default = true)] show_needle: Prop<bool>,
    #[prop(default)] variant: Prop<RotaryDialVariant>,
    #[prop(default)] label: OptTextProp,
    #[prop(default)] subtitle: OptTextProp,
    #[prop(default)] value_text: OptTextProp,
    #[prop(default)] helper_text: OptTextProp,
    #[prop(default)] error: OptTextProp,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<f64>>,
    #[prop(optional, strip_option, into)] on_commit: Option<Callback<f64>>,
    #[prop(optional, strip_option, into)] on_sample: Option<Callback<AngularDragSample>>,
    #[prop(optional, strip_option, into)] on_detent: Option<Callback<i32>>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] aria_describedby: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let min_copy = min.into_copy();
    let max_copy = max.into_copy();
    let step_copy = step.into_copy();
    let unbounded_copy = unbounded.into_copy();
    let vpt_copy = value_per_turn.into_copy();
    let start_copy = start_angle_rad.into_copy();
    let sweep_copy = sweep_angle_rad.into_copy();
    let detents_copy = detent_count.into_copy();
    let disabled_copy = disabled.into_copy();
    let size_copy = size_px.into_copy();
    let track_w_copy = track_width_px.into_copy();
    let show_ticks_copy = show_ticks.into_copy();
    let show_needle_copy = show_needle.into_copy();
    let variant_copy = variant.into_copy();
    let label_copy = label.into_copy();
    let subtitle_copy = subtitle.into_copy();
    let value_text_copy = value_text.into_copy();
    let helper_copy = helper_text.into_copy();
    let error_copy = error.into_copy();
    let id_copy = id.into_copy();
    let aria_desc_copy = aria_describedby.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let tid_copy = test_id.into_copy();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let base_id = field_base_id("nv-rotary-dial", id_copy, tid_copy);
    let field =
        FieldText::new(&base_id, label_copy, a11y_copy).with_messages(helper_copy, error_copy);
    let dial_tid = format!("{base_id}-dial");
    let dial_id = untrack(|| id_copy.get())
        .filter(|s| !s.is_empty())
        .map_or_else(|| format!("{base_id}-dial"), Cow::into_owned);
    let merged_desc = field.described_by(Some(aria_desc_copy), None);

    let last_detent_flash = LocalSignal::new(0u32);
    let detent_cb = Callback::new(move |idx: i32| {
        last_detent_flash.with_mut(|c| *c = c.wrapping_add(1));
        if let Some(cb) = on_detent {
            let _ = cb.try_call(idx);
        }
    });

    let dial_inner = DialVisuals::builder()
        .base_id(base_id.clone())
        .min(min_copy)
        .max(max_copy)
        .step(step_copy)
        .unbounded(unbounded_copy)
        .value_per_turn(vpt_copy)
        .start_angle_rad(start_copy)
        .sweep_angle_rad(sweep_copy)
        .detent_count(detents_copy)
        .size_px(size_copy)
        .track_width_px(track_w_copy)
        .show_ticks(show_ticks_copy)
        .show_needle(show_needle_copy)
        .variant(variant_copy)
        .subtitle(subtitle_copy)
        .value_text(value_text_copy)
        .build();

    let mut root_builder = PrimitiveRotaryDialRoot::builder()
        .value(value)
        .default_value(default_value)
        .min(min_copy)
        .max(max_copy)
        .step(step_copy)
        .page_steps(page_steps)
        .unbounded(unbounded_copy)
        .value_per_turn(vpt_copy)
        .start_angle_rad(start_copy)
        .sweep_angle_rad(sweep_copy)
        .detent_count(detents_copy)
        .rubber_band(rubber_band)
        .inertia(inertia)
        .min_radius(min_radius)
        .jump_on_press(jump_on_press)
        .reduced_motion(reduced_motion)
        .direction(direction)
        .disabled(disabled_copy)
        .fallback_size(size_copy)
        .id(dial_id)
        .test_id(dial_tid)
        .accessibility_label(field.name())
        .aria_labelledby(field.labelled_by())
        .aria_describedby(merged_desc)
        .value_text(OptTextProp::Derived(Box::new(move || {
            value_text_copy.get()
        })))
        .on_detent(detent_cb)
        .nv_style(move || {
            let theme = use_theme();
            let dim = size_copy.get().max(80.0);
            let dis = disabled_copy.get();
            Some(
                TypedStyle::new()
                    .width_px(dim)
                    .min_height_px(dim)
                    .flex_shrink(0.0)
                    .position_relative()
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::Center)
                    .radius(theme.radius.full)
                    .cursor(if dis {
                        CursorKind::NotAllowed
                    } else {
                        CursorKind::Grab
                    })
                    .opacity(if dis { 0.5 } else { 1.0 }),
            )
        })
        .children(AnyView::new(dial_inner));

    if let Some(cb) = on_change {
        root_builder = root_builder.on_value_change(cb);
    }
    if let Some(cb) = on_commit {
        root_builder = root_builder.on_commit(cb);
    }
    if let Some(cb) = on_sample {
        root_builder = root_builder.on_sample(cb);
    }

    let label_view = field.label_view("rotary-dial-label", StyleSpec::default, None);
    let msg_view = field.message_view(
        ["rotary-dial-error", "rotary-dial-helper"],
        StyleSpec::default,
        StyleSpec::default,
    );

    field_root("rotary-dial", move || class_copy.get(), nv_style_copy)
        .test_id(base_id)
        .style(move || {
            TypedStyle::new()
                .flex_col()
                .align_items(FlexAlign::Center)
                .gap(8.0)
                .merge_opt(nv_style_copy.get().as_ref())
        })
        .with(with)
        .child(label_view)
        .child(root_builder.build())
        .child(msg_view)
}

#[component]
#[allow(clippy::too_many_arguments)]
fn DialVisuals(
    base_id: String,
    min: Prop<f64>,
    max: Prop<f64>,
    step: Prop<f64>,
    unbounded: Prop<bool>,
    value_per_turn: Prop<f64>,
    start_angle_rad: Prop<f32>,
    sweep_angle_rad: Prop<f32>,
    detent_count: OptProp<u32>,
    size_px: Prop<f32>,
    track_width_px: Prop<f32>,
    show_ticks: OptProp<bool>,
    show_needle: Prop<bool>,
    variant: Prop<RotaryDialVariant>,
    subtitle: OptTextProp,
    value_text: OptTextProp,
) -> impl View {
    let min_copy = min.into_copy();
    let max_copy = max.into_copy();
    let step_copy = step.into_copy();
    let unbounded_copy = unbounded.into_copy();
    let vpt_copy = value_per_turn.into_copy();
    let start_copy = start_angle_rad.into_copy();
    let sweep_copy = sweep_angle_rad.into_copy();
    let detents_copy = detent_count.into_copy();
    let size_copy = size_px.into_copy();
    let track_w_copy = track_width_px.into_copy();
    let show_ticks_copy = show_ticks.into_copy();
    let show_needle_copy = show_needle.into_copy();
    let variant_copy = variant.into_copy();
    let subtitle_copy = subtitle.into_copy();
    let value_text_copy = value_text.into_copy();

    let is_glass = move || {
        variant_copy.get() == RotaryDialVariant::Glass
            || (variant_copy.get() == RotaryDialVariant::Surface
                && use_theme().prefers_glass_chrome())
    };

    let thumb_tid = format!("{base_id}-thumb");
    let readout_tid = format!("{base_id}-value");

    // Layer 1: Static rail + all ticks (`rotary-dial-track`, independent of value/angle) and
    // dynamic active fill + lit ticks + overscroll + needle (`rotary-dial-fill`) via `nv.svg`.
    #[cfg(feature = "svg")]
    let ring_layer = {
        use nativeview_interop::traits::{HighContrast, use_trait};
        use nativeview_reactive::Memo;
        use nativeview_svg::SvgValue;
        use nativeview_view::{LeafNode, table_value};

        let high_contrast =
            Memo::new(move || use_theme().is_high_contrast() || use_trait::<HighContrast>());
        let rail_picture = Memo::new(move || {
            let theme = use_theme();
            let hc = high_contrast.get();
            let size = size_copy.get().max(80.0);
            let tw = track_w_copy.get().clamp(4.0, size * 0.14);
            let thumb_r = (tw * 1.15).max(11.0);
            let track_r = (size * 0.5 - thumb_r - 3.0).max(18.0);
            let detents = detents_copy.get();
            let ticks = show_ticks_copy.get().unwrap_or(detents.is_some());
            let map = RotaryDialMapping {
                unbounded: unbounded_copy.get(),
                start_angle_rad: start_copy.get(),
                sweep_angle_rad: sweep_copy.get(),
                detent_count: detents,
                ..RotaryDialMapping::default()
            };
            paint::build_dial_rail_picture(&paint::DialRailSpec {
                size,
                track_radius: track_r,
                track_width: tw,
                unbounded: map.unbounded,
                start_angle_rad: map.start_rad(),
                sweep_angle_rad: map.sweep_rad(),
                detent_count: detents,
                show_ticks: ticks,
                high_contrast: hc,
                track_color: theme.border.default,
                tick_color: theme.border.strong,
            })
        });
        let fill_picture = Memo::new(move || {
            let theme = use_theme();
            let hc = high_contrast.get();
            let snap = use_rotary_dial();
            let size = size_copy.get().max(80.0);
            let tw = track_w_copy.get().clamp(4.0, size * 0.14);
            let thumb_r = (tw * 1.15).max(11.0);
            let track_r = (size * 0.5 - thumb_r - 3.0).max(18.0);
            let detents = detents_copy.get();
            let ticks = show_ticks_copy.get().unwrap_or(detents.is_some());
            let map = RotaryDialMapping {
                min: min_copy.get(),
                max: max_copy.get(),
                step: step_copy.get(),
                unbounded: unbounded_copy.get(),
                value_per_turn: vpt_copy.get(),
                start_angle_rad: start_copy.get(),
                sweep_angle_rad: sweep_copy.get(),
                detent_count: detents,
                ..RotaryDialMapping::default()
            };
            paint::build_dial_fill_picture(&paint::DialFillSpec {
                size,
                track_radius: track_r,
                track_width: tw,
                unbounded: map.unbounded,
                start_angle_rad: map.start_rad(),
                sweep_angle_rad: map.sweep_rad(),
                angle_rad: snap.angle_rad,
                velocity_rad_s: snap.velocity_rad_s,
                overscroll_rad: snap.overscroll_rad,
                detent_count: detents,
                show_ticks: ticks,
                show_needle: show_needle_copy.get(),
                high_contrast: hc,
                fill_color: theme.status.accent.solid,
                overscroll_color: theme.status.warning.text,
                active_tick_color: theme.status.accent.text,
                needle_color: if snap.overscroll_rad.abs() > 1e-3 {
                    theme.status.warning.text
                } else {
                    theme.status.accent.text
                },
            })
        });

        let svg_layer = move |slot: &'static str, row_prop: Prop<SvgValue>| {
            LeafNode::new()
                .data_slot(slot)
                .aria(AriaProps::new().hidden(true))
                .with(table_value::<SvgValue, _>(row_prop))
                .style(move || {
                    let dim = size_copy.get().max(80.0);
                    TypedStyle::new()
                        .position_absolute()
                        .inset_left_px(0.0)
                        .inset_top_px(0.0)
                        .width_px(dim)
                        .min_height_px(dim)
                        .pointer_events_none()
                })
        };

        let rail_prop = Prop::Derived(Box::new(move || SvgValue {
            picture: Some(rail_picture.get()),
            tint: high_contrast
                .get()
                .then(|| use_theme().border.strong.into()),
            mirror_directional: false,
        }));
        let fill_prop = Prop::Derived(Box::new(move || {
            let tint = high_contrast.get().then(|| {
                let theme = use_theme();
                let color = if use_rotary_dial().overscroll_rad.abs() > 1e-3 {
                    theme.status.warning.text
                } else {
                    crate::components::roles::accent_indicator(&theme)
                };
                color.into()
            });
            SvgValue {
                picture: Some(fill_picture.get()),
                tint,
                mirror_directional: false,
            }
        }));

        (
            svg_layer("rotary-dial-track", rail_prop),
            svg_layer("rotary-dial-fill", fill_prop),
        )
    };

    #[cfg(not(feature = "svg"))]
    let ring_layer = {
        let _ = (
            start_copy,
            sweep_copy,
            detents_copy,
            show_ticks_copy,
            show_needle_copy,
            vpt_copy,
        );
        Node::new()
            .data_slot("rotary-dial-track")
            .aria(AriaProps::new().hidden(true))
            .style(move || {
                let theme = use_theme();
                let dim = size_copy.get().max(80.0);
                let tw = track_w_copy.get().clamp(4.0, dim * 0.14);
                TypedStyle::new()
                    .position_absolute()
                    .inset_left_px(tw)
                    .inset_top_px(tw)
                    .width_px((dim - tw * 2.0).max(20.0))
                    .min_height_px((dim - tw * 2.0).max(20.0))
                    .radius(theme.radius.full)
                    .border(tw * 0.5, theme.border.default)
                    .pointer_events_none()
            })
    };

    // Layer 2: Centered circular dial cap with value readout & optional subtitle.
    #[cfg_attr(not(feature = "glass"), allow(unused_mut))]
    let mut center_mods = ModifierList::new();
    #[cfg(feature = "glass")]
    center_mods.push(nativeview_glass::glass_modifier(move || {
        is_glass().then(nativeview_glass::GlassSpec::regular)
    }));

    let center_face = Node::new()
        .data_slot("rotary-dial-center")
        .aria(AriaProps::new().hidden(true))
        .with(center_mods)
        .style(move || {
            let theme = use_theme();
            let dim = size_copy.get().max(80.0);
            let cap = (dim * 0.52).max(48.0);
            let glass = is_glass();
            TypedStyle::new()
                .min_width_px(cap)
                .min_height_px(cap)
                .flex_col()
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .gap(2.0)
                .radius(theme.radius.full)
                .bg(if glass {
                    ColorRgba::TRANSPARENT
                } else {
                    theme.surface.base
                })
                .border(
                    1.0,
                    if glass {
                        theme.border.subtle
                    } else {
                        theme.border.default
                    },
                )
                .pointer_events_none()
        })
        .child(
            Text(move || {
                if let Some(custom) = value_text_copy.get() {
                    return custom.into_owned();
                }
                let snap = use_rotary_dial();
                if unbounded_copy.get() {
                    format!("{:.0}°", snap.angle_rad.to_degrees())
                } else {
                    SliderRange::new(min_copy.get(), max_copy.get(), step_copy.get())
                        .format(snap.value)
                }
            })
            .test_id(readout_tid)
            .data_slot("rotary-dial-value")
            .style(move || {
                let theme = use_theme();
                TypedStyle::new()
                    .font_size(theme.typography.heading.size.min(20.0))
                    .font_weight(700)
                    .color(theme.text.primary)
                    .pointer_events_none()
            }),
        )
        .child(
            Text(move || subtitle_copy.get().map(Cow::into_owned).unwrap_or_default()).style(
                move || {
                    let theme = use_theme();
                    TypedStyle::new()
                        .font_size(theme.typography.caption.size)
                        .color(theme.text.tertiary)
                        .pointer_events_none()
                },
            ),
        );

    // Layer 3: Tactile circular thumb orbiting along the arc track.
    #[cfg_attr(not(feature = "glass"), allow(unused_mut))]
    let mut thumb_mods = ModifierList::new();
    #[cfg(feature = "glass")]
    thumb_mods.push(nativeview_glass::glass_modifier(move || {
        is_glass().then(|| nativeview_glass::GlassSpec::regular().interactive(true))
    }));

    let thumb = Node::new()
        .test_id(thumb_tid)
        .data_slot("rotary-dial-thumb")
        .aria(AriaProps::new().hidden(true))
        .with(thumb_mods)
        .style(move || {
            let theme = use_theme();
            let snap = use_rotary_dial();
            let dim = size_copy.get().max(80.0);
            let tw = track_w_copy.get().clamp(4.0, dim * 0.14);
            let base_thumb = (tw * 2.2).max(20.0);
            let thumb_d = if snap.dragging {
                base_thumb + 3.0
            } else {
                base_thumb
            };
            let track_r = (dim * 0.5 - (tw * 1.15).max(11.0) - 3.0).max(18.0);
            let (s, c) = snap.angle_rad.sin_cos();
            let left = dim * 0.5 + track_r * c - thumb_d * 0.5;
            let top = dim * 0.5 + track_r * s - thumb_d * 0.5;
            let glass = is_glass();
            let accent = if snap.overscroll_rad.abs() > 1e-3 {
                theme.status.warning.text
            } else {
                theme.status.accent.text
            };
            let mut style = TypedStyle::new()
                .position_absolute()
                .inset_left_px(left)
                .inset_top_px(top)
                .width_px(thumb_d)
                .min_height_px(thumb_d)
                .radius(theme.radius.full)
                .bg(if glass {
                    ColorRgba::TRANSPARENT
                } else {
                    theme.surface.base
                })
                .border(2.5, accent)
                .box_shadows([BoxShadow::new(0.0, 2.0, 6.0, Rgba::new(0, 0, 0, 44))])
                .pointer_events_none();
            if snap.dragging {
                style = style.outline(2.0, accent);
            }
            style
        });

    (ring_layer, center_face, thumb)
}
