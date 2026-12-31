//! Cross-platform native text input primitive ([`NativeTextInput`]) writing the standalone
//! `nv.text_input` capability table (`nativeview-text-input`) directly into `NodeStore` and routing
//! typed [`TextInputEvent`]s through `LeafNode::on_event::<TextInputTable>`.

use std::borrow::Cow;

use nativeview_abi::{ColorRgba, InteractionEvent};
use nativeview_reactive::{Callback, CopyProp, LocalSignal, untrack};
use nativeview_style::{StyleSpec, TypedStyle};
use nativeview_tables::tables::{
    AriaAutoComplete, AriaHasPopup, AriaRole, AriaTriState, CursorKind, Display, FocusRequestToken,
    Interaction,
};
pub use nativeview_text_input::{
    AutofillHint, ConversationContext, ConversationEntry, ConversationFlags, ConversationKind,
    ConversationParticipant, InputKind, InputMode, TextInput as TextInputTable, TextInputEvent,
    TextInputSpan, TextInputSpanFlags, TextInputSpans, TextInputValue, TextRectQuery,
    TextSelection, TextSelectionRect, text_input_selection, text_input_selection_rect,
};
use nativeview_view::{
    AriaProps, EventListener, LeafNode, ModifierList, OptProp, OptTextProp, Prop, TextProp,
    TypedEventModifier, View, component, table_value,
};

use crate::components::interactive::InteractionProps;

/// Low-level cross-platform editable text input emitting `nv.text_input` (`nativeview-text-input`)
/// with zero extra wrapper nodes.
///
/// Use [`crate::Input`] for a themed form field with label/helper/error chrome, or
/// [`NativeTextInput`] directly for custom-styled search boxes, combobox inputs, command palettes,
/// and hidden form fields (`input_kind: InputKind::Hidden`).
#[component]
#[allow(clippy::too_many_arguments)]
pub fn NativeTextInput(
    #[prop(default)] value: TextProp,
    #[prop(default = 0)] value_gen: Prop<u32>,
    #[prop(default)] spans: OptProp<TextInputSpans>,
    #[prop(default)] conversation_context: OptProp<ConversationContext>,
    #[prop(default)] selection: OptProp<TextSelection>,
    #[prop(default = 0)] selection_gen: Prop<u32>,
    #[prop(default)] rect_query: OptProp<TextRectQuery>,
    #[prop(default = 0)] rect_query_gen: Prop<u32>,
    #[prop(default)] placeholder: OptTextProp,
    /// Placeholder text color (the platform's placeholder color when unset).
    #[prop(default)]
    placeholder_color: OptProp<ColorRgba>,
    #[prop(default)] pattern: OptTextProp,
    #[prop(default = false)] multiline: Prop<bool>,
    #[prop(default = false)] secure: Prop<bool>,
    #[prop(default = false)] read_only: Prop<bool>,
    #[prop(default = false)] required: Prop<bool>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default)] input_kind: OptProp<InputKind>,
    #[prop(default)] input_type: OptTextProp,
    #[prop(default)] input_mode: OptProp<InputMode>,
    #[prop(default)] autocomplete: OptProp<AutofillHint>,
    #[prop(default)] min_length: OptProp<u16>,
    #[prop(default)] max_length: OptProp<u16>,
    /// Whether pressing Return / IME submit on an effective single-line field blurs it (dismissing
    /// the on-screen keyboard on mobile). Defaults to `true` for `InputKind::Search` and `false`
    /// for all other kinds when omitted.
    #[prop(default)]
    blur_on_submit: OptProp<bool>,
    /// Monotonic blur-request generation (incrementing clears focus if this input holds focus).
    #[prop(default = 0)]
    blur_request_gen: Prop<u32>,
    #[prop(default = false)] autofocus: Prop<bool>,
    #[prop(default)] tab_index: OptProp<i16>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] data_slot: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] accessibility_role: OptProp<AriaRole>,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] aria_labelledby: OptTextProp,
    #[prop(default)] aria_describedby: OptTextProp,
    #[prop(default = false)] aria_invalid: Prop<bool>,
    #[prop(default)] aria_haspopup: OptProp<AriaHasPopup>,
    #[prop(default)] aria_expanded: OptProp<AriaTriState>,
    #[prop(default)] aria_controls: OptTextProp,
    #[prop(default)] aria_autocomplete: OptProp<AriaAutoComplete>,
    #[prop(default)] aria_activedescendant: OptTextProp,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(optional, strip_option, into)] on_change: Option<Callback<String>>,
    /// Receives a host edit atomically. When supplied, only independent selection moves
    /// go to on_selection_change, so the selection before this edit remains available.
    #[prop(optional, strip_option, into)]
    on_change_with_selection: Option<Callback<(String, Option<TextSelection>)>>,
    #[prop(optional, strip_option, into)] on_selection_change: Option<Callback<TextSelection>>,
    #[prop(optional, strip_option, into)] on_selection_rect: Option<Callback<TextSelectionRect>>,
    #[prop(optional, strip_option, into)] on_submit: Option<Callback<String>>,
    #[prop(optional, strip_option, into)] on_composition_start: Option<Callback<String>>,
    #[prop(optional, strip_option, into)] on_composition_update: Option<Callback<String>>,
    #[prop(optional, strip_option, into)] on_composition_end: Option<Callback<String>>,
    #[prop(optional, strip_option, into)] on_focus: Option<Callback<()>>,
    #[prop(optional, strip_option, into)] on_blur: Option<Callback<()>>,
    #[prop(optional, strip_option)] on_key_down: Option<EventListener>,
    #[prop(optional, strip_option)] on_pointer_down: Option<EventListener>,
    #[prop(optional, strip_option)] on_pointer_up: Option<EventListener>,
    #[prop(optional, strip_option)] on_pointer_cancel: Option<EventListener>,
    #[prop(optional, strip_option, into)] on_press: Option<Callback<()>>,
) -> impl View {
    let value_copy = value.into_copy();
    let value_gen_copy = value_gen.into_copy();
    // Known from the start and for good: spans that come later must not replace the element.
    let rich = !matches!(spans, OptProp::Static(None));
    let spans_copy = spans.into_copy();
    let conversation_context_copy = conversation_context.into_copy();
    let selection_copy = selection.into_copy();
    let selection_gen_copy = selection_gen.into_copy();
    let rect_query_copy = rect_query.into_copy();
    let rect_query_gen_copy = rect_query_gen.into_copy();
    let placeholder_copy = placeholder.into_copy();
    let placeholder_color_copy = placeholder_color.into_copy();
    let pattern_copy = pattern.into_copy();
    let multiline_copy = multiline.into_copy();
    let secure_copy = secure.into_copy();
    let read_only_copy = read_only.into_copy();
    let required_copy = required.into_copy();
    let disabled_copy = disabled.into_copy();
    let input_kind_copy = input_kind.into_copy();
    let input_type_copy = input_type.into_copy();
    let input_mode_copy = input_mode.into_copy();
    let autocomplete_copy = autocomplete.into_copy();
    let min_length_copy = min_length.into_copy();
    let max_length_copy = max_length.into_copy();
    let blur_on_submit_copy = blur_on_submit.into_copy();
    let blur_request_copy = blur_request_gen.into_copy();
    let autofocus_copy = autofocus.into_copy();
    let tab_index_copy = tab_index.into_copy();
    let a11y_role_copy = accessibility_role.into_copy();
    let nv_style_copy = nv_style.into_copy();

    let resolved_kind = CopyProp::from_derived(move || {
        input_kind_copy
            .get()
            .or_else(|| {
                input_type_copy
                    .get()
                    .and_then(|s| InputKind::parse(s.as_ref()))
            })
            .unwrap_or(InputKind::Text)
    });

    let row_prop = Prop::Derived(Box::new(move || {
        let kind = resolved_kind.get();
        let is_secure = secure_copy.get() || kind == InputKind::Password;
        TextInputValue {
            value: value_copy.get().into_owned(),
            placeholder: placeholder_copy
                .get()
                .map(Cow::into_owned)
                .unwrap_or_default(),
            placeholder_color: placeholder_color_copy
                .get()
                .map(nativeview_store::Rgba::from),
            pattern: pattern_copy.get().map(Cow::into_owned).unwrap_or_default(),
            multiline: multiline_copy.get(),
            secure: is_secure,
            read_only: read_only_copy.get(),
            required: required_copy.get(),
            input_kind: kind,
            input_mode: input_mode_copy.get().unwrap_or_default(),
            autofill: autocomplete_copy.get(),
            min_length: min_length_copy.get(),
            max_length: max_length_copy.get(),
            value_gen: value_gen_copy.get(),
            spans: spans_copy.get(),
            conversation_context: if is_secure {
                None
            } else {
                conversation_context_copy.get()
            },
            selection_start: selection_copy.get().map_or(0, |s| s.anchor),
            selection_end: selection_copy.get().map_or(0, |s| s.focus),
            selection_gen: selection_gen_copy.get(),
            rich,
            rect_query_start: rect_query_copy
                .get()
                .unwrap_or_default()
                .to_table_bounds()
                .0,
            rect_query_end: rect_query_copy
                .get()
                .unwrap_or_default()
                .to_table_bounds()
                .1,
            rect_query_gen: rect_query_gen_copy.get(),
            blur_on_submit: blur_on_submit_copy
                .get()
                .unwrap_or(kind == InputKind::Search),
        }
    }));

    let role_prop = OptProp::Derived(Box::new(move || {
        let kind = resolved_kind.get();
        if kind == InputKind::Hidden {
            None
        } else {
            Some(
                a11y_role_copy
                    .get()
                    .unwrap_or(if kind == InputKind::Search {
                        AriaRole::SearchBox
                    } else {
                        AriaRole::TextBox
                    }),
            )
        }
    }));

    let mut node = LeafNode::new()
        .debug_id(id)
        .test_id(test_id)
        .data_slot(data_slot)
        .class(class)
        .aria(
            AriaProps::new()
                .role(role_prop)
                .label(accessibility_label)
                .labelled_by(aria_labelledby)
                .described_by(aria_describedby)
                .invalid(aria_invalid)
                .required(required_copy)
                .has_popup(aria_haspopup)
                .expanded(aria_expanded)
                .controls(aria_controls)
                .autocomplete(aria_autocomplete)
                .active_descendant(aria_activedescendant),
        )
        .with(
            InteractionProps::new()
                .disabled(disabled_copy)
                .focusable(move || resolved_kind.get() != InputKind::Hidden && !disabled_copy.get())
                .captures_text_keys(move || resolved_kind.get() != InputKind::Hidden)
                .autofocus(move || resolved_kind.get() != InputKind::Hidden && autofocus_copy.get())
                .tab_index(move || {
                    if resolved_kind.get() == InputKind::Hidden {
                        None
                    } else {
                        Some(tab_index_copy.get().unwrap_or(if disabled_copy.get() {
                            -1i16
                        } else {
                            0i16
                        }))
                    }
                }),
        )
        .with(table_value::<TextInputValue, _>(row_prop))
        .style(move || {
            if resolved_kind.get() == InputKind::Hidden {
                TypedStyle::new()
                    .merge_opt(nv_style_copy.get().as_ref())
                    .display(Display::None)
            } else {
                TypedStyle::new()
                    .cursor(CursorKind::Text)
                    .merge_opt(nv_style_copy.get().as_ref())
            }
        })
        .with(with);

    if blur_request_copy.is_reactive() {
        let last_blur_gen = LocalSignal::new(untrack(|| blur_request_copy.get()));
        node = node.with(nativeview_view::table_effect(
            Prop::Derived(Box::new(move || blur_request_copy.get())),
            move |tx, id, &blur_gen: &u32| {
                if blur_gen == untrack(|| last_blur_gen.get()) || blur_gen == 0 {
                    return;
                }
                last_blur_gen.set(blur_gen);
                let prev = tx
                    .store()
                    .try_row::<Interaction>(id)
                    .map_or(FocusRequestToken::None, |i| i.blur_request());
                tx.edit::<Interaction>(id).blur_request(prev.next());
            },
        ));
    }

    if on_change.is_some() || on_change_with_selection.is_some() || on_selection_change.is_some() {
        node = node.on_event::<TextInputTable>(TextInputEvent::Change, move |cx| {
            let post = text_input_selection(cx.event());
            if let Some(edit) = on_change_with_selection {
                let _ = edit.try_call((cx.event().text().to_owned(), post));
            } else if let (Some(callback), Some(selection)) = (on_selection_change, post) {
                let _ = callback.try_call(selection);
            }
            if let Some(cb) = on_change {
                let _ = cb.try_call(cx.event().text().to_owned());
            }
        });
    }
    if let Some(sel_cb) = on_selection_change {
        node = node.on_event::<TextInputTable>(TextInputEvent::SelectionChange, move |cx| {
            if let Some(sel) = text_input_selection(cx.event()) {
                let _ = sel_cb.try_call(sel);
            }
        });
    }
    if let Some(rect_cb) = on_selection_rect {
        node = node.on_event::<TextInputTable>(TextInputEvent::SelectionRect, move |cx| {
            if let Some(rect) = text_input_selection_rect(cx.event()) {
                let _ = rect_cb.try_call(rect);
            }
        });
    }
    if let Some(cb) = on_submit {
        node = node.on_event::<TextInputTable>(TextInputEvent::Submit, move |cx| {
            let _ = cb.try_call(cx.event().text().to_owned());
        });
    }
    if let Some(cb) = on_composition_start {
        node = node.on_event::<TextInputTable>(TextInputEvent::CompositionStart, move |cx| {
            let _ = cb.try_call(cx.event().text().to_owned());
        });
    }
    if let Some(cb) = on_composition_update {
        node = node.on_event::<TextInputTable>(TextInputEvent::CompositionUpdate, move |cx| {
            let _ = cb.try_call(cx.event().text().to_owned());
        });
    }
    if let Some(cb) = on_composition_end {
        node = node.on_event::<TextInputTable>(TextInputEvent::CompositionEnd, move |cx| {
            let _ = cb.try_call(cx.event().text().to_owned());
        });
    }
    if let Some(cb) = on_focus {
        node = node.on_focus(move |_| {
            let _ = cb.try_call(());
        });
    }
    if let Some(cb) = on_blur {
        node = node.on_blur(move |_| {
            let _ = cb.try_call(());
        });
    }
    if let Some(listener) = on_key_down {
        node = node.with(TypedEventModifier::<Interaction> {
            event: InteractionEvent::KeyDown,
            listener,
        });
    }
    if let Some(listener) = on_pointer_down {
        node = node.with(TypedEventModifier::<Interaction> {
            event: InteractionEvent::PointerDown,
            listener,
        });
    }
    if let Some(listener) = on_pointer_up {
        node = node.with(TypedEventModifier::<Interaction> {
            event: InteractionEvent::PointerUp,
            listener,
        });
    }
    if let Some(listener) = on_pointer_cancel {
        node = node.with(TypedEventModifier::<Interaction> {
            event: InteractionEvent::PointerCancel,
            listener,
        });
    }
    if let Some(cb) = on_press {
        node = node.on_press(move |_| {
            let _ = cb.try_call(());
        });
    }

    node
}
