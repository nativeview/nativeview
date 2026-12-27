//! Studio console vertical [`MixerFader`] composing `nativeview_primitives::widgets::slider::Root`
//! with [`MixerFaderParams`].

use std::borrow::Cow;
use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{FlexAlign, FlexJustify};
use nativeview_haptics::{
    HapticTrigger, ImpactStyle, PressHaptic, haptic_modifier, press_haptic_modifier,
};
use nativeview_motion::value::{use_animated_signal, with_spring, with_timing};
use nativeview_motion::{EasingCurve, SpringSpec};
use nativeview_primitives::Orientation;
use nativeview_primitives::widgets::slider::{Root as SliderRoot, SliderRange, use_slider};
use nativeview_reactive::{Callback, LocalSignal, untrack};
use nativeview_shader::NodeShaderExt;
use nativeview_style::TypedStyle;
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::tables::{Overflow, UserSelect};
use nativeview_view::{AnyView, AriaProps, Node, OptTextProp, Prop, View, component};

use super::super::shaders::MixerFaderParams;
use super::super::stage::{
    TactileInteraction, fire_impact_haptic, fire_selection_haptic, format_range_value_text,
    use_tactile_stage, with_tactile_focus_ring,
};

/// Exact projected vertical cap travel fraction of `size_px` (`cap_y ∈ [-0.52, 0.52]` at the
/// pressed saddle finger plane `z = 0.188` through `studio_camera(..., z_center = 0.08, view_scale = 1.12)`),
/// giving 1:1 vertical finger tracking with zero lag.
const FADER_TRACK_HEIGHT_RATIO: f32 = 0.4734;
/// Interactive hit-box width fraction covering the dual tick ladder and aluminum saddle cap.
const FADER_TRACK_WIDTH_RATIO: f32 = 0.68;
/// Detent count for studio fader haptic ticks (every 5% across 0..=100).
const FADER_DETENTS: u32 = 20;

/// Interactive vertical studio mixer fader composing `slider::Root` (`Orientation::Vertical`) with
/// [`MixerFaderParams`].
#[component]
#[allow(clippy::too_many_arguments)]
pub fn MixerFader(
    #[prop(default = 78.0)] default_value: f64,
    #[prop(default = 0.0)] min: Prop<f64>,
    #[prop(default = 100.0)] max: Prop<f64>,
    #[prop(default = 1.0)] step: Prop<f64>,
    #[prop(default = 210.0)] size_px: Prop<f32>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(optional, strip_option, into)] on_value_change: Option<Callback<f64>>,
) -> impl View {
    let stage = use_tactile_stage();
    let min_copy = min.into_copy();
    let max_copy = max.into_copy();
    let step_copy = step.into_copy();
    let size_copy = size_px.into_copy();
    let a11y_copy = accessibility_label.into_copy();

    let (init_val, init_ratio, init_at_boundary) = untrack(|| {
        let range = SliderRange::new(min_copy.get(), max_copy.get(), step_copy.get());
        let val = range.quantize(default_value);
        let ratio = range.ratio(val);
        let at_edge = val <= range.min() + 1e-6 || val >= range.max() - 1e-6;
        (val, ratio, at_edge)
    });

    let current_val = LocalSignal::new(init_val);
    let at_boundary = LocalSignal::new(init_at_boundary);
    let prev_val = Rc::new(Cell::new(init_val));
    let prev_for_cb = Rc::clone(&prev_val);
    let interaction = TactileInteraction::for_stage(stage);

    let mut mods = interaction.pointer_modifiers();
    mods.push(haptic_modifier(
        HapticTrigger::PressDown,
        PressHaptic::Impact(ImpactStyle::Light),
    ));
    mods.push(press_haptic_modifier(move || {
        if at_boundary.get() {
            PressHaptic::Impact(ImpactStyle::Medium)
        } else {
            PressHaptic::Selection
        }
    }));

    let visuals = MixerFaderVisuals::builder()
        .interaction(interaction)
        .size_px(size_copy)
        .initial_ratio(init_ratio)
        .build();

    let slider = SliderRoot::builder()
        .orientation(Orientation::Vertical)
        .default_value(default_value)
        .min(min_copy)
        .max(max_copy)
        .step(step_copy)
        .page_steps(10)
        .detent_count(Some(FADER_DETENTS))
        .fallback_length(move || size_copy.get().max(88.0) * FADER_TRACK_HEIGHT_RATIO)
        .test_id(test_id)
        .accessibility_label(OptTextProp::Derived(Box::new(move || {
            a11y_copy.get().or(Some(Cow::Borrowed("Studio mixer fader")))
        })))
        .value_text(OptTextProp::Derived(Box::new(move || {
            Some(Cow::Owned(format_range_value_text(
                current_val.get(),
                min_copy.get(),
                max_copy.get(),
                step_copy.get(),
            )))
        })))
        .on_detent(move |_idx: i32| {
            fire_selection_haptic();
        })
        .on_value_change(move |v: f64| {
            let (lo, hi) = untrack(|| {
                let r = SliderRange::new(min_copy.get(), max_copy.get(), step_copy.get());
                (r.min(), r.max())
            });
            let prev = prev_for_cb.replace(v);
            let hit_lo = prev > lo + 1e-6 && v <= lo + 1e-6;
            let hit_hi = prev < hi - 1e-6 && v >= hi - 1e-6;
            let on_edge = v <= lo + 1e-6 || v >= hi - 1e-6;
            at_boundary.set(on_edge);
            if hit_lo || hit_hi {
                fire_impact_haptic(ImpactStyle::Medium);
            }
            current_val.set(v);
            if let Some(cb) = on_value_change {
                let _ = cb.try_call(v);
            }
        })
        .nv_style(move || {
            let dim = size_copy.get().max(88.0);
            let w = dim * FADER_TRACK_WIDTH_RATIO;
            let h = dim * FADER_TRACK_HEIGHT_RATIO;
            Some(with_tactile_focus_ring(
                TypedStyle::new()
                    .position_relative()
                    .width_px(w)
                    .height_px(h)
                    .hit_outset_y(dim * 0.12)
                    .radius(14.0)
                    .overflow(Overflow::Visible)
                    .user_select(UserSelect::None)
                    .cursor(if interaction.pressed.get() {
                        CursorKind::Grabbing
                    } else {
                        CursorKind::Grab
                    }),
                stage.target_accent(),
            ))
        })
        .with(mods)
        .children(AnyView::new(visuals))
        .build();

    Node::new()
        .style(move || {
            let dim = size_copy.get().max(88.0);
            TypedStyle::row()
                .position_relative()
                .width_px(dim)
                .height_px(dim)
                .flex_shrink(0.0)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                .overflow(Overflow::Visible)
        })
        .child(slider)
}

#[component]
fn MixerFaderVisuals(
    interaction: TactileInteraction,
    size_px: Prop<f32>,
    initial_ratio: f32,
) -> impl View {
    let stage = use_tactile_stage();
    let size_copy = size_px.into_copy();

    // Instant 1:1 tracking while actively dragging or under ReducedMotion; snappy spring settle
    // on press-to-jump or keyboard stepping when motion is enabled.
    let smooth_ratio = use_animated_signal(initial_ratio, move || {
        let snap = use_slider();
        if snap.dragging || stage.reduced_motion() {
            with_timing(snap.ratio, 0, EasingCurve::Linear)
        } else {
            with_spring(snap.ratio, SpringSpec::snappy()).reduced_motion_instant(false)
        }
    });

    Node::new()
        .test_id("tactile-mixer-fader-shader")
        .aria(AriaProps::new().hidden(true))
        .shader(move || {
            let snap = use_slider();
            let value = if snap.dragging || stage.reduced_motion() {
                snap.ratio
            } else {
                smooth_ratio.get()
            };
            let studio = stage.studio_params(interaction.press_value(), interaction.hover_value());
            MixerFaderParams {
                studio,
                value: value.clamp(0.0, 1.0),
            }
            .into_view()
        })
        .style(move || {
            let dim = size_copy.get().max(88.0);
            let pad_x = dim * (1.0 - FADER_TRACK_WIDTH_RATIO) * 0.5;
            let pad_y = dim * (1.0 - FADER_TRACK_HEIGHT_RATIO) * 0.5;
            TypedStyle::new()
                .position_absolute()
                .inset_left_px(-pad_x)
                .inset_top_px(-pad_y)
                .width_px(dim)
                .height_px(dim)
                .overflow(Overflow::Visible)
                .pointer_events_none()
        })
}
