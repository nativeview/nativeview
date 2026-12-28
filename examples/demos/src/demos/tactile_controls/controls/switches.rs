//! Tactile toggle switches (`MechanicalToggle` and `PillSwitch`) composing the headless
//! `nativeview_primitives::widgets::switch::Root` primitive with horizontal drag-to-flip / 1:1
//! puck scrubbing, velocity-handoff commit, mechanical spring overshoot, and RTL support via
//! zero-rerender `MotionValue` parameter overrides.

use std::borrow::Cow;
use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{FlexAlign, FlexJustify, InteractionEvent, LayoutEvent};
use nativeview_haptics::{HapticTrigger, ImpactStyle, PressHaptic, haptic_modifier};
use nativeview_motion::value::{use_motion_value, with_spring};
use nativeview_motion::{SpringSpec, motion_param_modifier};
use nativeview_primitives::widgets::switch::Root as SwitchRoot;
use nativeview_reactive::{Callback, LocalSignal, create_effect, untrack};
use nativeview_shader::ShaderView;
use nativeview_style::TypedStyle;
use nativeview_tables::LayoutDirection;
use nativeview_tables::interaction::CursorKind;
use nativeview_tables::tables::{Interaction, Layout, Overflow, TouchAction, UserSelect};
use nativeview_ui::parts::use_is_rtl;
use nativeview_view::{
    AnyView, OptProp, OptTextProp, Prop, TypedEventModifier, View, component, table_fn,
};

use super::super::shaders::{MechanicalToggleParams, PillSwitchParams, TactileStudioParams};
use super::super::stage::{
    TactileInteraction, fire_toggle_haptic, tactile_shader_layer_styled, use_tactile_stage,
    with_tactile_focus_ring,
};

/// Minimum horizontal pointer movement (logical px) before a press upgrades into a drag gesture.
const SWITCH_DRAG_SLOP_PX: f32 = 6.0;
/// Velocity lookahead window (seconds) used when committing a flicked lever or puck.
const SWITCH_FLICK_LOOKAHEAD_S: f32 = 0.085;
/// Maximum elapsed window (microseconds) after a drag release during which a host's synthetic
/// `Press` event is suppressed so drag-outside releases never swallow a later genuine press.
const SYNTHETIC_PRESS_WINDOW_US: u64 = 120_000;
/// Crisp mechanical bat-handle spring with subtle detent overshoot (~13%).
const MECHANICAL_TOGGLE_SPRING: SpringSpec = SpringSpec::from_raw(420.0, 22.0, 1.0);
/// Weighted brushed-metal puck spring inside the ceramic pill cavity (~8% overshoot).
const PILL_SWITCH_SPRING: SpringSpec = SpringSpec::from_raw(340.0, 22.0, 1.0);

/// Applies smooth asymptotic rubber-band resistance beyond `[0.0, 1.0]` capped at `overshoot_limit`.
#[inline]
#[must_use]
pub(crate) fn rubber_band_switch_progress(raw: f32, overshoot_limit: f32) -> f32 {
    if !raw.is_finite() {
        return 0.0;
    }
    let lim = overshoot_limit.max(0.0);
    if raw < 0.0 {
        let over = -raw;
        -(lim * over / (over + lim.max(0.08)))
    } else if raw > 1.0 {
        let over = raw - 1.0;
        1.0 + (lim * over / (over + lim.max(0.08)))
    } else {
        raw
    }
}

/// Resolves the final checked state when a horizontal switch drag releases at `raw_progress` with
/// instantaneous horizontal `velocity` (progress units / sec).
#[inline]
#[must_use]
pub(crate) fn resolve_switch_drag_commit(raw_progress: f32, velocity: f32) -> bool {
    let p = if raw_progress.is_finite() {
        raw_progress
    } else {
        0.0
    };
    let v = if velocity.is_finite() {
        velocity.clamp(-14.0, 14.0)
    } else {
        0.0
    };
    (p + v * SWITCH_FLICK_LOOKAHEAD_S) >= 0.5
}

#[derive(Clone, Copy, Default)]
struct SwitchDragState {
    pointer: Option<u32>,
    start_x: f32,
    start_progress: f32,
    last_raw: f32,
    last_time_us: u64,
    velocity: f32,
    dragged: bool,
}

#[derive(Clone, Copy)]
struct SwitchSpec {
    spring: SpringSpec,
    travel_ratio: f32,
    overshoot_limit: f32,
    mirror_in_rtl: bool,
    focus_radius_ratio: f32,
    shader_test_id: &'static str,
    default_label: &'static str,
}

#[allow(clippy::too_many_arguments)]
fn tactile_switch_control(
    default_checked: bool,
    size_px: Prop<f32>,
    direction: OptProp<LayoutDirection>,
    test_id: OptTextProp,
    accessibility_label: OptTextProp,
    on_checked_change: Option<Callback<bool>>,
    spec: SwitchSpec,
    build_shader: impl Fn(TactileStudioParams, f32) -> ShaderView + 'static,
) -> impl View {
    let stage = use_tactile_stage();
    let size_copy = size_px.into_copy();
    let dir_copy = direction.into_copy();
    let a11y_copy = accessibility_label.into_copy();

    let checked = LocalSignal::new(default_checked);
    let is_dragging = LocalSignal::new(false);
    let interaction = TactileInteraction::for_stage(stage);

    let drag_state = Rc::new(Cell::new(SwitchDragState::default()));
    let layout_width = Rc::new(Cell::new(0.0_f32));
    let suppress_press_at_us: Rc<Cell<Option<u64>>> = Rc::new(Cell::new(None));
    let suppress_this_press = Rc::new(Cell::new(false));

    let init_progress = if default_checked { 1.0 } else { 0.0 };
    let progress_mv = use_motion_value(init_progress);

    let animate_progress_to = move |target: f32, explicit_velocity: Option<f32>| {
        if untrack(|| stage.reduced_motion()) {
            progress_mv.set(target);
        } else {
            let vel = explicit_velocity.unwrap_or_else(|| {
                if progress_mv.is_animating() {
                    progress_mv.velocity()
                } else {
                    0.0
                }
            });
            progress_mv.animate(
                with_spring(target, spec.spring)
                    .with_velocity(vel)
                    .reduced_motion_instant(false),
            );
        }
    };

    // Snap an in-flight switch spring if reduced motion flips on while idle.
    let reduced_init = Cell::new(false);
    create_effect(move || {
        let reduced = stage.reduced_motion();
        if !reduced_init.replace(true) {
            return;
        }
        if reduced && !untrack(|| is_dragging.get()) {
            let target = if untrack(|| checked.get()) { 1.0 } else { 0.0 };
            progress_mv.set(target);
        }
    });

    let commit_checked = move |next: bool| {
        let prev = untrack(|| checked.get());
        if next != prev {
            checked.set(next);
            fire_toggle_haptic(next);
            if let Some(cb) = on_checked_change {
                let _ = cb.try_call(next);
            }
        }
    };

    let travel_px_now = {
        let layout_width = Rc::clone(&layout_width);
        move || {
            let measured = layout_width.get();
            let base = if measured.is_finite() && measured > 24.0 {
                measured
            } else {
                untrack(|| size_copy.get().max(88.0))
            };
            (base * spec.travel_ratio).max(28.0)
        }
    };

    let abort_drag = {
        let drag_state = Rc::clone(&drag_state);
        move || {
            let st = drag_state.get();
            if st.pointer.is_none() {
                return;
            }
            drag_state.set(SwitchDragState::default());
            is_dragging.set_if_changed(false);
            let rest = if untrack(|| checked.get()) { 1.0 } else { 0.0 };
            animate_progress_to(rest, Some(0.0));
        }
    };

    let mut mods = interaction.pointer_modifiers();
    mods.push(table_fn(|tx, node| {
        tx.edit::<Interaction>(node).touch_action(TouchAction::NONE);
    }));
    mods.push(haptic_modifier(
        HapticTrigger::PressDown,
        PressHaptic::Impact(ImpactStyle::Light),
    ));

    // Track observed box width for exact 1:1 drag travel without an extra wrapper ref node.
    let width_for_layout = Rc::clone(&layout_width);
    mods.push(TypedEventModifier::<Layout> {
        event: LayoutEvent::Layout,
        listener: Rc::new(move |cx| {
            let w = cx.event().width();
            if w.is_finite() && w > 0.0 {
                width_for_layout.set(w);
            }
        }),
    });

    // Clear any stale post-drag press suppression before keyboard activation runs.
    let suppress_at_for_key = Rc::clone(&suppress_press_at_us);
    let suppress_flag_for_key = Rc::clone(&suppress_this_press);
    mods.push(TypedEventModifier::<Interaction> {
        event: InteractionEvent::KeyDown,
        listener: Rc::new(move |_| {
            suppress_at_for_key.set(None);
            suppress_flag_for_key.set(false);
        }),
    });

    // Suppress only a synthetic Press arriving within SYNTHETIC_PRESS_WINDOW_US of a drag release;
    // a later genuine Press (after dragging outside the control) proceeds unblocked.
    let suppress_at_for_press = Rc::clone(&suppress_press_at_us);
    let suppress_flag_for_press = Rc::clone(&suppress_this_press);
    mods.push(TypedEventModifier::<Interaction> {
        event: InteractionEvent::Press,
        listener: Rc::new(move |cx| {
            let within_window = suppress_at_for_press.take().is_some_and(|rel_ts| {
                cx.event().timestamp().0.abs_diff(rel_ts) <= SYNTHETIC_PRESS_WINDOW_US
            });
            suppress_flag_for_press.set(within_window);
        }),
    });

    // Horizontal pointer drag-to-flip / 1:1 puck scrubbing with live mid-flight grab preservation.
    let ds_down = Rc::clone(&drag_state);
    let suppress_at_down = Rc::clone(&suppress_press_at_us);
    let suppress_flag_down = Rc::clone(&suppress_this_press);
    mods.push(TypedEventModifier::<Interaction> {
        event: InteractionEvent::PointerDown,
        listener: Rc::new(move |cx| {
            let ev = cx.event();
            if ev.pointer_button() != 0 || ds_down.get().pointer.is_some() {
                return;
            }
            suppress_at_down.set(None);
            suppress_flag_down.set(false);
            let cur_progress = untrack(|| {
                if stage.reduced_motion() {
                    if checked.get() { 1.0 } else { 0.0 }
                } else {
                    let live = progress_mv.get();
                    if live.is_finite() {
                        live.clamp(0.0, 1.0)
                    } else if checked.get() {
                        1.0
                    } else {
                        0.0
                    }
                }
            });
            ds_down.set(SwitchDragState {
                pointer: Some(ev.pointer_id()),
                start_x: ev.x(),
                start_progress: cur_progress,
                last_raw: cur_progress,
                last_time_us: ev.timestamp().0,
                velocity: 0.0,
                dragged: false,
            });
            let _ = cx.set_pointer_capture(cx.current_target());
        }),
    });

    let ds_move = Rc::clone(&drag_state);
    let travel_move = travel_px_now;
    let abort_move = abort_drag.clone();
    mods.push(TypedEventModifier::<Interaction> {
        event: InteractionEvent::PointerMove,
        listener: Rc::new(move |cx| {
            let ev = cx.event();
            let mut st = ds_move.get();
            if st.pointer != Some(ev.pointer_id()) {
                return;
            }
            if !ev.is_capture() && (ev.pointer_buttons() & 1) == 0 {
                abort_move();
                return;
            }
            let dx_raw = ev.x() - st.start_x;
            if !dx_raw.is_finite() {
                return;
            }
            if !st.dragged && dx_raw.abs() < SWITCH_DRAG_SLOP_PX {
                return;
            }
            st.dragged = true;
            is_dragging.set_if_changed(true);

            let mirrored = spec.mirror_in_rtl && untrack(|| use_is_rtl(dir_copy.get()));
            let signed_dx = if mirrored { -dx_raw } else { dx_raw };
            let raw = st.start_progress + signed_dx / travel_move();

            let ts = ev.timestamp().0;
            let dt_us = ts.saturating_sub(st.last_time_us);
            if dt_us >= 1_000 {
                let dt_s = (dt_us as f32) * 1e-6;
                let inst_v = ((raw - st.last_raw) / dt_s).clamp(-16.0, 16.0);
                st.velocity = st.velocity * 0.45 + inst_v * 0.55;
                st.last_time_us = ts;
            }
            st.last_raw = raw;
            ds_move.set(st);

            let visual = rubber_band_switch_progress(raw, spec.overshoot_limit);
            progress_mv.set(visual);
        }),
    });

    let ds_up = Rc::clone(&drag_state);
    let suppress_at_up = Rc::clone(&suppress_press_at_us);
    let suppress_flag_up = Rc::clone(&suppress_this_press);
    mods.push(TypedEventModifier::<Interaction> {
        event: InteractionEvent::PointerUp,
        listener: Rc::new(move |cx| {
            let ev = cx.event();
            let st = ds_up.get();
            if ev.pointer_button() != 0 || st.pointer != Some(ev.pointer_id()) {
                return;
            }
            let up_ts_us = ev.timestamp().0;
            let _ = cx.release_pointer_capture(cx.current_target());
            ds_up.set(SwitchDragState::default());
            is_dragging.set_if_changed(false);
            if st.dragged {
                suppress_at_up.set(Some(up_ts_us));
                suppress_flag_up.set(false);
                let next = resolve_switch_drag_commit(st.last_raw, st.velocity);
                let target = if next { 1.0 } else { 0.0 };
                animate_progress_to(target, Some(st.velocity.clamp(-8.0, 8.0)));
                commit_checked(next);
            }
        }),
    });

    let ds_cancel = Rc::clone(&drag_state);
    let abort_cancel = abort_drag.clone();
    mods.push(TypedEventModifier::<Interaction> {
        event: InteractionEvent::PointerCancel,
        listener: Rc::new(move |cx| {
            if ds_cancel.get().pointer == Some(cx.event().pointer_id()) {
                let _ = cx.release_pointer_capture(cx.current_target());
                abort_cancel();
            }
        }),
    });

    let ds_lost = Rc::clone(&drag_state);
    mods.push(TypedEventModifier::<Interaction> {
        event: InteractionEvent::LostPointerCapture,
        listener: Rc::new(move |cx| {
            if ds_lost.get().pointer == Some(cx.event().pointer_id()) {
                abort_drag();
            }
        }),
    });

    let shader_view = tactile_shader_layer_styled(
        spec.shader_test_id,
        stage,
        interaction,
        [motion_param_modifier("uProgress", progress_mv)],
        move || {
            let mut light_dir = stage.light_dir();
            if spec.mirror_in_rtl && use_is_rtl(dir_copy.get()) {
                light_dir[0] = -light_dir[0];
            }
            let studio = stage.studio_params_with_light(
                light_dir,
                interaction.press_value(),
                interaction.hover_value(),
            );
            build_shader(studio, progress_mv.get())
        },
        move || {
            let mut style = TypedStyle::new()
                .position_absolute()
                .inset_top_px(0.0)
                .inset_right_px(0.0)
                .inset_bottom_px(0.0)
                .inset_left_px(0.0)
                .overflow(Overflow::Visible)
                .pointer_events_none();
            if spec.mirror_in_rtl && use_is_rtl(dir_copy.get()) {
                style = style.scale_x(-1.0);
            }
            style
        },
    );

    let suppress_for_change = Rc::clone(&suppress_this_press);
    SwitchRoot::builder()
        .checked(move || Some(checked.get()))
        .on_checked_change(move |next: bool| {
            if suppress_for_change.replace(false) {
                return;
            }
            commit_checked(next);
            animate_progress_to(if next { 1.0 } else { 0.0 }, None);
        })
        .test_id(test_id)
        .accessibility_label(OptTextProp::Derived(Box::new(move || {
            a11y_copy.get().or(Some(Cow::Borrowed(spec.default_label)))
        })))
        .nv_style(move || {
            let dim = size_copy.get().max(88.0);
            Some(with_tactile_focus_ring(
                TypedStyle::row()
                    .position_relative()
                    .width_px(dim)
                    .height_px(dim)
                    .flex_shrink(0.0)
                    .align_items(FlexAlign::Center)
                    .justify_content(FlexJustify::Center)
                    .radius(dim * spec.focus_radius_ratio)
                    .overflow(Overflow::Visible)
                    .user_select(UserSelect::None)
                    .cursor(if is_dragging.get() {
                        CursorKind::Grabbing
                    } else {
                        CursorKind::Pointer
                    }),
                stage.target_accent(),
            ))
        })
        .with(mods)
        .children(AnyView::new(shader_view))
        .build()
}

/// Interactive 3D aerospace bat-handle mechanical toggle composing `switch::Root` with horizontal
/// drag-to-flip, mechanical detent spring overshoot, and [`MechanicalToggleParams`].
#[component]
pub fn MechanicalToggle(
    #[prop(default = true)] default_checked: bool,
    #[prop(default = 210.0)] size_px: Prop<f32>,
    #[prop(default)] direction: OptProp<LayoutDirection>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(optional, strip_option, into)] on_checked_change: Option<Callback<bool>>,
) -> impl View {
    tactile_switch_control(
        default_checked,
        size_px,
        direction,
        test_id,
        accessibility_label,
        on_checked_change,
        SwitchSpec {
            spring: MECHANICAL_TOGGLE_SPRING,
            travel_ratio: 0.32,
            overshoot_limit: 0.14,
            mirror_in_rtl: false,
            focus_radius_ratio: 0.5,
            shader_test_id: "tactile-mechanical-toggle-shader",
            default_label: "Mechanical toggle switch",
        },
        |studio, progress| MechanicalToggleParams { studio, progress }.into_view(),
    )
}

/// Interactive matte ceramic pill switch with brushed-metal sliding puck composing `switch::Root`
/// with 1:1 horizontal puck scrubbing, RTL mirroring, and [`PillSwitchParams`].
#[component]
pub fn PillSwitch(
    #[prop(default = true)] default_checked: bool,
    #[prop(default = 210.0)] size_px: Prop<f32>,
    #[prop(default)] direction: OptProp<LayoutDirection>,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(optional, strip_option, into)] on_checked_change: Option<Callback<bool>>,
) -> impl View {
    tactile_switch_control(
        default_checked,
        size_px,
        direction,
        test_id,
        accessibility_label,
        on_checked_change,
        SwitchSpec {
            spring: PILL_SWITCH_SPRING,
            travel_ratio: 0.255,
            overshoot_limit: 0.035,
            mirror_in_rtl: true,
            focus_radius_ratio: 0.26,
            shader_test_id: "tactile-pill-switch-shader",
            default_label: "Ceramic pill switch",
        },
        |studio, progress| PillSwitchParams { studio, progress }.into_view(),
    )
}
