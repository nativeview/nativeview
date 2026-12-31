//! Runtime lifecycle helpers for [`crate::components::inputs::mask::InputMask`]: external-handle
//! epoch tracking, IME-safe parent syncing, causal pending queries, pre-input settlement, and
//! replay execution.

use nativeview_primitives::input_mask::{
    InputMaskHandle, InputMaskState, MaskEditResult, MaskPattern, MaskValidationState,
};
use nativeview_reactive::{
    Callback, CopyProp, ScopeId, StoredValue, ancestor_owner_will_run, effect_dirty_count,
    effect_will_run, has_pending_payload_ancestor_owner, is_scope_faulted, scope_fault_epoch,
    untrack,
};

use crate::components::inputs::mask::binding::BindingKind;
use crate::components::inputs::mask::guard::{
    UnwindAbortGuard, abort_batch, enter_mask_operation, mask_fault_epoch, mask_faulted_since,
    mask_is_faulted,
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
        .try_with(|v| (v.reconcile_effect, v.pre_blur_settled.as_ref().map(|(d, _, _)| *d)))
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

/// Drains ready validation transitions up to `max_epoch`, stopping immediately if the mask is
/// unmounted or its owning scope faults (e.g. non-unwinding `throw_ui_error()`).
pub fn deliver_ready(
    validation: StoredValue<Validation>,
    mask_scope: ScopeId,
    max_epoch: u64,
    on_validation_change: Option<Callback<MaskValidationState>>,
    on_complete: Option<Callback<String>>,
) {
    let start_epoch = scope_fault_epoch(mask_scope);
    while let Ok(Some(item)) = validation.try_write(|v| {
        if is_scope_faulted(mask_scope) || scope_fault_epoch(mask_scope) != start_epoch {
            return None;
        }
        v.ready
            .front()
            .is_some_and(|r| r.epoch <= max_epoch)
            .then(|| v.ready.pop_front())
            .flatten()
    }) {
        if let Some(cb) = on_validation_change {
            let _ = cb.try_call(item.status);
        }
        if let (Some(text), Some(cb)) = (item.complete, on_complete)
            && validation.is_alive()
            && !is_scope_faulted(mask_scope)
            && scope_fault_epoch(mask_scope) == start_epoch
        {
            let _ = cb.try_call(text);
        }
    }
}

/// Settles pending causal effects, validation deliveries, and queued terminals (`Blur` / `Submit`)
/// before a same-batch edit or composition starts (skipped when IME is held, the mask scope is
/// faulted, or an enclosing unmount is already pending).
pub fn settle_before_input(
    validation: StoredValue<Validation>,
    pending: StoredValue<bool>,
    settle_effects: impl Fn() -> bool,
    capture: impl Fn(),
    deliver: impl Fn() + Copy + 'static,
) {
    let start_epoch = mask_fault_epoch(validation);
    if pending.try_with(|p| *p) == Ok(true)
        || mask_is_faulted(validation)
        || validation
            .try_with(|v| v.pre_edit_pump_active)
            .unwrap_or(false)
        || ancestor_unmount_pending(validation)
    {
        if mask_faulted_since(validation, start_epoch) {
            abort_batch(validation);
        }
        return;
    }
    let _abort = UnwindAbortGuard::new(validation, start_epoch);
    let has_terminals = validation
        .try_with(|v| !v.deferred_terminals.is_empty())
        .unwrap_or(false);
    if !has_terminals {
        let has_pending = pending_reconcile_dirty_count(validation).is_some()
            || pending_pattern_dirty_count(validation).is_some();
        if mask_faulted_since(validation, start_epoch) {
            abort_batch(validation);
            return;
        }
        if has_pending {
            for _ in 0..MAX_SETTLE_ITERS {
                if !validation.is_alive()
                    || mask_faulted_since(validation, start_epoch)
                    || ancestor_unmount_pending(validation)
                    || mask_faulted_since(validation, start_epoch)
                    || !settle_effects()
                {
                    break;
                }
            }
            if mask_faulted_since(validation, start_epoch) {
                abort_batch(validation);
                return;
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
                schedule_deliver(validation, start_epoch, deliver);
            }
        }
        return;
    }
    let settle_fixpoint = || {
        for _ in 0..MAX_SETTLE_ITERS {
            if !validation.is_alive() || ancestor_unmount_pending(validation) {
                return;
            }
            if mask_faulted_since(validation, start_epoch) {
                abort_batch(validation);
                return;
            }
            let did_effects = settle_effects();
            if !validation.is_alive() || mask_faulted_since(validation, start_epoch) {
                abort_batch(validation);
                return;
            }
            if validation.try_write(Validation::finish_change_flush).is_err() {
                return;
            }
            let had_delivery = validation
                .try_with(|v| v.accepted || !v.ready.is_empty())
                .unwrap_or(false);
            if had_delivery {
                deliver();
                if !validation.is_alive() || mask_faulted_since(validation, start_epoch) {
                    abort_batch(validation);
                    return;
                }
            }
            if !did_effects && !had_delivery {
                break;
            }
        }
    };
    settle_fixpoint();
    while validation.is_alive()
        && !mask_faulted_since(validation, start_epoch)
        && !ancestor_unmount_pending(validation)
    {
        let next = validation
            .try_write(|v| v.deferred_terminals.pop_front())
            .ok()
            .flatten();
        let Some(term) = next else {
            break;
        };
        (term.action)();
        if !validation.is_alive() || mask_faulted_since(validation, start_epoch) {
            abort_batch(validation);
            return;
        }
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
    let start_epoch = mask_fault_epoch(validation);
    let next_pat = untrack(|| pattern_copy.get());
    if mask_faulted_since(validation, start_epoch) {
        abort_batch(validation);
        return;
    }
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

fn same_reconciled_parent(
    last: &(Option<ParentValue>, BindingKind),
    parent: &Option<ParentValue>,
    active_kind: BindingKind,
) -> bool {
    &last.0 == parent
        && match (last.1, active_kind) {
            (BindingKind::NoSameValueRefusal, BindingKind::NoSameValueRefusal) => true,
            (BindingKind::Direct(lv), BindingKind::Direct(cv)) if lv != 0 && cv != 0 => lv == cv,
            _ => false,
        }
}

/// Returns `true` when an out-of-flush parent matches `last_reconciled_parent` with either
/// `NoSameValueRefusal` (`Memo`/`Static`) or an unchanged direct signal version (ignoring
/// incidental inactive `raw_value(None)` writes while still accepting explicit `value` refusals).
pub fn is_unchanged_reconciled_parent(
    validation: StoredValue<Validation>,
    parent: &Option<ParentValue>,
    active_kind: BindingKind,
) -> bool {
    validation
        .try_with(|v| {
            !v.in_edit_flush
                && v.last_reconciled_parent
                    .as_ref()
                    .is_some_and(|last| same_reconciled_parent(last, parent, active_kind))
        })
        .unwrap_or(false)
}

/// Consumes `pre_blur_settled` if Wave 1's `reconcile_effect` matches the parent (and active
/// binding kind/version) already settled eagerly before a same-batch edit, OR returns `true` on
/// an unchanged out-of-flush `Memo`/`Static` or same-version direct parent.
pub fn skip_already_reconciled(
    validation: StoredValue<Validation>,
    parent: &Option<ParentValue>,
    active_kind: BindingKind,
) -> bool {
    validation
        .try_write(|v| {
            if let Some((dc, settled_kind, settled_parent)) = v.pre_blur_settled.take()
                && &settled_parent == parent
                && match (settled_kind, active_kind) {
                    (BindingKind::NoSameValueRefusal, BindingKind::NoSameValueRefusal) => true,
                    (BindingKind::Direct(sv), BindingKind::Direct(cv)) if sv != 0 && cv != 0 => {
                        sv == cv
                    }
                    _ => v
                        .reconcile_effect
                        .is_some_and(|e| effect_dirty_count(e) == dc),
                }
            {
                return true;
            }
            !v.in_edit_flush
                && v.last_reconciled_parent
                    .as_ref()
                    .is_some_and(|last| same_reconciled_parent(last, parent, active_kind))
        })
        .unwrap_or(false)
}

/// Callback reading the active controlled parent value and binding kind.
pub type ParentReader<'a> = &'a dyn Fn(bool, bool) -> Option<(Option<ParentValue>, BindingKind)>;

/// Eagerly settles pending `reconcile_effect` / `pattern_effect` work before a same-batch input,
/// aborting immediately without mutating or recording `pre_blur_*settled` if any derived prop
/// read or causal probe faults.
#[allow(clippy::too_many_arguments)]
pub fn settle_mask_effects(
    validation: StoredValue<Validation>,
    pending: StoredValue<bool>,
    pattern_copy: CopyProp<MaskPattern>,
    read_parent: Option<ParentReader<'_>>,
    apply_parent: impl Fn(&Option<ParentValue>, u64, BindingKind) -> bool,
    sync_pattern_now: impl Fn(MaskPattern) -> bool,
) -> bool {
    let start_epoch = mask_fault_epoch(validation);
    let mut did_work = false;
    if let Some(read_parent) = read_parent {
        let dc = pending_reconcile_dirty_count(validation);
        if mask_faulted_since(validation, start_epoch) {
            abort_batch(validation);
            return false;
        }
        if let Some(dc) = dc {
            let read = untrack(|| read_parent(false, false));
            if mask_faulted_since(validation, start_epoch) {
                abort_batch(validation);
                return false;
            }
            if let Some((parent, active_kind)) = read {
                did_work = true;
                if pending.try_with(|p| *p) == Ok(true)
                    || !is_unchanged_reconciled_parent(validation, &parent, active_kind)
                {
                    let _ = apply_parent(&parent, dc, active_kind);
                }
                if !validation.is_alive() || mask_faulted_since(validation, start_epoch) {
                    abort_batch(validation);
                    return false;
                }
                let _ = validation.try_write(|v| {
                    v.pre_blur_settled = Some((dc, active_kind, parent.clone()));
                });
            }
        }
    }
    let pat_dc = pending_pattern_dirty_count(validation);
    if mask_faulted_since(validation, start_epoch) {
        abort_batch(validation);
        return false;
    }
    if let Some(dc) = pat_dc {
        let next_pat = untrack(|| pattern_copy.get());
        if mask_faulted_since(validation, start_epoch) {
            abort_batch(validation);
            return false;
        }
        did_work = true;
        let _ = sync_pattern_now(next_pat);
        if !validation.is_alive() || mask_faulted_since(validation, start_epoch) {
            abort_batch(validation);
            return false;
        }
        let _ = validation.try_write(|v| v.pre_blur_pattern_settled = Some(dc));
    }
    did_work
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

/// Finishes an active IME composition on `mask_handle` and forwards any committed change to
/// `emit_result` unless a parent-sync write is held pending or the mask scope has faulted.
pub fn finish_mask_composition(
    mask_handle: InputMaskHandle,
    has_external_handle: bool,
    validation: StoredValue<Validation>,
    pending: StoredValue<bool>,
    emit_result: impl FnOnce(MaskValidationState, MaskEditResult, &str, bool),
) {
    if enter_mask_operation(validation).is_none()
        || mask_handle.with_untracked(InputMaskState::is_composing) != Some(true)
    {
        return;
    }
    let Some((prev, before)) =
        mask_handle.with_untracked(|s| (s.validation(), s.formatted().to_owned()))
    else {
        return;
    };
    let Some(result) = write_mask(
        mask_handle,
        has_external_handle,
        validation,
        InputMaskState::finish_composition,
    ) else {
        return;
    };
    if pending.try_with(|p| *p) != Ok(true) && (result.changed || before != result.formatted) {
        emit_result(prev, result, &before, false);
    }
}
