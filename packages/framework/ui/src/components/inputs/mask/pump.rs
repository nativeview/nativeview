//! Post-mount terminal, change-flush, delivery, and pre-edit pumps with RAII flag and unwind
//! guards, generation-tagged hooks, fault-epoch validation of parked callbacks, wave-yield
//! budgeting, single-owner `schedule_deliver`, and payload-less `flush()` bridging for
//! [`crate::components::inputs::mask::InputMask`].

use std::collections::VecDeque;

use nativeview_reactive::{
    StoredValue, Trigger, create_effect_with_payload_in_scope, has_pending_wave_effects, in_scope,
    is_payloadless_flush, on_post_mount, scope_fault_epoch,
};

use crate::components::inputs::mask::guard::{
    PumpFlag, PumpFlagGuard, UnwindAbortGuard, abort_batch, enter_hook, enter_mask_operation,
    mask_faulted_since,
};
use crate::components::inputs::mask::lifecycle::{
    has_pending_causal_effects, has_pending_causal_work, payload_ancestor_unmount_pending,
    should_defer_terminal,
};
use crate::components::inputs::mask::validation::{DeferredTerminal, ParkedResume, Validation};

/// Cap on consecutive non-causal `has_pending_wave_effects()` yields in one terminal pump cycle
/// (strictly below `MAX_FLUSH_ROUNDS = 16` so high-volume unrelated signal updates drain cleanly
/// without tripping cycle detection while multi-hop sibling effects still settle first).
const MAX_WAVE_YIELDS: u8 = 8;

fn on_mask_post_mount(validation: StoredValue<Validation>, f: impl FnOnce() + 'static) {
    if let Ok(scope) = validation.try_with(|v| v.mask_scope) {
        in_scope(scope, || on_post_mount(f));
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
    let expected_epoch = guard.fault_epoch();
    if is_payloadless_flush() && payload_ancestor_unmount_pending(validation) {
        defer_until_payload_flush(validation, move || {
            guard.disarm();
            deliver_now_or_defer_payload(validation, Some(my_gen), expected_epoch, deliver);
        });
    } else {
        on_mask_post_mount(validation, move || {
            guard.disarm();
            deliver_now_or_defer_payload(validation, Some(my_gen), expected_epoch, deliver);
        });
    }
}

fn deliver_now_or_defer_payload(
    validation: StoredValue<Validation>,
    expected_gen: Option<u64>,
    expected_epoch: u64,
    deliver: impl Fn() + Copy + 'static,
) {
    if let Some(g) = expected_gen {
        if !enter_hook(validation, PumpFlag::Deliver(g), expected_epoch) {
            return;
        }
    } else {
        let active = validation
            .try_with(|v| !v.in_change_flush && !v.pre_edit_pump_active)
            .unwrap_or(false);
        if !validation.is_alive() || !active {
            return;
        }
        if mask_faulted_since(validation, expected_epoch) {
            abort_batch(validation);
            return;
        }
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
    let _abort = UnwindAbortGuard::new(validation, expected_epoch);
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
    let expected_epoch = guard.fault_epoch();
    on_mask_post_mount(validation, move || {
        guard.disarm();
        finish_change_flush_and_deliver(
            validation,
            my_gen,
            expected_epoch,
            deliver_ready_up_to,
            deliver,
        );
    });
}

fn schedule_terminal_pump(validation: StoredValue<Validation>, pump_gen: u64) {
    let guard = PumpFlagGuard::arm_hook(validation, PumpFlag::Terminal(pump_gen));
    let expected_epoch = guard.fault_epoch();
    on_mask_post_mount(validation, move || {
        guard.disarm();
        pump_deferred_terminal(validation, pump_gen, expected_epoch);
    });
}

fn pump_deferred_terminal(
    validation: StoredValue<Validation>,
    pump_gen: u64,
    expected_epoch: u64,
) {
    if !enter_hook(validation, PumpFlag::Terminal(pump_gen), expected_epoch) {
        return;
    }
    let active_guard = PumpFlagGuard::arm_active(validation, PumpFlag::Terminal(pump_gen));
    loop {
        if !validation.is_alive() || mask_faulted_since(validation, expected_epoch) {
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
            let guard = PumpFlagGuard::arm_hook(validation, PumpFlag::Terminal(pump_gen));
            let next_epoch = guard.fault_epoch();
            defer_until_payload_flush(validation, move || {
                guard.disarm();
                pump_deferred_terminal(validation, pump_gen, next_epoch);
            });
            return;
        }
        let busy_pre = validation
            .try_with(|v| v.in_change_flush || v.pre_edit_pump_active)
            .unwrap_or(false);
        if should_yield_pump(validation, busy_pre || has_pending_causal_work(validation)) {
            active_guard.disarm();
            schedule_terminal_pump(validation, pump_gen);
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
        if !validation.is_alive() || mask_faulted_since(validation, expected_epoch) {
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
            schedule_terminal_pump(validation, pump_gen);
            return;
        }
    }
}

fn run_terminal_round1(
    validation: StoredValue<Validation>,
    pump_gen: u64,
    expected_epoch: u64,
    deliver: impl Fn() + Copy + 'static,
) {
    if !enter_hook(validation, PumpFlag::Terminal(pump_gen), expected_epoch) {
        return;
    }
    let active_guard = PumpFlagGuard::arm_active(validation, PumpFlag::Terminal(pump_gen));
    if !validation.is_alive() || mask_faulted_since(validation, expected_epoch) {
        return;
    }
    if is_payloadless_flush() && payload_ancestor_unmount_pending(validation) {
        active_guard.disarm();
        let guard = PumpFlagGuard::arm_hook(validation, PumpFlag::Terminal(pump_gen));
        let next_epoch = guard.fault_epoch();
        defer_until_payload_flush(validation, move || {
            guard.disarm();
            run_terminal_round1(validation, pump_gen, next_epoch, deliver);
        });
        return;
    }
    let busy_with_change = validation
        .try_with(|v| v.in_change_flush || v.pre_edit_pump_active)
        .unwrap_or(false);
    if busy_with_change {
        let _ = validation.try_write(|v| v.pump_deliver_ime = false);
        active_guard.disarm();
        schedule_terminal_pump(validation, pump_gen);
        return;
    }
    let deliver_ime = validation
        .try_write(|v| std::mem::take(&mut v.pump_deliver_ime))
        .unwrap_or(false);
    if deliver_ime {
        if should_yield_pump(validation, has_pending_causal_effects(validation)) {
            let _ = validation.try_write(|v| v.pump_deliver_ime = true);
            active_guard.disarm();
            let guard = PumpFlagGuard::arm_hook(validation, PumpFlag::Terminal(pump_gen));
            let next_epoch = guard.fault_epoch();
            on_mask_post_mount(validation, move || {
                guard.disarm();
                run_terminal_round1(validation, pump_gen, next_epoch, deliver);
            });
            return;
        }
        deliver();
        if !validation.is_alive() || mask_faulted_since(validation, expected_epoch) {
            return;
        }
    }
    active_guard.disarm();
    schedule_terminal_pump(validation, pump_gen);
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
    let schedule_gen = validation
        .try_write(|v| {
            let epoch = v.edit_epoch;
            v.deferred_terminals.push_back(DeferredTerminal {
                epoch,
                action: Box::new(action),
            });
            v.pump_deliver_ime |= has_pending_ime;
            if !v.terminal_pump_scheduled {
                v.terminal_pump_scheduled = true;
                v.terminal_pump_gen = v.terminal_pump_gen.wrapping_add(1);
                if !v.pre_edit_pump_active {
                    v.wave_yields = 0;
                }
                Some(v.terminal_pump_gen)
            } else {
                None
            }
        })
        .ok()
        .flatten();
    if let Some(pump_gen) = schedule_gen {
        let guard = PumpFlagGuard::arm_hook(validation, PumpFlag::Terminal(pump_gen));
        let expected_epoch = guard.fault_epoch();
        on_mask_post_mount(validation, move || {
            guard.disarm();
            run_terminal_round1(validation, pump_gen, expected_epoch, deliver);
        });
    }
}

fn schedule_pre_edit_pump(
    validation: StoredValue<Validation>,
    pump_gen: u64,
    deliver_ready_up_to: impl Fn(u64) + Copy + 'static,
    deliver: impl Fn() + Copy + 'static,
) {
    let guard = PumpFlagGuard::arm_hook(validation, PumpFlag::PreEdit(pump_gen));
    let expected_epoch = guard.fault_epoch();
    if is_payloadless_flush() && payload_ancestor_unmount_pending(validation) {
        defer_until_payload_flush(validation, move || {
            guard.disarm();
            pump_pre_edit_and_deliver(
                validation,
                pump_gen,
                expected_epoch,
                deliver_ready_up_to,
                deliver,
            );
        });
    } else {
        on_mask_post_mount(validation, move || {
            guard.disarm();
            pump_pre_edit_and_deliver(
                validation,
                pump_gen,
                expected_epoch,
                deliver_ready_up_to,
                deliver,
            );
        });
    }
}

fn pump_pre_edit_and_deliver(
    validation: StoredValue<Validation>,
    pump_gen: u64,
    expected_epoch: u64,
    deliver_ready_up_to: impl Fn(u64) + Copy + 'static,
    deliver: impl Fn() + Copy + 'static,
) {
    if !enter_hook(validation, PumpFlag::PreEdit(pump_gen), expected_epoch) {
        return;
    }
    let active_guard = PumpFlagGuard::arm_active(validation, PumpFlag::PreEdit(pump_gen));
    loop {
        if !validation.is_alive() || mask_faulted_since(validation, expected_epoch) {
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
            deliver_now_or_defer_payload(validation, None, expected_epoch, deliver);
            return;
        };
        let had_prior_ready = validation
            .try_with(|v| v.ready.front().is_some_and(|r| r.epoch <= term_epoch))
            .unwrap_or(false);
        if had_prior_ready {
            deliver_ready_up_to(term_epoch);
            if !validation.is_alive() || mask_faulted_since(validation, expected_epoch) {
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
        if !validation.is_alive() || mask_faulted_since(validation, expected_epoch) {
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
    expected_epoch: u64,
    deliver_ready_up_to: impl Fn(u64) + Copy + 'static,
    deliver: impl Fn() + Copy + 'static,
) {
    if !enter_hook(validation, PumpFlag::ChangeFlush(expected_gen), expected_epoch) {
        return;
    }
    let Ok((already_pumping, has_pre_edit, pump_gen)) = validation.try_write(|v| {
        v.finish_change_flush();
        if v.pre_edit_pump_active {
            return (true, false, v.pre_edit_pump_gen);
        }
        let has_pre = v
            .deferred_terminals
            .front()
            .is_some_and(|t| t.epoch < v.edit_epoch);
        if has_pre {
            v.pre_edit_pump_gen = v.pre_edit_pump_gen.wrapping_add(1);
        }
        (false, has_pre, v.pre_edit_pump_gen)
    }) else {
        return;
    };
    if already_pumping {
        return;
    }
    if has_pre_edit {
        pump_pre_edit_and_deliver(
            validation,
            pump_gen,
            expected_epoch,
            deliver_ready_up_to,
            deliver,
        );
    } else {
        deliver_now_or_defer_payload(validation, None, expected_epoch, deliver);
    }
}
