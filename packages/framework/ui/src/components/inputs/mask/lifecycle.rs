//! Runtime lifecycle helpers for [`crate::components::inputs::mask::InputMask`]: external-handle
//! epoch tracking, IME-safe parent syncing, causal terminal deferral, and pre-input settlement.

use nativeview_primitives::input_mask::{
    InputMaskHandle, InputMaskState, MaskEditResult, MaskPattern, MaskValidationState,
};
use nativeview_reactive::{
    CopyProp, StoredValue, ancestor_owner_will_run, effect_dirty_count, effect_will_run,
    has_pending_wave_effects, on_post_mount, untrack,
};

use crate::components::inputs::mask::validation::{DeferredTerminal, ParentValue, Validation};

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

fn ancestor_unmount_pending(validation: StoredValue<Validation>) -> bool {
    sync_shared_bridge(validation);
    let Ok(mask_scope) = validation.try_with(|v| v.mask_scope) else {
        return false;
    };
    ancestor_owner_will_run(mask_scope)
}

fn has_pending_causal_effects_or_waves(validation: StoredValue<Validation>) -> bool {
    sync_shared_bridge(validation);
    pending_reconcile_dirty_count(validation).is_some()
        || pending_pattern_dirty_count(validation).is_some()
        || ancestor_unmount_pending(validation)
        || has_pending_wave_effects()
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
            .try_with(|v| !v.deferred_terminals.is_empty())
            .unwrap_or(false)
        || has_pending_causal_work(validation)
}

fn pump_deferred_terminal(validation: StoredValue<Validation>) {
    loop {
        if !validation.is_alive() {
            return;
        }
        let pre_edit_active = validation
            .try_with(|v| v.pre_edit_pump_active)
            .unwrap_or(false);
        // Yield 1 post-mount round if pre-edit delivery, causal effects, pending deliveries, or
        // enclosing unmounts remain ahead of our queued terminal.
        if pre_edit_active || has_pending_causal_work(validation) {
            let has_work = validation
                .try_with(|v| !v.deferred_terminals.is_empty())
                .unwrap_or(false);
            if has_work {
                on_post_mount(move || pump_deferred_terminal(validation));
            } else {
                let _ = validation.try_write(|v| v.terminal_pump_scheduled = false);
            }
            return;
        }
        let next = validation
            .try_write(|v| v.deferred_terminals.pop_front())
            .ok()
            .flatten();
        let Some(term) = next else {
            let _ = validation.try_write(|v| v.terminal_pump_scheduled = false);
            return;
        };
        (term.action)();
        if !validation.is_alive() {
            return;
        }
        let has_more = validation
            .try_with(|v| !v.deferred_terminals.is_empty())
            .unwrap_or(false);
        if !has_more {
            let _ = validation.try_write(|v| v.terminal_pump_scheduled = false);
            return;
        }
        // Yield 1 round if `action()` dirtied causal work OR any reactive wave effect (so 2-hop
        // sibling effects like `close_req -> show` or `switch_req -> pattern` flush first); clean
        // consecutive terminals drain in this same round without burning flush rounds.
        if has_pending_causal_work(validation) || has_pending_wave_effects() {
            on_post_mount(move || pump_deferred_terminal(validation));
            return;
        }
    }
}

/// Runs `action` immediately when this mask's causal graph is at rest (preserving exact host
/// event order), or queues it into `Validation::deferred_terminals` to run after reconcile and
/// `deliver()`, yielding whenever a terminal dirties causal or sibling wave work.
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
            let epoch = v.edit_epoch;
            v.deferred_terminals.push_back(DeferredTerminal {
                epoch,
                action: Box::new(action),
            });
            v.pump_deliver_ime |= has_pending_ime;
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
                let deliver_ime = validation
                    .try_write(|v| std::mem::take(&mut v.pump_deliver_ime))
                    .unwrap_or(false);
                if deliver_ime {
                    deliver();
                }
                on_post_mount(move || pump_deferred_terminal(validation));
            }
        });
    }
}

fn pump_pre_edit_and_deliver(
    validation: StoredValue<Validation>,
    deliver_ready_up_to: impl Fn(u64) + Copy + 'static,
    deliver: impl Fn() + Copy + 'static,
) {
    loop {
        if !validation.is_alive() {
            return;
        }
        let pre_epoch = validation
            .try_with(|v| {
                v.deferred_terminals
                    .front()
                    .filter(|t| t.epoch < v.edit_epoch)
                    .map(|t| t.epoch)
            })
            .ok()
            .flatten();
        let Some(term_epoch) = pre_epoch else {
            if has_pending_causal_effects_or_waves(validation) {
                let _ = validation.try_write(|v| v.pre_edit_pump_active = true);
                on_post_mount(move || {
                    pump_pre_edit_and_deliver(validation, deliver_ready_up_to, deliver);
                });
                return;
            }
            let _ = validation.try_write(|v| v.pre_edit_pump_active = false);
            deliver();
            return;
        };
        let had_prior_ready = validation
            .try_with(|v| v.ready.front().is_some_and(|r| r.epoch <= term_epoch))
            .unwrap_or(false);
        if had_prior_ready {
            deliver_ready_up_to(term_epoch);
            if !validation.is_alive() {
                return;
            }
            if has_pending_causal_effects_or_waves(validation) {
                let _ = validation.try_write(|v| v.pre_edit_pump_active = true);
                on_post_mount(move || {
                    pump_pre_edit_and_deliver(validation, deliver_ready_up_to, deliver);
                });
                return;
            }
        }
        let next = validation
            .try_write(|v| {
                if v.deferred_terminals
                    .front()
                    .is_some_and(|t| t.epoch < v.edit_epoch)
                {
                    v.deferred_terminals.pop_front()
                } else {
                    None
                }
            })
            .ok()
            .flatten();
        if let Some(term) = next {
            (term.action)();
        }
        if !validation.is_alive() {
            return;
        }
        if has_pending_causal_effects_or_waves(validation) {
            let _ = validation.try_write(|v| v.pre_edit_pump_active = true);
            on_post_mount(move || {
                pump_pre_edit_and_deliver(validation, deliver_ready_up_to, deliver);
            });
            return;
        }
    }
}

/// Finishes the active change flush in Round 1 and delivers validation transitions, running any
/// pre-change deferred terminals (after strictly earlier `ready` transitions and re-yielding if
/// either dirties causal/wave effects) before delivering newer transitions.
pub fn finish_change_flush_and_deliver(
    validation: StoredValue<Validation>,
    deliver_ready_up_to: impl Fn(u64) + Copy + 'static,
    deliver: impl Fn() + Copy + 'static,
) {
    if validation.try_write(Validation::finish_change_flush).is_err() {
        return;
    }
    let has_pre_edit = validation
        .try_with(|v| {
            v.deferred_terminals
                .front()
                .is_some_and(|t| t.epoch < v.edit_epoch)
        })
        .unwrap_or(false);
    if has_pre_edit {
        pump_pre_edit_and_deliver(validation, deliver_ready_up_to, deliver);
    } else {
        deliver();
    }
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
    if pending.try_with(|p| *p) == Ok(true) || ancestor_unmount_pending(validation) {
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
                    !v.in_change_flush && (v.accepted || !v.ready.is_empty())
                })
                .unwrap_or(false);
            if need_deliver {
                on_post_mount(move || {
                    if validation.is_alive() {
                        deliver();
                    }
                });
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

/// Consumes `pre_blur_settled` if Wave 1's `reconcile_effect` matches the parent already settled
/// eagerly before a same-batch edit (for `Memo`-backed bindings, equal `parent` matches even if
/// an unrelated upstream mutation bumped `dirty_count`), OR returns `true` when an out-of-flush
/// `Memo`-backed notification matches `last_reconciled_parent` (true early cutoff after transient
/// mid-batch `A -> B -> A` probes).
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
