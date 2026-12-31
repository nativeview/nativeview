//! Post-mount terminal, change-flush, delivery, and pre-edit pumps with RAII flag and unwind
//! guards, generation-tagged hooks, fault-epoch validation of parked callbacks, wave-yield
//! budgeting, single-owner `schedule_deliver`, and payload-less `flush()` bridging for
//! [`crate::components::inputs::mask::InputMask`].

use std::collections::VecDeque;

use nativeview_reactive::{
    StoredValue, Trigger, create_effect_with_payload_in_scope, has_pending_wave_effects, in_scope,
    is_payloadless_flush, on_post_mount, scope_fault_epoch,
};

use crate::components::inputs::mask::lifecycle::{
    UnwindAbortGuard, clear_aborted_batch_fields, enter_mask_operation, has_pending_causal_effects,
    has_pending_causal_work, mask_is_faulted, payload_ancestor_unmount_pending,
    should_defer_terminal,
};
use crate::components::inputs::mask::validation::{DeferredTerminal, ParkedResume, Validation};

/// Cap on consecutive non-causal `has_pending_wave_effects()` yields in one terminal pump cycle
/// (strictly below `MAX_FLUSH_ROUNDS = 16` so high-volume unrelated signal updates drain cleanly
/// without tripping cycle detection while multi-hop sibling effects still settle first).
const MAX_WAVE_YIELDS: u8 = 8;

#[derive(Clone, Copy, PartialEq, Eq)]
enum PumpFlag {
    Terminal,
    PreEdit,
    ChangeFlush(u64),
    Deliver(u64),
}

fn on_mask_post_mount(validation: StoredValue<Validation>, f: impl FnOnce() + 'static) {
    if let Ok(scope) = validation.try_with(|v| v.mask_scope) {
        in_scope(scope, || on_post_mount(f));
    }
}

/// RAII guard ensuring `terminal_pump_scheduled`, `pre_edit_pump_active`, `in_change_flush`, and
/// guarded delivery hooks can never wedge or leave stale `v.accepted` if `flush_inner` drops
/// `post_mount_hooks` (e.g. on `MAX_FLUSH_ROUNDS` or a faulted scope) or a callback panics/faults.
struct PumpFlagGuard {
    validation: StoredValue<Validation>,
    flag: PumpFlag,
    fault_epoch: u64,
    is_hook: bool,
    armed: bool,
}

impl PumpFlagGuard {
    fn arm(validation: StoredValue<Validation>, flag: PumpFlag, is_hook: bool) -> Self {
        let fault_epoch = validation
            .try_write(|v| {
                match flag {
                    PumpFlag::Terminal => v.terminal_pump_scheduled = true,
                    PumpFlag::PreEdit => v.pre_edit_pump_active = true,
                    PumpFlag::ChangeFlush(_) => v.in_change_flush = true,
                    PumpFlag::Deliver(_) => {}
                }
                v.last_fault_epoch
            })
            .unwrap_or(0);
        Self {
            validation,
            flag,
            fault_epoch,
            is_hook,
            armed: true,
        }
    }

    fn arm_hook(validation: StoredValue<Validation>, flag: PumpFlag) -> Self {
        Self::arm(validation, flag, true)
    }

    fn arm_active(validation: StoredValue<Validation>, flag: PumpFlag) -> Self {
        Self::arm(validation, flag, false)
    }

    fn disarm(mut self) {
        self.armed = false;
    }
}

impl Drop for PumpFlagGuard {
    fn drop(&mut self) {
        if self.armed {
            let unwinding = std::thread::panicking();
            let faulted = mask_is_faulted(self.validation);
            let dropped_resume = self
                .validation
                .try_write(|v| {
                    let stale_gen = v.last_fault_epoch != self.fault_epoch
                        || match self.flag {
                            PumpFlag::ChangeFlush(expected) => v.change_flush_gen != expected,
                            PumpFlag::Deliver(expected) => {
                                v.deliver_hook_gen != expected
                                    || v.in_change_flush
                                    || v.pre_edit_pump_active
                            }
                            PumpFlag::Terminal | PumpFlag::PreEdit => false,
                        };
                    if stale_gen {
                        return VecDeque::new();
                    }
                    match self.flag {
                        PumpFlag::Terminal => v.terminal_pump_scheduled = false,
                        PumpFlag::PreEdit => v.pre_edit_pump_active = false,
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

fn should_yield_pump(validation: StoredValue<Validation>, causal: bool) -> bool {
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
/// `WithPayload` owner (`Show` / `ErrorBoundary`) is pending, stamping the scope's `fault_epoch`
/// so any fault occurring while parked discards the stale closure on recovery.
fn defer_until_payload_flush(validation: StoredValue<Validation>, resume: impl FnOnce() + 'static) {
    let trigger = validation
        .try_write(|v| {
            let fault_epoch = scope_fault_epoch(v.mask_scope);
            v.payload_resume_callbacks.push_back(ParkedResume {
                fault_epoch,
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
                    if !enter_mask_operation(validation) {
                        return;
                    }
                    let cur_epoch = scope_fault_epoch(mask_scope);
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

fn schedule_deliver_hook(
    validation: StoredValue<Validation>,
    deliver: impl Fn() + Copy + 'static,
) {
    let Ok(my_gen) = validation.try_write(|v| {
        v.deliver_hook_gen = v.deliver_hook_gen.wrapping_add(1);
        v.deliver_hook_gen
    }) else {
        return;
    };
    let guard = PumpFlagGuard::arm_hook(validation, PumpFlag::Deliver(my_gen));
    if is_payloadless_flush() && payload_ancestor_unmount_pending(validation) {
        defer_until_payload_flush(validation, move || {
            guard.disarm();
            deliver_now_or_defer_payload(validation, Some(my_gen), deliver);
        });
    } else {
        on_mask_post_mount(validation, move || {
            guard.disarm();
            deliver_now_or_defer_payload(validation, Some(my_gen), deliver);
        });
    }
}

fn deliver_now_or_defer_payload(
    validation: StoredValue<Validation>,
    expected_gen: Option<u64>,
    deliver: impl Fn() + Copy + 'static,
) {
    let active = validation
        .try_with(|v| {
            expected_gen.is_none_or(|g| v.deliver_hook_gen == g)
                && !v.in_change_flush
                && !v.pre_edit_pump_active
        })
        .unwrap_or(false);
    if !validation.is_alive() || mask_is_faulted(validation) || !active {
        return;
    }
    if is_payloadless_flush() && payload_ancestor_unmount_pending(validation) {
        schedule_deliver_hook(validation, deliver);
        return;
    }
    if should_yield_pump(validation, has_pending_causal_effects(validation)) {
        schedule_deliver_hook(validation, deliver);
        return;
    }
    let _ = validation.try_write(|v| {
        v.deliver_hook_gen = v.deliver_hook_gen.wrapping_add(1);
        if !v.pre_edit_pump_active && !v.terminal_pump_scheduled {
            v.wave_yields = 0;
        }
    });
    let _abort = UnwindAbortGuard::new(validation);
    deliver();
}

/// Schedules validation delivery on post-mount unless an active change flush or
/// `pump_pre_edit_and_deliver` already owns delivery, parking across payload-less `flush()`
/// whenever an enclosing `WithPayload` ancestor unmount is pending.
pub fn schedule_deliver(validation: StoredValue<Validation>, deliver: impl Fn() + Copy + 'static) {
    if validation
        .try_with(|v| v.in_change_flush || v.pre_edit_pump_active)
        .unwrap_or(true)
    {
        return;
    }
    schedule_deliver_hook(validation, deliver);
}

/// Arms `in_change_flush` with a generation-tagged RAII guard and advances `deliver_hook_gen` so
/// superseded `Deliver` hooks, faulted scopes, `MAX_FLUSH_ROUNDS` drops, or `settle_before_input`
/// can never wedge `in_change_flush` or clobber a newer edit.
pub fn schedule_change_flush(
    validation: StoredValue<Validation>,
    deliver_ready_up_to: impl Fn(u64) + Copy + 'static,
    deliver: impl Fn() + Copy + 'static,
) {
    let Ok(Some(my_gen)) = validation.try_write(|v| {
        if v.in_change_flush {
            None
        } else {
            v.in_change_flush = true;
            v.change_flush_gen = v.change_flush_gen.wrapping_add(1);
            v.deliver_hook_gen = v.deliver_hook_gen.wrapping_add(1);
            Some(v.change_flush_gen)
        }
    }) else {
        return;
    };
    let guard = PumpFlagGuard::arm_hook(validation, PumpFlag::ChangeFlush(my_gen));
    on_mask_post_mount(validation, move || {
        guard.disarm();
        finish_change_flush_and_deliver(validation, my_gen, deliver_ready_up_to, deliver);
    });
}

fn schedule_terminal_pump(validation: StoredValue<Validation>) {
    let guard = PumpFlagGuard::arm_hook(validation, PumpFlag::Terminal);
    on_mask_post_mount(validation, move || {
        guard.disarm();
        pump_deferred_terminal(validation);
    });
}

fn pump_deferred_terminal(validation: StoredValue<Validation>) {
    let active_guard = PumpFlagGuard::arm_active(validation, PumpFlag::Terminal);
    loop {
        if !validation.is_alive() || mask_is_faulted(validation) {
            return;
        }
        let has_work = validation
            .try_with(|v| !v.deferred_terminals.is_empty())
            .unwrap_or(false);
        if !has_work {
            return;
        }
        if is_payloadless_flush() && payload_ancestor_unmount_pending(validation) {
            active_guard.disarm();
            let guard = PumpFlagGuard::arm_hook(validation, PumpFlag::Terminal);
            defer_until_payload_flush(validation, move || {
                guard.disarm();
                pump_deferred_terminal(validation);
            });
            return;
        }
        let busy_pre = validation
            .try_with(|v| v.in_change_flush || v.pre_edit_pump_active)
            .unwrap_or(false);
        if should_yield_pump(validation, busy_pre || has_pending_causal_work(validation)) {
            active_guard.disarm();
            schedule_terminal_pump(validation);
            return;
        }
        let next = validation
            .try_write(|v| v.deferred_terminals.pop_front())
            .ok()
            .flatten();
        let Some(term) = next else {
            return;
        };
        (term.action)();
        if !validation.is_alive() || mask_is_faulted(validation) {
            return;
        }
        let has_more = validation
            .try_with(|v| !v.deferred_terminals.is_empty())
            .unwrap_or(false);
        if !has_more {
            return;
        }
        if should_yield_pump(validation, has_pending_causal_work(validation)) {
            active_guard.disarm();
            schedule_terminal_pump(validation);
            return;
        }
    }
}

fn run_terminal_round1(validation: StoredValue<Validation>, deliver: impl Fn() + Copy + 'static) {
    let active_guard = PumpFlagGuard::arm_active(validation, PumpFlag::Terminal);
    if !validation.is_alive() || mask_is_faulted(validation) {
        return;
    }
    if is_payloadless_flush() && payload_ancestor_unmount_pending(validation) {
        active_guard.disarm();
        let guard = PumpFlagGuard::arm_hook(validation, PumpFlag::Terminal);
        defer_until_payload_flush(validation, move || {
            guard.disarm();
            run_terminal_round1(validation, deliver);
        });
        return;
    }
    let busy_with_change = validation
        .try_with(|v| v.in_change_flush || v.pre_edit_pump_active)
        .unwrap_or(false);
    if busy_with_change {
        let _ = validation.try_write(|v| v.pump_deliver_ime = false);
        active_guard.disarm();
        schedule_terminal_pump(validation);
        return;
    }
    let deliver_ime = validation
        .try_write(|v| std::mem::take(&mut v.pump_deliver_ime))
        .unwrap_or(false);
    if deliver_ime {
        if should_yield_pump(validation, has_pending_causal_effects(validation)) {
            let _ = validation.try_write(|v| v.pump_deliver_ime = true);
            active_guard.disarm();
            let guard = PumpFlagGuard::arm_hook(validation, PumpFlag::Terminal);
            on_mask_post_mount(validation, move || {
                guard.disarm();
                run_terminal_round1(validation, deliver);
            });
            return;
        }
        deliver();
        if !validation.is_alive() || mask_is_faulted(validation) {
            return;
        }
    }
    active_guard.disarm();
    schedule_terminal_pump(validation);
}

/// Runs `action` immediately when this mask's causal graph is at rest (preserving exact host
/// event order), or queues it into `Validation::deferred_terminals` to run after reconcile and
/// `deliver()`, yielding whenever a terminal dirties causal or budgeted sibling wave work.
pub fn defer_after_deliver(
    validation: StoredValue<Validation>,
    pending: StoredValue<bool>,
    deliver: impl Fn() + Copy + 'static,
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
                if !v.pre_edit_pump_active {
                    v.wave_yields = 0;
                }
                true
            } else {
                false
            }
        })
        .unwrap_or(false);
    if schedule_pump {
        let guard = PumpFlagGuard::arm_hook(validation, PumpFlag::Terminal);
        on_mask_post_mount(validation, move || {
            guard.disarm();
            run_terminal_round1(validation, deliver);
        });
    }
}

fn schedule_pre_edit_pump(
    validation: StoredValue<Validation>,
    pump_gen: u64,
    deliver_ready_up_to: impl Fn(u64) + Copy + 'static,
    deliver: impl Fn() + Copy + 'static,
) {
    let guard = PumpFlagGuard::arm_hook(validation, PumpFlag::PreEdit);
    if is_payloadless_flush() && payload_ancestor_unmount_pending(validation) {
        defer_until_payload_flush(validation, move || {
            guard.disarm();
            pump_pre_edit_and_deliver(validation, pump_gen, deliver_ready_up_to, deliver);
        });
    } else {
        on_mask_post_mount(validation, move || {
            guard.disarm();
            pump_pre_edit_and_deliver(validation, pump_gen, deliver_ready_up_to, deliver);
        });
    }
}

fn pump_pre_edit_and_deliver(
    validation: StoredValue<Validation>,
    pump_gen: u64,
    deliver_ready_up_to: impl Fn(u64) + Copy + 'static,
    deliver: impl Fn() + Copy + 'static,
) {
    if validation
        .try_with(|v| v.pre_edit_pump_gen != pump_gen)
        .unwrap_or(true)
    {
        return;
    }
    let active_guard = PumpFlagGuard::arm_active(validation, PumpFlag::PreEdit);
    loop {
        if !validation.is_alive() || mask_is_faulted(validation) {
            return;
        }
        if is_payloadless_flush() && payload_ancestor_unmount_pending(validation) {
            active_guard.disarm();
            schedule_pre_edit_pump(validation, pump_gen, deliver_ready_up_to, deliver);
            return;
        }
        if should_yield_pump(validation, has_pending_causal_effects(validation)) {
            active_guard.disarm();
            schedule_pre_edit_pump(validation, pump_gen, deliver_ready_up_to, deliver);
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
            let _ = validation.try_write(Validation::finish_change_flush);
            drop(active_guard);
            deliver_now_or_defer_payload(validation, None, deliver);
            return;
        };
        let had_prior_ready = validation
            .try_with(|v| v.ready.front().is_some_and(|r| r.epoch <= term_epoch))
            .unwrap_or(false);
        if had_prior_ready {
            deliver_ready_up_to(term_epoch);
            if !validation.is_alive() || mask_is_faulted(validation) {
                return;
            }
            if should_yield_pump(validation, has_pending_causal_effects(validation)) {
                active_guard.disarm();
                schedule_pre_edit_pump(validation, pump_gen, deliver_ready_up_to, deliver);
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
        if !validation.is_alive() || mask_is_faulted(validation) {
            return;
        }
        if should_yield_pump(validation, has_pending_causal_effects(validation)) {
            active_guard.disarm();
            schedule_pre_edit_pump(validation, pump_gen, deliver_ready_up_to, deliver);
            return;
        }
    }
}

/// Finishes the active change flush in Round 1 and delivers validation transitions, running any
/// pre-change deferred terminals (after strictly earlier `ready` transitions and re-yielding if
/// either dirties causal/wave effects) before delivering newer transitions. Ignores stale hooks
/// superseded by `settle_before_input` and yields to an active `pump_pre_edit_and_deliver` owner.
fn finish_change_flush_and_deliver(
    validation: StoredValue<Validation>,
    expected_gen: u64,
    deliver_ready_up_to: impl Fn(u64) + Copy + 'static,
    deliver: impl Fn() + Copy + 'static,
) {
    let Ok(Some((already_pumping, has_pre_edit, pump_gen))) = validation.try_write(|v| {
        if v.change_flush_gen != expected_gen {
            return None;
        }
        v.finish_change_flush();
        if v.pre_edit_pump_active {
            return Some((true, false, v.pre_edit_pump_gen));
        }
        let has_pre = v
            .deferred_terminals
            .front()
            .is_some_and(|t| t.epoch < v.edit_epoch);
        if has_pre {
            v.pre_edit_pump_gen = v.pre_edit_pump_gen.wrapping_add(1);
        }
        Some((false, has_pre, v.pre_edit_pump_gen))
    }) else {
        return;
    };
    if already_pumping {
        return;
    }
    if has_pre_edit {
        pump_pre_edit_and_deliver(validation, pump_gen, deliver_ready_up_to, deliver);
    } else {
        deliver_now_or_defer_payload(validation, None, deliver);
    }
}
