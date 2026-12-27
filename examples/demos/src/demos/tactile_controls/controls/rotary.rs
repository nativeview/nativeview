//! Rotary tactile hardware controls (`KnurledKnob` and `ThermostatDial`) composing the headless
//! `nativeview_primitives::widgets::rotary_dial::Root` primitive with 3D knurled aluminum and
//! titanium OLED shaders.

use std::borrow::Cow;
use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify};
use nativeview_haptics::{HapticTrigger, ImpactStyle, PressHaptic, haptic_modifier, press_haptic_modifier};
use nativeview_motion::SpringSpec;
use nativeview_motion::content::{ContentTransition, TransitionText};
use nativeview_primitives::widgets::rotary_dial::{
    AngularDragPhase, AngularDragSample, Root as RotaryDialRoot, RotaryDialMapping,
    use_rotary_dial,
};
use nativeview_reactive::{Callback, LocalSignal, Memo, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::tables::{Overflow, UserSelect};
use nativeview_view::{AnyView, AriaProps, ModifierList, Node, OptTextProp, Prop, View, component};

use super::super::shaders::{
    KnurledKnobParams, TACTILE_KNOB_START_ANGLE_RAD, TACTILE_KNOB_SWEEP_ANGLE_RAD,
    ThermostatDialParams,
};
use super::super::stage::{
    TactileInteraction, fire_impact_haptic, fire_selection_haptic, format_range_value_text,
    tactile_shader_layer, use_tactile_stage, with_tactile_focus_ring,
};

/// Default number of radial tick detents across the 270° sweep of [`KnurledKnob`] (31 ticks = 30
/// intervals).
const KNOB_DETENTS: u32 = 30;
/// Default number of 1 °C detents across the `10..=32 °C` sweep of [`ThermostatDial`].
const THERMOSTAT_DETENTS: u32 = 22;
/// Angular overscroll threshold (radians) past which a boundary impact haptic triggers.
const BOUNDARY_OVERSCROLL_RAD: f32 = 0.025;

/// Exact analytical projection of the recessed OLED glass center `(0, 0, z_oled)` in
/// `thermostat_dial.wesl` through `studio_camera(p, tilt, h_dial * 0.45, 1.10)`.
///
/// Returns `(translate_y_px, scale_x, scale_y)` so the overlaid [`TransitionText`] digits stay
/// optically laminated inside the curved OLED aperture across both flat (`tilt = 0.0`) and 3D
/// (`tilt = 1.0`) camera angles and physical press depression.
#[must_use]
pub(crate) fn thermostat_oled_projection(tilt: f32, press: f32, size_px: f32) -> (f32, f32, f32) {
    if !tilt.is_finite() || !press.is_finite() || !size_px.is_finite() || size_px <= 0.0 {
        return (0.0, 1.0, 1.0);
    }
    let t = tilt.clamp(0.0, 1.25);
    let p = press.clamp(0.0, 1.0);
    let h_dial = 0.225 - p * 0.022;
    let z_oled = h_dial - 0.028;
    let z_center = h_dial * 0.45;
    let dz_rel = z_oled - z_center;

    let pitch = t * 0.59;
    let (sp, cp) = pitch.sin_cos();
    let cam_dist = 5.6_f32;
    let view_scale = 1.10_f32;
    let focal = cam_dist / view_scale;

    let v_fwd = (cam_dist + 0.02 * t * sp - dz_rel * cp).max(0.5);
    let v_up = 0.02 * t * cp + dz_rel * sp;
    let p_y = focal * (v_up / v_fwd);
    let translate_y_px = -p_y * (size_px * 0.5);

    let mag = (cam_dist / v_fwd).clamp(0.92, 1.08);
    let scale_x = mag;
    let scale_y = (mag * cp).clamp(0.65, 1.08);
    (translate_y_px, scale_x, scale_y)
}

#[inline]
fn thermostat_readout_font_px(dim: f32) -> f32 {
    (dim * 0.168).clamp(18.0, 40.0)
}

fn rotary_box_style(size: f32, dragging: bool, focus_accent: ColorRgba) -> TypedStyle {
    let dim = size.max(88.0);
    with_tactile_focus_ring(
        TypedStyle::new()
            .position_relative()
            .width_px(dim)
            .height_px(dim)
            .flex_shrink(0.0)
            .align_items(FlexAlign::Center)
            .justify_content(FlexJustify::Center)
            .radius(dim * 0.5)
            .overflow(Overflow::Visible)
            .user_select(UserSelect::None)
            .cursor(if dragging {
                CursorKind::Grabbing
            } else {
                CursorKind::Grab
            }),
        focus_accent,
    )
}

fn build_rotary_modifiers(
    interaction: TactileInteraction,
    at_boundary: LocalSignal<bool>,
) -> ModifierList {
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
    mods
}

/// Interactive 3D knurled aluminum rotary knob composing `rotary_dial::Root` with
/// [`KnurledKnobParams`].
#[component]
#[allow(clippy::too_many_arguments)]
pub fn KnurledKnob(
    #[prop(default = 72.0)] default_value: f64,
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
    let init_val = untrack(|| {
        RotaryDialMapping {
            min: min_copy.get(),
            max: max_copy.get(),
            step: step_copy.get(),
            ..RotaryDialMapping::default()
        }
        .quantize(default_value)
    });
    let current_val = LocalSignal::new(init_val);
    let at_boundary = LocalSignal::new(false);
    let dragging = LocalSignal::new(false);
    let interaction = TactileInteraction::for_stage(stage);
    let was_overscrolled = Rc::new(Cell::new(false));
    let overscroll_for_cb = Rc::clone(&was_overscrolled);

    let mods = build_rotary_modifiers(interaction, at_boundary);
    let visuals = KnurledKnobVisuals::builder().interaction(interaction).build();

    RotaryDialRoot::builder()
        .default_value(default_value)
        .min(min_copy)
        .max(max_copy)
        .step(step_copy)
        .page_steps(10)
        .start_angle_rad(TACTILE_KNOB_START_ANGLE_RAD)
        .sweep_angle_rad(TACTILE_KNOB_SWEEP_ANGLE_RAD)
        .detent_count(Some(KNOB_DETENTS))
        .rubber_band(true)
        .inertia(true)
        .reduced_motion(move || stage.reduced_motion_override())
        .fallback_size(size_copy)
        .test_id(test_id)
        .accessibility_label(OptTextProp::Derived(Box::new(move || {
            a11y_copy
                .get()
                .or(Some(Cow::Borrowed("Knurled rotary knob")))
        })))
        .value_text(OptTextProp::Derived(Box::new(move || {
            Some(Cow::Owned(format_range_value_text(
                current_val.get(),
                min_copy.get(),
                max_copy.get(),
                step_copy.get(),
            )))
        })))
        .on_value_change(move |v: f64| {
            current_val.set(v);
            if let Some(cb) = on_value_change {
                let _ = cb.try_call(v);
            }
        })
        .on_detent(move |_idx: i32| {
            fire_selection_haptic();
        })
        .on_sample(move |sample: AngularDragSample| {
            dragging.set(sample.phase == AngularDragPhase::Dragging);
            let over = sample.overscroll_rad.abs() > BOUNDARY_OVERSCROLL_RAD;
            at_boundary.set(over);
            if over && !overscroll_for_cb.replace(true) {
                fire_impact_haptic(ImpactStyle::Medium);
            } else if !over {
                overscroll_for_cb.set(false);
            }
        })
        .nv_style(move || {
            Some(rotary_box_style(
                size_copy.get(),
                dragging.get(),
                stage.target_accent(),
            ))
        })
        .with(mods)
        .children(AnyView::new(visuals))
        .build()
}

#[component]
fn KnurledKnobVisuals(interaction: TactileInteraction) -> impl View {
    let stage = use_tactile_stage();
    tactile_shader_layer("tactile-knurled-knob-shader", move || {
        let snap = use_rotary_dial();
        let studio = stage.studio_params(interaction.press_value(), interaction.hover_value());
        KnurledKnobParams {
            studio,
            angle_rad: snap.angle_rad,
            value: snap.clamped_ratio,
            start_angle_rad: TACTILE_KNOB_START_ANGLE_RAD,
            sweep_angle_rad: TACTILE_KNOB_SWEEP_ANGLE_RAD,
            ticks: (KNOB_DETENTS + 1) as f32,
        }
        .into_view()
    })
}

/// Interactive 3D knurled titanium smart thermostat dial composing `rotary_dial::Root`,
/// [`ThermostatDialParams`], and a rolling [`TransitionText`] OLED temperature readout optically
/// aligned with the 3D tilted OLED glass face.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn ThermostatDial(
    #[prop(default = 24.0)] default_value: f64,
    #[prop(default = 10.0)] min: Prop<f64>,
    #[prop(default = 32.0)] max: Prop<f64>,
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
    let init_val = untrack(|| {
        RotaryDialMapping {
            min: min_copy.get(),
            max: max_copy.get(),
            step: step_copy.get(),
            ..RotaryDialMapping::default()
        }
        .quantize(default_value)
    });
    let current_temp = LocalSignal::new(init_val);
    let at_boundary = LocalSignal::new(false);
    let dragging = LocalSignal::new(false);
    let interaction = TactileInteraction::for_stage(stage);
    let was_overscrolled = Rc::new(Cell::new(false));
    let overscroll_for_cb = Rc::clone(&was_overscrolled);

    let mods = build_rotary_modifiers(interaction, at_boundary);
    let visuals = ThermostatDialVisuals::builder()
        .interaction(interaction)
        .size_px(size_copy)
        .build();

    RotaryDialRoot::builder()
        .default_value(default_value)
        .min(min_copy)
        .max(max_copy)
        .step(step_copy)
        .page_steps(4)
        .start_angle_rad(TACTILE_KNOB_START_ANGLE_RAD)
        .sweep_angle_rad(TACTILE_KNOB_SWEEP_ANGLE_RAD)
        .detent_count(Some(THERMOSTAT_DETENTS))
        .rubber_band(true)
        .inertia(true)
        .reduced_motion(move || stage.reduced_motion_override())
        .fallback_size(size_copy)
        .test_id(test_id)
        .accessibility_label(OptTextProp::Derived(Box::new(move || {
            a11y_copy
                .get()
                .or(Some(Cow::Borrowed("Thermostat temperature dial")))
        })))
        .value_text(OptTextProp::Derived(Box::new(move || {
            Some(Cow::Owned(format!("{}°", current_temp.get().round() as i32)))
        })))
        .on_value_change(move |v: f64| {
            current_temp.set(v);
            if let Some(cb) = on_value_change {
                let _ = cb.try_call(v);
            }
        })
        .on_detent(move |_idx: i32| {
            fire_selection_haptic();
        })
        .on_sample(move |sample: AngularDragSample| {
            dragging.set(sample.phase == AngularDragPhase::Dragging);
            let over = sample.overscroll_rad.abs() > BOUNDARY_OVERSCROLL_RAD;
            at_boundary.set(over);
            if over && !overscroll_for_cb.replace(true) {
                fire_impact_haptic(ImpactStyle::Medium);
            } else if !over {
                overscroll_for_cb.set(false);
            }
        })
        .nv_style(move || {
            Some(rotary_box_style(
                size_copy.get(),
                dragging.get(),
                stage.target_accent(),
            ))
        })
        .with(mods)
        .children(AnyView::new(visuals))
        .build()
}

#[component]
fn ThermostatDialVisuals(interaction: TactileInteraction, size_px: Prop<f32>) -> impl View {
    let stage = use_tactile_stage();
    let size_copy = size_px.into_copy();

    let shader = tactile_shader_layer("tactile-thermostat-dial-shader", move || {
        let snap = use_rotary_dial();
        let studio = stage.studio_params(interaction.press_value(), interaction.hover_value());
        ThermostatDialParams {
            studio,
            angle_rad: snap.angle_rad,
            value: snap.clamped_ratio,
        }
        .into_view()
    });

    let rounded_temp = Memo::new(move || use_rotary_dial().value.round() as i32);

    let oled_readout = Node::new()
        .aria(AriaProps::new().hidden(true))
        .style(move || {
            let dim = size_copy.get().max(88.0);
            let (ty, sx, sy) =
                thermostat_oled_projection(stage.tilt_value(), interaction.press_value(), dim);
            let font_px = thermostat_readout_font_px(dim);
            TypedStyle::row()
                .position_relative()
                .z_index(1)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                // Optical nudge right so the degree glyph doesn't pull the digits off-center.
                .padding_left(font_px * 0.14)
                .translate_y(ty)
                .scale_xy(sx, sy)
                .pointer_events_none()
        })
        .child(
            TransitionText::new(
                move || format!("{}°", rounded_temp.get()),
                ContentTransition::numeric()
                    .spring(SpringSpec::snappy())
                    .stagger_ms(20),
            )
            .test_id("tactile-thermostat-readout")
            .value(move || f64::from(rounded_temp.get()))
            .style(move || {
                let dim = size_copy.get().max(88.0);
                let font_px = thermostat_readout_font_px(dim);
                TypedStyle::new()
                    .font_size(font_px)
                    .font_weight(300)
                    .letter_spacing(-1.0)
                    .tabular_nums()
                    .color(ColorRgba::rgba(248, 250, 252, 245))
                    .pointer_events_none()
            }),
        );

    (shader, oled_readout)
}
