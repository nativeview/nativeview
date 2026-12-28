//! Accessible press-and-hold [`HoldToConfirm`] button with pointer capture & keyboard
//! (`Space`/`Enter`) hold progress fill, modifier-safe early-release cancellation, reduced-motion
//! linear fallback, declarative haptics, and throttled live-region progress announcements.

use std::borrow::Cow;
use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{Callback, LocalSignal, Task, create_effect, on_cleanup, untrack};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::LayoutDirection;
use nativeview_tables::tables::{AriaLive, AriaRole, Display, Overflow};
use nativeview_view::{
    AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, Text, TextProp, View,
    component,
};

use crate::parts::{
    HoldKey, HoldPhase, HoldReleaseOutcome, HoldSource, HoldToConfirmSize, HoldToConfirmState,
    HoldToConfirmVariant, InteractionProps, PressHapticProp, ReducedMotion,
    hold_to_confirm_haptic_mod, now_ms, sleep_ms, use_is_rtl, use_trait,
};
use crate::recipes::{
    HoldToConfirmRecipe, HoldToConfirmRecipeProps, HoldToConfirmSlots, merge_slot_and_class,
    try_use_recipe_theme,
};

#[inline]
fn is_pointer_out_of_bounds(ev: &nativeview_abi::ValidatedEvent<'_>) -> bool {
    ev.target_norm_x()
        .is_some_and(|x| !(0.0..=1.0).contains(&x))
        || ev
            .target_norm_y()
            .is_some_and(|y| !(0.0..=1.0).contains(&y))
}

/// Press-and-hold confirmation control requiring the user to hold primary pointer or
/// `Space`/`Enter` for `duration_ms` before invoking `on_confirm`.
///
/// Leaving bounds, releasing outside bounds, releasing early (even if modifier keys change
/// mid-hold), pressing `Escape`, losing focus or pointer capture, or disabling before threshold
/// cancels cleanly and invokes `on_cancel`. Under [`ReducedMotion`], progress renders as a calm
/// linear fill without press-scale animation.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn HoldToConfirm(
    #[prop(default = "Hold to confirm")] label: TextProp,
    #[prop(default)] holding_label: OptTextProp,
    #[prop(default)] confirmed_label: OptTextProp,
    #[prop(default = 1200u32)] duration_ms: Prop<u32>,
    #[prop(default)] variant: Prop<HoldToConfirmVariant>,
    #[prop(default)] size: Prop<HoldToConfirmSize>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] direction: OptProp<LayoutDirection>,
    #[prop(default)] haptic: OptProp<PressHapticProp>,
    #[prop(optional, strip_option, into)] on_confirm: Option<Callback<()>>,
    #[prop(optional, strip_option, into)] on_cancel: Option<Callback<()>>,
    #[prop(optional, strip_option, into)] on_progress: Option<Callback<f32>>,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] aria_describedby: OptTextProp,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: HoldToConfirmSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(default = AnyView::empty())] children: AnyView,
) -> impl View {
    let label_copy = label.into_copy();
    let holding_label_copy = holding_label.into_copy();
    let confirmed_label_copy = confirmed_label.into_copy();
    let duration_copy = duration_ms.into_copy();
    let variant_copy = variant.into_copy();
    let size_copy = size.into_copy();
    let disabled_copy = disabled.into_copy();
    let direction_copy = direction.into_copy();
    let haptic_copy = haptic.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let desc_copy = aria_describedby.into_copy();
    let class_copy = class.into_copy();
    let nv_style_copy = nv_style.into_copy();
    let recipe_theme = try_use_recipe_theme();
    let HoldToConfirmSlots {
        root: slot_root,
        fill: slot_fill,
        label: slot_label,
    } = slots;

    let state = LocalSignal::new(HoldToConfirmState::new());
    let live_message = LocalSignal::new(String::new());
    let timer_task: LocalSignal<Option<Task>> = LocalSignal::new(None);
    let generation = Rc::new(Cell::new(0u64));

    let stop_timer = move || {
        if let Some(task) = timer_task.try_write(Option::take).ok().flatten() {
            task.cancel();
        }
    };

    on_cleanup(move || {
        stop_timer();
    });

    let cancel_hold = {
        let generation = Rc::clone(&generation);
        move || {
            generation.set(generation.get().wrapping_add(1));
            stop_timer();
            let mut cancelled = false;
            let _ = state.try_write(|s| {
                cancelled = s.cancel();
            });
            if cancelled {
                let _ = live_message.try_set("Cancelled".to_owned());
                if let Some(cb) = on_progress {
                    let _ = cb.try_call(0.0);
                }
                if let Some(cb) = on_cancel {
                    let _ = cb.try_call(());
                }
            }
        }
    };

    let interrupt_source = {
        let generation = Rc::clone(&generation);
        move |source: HoldSource| {
            let mut cancelled = false;
            let mut touched = false;
            let _ = state.try_write(|s| {
                touched = s.owner() == Some(source);
                cancelled = s.interrupt_source(source);
            });
            if touched {
                generation.set(generation.get().wrapping_add(1));
                stop_timer();
                if let Some(cb) = on_progress {
                    let _ = cb.try_call(0.0);
                }
            }
            if cancelled {
                let _ = live_message.try_set("Cancelled".to_owned());
                if let Some(cb) = on_cancel {
                    let _ = cb.try_call(());
                }
            }
        }
    };

    let interrupt_any = {
        let generation = Rc::clone(&generation);
        move || {
            let mut cancelled = false;
            let mut touched = false;
            let _ = state.try_write(|s| {
                touched = s.phase() != HoldPhase::Idle;
                cancelled = s.interrupt_any();
            });
            if touched {
                generation.set(generation.get().wrapping_add(1));
                stop_timer();
                if let Some(cb) = on_progress {
                    let _ = cb.try_call(0.0);
                }
            }
            if cancelled {
                let _ = live_message.try_set("Cancelled".to_owned());
                if let Some(cb) = on_cancel {
                    let _ = cb.try_call(());
                }
            }
        }
    };

    // Centralized completion + timer teardown shared across timer ticks, keyboard repeats, and
    // deadline-edge releases so `Confirmed` never keeps a live timer running.
    let finish_confirmed = {
        let generation = Rc::clone(&generation);
        move || {
            generation.set(generation.get().wrapping_add(1));
            stop_timer();
            let _ = live_message.try_set("Confirmed".to_owned());
            if let Some(cb) = on_progress {
                let _ = cb.try_call(1.0);
            }
            if let Some(cb) = on_confirm {
                let _ = cb.try_call(());
            }
        }
    };

    let release_source = {
        let generation = Rc::clone(&generation);
        let cancel_on_disabled = cancel_hold.clone();
        let finish_confirmed = finish_confirmed.clone();
        move |source: HoldSource| {
            if untrack(|| disabled_copy.get()) {
                cancel_on_disabled();
                let _ = state.try_write(HoldToConfirmState::reset);
                return;
            }
            let dur = untrack(|| duration_copy.get());
            let mut outcome = HoldReleaseOutcome::Ignored;
            let _ = state.try_write(|s| {
                outcome = s.finish_or_cancel(source, now_ms(), dur);
            });
            match outcome {
                HoldReleaseOutcome::Completed => finish_confirmed(),
                HoldReleaseOutcome::Cancelled => {
                    generation.set(generation.get().wrapping_add(1));
                    stop_timer();
                    let _ = live_message.try_set("Cancelled".to_owned());
                    if let Some(cb) = on_progress {
                        let _ = cb.try_call(0.0);
                    }
                    if let Some(cb) = on_cancel {
                        let _ = cb.try_call(());
                    }
                }
                HoldReleaseOutcome::Rearmed => {
                    generation.set(generation.get().wrapping_add(1));
                    stop_timer();
                    if let Some(cb) = on_progress {
                        let _ = cb.try_call(0.0);
                    }
                }
                HoldReleaseOutcome::Ignored => {}
            }
        }
    };

    {
        let cancel_on_disable = cancel_hold.clone();
        create_effect(move || {
            if disabled_copy.get() {
                cancel_on_disable();
                let _ = state.try_write(HoldToConfirmState::reset);
            }
        });
    }

    let step_hold = {
        let cancel_on_disabled = cancel_hold.clone();
        move |now: f64| -> bool {
            if untrack(|| disabled_copy.get()) {
                cancel_on_disabled();
                let _ = state.try_write(HoldToConfirmState::reset);
                return true;
            }
            let dur = untrack(|| duration_copy.get());
            let mut completed = false;
            let mut prog = 0.0f32;
            let mut prev_bucket = 0u8;
            let mut next_bucket = 0u8;
            let mut was_holding = false;
            let _ = state.try_write(|s| {
                was_holding = matches!(s.phase(), HoldPhase::Holding(_));
                if was_holding {
                    prev_bucket = s.announced_bucket();
                    completed = s.tick(now, dur);
                    prog = s.progress();
                    next_bucket = s.announced_bucket();
                }
            });
            if !was_holding {
                return true;
            }
            if completed {
                finish_confirmed();
                return true;
            }
            if let Some(cb) = on_progress {
                let _ = cb.try_call(prog);
            }
            if next_bucket > prev_bucket && next_bucket > 0 {
                let _ = live_message.try_set(format!("Holding {next_bucket}%"));
            }
            false
        }
    };

    let begin_hold = {
        let generation = Rc::clone(&generation);
        let step_timer = step_hold.clone();
        move |source: HoldSource| {
            if untrack(|| disabled_copy.get()) {
                return;
            }
            let now = now_ms();
            let mut started = false;
            let _ = state.try_write(|s| {
                started = s.start(now, source);
            });
            if !started {
                return;
            }
            let _ = live_message.try_set("Holding".to_owned());
            if let Some(cb) = on_progress {
                let _ = cb.try_call(0.0);
            }
            let my_gen = generation.get().wrapping_add(1);
            generation.set(my_gen);
            stop_timer();
            let gen_ref = Rc::clone(&generation);
            let step_async = step_timer.clone();
            let handle = nativeview_reactive::spawn(async move {
                loop {
                    sleep_ms(16).await;
                    if gen_ref.get() != my_gen {
                        break;
                    }
                    if step_async(now_ms()) {
                        break;
                    }
                }
                let _ = timer_task.try_write(|slot| {
                    if gen_ref.get() == my_gen {
                        slot.take();
                    }
                });
            });
            let _ = timer_task.try_write(|slot| *slot = handle);
        }
    };

    let resolve_slots = move || {
        let snap = state.get();
        let props = HoldToConfirmRecipeProps {
            variant: variant_copy.get(),
            size: size_copy.get(),
            holding: matches!(snap.phase(), HoldPhase::Holding(_)),
            confirmed: snap.phase() == HoldPhase::Confirmed,
            disabled: disabled_copy.get(),
        };
        match recipe_theme {
            Some(rt_sig) => rt_sig.with(|rt| rt.resolve_hold_to_confirm(&props)),
            None => HoldToConfirmRecipe.resolve_slots(&props),
        }
    };

    let mut mods = hold_to_confirm_haptic_mod(haptic_copy);
    mods.extend_list(with);

    let fill_layer = Node::new()
        .data_slot("hold-to-confirm-fill")
        .aria(AriaProps::new().hidden(true))
        .class(move || resolve_slots().fill.merge(slot_fill.clone()))
        .style(move || {
            let pct = (state.get().progress() * 100.0).clamp(0.0, 100.0);
            if pct <= 0.0 {
                TypedStyle::new().display(Display::None)
            } else {
                let is_rtl = use_is_rtl(direction_copy.get());
                let base = TypedStyle::new()
                    .inset_top_px(0.0)
                    .inset_bottom_px(0.0)
                    .width_pct(pct)
                    .opacity(0.32);
                if is_rtl {
                    base.inset_right_px(0.0)
                } else {
                    base.inset_left_px(0.0)
                }
            }
        });

    let text_view = Text(move || match state.get().phase() {
        HoldPhase::Holding(_) => holding_label_copy.get().unwrap_or_else(|| label_copy.get()),
        HoldPhase::Confirmed => confirmed_label_copy
            .get()
            .unwrap_or_else(|| label_copy.get()),
        HoldPhase::Idle => label_copy.get(),
    })
    .data_slot("hold-to-confirm-label")
    .class(move || resolve_slots().label.merge(slot_label.clone()));

    let live_region = Node::new()
        .data_slot("hold-to-confirm-status")
        .aria(
            AriaProps::new()
                .role(AriaRole::Status)
                .live(AriaLive::Polite),
        )
        .style(
            TypedStyle::new()
                .position_absolute()
                .width_px(1.0)
                .height_px(1.0)
                .opacity(0.0)
                .overflow(Overflow::Hidden)
                .pointer_events_none(),
        )
        .child(Text(move || Cow::Owned(live_message.get())));

    let extra = (!children.is_empty()).then_some(children);

    let start_ptr = begin_hold.clone();
    let release_ptr = release_source.clone();
    let release_key = release_source;
    let cancel_move = cancel_hold.clone();
    let cancel_up_oob = cancel_hold.clone();
    let cancel_leave = cancel_hold.clone();
    let cancel_esc = cancel_hold;
    let interrupt_cancel = interrupt_source.clone();
    let interrupt_lost_capture = interrupt_source;
    let interrupt_blur = interrupt_any;

    let button_node = Node::new()
        .debug_id(id)
        .test_id(test_id)
        .data_slot("hold-to-confirm")
        .with(mods)
        .with(
            InteractionProps::new()
                .disabled(disabled_copy)
                .focusable(true)
                .tab_index(move || Some(if disabled_copy.get() { -1i16 } else { 0i16 })),
        )
        .aria(
            AriaProps::new()
                .role(AriaRole::Button)
                .busy(move || matches!(state.get().phase(), HoldPhase::Holding(_)))
                .label(OptTextProp::Derived(Box::new(move || {
                    a11y_copy.get().or_else(|| Some(label_copy.get()))
                })))
                .described_by(OptTextProp::Derived(Box::new(move || desc_copy.get()))),
        )
        .class(move || {
            merge_slot_and_class(resolve_slots().root, slot_root.clone(), class_copy.get())
        })
        .style(move || {
            let holding = matches!(state.get().phase(), HoldPhase::Holding(_));
            let reduced = use_trait::<ReducedMotion>();
            let mut st = TypedStyle::new();
            if !disabled_copy.get() {
                st = st.capture_on_primary_down();
            }
            if holding && !reduced {
                st = st.scale(0.98);
            }
            st.merge_opt(nv_style_copy.get().as_ref())
        })
        .on_pointer(InteractionEvent::PointerDown, move |cx| {
            let ev = cx.event();
            if ev.pointer_button() == 0 {
                start_ptr(HoldSource::Pointer(ev.pointer_id()));
            }
        })
        .on_pointer(InteractionEvent::PointerMove, move |cx| {
            let ev = cx.event();
            if untrack(|| state.get().active_source()) == Some(HoldSource::Pointer(ev.pointer_id()))
                && is_pointer_out_of_bounds(ev)
            {
                cancel_move();
            }
        })
        .on_pointer(InteractionEvent::PointerUp, move |cx| {
            let ev = cx.event();
            let src = HoldSource::Pointer(ev.pointer_id());
            if untrack(|| state.get().active_source()) == Some(src) && is_pointer_out_of_bounds(ev)
            {
                cancel_up_oob();
            } else {
                release_ptr(src);
            }
        })
        .on_pointer(InteractionEvent::PointerLeave, move |cx| {
            if untrack(|| state.get().active_source())
                == Some(HoldSource::Pointer(cx.event().pointer_id()))
            {
                cancel_leave();
            }
        })
        .on_pointer(InteractionEvent::PointerCancel, move |cx| {
            interrupt_cancel(HoldSource::Pointer(cx.event().pointer_id()));
        })
        .on_pointer(InteractionEvent::LostPointerCapture, move |cx| {
            interrupt_lost_capture(HoldSource::Pointer(cx.event().pointer_id()));
        })
        .on_blur(move |_| {
            interrupt_blur();
        })
        .on_key(InteractionEvent::KeyDown, move |cx| {
            let ev = cx.event();
            if untrack(|| disabled_copy.get()) || ev.is_composing() {
                return;
            }
            if ev.key() == "Escape" {
                if matches!(untrack(|| state.get().phase()), HoldPhase::Holding(_)) {
                    cx.stop_propagation();
                    cancel_esc();
                }
                return;
            }
            let Some(hk) = HoldKey::from_key_code(ev.key(), ev.code()) else {
                return;
            };
            if ev.meta() || ev.ctrl() || ev.alt() {
                return;
            }
            let src = HoldSource::Keyboard(hk);
            let snap = untrack(|| state.get());
            if snap.owner() == Some(src) {
                cx.stop_propagation();
                cx.prevent_default();
                if snap.active_source() == Some(src) {
                    let _ = step_hold(now_ms());
                }
            } else if !ev.shift() && !ev.repeat() {
                cx.stop_propagation();
                cx.prevent_default();
                begin_hold(src);
            }
        })
        .on_key(InteractionEvent::KeyUp, move |cx| {
            let ev = cx.event();
            if let Some(hk) = HoldKey::from_key_code(ev.key(), ev.code()) {
                let src = HoldSource::Keyboard(hk);
                let owner = untrack(|| state.get().owner());
                if owner == Some(src) {
                    cx.stop_propagation();
                    release_key(src);
                }
            }
        })
        .child(fill_layer)
        .child(text_view)
        .child(extra);

    Node::new()
        .style(TypedStyle::new().display(Display::Contents))
        .child(button_node)
        .child(live_region)
}
