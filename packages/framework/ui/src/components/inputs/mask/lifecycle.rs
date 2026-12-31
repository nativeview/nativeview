//! Runtime lifecycle helpers for [`crate::components::inputs::mask::InputMask`]: external-handle
//! epoch tracking, IME-safe parent syncing, causal terminal deferral, and pre-blur settlement.

use nativeview_primitives::input_mask::{
    InputMaskHandle, InputMaskState, MaskEditResult, MaskPattern, MaskValidationState,
};
use nativeview_reactive::{
    CopyProp, StoredValue, effect_dirty_count, has_pending_ancestor_owner, is_effect_pending,
    on_post_mount, untrack,
};

use crate::components::inputs::mask::validation::{ParentValue, Validation};

/// Writes `mask_handle` on behalf of `InputMask`, checking first for any earlier same-wave
/// mutation via an external handle and recording the resulting `write_epoch` afterward.
pub fn write_mask<R>(
    mask_handle: InputMaskHandle,
    has_external_handle: bool,
    validation: StoredValue<Validation>,
    f: impl FnOnce(&mut InputMaskState) -> R,
) -> Option<R> {
    if has_external_handle {
        let _ = mask_handle.with_untracked(|state| {
            validation.with_mut(|v| v.detect_external_handle(state));
        });
    }
    let out = mask_handle.write(f)?;
    if has_external_handle {
        let epoch = mask_handle.write_epoch();
        let _ = validation.try_write(|v| v.record_editor_epoch(epoch));
    }
    Some(out)
}

/// Syncs a controlled parent value into `mask_handle`, keeping parent writes separate from IME
/// preedit and resolving formatted echoes of pre-switch displays via `Validation::replay`.
pub fn sync_external_value(
    mask_handle: InputMaskHandle,
    has_external_handle: bool,
    validation: StoredValue<Validation>,
    pending: StoredValue<bool>,
    text: &str,
    raw: bool,
) -> Option<MaskEditResult> {
    let resolved: Option<String> = if raw {
        None
    } else {
        mask_handle
            .with_untracked(|s| {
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
    let (composing, changed) = mask_handle.with_untracked(|s| {
        let changed = if s.raw() == text {
            !s.matches_raw(text)
        } else if raw {
            !s.matches_raw(&s.pattern().sanitize_raw(text))
        } else {
            s.committed_formatted() != text && !s.matches_raw(&s.pattern().extract_raw(text))
        };
        (s.is_composing(), changed)
    })?;
    pending.set(composing && changed);
    if composing && changed {
        let _ = mask_handle.with(InputMaskState::is_composing);
        None
    } else if changed {
        write_mask(mask_handle, has_external_handle, validation, |s| {
            if raw {
                s.set_raw(text)
            } else {
                s.set_value(text)
            }
        })
    } else {
        None
    }
}

/// Returns `true` when this mask's own `reconcile`/`pattern` effects, an active change flush,
/// or an enclosing control-flow scope owner (`Show`/`Match`/`For`/etc.) is pending a flush.
pub fn has_pending_causal_effects(validation: StoredValue<Validation>) -> bool {
    validation
        .try_with(|v| {
            v.in_change_flush
                || v.reconcile_effect.is_some_and(is_effect_pending)
                || v.pattern_effect.is_some_and(is_effect_pending)
                || has_pending_ancestor_owner(v.mask_scope)
        })
        .unwrap_or(false)
}

/// Reports whether a terminal (`on_blur` / `on_submit`) must defer behind causal pending work
/// or an already-queued terminal rather than running synchronously in host order.
pub fn should_defer_terminal(
    validation: StoredValue<Validation>,
    pending: StoredValue<bool>,
) -> bool {
    pending.try_with(|p| *p) == Ok(true)
        || validation
            .try_with(|v| v.terminal_pump_scheduled || !v.deferred_terminals.is_empty())
            .unwrap_or(false)
        || has_pending_causal_effects(validation)
}

fn schedule_two_hop_pump(validation: StoredValue<Validation>) {
    on_post_mount(move || {
        if validation.is_alive() {
            on_post_mount(move || pump_deferred_terminal(validation));
        }
    });
}

fn pump_deferred_terminal(validation: StoredValue<Validation>) {
    if !validation.is_alive() {
        return;
    }
    // If an earlier terminal on another mask dirtied our causal effects or an enclosing unmount,
    // yield 2 hops so the next wave reconciles and Round N+1 runs `deliver()` first.
    if has_pending_causal_effects(validation) {
        let has_work = validation
            .try_with(|v| !v.deferred_terminals.is_empty())
            .unwrap_or(false);
        if has_work {
            schedule_two_hop_pump(validation);
        } else {
            let _ = validation.try_write(|v| v.terminal_pump_scheduled = false);
        }
        return;
    }
    let next = validation
        .try_write(|v| {
            v.terminal_pump_scheduled = false;
            v.deferred_terminals.pop_front()
        })
        .ok()
        .flatten();
    if let Some(action) = next {
        action();
    }
    let schedule_next = validation
        .try_write(|v| {
            if !v.deferred_terminals.is_empty() && !v.terminal_pump_scheduled {
                v.terminal_pump_scheduled = true;
                true
            } else {
                false
            }
        })
        .unwrap_or(false);
    if schedule_next {
        // Always wait 2 hops after running a terminal so effects dirtied by `action()`
        // (`model.set`, `pattern.set`, or `show.set(false)`) flush and deliver before the next
        // queued terminal runs.
        schedule_two_hop_pump(validation);
    }
}

/// Runs `action` immediately when this mask's causal graph is at rest (preserving exact host
/// event order), or queues it into `Validation::deferred_terminals` to pump one terminal per
/// 2-hop post-mount cycle after reconcile and `deliver()` so any `Show` unmount cancels later
/// terminals.
pub fn defer_after_deliver(
    validation: StoredValue<Validation>,
    pending: StoredValue<bool>,
    deliver: impl Fn() + 'static,
    action: impl FnOnce() + 'static,
) {
    if !should_defer_terminal(validation, pending) {
        action();
        return;
    }
    let has_pending_ime = pending.try_with(|p| *p) == Ok(true);
    let schedule_pump = validation
        .try_write(|v| {
            v.deferred_terminals.push_back(Box::new(action));
            if !v.terminal_pump_scheduled {
                v.terminal_pump_scheduled = true;
                true
            } else {
                false
            }
        })
        .unwrap_or(false);
    if schedule_pump {
        on_post_mount(move || {
            if validation.is_alive() {
                if has_pending_ime {
                    deliver();
                }
                on_post_mount(move || pump_deferred_terminal(validation));
            }
        });
    }
}

/// Settles pending pre-blur causal effects, validation delivery, and queued terminals before a
/// same-batch post-blur edit or composition starts (skipped if IME is held or an enclosing
/// unmount is already pending).
pub fn settle_pre_blur_if_needed(
    validation: StoredValue<Validation>,
    pending: StoredValue<bool>,
    settle_effects: impl Fn(),
    deliver: impl Fn(),
) {
    let should_settle = pending.try_with(|p| *p) != Ok(true)
        && validation
            .try_with(|v| v.blur_pending && !has_pending_ancestor_owner(v.mask_scope))
            .unwrap_or(false);
    if !should_settle {
        return;
    }
    settle_effects();
    if validation.try_write(Validation::finish_change_flush).is_err() {
        return;
    }
    deliver();
    while validation.is_alive() {
        if validation
            .try_with(|v| has_pending_ancestor_owner(v.mask_scope))
            .unwrap_or(true)
        {
            break;
        }
        let next = validation
            .try_write(|v| v.deferred_terminals.pop_front())
            .ok()
            .flatten();
        let Some(action) = next else {
            break;
        };
        action();
        if !validation.is_alive()
            || validation
                .try_with(|v| has_pending_ancestor_owner(v.mask_scope))
                .unwrap_or(true)
        {
            break;
        }
        settle_effects();
        deliver();
    }
}

/// Checks whether a one-shot [`crate::components::inputs::mask::replay::Replay`] can replay
/// against a switched reactive pattern and emits or publishes the resulting edit.
#[allow(clippy::too_many_arguments)]
pub fn run_replay(
    pattern_copy: CopyProp<MaskPattern>,
    mask_handle: InputMaskHandle,
    has_handle: bool,
    validation: StoredValue<Validation>,
    pending: StoredValue<bool>,
    has_on_change: bool,
    is_raw_bound: impl FnOnce() -> bool,
    publish_external: impl Fn(Option<MaskEditResult>),
    emit_result: &dyn Fn(MaskValidationState, MaskEditResult, &str, bool),
) {
    if !pattern_copy.is_reactive()
        || pending.try_with(|p| *p) == Ok(true)
        || mask_handle.with_untracked(InputMaskState::is_composing) == Some(true)
    {
        return;
    }
    if has_handle {
        let _ = mask_handle.with_untracked(|state| {
            validation.with_mut(|v| v.detect_external_handle(state));
        });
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
    let Some((emitted_raw, emitted_fmt)) = stash.emitted_raw().zip(stash.emitted_formatted())
    else {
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
    let Some((prev, before, mut result)) = write_mask(mask_handle, has_handle, validation, |state| {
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
    let raw_changed = result.raw != emitted_raw;
    let fmt_sync = !is_raw_bound() && has_on_change && result.formatted != emitted_fmt;
    if raw_changed || fmt_sync {
        result.changed = true;
        result.raw_changed = raw_changed;
        emit_result(prev, result, &before, true);
    } else {
        publish_external(Some(result));
        let _ = validation.try_write(|v| {
            if !v.in_edit_flush {
                v.replay = None;
            }
        });
    }
}

/// Returns the current `dirty_count` of `reconcile_effect` when it is pending and not yet
/// covered by `pre_blur_settled`.
pub fn pending_reconcile_dirty_count(validation: StoredValue<Validation>) -> Option<u64> {
    validation
        .try_with(|v| {
            v.reconcile_effect
                .filter(|&e| is_effect_pending(e))
                .and_then(|e| {
                    let dc = effect_dirty_count(e);
                    (v.pre_blur_settled.as_ref().map(|(d, _)| *d) != Some(dc)).then_some(dc)
                })
        })
        .ok()
        .flatten()
}

/// Returns the current `dirty_count` of `pattern_effect` when it is pending and not yet covered
/// by `pre_blur_pattern_settled`.
pub fn pending_pattern_dirty_count(validation: StoredValue<Validation>) -> Option<u64> {
    validation
        .try_with(|v| {
            v.pattern_effect
                .filter(|&e| is_effect_pending(e))
                .and_then(|e| {
                    let dc = effect_dirty_count(e);
                    (v.pre_blur_pattern_settled != Some(dc)).then_some(dc)
                })
        })
        .ok()
        .flatten()
}

/// Consumes `pre_blur_settled` if Wave 1's `reconcile_effect` still has the exact `dirty_count`
/// and `parent` already settled eagerly before a same-batch post-blur edit.
pub fn consume_pre_blur_reconcile(
    validation: StoredValue<Validation>,
    parent: &Option<ParentValue>,
) -> bool {
    validation
        .try_write(|v| {
            let Some((dc, settled_parent)) = v.pre_blur_settled.take() else {
                return false;
            };
            v.reconcile_effect
                .is_some_and(|e| effect_dirty_count(e) == dc)
                && &settled_parent == parent
        })
        .unwrap_or(false)
}

/// Consumes `pre_blur_pattern_settled` if Wave 1's `pattern_effect` still has the exact
/// `dirty_count` already settled eagerly before a same-batch post-blur edit.
pub fn consume_pre_blur_pattern(validation: StoredValue<Validation>) -> bool {
    validation
        .try_write(|v| {
            let Some(dc) = v.pre_blur_pattern_settled.take() else {
                return false;
            };
            v.pattern_effect
                .is_some_and(|e| effect_dirty_count(e) == dc)
        })
        .unwrap_or(false)
}

