//! Accessible styled [`InputMask`] composing [`crate::Input`] cleanly over
//! [`nativeview_primitives::forms::input_mask`] with exact caret/selection mapping across literal
//! delimiters, IME composition guard, single-caption helper/error feedback, label click-to-focus,
//! and automatic `InputMode::Numeric` for digit-only masks.

pub use nativeview_primitives::input_mask::{
    InputMaskHandle, InputMaskState, MaskEditResult, MaskPattern, MaskSelection, MaskSlotKind,
    MaskToken, MaskValidationState, byte_to_char, char_to_byte, use_input_mask,
};

#[cfg(feature = "text-input")]
#[doc(hidden)]
pub mod binding;
#[cfg(feature = "text-input")]
#[doc(hidden)]
pub mod replay;
#[cfg(feature = "text-input")]
#[doc(hidden)]
pub mod validation;

#[cfg(feature = "text-input")]
pub use binding::MaskBinding;

#[cfg(feature = "text-input")]
use std::borrow::Cow;

#[cfg(feature = "text-input")]
use nativeview_reactive::{
    Callback, LocalSignal, StoredValue, create_effect, on_post_mount, untrack,
};
#[cfg(feature = "text-input")]
use nativeview_style::{StyleSpec, TypedStyle};
#[cfg(feature = "text-input")]
use nativeview_view::{
    ModifierList, OptProp, OptTextProp, Prop, TextProp, View, component,
};

#[cfg(feature = "text-input")]
use crate::components::inputs::input::Input;
#[cfg(feature = "text-input")]
use crate::components::inputs::text::{AutofillHint, InputMode, TextSelection};
#[cfg(feature = "text-input")]
use crate::recipes::InputSlots;

#[cfg(feature = "text-input")]
use replay::Replay;
#[cfg(feature = "text-input")]
use validation::{Validation, defer_after_deliver, write_mask};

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
    /// Controlled raw or formatted value. Leave unset for uncontrolled editing.
    /// With both change callbacks, leading literals wait for the first raw slot before reconciliation.
    #[prop(default, into)]
    value: MaskBinding,
    /// Controlled slot data. Takes priority over the formatted value.
    /// Binding a signal directly allows writing an empty string to reset a typed prefix.
    #[prop(default, into)]
    raw_value: MaskBinding,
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
    /// Fired with the accepted formatted value when an edit completes the mask.
    /// The parent can transform an edit in the same reactive flush. A later
    /// answer must match the proposed slots or a prefix before the field blurs.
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
        (&raw_value.text, &value.text),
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

    let validation = StoredValue::new(
        mask_handle
            .with_untracked(Validation::from_state)
            .unwrap_or_else(|| Validation::new(MaskValidationState::Empty)),
    );
    let pending = StoredValue::new(false);
    let has_handle = handle.is_some();
    if has_handle {
        create_effect(move || {
            let _ = mask_handle.with(|state| {
                validation.with_mut(|v| v.reconcile_handle_effect(state, pending.get()));
            });
        });
    }

    // Take the final value after sibling effects settle. If several edits
    // share a host batch, preserve each prior transition before the next edit.
    let capture = move || {
        if validation.try_with(|v| v.accepted) == Ok(true) {
            let _ = mask_handle.with_untracked(|state| {
                validation.with_mut(|v| v.capture(state, on_complete.is_some()));
            });
        }
    };
    let deliver = move || {
        capture();
        let _ = validation.try_write(Validation::settle_replay_if_idle);
        while let Ok(Some((status, text))) = validation.try_write(|v| v.ready.pop_front()) {
            if let Some(cb) = on_validation_change {
                let _ = cb.try_call(status);
            }
            if let (Some(text), Some(cb)) = (text, on_complete)
                && validation.is_alive()
            {
                let _ = cb.try_call(text);
            }
        }
    };
    let run_blur = move |blur_epoch: u64| {
        if validation
            .try_write(|v| v.finish_deferred_blur(blur_epoch))
            .is_ok()
            && let Some(cb) = on_blur
        {
            let _ = cb.try_call(());
        }
    };

    let apply_pattern = move |next_pat: MaskPattern| -> bool {
        let needs_update = mask_handle
            .with_untracked(|s| *s.pattern() != next_pat)
            .unwrap_or(false);
        if needs_update {
            publish_external(write_mask(
                mask_handle,
                has_handle,
                validation,
                pending,
                |s| s.set_pattern(next_pat),
            ));
        }
        needs_update
    };

    let try_replay = move |emit_result: &dyn Fn(MaskValidationState, &str, MaskEditResult, &str)| {
        if !pattern_copy.is_reactive()
            || pending.try_with(|p| *p) == Ok(true)
            || mask_handle.with_untracked(InputMaskState::is_composing) == Some(true)
        {
            return;
        }
        let Some((stash, waiting_on_parent)) = validation
            .try_with(|v| {
                v.replay
                    .clone()
                    .map(|stash| (stash, !v.pending_edits.is_empty()))
            })
            .ok()
            .flatten()
        else {
            return;
        };
        if stash.replayed || waiting_on_parent {
            return;
        }
        let Some(emitted_raw) = stash.emitted_raw() else {
            return;
        };
        let next_pat = untrack(|| pattern_copy.get());
        if next_pat == stash.prev_pattern {
            return;
        }
        let Some(raw) = mask_handle.with_untracked(|s| s.raw().to_owned()) else {
            return;
        };
        if !stash.matches_raw(&next_pat, &raw, emitted_raw) {
            if !stash.matches_raw(&next_pat, &raw, &stash.prev_raw) {
                let _ = validation.try_write(|v| v.replay = None);
            }
            return;
        }
        let _ = validation.try_write(|v| {
            if let Some(s) = v.replay.as_mut() {
                s.replayed = true;
            }
        });
        let Some((prev, prev_raw, before, mut result)) =
            write_mask(mask_handle, has_handle, validation, pending, |state| {
                if *state.pattern() != next_pat {
                    let _ = state.set_pattern(next_pat.clone());
                }
                let prev = state.validation();
                let prev_raw = state.raw().to_owned();
                let before = state.formatted().to_owned();
                let result = stash.apply(state, next_pat);
                (prev, prev_raw, before, result)
            })
        else {
            return;
        };
        if result.raw != emitted_raw {
            result.changed = true;
            result.raw_changed = true;
            emit_result(prev, &prev_raw, result, &before);
        } else {
            publish_external(Some(result));
            let _ = validation.try_write(|v| {
                if !v.in_edit_flush {
                    v.replay = None;
                }
            });
        }
    };

    // Keep parent writes separate from preedit. A commit can deliver CompositionEnd and
    // Change in one host batch, so replay the latest parent value after the whole batch.
    let sync_external = move |text: &str, raw: bool| {
        let resolved: Option<String> = if raw {
            None
        } else {
            mask_handle.with_untracked(|s| {
                validation
                    .try_with(|v| {
                        v.replay
                            .as_ref()
                            .and_then(|stash| stash.echo_raw(s.pattern(), text))
                            .map(str::to_owned)
                    })
                    .ok()
                    .flatten()
            })
            .flatten()
        };
        let (text, raw) = match resolved.as_deref() {
            Some(echo_raw) => (echo_raw, true),
            None => (text, raw),
        };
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
            publish_external(write_mask(
                mask_handle,
                has_handle,
                validation,
                pending,
                |s| if raw { s.set_raw(text) } else { s.set_value(text) },
            ));
        }
    };
    let reconcile = is_controlled.then(|| {
        let bindings = StoredValue::new((raw_value.mount(), value.mount()));
        move |literal: bool, echoed: Option<(&str, &str)>| -> bool {
            if pattern_copy.is_reactive() {
                let _ = apply_pattern(untrack(|| pattern_copy.get()));
            }
            bindings
                .try_with(|(raw_value, value)| {
                    raw_value.with_str(|raw| match raw {
                        Some(text) if !literal => {
                            sync_external(text, true);
                            echoed.is_some_and(|(r, _)| text == r)
                        }
                        Some(_) => false,
                        None => value.with_str(|formatted| match formatted {
                            Some(text) => {
                                sync_external(text, false);
                                echoed.is_some_and(|(_, f)| text == f)
                            }
                            None => {
                                pending.set(false);
                                false
                            }
                        }),
                    })
                })
                .unwrap_or(false)
        }
    });

    let emit_result = move |prev_val: MaskValidationState,
                            prev_raw: &str,
                            res: MaskEditResult,
                            raw_input: &str| {
        if mask_handle.with_untracked(InputMaskState::is_composing) != Some(false) {
            return;
        }
        if res.formatted != raw_input {
            bump(value_gen);
        }
        publish_selection(&res.formatted);
        if !res.changed {
            return;
        }
        if res.raw_changed {
            let _ = validation.try_write(|v| {
                if let Some(stash) = v.replay.as_mut() {
                    stash.record_emitted(&res.raw, &res.formatted);
                }
            });
        }
        if let Some(cb) = on_change {
            let _ = cb.try_call(res.formatted.clone());
        }
        if res.raw_changed
            && validation.is_alive()
            && let Some(cb) = on_raw_change
        {
            let _ = cb.try_call(res.raw.clone());
        }
        if !validation.is_alive() {
            return;
        }
        let parent_echoed = if let Some(read_parent) = reconcile
            && (res.raw_changed || (on_change.is_some() && on_raw_change.is_none()))
        {
            untrack(|| read_parent(!res.raw_changed, Some((&res.raw, &res.formatted))))
        } else {
            false
        };
        let _ = validation.try_write(|v| {
            if !v.in_change_flush {
                v.in_change_flush = true;
                // The owner can unmount in response to on_change (including literal-only edits).
                // Run after all sibling effects and before Submit or Blur.
                on_post_mount(move || {
                    if validation
                        .try_write(|v| {
                            v.in_change_flush = false;
                            v.in_edit_flush = false;
                        })
                        .is_ok()
                    {
                        deliver();
                    }
                });
            }
        });
        if !res.raw_changed {
            return;
        }
        let _ = mask_handle.with_untracked(|state| {
            validation.with_mut(|v| {
                v.on_edit_reconciled(state, prev_val, prev_raw, &res.raw, is_controlled, parent_echoed);
            });
        });
    };

    let replay_now = move || {
        try_replay(&|prev, prev_raw, result, next| emit_result(prev, prev_raw, result, next));
    };
    if let Some(read_parent) = reconcile {
        // Created BEFORE the pattern effect so same-tick `model.set(...) + pattern.set(...)`
        // classifies the parent write (`forget_user()` on Miss) before pattern sync runs.
        // Subscribes to the parent, never to keystrokes; an unchanged direct write is still an answer.
        create_effect(move || {
            let _ = read_parent(false, None);
            if pending.get() {
                return;
            }
            let (matched, need_deliver) = mask_handle
                .with_untracked(|state| validation.with_mut(|v| v.reconcile_parent(state)))
                .unwrap_or((false, false));
            if matched {
                replay_now();
            }
            if need_deliver && validation.try_with(|v| !v.in_change_flush) == Ok(true) {
                on_post_mount(deliver);
            }
        });
    }
    // Sync standalone external pattern changes without subscribing to `mask_handle.state`.
    create_effect(move || {
        let next_pat = pattern_copy.get();
        if apply_pattern(next_pat) {
            let composing = mask_handle.with_untracked(InputMaskState::is_composing) == Some(true);
            let held = pending.try_with(|p| *p) == Ok(true);
            let need_deliver = mask_handle
                .with_untracked(|state| {
                    validation.with_mut(|v| v.on_pattern_switched(state, held, composing))
                })
                .unwrap_or(false);
            if need_deliver {
                on_post_mount(deliver);
            }
        }
        replay_now();
    });

    let finish = move || {
        if mask_handle.with_untracked(InputMaskState::is_composing) != Some(true) {
            return;
        }
        let Some((prev, prev_raw, before)) = mask_handle.with_untracked(|s| {
            (s.validation(), s.raw().to_owned(), s.formatted().to_owned())
        }) else {
            return;
        };
        let Some(result) = write_mask(
            mask_handle,
            has_handle,
            validation,
            pending,
            InputMaskState::finish_composition,
        ) else {
            return;
        };
        if !pending.get() && (result.changed || before != result.formatted) {
            emit_result(prev, &prev_raw, result, &before);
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
            capture();
            let _ = validation.try_write(Validation::begin_input_event);
            let _ = write_mask(
                mask_handle,
                has_handle,
                validation,
                pending,
                InputMaskState::begin_composition,
            );
        })
        .on_composition_end(move |_: String| finish())
        .on_change_with_selection(move |(next, post): (String, Option<TextSelection>)| {
            if !pending.is_alive()
                || pending.get()
                    && mask_handle.with_untracked(InputMaskState::is_composing) == Some(false)
            {
                return;
            }
            capture();
            let _ = validation.try_write(Validation::begin_input_event);
            let caret = post.map(|s| s.focus as usize);
            let sel = mask_handle.selection();
            if pattern_copy.is_reactive()
                && let Some(stash) = mask_handle
                    .with_untracked(|state| Replay::capture(state, sel, next.clone(), caret))
            {
                let _ = validation.try_write(|v| v.replay = Some(stash));
            }
            if let Some((prev, prev_raw, result)) =
                write_mask(mask_handle, has_handle, validation, pending, |state| {
                    let prev = state.validation();
                    let prev_raw = state.raw().to_owned();
                    (prev, prev_raw, state.apply_change_at(&next, caret))
                })
            {
                let raw_changed = result.raw_changed;
                emit_result(prev, &prev_raw, result, &next);
                if !raw_changed {
                    let _ = validation.try_write(|v| v.replay = None);
                }
                replay_now();
            }
        })
        .on_blur(move |()| {
            finish();
            let blur_epoch = validation.try_with(|v| v.edit_epoch).unwrap_or(0);
            if pending.try_with(|p| *p) == Ok(true)
                || validation.try_with(|v| v.in_change_flush) == Ok(true)
            {
                let _ = validation.try_write(|v| v.blur_pending = true);
            }
            defer_after_deliver(validation, pending, deliver, move || run_blur(blur_epoch));
        });

    if let Some(cb) = on_submit {
        input_b = input_b.on_submit(move |text: String| {
            defer_after_deliver(validation, pending, deliver, move || {
                let _ = cb.try_call(text);
            });
        });
    }

    input_b.build()
}
