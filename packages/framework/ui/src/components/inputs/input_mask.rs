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
    Callback, LocalSignal, Memo, StoredValue, Trigger, create_effect, untrack,
};
#[cfg(feature = "text-input")]
use nativeview_style::{StyleSpec, TypedStyle};
#[cfg(feature = "text-input")]
use nativeview_view::{
    IntoOptTextProp, ModifierList, OptProp, OptTextProp, Prop, TextProp, View, component,
};

#[cfg(feature = "text-input")]
use crate::components::inputs::input::Input;
#[cfg(feature = "text-input")]
use crate::components::inputs::text::{AutofillHint, InputMode, TextSelection};
#[cfg(feature = "text-input")]
use crate::recipes::InputSlots;

// IntoOptTextProp erases both shared handles and form projections to Derived.
// Keep the original marker until mount, before deciding whether equal writes
// represent explicit resets or just a re-evaluation of a form projection.
#[cfg(feature = "text-input")]
#[doc(hidden)]
#[derive(Default)]
pub struct MaskBinding {
    text: OptTextProp,
    shared: bool,
}

#[cfg(feature = "text-input")]
impl MaskBinding {
    fn new<M: 'static>(input: impl IntoOptTextProp<M>) -> Self {
        use nativeview_view::markers;
        use std::any::TypeId;
        let shared = [
            TypeId::of::<markers::SharedAtomMarker>(),
            TypeId::of::<markers::SharedAtomOptMarker>(),
            TypeId::of::<markers::SharedSignalHandleMarker>(),
            TypeId::of::<markers::SharedSignalHandleOptMarker>(),
            TypeId::of::<markers::SharedSignalOwnedMarker>(),
            TypeId::of::<markers::SharedSignalOwnedOptMarker>(),
        ]
        .contains(&TypeId::of::<M>());
        Self {
            text: input.into_opt_text_prop(),
            shared,
        }
    }

    fn mount(self) -> OptTextProp {
        match self.text {
            OptTextProp::Derived(read) if !self.shared => OptTextProp::MemoOptCow(Memo::new(read)),
            other => other,
        }
    }
}

#[cfg(feature = "text-input")]
macro_rules! mask_values {
    () => {
        /// Controlled raw or formatted value. Leave unset for uncontrolled editing.
        #[track_caller]
        pub fn value<M: 'static>(self, value: impl IntoOptTextProp<M>) -> Self {
            self.value_source(MaskBinding::new(value))
        }

        /// Controlled slot data. Takes priority over the formatted value.
        /// Binding a signal directly allows writing an empty string to reset a typed prefix.
        #[track_caller]
        pub fn raw_value<M: 'static>(self, raw: impl IntoOptTextProp<M>) -> Self {
            self.raw_source(MaskBinding::new(raw))
        }
    };
}

#[cfg(feature = "text-input")]
impl<T> InputMaskBuilder<T> {
    mask_values!();
}

#[cfg(feature = "text-input")]
impl InputMask {
    mask_values!();
}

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
    #[doc(hidden)]
    #[prop(default)]
    value_source: MaskBinding,
    #[doc(hidden)]
    #[prop(default)]
    raw_source: MaskBinding,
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
    /// Fired when the stored slot characters change. Typing only a literal leaves them unchanged.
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
    let placeholder_copy = placeholder.into_copy();
    let input_mode_copy = input_mode.into_copy();
    let is_controlled = !matches!(
        (&raw_source.text, &value_source.text),
        (OptTextProp::Static(None), OptTextProp::Static(None))
    );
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
    let bump = |generation: LocalSignal<u32>| {
        let _ = generation.try_write(|g| *g = g.wrapping_add(1).max(1));
    };
    let publish_selection = move |text: &str| {
        let range = mask_handle.selection();
        let byte = |pos| char_to_byte(text, pos) as u32;
        let _ = selection.try_set(Some(TextSelection::new(
            byte(range.anchor),
            byte(range.focus),
        )));
        bump(selection_gen);
    };
    let publish_external = move |edit: Option<MaskEditResult>| {
        if let Some(edit) = edit {
            bump(value_gen);
            // Preserve native selection on first focus. Once we have published
            // a selection, keep its offsets valid when a parent replaces the text.
            if selection.try_with_untracked(Option::is_some) == Ok(true) {
                publish_selection(&edit.formatted);
            }
        }
    };

    // Sync external pattern changes without subscribing to `mask_handle.state`.
    create_effect(move || {
        let next_pat = pattern_copy.get();
        let needs_update = mask_handle
            .with_untracked(|s| *s.pattern() != next_pat)
            .unwrap_or(false);
        if needs_update {
            publish_external(mask_handle.write(|s| s.set_pattern(next_pat)));
        }
    });

    // Keep parent writes separate from preedit. A commit can deliver CompositionEnd and
    // Change in one host batch, so replay the latest parent value after the whole batch.
    let pending = StoredValue::new(false);
    let sync_external = move |text: &str, raw: bool| {
        let Some((composing, changed)) = mask_handle.with_untracked(|s| {
            // A custom slot may reject its own transformed output. Check the
            // committed display before trying to parse a formatted parent echo.
            let changed = if s.raw() == text {
                !s.matches_raw(text)
            } else if raw {
                !s.matches_raw(&s.pattern().sanitize_raw(text))
            } else {
                s.committed_formatted() != text && !s.matches_raw(&s.pattern().extract_raw(text))
            };
            (s.is_composing(), changed)
        }) else {
            return;
        };
        pending.set(composing && changed);
        if composing && changed {
            // Subscribe only for the lifetime of a deferred write. Both native
            // and imperative finishes wake this effect after the event batch.
            let _ = mask_handle.with(InputMaskState::is_composing);
        } else if changed {
            publish_external(mask_handle.write(|s| {
                if raw {
                    s.set_raw(text)
                } else {
                    s.set_value(text)
                }
            }));
        }
    };
    // A rejected edit can leave the parent's value unchanged. Reconcile
    // once the callbacks have run, even if the parent emitted no signal.
    let slots_edited = is_controlled.then(Trigger::new);
    let literal_edited = (on_change.is_some()
        && !matches!(&value_source.text, OptTextProp::Static(None)))
    .then(Trigger::new);
    if let Some(slots_edited) = slots_edited {
        let raw_value = raw_source.mount();
        let value = value_source.mount();
        create_effect(move || {
            slots_edited.track();
            raw_value.with_str(|raw| {
                if let Some(text) = raw {
                    sync_external(text, true);
                } else {
                    // Only a formatted parent can accept or refuse a literal.
                    if let Some(literal_edited) = literal_edited {
                        literal_edited.track();
                    }
                    value.with_str(|formatted| match formatted {
                        Some(text) => sync_external(text, false),
                        None => pending.set(false),
                    });
                }
            });
        });
    }

    let emit_result = move |prev_val: MaskValidationState, res: MaskEditResult, raw_input: &str| {
        if mask_handle.with_untracked(InputMaskState::is_composing) != Some(false) {
            return;
        }
        if res.formatted != raw_input {
            bump(value_gen);
        }
        publish_selection(&res.formatted);
        if res.changed
            && let Some(cb) = on_change
        {
            let _ = cb.try_call(res.formatted.clone());
        }
        if res.raw_changed
            && let Some(cb) = on_raw_change
        {
            let _ = cb.try_call(res.raw);
        }
        let edited = if res.raw_changed {
            slots_edited
        } else {
            literal_edited
        };
        if res.changed
            && let Some(edited) = edited
        {
            edited.notify();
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
        if !pending.get() && (result.changed || before != result.formatted) {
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
