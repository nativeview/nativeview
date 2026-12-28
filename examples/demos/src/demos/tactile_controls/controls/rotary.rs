//! Rotary tactile hardware controls (`KnurledKnob` and `ThermostatDial`) composing the headless
//! `nativeview_primitives::widgets::rotary_dial::Root` primitive with 3D knurled aluminum and
//! titanium OLED shaders driven by zero-rerender `MotionValue` parameter overrides.

use std::borrow::Cow;
use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{ColorRgba, FlexAlign, FlexJustify, NodeId};
use nativeview_haptics::{
    HapticTrigger, ImpactStyle, PressHaptic, haptic_modifier, press_haptic_modifier,
};
use nativeview_motion::content::{ContentTransition, TransitionText};
use nativeview_motion::value::{
    Extrapolation, InterpolateLut, MotionChannel, MotionValue, ScalarMapping, use_derived_scalar,
    use_motion_value,
};
use nativeview_motion::{NodeMotionExt, SpringSpec, motion_param_modifier};
use nativeview_primitives::widgets::rotary_dial::{
    AngularDragPhase, AngularDragSample, Root as RotaryDialRoot, RotaryDialMapping,
    use_rotary_dial,
};
use nativeview_reactive::{Callback, CopyProp, LocalSignal, Memo, create_effect, on_cleanup, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::tables::{Overflow, UserSelect};
use nativeview_view::{
    AnyView, AriaProps, Modifier, ModifierList, MountCx, Node, OptTextProp, Prop, View, component,
};

use super::super::shaders::{
    KnurledKnobParams, TACTILE_KNOB_START_ANGLE_RAD, TACTILE_KNOB_SWEEP_ANGLE_RAD,
    ThermostatDialParams,
};
use super::super::stage::{
    TactileInteraction, TactileStageState, fire_impact_haptic, fire_selection_haptic,
    format_range_value_text, tactile_shader_layer, use_tactile_stage, with_tactile_focus_ring,
};

/// Default number of radial tick detents across the 270° sweep of [`KnurledKnob`] (31 ticks = 30
/// intervals).
const KNOB_DETENTS: u32 = 30;
/// Default number of 1 °C detents across the `10..=32 °C` sweep of [`ThermostatDial`].
const THERMOSTAT_DETENTS: u32 = 22;
/// Angular overscroll threshold (radians) past which a boundary impact haptic triggers.
const BOUNDARY_OVERSCROLL_RAD: f32 = 0.025;
/// 8-stop breakpoints across `tilt ∈ [0.0, 1.25]` for `< 0.04 px` OLED projection LUT accuracy.
const OLED_TILT_STOPS: [f32; 8] = [0.0, 0.18, 0.36, 0.54, 0.72, 0.90, 1.08, 1.25];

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
fn oled_tilt_y_lut(size_px: f32) -> InterpolateLut {
    let mut ys = [0.0_f32; 8];
    for (i, &t) in OLED_TILT_STOPS.iter().enumerate() {
        ys[i] = thermostat_oled_projection(t, 0.0, size_px).0;
    }
    InterpolateLut::new(&OLED_TILT_STOPS, &ys, Extrapolation::Clamp)
}

#[inline]
fn oled_tilt_scale_luts() -> (InterpolateLut, InterpolateLut) {
    let mut sxs = [1.0_f32; 8];
    let mut sys = [1.0_f32; 8];
    for (i, &t) in OLED_TILT_STOPS.iter().enumerate() {
        let (_, sx, sy) = thermostat_oled_projection(t, 0.0, 200.0);
        sxs[i] = sx;
        sys[i] = sy;
    }
    (
        InterpolateLut::new(&OLED_TILT_STOPS, &sxs, Extrapolation::Clamp),
        InterpolateLut::new(&OLED_TILT_STOPS, &sys, Extrapolation::Clamp),
    )
}

/// Binds a size-responsive `TranslateY` LUT derived from `stage.tilt_mv()` so tilting Flat <-> 3D
/// triggers zero `NodeStore` commits while keeping `< 0.04 px` projection accuracy across resizes.
struct OledTiltYModifier {
    tilt_mv: MotionValue<f32>,
    size_px: CopyProp<f32>,
}

impl Modifier for OledTiltYModifier {
    fn apply(self, _cx: &mut MountCx<'_>, node: NodeId) {
        let values = self.tilt_mv.values();
        let init_dim = untrack(|| self.size_px.get().max(88.0));
        let initial_mv = values.derived(
            self.tilt_mv,
            ScalarMapping::Interpolate(oled_tilt_y_lut(init_dim)),
        );
        values.bind(node, MotionChannel::TranslateY, initial_mv);

        let active_mv = Rc::new(Cell::new(initial_mv));
        let last_dim = Cell::new(init_dim);
        let active_for_effect = Rc::clone(&active_mv);
        let size_px = self.size_px;
        let tilt_mv = self.tilt_mv;
        create_effect(move || {
            let dim = size_px.get().max(88.0);
            if (dim - last_dim.get()).abs() <= 0.5 {
                return;
            }
            last_dim.set(dim);
            let next_mv = values.derived(
                tilt_mv,
                ScalarMapping::Interpolate(oled_tilt_y_lut(dim)),
            );
            values.bind(node, MotionChannel::TranslateY, next_mv);
            let prev = active_for_effect.replace(next_mv);
            prev.dispose();
        });
        on_cleanup(move || {
            active_mv.get().dispose();
        });
    }
}

#[inline]
fn oled_press_y_scale(tilted: bool, size_px: f32) -> f32 {
    if !tilted {
        return 0.0;
    }
    thermostat_oled_projection(1.0, 1.0, size_px).0
        - thermostat_oled_projection(1.0, 0.0, size_px).0
}

/// Binds a tilt- and size-responsive press `TranslateY` derived from `press_mv`: strictly `0.0 px`
/// in top-down Flat mode (`tilt == 0`) and analytically matched to the 3D OLED depression in 3D.
struct OledPressYModifier {
    stage: TactileStageState,
    press_mv: MotionValue<f32>,
    size_px: CopyProp<f32>,
}

impl Modifier for OledPressYModifier {
    fn apply(self, _cx: &mut MountCx<'_>, node: NodeId) {
        let values = self.press_mv.values();
        let (init_tilted, init_dim) =
            untrack(|| (self.stage.is_tilted(), self.size_px.get().max(88.0)));
        let init_scale = oled_press_y_scale(init_tilted, init_dim);
        let initial_mv = values.derived(
            self.press_mv,
            ScalarMapping::Affine {
                scale: init_scale,
                offset: 0.0,
            },
        );
        values.bind(node, MotionChannel::TranslateY, initial_mv);

        let active_mv = Rc::new(Cell::new(initial_mv));
        let last_scale = Cell::new(init_scale);
        let active_for_effect = Rc::clone(&active_mv);
        let stage = self.stage;
        let press_mv = self.press_mv;
        let size_px = self.size_px;
        create_effect(move || {
            let scale = oled_press_y_scale(stage.is_tilted(), size_px.get().max(88.0));
            if (scale - last_scale.get()).abs() <= 1e-4 {
                return;
            }
            last_scale.set(scale);
            let next_mv = values.derived(
                press_mv,
                ScalarMapping::Affine { scale, offset: 0.0 },
            );
            values.bind(node, MotionChannel::TranslateY, next_mv);
            active_for_effect.replace(next_mv).dispose();
        });
        on_cleanup(move || {
            active_mv.get().dispose();
        });
    }
}

#[inline]
fn thermostat_readout_font_px(dim: f32) -> f32 {
    (dim * 0.168).clamp(18.0, 40.0)
}

#[inline]
fn clamped_rotary_ratio(angle_rad: f32) -> f32 {
    let raw = (angle_rad - TACTILE_KNOB_START_ANGLE_RAD) / TACTILE_KNOB_SWEEP_ANGLE_RAD;
    if raw.is_finite() {
        raw.clamp(0.0, 1.0)
    } else {
        0.0
    }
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

#[allow(clippy::too_many_arguments)]
fn build_tactile_rotary_control(
    default_value: f64,
    min: Prop<f64>,
    max: Prop<f64>,
    step: Prop<f64>,
    size_px: Prop<f32>,
    page_steps: i32,
    detent_count: u32,
    default_a11y_label: &'static str,
    test_id: OptTextProp,
    accessibility_label: OptTextProp,
    on_value_change: Option<Callback<f64>>,
    format_value: impl Fn(f64, f64, f64, f64) -> String + 'static,
    build_visuals: impl FnOnce(
        TactileInteraction,
        MotionValue<f32>,
        MotionValue<f32>,
        CopyProp<f32>,
    ) -> AnyView,
) -> impl View {
    let stage = use_tactile_stage();
    let min_copy = min.into_copy();
    let max_copy = max.into_copy();
    let step_copy = step.into_copy();
    let size_copy = size_px.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let (init_val, init_angle, init_ratio) = untrack(|| {
        let map = RotaryDialMapping {
            min: min_copy.get(),
            max: max_copy.get(),
            step: step_copy.get(),
            start_angle_rad: TACTILE_KNOB_START_ANGLE_RAD,
            sweep_angle_rad: TACTILE_KNOB_SWEEP_ANGLE_RAD,
            ..RotaryDialMapping::default()
        };
        let val = map.quantize(default_value);
        let angle = map.angle_for_value(val);
        (val, angle, clamped_rotary_ratio(angle))
    });
    let current_val = LocalSignal::new(init_val);
    let at_boundary = LocalSignal::new(false);
    let dragging = LocalSignal::new(false);
    let angle_mv = use_motion_value(init_angle);
    let value_mv = use_motion_value(init_ratio);
    let interaction = TactileInteraction::for_stage(stage);
    let was_overscrolled = Rc::new(Cell::new(false));
    let overscroll_for_cb = Rc::clone(&was_overscrolled);

    let mods = build_rotary_modifiers(interaction, at_boundary);
    let visuals = build_visuals(interaction, angle_mv, value_mv, size_copy);

    RotaryDialRoot::builder()
        .default_value(default_value)
        .min(min_copy)
        .max(max_copy)
        .step(step_copy)
        .page_steps(page_steps)
        .start_angle_rad(TACTILE_KNOB_START_ANGLE_RAD)
        .sweep_angle_rad(TACTILE_KNOB_SWEEP_ANGLE_RAD)
        .detent_count(Some(detent_count))
        .rubber_band(true)
        .inertia(true)
        .reduced_motion(move || stage.reduced_motion_override())
        .fallback_size(size_copy)
        .test_id(test_id)
        .accessibility_label(OptTextProp::Derived(Box::new(move || {
            a11y_copy.get().or(Some(Cow::Borrowed(default_a11y_label)))
        })))
        .value_text(OptTextProp::Derived(Box::new(move || {
            Some(Cow::Owned(format_value(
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
            angle_mv.set(sample.angle_rad);
            value_mv.set(clamped_rotary_ratio(sample.angle_rad));
            dragging.set_if_changed(sample.phase == AngularDragPhase::Dragging);
            let over = sample.overscroll_rad.abs() > BOUNDARY_OVERSCROLL_RAD;
            at_boundary.set_if_changed(over);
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
        .children(visuals)
        .build()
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
    build_tactile_rotary_control(
        default_value,
        min,
        max,
        step,
        size_px,
        10,
        KNOB_DETENTS,
        "Knurled rotary knob",
        test_id,
        accessibility_label,
        on_value_change,
        format_range_value_text,
        |interaction, angle_mv, value_mv, _| {
            AnyView::new(
                KnurledKnobVisuals::builder()
                    .interaction(interaction)
                    .angle_mv(angle_mv)
                    .value_mv(value_mv)
                    .build(),
            )
        },
    )
}

#[component]
fn KnurledKnobVisuals(
    interaction: TactileInteraction,
    angle_mv: MotionValue<f32>,
    value_mv: MotionValue<f32>,
) -> impl View {
    let stage = use_tactile_stage();
    tactile_shader_layer(
        "tactile-knurled-knob-shader",
        stage,
        interaction,
        [
            motion_param_modifier("uAngle", angle_mv),
            motion_param_modifier("uValue", value_mv),
        ],
        move || {
            let light_dir = stage.light_dir();
            let studio = stage.studio_params_with_light(
                light_dir,
                interaction.press_value(),
                interaction.hover_value(),
            );
            KnurledKnobParams {
                studio,
                angle_rad: angle_mv.get(),
                value: value_mv.get(),
                start_angle_rad: TACTILE_KNOB_START_ANGLE_RAD,
                sweep_angle_rad: TACTILE_KNOB_SWEEP_ANGLE_RAD,
                ticks: (KNOB_DETENTS + 1) as f32,
            }
            .into_view()
        },
    )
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
    build_tactile_rotary_control(
        default_value,
        min,
        max,
        step,
        size_px,
        4,
        THERMOSTAT_DETENTS,
        "Thermostat temperature dial",
        test_id,
        accessibility_label,
        on_value_change,
        |v, _, _, _| format!("{}°", v.round() as i32),
        |interaction, angle_mv, value_mv, size_copy| {
            AnyView::new(
                ThermostatDialVisuals::builder()
                    .interaction(interaction)
                    .angle_mv(angle_mv)
                    .value_mv(value_mv)
                    .size_px(size_copy)
                    .build(),
            )
        },
    )
}

#[component]
fn ThermostatDialVisuals(
    interaction: TactileInteraction,
    angle_mv: MotionValue<f32>,
    value_mv: MotionValue<f32>,
    size_px: Prop<f32>,
) -> impl View {
    let stage = use_tactile_stage();
    let size_copy = size_px.into_copy();

    let shader = tactile_shader_layer(
        "tactile-thermostat-dial-shader",
        stage,
        interaction,
        [
            motion_param_modifier("uAngle", angle_mv),
            motion_param_modifier("uValue", value_mv),
        ],
        move || {
            let light_dir = stage.light_dir();
            let studio = stage.studio_params_with_light(
                light_dir,
                interaction.press_value(),
                interaction.hover_value(),
            );
            ThermostatDialParams {
                studio,
                angle_rad: angle_mv.get(),
                value: value_mv.get(),
            }
            .into_view()
        },
    );

    let rounded_temp = Memo::new(move || use_rotary_dial().value.round() as i32);

    let (sx_lut, sy_lut) = oled_tilt_scale_luts();
    let tilt_sx_mv = use_derived_scalar(stage.tilt_mv(), ScalarMapping::Interpolate(sx_lut));
    let tilt_sy_mv = use_derived_scalar(stage.tilt_mv(), ScalarMapping::Interpolate(sy_lut));
    let press_scale_mv = use_derived_scalar(
        interaction.press_mv(),
        ScalarMapping::Affine {
            scale: -0.004,
            offset: 1.0,
        },
    );

    let oled_readout = Node::new()
        .test_id("tactile-thermostat-oled-layer")
        .aria(AriaProps::new().hidden(true))
        .style(move || {
            let dim = size_copy.get().max(88.0);
            let font_px = thermostat_readout_font_px(dim);
            TypedStyle::row()
                .position_relative()
                .z_index(1)
                .align_items(FlexAlign::Center)
                .justify_content(FlexJustify::Center)
                // Optical nudge right so the degree glyph doesn't pull the digits off-center.
                .padding_left(font_px * 0.14)
                .pointer_events_none()
        })
        .with(OledTiltYModifier {
            tilt_mv: stage.tilt_mv(),
            size_px: size_copy,
        })
        .motion_scale_x(tilt_sx_mv)
        .motion_scale_y(tilt_sy_mv)
        .child(
            Node::new()
                .style(
                    TypedStyle::row()
                        .align_items(FlexAlign::Center)
                        .justify_content(FlexJustify::Center)
                        .pointer_events_none(),
                )
                .with(OledPressYModifier {
                    stage,
                    press_mv: interaction.press_mv(),
                    size_px: size_copy,
                })
                .motion_scale(press_scale_mv)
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
                ),
        );

    (shader, oled_readout)
}
