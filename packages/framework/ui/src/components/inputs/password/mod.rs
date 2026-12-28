//! Accessible [`PasswordInput`] with a zero-layout-shift reveal toggle (`aria-pressed`,
//! `keep_focus_on_press: true`) that preserves caret/selection across masked and revealed states.

use nativeview_reactive::{Callback, LocalSignal, create_effect, untrack};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle, tw};
use nativeview_tables::tables::{AriaRole, AriaTriState};
use nativeview_view::{
    AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, Text, TextProp, View,
    component, use_controlled_signal,
};

use crate::parts::{
    FieldText, TooltipTriggerContext, apply_tooltip_disabled_pointer_events, field_base_id,
    html_form_control_name_mod, use_tooltip_trigger,
};
use crate::recipes::{
    PasswordInputRecipe, PasswordInputRecipeProps, PasswordInputSlots, merge_slot_and_class,
    try_use_recipe_theme,
};
use crate::{AutofillHint, NativeTextInput, Pressable, TextSelection};

/// Accessible password field with a built-in reveal toggle button that causes **zero layout shift**
/// on toggle and preserves both focus (`keep_focus_on_press`) and caret/selection range.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn PasswordInput(
    #[prop(default)] value: TextProp,
    #[prop(default = 0)] value_gen: Prop<u32>,
    #[prop(default)] revealed: OptProp<bool>,
    #[prop(default = false)] default_revealed: bool,
    #[prop(optional, strip_option, into)] on_revealed_change: Option<Callback<bool>>,
    #[prop(default = "Show")] show_label: TextProp,
    #[prop(default = "Hide")] hide_label: TextProp,
    #[prop(default = "Show password")] toggle_aria_label: TextProp,
    #[prop(default)] name: OptTextProp,
    #[prop(default = false)] required: Prop<bool>,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<String>>,
    #[prop(optional, strip_option, into)] on_selection_change: Option<Callback<TextSelection>>,
    #[prop(optional, strip_option, into)] on_submit: Option<Callback<String>>,
    #[prop(optional, strip_option, into)] on_blur: Option<Callback<()>>,
    #[prop(default)] label: OptTextProp,
    #[prop(default)] placeholder: OptTextProp,
    #[prop(default)] helper_text: OptTextProp,
    #[prop(default)] error: OptTextProp,
    #[prop(default = false)] read_only: Prop<bool>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default = Some(AutofillHint::CurrentPassword))] autocomplete: OptProp<AutofillHint>,
    #[prop(default)] max_length: OptProp<u16>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: PasswordInputSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let tip_ctx = use_tooltip_trigger();
    let revealed_sig = use_controlled_signal(revealed, default_revealed, on_revealed_change);
    let last_selection: LocalSignal<Option<TextSelection>> = LocalSignal::new(None);
    let selection_gen = LocalSignal::new(0u32);

    let id_copy = id.into_copy();
    let tid_copy = test_id.into_copy();
    let label_copy = label.into_copy();
    let helper_copy = helper_text.into_copy();
    let error_copy = error.into_copy();
    let read_only_copy = read_only.into_copy();
    let disabled_copy = disabled.into_copy();
    let a11y_copy = accessibility_label.into_copy();
    let show_lbl_copy = show_label.into_copy();
    let hide_lbl_copy = hide_label.into_copy();
    let toggle_aria_copy = toggle_aria_label.into_copy();
    let class_copy = class.into_copy();
    let prev_revealed = LocalSignal::new(untrack(|| revealed_sig.get()));

    // Restore tracked caret/selection whenever effective revealed state changes (both internal
    // toggle presses and externally controlled `revealed` prop updates).
    create_effect(move || {
        let now_rev = revealed_sig.get();
        let was_rev = prev_revealed.peek();
        if now_rev != was_rev {
            let _ = prev_revealed.try_set(now_rev);
            if untrack(|| last_selection.get()).is_some() {
                let _ = selection_gen.try_write(|g| *g = g.wrapping_add(1));
            }
        }
    });
    let recipe_theme = try_use_recipe_theme();
    let PasswordInputSlots {
        root: slot_root,
        label: slot_label,
        frame: slot_frame,
        field: slot_field,
        toggle: slot_toggle,
        helper: slot_helper,
        error: slot_error,
    } = slots;

    let resolve_slots = move || {
        let props = PasswordInputRecipeProps {
            invalid: error_copy.get().is_some(),
            disabled: disabled_copy.get(),
            read_only: read_only_copy.get(),
            revealed: revealed_sig.get(),
        };
        match recipe_theme {
            Some(sig) => sig.with(|rt| rt.resolve_password_input(&props)),
            None => PasswordInputRecipe.resolve_slots(&props),
        }
    };

    let base_id = field_base_id("nv-password-input", id_copy, tid_copy);
    let field =
        FieldText::new(&base_id, label_copy, a11y_copy).with_messages(helper_copy, error_copy);
    let toggle_tid = format!("{base_id}-toggle");

    let mut ti = NativeTextInput::builder()
        .id(OptTextProp::Derived(Box::new(move || id_copy.get())))
        .test_id(OptTextProp::Derived(Box::new(move || tid_copy.get())))
        .data_slot("password-input-field")
        .class(Prop::Derived(Box::new(move || {
            resolve_slots().field.merge(slot_field.clone())
        })))
        .with(html_form_control_name_mod(name))
        .required(required)
        .value(value)
        .value_gen(value_gen)
        .selection(OptProp::Derived(Box::new(move || last_selection.get())))
        .selection_gen(Prop::Derived(Box::new(move || selection_gen.get())))
        .placeholder(placeholder)
        .secure(Prop::Derived(Box::new(move || !revealed_sig.get())))
        .read_only(read_only_copy)
        .disabled(disabled_copy)
        .autocomplete(autocomplete)
        .max_length(max_length)
        .tab_index(move || Some(if disabled_copy.get() { -1i16 } else { 0i16 }))
        .accessibility_label(field.name())
        .aria_labelledby(field.labelled_by())
        .aria_describedby(field.described_by(None, tip_ctx))
        .aria_invalid(move || error_copy.get().is_some())
        .nv_style(move || {
            apply_tooltip_disabled_pointer_events(TypedStyle::new(), disabled_copy.get(), tip_ctx)
        })
        .on_selection_change(move |sel: TextSelection| {
            let _ = last_selection.try_set(Some(sel));
            if let Some(cb) = on_selection_change
                && !untrack(|| disabled_copy.get())
            {
                let _ = cb.try_call(sel);
            }
        })
        .on_focus({
            let target = Some(base_id.clone());
            move |()| {
                TooltipTriggerContext::notify_focus_target(
                    tip_ctx,
                    untrack(|| disabled_copy.get()),
                    target.clone(),
                );
            }
        })
        .on_blur(move |()| {
            TooltipTriggerContext::notify_blur(tip_ctx);
            if let Some(cb) = on_blur {
                let _ = cb.try_call(());
            }
        });

    if let Some(cb) = on_change {
        ti = ti.on_change(move |next: String| {
            if !untrack(|| disabled_copy.get()) && !untrack(|| read_only_copy.get()) {
                let _ = cb.try_call(next);
            }
        });
    }
    if let Some(cb) = on_submit {
        ti = ti.on_submit(move |next: String| {
            if !untrack(|| disabled_copy.get()) && !untrack(|| read_only_copy.get()) {
                let _ = cb.try_call(next);
            }
        });
    }

    // Reserve identical box metrics for both "Show" and "Hide" states simultaneously using
    // invisible in-flow sizers and an overlaid active label so toggling never shifts layout.
    let sizer_show = Text(move || show_lbl_copy.get())
        .aria(AriaProps::new().hidden(true))
        .class(tw!("opacity-0 pointer-events-none select-none"));
    let sizer_hide = Text(move || hide_lbl_copy.get())
        .aria(AriaProps::new().hidden(true))
        .class(tw!("opacity-0 pointer-events-none select-none"));
    let sizer_stack = Node::new()
        .aria(AriaProps::new().hidden(true))
        .class(tw!(
            "flex flex-col items-center justify-center opacity-0 pointer-events-none select-none"
        ))
        .style(
            TypedStyle::new()
                .height_px(0.0)
                .overflow(nativeview_tables::tables::Overflow::Hidden),
        )
        .child(sizer_hide);

    let active_toggle_label = Node::new()
        .aria(AriaProps::new().hidden(true))
        .class(tw!(
            "absolute inset-0 flex flex-row items-center justify-center pointer-events-none"
        ))
        .child(Text(move || {
            if revealed_sig.get() {
                hide_lbl_copy.get()
            } else {
                show_lbl_copy.get()
            }
        }));

    let toggle_btn = Pressable::builder()
        .test_id(toggle_tid)
        .data_slot("password-input-toggle")
        .aria_role(AriaRole::Button)
        .aria_pressed(OptProp::Derived(Box::new(move || {
            Some(if revealed_sig.get() {
                AriaTriState::True
            } else {
                AriaTriState::False
            })
        })))
        .accessibility_label(OptTextProp::Derived(Box::new(move || {
            Some(toggle_aria_copy.get())
        })))
        .disabled(disabled_copy)
        .keep_focus_on_press(true)
        .class(Prop::Derived(Box::new(move || {
            resolve_slots().toggle.merge(slot_toggle.clone())
        })))
        .on_press(move |()| {
            if untrack(|| disabled_copy.get()) {
                return;
            }
            let next = !untrack(|| revealed_sig.get());
            revealed_sig.set(next);
        })
        .children(AnyView::new((sizer_show, sizer_stack, active_toggle_label)))
        .build();

    let frame = Node::new()
        .data_slot("password-input-frame")
        .class(move || resolve_slots().frame.merge(slot_frame.clone()))
        .child(ti.build())
        .child(toggle_btn);

    let label_view = field.label_view(
        "password-input-label",
        move || resolve_slots().label.merge(slot_label.clone()),
        None,
    );
    let msg_view = field.message_view(
        ["password-input-error", "password-input-helper"],
        move || resolve_slots().error.merge(slot_error.clone()),
        move || resolve_slots().helper.merge(slot_helper.clone()),
    );

    let root_class = Prop::Derived(Box::new(move || {
        merge_slot_and_class(resolve_slots().root, slot_root.clone(), class_copy.get())
    }));

    Node::new()
        .data_slot("password-input-root")
        .with(with)
        .class(root_class)
        .style_opt(nv_style)
        .child(label_view)
        .child(frame)
        .child(msg_view)
}
