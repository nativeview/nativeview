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
pub mod guard;
#[cfg(feature = "text-input")]
#[doc(hidden)]
pub mod lifecycle;
#[cfg(feature = "text-input")]
#[doc(hidden)]
pub mod pump;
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
    Callback, LocalSignal, SharedAtomBridge, StoredValue, create_effect, current_scope_id,
    try_use_context, untrack,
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
use binding::{BindingKind, MountedBindings};
#[cfg(feature = "text-input")]
use guard::{
    UnwindAbortGuard, abort_batch, enter_mask_operation, mask_fault_epoch, mask_faulted_since,
    purge_if_fault_epoch_changed,
};
#[cfg(feature = "text-input")]
use lifecycle::{
    consume_pre_blur_pattern, deliver_ready, finish_mask_composition,
    is_unchanged_no_refusal_parent, pending_pattern_dirty_count, pending_reconcile_dirty_count,
    reconcile_dirty_count, run_replay, settle_before_input, should_defer_terminal,
    skip_already_reconciled, sync_external_value, write_mask,
};
#[cfg(feature = "text-input")]
use pump::{defer_after_deliver, schedule_change_flush, schedule_deliver};
#[cfg(feature = "text-input")]
use replay::Replay;
#[cfg(feature = "text-input")]
use validation::{ParentValue, Validation};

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

    let mask_scope = current_scope_id();
    let shared_bridge = try_use_context::<SharedAtomBridge>();
    let validation = StoredValue::new(
        mask_handle
            .with_untracked(|s| Validation::from_state(s, mask_scope, shared_bridge.clone()))
            .unwrap_or_else(|| {
                Validation::new(MaskValidationState::Empty, mask_scope, shared_bridge)
            }),
    );
    let pending = StoredValue::new(false);
    let has_handle = handle.is_some();
    if has_handle {
        create_effect(move || {
            let _ = mask_handle.with(|state| {
                validation.with_mut(|v| v.reconcile_handle_effect(state));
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
    let deliver_ready_up_to = move |max_epoch: u64| {
        deliver_ready(
            validation,
            mask_scope,
            max_epoch,
            on_validation_change,
            on_complete,
        );
    };
    let deliver = move || {
        capture();
        let _ = validation.try_write(Validation::settle_replay_if_idle);
        deliver_ready_up_to(u64::MAX);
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

    let check_external_handle = move || {
        if has_handle {
            let _ = mask_handle.with_untracked(|state| {
                validation.with_mut(|v| v.detect_external_handle(state));
            });
        }
    };

    let apply_pattern = move |next_pat: MaskPattern| -> bool {
        check_external_handle();
        let needs_update = mask_handle
            .with_untracked(|s| *s.pattern() != next_pat)
            .unwrap_or(false);
        if needs_update {
            publish_external(write_mask(mask_handle, has_handle, validation, |s| {
                s.set_pattern(next_pat)
            }));
        }
        needs_update
    };

    // Keep parent writes separate from preedit. A commit can deliver CompositionEnd and
    // Change in one host batch, so replay the latest parent value after the whole batch.
    let sync_external = move |text: &str, raw: bool| {
        publish_external(sync_external_value(
            mask_handle,
            has_handle,
            validation,
            pending,
            text,
            raw,
        ));
    };
    let bindings = is_controlled.then(|| StoredValue::new(MountedBindings::mount(raw_value, value)));
    let direct_versions = move || -> (u64, u64) {
        bindings
            .and_then(|b| b.try_with(MountedBindings::direct_versions).ok())
            .unwrap_or((0, 0))
    };
    let reconcile = bindings.map(|bindings| {
        move |literal: bool, sync: bool| -> Option<(Option<ParentValue>, BindingKind)> {
            let (parent, active_kind) = bindings.try_with(MountedBindings::read_parent).ok()?;
            if sync {
                if pattern_copy.is_reactive() {
                    let _ = apply_pattern(untrack(|| pattern_copy.get()));
                }
                match &parent {
                    Some(p) if p.is_raw && !literal => sync_external(&p.text, true),
                    Some(p) if !p.is_raw => sync_external(&p.text, false),
                    None => pending.set(false),
                    _ => {}
                }
            }
            Some((parent, active_kind))
        }
    });

    let try_replay =
        move |emit_result: &dyn Fn(MaskValidationState, MaskEditResult, &str, bool)| {
            run_replay(
                pattern_copy,
                mask_handle,
                has_handle,
                validation,
                pending,
                on_change.is_some(),
                || {
                    reconcile
                        .and_then(|read| untrack(|| read(false, false)))
                        .and_then(|(p, _)| p)
                        .is_some_and(|p| p.is_raw)
                },
                publish_external,
                emit_result,
            );
        };

    let emit_result = move |prev_val: MaskValidationState,
                            res: MaskEditResult,
                            raw_input: &str,
                            from_replay: bool| {
        if mask_handle.with_untracked(InputMaskState::is_composing) != Some(false) {
            return;
        }
        let start_epoch = mask_fault_epoch(validation);
        let _abort = UnwindAbortGuard::new(validation, start_epoch);
        if res.formatted != raw_input {
            bump(value_gen);
        }
        publish_selection(&res.formatted);
        if !res.changed {
            return;
        }
        let prev_parent = if res.raw_changed || from_replay {
            reconcile
                .and_then(|read| untrack(|| read(false, false)))
                .and_then(|(p, _)| p)
        } else {
            None
        };
        let res_pattern = (res.raw_changed || from_replay)
            .then(|| mask_handle.with_untracked(|s| s.pattern().clone()))
            .flatten();
        let versions_before = direct_versions();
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
        if !validation.is_alive() || mask_faulted_since(validation, start_epoch) {
            abort_batch(validation);
            return;
        }
        if res.raw_changed
            && let Some(cb) = on_raw_change
        {
            let _ = cb.try_call(res.raw.clone());
        }
        if !validation.is_alive() || mask_faulted_since(validation, start_epoch) {
            abort_batch(validation);
            return;
        }
        let next_binding = if let Some(read_parent) = reconcile
            && (res.raw_changed || from_replay || (on_change.is_some() && on_raw_change.is_none()))
        {
            untrack(|| read_parent(!res.raw_changed && !from_replay, true))
        } else {
            None
        };
        let (next_parent, active_kind) = next_binding.unwrap_or((None, BindingKind::Closure));
        let dirty_after = reconcile_dirty_count(validation);
        let versions_after = direct_versions();
        let parent_reasserted = !active_kind.no_same_value_refusal()
            && next_parent.as_ref().is_some_and(|p| {
                if p.is_raw {
                    versions_after.0 != versions_before.0
                } else {
                    versions_after.1 != versions_before.1
                }
            });
        schedule_change_flush(validation, deliver_ready_up_to, deliver);
        if !res.raw_changed && !from_replay {
            return;
        }
        if let Some(pat) = res_pattern {
            let _ = validation.try_write(|v| {
                v.on_edit_reconciled(
                    prev_val,
                    &res.raw,
                    &res.formatted,
                    &pat,
                    prev_parent.as_ref(),
                    next_parent.as_ref(),
                    parent_reasserted,
                    active_kind,
                    dirty_after,
                );
            });
        }
    };

    let replay_now = move || {
        try_replay(&|prev, result, next, from_replay| emit_result(prev, result, next, from_replay));
    };
    let apply_parent = move |parent: &Option<ParentValue>, dc: u64, active_kind: BindingKind| -> bool {
        if pattern_copy.is_reactive() {
            let _ = apply_pattern(untrack(|| pattern_copy.get()));
        }
        match parent {
            Some(p) => sync_external(&p.text, p.is_raw),
            None => pending.set(false),
        }
        if pending.get() {
            return false;
        }
        let (matched, need_deliver) = mask_handle
            .with_untracked(|state| {
                validation.with_mut(|v| {
                    v.last_reconciled_parent = Some(parent.clone());
                    v.reconcile_parent(state, parent.as_ref(), dc, active_kind)
                })
            })
            .unwrap_or((false, false));
        if matched {
            replay_now();
        }
        need_deliver
    };
    let sync_pattern_now = move |next_pat: MaskPattern| -> bool {
        let need_deliver = if apply_pattern(next_pat) {
            let composing = mask_handle.with_untracked(InputMaskState::is_composing) == Some(true);
            let held = pending.try_with(|p| *p) == Ok(true);
            mask_handle
                .with_untracked(|state| {
                    validation.with_mut(|v| v.on_pattern_switched(state, held, composing))
                })
                .unwrap_or(false)
        } else {
            false
        };
        replay_now();
        need_deliver
    };
    if let Some(read_parent) = reconcile {
        // Created BEFORE the pattern effect so same-tick `model.set(...) + pattern.set(...)`
        // classifies the parent write (`forget_user()` on Miss) before pattern sync runs.
        // Subscribes to the parent, never to keystrokes; an unchanged direct write is still an answer.
        let eff = create_effect(move || {
            purge_if_fault_epoch_changed(validation);
            let Some((parent, active_kind)) = read_parent(false, false) else {
                return;
            };
            if !pending.get() && skip_already_reconciled(validation, &parent, active_kind) {
                return;
            }
            let dc = reconcile_dirty_count(validation);
            if apply_parent(&parent, dc, active_kind) {
                schedule_deliver(validation, deliver);
            }
        });
        let _ = validation.try_write(|v| v.reconcile_effect = Some(eff));
    }
    // Sync standalone external pattern changes without subscribing to `mask_handle.state`.
    let pat_eff = create_effect(move || {
        purge_if_fault_epoch_changed(validation);
        let next_pat = pattern_copy.get();
        if consume_pre_blur_pattern(validation) {
            return;
        }
        if sync_pattern_now(next_pat) {
            schedule_deliver(validation, deliver);
        }
    });
    let _ = validation.try_write(|v| v.pattern_effect = Some(pat_eff));

    let settle_effects = move || -> bool {
        let mut did_work = false;
        if let Some(read_parent) = reconcile
            && let Some(dc) = pending_reconcile_dirty_count(validation)
            && let Some((parent, active_kind)) = untrack(|| read_parent(false, false))
        {
            let start_epoch = mask_fault_epoch(validation);
            did_work = true;
            if pending.get() || !is_unchanged_no_refusal_parent(validation, &parent, active_kind) {
                let _ = apply_parent(&parent, dc, active_kind);
            }
            if validation.is_alive() && !mask_faulted_since(validation, start_epoch) {
                let _ = validation.try_write(|v| {
                    v.pre_blur_settled = Some((dc, active_kind, parent.clone()));
                });
            }
        }
        if let Some(dc) = pending_pattern_dirty_count(validation) {
            let start_epoch = mask_fault_epoch(validation);
            did_work = true;
            let next_pat = untrack(|| pattern_copy.get());
            let _ = sync_pattern_now(next_pat);
            if validation.is_alive() && !mask_faulted_since(validation, start_epoch) {
                let _ = validation.try_write(|v| v.pre_blur_pattern_settled = Some(dc));
            }
        }
        did_work
    };

    let finish = move || {
        finish_mask_composition(mask_handle, has_handle, validation, pending, emit_result);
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
            let Some(start_epoch) = enter_mask_operation(validation) else {
                return;
            };
            settle_before_input(validation, pending, settle_effects, capture, deliver);
            if !validation.is_alive() || mask_faulted_since(validation, start_epoch) {
                return;
            }
            capture();
            let _ = validation.try_write(Validation::begin_input_event);
            let _ = write_mask(
                mask_handle,
                has_handle,
                validation,
                InputMaskState::begin_composition,
            );
        })
        .on_composition_end(move |_: String| finish())
        .on_change_with_selection(move |(next, post): (String, Option<TextSelection>)| {
            if !pending.is_alive() {
                return;
            }
            let Some(start_epoch) = enter_mask_operation(validation) else {
                return;
            };
            if pending.get()
                && mask_handle.with_untracked(InputMaskState::is_composing) == Some(false)
            {
                return;
            }
            settle_before_input(validation, pending, settle_effects, capture, deliver);
            if !validation.is_alive() || mask_faulted_since(validation, start_epoch) {
                return;
            }
            capture();
            let _ = validation.try_write(Validation::begin_input_event);
            let caret = post.map(|s| s.focus as usize);
            let sel = mask_handle.selection();
            let next_stash = pattern_copy
                .is_reactive()
                .then(|| {
                    mask_handle
                        .with_untracked(|state| Replay::capture(state, sel, next.clone(), caret))
                })
                .flatten();
            if let Some((prev, result)) =
                write_mask(mask_handle, has_handle, validation, |state| {
                    (state.validation(), state.apply_change_at(&next, caret))
                })
            {
                if result.raw_changed
                    && let Some(stash) = next_stash
                {
                    let _ = validation.try_write(|v| v.replay = Some(stash));
                }
                emit_result(prev, result, &next, false);
                if validation.is_alive() && !mask_faulted_since(validation, start_epoch) {
                    replay_now();
                }
            }
        })
        .on_blur(move |()| {
            let Some(start_epoch) = enter_mask_operation(validation) else {
                return;
            };
            finish();
            if !validation.is_alive() || mask_faulted_since(validation, start_epoch) {
                return;
            }
            let blur_epoch = validation.try_with(|v| v.edit_epoch).unwrap_or(0);
            if should_defer_terminal(validation, pending) {
                let _ = validation.try_write(|v| v.blur_pending = true);
            }
            defer_after_deliver(validation, pending, deliver, move || run_blur(blur_epoch));
        });

    if let Some(cb) = on_submit {
        input_b = input_b.on_submit(move |text: String| {
            if enter_mask_operation(validation).is_none() {
                return;
            }
            defer_after_deliver(validation, pending, deliver, move || {
                let _ = cb.try_call(text);
            });
        });
    }

    input_b.build()
}
