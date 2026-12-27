//! Unstyled, accessible headless compound Slider primitive
//! (`slider::{Root, Track, Range, Thumb, use_slider, use_slider_ratio}`).
//!
//! Owns horizontal and vertical press-to-jump + 1:1 pointer pan dragging
//! (`PointerCaptureMode::OnPrimaryDown`, `TouchAction::NONE`, `TARGET_LOCAL_NORM` with
//! `LayoutEvent::Layout` and `fallback_length` fallback), RTL-aware horizontal dragging & APG
//! keyboard stepping, AccessKit `setnumericvalue`, `on_commit` / `on_detent` callbacks, and full
//! WAI-ARIA `role="slider"` semantics with zero visual opinions.

mod state;
#[cfg(test)]
mod tests;

use std::borrow::Cow;
use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{InteractionEvent, LayoutEvent};
use nativeview_interop::traits::{Locale, use_trait};
use nativeview_reactive::{
    Callback, LocalSignal, create_effect, provide_context, try_use_context, untrack,
};
use nativeview_store::ValidatedEvent;
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::{
    AriaOrientation, AriaRole, Interaction, Layout, PointerCaptureMode,
};
use nativeview_view::{
    AnyModifier, AnyView, AriaProps, ControlledSignal, EventCx, ModifierList, Node, OptProp,
    OptTextProp, Prop, TypedEventModifier, View, component, table_effect, use_controlled_signal,
};

use crate::focus::Orientation;

pub use state::{
    SliderKeyStep, SliderRange, SliderSnapshot, parse_slider_key, pick_range_thumb,
    slider_axis_norm, slider_detent_index, slider_invert_axis, slider_touch_action,
};

#[derive(Clone)]
struct SliderContext {
    snapshot: LocalSignal<SliderSnapshot>,
}

/// Returns the reactive [`SliderSnapshot`] for the enclosing [`Root`], or a default snapshot
/// when called outside a slider subtree.
#[inline]
pub fn use_slider() -> SliderSnapshot {
    try_use_context::<SliderContext>().map_or_else(SliderSnapshot::default, |c| c.snapshot.get())
}

/// Returns the current normalized `[0.0, 1.0]` slider ratio inside a [`Root`] subtree.
#[inline]
pub fn use_slider_ratio() -> f32 {
    use_slider().ratio
}

#[inline]
fn abort_if_inactive_or_disabled(
    cx: &mut EventCx<'_, ValidatedEvent<'_>>,
    disabled: bool,
    active_pointer: &Cell<Option<u32>>,
    captured_pointer: &Cell<Option<u32>>,
) -> (bool, bool) {
    let pid = cx.event().pointer_id();
    let is_active = active_pointer.get() == Some(pid);
    let is_captured = captured_pointer.get() == Some(pid);
    if !disabled && is_active {
        return (false, false);
    }
    if is_captured || (disabled && (is_active || cx.has_pointer_capture(cx.current_target()))) {
        if is_captured {
            captured_pointer.set(None);
        }
        let _ = cx.release_pointer_capture(cx.current_target());
    }
    if is_active {
        active_pointer.set(None);
    }
    (true, is_active)
}

#[inline]
fn parse_custom_f64(ev: &nativeview_store::ValidatedEvent<'_>) -> Option<f64> {
    let raw = ev.custom_data();
    if raw.len() == 8 {
        let mut bytes = [0u8; 8];
        bytes.copy_from_slice(raw);
        let v = f64::from_le_bytes(bytes);
        if v.is_finite() {
            return Some(v);
        }
    }
    core::str::from_utf8(raw)
        .ok()
        .and_then(|s| s.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite())
}

/// Root container managing numeric value, range bounds, pointer drag, ARIA, and keyboard stepping
/// for an unstyled Slider (`data-slot="slider-root"`).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Root(
    #[prop(default)] value: OptProp<f64>,
    #[prop(default = 0.0)] default_value: f64,
    #[prop(default = 0.0)] min: Prop<f64>,
    #[prop(default = 100.0)] max: Prop<f64>,
    #[prop(default = 1.0)] step: Prop<f64>,
    #[prop(default = 10)] page_steps: Prop<i32>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] orientation: Prop<Orientation>,
    #[prop(default)] direction: OptProp<LayoutDirection>,
    #[prop(default = 200.0)] fallback_length: Prop<f32>,
    #[prop(default)] detent_count: OptProp<u32>,
    #[prop(optional, strip_option, into)] on_value_change: Option<Callback<f64>>,
    #[prop(optional, strip_option, into)] on_commit: Option<Callback<f64>>,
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
    let disabled_copy = disabled.into_copy();
    let orientation_copy = orientation.into_copy();
    let direction_copy = direction.into_copy();
    let fallback_copy = fallback_length.into_copy();
    let detents_copy = detent_count.into_copy();
    let value_text_copy = value_text.into_copy();
    let nv_copy = nv_style.into_copy();

    let range_now = move || SliderRange::new(min_copy.get(), max_copy.get(), step_copy.get());
    let is_rtl_now = move || match direction_copy.get() {
        Some(LayoutDirection::Rtl) => true,
        Some(LayoutDirection::Ltr) => false,
        None => use_trait::<Locale>().is_rtl(),
    };

    let init_range = untrack(range_now);
    let init_val = init_range.quantize(default_value);
    let val_sig: ControlledSignal<f64> = use_controlled_signal(value, init_val, on_value_change);
    let init_current = untrack(|| init_range.quantize(val_sig.get()));
    let init_disabled = untrack(|| disabled_copy.get());
    let init_orientation = untrack(|| orientation_copy.get());
    let init_detents = untrack(|| detents_copy.get());

    let snapshot = LocalSignal::new(SliderSnapshot::from_state(
        init_range,
        init_current,
        false,
        init_disabled,
        init_orientation,
        init_detents,
    ));
    provide_context(SliderContext { snapshot });

    let active_pointer: Rc<Cell<Option<u32>>> = Rc::new(Cell::new(None));
    let captured_pointer: Rc<Cell<Option<u32>>> = Rc::new(Cell::new(None));
    let layout_rect: Rc<Cell<Option<(f32, f32, f32, f32)>>> = Rc::new(Cell::new(None));
    let last_detent: Rc<Cell<Option<i32>>> =
        Rc::new(Cell::new(slider_detent_index(init_range, init_current, init_detents)));

    // Keep snapshot synchronized with controlled value, range bounds, orientation, and disabled.
    let active_for_sync = Rc::clone(&active_pointer);
    let detent_for_sync = Rc::clone(&last_detent);
    create_effect(move || {
        let range = range_now();
        let dis = disabled_copy.get();
        let orient = orientation_copy.get();
        let detents = detents_copy.get();
        let cur = range.quantize(val_sig.get());
        if dis && active_for_sync.get().is_some() {
            active_for_sync.set(None);
        }
        let dragging = active_for_sync.get().is_some();
        detent_for_sync.set(slider_detent_index(range, cur, detents));
        let _ = snapshot.try_set(SliderSnapshot::from_state(
            range, cur, dragging, dis, orient, detents,
        ));
    });

    let apply_value = {
        let val_sig = val_sig.clone();
        let active_pointer = Rc::clone(&active_pointer);
        let last_detent = Rc::clone(&last_detent);
        move |next_raw: f64, emit_commit: bool| {
            let range = untrack(range_now);
            let orient = untrack(|| orientation_copy.get());
            let detents = untrack(|| detents_copy.get());
            let prev = untrack(|| range.quantize(val_sig.get()));
            let next = range.quantize(next_raw);
            if next != prev {
                val_sig.set(next);
            }
            let dis = untrack(|| disabled_copy.get());
            let effective = untrack(|| range.quantize(val_sig.get()));
            let new_detent = slider_detent_index(range, effective, detents);
            let prev_detent = last_detent.replace(new_detent);
            let is_dragging = !dis && active_pointer.get().is_some();
            if dis && active_pointer.get().is_some() {
                active_pointer.set(None);
            }
            let _ = snapshot.try_set(SliderSnapshot::from_state(
                range,
                effective,
                is_dragging,
                dis,
                orient,
                detents,
            ));
            if new_detent != prev_detent
                && let Some(idx) = new_detent
                && let Some(cb) = on_detent
            {
                let _ = cb.try_call(idx);
            }
            if emit_commit && let Some(cb) = on_commit {
                let _ = cb.try_call(effective);
            }
        }
    };

    let finish_drag = {
        let val_sig = val_sig.clone();
        let active_pointer = Rc::clone(&active_pointer);
        let last_detent = Rc::clone(&last_detent);
        move |final_value: Option<f64>| {
            let range = untrack(range_now);
            let orient = untrack(|| orientation_copy.get());
            let detents = untrack(|| detents_copy.get());
            if let Some(raw) = final_value {
                let prev = untrack(|| range.quantize(val_sig.get()));
                let next = range.quantize(raw);
                if next != prev {
                    val_sig.set(next);
                }
            }
            active_pointer.set(None);
            let dis = untrack(|| disabled_copy.get());
            let effective = untrack(|| range.quantize(val_sig.get()));
            let new_detent = slider_detent_index(range, effective, detents);
            let prev_detent = last_detent.replace(new_detent);
            let _ = snapshot.try_set(SliderSnapshot::from_state(
                range, effective, false, dis, orient, detents,
            ));
            if new_detent != prev_detent
                && let Some(idx) = new_detent
                && let Some(cb) = on_detent
            {
                let _ = cb.try_call(idx);
            }
            if let Some(cb) = on_commit {
                let _ = cb.try_call(effective);
            }
        }
    };

    let reset_snapshot_idle = {
        let val_sig = val_sig.clone();
        move |dis: bool| {
            let range = untrack(range_now);
            let orient = untrack(|| orientation_copy.get());
            let detents = untrack(|| detents_copy.get());
            let cur = untrack(|| range.quantize(val_sig.get()));
            let _ = snapshot.try_set(SliderSnapshot::from_state(
                range, cur, false, dis, orient, detents,
            ));
        }
    };

    let value_from_event = {
        let layout_rect = Rc::clone(&layout_rect);
        move |ev: &nativeview_store::ValidatedEvent<'_>| -> Option<f64> {
            let orient = untrack(|| orientation_copy.get());
            let rtl = untrack(is_rtl_now);
            let fallback = untrack(|| fallback_copy.get()).max(1.0);
            let norm = slider_axis_norm(
                orient,
                ev.target_norm_x(),
                ev.target_norm_y(),
                ev.x(),
                ev.y(),
                layout_rect.get(),
                fallback,
            )?;
            let range = untrack(range_now);
            Some(range.value_from_norm(norm, slider_invert_axis(orient, rtl)))
        }
    };

    let mut mods = ModifierList::new();
    let dis_prop = Prop::Derived(Box::new(move || disabled_copy.get()));
    mods.push(AnyModifier::new(table_effect(dis_prop, move |tx, node, d: &bool| {
        tx.edit::<Interaction>(node)
            .focusable(!*d)
            .disabled(*d)
            .tab_index(Some(if *d { -1 } else { 0 }))
            .capture_mode(if *d {
                PointerCaptureMode::None
            } else {
                PointerCaptureMode::OnPrimaryDown
            })
            .touch_action(slider_touch_action(*d));
    })));

    // Track node layout rect so pointer coordinates work even when TARGET_LOCAL_NORM is absent.
    let rect_layout = Rc::clone(&layout_rect);
    mods.push(AnyModifier::new(TypedEventModifier::<Layout> {
        event: LayoutEvent::Layout,
        listener: Rc::new(move |cx| {
            let ev = cx.event();
            let (x, y, w, h) = (ev.x(), ev.y(), ev.width(), ev.height());
            if x.is_finite() && y.is_finite() && w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0
            {
                rect_layout.set(Some((x, y, w, h)));
            }
        }),
    }));

    // Pointer press-to-jump + 1:1 pan drag + release commit.
    let ap_down = Rc::clone(&active_pointer);
    let cp_down = Rc::clone(&captured_pointer);
    let vfe_down = value_from_event.clone();
    let apply_down = apply_value.clone();
    let val_down = val_sig.clone();
    mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
        event: InteractionEvent::PointerDown,
        listener: Rc::new(move |cx| {
            let ev = cx.event();
            if untrack(|| disabled_copy.get()) || ev.pointer_button() != 0 || ap_down.get().is_some()
            {
                return;
            }
            let pid = ev.pointer_id();
            ap_down.set(Some(pid));
            cp_down.set(Some(pid));
            let target = vfe_down(ev).unwrap_or_else(|| untrack(|| val_down.get()));
            let _ = cx.set_pointer_capture(cx.current_target());
            apply_down(target, false);
        }),
    }));

    let ap_move = Rc::clone(&active_pointer);
    let cp_move = Rc::clone(&captured_pointer);
    let reset_move = reset_snapshot_idle.clone();
    let vfe_move = value_from_event.clone();
    let apply_move = apply_value.clone();
    let finish_move = finish_drag.clone();
    mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
        event: InteractionEvent::PointerMove,
        listener: Rc::new(move |cx| {
            let dis = untrack(|| disabled_copy.get());
            let (abort, was_active) = abort_if_inactive_or_disabled(cx, dis, &ap_move, &cp_move);
            if abort {
                if was_active {
                    reset_move(dis);
                }
                return;
            }
            let ev = cx.event();
            if !ev.is_capture() && (ev.pointer_buttons() & 1) == 0 {
                if cp_move.get() == Some(ev.pointer_id()) {
                    cp_move.set(None);
                }
                let _ = cx.release_pointer_capture(cx.current_target());
                finish_move(None);
                return;
            }
            if let Some(target) = vfe_move(ev) {
                apply_move(target, false);
            }
        }),
    }));

    let ap_up = Rc::clone(&active_pointer);
    let cp_up = Rc::clone(&captured_pointer);
    let reset_up = reset_snapshot_idle.clone();
    let vfe_up = value_from_event.clone();
    let finish_up = finish_drag.clone();
    mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
        event: InteractionEvent::PointerUp,
        listener: Rc::new(move |cx| {
            if cx.event().pointer_button() != 0 {
                return;
            }
            let dis = untrack(|| disabled_copy.get());
            let (abort, was_active) = abort_if_inactive_or_disabled(cx, dis, &ap_up, &cp_up);
            if abort {
                if was_active {
                    reset_up(dis);
                }
                return;
            }
            let ev = cx.event();
            if cp_up.get() == Some(ev.pointer_id()) {
                cp_up.set(None);
            }
            let final_val = vfe_up(ev);
            let _ = cx.release_pointer_capture(cx.current_target());
            finish_up(final_val);
        }),
    }));

    let ap_cancel = Rc::clone(&active_pointer);
    let cp_cancel = Rc::clone(&captured_pointer);
    let reset_cancel = reset_snapshot_idle.clone();
    let finish_cancel = finish_drag.clone();
    mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
        event: InteractionEvent::PointerCancel,
        listener: Rc::new(move |cx| {
            let dis = untrack(|| disabled_copy.get());
            let (abort, was_active) =
                abort_if_inactive_or_disabled(cx, dis, &ap_cancel, &cp_cancel);
            if abort {
                if was_active {
                    reset_cancel(dis);
                }
                return;
            }
            if cp_cancel.get() == Some(cx.event().pointer_id()) {
                cp_cancel.set(None);
            }
            let _ = cx.release_pointer_capture(cx.current_target());
            finish_cancel(None);
        }),
    }));

    let ap_lost = Rc::clone(&active_pointer);
    let cp_lost = Rc::clone(&captured_pointer);
    let reset_lost = reset_snapshot_idle;
    let finish_lost = finish_drag;
    mods.push(AnyModifier::new(TypedEventModifier::<Interaction> {
        event: InteractionEvent::LostPointerCapture,
        listener: Rc::new(move |cx| {
            if cp_lost.get() == Some(cx.event().pointer_id()) {
                cp_lost.set(None);
            }
            let dis = untrack(|| disabled_copy.get());
            let (abort, was_active) = abort_if_inactive_or_disabled(cx, dis, &ap_lost, &cp_lost);
            if abort {
                if was_active {
                    reset_lost(dis);
                }
                return;
            }
            finish_lost(None);
        }),
    }));

    mods.extend_list(with);

    let aria = AriaProps::new()
        .role(AriaRole::Slider)
        .orientation(move || {
            Some(match orientation_copy.get() {
                Orientation::Horizontal => AriaOrientation::Horizontal,
                Orientation::Vertical => AriaOrientation::Vertical,
            })
        })
        .label(accessibility_label)
        .labelled_by(aria_labelledby)
        .described_by(aria_describedby)
        .value_min(move || Some(range_now().min() as f32))
        .value_max(move || Some(range_now().max() as f32))
        .value_now(move || Some(snapshot.get().value as f32))
        .value_text(OptTextProp::Derived(Box::new(move || value_text_copy.get())));

    let apply_a11y = apply_value.clone();
    let apply_key = apply_value;
    let mut node = Node::new()
        .debug_id(OptTextProp::Derived(Box::new(move || {
            id.get()
                .filter(|s| !s.is_empty())
                .map(|s| Cow::Owned(s.into_owned()))
        })))
        .test_id(test_id)
        .data_slot("slider-root")
        .aria(aria)
        .class(class)
        .with(mods)
        .on_custom("setnumericvalue", move |cx| {
            if !untrack(|| disabled_copy.get())
                && let Some(v) = parse_custom_f64(cx.event())
            {
                apply_a11y(v, true);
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
            let is_vertical = untrack(|| orientation_copy.get()) == Orientation::Vertical;
            let is_rtl = untrack(is_rtl_now);
            let ps = untrack(|| page_steps_copy.get());
            let Some(action) = parse_slider_key(ev.key(), is_vertical, is_rtl, ps) else {
                return;
            };
            cx.prevent_default();
            cx.stop_propagation();
            let range = untrack(range_now);
            let cur = untrack(|| range.quantize(val_sig.get()));
            let next = match action {
                SliderKeyStep::Steps(d) => range.step_by(cur, d),
                SliderKeyStep::ToMin => range.min(),
                SliderKeyStep::ToMax => range.max(),
            };
            apply_key(next, true);
        });

    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Unstyled slider track element (`data-slot="slider-track"`).
#[component]
pub fn Track(
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let nv_copy = nv_style.into_copy();
    let mut node = Node::new()
        .data_slot("slider-track")
        .class(class)
        .with(with);
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node.child(children)
}

/// Unstyled active fill range element (`data-slot="slider-range"`).
#[component]
pub fn Range(
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let nv_copy = nv_style.into_copy();
    let mut node = Node::new()
        .data_slot("slider-range")
        .class(class)
        .with(with);
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node
}

/// Unstyled slider thumb element (`data-slot="slider-thumb"`).
#[component]
pub fn Thumb(
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let nv_copy = nv_style.into_copy();
    let mut node = Node::new()
        .data_slot("slider-thumb")
        .class(class)
        .with(with);
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node
}
