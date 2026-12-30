//! Unstyled, accessible headless RotaryDial primitive (`rotary_dial::{Root, use_rotary_dial}`).
//!
//! Composes `nativeview_gestures::AngularDragModifier` with:
//! - Bounded (`min..=max`, arc `start_angle_rad` + `sweep_angle_rad`, optional rubber-banding &
//!   detents) and unbounded (continuous multi-turn inertial spinner) value mapping.
//! - Full WAI-ARIA slider semantics (`role="slider"`, `aria-valuemin`, `aria-valuemax`,
//!   `aria-valuenow`, `aria-valuetext`) and AccessKit `setnumericvalue` handling.
//! - RTL-aware APG keyboard navigation (`ArrowRight`/`ArrowUp`, `ArrowLeft`/`ArrowDown`,
//!   `PageUp`/`PageDown`, `Home`/`End`).
//! - Eager pointer capture (`PointerCaptureMode::OnPrimaryDown`) and `TouchAction::NONE` so
//!   dragging around the dial never scrolls a parent page on Web, iOS, Android, or Flutter.
//! - Automatic `ReducedMotion` support (plus an optional `reduced_motion` prop override).

mod state;
#[cfg(test)]
mod tests;

use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_gestures::DEFAULT_ANGULAR_MIN_RADIUS;
use nativeview_gestures::view::{AngularDragHandle, AngularDragModifier};
use nativeview_interop::traits::{Locale, ReducedMotion, use_trait};
use nativeview_reactive::{
    Callback, LocalSignal, create_effect, provide_context, try_use_context, untrack,
};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::{AriaRole, Interaction, PointerCaptureMode, TouchAction};
use nativeview_view::{
    AnyModifier, AnyView, AriaProps, ControlledSignal, ModifierList, Node, OptProp, OptTextProp,
    Prop, View, component, table_effect, use_controlled_signal,
};

pub use nativeview_gestures::{
    AngularDragPhase, AngularDragSample, wrap_angle_0_tau, wrap_angle_delta,
};
pub use state::{
    DEFAULT_DIAL_START_ANGLE_RAD, DEFAULT_DIAL_SWEEP_ANGLE_RAD, RotaryDialKeyAction,
    RotaryDialMapping, RotaryDialSnapshot, parse_rotary_dial_key,
};

#[derive(Clone)]
struct RotaryDialContext {
    snapshot: LocalSignal<RotaryDialSnapshot>,
}

/// Returns the reactive [`RotaryDialSnapshot`] for the enclosing [`Root`], or a default snapshot
/// when called outside a rotary dial subtree.
#[inline]
pub fn use_rotary_dial() -> RotaryDialSnapshot {
    try_use_context::<RotaryDialContext>().map_or_else(
        || RotaryDialSnapshot::from_value(RotaryDialMapping::default(), 0.0, false),
        |c| c.snapshot.get(),
    )
}

use crate::widgets::parse_custom_f64;

/// Headless, accessible rotary dial / angular slider root (`data-slot="rotary-dial-root"`).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Root(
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
    #[prop(default = DEFAULT_ANGULAR_MIN_RADIUS)] min_radius: Prop<f32>,
    #[prop(default = false)] jump_on_press: Prop<bool>,
    #[prop(default)] reduced_motion: OptProp<bool>,
    #[prop(default)] direction: OptProp<LayoutDirection>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default = 160.0)] fallback_size: Prop<f32>,
    #[prop(optional, strip_option, into)] on_value_change: Option<Callback<f64>>,
    #[prop(optional, strip_option, into)] on_commit: Option<Callback<f64>>,
    #[prop(optional, strip_option, into)] on_sample: Option<Callback<AngularDragSample>>,
    #[prop(optional, strip_option, into)] on_detent: Option<Callback<i32>>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] aria_labelledby: OptTextProp,
    #[prop(default)] aria_describedby: OptTextProp,
    #[prop(default)] value_text: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let min_copy = min.into_copy();
    let max_copy = max.into_copy();
    let step_copy = step.into_copy();
    let page_steps_copy = page_steps.into_copy();
    let unbounded_copy = unbounded.into_copy();
    let vpt_copy = value_per_turn.into_copy();
    let start_copy = start_angle_rad.into_copy();
    let sweep_copy = sweep_angle_rad.into_copy();
    let detents_copy = detent_count.into_copy();
    let rb_copy = rubber_band.into_copy();
    let inertia_copy = inertia.into_copy();
    let min_r_copy = min_radius.into_copy();
    let jump_copy = jump_on_press.into_copy();
    let reduced_copy = reduced_motion.into_copy();
    let dir_copy = direction.into_copy();
    let disabled_copy = disabled.into_copy();
    let fallback_copy = fallback_size.into_copy();
    let value_text_copy = value_text.into_copy();
    let nv_copy = nv_style.into_copy();

    let mapping_now = move || RotaryDialMapping {
        min: min_copy.get(),
        max: max_copy.get(),
        step: step_copy.get(),
        unbounded: unbounded_copy.get(),
        value_per_turn: vpt_copy.get(),
        start_angle_rad: start_copy.get(),
        sweep_angle_rad: sweep_copy.get(),
        detent_count: detents_copy.get(),
        rubber_band: rb_copy.get(),
        inertia: inertia_copy.get(),
        min_radius: min_r_copy.get(),
    };
    let reduced_now = move || {
        reduced_copy
            .get()
            .unwrap_or_else(|| use_trait::<ReducedMotion>())
    };
    let is_rtl_now = move || match dir_copy.get() {
        Some(LayoutDirection::Rtl) => true,
        Some(LayoutDirection::Ltr) => false,
        None => use_trait::<Locale>().is_rtl(),
    };

    let init_map = untrack(mapping_now);
    let init_val = init_map.quantize(default_value);
    let val_sig: ControlledSignal<f64> = use_controlled_signal(value, init_val, on_value_change);
    let init_current = untrack(|| init_map.quantize(val_sig.get()));
    let init_disabled = untrack(|| disabled_copy.get());
    let init_reduced = untrack(reduced_now);
    let init_fallback = untrack(|| fallback_copy.get()).max(16.0);

    let snapshot = LocalSignal::new(RotaryDialSnapshot::from_value(
        init_map,
        init_current,
        init_disabled,
    ));
    provide_context(RotaryDialContext { snapshot });

    let handle_slot: Rc<RefCell<Option<AngularDragHandle>>> = Rc::new(RefCell::new(None));
    let handle_for_mount = Rc::clone(&handle_slot);
    let handle_for_sync = Rc::clone(&handle_slot);
    let handle_for_key = Rc::clone(&handle_slot);
    let handle_for_a11y = Rc::clone(&handle_slot);

    // Sync config, reduced-motion, disabled, fallback size, and external controlled value changes
    // into the mounted AngularDragHandle when not actively dragging or animating.
    create_effect(move || {
        let map = mapping_now();
        let red = reduced_now();
        let dis = disabled_copy.get();
        let fb = fallback_copy.get().max(16.0);
        let jump = jump_copy.get();
        let ext_val = map.quantize(val_sig.get());

        if let Some(h) = handle_for_sync.borrow().as_ref() {
            h.set_config(map.angular_config(red));
            h.set_disabled(dis);
            h.set_fallback_size(fb, fb);
            h.set_jump_reference((jump && !map.unbounded).then(|| map.mid_rad()));

            let live = h.sample();
            if live.phase == AngularDragPhase::Idle {
                let target_angle = map.angle_for_value(ext_val);
                if (live.angle_rad - target_angle).abs() > 1e-4 {
                    let s = h.set_angle(target_angle);
                    let _ = snapshot.try_set(RotaryDialSnapshot::from_sample(map, ext_val, s, dis));
                } else {
                    let _ =
                        snapshot.try_set(RotaryDialSnapshot::from_sample(map, ext_val, live, dis));
                }
            }
        } else {
            let _ = snapshot.try_set(RotaryDialSnapshot::from_value(map, ext_val, dis));
        }
    });

    let apply_programmatic =
        move |next_raw: f64, h_ref: &Rc<RefCell<Option<AngularDragHandle>>>| {
            let map = untrack(mapping_now);
            let dis = untrack(|| disabled_copy.get());
            let next = map.quantize(next_raw);
            let angle = map.angle_for_value(next);
            let sample = h_ref.borrow().as_ref().map(|h| h.set_angle(angle));
            val_sig.set(next);
            match sample {
                Some(s) => {
                    let _ = snapshot.try_set(RotaryDialSnapshot::from_sample(map, next, s, dis));
                    if let Some(cb) = on_sample {
                        let _ = cb.try_call(s);
                    }
                    if let Some(idx) = s.detent_crossed
                        && let Some(cb) = on_detent
                    {
                        let _ = cb.try_call(idx);
                    }
                }
                None => {
                    let _ = snapshot.try_set(RotaryDialSnapshot::from_value(map, next, dis));
                }
            }
            if let Some(cb) = on_commit {
                let _ = cb.try_call(next);
            }
        };

    // Interactive pointer + VSync frame tick handler.
    let was_interacting = Rc::new(std::cell::Cell::new(false));
    let angular_mod =
        AngularDragModifier::new(init_map.angular_config(init_reduced), move |sample| {
            let map = untrack(mapping_now);
            let dis = untrack(|| disabled_copy.get());
            let prev_val = untrack(|| val_sig.get());
            let next_val = map.value_for_angle(sample.angle_rad);
            if (next_val - prev_val).abs() > 1e-9 {
                val_sig.set(next_val);
            }
            let _ = snapshot.try_set(RotaryDialSnapshot::from_sample(map, next_val, sample, dis));
            if let Some(cb) = on_sample {
                let _ = cb.try_call(sample);
            }
            if let Some(idx) = sample.detent_crossed
                && let Some(cb) = on_detent
            {
                let _ = cb.try_call(idx);
            }
            let busy = sample.phase != AngularDragPhase::Idle;
            if was_interacting.replace(busy)
                && !busy
                && let Some(cb) = on_commit
            {
                let _ = cb.try_call(next_val);
            }
        })
        .initial_angle_rad(init_map.angle_for_value(init_current))
        .fallback_size(init_fallback, init_fallback)
        .jump_reference_rad(
            (untrack(|| jump_copy.get()) && !init_map.unbounded).then(|| init_map.mid_rad()),
        )
        .disabled(init_disabled)
        .on_handle(move |h| {
            *handle_for_mount.borrow_mut() = Some(h);
        });

    let mut mods = ModifierList::new();
    mods.push(AnyModifier::new(angular_mod));
    let dis_prop = Prop::Derived(Box::new(move || disabled_copy.get()));
    mods.push(AnyModifier::new(table_effect(
        dis_prop,
        move |tx, node, d: &bool| {
            tx.edit::<Interaction>(node)
                .focusable(!*d)
                .disabled(*d)
                .tab_index(Some(if *d { -1 } else { 0 }))
                .capture_mode(if *d {
                    PointerCaptureMode::None
                } else {
                    PointerCaptureMode::OnPrimaryDown
                })
                .touch_action(TouchAction::NONE);
        },
    )));
    mods.extend_list(with);

    let aria = AriaProps::new()
        .role(AriaRole::Slider)
        .label(accessibility_label)
        .labelled_by(aria_labelledby)
        .described_by(aria_describedby)
        .value_min(move || {
            let m = mapping_now();
            (!m.unbounded).then(|| m.bounds_range().0 as f32)
        })
        .value_max(move || {
            let m = mapping_now();
            (!m.unbounded).then(|| m.bounds_range().1 as f32)
        })
        .value_now(move || Some(snapshot.get().value as f32))
        .value_text(OptTextProp::Derived(Box::new(move || {
            value_text_copy.get()
        })));

    let mut node = Node::new()
        .debug_id(OptTextProp::Derived(Box::new(move || {
            id.get()
                .filter(|s| !s.is_empty())
                .map(|s| Cow::Owned(s.into_owned()))
        })))
        .test_id(test_id)
        .data_slot("rotary-dial-root")
        .aria(aria)
        .class(class)
        .with(mods)
        .on_custom("setnumericvalue", move |cx| {
            if !untrack(|| disabled_copy.get())
                && let Some(v) = parse_custom_f64(cx.event())
            {
                apply_programmatic(v, &handle_for_a11y);
            }
        })
        .on_key(InteractionEvent::KeyDown, move |cx| {
            let ev = cx.event();
            if untrack(|| disabled_copy.get())
                || ev.is_composing()
                || ev.meta()
                || ev.ctrl()
                || ev.alt()
            {
                return;
            }
            let rtl = untrack(is_rtl_now);
            let ps = untrack(|| page_steps_copy.get());
            let Some(action) = parse_rotary_dial_key(ev.key(), rtl, ps) else {
                return;
            };
            let map = untrack(mapping_now);
            let cur = untrack(|| snapshot.peek().value);
            let next = match action {
                RotaryDialKeyAction::Steps(d) => map.step_by(cur, d),
                RotaryDialKeyAction::ToMin => {
                    if map.unbounded {
                        0.0
                    } else {
                        map.bounds_range().0
                    }
                }
                RotaryDialKeyAction::ToMax => {
                    if map.unbounded {
                        return;
                    }
                    map.bounds_range().1
                }
            };
            cx.prevent_default();
            cx.stop_propagation();
            apply_programmatic(next, &handle_for_key);
        });

    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}
