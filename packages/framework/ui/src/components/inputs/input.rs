//! Accessible themed text [`Input`] with optional label, helper/error text (`aria-describedby`),
//! `secure`, `multiline`, `read_only`, `disabled`, and explicit focus/error ring styling.

use std::borrow::Cow;
use std::rc::Rc;

use nativeview_primitives::craft::MaxLengthGuard;
use nativeview_reactive::{
    Callback, LocalSignal, create_effect_with_payload_in_scope, current_scope_id, untrack,
};
use nativeview_style::{SlotRecipe, StyleSpec, TypedStyle};
use nativeview_tables::tables::{AriaRole, FocusRequestToken, Interaction};
use nativeview_view::{
    AnyView, ModifierList, Node, OptProp, OptTextProp, Prop, TextProp, View, component,
    use_node_ref, with_mount_cx,
};

use crate::components::inputs::suggestions::{
    SuggestionDisplayMode, SuggestionItem, SuggestionRenderContext,
};
use crate::components::inputs::text::{
    AutofillHint, ConversationContext, InputMode, NativeTextInput, TextInputSpans, TextSelection,
};
use crate::components::tooltip::{
    TooltipTriggerContext, apply_tooltip_disabled_pointer_events, use_tooltip_trigger,
};
use crate::parts::{FieldText, field_base_id, input_ai_suggestions_view};
use crate::recipes::{
    InputRecipe, InputRecipeProps, InputSlots, merge_slot_and_class, try_use_recipe_theme,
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
    #[prop(optional, strip_option, into)] render_suggestion: Option<
        Callback<SuggestionRenderContext, AnyView>,
    >,
    #[prop(default)] selection: OptProp<TextSelection>,
    #[prop(default = 0)] selection_gen: Prop<u32>,
    #[prop(default)] name: OptTextProp,
    #[prop(default)] input_type: OptTextProp,
    #[prop(default = false)] required: Prop<bool>,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<String>>,
    /// Receives a host edit atomically. When supplied, only independent selection moves
    /// go to on_selection_change, so the selection before this edit remains available.
    #[prop(optional, strip_option, into)]
    on_change_with_selection: Option<Callback<(String, Option<TextSelection>)>>,
    #[prop(optional, strip_option, into)] on_selection_change: Option<Callback<TextSelection>>,
    #[prop(optional, strip_option, into)] on_submit: Option<Callback<String>>,
    #[prop(optional, strip_option, into)] on_blur: Option<Callback<()>>,
    #[prop(optional, strip_option, into)] on_composition_start: Option<Callback<String>>,
    #[prop(optional, strip_option, into)] on_composition_end: Option<Callback<String>>,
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
    /// When `true` and `max_length` is set, allows typing past `max_length` during active IME
    /// composition without truncating, then surfaces an actionable length error once committed.
    #[prop(default = false)]
    overflow_tolerant_max_length: Prop<bool>,
    /// When `true`, an enclosing form controller owns overflow-tolerant max-length validation and
    /// surfaces it through `error`, so the input skips its local fallback length error.
    #[prop(default = false)]
    controlled_length_validation: Prop<bool>,
    /// Requests initial or reactive autofocus on the underlying text input.
    #[prop(default = false)]
    autofocus: Prop<bool>,
    /// Monotonic focus-request generation (incrementing reliably re-focuses this input, e.g. on
    /// rejected form submit).
    #[prop(default = 0)]
    focus_request_gen: Prop<u32>,
    /// Whether pressing Return / IME submit on a single-line input blurs it (dismissing the
    /// on-screen keyboard on mobile). Defaults to `true` for search inputs (`input_type: "search"`)
    /// and `false` otherwise when omitted.
    #[prop(default)]
    blur_on_submit: OptProp<bool>,
    /// Monotonic blur-request generation (incrementing clears focus if this input holds focus).
    #[prop(default = 0)]
    blur_request_gen: Prop<u32>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] accessibility_role: OptProp<AriaRole>,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: InputSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    /// Extra modifiers applied directly to the interactive [`NativeTextInput`] leaf (e.g.
    /// `FocusScrollController::register_target`).
    #[prop(default)]
    input_with: ModifierList,
) -> impl View {
    let tip_ctx = use_tooltip_trigger();

    let value_copy = value.into_copy();
    let id_copy = id.into_copy();
    let tid_copy = test_id.into_copy();
    let label_copy = label.into_copy();
    let helper_copy = helper_text.into_copy();
    let error_copy = error.into_copy();
    let multiline_copy = multiline.into_copy();
    let secure_copy = secure.into_copy();
    let read_only_copy = read_only.into_copy();
    let disabled_copy = disabled.into_copy();
    let max_length_copy = max_length.into_copy();
    let overflow_tolerant_copy = overflow_tolerant_max_length.into_copy();
    let controlled_length_copy = controlled_length_validation.into_copy();
    let autofocus_copy = autofocus.into_copy();
    let focus_request_copy = focus_request_gen.into_copy();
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

    let max_len_guard = LocalSignal::new(MaxLengthGuard::new());
    let effective_error = OptTextProp::Derived(Box::new(move || {
        if let Some(err) = error_copy.get() {
            return Some(err);
        }
        if overflow_tolerant_copy.get()
            && !disabled_copy.get()
            && !controlled_length_copy.get()
            && let Some(max) = max_length_copy.get()
        {
            let val = value_copy.get();
            let outcome = max_len_guard
                .get()
                .evaluate_chars(val.as_ref(), usize::from(max));
            let lbl = label_copy.get();
            return outcome
                .to_structured_error(lbl.as_deref().unwrap_or("Field"))
                .map(|se| Cow::Owned(se.announcement()));
        }
        None
    }))
    .into_copy();

    let leaf_ref = use_node_ref();
    let label_focus_seq = LocalSignal::new(0u32);
    let last_focus_pair = LocalSignal::new((0u32, untrack(|| focus_request_copy.get())));
    let scope = current_scope_id();
    create_effect_with_payload_in_scope(scope, move |payload| {
        let pair = (label_focus_seq.get(), focus_request_copy.get());
        if pair == untrack(|| last_focus_pair.get()) || (pair.0 == 0 && pair.1 == 0) {
            return;
        }
        last_focus_pair.set(pair);
        if untrack(|| disabled_copy.get()) {
            return;
        }
        let Some(leaf_node) = leaf_ref.get() else {
            return;
        };
        let _ = with_mount_cx(payload, |cx| {
            if cx.tx.store().is_live(leaf_node) {
                let prev = cx
                    .tx
                    .store()
                    .try_row::<Interaction>(leaf_node)
                    .map_or(FocusRequestToken::None, |i| i.focus_request());
                cx.tx
                    .edit::<Interaction>(leaf_node)
                    .focus_request(prev.next());
            }
        });
    });

    let resolve_slots = move || {
        let props = InputRecipeProps {
            invalid: effective_error.get().is_some(),
            disabled: disabled_copy.get(),
            read_only: read_only_copy.get(),
            multiline: multiline_copy.get(),
            ..InputRecipeProps::default()
        };
        match recipe_theme {
            Some(sig) => sig.with(|rt| rt.resolve_input(&props)),
            None => InputRecipe.resolve_slots(&props),
        }
    };

    let caption_configured = helper_copy.is_reactive()
        || error_copy.is_reactive()
        || untrack(|| helper_copy.get().is_some() || error_copy.get().is_some())
        || overflow_tolerant_copy.is_reactive()
        || untrack(|| overflow_tolerant_copy.get() && max_length_copy.get().is_some());

    let field = FieldText::new(
        &field_base_id("nv-input", id_copy, tid_copy),
        label_copy,
        a11y_label_copy,
    )
    .with_messages(helper_copy, effective_error)
    .reserve_caption_space(caption_configured);

    let mut leaf_mods = ModifierList::new();
    leaf_mods.push(crate::parts::html_form_control_name_mod(name));
    leaf_mods.push(leaf_ref);
    leaf_mods.extend_list(input_with);

    let mut ti = NativeTextInput::builder()
        .id(OptTextProp::Derived(Box::new(move || id_copy.get())))
        .test_id(OptTextProp::Derived(Box::new(move || tid_copy.get())))
        .data_slot("input-field")
        .class(Prop::Derived(Box::new(move || {
            let resolved = resolve_slots();
            resolved.field.merge(slot_field.clone())
        })))
        .with(leaf_mods)
        .input_type(input_type)
        .required(required)
        .value(TextProp::Derived(Box::new(move || value_copy.get())))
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
        .max_length(OptProp::Derived(Box::new(move || {
            if overflow_tolerant_copy.get() {
                None
            } else {
                max_length_copy.get()
            }
        })))
        .autofocus(move || !disabled_copy.get() && autofocus_copy.get())
        .blur_on_submit(blur_on_submit)
        .blur_request_gen(blur_request_gen)
        .tab_index(move || Some(if disabled_copy.get() { -1i16 } else { 0i16 }))
        .accessibility_role(accessibility_role)
        .accessibility_label(field.name())
        .aria_labelledby(field.labelled_by())
        .aria_describedby(field.described_by(None, tip_ctx))
        .aria_invalid(move || effective_error.get().is_some())
        .nv_style(move || {
            apply_tooltip_disabled_pointer_events(TypedStyle::new(), disabled_copy.get(), tip_ctx)
        })
        .on_focus({
            let target = Some(field.base_id().to_owned());
            move |()| {
                TooltipTriggerContext::notify_focus_target(
                    tip_ctx,
                    untrack(|| disabled_copy.get()),
                    target.clone(),
                )
            }
        })
        .on_composition_start(move |text: String| {
            max_len_guard.with_mut(MaxLengthGuard::begin_composition);
            if let Some(cb) = on_composition_start {
                let _ = cb.try_call(text);
            }
        })
        .on_composition_update(move |_: String| {
            max_len_guard.with_mut(MaxLengthGuard::update_composition);
        })
        .on_composition_end(move |text: String| {
            max_len_guard.with_mut(MaxLengthGuard::end_composition);
            if let Some(cb) = on_composition_end {
                let _ = cb.try_call(text);
            }
        })
        .on_blur(move |()| {
            // A blur can interrupt IME composition without a `compositionend`; commit the guard so
            // committed max-length validation is never stuck in the tolerant composing state.
            max_len_guard.with_mut(MaxLengthGuard::end_composition);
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
    if let Some(handler) = on_change_with_selection {
        ti = ti.on_change_with_selection(move |edit: (String, Option<TextSelection>)| {
            if !untrack(|| disabled_copy.get() || read_only_copy.get()) {
                let _ = handler.try_call(edit);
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

    let label_press: Rc<dyn Fn()> = Rc::new(move || {
        if !untrack(|| disabled_copy.get()) {
            label_focus_seq.with_mut(|seq| *seq = seq.wrapping_add(1).max(1));
        }
    });
    let label_view = field.label_view(
        "input-label",
        move || resolve_slots().label.merge(slot_label.clone()),
        Some(label_press),
    );
    let err_view = field.message_view(
        ["input-error", "input-helper"],
        move || resolve_slots().error.merge(slot_error.clone()),
        move || resolve_slots().helper.merge(slot_helper.clone()),
    );

    let root_class = Prop::Derived(Box::new(move || {
        merge_slot_and_class(resolve_slots().root, slot_root.clone(), class_copy.get())
    }));

    let root = Node::new()
        .data_slot("input-root")
        .with(with)
        .class(root_class)
        .style_opt(nv_style)
        .child(label_view)
        .child(input_ai_suggestions_view(
            conversation_context_copy,
            secure_copy,
            disabled_copy,
            read_only_copy,
            suggestion_display_mode,
            on_suggestion_select,
            on_change,
            render_suggestion,
        ));

    root.child(ti.build()).child(err_view)
}
