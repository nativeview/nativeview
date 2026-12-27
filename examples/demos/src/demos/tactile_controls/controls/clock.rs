//! Procedural brushed-steel [`AnalogClock`] with `wasm32`-safe continuous motion sweep, 1 Hz
//! stepped ticks under `ReducedMotion`, and interactive bezel time scrubbing.

use std::borrow::Cow;
use std::cell::RefCell;
use std::f32::consts::TAU;
use std::rc::Rc;

use nativeview_abi::{FlexAlign, FlexJustify, InteractionEvent};
use nativeview_gestures::view::{AngularDragHandle, AngularDragModifier};
use nativeview_gestures::{AngularBounds, AngularDetents, AngularDragConfig, AngularDragPhase};
use nativeview_haptics::{HapticTrigger, ImpactStyle, PressHaptic, haptic_modifier};
use nativeview_motion::value::{Repeat, use_animated_signal, with_repeat, with_timing};
use nativeview_motion::EasingCurve;
use nativeview_reactive::{LocalSignal, Memo, create_effect, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::tables::{AriaRole, Interaction, Overflow, TouchAction, UserSelect};
use nativeview_view::{
    AriaProps, Node, OptTextProp, Prop, View, component, table_fn,
};

use super::super::shaders::AnalogClockParams;
use super::super::stage::{
    TactileInteraction, fire_selection_haptic, tactile_shader_layer, use_tactile_stage,
    with_tactile_focus_ring,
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

/// Interactive procedural brushed-steel analog hardware clock driven by `nativeview_motion`
/// (100% `wasm32`-safe with zero `SystemTime`/`Instant` calls) and interactive bezel time
/// scrubbing.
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
    let scrub_offset_s = LocalSignal::new(0.0_f32);

    // Continuous 12-hour motion ramp driven by `ReactiveSurface`'s VSync frame tick on native and
    // Web (never touches `std::time::SystemTime` or `Instant`, so it is 100% `wasm32`-safe).
    let elapsed_s = use_animated_signal(0.0_f32, move || {
        with_repeat(
            with_timing(CLOCK_CYCLE_SECONDS, CLOCK_CYCLE_MS, EasingCurve::Linear),
            Repeat::Infinite,
            false,
        )
        .reduced_motion_instant(false)
    });

    let total_seconds = move || initial_seconds + elapsed_s.get() + scrub_offset_s.get();
    // Whole-second memo so the accessible label updates at 1 Hz instead of every VSync frame.
    let whole_second = Memo::new(move || {
        let raw = total_seconds();
        let norm = if raw.is_finite() {
            raw.rem_euclid(CLOCK_CYCLE_SECONDS)
        } else {
            INITIAL_CLOCK_SECONDS
        };
        norm.floor() as u32
    });

    let handle_slot: Rc<RefCell<Option<AngularDragHandle>>> = Rc::new(RefCell::new(None));
    let handle_mount = Rc::clone(&handle_slot);
    let handle_sync = Rc::clone(&handle_slot);
    let handle_key = Rc::clone(&handle_slot);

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
        scrubbing.set(sample.phase == AngularDragPhase::Dragging);
        scrub_offset_s.set((sample.angle_rad / TAU) * SECONDS_PER_TURN);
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

    let shader = tactile_shader_layer("tactile-analog-clock-shader", move || {
        let stepped = stage.reduced_motion() && !scrubbing.get();
        let secs = if stepped {
            whole_second.get() as f32
        } else {
            total_seconds()
        };
        let (hours, minutes, seconds) = decompose_clock_hands(secs, stepped);
        let studio = stage.studio_params(interaction.press_value(), interaction.hover_value());
        AnalogClockParams {
            studio,
            hours,
            minutes,
            seconds,
        }
        .into_view()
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
                .value_now(move || Some(whole_second.get() as f32))
                .value_text(OptTextProp::Derived(Box::new(move || {
                    Some(Cow::Owned(format_clock_time(whole_second.get() as f32)))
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
        .on_key(InteractionEvent::KeyDown, move |cx| {
            let ev = cx.event();
            if ev.is_composing() || ev.meta() || ev.ctrl() || ev.alt() {
                return;
            }
            let next_offset = match ev.key() {
                "ArrowRight" | "ArrowUp" => untrack(|| scrub_offset_s.get()) + 60.0,
                "ArrowLeft" | "ArrowDown" => untrack(|| scrub_offset_s.get()) - 60.0,
                "PageUp" => untrack(|| scrub_offset_s.get()) + 3600.0,
                "PageDown" => untrack(|| scrub_offset_s.get()) - 3600.0,
                "Home" => 0.0,
                _ => return,
            };
            cx.stop_propagation();
            cx.prevent_default();
            scrub_offset_s.set(next_offset);
            let angle = (next_offset / SECONDS_PER_TURN) * TAU;
            if let Some(h) = handle_key.borrow().as_ref() {
                let _ = h.set_angle(angle);
            }
            fire_selection_haptic();
        })
        .child(shader)
}
