//! Runtime lifecycle helpers for [`crate::components::inputs::mask::InputMask`]: external-handle
//! epoch tracking, IME-safe parent syncing, causal pending queries, pre-input settlement, and
//! replay execution.

use nativeview_primitives::input_mask::{
    InputMaskHandle, InputMaskState, MaskEditResult, MaskPattern, MaskValidationState,
};
use nativeview_reactive::{
    CopyProp, StoredValue, ancestor_owner_will_run, effect_direct_dep_version_sum,
    effect_dirty_count, effect_will_run, has_pending_payload_ancestor_owner, untrack,
};

use crate::components::inputs::mask::pump::schedule_deliver;
use crate::components::inputs::mask::validation::{ParentValue, Validation};

const MAX_SETTLE_ITERS: usize = 16;

/// Syncs the surface's [`nativeview_reactive::SharedAtomBridge`] if dirty so UI-thread
/// `SharedSignal::set` / `SharedAtom::set` writes immediately mark downstream reactive effects.
pub fn sync_shared_bridge(validation: StoredValue<Validation>) {
    let bridge = validation
        .try_with(|v| v.shared_bridge.clone())
        .ok()
        .flatten();
    if let Some(bridge) = bridge
        && bridge.has_dirty()
    {
        bridge.sync_dirty();
    }
}

/// Returns the current monotonic `dirty_count` of `reconcile_effect` (syncing any dirty shared
/// bridge first), or `0` if uncontrolled/disposed.
pub fn reconcile_dirty_count(validation: StoredValue<Validation>) -> u64 {
    sync_shared_bridge(validation);
    validation
        .try_with(|v| v.reconcile_effect.map(effect_dirty_count))
        .ok()
        .flatten()
        .unwrap_or(0)
}

/// Returns the wrapping sum of current versions for all direct (non-`Memo`) dependencies of
/// `reconcile_effect` (syncing any dirty shared bridge first), distinguishing explicit direct
/// parent reassertions from unchanged `Memo` upstream mutations even after eager `settle_effects`.
pub fn reconcile_direct_dep_version_sum(validation: StoredValue<Validation>) -> u64 {
    sync_shared_bridge(validation);
    validation
        .try_with(|v| v.reconcile_effect.map(effect_direct_dep_version_sum))
        .ok()
        .flatten()
        .unwrap_or(0)
}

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

/// Returns the current `dirty_count` of `reconcile_effect` when it will actually run on the next
/// flush (respecting `Memo` early cutoff and scope activity/fault state) and has not already been
/// settled eagerly before a same-batch edit.
pub fn pending_reconcile_dirty_count(validation: StoredValue<Validation>) -> Option<u64> {
    sync_shared_bridge(validation);
    let (eff, settled_dc) = validation
        .try_with(|v| (v.reconcile_effect, v.pre_blur_settled.as_ref().map(|(d, _)| *d)))
        .ok()?;
    let eff = eff?;
    if !effect_will_run(eff) {
        return None;
    }
    let dc = effect_dirty_count(eff);
    (settled_dc != Some(dc)).then_some(dc)
}

/// Returns the current `dirty_count` of `pattern_effect` when it will actually run on the next
/// flush and has not already been settled eagerly before a same-batch edit.
pub fn pending_pattern_dirty_count(validation: StoredValue<Validation>) -> Option<u64> {
    sync_shared_bridge(validation);
    let (eff, settled_dc) = validation
        .try_with(|v| (v.pattern_effect, v.pre_blur_pattern_settled))
        .ok()?;
    let eff = eff?;
    if !effect_will_run(eff) {
        return None;
    }
    let dc = effect_dirty_count(eff);
    (settled_dc != Some(dc)).then_some(dc)
}

/// Returns `true` when an enclosing control-flow scope owner (`Show` / `Match` / `ErrorBoundary`)
/// is pending and will run on the next flush.
pub fn ancestor_unmount_pending(validation: StoredValue<Validation>) -> bool {
    sync_shared_bridge(validation);
    let Ok(mask_scope) = validation.try_with(|v| v.mask_scope) else {
        return false;
    };
    ancestor_owner_will_run(mask_scope)
}

/// Returns `true` when an enclosing `WithPayload` scope owner (`Show` / `Match` /
/// `ErrorBoundary`) is pending and requires [`nativeview_reactive::flush_with_payload`].
pub fn payload_ancestor_unmount_pending(validation: StoredValue<Validation>) -> bool {
    sync_shared_bridge(validation);
    let Ok(mask_scope) = validation.try_with(|v| v.mask_scope) else {
        return false;
    };
    has_pending_payload_ancestor_owner(mask_scope)
}

/// Returns `true` when any direct causal effect (`reconcile`, `pattern`, or ancestor unmount)
/// awaits a flush.
pub fn has_pending_causal_effects(validation: StoredValue<Validation>) -> bool {
    sync_shared_bridge(validation);
    pending_reconcile_dirty_count(validation).is_some()
        || pending_pattern_dirty_count(validation).is_some()
        || ancestor_unmount_pending(validation)
}

/// Returns `true` when this mask has an active change flush, an undelivered validation transition,
/// an unsettled causal `reconcile`/`pattern` effect, or a pending enclosing unmount owner.
pub fn has_pending_causal_work(validation: StoredValue<Validation>) -> bool {
    sync_shared_bridge(validation);
    let (in_change_flush, has_delivery, mask_scope) = match validation.try_with(|v| {
        (
            v.in_change_flush,
            v.accepted || !v.ready.is_empty(),
            v.mask_scope,
        )
    }) {
        Ok(state) => state,
        Err(_) => return false,
    };
    in_change_flush
        || has_delivery
        || pending_reconcile_dirty_count(validation).is_some()
        || pending_pattern_dirty_count(validation).is_some()
        || ancestor_owner_will_run(mask_scope)
}

/// Reports whether a terminal (`on_blur` / `on_submit`) must defer behind causal pending work
/// or an already-queued terminal rather than running synchronously in host order.
pub fn should_defer_terminal(
    validation: StoredValue<Validation>,
    pending: StoredValue<bool>,
) -> bool {
    pending.try_with(|p| *p) == Ok(true)
        || validation
            .try_with(|v| v.pre_edit_pump_active || !v.deferred_terminals.is_empty())
            .unwrap_or(false)
        || has_pending_causal_work(validation)
}

/// Settles pending causal effects, validation deliveries, and queued terminals (`Blur` / `Submit`)
/// before a same-batch edit or composition starts (skipped when IME is held or an enclosing
/// unmount is already pending).
pub fn settle_before_input(
    validation: StoredValue<Validation>,
    pending: StoredValue<bool>,
    settle_effects: impl Fn() -> bool,
    capture: impl Fn(),
    deliver: impl Fn() + Copy + 'static,
) {
    if pending.try_with(|p| *p) == Ok(true)
        || validation
            .try_with(|v| v.pre_edit_pump_active)
            .unwrap_or(false)
        || ancestor_unmount_pending(validation)
    {
        return;
    }
    let has_terminals = validation
        .try_with(|v| !v.deferred_terminals.is_empty())
        .unwrap_or(false);
    if !has_terminals {
        if pending_reconcile_dirty_count(validation).is_some()
            || pending_pattern_dirty_count(validation).is_some()
        {
            for _ in 0..MAX_SETTLE_ITERS {
                if !validation.is_alive()
                    || ancestor_unmount_pending(validation)
                    || !settle_effects()
                {
                    break;
                }
            }
            capture();
            let need_deliver = validation
                .try_write(|v| {
                    v.finish_edit_flush_only();
                    !v.in_change_flush
                        && !v.pre_edit_pump_active
                        && (v.accepted || !v.ready.is_empty())
                })
                .unwrap_or(false);
            if need_deliver {
                schedule_deliver(validation, deliver);
            }
        }
        return;
    }
    let settle_fixpoint = || {
        for _ in 0..MAX_SETTLE_ITERS {
            if !validation.is_alive() || ancestor_unmount_pending(validation) {
                return;
            }
            let did_effects = settle_effects();
            if validation.try_write(Validation::finish_change_flush).is_err() {
                return;
            }
            let had_delivery = validation
                .try_with(|v| v.accepted || !v.ready.is_empty())
                .unwrap_or(false);
            if had_delivery {
                deliver();
            }
            if !did_effects && !had_delivery {
                break;
            }
        }
    };
    settle_fixpoint();
    while validation.is_alive() && !ancestor_unmount_pending(validation) {
        let next = validation
            .try_write(|v| v.deferred_terminals.pop_front())
            .ok()
            .flatten();
        let Some(term) = next else {
            break;
        };
        (term.action)();
        settle_fixpoint();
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

/// Returns `true` when an out-of-flush `Memo`-backed parent equals `last_reconciled_parent`
/// (true early cutoff after transient mid-batch `A -> B -> A` probes).
pub fn is_unchanged_memo_parent(
    validation: StoredValue<Validation>,
    parent: &Option<ParentValue>,
    active_is_memo: bool,
) -> bool {
    active_is_memo
        && validation
            .try_with(|v| !v.in_edit_flush && v.last_reconciled_parent.as_ref() == Some(parent))
            .unwrap_or(false)
}

/// Consumes `pre_blur_settled` if Wave 1's `reconcile_effect` matches the parent already settled
/// eagerly before a same-batch edit (for `Memo`-backed bindings, equal `parent` matches even if
/// an unrelated upstream mutation bumped `dirty_count`), OR returns `true` on an unchanged
/// out-of-flush `Memo` parent.
pub fn skip_already_reconciled(
    validation: StoredValue<Validation>,
    parent: &Option<ParentValue>,
    active_is_memo: bool,
) -> bool {
    validation
        .try_write(|v| {
            if let Some((dc, settled_parent)) = v.pre_blur_settled.take()
                && &settled_parent == parent
                && (active_is_memo
                    || v.reconcile_effect
                        .is_some_and(|e| effect_dirty_count(e) == dc))
            {
                return true;
            }
            active_is_memo && !v.in_edit_flush && v.last_reconciled_parent.as_ref() == Some(parent)
        })
        .unwrap_or(false)
}

/// Consumes `pre_blur_pattern_settled` if Wave 1's `pattern_effect` still has the exact
/// `dirty_count` already settled eagerly before a same-batch edit.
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
