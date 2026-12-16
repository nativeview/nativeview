//! Accessible themed text [`Input`] with optional label, helper/error text (`aria-describedby`),
//! `secure`, `multiline`, `read_only`, `disabled`, and explicit focus/error ring styling.

use std::borrow::Cow;

use nativeview_reactive::{untrack, Callback};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaLive, AriaRole};
use nativeview_view::{
    component, AnyView, AriaProps, ModifierList, Node, OptProp, OptTextProp, Prop, Show, Text,
    TextProp, View,
};

#[cfg(feature = "ai")]
use crate::ai::ReplySuggestions;
use crate::components::inputs::suggestions::{
    SuggestionDisplayMode, SuggestionItem, SuggestionRenderContext,
};
use crate::components::inputs::text::{
    AutofillHint, ConversationContext, InputMode, NativeTextInput, TextInputSpans, TextSelection,
};
use crate::components::interactive::use_instance_id;
use crate::components::tooltip::{
    apply_tooltip_disabled_pointer_events, merge_aria_describedby, use_tooltip_trigger,
    TooltipTriggerContext,
};
use crate::recipes::{
    merge_slot_and_class, try_use_recipe_theme, InputRecipe, InputRecipeProps, InputSlots,
};

/// Accessible text input with optional label, helper/error text (`aria-describedby`),
/// `secure`, `multiline`, `read_only`, `disabled`, and explicit focus/error ring styling.
#[component]
#[allow(clippy::too_many_arguments)]
pub fn Input(
    #[prop(default)] value: TextProp,
    #[prop(default = 0)] value_gen: Prop<u32>,
    #[prop(default)] spans: OptProp<TextInputSpans>,
    #[prop(default)] conversation_context: OptProp<ConversationContext>,
    #[prop(default)] suggestion_display_mode: SuggestionDisplayMode,
    #[prop(optional, strip_option, into)] on_suggestion_select: Option<Callback<SuggestionItem>>,
    #[prop(optional, strip_option, into)] render_suggestion: Option<Callback<SuggestionRenderContext, AnyView>>,
    #[prop(default)] selection: OptProp<TextSelection>,
    #[prop(default = 0)] selection_gen: Prop<u32>,
    #[prop(default)] name: OptTextProp,
    #[prop(default)] input_type: OptTextProp,
    #[prop(default = false)] required: Prop<bool>,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<String>>,
    #[prop(optional, strip_option, into)] on_selection_change: Option<Callback<TextSelection>>,
    #[prop(optional, strip_option, into)] on_submit: Option<Callback<String>>,
    #[prop(optional, strip_option, into)] on_blur: Option<Callback<()>>,
    #[prop(default)] label: OptTextProp,
    #[prop(default)] placeholder: OptTextProp,
    #[prop(default)] helper_text: OptTextProp,
    #[prop(default)] error: OptTextProp,
    #[prop(default = false)] secure: Prop<bool>,
    #[prop(default = false)] multiline: Prop<bool>,
    #[prop(default = false)] read_only: Prop<bool>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] autocomplete: OptProp<AutofillHint>,
    #[prop(default)] input_mode: OptProp<InputMode>,
    #[prop(default)] max_length: OptProp<u16>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] accessibility_role: OptProp<AriaRole>,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: InputSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
) -> impl View {
    let tip_ctx = use_tooltip_trigger();

    let id_copy = id.into_copy();
    let tid_copy = test_id.into_copy();
    let id_init = untrack(|| id_copy.get()).map(Cow::into_owned);
    let tid_init = untrack(|| tid_copy.get()).map(Cow::into_owned);
    let base_id = use_instance_id(
        "nv-input",
        id_init
            .as_deref()
            .filter(|s| !s.is_empty())
            .or(tid_init.as_deref()),
    );
    let label_id_str = format!("{base_id}-label");
    let error_id_str = format!("{base_id}-error");
    let helper_id_str = format!("{base_id}-helper");

    let label_copy = label.into_copy();
    let helper_copy = helper_text.into_copy();
    let error_copy = error.into_copy();
    let multiline_copy = multiline.into_copy();
    let secure_copy = secure.into_copy();
    let read_only_copy = read_only.into_copy();
    let disabled_copy = disabled.into_copy();
    let conversation_context_copy = conversation_context.into_copy();
    let a11y_label_copy = accessibility_label.into_copy();
    let class_copy = class.into_copy();
    let recipe_theme = try_use_recipe_theme();
    let InputSlots {
        root: slot_root,
        label: slot_label,
        field: slot_field,
        helper: slot_helper,
        error: slot_error,
    } = slots;

    let resolve_slots = move || {
        let props = InputRecipeProps {
            invalid: error_copy.get().is_some(),
            disabled: disabled_copy.get(),
            read_only: read_only_copy.get(),
            multiline: multiline_copy.get(),
        };
        match recipe_theme {
            Some(sig) => sig.with(|rt| rt.resolve_input(&props)),
            None => InputRecipe.resolve_slots(&props),
        }
    };

    let label_id_for_aria = label_id_str.clone();
    let error_id_for_aria = error_id_str.clone();
    let helper_id_for_aria = helper_id_str.clone();

    let aria_labelledby = OptTextProp::Derived(Box::new(move || {
        label_copy
            .get()
            .map(|_| Cow::Owned(label_id_for_aria.clone()))
    }));
    let merged_described_by = OptTextProp::Derived(Box::new(move || {
        let own = if error_copy.get().is_some() {
            Some(error_id_for_aria.clone())
        } else if helper_copy.get().is_some() {
            Some(helper_id_for_aria.clone())
        } else {
            None
        };
        merge_aria_describedby(own, tip_ctx).map(Cow::Owned)
    }));

    let a11y_label_prop = OptTextProp::Derived(Box::new(move || {
        a11y_label_copy.get().or_else(|| label_copy.get())
    }));

    let mut ti = NativeTextInput::builder()
        .id(OptTextProp::Derived(Box::new(move || id_copy.get())))
        .test_id(OptTextProp::Derived(Box::new(move || tid_copy.get())))
        .data_slot("input-field")
        .class(Prop::Derived(Box::new(move || {
            let resolved = resolve_slots();
            resolved.field.merge(slot_field.clone())
        })))
        .with(crate::components::html_tables::html_form_control_name_mod(
            name,
        ))
        .input_type(input_type)
        .required(required)
        .value(value)
        .value_gen(value_gen)
        .spans(spans)
        .conversation_context(OptProp::Derived(Box::new(move || {
            if secure_copy.get() {
                None
            } else {
                conversation_context_copy.get()
            }
        })))
        .selection(selection)
        .selection_gen(selection_gen)
        .placeholder(placeholder)
        .multiline(multiline_copy)
        .secure(secure_copy)
        .read_only(read_only_copy)
        .disabled(disabled_copy)
        .autocomplete(autocomplete)
        .input_mode(input_mode)
        .max_length(max_length)
        .tab_index(move || Some(if disabled_copy.get() { -1i16 } else { 0i16 }))
        .accessibility_role(accessibility_role)
        .accessibility_label(a11y_label_prop)
        .aria_labelledby(aria_labelledby)
        .aria_describedby(merged_described_by)
        .aria_invalid(move || error_copy.get().is_some())
        .nv_style(move || {
            apply_tooltip_disabled_pointer_events(
                TypedStyle::new(),
                disabled_copy.get(),
                tip_ctx,
            )
        })
        .on_focus(move |()| {
            TooltipTriggerContext::notify_focus(tip_ctx, untrack(|| disabled_copy.get()))
        })
        .on_blur(move |()| {
            TooltipTriggerContext::notify_blur(tip_ctx);
            if let Some(handler) = on_blur {
                let _ = handler.try_call(());
            }
        });

    if let Some(handler) = on_change {
        ti = ti.on_change(move |next: String| {
            if !untrack(|| disabled_copy.get()) && !untrack(|| read_only_copy.get()) {
                let _ = handler.try_call(next);
            }
        });
    }
    if let Some(handler) = on_selection_change {
        ti = ti.on_selection_change(move |sel: TextSelection| {
            if !untrack(|| disabled_copy.get()) {
                let _ = handler.try_call(sel);
            }
        });
    }
    if let Some(handler) = on_submit {
        ti = ti.on_submit(move |next: String| {
            if !untrack(|| disabled_copy.get()) && !untrack(|| read_only_copy.get()) {
                let _ = handler.try_call(next);
            }
        });
    }

    let label_view = Show::new(
        move || label_copy.get().is_some(),
        move || {
            let lid = label_id_str.clone();
            let sl = slot_label.clone();
            Text(move || label_copy.get().unwrap_or(Cow::Borrowed("")))
                .debug_id(lid.clone())
                .test_id(lid)
                .data_slot("input-label")
                .class(move || resolve_slots().label.merge(sl.clone()))
        },
    );

    let err_view = Show::new(
        move || error_copy.get().is_some(),
        move || {
            let eid = error_id_str.clone();
            let se = slot_error.clone();
            Text(move || error_copy.get().unwrap_or(Cow::Borrowed("")))
                .debug_id(eid.clone())
                .test_id(eid)
                .data_slot("input-error")
                .aria(
                    AriaProps::new()
                        .role(AriaRole::Alert)
                        .live(AriaLive::Assertive),
                )
                .class(move || resolve_slots().error.merge(se.clone()))
        },
    )
    .fallback(move || {
        let hid = helper_id_str.clone();
        let sh = slot_helper.clone();
        Show::new(
            move || helper_copy.get().is_some(),
            move || {
                let hid = hid.clone();
                let sh = sh.clone();
                Text(move || helper_copy.get().unwrap_or(Cow::Borrowed("")))
                    .debug_id(hid.clone())
                    .test_id(hid)
                    .data_slot("input-helper")
                    .class(move || resolve_slots().helper.merge(sh.clone()))
            },
        )
    });

    let root_class = Prop::Derived(Box::new(move || {
        merge_slot_and_class(resolve_slots().root, slot_root.clone(), class_copy.get())
    }));

    let root = Node::new()
        .data_slot("input-root")
        .with(with)
        .class(root_class)
        .style_opt(nv_style)
        .child(label_view);

    #[cfg(feature = "ai")]
    let root = {
        let gated_ctx = OptProp::Derived(Box::new(move || {
            if secure_copy.get() || disabled_copy.get() || read_only_copy.get() {
                None
            } else {
                conversation_context_copy.get()
            }
        }));
        let mut bar = ReplySuggestions::builder()
            .context(gated_ctx)
            .display_mode(suggestion_display_mode);
        if let Some(cb) = on_suggestion_select {
            bar = bar.on_select(cb);
        } else if let Some(change_cb) = on_change {
            bar = bar.on_select(move |item: SuggestionItem| {
                if !untrack(|| disabled_copy.get()) && !untrack(|| read_only_copy.get()) {
                    let _ = change_cb.try_call(item.value);
                }
            });
        }
        if let Some(renderer) = render_suggestion {
            bar = bar.render_item(renderer);
        }
        root.child(bar.build())
    };

    #[cfg(not(feature = "ai"))]
    let _ = (suggestion_display_mode, on_suggestion_select, render_suggestion);

    root.child(ti.build()).child(err_view)
}
