//! Unstyled compound PinInput / OTP primitive (`pin_input::{Root, Group, Separator, Slot,
//! PinInputState, PinInputStatus, PinInputContext, PinInputSlotContext, use_pin_input,
//! use_pin_input_slot}`).
//!
//! Backed by a single focusable native `nv.text_input` overlaying the visual slots with
//! `opacity: 0` so native taps summon mobile soft keyboards, SMS OTP autofill
//! (`AutofillHint::OneTimeCode`), and multi-character clipboard paste splitting reach
//! [`PinInputState`] directly without duplicate Tab stops.

mod attrs;
mod context;
mod state;

use std::borrow::Cow;
use std::collections::VecDeque;

use nativeview_abi::InteractionEvent;
use nativeview_reactive::{
    create_effect, on_cleanup, provide_context, untrack, Callback, LocalSignal, StoredValue,
};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaRole, Interaction, Overflow};
use nativeview_text_input::{
    AutofillHint, InputMode, TextInput as TextInputTable, TextInputEvent, TextInputValue,
};
use nativeview_view::{
    component, table_effect, table_value, use_node_rect, use_node_ref, use_style_env, AnyModifier,
    AnyView, AriaProps, LeafNode, ModifierList, Node, OptProp, OptTextProp, Prop, Text, View,
};

use crate::id::use_instance_id;

pub use context::{use_pin_input, use_pin_input_slot, PinInputContext, PinInputSlotContext};
pub use state::{PinInputState, PinInputStatus};

use attrs::{group_data_attrs, root_data_attrs, slot_data_attrs};

/// Root provider managing OTP / PIN slots, controlled/uncontrolled value sync, ARIA state, and a
/// single focusable `nv.text_input` covering the visual slots (`opacity: 0`, `inset: 0`) so native
/// taps summon soft keyboards and paste splitting reaches [`PinInputState`] directly.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Root(
    #[prop(default = 6)] length: usize,
    #[prop(default = true)] numeric_only: bool,
    #[prop(default = false)] mask: bool,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default = false)] read_only: Prop<bool>,
    #[prop(default)] value: OptTextProp,
    #[prop(default)] default_value: OptTextProp,
    #[prop(default)] status: Prop<PinInputStatus>,
    #[prop(default = false)] invalid: Prop<bool>,
    #[prop(default = false)] autofocus: Prop<bool>,
    #[prop(optional, strip_option, into)] on_value_change: Option<Callback<String>>,
    #[prop(optional, strip_option, into)] on_complete: Option<Callback<String>>,
    #[prop(optional, strip_option, into)] on_focus: Option<Callback<()>>,
    #[prop(optional, strip_option, into)] on_blur: Option<Callback<()>>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] aria_labelledby: OptTextProp,
    #[prop(default)] aria_describedby: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let value_copy = value.into_copy();
    let dis_copy = disabled.into_copy();
    let ro_copy = read_only.into_copy();
    let status_copy = status.into_copy();
    let inv_copy = invalid.into_copy();
    let autofocus_copy = autofocus.into_copy();
    let nv_copy = nv_style.into_copy();
    let tid_copy = test_id.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let labelledby_copy = aria_labelledby.into_copy();
    let describedby_copy = aria_describedby.into_copy();

    let mut initial = PinInputState::new(length, numeric_only);
    if let Some(ext) = untrack(|| value_copy.get()) {
        initial.set_value(&ext);
    } else if let Some(def) = untrack(|| default_value.get()) {
        initial.set_value(&def);
    }
    let resolved_len = initial.len();
    let initial_completed = initial.is_complete().then(|| initial.value());

    let state = LocalSignal::new(initial);
    let value_gen = LocalSignal::new(0u32);
    let change_rev = LocalSignal::new(0u32);
    let last_direction = LocalSignal::new(0i8);
    let focused = LocalSignal::new(false);
    let initial_autofocus = untrack(|| autofocus_copy.get());
    let focus_requested = LocalSignal::new(initial_autofocus);
    let focus_seq = LocalSignal::new(u32::from(initial_autofocus));
    let is_rtl = LocalSignal::new(untrack(|| use_style_env().is_rtl));

    let explicit = untrack(|| id.get()).map(Cow::into_owned);
    let base_id = use_instance_id("nv-pin-input", explicit.as_deref());
    let input_id = format!("{base_id}-input");
    let input_ref = use_node_ref();
    let input_rect = use_node_rect(input_ref);

    let ctx = PinInputContext {
        state,
        value_gen,
        change_rev,
        last_direction,
        focused,
        focus_requested,
        focus_seq,
        pending_reentrant_focus: StoredValue::new(false),
        pointer_down_hit: StoredValue::new(false),
        select_all_armed: StoredValue::new(false),
        is_rtl,
        input_id: StoredValue::new(input_id.clone()),
        input_ref,
        input_rect,
        slot_rects: StoredValue::new(vec![None; resolved_len]),
        length: resolved_len,
        mask,
        disabled: dis_copy,
        read_only: ro_copy,
        status: status_copy,
        invalid: inv_copy,
        on_change: on_value_change,
        on_complete,
        on_focus,
        on_blur,
        last_completed: StoredValue::new(initial_completed),
        pending_key_deletes: StoredValue::new(VecDeque::new()),
    };
    provide_context(ctx);

    // Keep RTL direction synchronized with the enclosing ScopedTheme / ambient Locale.
    create_effect(move || {
        is_rtl.set_if_changed(use_style_env().is_rtl);
    });

    // Reactively drive focus requests when declarative `autofocus` transitions `false -> true`.
    if autofocus_copy.is_reactive() {
        let prev_af = std::cell::Cell::new(initial_autofocus);
        create_effect(move || {
            let cur_af = autofocus_copy.get();
            let was_af = prev_af.replace(cur_af);
            if cur_af && !was_af {
                ctx.request_focus();
            } else if !cur_af && was_af {
                focus_requested.set_if_changed(false);
            }
        });
    }

    // Controlled `value` synchronization without echoing `on_value_change` / `on_complete`.
    if value_copy.is_reactive() {
        create_effect(move || {
            if let Some(ext) = value_copy.get() {
                ctx.sync_external_value(&ext);
            }
        });
    }

    let input_tid = untrack(|| tid_copy.get()).map(|t| Cow::Owned(format!("{t}-input")));
    let input_row = Prop::Derived(Box::new(move || TextInputValue {
        value: state.with(PinInputState::value),
        value_gen: value_gen.get(),
        read_only: dis_copy.get() || ro_copy.get(),
        secure: mask,
        input_mode: if numeric_only {
            InputMode::Numeric
        } else {
            InputMode::Text
        },
        autofill: Some(AutofillHint::OneTimeCode),
        ..TextInputValue::default()
    }));

    let mut input_mods = ModifierList::new();
    let input_inter = Prop::Derived(Box::new(move || {
        let dis = dis_copy.get();
        let af = !dis && focus_requested.get();
        let seq = focus_seq.get();
        (dis, af, seq)
    }));
    input_mods.push(AnyModifier::new(table_effect(
        input_inter,
        move |tx, node, &(dis, af, _seq): &(bool, bool, u32)| {
            tx.edit::<Interaction>(node)
                .focusable(!dis)
                .disabled(dis)
                .autofocus(af)
                .captures_text_keys(true);
        },
    )));
    input_mods.push(table_value::<TextInputValue, _>(input_row));

    let hidden_input = LeafNode::new()
        .node_ref(input_ref)
        .debug_id(input_id)
        .test_id(OptTextProp::Static(input_tid))
        .data_slot("pin-input-input")
        .aria(
            AriaProps::new()
                .role(AriaRole::TextBox)
                .label(OptTextProp::Derived(Box::new(move || a11y_copy.get())))
                .labelled_by(OptTextProp::Derived(Box::new(move || labelledby_copy.get())))
                .described_by(OptTextProp::Derived(Box::new(move || describedby_copy.get())))
                .invalid(move || inv_copy.get() || status_copy.get() == PinInputStatus::Error)
                .busy(move || status_copy.get() == PinInputStatus::Verifying)
                .read_only(move || ro_copy.get()),
        )
        .style(
            TypedStyle::new()
                .position_absolute()
                .inset_top_px(0.0)
                .inset_right_px(0.0)
                .inset_bottom_px(0.0)
                .inset_left_px(0.0)
                .opacity(0.0)
                .overflow(Overflow::Hidden),
        )
        .with(input_mods)
        .on_pointer(InteractionEvent::PointerDown, move |cx| {
            if cx.event().pointer_button() == 0 {
                ctx.handle_input_pointer(cx.event());
            }
        })
        .on_press(move |cx| {
            ctx.handle_input_press(cx.event());
        })
        .on_event::<TextInputTable>(TextInputEvent::Change, move |cx| {
            ctx.handle_text_change(cx.event().text());
        })
        .on_focus(move |_| {
            ctx.on_input_focus();
        })
        .on_blur(move |_| {
            ctx.mark_blurred();
        })
        .on_key(InteractionEvent::KeyDown, move |cx| {
            if untrack(|| ctx.disabled.get()) {
                return;
            }
            let ev = cx.event();
            let key = ev.key();
            if ev.meta() || ev.ctrl() || ev.alt() {
                ctx.clear_pending_deletes();
                let primary = (ev.meta() || ev.ctrl()) && !ev.alt();
                if primary && key.eq_ignore_ascii_case("a") {
                    ctx.arm_select_all(true);
                } else if !(primary && key.eq_ignore_ascii_case("c")) {
                    ctx.arm_select_all(false);
                }
                return;
            }
            if matches!(
                key,
                "Backspace" | "Delete" | "ArrowLeft" | "ArrowRight" | "Home" | "End"
            ) {
                cx.prevent_default();
                cx.stop_propagation();
            } else if !matches!(key, "Tab" | "Escape") {
                cx.stop_propagation();
            }
            ctx.handle_key_down(key);
        });

    let mut mods = ModifierList::new();
    let dis_prop = Prop::Derived(Box::new(move || dis_copy.get()));
    mods.push(AnyModifier::new(table_effect(
        dis_prop,
        move |tx, node, d: &bool| {
            tx.edit::<Interaction>(node).disabled(*d);
        },
    )));
    mods.extend_list(root_data_attrs(ctx));
    mods.extend_list(with);

    Node::new()
        .test_id(move || tid_copy.get())
        .data_slot("pin-input-root")
        .aria(
            AriaProps::new()
                .role(AriaRole::Group)
                .label(OptTextProp::Derived(Box::new(move || a11y_copy.get())))
                .labelled_by(OptTextProp::Derived(Box::new(move || labelledby_copy.get())))
                .described_by(OptTextProp::Derived(Box::new(move || describedby_copy.get()))),
        )
        .class(class)
        .style(move || {
            TypedStyle::new()
                .position_relative()
                .merge_opt(nv_copy.get().as_ref())
        })
        .with(mods)
        .child(children)
        .child(hidden_input)
}

/// Visual slot group container spanning the half-open slot range `start..end` inside a [`Root`]
/// PinInput (`data-slot="pin-input-group"`).
///
/// Under `web-html`, emits reactive `data-active`, `data-filled`, `data-status`, `data-invalid`,
/// `data-disabled`, and `data-readonly` attributes.
#[component]
pub fn Group(
    start: usize,
    end: usize,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    children: AnyView,
) -> impl View {
    let ctx = use_pin_input();
    let nv_copy = nv_style.into_copy();

    let mut mods = ModifierList::new();
    if let Some(c) = ctx {
        mods.extend_list(group_data_attrs(c, start, end));
    }
    mods.extend_list(with);

    let mut node = Node::new()
        .test_id(test_id)
        .data_slot("pin-input-group")
        .class(class)
        .with(mods)
        .child(children);
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node
}

/// Decorative separator between PIN / OTP slot groups (`data-slot="pin-input-separator"`,
/// `aria-hidden="true"`).
#[component]
pub fn Separator(
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(optional, strip_option)] children: Option<AnyView>,
) -> impl View {
    let nv_copy = nv_style.into_copy();
    let mut node = Node::new()
        .test_id(test_id)
        .data_slot("pin-input-separator")
        .aria(AriaProps::new().hidden(true))
        .class(class)
        .with(with);
    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    if let Some(ch) = children {
        node = node.child(ch);
    }
    node
}

/// Individual character slot at `index` inside a [`Root`] PinInput (`data-slot="pin-input-slot"`).
///
/// Provides [`PinInputSlotContext`] to custom `children` (falling back to a default [`Text`] child
/// when `children` is `None`). Under `web-html`, emits reactive `data-active`, `data-filled`,
/// `data-invalid`, `data-status`, `data-disabled`, `data-readonly`, and `data-complete`
/// attributes. Pressing the slot focuses `index` and routes focus to the backing `nv.text_input`
/// (unless disabled).
#[component]
pub fn Slot(
    index: usize,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(optional, strip_option)] children: Option<AnyView>,
) -> impl View {
    let ctx = use_pin_input();
    let nv_copy = nv_style.into_copy();
    let slot_ref = use_node_ref();
    let slot_rect = use_node_rect(slot_ref);
    if let Some(c) = ctx {
        c.register_slot_rect(index, slot_rect);
        on_cleanup(move || {
            c.unregister_slot_rect(index, slot_rect);
        });
    }
    provide_context(PinInputSlotContext::new(ctx, index));

    let mut mods = ModifierList::new();
    mods.push(AnyModifier::new(nativeview_view::table_fn(|tx, node| {
        tx.edit::<Interaction>(node).keep_focus_on_press(true);
    })));
    if let Some(c) = ctx {
        mods.extend_list(slot_data_attrs(c, index));
    }
    mods.extend_list(with);

    let mut node = Node::new()
        .node_ref(slot_ref)
        .test_id(test_id)
        .data_slot("pin-input-slot")
        .class(class)
        .with(mods)
        .on_press(move |cx| {
            if let Some(c) = ctx
                && !untrack(|| c.disabled.get())
            {
                c.reset_input_transient();
                c.state.with_mut(|s| s.focus(index));
                c.mark_focused();
                c.request_focus();
                if let Some(input_node) = c.input_ref.peek() {
                    let surface = cx.event().surface();
                    let ts = cx.event().timestamp();
                    c.pending_reentrant_focus.set(true);
                    cx.reentrant_buf().push_focus(surface, input_node, ts);
                }
            }
        });

    if let Some(custom) = children {
        node = node.child(custom);
    } else {
        node = node.child(Text(move || {
            ctx.and_then(|c| {
                c.slot(index)
                    .map(|ch| if c.mask() { "•".to_owned() } else { ch.to_string() })
            })
            .unwrap_or_default()
        }));
    }

    if nv_copy.is_reactive() || untrack(|| nv_copy.get().is_some()) {
        node = node.style(move || nv_copy.get().unwrap_or_default());
    }
    node
}

#[cfg(test)]
mod state_tests;
#[cfg(test)]
mod tests;
