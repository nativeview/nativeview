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
use validation::{Answer, Replay, Validation};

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

    let validation = StoredValue::new(Validation::new(
        mask_handle
            .with_untracked(InputMaskState::validation)
            .unwrap_or(MaskValidationState::Empty),
    ));
    let pending = StoredValue::new(false);
    // Only the external handle can reset the editor independently of a
    // model notification. Native edits and pattern projection are ours.
    let mark_write = move || {
        if handle.is_some() {
            let _ = validation.try_write(|v| v.editor_write = true);
        }
    };
    if handle.is_some() {
        create_effect(move || {
            let _ = mask_handle.with(|state| {
                validation.with_mut(|v| {
                    if !std::mem::take(&mut v.editor_write) && !pending.get() {
                        v.forget_user();
                        v.last_reported = Some(state.validation());
                    }
                });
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
    let run_blur = move || {
        if validation.try_write(Validation::forget_user).is_ok()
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
            mark_write();
            publish_external(mask_handle.write(|s| s.set_pattern(next_pat)));
        }
        needs_update
    };

    let try_replay = move |emit_result: &dyn Fn(MaskValidationState, MaskEditResult, &str)| {
        if !pattern_copy.is_reactive()
            || pending.try_with(|p| *p) == Ok(true)
            || mask_handle.with_untracked(InputMaskState::is_composing) == Some(true)
        {
            return;
        }
        let Some(stash) = validation.try_with(|v| v.replay.clone()).ok().flatten() else {
            return;
        };
        if stash.replayed {
            return;
        }
        let next_pat = untrack(|| pattern_copy.get());
        if next_pat == stash.prev_pattern {
            return;
        }
        let Some(raw) = mask_handle.with_untracked(|s| s.raw().to_owned()) else {
            return;
        };
        if raw != stash.emitted_raw {
            if raw != stash.prev_raw {
                let _ = validation.try_write(|v| v.replay = None);
            }
            return;
        }
        let _ = validation.try_write(|v| {
            if let Some(s) = v.replay.as_mut() {
                s.replayed = true;
            }
        });
        mark_write();
        let Some((prev, before, mut result)) = mask_handle.write(|state| {
            if *state.pattern() != next_pat {
                let _ = state.set_pattern(next_pat.clone());
            }
            let prev = state.validation();
            let before = state.formatted().to_owned();
            let result = stash.apply(state, next_pat);
            (prev, before, result)
        }) else {
            return;
        };
        if result.raw != stash.emitted_raw {
            result.changed = true;
            result.raw_changed = true;
            emit_result(prev, result, &before);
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
            mark_write();
            publish_external(mask_handle.write(|s| {
                if raw {
                    s.set_raw(text)
                } else {
                    s.set_value(text)
                }
            }));
        }
    };
    let reconcile = is_controlled.then(|| {
        let bindings = StoredValue::new((raw_value.mount(), value.mount()));
        move |literal: bool| {
            if pattern_copy.is_reactive() {
                let _ = apply_pattern(untrack(|| pattern_copy.get()));
            }
            let _ = bindings.try_with(|(raw_value, value)| {
                raw_value.with_str(|raw| match raw {
                    Some(text) if !literal => sync_external(text, true),
                    Some(_) => {}
                    None => value.with_str(|formatted| match formatted {
                        Some(text) => sync_external(text, false),
                        None => pending.set(false),
                    }),
                });
            });
        }
    });

    let emit_result = move |prev_val: MaskValidationState, res: MaskEditResult, raw_input: &str| {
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
                if let Some(stash) = v.replay.as_mut()
                    && stash.emitted_raw.is_empty()
                {
                    stash.emitted_raw.clone_from(&res.raw);
                    stash.emitted_formatted.clone_from(&res.formatted);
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
        if let Some(read_parent) = reconcile
            && (res.raw_changed || (on_change.is_some() && on_raw_change.is_none()))
        {
            untrack(|| read_parent(!res.raw_changed));
        }
        if !res.raw_changed {
            return;
        }
        let _ = mask_handle.with_untracked(|state| {
            validation.with_mut(|v| {
                if !v.in_edit_flush && v.pending_edits.is_empty() && !v.accepted {
                    v.last_reported = Some(prev_val);
                }
                if !v.in_edit_flush {
                    v.in_edit_flush = true;
                    // The owner can unmount in response to on_change. Run
                    // after all sibling effects and before Submit or Blur.
                    on_post_mount(move || {
                        if validation
                            .try_write(|v| {
                                v.in_edit_flush = false;
                                if v.pending_edits.is_empty() {
                                    v.replay = None;
                                }
                            })
                            .is_ok()
                        {
                            deliver();
                        }
                    });
                }
                if is_controlled && state.raw() != res.raw && state.validation() == prev_val {
                    v.propose(res.raw.clone());
                } else {
                    v.clear_answers();
                    v.accepted = true;
                    v.user_owned = true;
                }
            });
        });
    };

    let replay_now = move || {
        try_replay(&|prev, result, next| emit_result(prev, result, next));
    };
    if let Some(read_parent) = reconcile {
        // Created BEFORE the pattern effect so same-tick `model.set(...) + pattern.set(...)`
        // classifies the parent write (`forget_user()` on Miss) before pattern sync runs.
        // Subscribes to the parent, never to keystrokes; an unchanged direct write is still an answer.
        create_effect(move || {
            read_parent(false);
            if pending.get() {
                return;
            }
            let (matched, need_deliver) = mask_handle
                .with_untracked(|state| {
                    let mut matched = false;
                    let mut need_deliver = false;
                    validation.with_mut(|v| match v.answer_matches(state.raw()) {
                        Answer::Match => {
                            v.accepted = true;
                            v.user_owned = true;
                            matched = v.replay.as_ref().is_some_and(|s| !s.replayed);
                            if !matched && !v.in_edit_flush && v.pending_edits.is_empty() {
                                v.replay = None;
                            }
                            need_deliver = !v.in_edit_flush;
                        }
                        Answer::Evicted => {
                            if !v.in_edit_flush
                                && !v.accepted
                                && v.last_reported != Some(state.validation())
                            {
                                v.last_reported = None;
                            }
                        }
                        Answer::Miss if !v.in_edit_flush && !v.accepted => {
                            v.last_reported = Some(state.validation());
                        }
                        Answer::Miss => {}
                    });
                    (matched, need_deliver)
                })
                .unwrap_or((false, false));
            if matched {
                replay_now();
            }
            if need_deliver && validation.try_with(|v| !v.in_edit_flush) == Ok(true) {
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
            let _ = mask_handle.with_untracked(|state| {
                validation.with_mut(|v| {
                    if v.user_owned && !held && !composing {
                        v.accepted = true;
                        if !v.in_edit_flush {
                            on_post_mount(deliver);
                        }
                    } else if !v.user_owned {
                        v.last_reported = Some(state.validation());
                    }
                });
            });
        }
        replay_now();
    });

    let finish = move || {
        if mask_handle.with_untracked(InputMaskState::is_composing) != Some(true) {
            return;
        }
        let Some((prev, before)) =
            mask_handle.with_untracked(|s| (s.validation(), s.formatted().to_owned()))
        else {
            return;
        };
        mark_write();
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
            capture();
            mark_write();
            let _ = mask_handle.write(InputMaskState::begin_composition);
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
            mark_write();
            let caret = post.map(|s| s.focus as usize);
            let stash = mask_handle.with_untracked(|state| Replay {
                next: next.clone(),
                caret,
                prev_raw: state.raw().to_owned(),
                prev_formatted: state.formatted().to_owned(),
                prev_anchor: state.selection().anchor,
                prev_focus: state.selection().focus,
                prev_pattern: state.pattern().clone(),
                emitted_raw: String::new(),
                emitted_formatted: String::new(),
                replayed: false,
            });
            if pattern_copy.is_reactive()
                && let Some(stash) = stash
            {
                let _ = validation.try_write(|v| v.replay = Some(stash));
            }
            if let Some((prev, result)) =
                mask_handle.write(|state| (state.validation(), state.apply_change_at(&next, caret)))
            {
                let raw_changed = result.raw_changed;
                emit_result(prev, result, &next);
                if !raw_changed {
                    let _ = validation.try_write(|v| v.replay = None);
                }
                replay_now();
            }
        })
        .on_blur(move |()| {
            finish();
            if pending.try_with(|p| *p) == Ok(true) {
                // A reply held during preedit will reconcile in the upcoming wave.
                on_post_mount(move || {
                    deliver();
                    run_blur();
                });
            } else if validation.try_with(|v| v.in_edit_flush) == Ok(true) {
                // A parent hide from `on_change` is still mounted until reconcile.
                // Defer blur so that unmount cancels it and completion precedes it.
                on_post_mount(run_blur);
            } else {
                run_blur();
            }
        });

    if let Some(cb) = on_submit {
        input_b = input_b.on_submit(move |text: String| {
            let submit = move || {
                let _ = cb.try_call(text);
            };
            if validation.try_with(|v| v.in_edit_flush) == Ok(true) {
                on_post_mount(submit);
            } else {
                submit();
            }
        });
    }

    input_b.build()
}
