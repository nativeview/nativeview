//! Accessible styled [`InputMask`] composing [`crate::Input`] cleanly over
//! [`nativeview_primitives::forms::input_mask`] with exact caret/selection mapping across literal
//! delimiters, IME composition guard, single-caption helper/error feedback, label click-to-focus,
//! and automatic `InputMode::Numeric` for digit-only masks.

pub use nativeview_primitives::input_mask::{
    InputMaskHandle, InputMaskState, MaskEditResult, MaskPattern, MaskSelection, MaskSlotKind,
    MaskToken, MaskValidationState, byte_to_char, char_to_byte, use_input_mask,
};

#[cfg(feature = "text-input")]
use std::borrow::Cow;

#[cfg(feature = "text-input")]
use nativeview_reactive::{
    Callback, LocalSignal, StoredValue, create_effect, on_post_mount, untrack,
};
#[cfg(feature = "text-input")]
use nativeview_style::{StyleSpec, TypedStyle};
#[cfg(feature = "text-input")]
use nativeview_view::{ModifierList, OptProp, OptTextProp, Prop, TextProp, View, component};

#[cfg(feature = "text-input")]
use crate::components::inputs::input::Input;
#[cfg(feature = "text-input")]
use crate::components::inputs::text::{AutofillHint, InputMode, TextSelection};
#[cfg(feature = "text-input")]
use crate::recipes::InputSlots;

/// Styled masked text input composing [`Input`] with declarative slot formatting, exact caret
/// mapping across literal delimiters, paste normalization, IME composition guard, and validation
/// callbacks.
#[cfg(feature = "text-input")]
#[component]
#[allow(clippy::too_many_arguments)]
pub fn InputMask(
    /// Compiled [`MaskPattern`] (e.g. `MaskPattern::us_phone()`, `MaskPattern::date_iso()`,
    /// `MaskPattern::parse("999-aaa")`, or `MaskPattern::custom(...)`).
    pattern: Prop<MaskPattern>,
    /// Controlled raw or formatted value; leave unset for uncontrolled editing.
    #[prop(default)]
    value: OptTextProp,
    /// Controlled slot data. Takes priority over value when a literal is also valid slot data.
    #[prop(default)]
    raw_value: OptTextProp,
    /// Initial raw or formatted value when uncontrolled.
    #[prop(default)]
    default_value: TextProp,
    /// Optional external [`InputMaskHandle`] for imperative inspection and mutation.
    #[prop(optional)]
    handle: Option<InputMaskHandle>,
    #[prop(default)] label: OptTextProp,
    /// Optional placeholder override (defaults to `pattern.placeholder_hint()`).
    #[prop(default)]
    placeholder: OptTextProp,
    #[prop(default)] helper_text: OptTextProp,
    #[prop(default)] error: OptTextProp,
    #[prop(default)] name: OptTextProp,
    #[prop(default = false)] required: Prop<bool>,
    #[prop(default = false)] disabled: Prop<bool>,
    #[prop(default = false)] read_only: Prop<bool>,
    #[prop(default)] autocomplete: OptProp<AutofillHint>,
    /// Optional soft-keyboard mode (defaults to [`InputMode::Numeric`] for digit-only masks).
    #[prop(default)]
    input_mode: OptProp<InputMode>,
    #[prop(default = false)] autofocus: Prop<bool>,
    #[prop(default = 0)] focus_request_gen: Prop<u32>,
    /// Fired with the formatted display value whenever input changes.
    #[prop(optional, strip_option, into)]
    on_change: Option<Callback<String>>,
    /// Fired with the unmasked raw slot characters whenever input changes.
    #[prop(optional, strip_option, into)]
    on_raw_change: Option<Callback<String>>,
    /// Fired with the formatted value whenever all mask slots become complete.
    #[prop(optional, strip_option, into)]
    on_complete: Option<Callback<String>>,
    /// Fired whenever [`MaskValidationState`] changes.
    #[prop(optional, strip_option, into)]
    on_validation_change: Option<Callback<MaskValidationState>>,
    #[prop(optional, strip_option, into)] on_submit: Option<Callback<String>>,
    #[prop(optional, strip_option, into)] on_blur: Option<Callback<()>>,
    #[prop(default)] id: OptTextProp,
    #[prop(default)] test_id: OptTextProp,
    #[prop(default)] accessibility_label: OptTextProp,
    #[prop(default)] class: Prop<StyleSpec>,
    #[prop(default)] slots: InputSlots,
    #[prop(default)] nv_style: OptProp<TypedStyle>,
    #[prop(default)] with: ModifierList,
    #[prop(default)] input_with: ModifierList,
) -> impl View {
    let pattern_copy = pattern.into_copy();
    let value_copy = value.into_copy();
    let raw_copy = raw_value.into_copy();
    let external = move || {
        raw_copy
            .get()
            .map(|v| (v, true))
            .or_else(|| value_copy.get().map(|v| (v, false)))
    };
    let placeholder_copy = placeholder.into_copy();
    let input_mode_copy = input_mode.into_copy();
    let is_controlled =
        raw_copy.is_reactive() || value_copy.is_reactive() || untrack(|| external().is_some());
    let mask_handle = handle.unwrap_or_else(|| {
        let pattern = untrack(|| pattern_copy.get());
        if is_controlled {
            InputMaskHandle::new(pattern)
        } else {
            InputMaskHandle::with_initial(pattern, &untrack(|| default_value.get()))
        }
    });

    let value_gen = LocalSignal::new(0u32);
    let selection = LocalSignal::new(Option::<TextSelection>::None);
    let selection_gen = LocalSignal::new(0u32);

    // Sync external pattern changes without subscribing to `mask_handle.state`.
    create_effect(move || {
        let next_pat = pattern_copy.get();
        let needs_update = mask_handle
            .with_untracked(|s| *s.pattern() != next_pat)
            .unwrap_or(false);
        if needs_update {
            let _ = mask_handle.write(|s| s.set_pattern(next_pat));
            let _ = value_gen.try_write(|g| *g = g.wrapping_add(1).max(1));
        }
    });

    // Keep parent writes separate from preedit. A commit can deliver CompositionEnd and
    // Change in one host batch, so replay the latest parent value after the whole batch.
    let pending = StoredValue::new(false);
    let sync_external = move |text: &str, raw: bool| {
        let Some((composing, changed)) = mask_handle.with_untracked(|s| {
            let composing = s.is_composing();
            // The displayed preedit may differ from the committed slots, or happen to
            // match a new parent value. Compare parent writes against the slots.
            let changed = s.raw() != text
                && if raw {
                    s.raw() != s.pattern().sanitize_raw(text)
                } else {
                    (composing || s.formatted() != text) && s.raw() != s.pattern().extract_raw(text)
                };
            (composing, changed)
        }) else {
            return;
        };
        if composing {
            pending.set(changed);
        } else if changed {
            let _ = mask_handle.write(|s| {
                if raw {
                    s.set_raw(text)
                } else {
                    s.set_value(text)
                }
            });
            let _ = value_gen.try_write(|g| *g = g.wrapping_add(1).max(1));
        }
    };
    if is_controlled {
        create_effect(move || {
            if let Some((text, raw)) = external() {
                sync_external(&text, raw);
            } else {
                pending.set(false);
            }
        });
    }

    let emit_result = move |prev_val: MaskValidationState, res: MaskEditResult, raw_input: &str| {
        if mask_handle.with_untracked(InputMaskState::is_composing) != Some(false) {
            return;
        }
        if res.formatted != raw_input {
            let _ = value_gen.try_write(|g| *g = g.wrapping_add(1).max(1));
        }
        let range = mask_handle.selection();
        let byte = |pos| char_to_byte(&res.formatted, pos) as u32;
        let _ = selection.try_set(Some(TextSelection::new(
            byte(range.anchor),
            byte(range.focus),
        )));
        let _ = selection_gen.try_write(|g| *g = g.wrapping_add(1).max(1));
        if res.changed {
            if let Some(cb) = on_change {
                let _ = cb.try_call(res.formatted.clone());
            }
            if let Some(cb) = on_raw_change {
                let _ = cb.try_call(res.raw.clone());
            }
        }
        if res.validation != prev_val {
            if let Some(cb) = on_validation_change {
                let _ = cb.try_call(res.validation);
            }
            if res.validation.is_complete()
                && let Some(cb) = on_complete
            {
                let _ = cb.try_call(res.formatted);
            }
        }
    };

    let finish = move || {
        if mask_handle.with_untracked(InputMaskState::is_composing) != Some(true) {
            return;
        }
        let Some((prev, before)) =
            mask_handle.with_untracked(|s| (s.validation(), s.formatted().to_owned()))
        else {
            return;
        };
        let Some(result) = mask_handle.finish_composition() else {
            return;
        };
        if pending.get() {
            on_post_mount(move || {
                pending.set(false);
                if let Some((text, raw)) = untrack(external) {
                    sync_external(&text, raw);
                }
            });
        } else if result.changed || before != result.formatted {
            emit_result(prev, result, &before);
        }
    };

    let resolved_placeholder = OptTextProp::Derived(Box::new(move || {
        placeholder_copy
            .get()
            .or_else(|| Some(Cow::Owned(pattern_copy.get().placeholder_hint())))
    }));
    let resolved_input_mode = OptProp::Derived(Box::new(move || {
        input_mode_copy.get().or_else(|| {
            pattern_copy
                .get()
                .is_digits_only()
                .then_some(InputMode::Numeric)
        })
    }));

    let mut input_b = Input::builder()
        .value(TextProp::Derived(Box::new(move || {
            Cow::Owned(mask_handle.formatted())
        })))
        .value_gen(Prop::Derived(Box::new(move || {
            value_gen.try_with(|v| *v).unwrap_or(0)
        })))
        .selection(OptProp::Derived(Box::new(move || {
            selection.try_with(|v| *v).ok().flatten()
        })))
        .selection_gen(Prop::Derived(Box::new(move || {
            selection_gen.try_with(|v| *v).unwrap_or(0)
        })))
        .label(label)
        .placeholder(resolved_placeholder)
        .helper_text(helper_text)
        .error(error)
        .name(name)
        .required(required)
        .disabled(disabled)
        .read_only(read_only)
        .autocomplete(autocomplete)
        .input_mode(resolved_input_mode)
        .autofocus(autofocus)
        .focus_request_gen(focus_request_gen)
        .id(id)
        .test_id(test_id)
        .accessibility_label(accessibility_label)
        .class(class)
        .slots(slots)
        .nv_style(nv_style)
        .with(with)
        .input_with(input_with)
        .on_selection_change(move |sel: TextSelection| {
            // Tracked non-reactively in `InputMaskHandle` so cursor moves never re-trigger renders.
            mask_handle.set_selection_bytes(sel.anchor as usize, sel.focus as usize);
        })
        .on_composition_start(move |_: String| {
            let _ = mask_handle.write(InputMaskState::begin_composition);
        })
        .on_composition_end(move |_: String| finish())
        .on_change_with_selection(move |(next, post): (String, Option<TextSelection>)| {
            if pending.get()
                && mask_handle.with_untracked(InputMaskState::is_composing) == Some(false)
            {
                return;
            }
            let caret = post.map(|s| s.focus as usize);
            if let Some((prev, result)) =
                mask_handle.write(|state| (state.validation(), state.apply_change_at(&next, caret)))
            {
                emit_result(prev, result, &next);
            }
        })
        .on_blur(move |()| {
            finish();
            if let Some(cb) = on_blur {
                let _ = cb.try_call(());
            }
        });

    if let Some(cb) = on_submit {
        input_b = input_b.on_submit(cb);
    }

    input_b.build()
}
