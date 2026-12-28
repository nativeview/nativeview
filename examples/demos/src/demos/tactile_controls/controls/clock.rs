//! Procedural brushed-steel [`AnalogClock`] with `wasm32`-safe 120 Hz zero-rerender motion
//! sweep, 1 Hz stepped ticks under `ReducedMotion`, and interactive bezel time scrubbing.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::f32::consts::TAU;
use std::rc::Rc;

use nativeview_abi::{FlexAlign, FlexJustify, InteractionEvent, NodeId, xxh64};
use nativeview_gestures::view::{AngularDragHandle, AngularDragModifier};
use nativeview_gestures::{AngularBounds, AngularDetents, AngularDragConfig, AngularDragPhase};
use nativeview_haptics::{HapticTrigger, ImpactStyle, PressHaptic, haptic_modifier};
use nativeview_motion::EasingCurve;
use nativeview_motion::value::{
    MotionValue, Repeat, ScalarMapping, use_derived_scalar, use_motion_value, with_repeat,
    with_timing,
};
use nativeview_reactive::{LocalSignal, create_effect, on_cleanup, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::tables::{AriaRole, Interaction, Overflow, TouchAction, UserSelect};
use nativeview_view::{
    AriaProps, Modifier, MountCx, Node, OptTextProp, Prop, View, component, table_fn,
};

use super::super::shaders::AnalogClockParams;
use super::super::stage::{
    TactileInteraction, TactileStageState, fire_selection_haptic, tactile_shader_layer,
    use_tactile_stage, with_tactile_focus_ring,
};

/// Default watchmaker product-photography starting time (`10:09:30`).
pub const INITIAL_CLOCK_SECONDS: f32 = 10.0 * 3600.0 + 9.0 * 60.0 + 30.0;
/// Full 12-hour analog dial period in seconds (`43_200 s`).
const CLOCK_CYCLE_SECONDS: f32 = 43_200.0;
/// Full 12-hour analog dial period in milliseconds (`43_200_000 ms`, fits safely in `u32`).
const CLOCK_CYCLE_MS: u32 = 43_200_000;
/// One full 360° bezel scrub advances the minute hand by one hour (`3600 s`).
const SECONDS_PER_TURN: f32 = 3600.0;
/// 12 detents per bezel turn = 5-minute haptic ticks while scrubbing time.
const SCRUB_DETENTS_PER_TURN: u32 = 12;

const KEY_U_HOURS: u64 = xxh64(b"uHours", 0);
const KEY_U_MINUTES: u64 = xxh64(b"uMinutes", 0);
const KEY_U_SECONDS: u64 = xxh64(b"uSeconds", 0);

/// Decomposes total elapsed seconds into continuous analog hand positions `(hours, minutes,
/// seconds)` in `[0, 12)`, `[0, 60)`, and `[0, 60)`.
///
/// When `stepped_seconds` is `true` (e.g. under `ReducedMotion`), seconds quantize to whole 1 Hz
/// ticks while preserving exact watchmaker hand coupling.
#[inline]
#[must_use]
pub(crate) fn decompose_clock_hands(total_seconds: f32, stepped_seconds: bool) -> (f32, f32, f32) {
    let raw = if total_seconds.is_finite() {
        total_seconds.rem_euclid(CLOCK_CYCLE_SECONDS)
    } else {
        INITIAL_CLOCK_SECONDS
    };
    let effective = if stepped_seconds { raw.floor() } else { raw };
    let seconds = effective.rem_euclid(60.0);
    let minutes = (effective / 60.0).rem_euclid(60.0);
    let hours = (effective / 3600.0).rem_euclid(12.0);
    (hours, minutes, seconds)
}

fn clock_hours_smooth(total: f32) -> f32 {
    decompose_clock_hands(total, false).0
}

fn clock_minutes_smooth(total: f32) -> f32 {
    decompose_clock_hands(total, false).1
}

fn clock_seconds_smooth(total: f32) -> f32 {
    decompose_clock_hands(total, false).2
}

fn clock_hours_stepped(total: f32) -> f32 {
    decompose_clock_hands(total, true).0
}

fn clock_minutes_stepped(total: f32) -> f32 {
    decompose_clock_hands(total, true).1
}

fn clock_seconds_stepped(total: f32) -> f32 {
    decompose_clock_hands(total, true).2
}

/// Formats a live 12-hour clock reading (`"10:09:30"`) for `aria-valuetext`.
#[must_use]
pub(crate) fn format_clock_time(total_seconds: f32) -> String {
    let raw = if total_seconds.is_finite() {
        total_seconds.rem_euclid(CLOCK_CYCLE_SECONDS)
    } else {
        INITIAL_CLOCK_SECONDS
    };
    let whole = raw.floor() as u32;
    let sec = whole % 60;
    let min = (whole / 60) % 60;
    let hr24 = (whole / 3600) % 12;
    let hr12 = if hr24 == 0 { 12 } else { hr24 };
    format!("{hr12}:{min:02}:{sec:02}")
}

fn clock_scrub_config(reduced: bool) -> AngularDragConfig {
    AngularDragConfig::new()
        .bounds(AngularBounds::unbounded())
        .detents(Some(AngularDetents::divisions(
            SCRUB_DETENTS_PER_TURN,
            0.0,
            TAU,
        )))
        .inertia(!reduced)
        .reduced_motion(reduced)
}

#[inline]
fn normalize_clock_seconds(raw: f32) -> f32 {
    if raw.is_finite() {
        raw.rem_euclid(CLOCK_CYCLE_SECONDS)
    } else {
        INITIAL_CLOCK_SECONDS
    }
}

/// Binds `(uHours, uMinutes, uSeconds)` param overrides to either the continuous or 1 Hz stepped
/// derived clock hands, switching cleanly without `NodeStore` commits when `ReducedMotion` or
/// bezel scrubbing toggles.
struct ClockHandParamModifier {
    stage: TactileStageState,
    scrubbing: LocalSignal<bool>,
    smooth: [MotionValue<f32>; 3],
    stepped: [MotionValue<f32>; 3],
}

impl Modifier for ClockHandParamModifier {
    fn apply(self, _cx: &mut MountCx<'_>, node: NodeId) {
        let values = self.smooth[0].values();
        let bind_triple = move |triple: [MotionValue<f32>; 3]| {
            let _ = values.bind_param_f32(node, KEY_U_HOURS, triple[0]);
            let _ = values.bind_param_f32(node, KEY_U_MINUTES, triple[1]);
            let _ = values.bind_param_f32(node, KEY_U_SECONDS, triple[2]);
        };

        let init_stepped = untrack(|| self.stage.reduced_motion() && !self.scrubbing.get());
        bind_triple(if init_stepped {
            self.stepped
        } else {
            self.smooth
        });

        let last_stepped = Cell::new(init_stepped);
        let stage = self.stage;
        let scrubbing = self.scrubbing;
        let smooth = self.smooth;
        let stepped = self.stepped;
        create_effect(move || {
            let want_stepped = stage.reduced_motion() && !scrubbing.get();
            if want_stepped != last_stepped.replace(want_stepped) {
                bind_triple(if want_stepped { stepped } else { smooth });
            }
        });

        on_cleanup(move || {
            values.unbind_param_key(node, KEY_U_HOURS);
            values.unbind_param_key(node, KEY_U_MINUTES);
            values.unbind_param_key(node, KEY_U_SECONDS);
        });
    }
}

/// Interactive procedural brushed-steel analog hardware clock driven by zero-rerender
/// `nativeview_motion` `MotionValue`s (100% `wasm32`-safe with zero `SystemTime`/`Instant` calls)
/// and interactive bezel time scrubbing.
#[component]
pub fn AnalogClock(
    #[prop(default = INITIAL_CLOCK_SECONDS)] initial_seconds: f32,
    #[prop(default = 210.0)] size_px: Prop<f32>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
) -> impl View {
    let stage = use_tactile_stage();
    let size_copy = size_px.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let interaction = TactileInteraction::for_stage(stage);
    let scrubbing = LocalSignal::new(false);

    let init_sec = normalize_clock_seconds(initial_seconds);
    let aria_seconds = LocalSignal::new(init_sec.floor() as u32);
    let total_mv = use_motion_value(init_sec);

    let start_clock_ramp = move |from_sec: f32| {
        let base = normalize_clock_seconds(from_sec);
        total_mv.set(base);
        total_mv.animate(
            with_repeat(
                with_timing(
                    base + CLOCK_CYCLE_SECONDS,
                    CLOCK_CYCLE_MS,
                    EasingCurve::Linear,
                ),
                Repeat::Infinite,
                false,
            )
            .reduced_motion_instant(false),
        );
    };
    start_clock_ramp(init_sec);

    let hours_smooth = use_derived_scalar(total_mv, ScalarMapping::Map(clock_hours_smooth));
    let minutes_smooth = use_derived_scalar(total_mv, ScalarMapping::Map(clock_minutes_smooth));
    let seconds_smooth = use_derived_scalar(total_mv, ScalarMapping::Map(clock_seconds_smooth));
    let hours_stepped = use_derived_scalar(total_mv, ScalarMapping::Map(clock_hours_stepped));
    let minutes_stepped = use_derived_scalar(total_mv, ScalarMapping::Map(clock_minutes_stepped));
    let seconds_stepped = use_derived_scalar(total_mv, ScalarMapping::Map(clock_seconds_stepped));

    let handle_slot: Rc<RefCell<Option<AngularDragHandle>>> = Rc::new(RefCell::new(None));
    let handle_mount = Rc::clone(&handle_slot);
    let handle_sync = Rc::clone(&handle_slot);
    let handle_key = Rc::clone(&handle_slot);
    let last_angle_rad = Rc::new(Cell::new(0.0_f32));
    let last_angle_drag = Rc::clone(&last_angle_rad);
    let last_angle_key = Rc::clone(&last_angle_rad);

    create_effect(move || {
        let reduced = stage.reduced_motion();
        let dim = size_copy.get().max(88.0);
        if let Some(h) = handle_sync.borrow().as_ref() {
            h.set_config(clock_scrub_config(reduced));
            h.set_fallback_size(dim, dim);
        }
    });

    let init_reduced = untrack(|| stage.reduced_motion());
    let init_dim = untrack(|| size_copy.get().max(88.0));
    let angular_mod = AngularDragModifier::new(clock_scrub_config(init_reduced), move |sample| {
        let is_drag = sample.phase == AngularDragPhase::Dragging;
        scrubbing.set_if_changed(is_drag);
        let prev_angle = last_angle_drag.replace(sample.angle_rad);
        let delta_sec = ((sample.angle_rad - prev_angle) / TAU) * SECONDS_PER_TURN;
        let next_sec = normalize_clock_seconds(total_mv.get() + delta_sec);
        if sample.phase == AngularDragPhase::Idle {
            start_clock_ramp(next_sec);
        } else {
            total_mv.set(next_sec);
        }
        aria_seconds.set_if_changed(next_sec.floor() as u32);
        if sample.detent_crossed.is_some() {
            fire_selection_haptic();
        }
    })
    .fallback_size(init_dim, init_dim)
    .on_handle(move |h| {
        *handle_mount.borrow_mut() = Some(h);
    });

    let mut mods = interaction.pointer_modifiers();
    mods.push(angular_mod);
    mods.push(haptic_modifier(
        HapticTrigger::PressDown,
        PressHaptic::Impact(ImpactStyle::Light),
    ));
    mods.push(table_fn(|tx, node| {
        tx.edit::<Interaction>(node)
            .focusable(true)
            .tab_index(Some(0))
            .touch_action(TouchAction::NONE);
    }));

    let shader = tactile_shader_layer(
        "tactile-analog-clock-shader",
        stage,
        interaction,
        core::iter::empty(),
        move || {
            let light_dir = stage.light_dir();
            let studio = stage.studio_params_with_light(
                light_dir,
                interaction.press_value(),
                interaction.hover_value(),
            );
            let stepped = untrack(|| stage.reduced_motion() && !scrubbing.get());
            let (hours, minutes, seconds) = decompose_clock_hands(total_mv.get(), stepped);
            AnalogClockParams {
                studio,
                hours,
                minutes,
                seconds,
            }
            .into_view()
        },
    )
    .with(ClockHandParamModifier {
        stage,
        scrubbing,
        smooth: [hours_smooth, minutes_smooth, seconds_smooth],
        stepped: [hours_stepped, minutes_stepped, seconds_stepped],
    });

    Node::new()
        .test_id(test_id)
        .aria(
            AriaProps::new()
                .role(AriaRole::Slider)
                .label(OptTextProp::Derived(Box::new(move || {
                    a11y_copy.get().or(Some(Cow::Borrowed("Analog hardware clock")))
                })))
                .hint("Drag bezel or use arrow keys to adjust clock")
                .value_min(0.0_f32)
                .value_max(CLOCK_CYCLE_SECONDS)
                .value_now(move || Some(aria_seconds.get() as f32))
                .value_text(OptTextProp::Derived(Box::new(move || {
                    Some(Cow::Owned(format_clock_time(aria_seconds.get() as f32)))
                }))),
        )
        .style(move || {
            let dim = size_copy.get().max(88.0);
            with_tactile_focus_ring(
                TypedStyle::row()
                    .position_relative()
                    .width_px(dim)
                    .height_px(dim)
                    .flex_shrink(0.0)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::Center)
                    .radius(dim * 0.5)
                    .overflow(Overflow::Visible)
                    .user_select(UserSelect::None)
                    .cursor(if scrubbing.get() {
                        CursorKind::Grabbing
                    } else {
                        CursorKind::Grab
                    }),
                stage.target_accent(),
            )
        })
        .with(mods)
        .on_focus(move |_| {
            aria_seconds.set_if_changed(
                (normalize_clock_seconds(total_mv.get()).floor() as u32) % 43_200,
            );
        })
        .on_key(InteractionEvent::KeyDown, move |cx| {
            let ev = cx.event();
            if ev.is_composing() || ev.meta() || ev.ctrl() || ev.alt() {
                return;
            }
            let next_sec = match ev.key() {
                "ArrowRight" | "ArrowUp" => normalize_clock_seconds(total_mv.get() + 60.0),
                "ArrowLeft" | "ArrowDown" => normalize_clock_seconds(total_mv.get() - 60.0),
                "PageUp" => normalize_clock_seconds(total_mv.get() + 3600.0),
                "PageDown" => normalize_clock_seconds(total_mv.get() - 3600.0),
                "Home" => init_sec,
                _ => return,
            };
            cx.stop_propagation();
            cx.prevent_default();
            start_clock_ramp(next_sec);
            aria_seconds.set_if_changed(next_sec.floor() as u32);
            let angle = ((next_sec - init_sec) / SECONDS_PER_TURN) * TAU;
            last_angle_key.set(angle);
            if let Some(h) = handle_key.borrow().as_ref() {
                let _ = h.set_angle(angle);
            }
            fire_selection_haptic();
        })
        .child(shader)
}
