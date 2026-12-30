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
use nativeview_reactive::{Callback, LocalSignal, create_effect, untrack};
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
    let placeholder_copy = placeholder.into_copy();
    let input_mode_copy = input_mode.into_copy();
    let is_controlled = value_copy.is_reactive() || untrack(|| value_copy.get().is_some());

    let mask_handle = handle.unwrap_or_else(|| {
        let pat = untrack(|| pattern_copy.get());
        let init = untrack(|| {
            value_copy
                .get()
                .map(Cow::into_owned)
                .unwrap_or_else(|| default_value.get().into_owned())
        });
        InputMaskHandle::with_initial(pat, &init)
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

    // Sync controlled value changes without subscribing to `mask_handle.state`. The value may be raw
    // or formatted, and written in another way (`"555-1234"`): it only counts as new when it is
    // none of these for what the field shows, so handing back what `on_change` or `on_raw_change`
    // gave never changes the field.
    if is_controlled {
        create_effect(move || {
            if let Some(ext) = value_copy.get() {
                let should_sync = mask_handle
                    .with_untracked(|s| {
                        !s.is_composing()
                            && s.formatted() != ext.as_ref()
                            && s.raw() != ext.as_ref()
                            && s.raw() != s.pattern().extract_raw(ext.as_ref())
                    })
                    .unwrap_or(false);
                if should_sync {
                    let _ = mask_handle.set_value(ext.as_ref());
                    let _ = value_gen.try_write(|g| *g = g.wrapping_add(1).max(1));
                }
            }
        });
    }

    let emit_result = move |prev_val: MaskValidationState, res: MaskEditResult, raw_input: &str| {
        let composing = mask_handle
            .with_untracked(InputMaskState::is_composing)
            .unwrap_or(false);
        if !composing {
            if res.formatted != raw_input {
                let _ = value_gen.try_write(|g| *g = g.wrapping_add(1).max(1));
            }
            let _ = selection.try_set(Some(TextSelection::collapsed(res.caret_byte as u32)));
            let _ = selection_gen.try_write(|g| *g = g.wrapping_add(1).max(1));
        }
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
        .on_composition_end(move |_: String| {
            // CompositionEnd carries only the composing/committed slice (or "" on cancel/blur).
            // Re-normalize the existing full buffer here; any paired full-buffer `Change` will
            // apply the final text cleanly without clobbering existing characters on cancel.
            let prev_val = mask_handle
                .with_untracked(InputMaskState::validation)
                .unwrap_or(MaskValidationState::Empty);
            let before = mask_handle
                .with_untracked(|s| s.formatted().to_owned())
                .unwrap_or_default();
            if let Some(res) = mask_handle.finish_composition() {
                emit_result(prev_val, res, &before);
            }
        })
        .on_change(move |next: String| {
            let prev_val = mask_handle
                .with_untracked(InputMaskState::validation)
                .unwrap_or(MaskValidationState::Empty);
            if let Some(res) = mask_handle.apply_change(&next) {
                emit_result(prev_val, res, &next);
            }
        })
        .on_blur(move |()| {
            let composing = mask_handle
                .with_untracked(InputMaskState::is_composing)
                .unwrap_or(false);
            if composing {
                let prev_val = mask_handle
                    .with_untracked(InputMaskState::validation)
                    .unwrap_or(MaskValidationState::Empty);
                let cur = mask_handle
                    .with_untracked(|s| s.formatted().to_owned())
                    .unwrap_or_default();
                if let Some(res) = mask_handle.finish_composition() {
                    emit_result(prev_val, res, &cur);
                }
            }
            if let Some(cb) = on_blur {
                let _ = cb.try_call(());
            }
        });

    if let Some(cb) = on_submit {
        input_b = input_b.on_submit(cb);
    }

    input_b.build()
}
