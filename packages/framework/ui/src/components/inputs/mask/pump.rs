//! Post-mount terminal, change-flush, delivery, and pre-edit pumps with RAII flag and unwind
//! guards, generation-tagged hooks, fault-epoch validation of parked callbacks, wave-yield
//! budgeting, single-owner `schedule_deliver`, and payload-less `flush()` bridging for
//! [`crate::components::inputs::mask::InputMask`].

use nativeview_reactive::{StoredValue, is_payloadless_flush};

use crate::components::inputs::mask::guard::{
    PumpFlag, PumpFlagGuard, UnwindAbortGuard, abort_batch, defer_until_payload_flush, enter_hook,
    mask_faulted_since, on_mask_post_mount, probe_causal, should_yield_pump,
};
use crate::components::inputs::mask::lifecycle::{
    has_pending_causal_effects, has_pending_causal_work, payload_ancestor_unmount_pending,
    should_defer_terminal,
};
use crate::components::inputs::mask::validation::{DeferredTerminal, Validation};

fn schedule_deliver_hook(
    validation: StoredValue<Validation>,
    expected_epoch: u64,
    deliver: impl Fn() + Copy + 'static,
) {
    let Some(park) = probe_causal(validation, expected_epoch, || {
        is_payloadless_flush() && payload_ancestor_unmount_pending(validation)
    }) else {
        abort_batch(validation);
        return;
    };
    let Ok(my_gen) = validation.try_write(|v| {
        v.deliver_hook_gen = v.deliver_hook_gen.wrapping_add(1);
        v.deliver_hook_gen
    }) else {
        return;
    };
    let guard =
        PumpFlagGuard::arm_hook_with_epoch(validation, PumpFlag::Deliver(my_gen), expected_epoch);
    if park {
        defer_until_payload_flush(validation, expected_epoch, move || {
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
    let Some(park) = probe_causal(validation, expected_epoch, || {
        is_payloadless_flush() && payload_ancestor_unmount_pending(validation)
    }) else {
        abort_batch(validation);
        return;
    };
    if park {
        schedule_deliver_hook(validation, expected_epoch, deliver);
        return;
    }
    let Some(causal) = probe_causal(validation, expected_epoch, || {
        has_pending_causal_effects(validation)
    }) else {
        abort_batch(validation);
        return;
    };
    if should_yield_pump(validation, causal) {
        schedule_deliver_hook(validation, expected_epoch, deliver);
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
pub fn schedule_deliver(
    validation: StoredValue<Validation>,
    expected_epoch: u64,
    deliver: impl Fn() + Copy + 'static,
) {
    if validation
        .try_with(|v| v.in_change_flush || v.pre_edit_pump_active)
        .unwrap_or(true)
    {
        return;
    }
    schedule_deliver_hook(validation, expected_epoch, deliver);
}

/// Arms `in_change_flush` with a generation-tagged RAII guard and advances `deliver_hook_gen` so
/// superseded `Deliver` hooks, faulted scopes, `MAX_FLUSH_ROUNDS` drops, or `settle_before_input`
/// can never wedge `in_change_flush` or clobber a newer edit.
pub fn schedule_change_flush(
    validation: StoredValue<Validation>,
    expected_epoch: u64,
    deliver_ready_up_to: impl Fn(u64) + Copy + 'static,
    deliver: impl Fn() + Copy + 'static,
) {
    if mask_faulted_since(validation, expected_epoch) {
        abort_batch(validation);
        return;
    }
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
    let guard =
        PumpFlagGuard::arm_hook_with_epoch(validation, PumpFlag::ChangeFlush(my_gen), expected_epoch);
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

fn schedule_terminal_pump(validation: StoredValue<Validation>, pump_gen: u64, expected_epoch: u64) {
    let guard =
        PumpFlagGuard::arm_hook_with_epoch(validation, PumpFlag::Terminal(pump_gen), expected_epoch);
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
    let active_guard = PumpFlagGuard::arm_active_with_epoch(
        validation,
        PumpFlag::Terminal(pump_gen),
        expected_epoch,
    );
    loop {
        if !validation.is_alive() || mask_faulted_since(validation, expected_epoch) {
            return;
        }
        if !validation
            .try_with(|v| !v.deferred_terminals.is_empty())
            .unwrap_or(false)
        {
            return;
        }
        let Some(park) = probe_causal(validation, expected_epoch, || {
            is_payloadless_flush() && payload_ancestor_unmount_pending(validation)
        }) else {
            return;
        };
        if park {
            active_guard.disarm();
            let guard = PumpFlagGuard::arm_hook_with_epoch(
                validation,
                PumpFlag::Terminal(pump_gen),
                expected_epoch,
            );
            defer_until_payload_flush(validation, expected_epoch, move || {
                guard.disarm();
                pump_deferred_terminal(validation, pump_gen, expected_epoch);
            });
            return;
        }
        let busy_pre = validation
            .try_with(|v| v.in_change_flush || v.pre_edit_pump_active)
            .unwrap_or(false);
        let Some(causal) = probe_causal(validation, expected_epoch, || {
            busy_pre || has_pending_causal_work(validation)
        }) else {
            return;
        };
        if should_yield_pump(validation, causal) {
            active_guard.disarm();
            schedule_terminal_pump(validation, pump_gen, expected_epoch);
            return;
        }
        let Some(term) = validation
            .try_write(|v| v.deferred_terminals.pop_front())
            .ok()
            .flatten()
        else {
            return;
        };
        (term.action)();
        if !validation.is_alive() || mask_faulted_since(validation, expected_epoch) {
            return;
        }
        if !validation
            .try_with(|v| !v.deferred_terminals.is_empty())
            .unwrap_or(false)
        {
            return;
        }
        let Some(causal_after) = probe_causal(validation, expected_epoch, || {
            has_pending_causal_work(validation)
        }) else {
            return;
        };
        if should_yield_pump(validation, causal_after) {
            active_guard.disarm();
            schedule_terminal_pump(validation, pump_gen, expected_epoch);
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
    let active_guard = PumpFlagGuard::arm_active_with_epoch(
        validation,
        PumpFlag::Terminal(pump_gen),
        expected_epoch,
    );
    let Some(park) = probe_causal(validation, expected_epoch, || {
        is_payloadless_flush() && payload_ancestor_unmount_pending(validation)
    }) else {
        return;
    };
    if park {
        active_guard.disarm();
        let guard = PumpFlagGuard::arm_hook_with_epoch(
            validation,
            PumpFlag::Terminal(pump_gen),
            expected_epoch,
        );
        defer_until_payload_flush(validation, expected_epoch, move || {
            guard.disarm();
            run_terminal_round1(validation, pump_gen, expected_epoch, deliver);
        });
        return;
    }
    if validation
        .try_with(|v| v.in_change_flush || v.pre_edit_pump_active)
        .unwrap_or(false)
    {
        let _ = validation.try_write(|v| v.pump_deliver_ime = false);
        active_guard.disarm();
        schedule_terminal_pump(validation, pump_gen, expected_epoch);
        return;
    }
    if validation
        .try_write(|v| std::mem::take(&mut v.pump_deliver_ime))
        .unwrap_or(false)
    {
        let Some(causal) = probe_causal(validation, expected_epoch, || {
            has_pending_causal_effects(validation)
        }) else {
            return;
        };
        if should_yield_pump(validation, causal) {
            let _ = validation.try_write(|v| v.pump_deliver_ime = true);
            active_guard.disarm();
            let guard = PumpFlagGuard::arm_hook_with_epoch(
                validation,
                PumpFlag::Terminal(pump_gen),
                expected_epoch,
            );
            on_mask_post_mount(validation, move || {
                guard.disarm();
                run_terminal_round1(validation, pump_gen, expected_epoch, deliver);
            });
            return;
        }
        deliver();
        if !validation.is_alive() || mask_faulted_since(validation, expected_epoch) {
            return;
        }
    }
    active_guard.disarm();
    schedule_terminal_pump(validation, pump_gen, expected_epoch);
}

/// Runs `action` immediately when this mask's causal graph is at rest (preserving exact host
/// event order), or queues it into `Validation::deferred_terminals` to run after reconcile and
/// `deliver()`, aborting immediately if the causal probe itself faults.
pub fn defer_after_deliver(
    validation: StoredValue<Validation>,
    pending: StoredValue<bool>,
    expected_epoch: u64,
    deliver: impl Fn() + Copy + 'static,
    action: impl FnOnce() + 'static,
) {
    let Some(defer) = probe_causal(validation, expected_epoch, || {
        should_defer_terminal(validation, pending)
    }) else {
        abort_batch(validation);
        return;
    };
    if !defer {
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
        let guard = PumpFlagGuard::arm_hook_with_epoch(
            validation,
            PumpFlag::Terminal(pump_gen),
            expected_epoch,
        );
        on_mask_post_mount(validation, move || {
            guard.disarm();
            run_terminal_round1(validation, pump_gen, expected_epoch, deliver);
        });
    }
}

fn schedule_pre_edit_pump(
    validation: StoredValue<Validation>,
    pump_gen: u64,
    expected_epoch: u64,
    deliver_ready_up_to: impl Fn(u64) + Copy + 'static,
    deliver: impl Fn() + Copy + 'static,
) {
    let Some(park) = probe_causal(validation, expected_epoch, || {
        is_payloadless_flush() && payload_ancestor_unmount_pending(validation)
    }) else {
        abort_batch(validation);
        return;
    };
    let guard =
        PumpFlagGuard::arm_hook_with_epoch(validation, PumpFlag::PreEdit(pump_gen), expected_epoch);
    if park {
        defer_until_payload_flush(validation, expected_epoch, move || {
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
    let active_guard = PumpFlagGuard::arm_active_with_epoch(
        validation,
        PumpFlag::PreEdit(pump_gen),
        expected_epoch,
    );
    loop {
        let Some(park) = probe_causal(validation, expected_epoch, || {
            is_payloadless_flush() && payload_ancestor_unmount_pending(validation)
        }) else {
            return;
        };
        if park {
            active_guard.disarm();
            schedule_pre_edit_pump(validation, pump_gen, expected_epoch, deliver_ready_up_to, deliver);
            return;
        }
        let Some(causal) = probe_causal(validation, expected_epoch, || {
            has_pending_causal_effects(validation)
        }) else {
            return;
        };
        if should_yield_pump(validation, causal) {
            active_guard.disarm();
            schedule_pre_edit_pump(validation, pump_gen, expected_epoch, deliver_ready_up_to, deliver);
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
        if validation
            .try_with(|v| v.ready.front().is_some_and(|r| r.epoch <= term_epoch))
            .unwrap_or(false)
        {
            deliver_ready_up_to(term_epoch);
            let Some(causal_ready) = probe_causal(validation, expected_epoch, || {
                has_pending_causal_effects(validation)
            }) else {
                return;
            };
            if should_yield_pump(validation, causal_ready) {
                active_guard.disarm();
                schedule_pre_edit_pump(
                    validation,
                    pump_gen,
                    expected_epoch,
                    deliver_ready_up_to,
                    deliver,
                );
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
        let Some(causal_term) = probe_causal(validation, expected_epoch, || {
            has_pending_causal_effects(validation)
        }) else {
            return;
        };
        if should_yield_pump(validation, causal_term) {
            active_guard.disarm();
            schedule_pre_edit_pump(validation, pump_gen, expected_epoch, deliver_ready_up_to, deliver);
            return;
        }
    }
}

/// Finishes the active change flush in Round 1 and delivers validation transitions, running any
/// pre-change deferred terminals (after strictly earlier `ready` transitions and re-yielding if
/// either dirties causal/wave effects) before delivering newer transitions.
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
        pump_pre_edit_and_deliver(validation, pump_gen, expected_epoch, deliver_ready_up_to, deliver);
    } else {
        deliver_now_or_defer_payload(validation, None, expected_epoch, deliver);
    }
}
