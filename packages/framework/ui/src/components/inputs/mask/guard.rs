//! Fault-epoch checks, batch abort cleanup, and generation-tagged RAII hook guards for
//! [`crate::components::inputs::mask::InputMask`].

use std::collections::VecDeque;

use nativeview_reactive::{
    StoredValue, Trigger, create_effect_with_payload_in_scope, has_pending_wave_effects, in_scope,
    is_scope_faulted, on_post_mount, scope_fault_epoch,
};

use crate::components::inputs::mask::validation::{ParkedResume, Validation};

/// Cap on consecutive non-causal `has_pending_wave_effects()` yields in one terminal pump cycle
/// (strictly below `MAX_FLUSH_ROUNDS = 16` so high-volume unrelated signal updates drain cleanly
/// without tripping cycle detection while multi-hop sibling effects still settle first).
const MAX_WAVE_YIELDS: u8 = 8;

/// Identifies which post-mount pump/hook owns a [`PumpFlagGuard`] and its generation token.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PumpFlag {
    /// Terminal pump (`run_terminal_round1` / `pump_deferred_terminal`) with `terminal_pump_gen`.
    Terminal(u64),
    /// Pre-edit settlement pump (`pump_pre_edit_and_deliver`) with `pre_edit_pump_gen`.
    PreEdit(u64),
    /// Change-flush post-mount completion hook with `change_flush_gen`.
    ChangeFlush(u64),
    /// Standalone guarded delivery hook with `deliver_hook_gen`.
    Deliver(u64),
}

/// Returns the current monotonic `scope_fault_epoch` for this mask's owning scope.
pub fn mask_fault_epoch(validation: StoredValue<Validation>) -> u64 {
    validation
        .try_with(|v| scope_fault_epoch(v.mask_scope))
        .unwrap_or(0)
}

/// Returns `true` when this mask's owning scope (or an ancestor inside its boundary) is faulted.
pub fn mask_is_faulted(validation: StoredValue<Validation>) -> bool {
    validation
        .try_with(|v| v.mask_scope)
        .ok()
        .is_some_and(is_scope_faulted)
}

/// Returns `true` when this mask's scope is disposed, currently faulted, or has advanced past
/// `expected_epoch` (catching child faults, own-boundary `is_own_boundary` faults, `record_error`,
/// and same-batch `fault + clear_errors()` uniformly).
pub fn mask_faulted_since(validation: StoredValue<Validation>, expected_epoch: u64) -> bool {
    validation
        .try_with(|v| {
            is_scope_faulted(v.mask_scope) || scope_fault_epoch(v.mask_scope) != expected_epoch
        })
        .unwrap_or(true)
}

/// Resets aborted batch queues, flags, pending proposals, and eager-settlement markers in-place,
/// restoring `last_reported` if undelivered transitions were discarded and marking
/// `aborted_undelivered` so Frame 2 delivers transitions even if `mask_handle` kept the same state.
pub fn clear_aborted_batch_fields(v: &mut Validation) {
    if let Some(first) = v.ready.front() {
        v.last_reported = first.prev_reported;
    }
    v.aborted_undelivered = true;
    v.pre_blur_settled = None;
    v.pre_blur_pattern_settled = None;
    v.last_reconciled_parent = None;
    v.deferred_terminals.clear();
    v.blur_pending = false;
    v.accepted = false;
    v.ready.clear();
    v.pump_deliver_ime = false;
    v.terminal_pump_scheduled = false;
    v.pre_edit_pump_active = false;
    v.wave_yields = 0;
    v.deliver_hook_gen = v.deliver_hook_gen.wrapping_add(1);
    v.terminal_pump_gen = v.terminal_pump_gen.wrapping_add(1);
    v.pre_edit_pump_gen = v.pre_edit_pump_gen.wrapping_add(1);
    v.last_fault_epoch = scope_fault_epoch(v.mask_scope);
    v.forget_user();
    v.finish_change_flush();
}

/// Clears aborted batch queues, pending proposals, and parked resume closures (dropping any
/// parked [`PumpFlagGuard`]s outside `validation`'s borrow so flags always reset cleanly).
pub fn abort_batch(validation: StoredValue<Validation>) {
    let dropped_resume = validation
        .try_write(|v| {
            let parked = std::mem::take(&mut v.payload_resume_callbacks);
            clear_aborted_batch_fields(v);
            parked
        })
        .ok();
    drop(dropped_resume);
    let _ = validation.try_write(clear_aborted_batch_fields);
}

/// Purges stale pre-fault queues, proposals, flags, and parked resume closures if the mask's
/// scope (or an ancestor in its boundary) faulted since this mask last observed it.
pub fn purge_if_fault_epoch_changed(validation: StoredValue<Validation>) {
    let Ok((mask_scope, seen_epoch)) =
        validation.try_with(|v| (v.mask_scope, v.last_fault_epoch))
    else {
        return;
    };
    if scope_fault_epoch(mask_scope) != seen_epoch {
        abort_batch(validation);
    }
}

/// Returns `None` if the mask is disposed or currently faulted; otherwise purges any stale
/// pre-fault state and returns the current `scope_fault_epoch` to guard the operation.
pub fn enter_mask_operation(validation: StoredValue<Validation>) -> Option<u64> {
    if !validation.is_alive() || mask_is_faulted(validation) {
        return None;
    }
    purge_if_fault_epoch_changed(validation);
    Some(mask_fault_epoch(validation))
}

/// Validates that a post-mount hook is still live, matches its active generation token, and has
/// not crossed a scope/boundary fault (even if `clear_errors()` already ran before `flush()`).
pub fn enter_hook(validation: StoredValue<Validation>, flag: PumpFlag, expected_epoch: u64) -> bool {
    if !validation.is_alive() {
        return false;
    }
    let matches_gen = validation
        .try_with(|v| match flag {
            PumpFlag::ChangeFlush(g) => v.change_flush_gen == g,
            PumpFlag::Deliver(g) => {
                v.deliver_hook_gen == g && !v.in_change_flush && !v.pre_edit_pump_active
            }
            PumpFlag::Terminal(g) => v.terminal_pump_gen == g,
            PumpFlag::PreEdit(g) => v.pre_edit_pump_gen == g,
        })
        .unwrap_or(false);
    if !matches_gen {
        return false;
    }
    if mask_faulted_since(validation, expected_epoch) {
        abort_batch(validation);
        return false;
    }
    true
}

/// Posts a hook closure onto `on_post_mount` inside this mask's owning scope.
pub fn on_mask_post_mount(validation: StoredValue<Validation>, f: impl FnOnce() + 'static) {
    if let Ok(scope) = validation.try_with(|v| v.mask_scope) {
        in_scope(scope, || on_post_mount(f));
    }
}

/// Evaluates `probe` and returns `None` if the mask was already disposed or faulted, or
/// became disposed/faulted (including own-boundary or same-batch `fault + clear_errors()`)
/// during the probe.
pub fn probe_causal(
    validation: StoredValue<Validation>,
    expected_epoch: u64,
    probe: impl FnOnce() -> bool,
) -> Option<bool> {
    if !validation.is_alive() || mask_faulted_since(validation, expected_epoch) {
        return None;
    }
    let val = probe();
    (validation.is_alive() && !mask_faulted_since(validation, expected_epoch)).then_some(val)
}

/// Reports whether a pump should yield another post-mount round for causal or budgeted wave work.
pub fn should_yield_pump(validation: StoredValue<Validation>, causal: bool) -> bool {
    if causal {
        return true;
    }
    if has_pending_wave_effects()
        && validation
            .try_with(|v| v.wave_yields < MAX_WAVE_YIELDS)
            .unwrap_or(false)
    {
        let _ = validation.try_write(|v| v.wave_yields = v.wave_yields.saturating_add(1));
        return true;
    }
    false
}

/// Bridges a post-mount resume closure across a payload-less `flush()` when an enclosing
/// `WithPayload` owner (`Show` / `ErrorBoundary`) is pending, stamping `expected_epoch` so any
/// fault occurring before or while parked discards the stale closure on recovery.
pub fn defer_until_payload_flush(
    validation: StoredValue<Validation>,
    expected_epoch: u64,
    resume: impl FnOnce() + 'static,
) {
    let trigger = validation
        .try_write(|v| {
            v.payload_resume_callbacks.push_back(ParkedResume {
                fault_epoch: expected_epoch,
                cb: Box::new(resume),
            });
            if let Some(trig) = v.payload_resume_trigger {
                Some(trig)
            } else {
                let trig = Trigger::new_in_scope(v.mask_scope);
                let mask_scope = v.mask_scope;
                v.payload_resume_trigger = Some(trig);
                create_effect_with_payload_in_scope(mask_scope, move |_| {
                    trig.track();
                    let Some(cur_epoch) = enter_mask_operation(validation) else {
                        return;
                    };
                    let Ok((live, stale)) = validation.try_write(|v| {
                        let mut live = VecDeque::new();
                        let mut stale = VecDeque::new();
                        while let Some(entry) = v.payload_resume_callbacks.pop_front() {
                            if entry.fault_epoch != cur_epoch {
                                stale.push_back(entry.cb);
                            } else {
                                live.push_back(entry.cb);
                            }
                        }
                        (live, stale)
                    }) else {
                        return;
                    };
                    drop(stale);
                    for cb in live {
                        on_post_mount(cb);
                    }
                });
                Some(trig)
            }
        })
        .ok()
        .flatten();
    if let Some(trig) = trigger {
        trig.notify();
    }
}

/// RAII guard clearing aborted batch queues if a callback panics or advances `scope_fault_epoch`
/// (including own-boundary faults and same-batch `fault + clear_errors()`).
pub struct UnwindAbortGuard {
    validation: StoredValue<Validation>,
    expected_epoch: u64,
}

impl UnwindAbortGuard {
    /// Creates an abort guard scoped to `validation` at `expected_epoch`.
    pub fn new(validation: StoredValue<Validation>, expected_epoch: u64) -> Self {
        Self {
            validation,
            expected_epoch,
        }
    }
}

impl Drop for UnwindAbortGuard {
    fn drop(&mut self) {
        if std::thread::panicking() || mask_faulted_since(self.validation, self.expected_epoch) {
            abort_batch(self.validation);
        }
    }
}

/// RAII guard ensuring `terminal_pump_scheduled`, `pre_edit_pump_active`, `in_change_flush`, and
/// guarded delivery hooks can never wedge or leave stale `v.accepted` if `flush_inner` drops
/// `post_mount_hooks` (e.g. on `MAX_FLUSH_ROUNDS` or a faulted scope) or a callback panics/faults.
pub struct PumpFlagGuard {
    validation: StoredValue<Validation>,
    flag: PumpFlag,
    fault_epoch: u64,
    is_hook: bool,
    armed: bool,
}

impl PumpFlagGuard {
    fn arm_with_epoch(
        validation: StoredValue<Validation>,
        flag: PumpFlag,
        fault_epoch: u64,
        is_hook: bool,
    ) -> Self {
        let _ = validation.try_write(|v| match flag {
            PumpFlag::Terminal(_) => v.terminal_pump_scheduled = true,
            PumpFlag::PreEdit(_) => v.pre_edit_pump_active = true,
            PumpFlag::ChangeFlush(_) => v.in_change_flush = true,
            PumpFlag::Deliver(_) => {}
        });
        Self {
            validation,
            flag,
            fault_epoch,
            is_hook,
            armed: true,
        }
    }

    /// Arms a guard for a scheduled post-mount hook closure at `expected_epoch` (aborts batch if
    /// dropped unexecuted).
    pub fn arm_hook_with_epoch(
        validation: StoredValue<Validation>,
        flag: PumpFlag,
        expected_epoch: u64,
    ) -> Self {
        Self::arm_with_epoch(validation, flag, expected_epoch, true)
    }

    /// Arms a guard for an actively executing pump body at `expected_epoch`.
    pub fn arm_active_with_epoch(
        validation: StoredValue<Validation>,
        flag: PumpFlag,
        expected_epoch: u64,
    ) -> Self {
        Self::arm_with_epoch(validation, flag, expected_epoch, false)
    }

    /// Disarms the guard upon normal handoff or hook execution start.
    pub fn disarm(mut self) {
        self.armed = false;
    }
}

impl Drop for PumpFlagGuard {
    fn drop(&mut self) {
        if self.armed {
            let unwinding = std::thread::panicking();
            let faulted = mask_faulted_since(self.validation, self.fault_epoch);
            let dropped_resume = self
                .validation
                .try_write(|v| {
                    let stale_gen = match self.flag {
                        PumpFlag::ChangeFlush(expected) => v.change_flush_gen != expected,
                        PumpFlag::Deliver(expected) => {
                            v.deliver_hook_gen != expected
                                || v.in_change_flush
                                || v.pre_edit_pump_active
                        }
                        PumpFlag::Terminal(expected) => v.terminal_pump_gen != expected,
                        PumpFlag::PreEdit(expected) => v.pre_edit_pump_gen != expected,
                    };
                    if stale_gen {
                        return VecDeque::new();
                    }
                    match self.flag {
                        PumpFlag::Terminal(_) => v.terminal_pump_scheduled = false,
                        PumpFlag::PreEdit(_) => v.pre_edit_pump_active = false,
                        PumpFlag::ChangeFlush(_) => v.finish_change_flush(),
                        PumpFlag::Deliver(_) => {}
                    }
                    let parked = if unwinding || faulted || self.is_hook {
                        let cbs = std::mem::take(&mut v.payload_resume_callbacks);
                        clear_aborted_batch_fields(v);
                        cbs
                    } else {
                        VecDeque::new()
                    };
                    if !v.pre_edit_pump_active && !v.terminal_pump_scheduled {
                        v.wave_yields = 0;
                    }
                    parked
                })
                .ok();
            drop(dropped_resume);
        }
    }
}
