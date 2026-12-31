//! Post-mount terminal and pre-edit delivery pumps with RAII flag guards, wave-yield budgeting,
//! and payload-less `flush()` bridging for [`crate::components::inputs::mask::InputMask`].

use nativeview_reactive::{
    StoredValue, Trigger, create_effect_with_payload_in_scope, has_pending_wave_effects,
    is_payloadless_flush, on_post_mount,
};

use crate::components::inputs::mask::lifecycle::{
    ancestor_unmount_pending, has_pending_causal_effects, has_pending_causal_work,
    should_defer_terminal,
};
use crate::components::inputs::mask::validation::{DeferredTerminal, Validation};

/// Cap on consecutive non-causal `has_pending_wave_effects()` yields in one terminal pump cycle
/// (strictly below `MAX_FLUSH_ROUNDS = 16` so high-volume unrelated signal updates drain cleanly
/// without tripping cycle detection while multi-hop sibling effects still settle first).
const MAX_WAVE_YIELDS: u8 = 8;

/// RAII guard ensuring `terminal_pump_scheduled` or `pre_edit_pump_active` can never wedge even
/// if `flush_inner` clears `post_mount_hooks` (e.g. on `MAX_FLUSH_ROUNDS` or panic unwind).
struct PumpFlagGuard {
    validation: StoredValue<Validation>,
    is_pre_edit: bool,
    armed: bool,
}

impl PumpFlagGuard {
    fn arm(validation: StoredValue<Validation>, is_pre_edit: bool) -> Self {
        let _ = validation.try_write(|v| {
            if is_pre_edit {
                v.pre_edit_pump_active = true;
            } else {
                v.terminal_pump_scheduled = true;
            }
        });
        Self {
            validation,
            is_pre_edit,
            armed: true,
        }
    }

    fn disarm(mut self) {
        self.armed = false;
    }
}

impl Drop for PumpFlagGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = self.validation.try_write(|v| {
                if self.is_pre_edit {
                    v.pre_edit_pump_active = false;
                } else {
                    v.terminal_pump_scheduled = false;
                }
                if !v.pre_edit_pump_active && !v.terminal_pump_scheduled {
                    v.wave_yields = 0;
                }
            });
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
/// `WithPayload` owner (`Show` / `ErrorBoundary`) is pending, so the closure runs after
/// `flush_with_payload` resolves that owner instead of spinning `MAX_FLUSH_ROUNDS` or firing early.
fn defer_until_payload_flush(validation: StoredValue<Validation>, resume: impl FnOnce() + 'static) {
    let trigger = validation
        .try_write(|v| {
            v.payload_resume_callbacks.push_back(Box::new(resume));
            if let Some(trig) = v.payload_resume_trigger {
                Some(trig)
            } else {
                let trig = Trigger::new_in_scope(v.mask_scope);
                v.payload_resume_trigger = Some(trig);
                create_effect_with_payload_in_scope(v.mask_scope, move |_| {
                    trig.track();
                    while let Ok(Some(cb)) =
                        validation.try_write(|v| v.payload_resume_callbacks.pop_front())
                    {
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

fn schedule_terminal_pump(validation: StoredValue<Validation>) {
    let guard = PumpFlagGuard::arm(validation, false);
    on_post_mount(move || {
        guard.disarm();
        pump_deferred_terminal(validation);
    });
}

fn pump_deferred_terminal(validation: StoredValue<Validation>) {
    loop {
        if !validation.is_alive() {
            return;
        }
        let pre_edit_active = validation
            .try_with(|v| v.pre_edit_pump_active)
            .unwrap_or(false);
        if is_payloadless_flush() && (pre_edit_active || ancestor_unmount_pending(validation)) {
            let has_work = validation
                .try_with(|v| !v.deferred_terminals.is_empty())
                .unwrap_or(false);
            if has_work {
                let guard = PumpFlagGuard::arm(validation, false);
                defer_until_payload_flush(validation, move || {
                    guard.disarm();
                    pump_deferred_terminal(validation);
                });
            } else {
                let _ = validation.try_write(|v| {
                    v.terminal_pump_scheduled = false;
                    v.wave_yields = 0;
                });
            }
            return;
        }
        let has_work = validation
            .try_with(|v| !v.deferred_terminals.is_empty())
            .unwrap_or(false);
        if !has_work {
            let _ = validation.try_write(|v| {
                v.terminal_pump_scheduled = false;
                if !v.pre_edit_pump_active {
                    v.wave_yields = 0;
                }
            });
            return;
        }
        if should_yield_pump(validation, pre_edit_active || has_pending_causal_work(validation)) {
            schedule_terminal_pump(validation);
            return;
        }
        let next = validation
            .try_write(|v| v.deferred_terminals.pop_front())
            .ok()
            .flatten();
        let Some(term) = next else {
            let _ = validation.try_write(|v| {
                v.terminal_pump_scheduled = false;
                if !v.pre_edit_pump_active {
                    v.wave_yields = 0;
                }
            });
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
            let _ = validation.try_write(|v| {
                v.terminal_pump_scheduled = false;
                if !v.pre_edit_pump_active {
                    v.wave_yields = 0;
                }
            });
            return;
        }
        if should_yield_pump(validation, has_pending_causal_work(validation)) {
            schedule_terminal_pump(validation);
            return;
        }
    }
}

/// Runs `action` immediately when this mask's causal graph is at rest (preserving exact host
/// event order), or queues it into `Validation::deferred_terminals` to run after reconcile and
/// `deliver()`, yielding whenever a terminal dirties causal or budgeted sibling wave work.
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
        let guard = PumpFlagGuard::arm(validation, false);
        on_post_mount(move || {
            if validation.is_alive() {
                let deliver_ime = validation
                    .try_write(|v| std::mem::take(&mut v.pump_deliver_ime))
                    .unwrap_or(false);
                if deliver_ime {
                    deliver();
                }
                guard.disarm();
                schedule_terminal_pump(validation);
            }
        });
    }
}

fn schedule_pre_edit_pump(
    validation: StoredValue<Validation>,
    deliver_ready_up_to: impl Fn(u64) + Copy + 'static,
    deliver: impl Fn() + Copy + 'static,
) {
    let guard = PumpFlagGuard::arm(validation, true);
    if is_payloadless_flush() && ancestor_unmount_pending(validation) {
        defer_until_payload_flush(validation, move || {
            guard.disarm();
            pump_pre_edit_and_deliver(validation, deliver_ready_up_to, deliver);
        });
    } else {
        on_post_mount(move || {
            guard.disarm();
            pump_pre_edit_and_deliver(validation, deliver_ready_up_to, deliver);
        });
    }
}

fn pump_pre_edit_and_deliver(
    validation: StoredValue<Validation>,
    deliver_ready_up_to: impl Fn(u64) + Copy + 'static,
    deliver: impl Fn() + Copy + 'static,
) {
    let active_guard = PumpFlagGuard::arm(validation, true);
    loop {
        if !validation.is_alive() {
            return;
        }
        if is_payloadless_flush() && ancestor_unmount_pending(validation) {
            active_guard.disarm();
            schedule_pre_edit_pump(validation, deliver_ready_up_to, deliver);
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
            if should_yield_pump(validation, has_pending_causal_effects(validation)) {
                active_guard.disarm();
                schedule_pre_edit_pump(validation, deliver_ready_up_to, deliver);
                return;
            }
            drop(active_guard);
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
            if should_yield_pump(validation, has_pending_causal_effects(validation)) {
                active_guard.disarm();
                schedule_pre_edit_pump(validation, deliver_ready_up_to, deliver);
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
        if should_yield_pump(validation, has_pending_causal_effects(validation)) {
            active_guard.disarm();
            schedule_pre_edit_pump(validation, deliver_ready_up_to, deliver);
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
