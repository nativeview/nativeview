//! Read-only causal pending queries for effects and ancestor-owning scopes.

use std::rc::Rc;

use crate::boundary::catch_boundary_panic;
use crate::effect::{EffectFn, effect_deps_changed};
use crate::ids::{DepId, EffectId, EffectSlotId, ScopeId};
use crate::runtime::{RuntimeCore, RuntimeInner, try_with_pinned_runtime, try_with_runtime};
use crate::scope::ScopeState;

#[inline]
fn is_slot_pending(core: &RuntimeCore, eid: EffectSlotId) -> bool {
    core.effects.get(eid.index as usize).is_some_and(|e| {
        e.live
            && e.generation == eid.generation
            && e.dirty
            && e.queued
            && core.scopes.is_active(e.owner_scope)
            && !core.scopes.is_faulted(e.owner_scope)
    })
}

/// Evaluates `effect_deps_changed` without unwinding on panicking `Memo` closures or hitting
/// `BorrowMutError` under an active runtime borrow (failing closed as `true` so `flush()` routes
/// any panic to the effect's owning `ErrorContext`).
#[inline]
fn probe_effect_deps_changed(rt: &Rc<RuntimeInner>, eid: EffectSlotId) -> bool {
    let Ok(core) = rt.core.try_borrow_mut() else {
        return true;
    };
    drop(core);
    catch_boundary_panic(|| effect_deps_changed(rt, eid)).unwrap_or(true)
}

/// Returns `true` while executing inside a payload-less [`crate::flush`] call (where
/// [`crate::create_effect_with_payload`] effects are deferred until [`crate::flush_with_payload`]).
#[inline]
#[must_use]
pub fn is_payloadless_flush() -> bool {
    try_with_runtime(|rt| rt.flush_has_payload.get() == Some(false)).unwrap_or(false)
}

/// Returns `true` if any reactive wave (`current_wave` or `next_wave`) holds a runnable queued
/// effect (live, active, unfaulted, and compatible with the active flush payload mode).
#[inline]
#[must_use]
pub fn has_pending_wave_effects() -> bool {
    try_with_runtime(|rt| {
        let payloadless = rt.flush_has_payload.get() == Some(false);
        rt.core.try_borrow().is_ok_and(|core| {
            let runnable = |eid: EffectSlotId| {
                is_slot_pending(&core, eid)
                    && !(payloadless
                        && core
                            .effects
                            .get(eid.index as usize)
                            .is_some_and(|e| matches!(e.run_fn, Some(EffectFn::WithPayload(_)))))
            };
            core.current_wave
                .active_slice()
                .iter()
                .any(|k| runnable(k.effect_id))
                || core.next_wave.iter().any(|k| runnable(k.effect_id))
        })
    })
    .unwrap_or(false)
}

/// Returns `true` if `effect` is alive, active, unfaulted, and currently dirty and queued in a
/// wave awaiting execution on the current thread's [`crate::ReactiveRuntime`].
#[inline]
#[must_use]
pub fn is_effect_pending(effect: EffectId) -> bool {
    try_with_runtime(|rt| {
        if effect.runtime_id != rt.id {
            return false;
        }
        let eid = EffectSlotId::new(effect.index, effect.generation);
        rt.core
            .try_borrow()
            .is_ok_and(|core| is_slot_pending(&core, eid))
    })
    .unwrap_or(false)
}

/// Returns `true` if `effect` is pending and will actually run on the next flush (pulling any
/// upstream [`crate::Memo`] dependencies to respect Push-Pull early cutoff without unwinding).
#[inline]
#[must_use]
pub fn effect_will_run(effect: EffectId) -> bool {
    try_with_pinned_runtime(|rt| {
        if effect.runtime_id != rt.id {
            return false;
        }
        let eid = EffectSlotId::new(effect.index, effect.generation);
        let pending = rt
            .core
            .try_borrow()
            .is_ok_and(|core| is_slot_pending(&core, eid));
        pending && probe_effect_deps_changed(rt, eid)
    })
    .unwrap_or(false)
}

/// Returns the monotonic count of dirty notifications delivered to `effect` (incrementing even
/// when `effect` was already queued in the current wave), or `0` if disposed or unreachable.
#[inline]
#[must_use]
pub fn effect_dirty_count(effect: EffectId) -> u64 {
    try_with_runtime(|rt| {
        if effect.runtime_id != rt.id {
            return 0;
        }
        rt.core.try_borrow().map_or(0, |core| {
            core.effects
                .get(effect.index as usize)
                .filter(|e| e.live && e.generation == effect.generation)
                .map_or(0, |e| e.dirty_count)
        })
    })
    .unwrap_or(0)
}

/// Returns the wrapping sum of current versions for all non-[`crate::Memo`] dependencies of
/// `effect` (`Signal`, `LocalSignal`, `FieldSignal`, `Trigger` / `SharedSignal`), or `0` if
/// disposed or unreachable.
#[inline]
#[must_use]
pub fn effect_direct_dep_version_sum(effect: EffectId) -> u64 {
    try_with_runtime(|rt| {
        if effect.runtime_id != rt.id {
            return 0;
        }
        rt.core.try_borrow().map_or(0, |core| {
            let Some(e) = core
                .effects
                .get(effect.index as usize)
                .filter(|e| e.live && e.generation == effect.generation)
            else {
                return 0;
            };
            let mut sum = 0u64;
            for &(dep, _) in &e.deps {
                if !matches!(dep, DepId::Memo(_)) {
                    sum = sum.wrapping_add(core.dep_version(dep));
                }
            }
            sum
        })
    })
    .unwrap_or(0)
}

/// Returns `true` if any live, active, unfaulted effect that created `scope` or an ancestor of
/// `scope` (such as an enclosing `Show`, `Match`, `For`, or `ErrorBoundary` effect) is currently
/// dirty and queued.
#[inline]
#[must_use]
pub fn has_pending_ancestor_owner(scope: ScopeId) -> bool {
    try_with_runtime(|rt| {
        if !scope.belongs_to(rt.id) {
            return false;
        }
        let Ok(core) = rt.core.try_borrow() else {
            return false;
        };
        let mut cur = Some(scope);
        while let Some(sid) = cur {
            let Some(rec) = core.scopes.records.get(sid.index as usize) else {
                break;
            };
            if rec.generation != sid.generation || rec.state == ScopeState::Dead {
                break;
            }
            if let Some(eid) = rec.creator_effect
                && is_slot_pending(&core, eid)
            {
                return true;
            }
            cur = rec.parent;
        }
        false
    })
    .unwrap_or(false)
}

#[inline]
fn ancestor_owner_will_run_filtered(scope: ScopeId, payload_only: bool) -> bool {
    try_with_pinned_runtime(|rt| {
        if !scope.belongs_to(rt.id) {
            return false;
        }
        let mut cur = Some(scope);
        while let Some(sid) = cur {
            let (creator, parent) = {
                let Ok(core) = rt.core.try_borrow() else {
                    return false;
                };
                let Some(rec) = core.scopes.records.get(sid.index as usize) else {
                    break;
                };
                if rec.generation != sid.generation || rec.state == ScopeState::Dead {
                    break;
                }
                let creator = rec.creator_effect.filter(|&eid| {
                    is_slot_pending(&core, eid)
                        && (!payload_only
                            || core
                                .effects
                                .get(eid.index as usize)
                                .is_some_and(|e| matches!(e.run_fn, Some(EffectFn::WithPayload(_)))))
                });
                (creator, rec.parent)
            };
            if let Some(eid) = creator
                && probe_effect_deps_changed(rt, eid)
            {
                return true;
            }
            cur = parent;
        }
        false
    })
    .unwrap_or(false)
}

/// Returns `true` if any live, active, unfaulted effect that created `scope` or an ancestor of
/// `scope` is pending and will actually run on the next flush (respecting [`crate::Memo`] early
/// cutoff without unwinding on panicking memos).
#[inline]
#[must_use]
pub fn ancestor_owner_will_run(scope: ScopeId) -> bool {
    ancestor_owner_will_run_filtered(scope, false)
}

/// Returns the monotonic fault epoch accumulated across `scope` and its ancestors up to the
/// enclosing `ErrorContext` boundary (0 allocs). Advances whenever a fault hits `scope` or an
/// ancestor in the same boundary, remaining advanced even after `ErrorContext::clear_errors()`.
#[inline]
#[must_use]
pub fn scope_fault_epoch(scope: ScopeId) -> u64 {
    try_with_runtime(|rt| {
        if !scope.belongs_to(rt.id) {
            return 0;
        }
        rt.core
            .try_borrow()
            .map_or(0, |core| core.scopes.fault_epoch(scope))
    })
    .unwrap_or(0)
}

/// Returns `true` if any live, active, unfaulted [`crate::create_effect_with_payload`] effect
/// that created `scope` or an ancestor of `scope` is pending and will run on the next
/// [`crate::flush_with_payload`] (respecting [`crate::Memo`] early cutoff without unwinding).
#[inline]
#[must_use]
pub fn has_pending_payload_ancestor_owner(scope: ScopeId) -> bool {
    ancestor_owner_will_run_filtered(scope, true)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use super::*;
    use crate::{
        ErrorContext, FlushMode, LocalSignal, Memo, ReactiveRuntime, ScopeActivity, Signal,
        create_child_scope, create_effect, create_effect_in_scope, current_scope_id,
        dispose_scope, in_scope, provide_context_in_scope, set_scope_activity, throw_ui_error,
        untrack,
    };

    #[test]
    fn effect_pending_and_dirty_count_track_causal_notifications() {
        let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
        let (sig, local, unrelated, eff) = rt.run(|| {
            let sig = Signal::new(1i32);
            let local = LocalSignal::new("a".to_owned());
            let unrelated = Signal::new(0i32);
            let eff = create_effect(move || {
                let _ = sig.get();
                let _ = local.get();
            });
            create_effect(move || {
                let _ = unrelated.get();
            });
            assert!(has_pending_wave_effects());
            assert!(is_effect_pending(eff));
            assert_eq!(effect_dirty_count(eff), 1);
            (sig, local, unrelated, eff)
        });
        rt.flush();
        rt.run(|| {
            assert!(!has_pending_wave_effects());
            assert!(!is_effect_pending(eff));
            unrelated.set(1);
            assert!(has_pending_wave_effects());
            assert!(!is_effect_pending(eff));
            assert_eq!(effect_dirty_count(eff), 1);

            sig.set(2);
            assert!(is_effect_pending(eff));
            assert!(effect_will_run(eff));
            assert_eq!(effect_dirty_count(eff), 2);

            local.set("a".into());
            assert!(is_effect_pending(eff));
            assert_eq!(effect_dirty_count(eff), 3);
        });
        rt.flush();
        rt.run(|| assert!(!is_effect_pending(eff)));
    }

    #[test]
    fn suspended_faulted_and_disposed_effects_report_not_pending_even_if_dirtied_first() {
        let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
        let leaf_slot = Rc::new(Cell::new(None::<ScopeId>));
        let leaf_cb = Rc::clone(&leaf_slot);
        let (sig, child, eff, owner_sig, owner_scope) = rt.run(|| {
            let sig = Signal::new(0i32);
            let child = create_child_scope(current_scope_id()).expect("child");
            let eff = create_effect_in_scope(child, move || {
                let _ = sig.get();
            });
            let owner_sig = Signal::new(true);
            let boundary_scope = create_child_scope(current_scope_id()).expect("boundary");
            let ctx = ErrorContext::new_in_scope(boundary_scope);
            provide_context_in_scope(boundary_scope, ctx);
            let owner_scope = create_child_scope(boundary_scope).expect("owner");
            create_effect_in_scope(owner_scope, move || {
                if owner_sig.get() {
                    untrack(|| {
                        let b = create_child_scope(owner_scope).expect("branch");
                        let l = in_scope(b, || create_child_scope(current_scope_id()).expect("leaf"));
                        leaf_cb.set(Some(l));
                    });
                }
            });
            (sig, child, eff, owner_sig, owner_scope)
        });
        rt.flush();
        let leaf = leaf_slot.get().expect("leaf");
        rt.run(|| {
            sig.set(1);
            assert!(is_effect_pending(eff));
            set_scope_activity(child, ScopeActivity::Suspended);
            assert!(!is_effect_pending(eff));
            assert!(!effect_will_run(eff));

            owner_sig.set(false);
            assert!(has_pending_ancestor_owner(leaf));
            set_scope_activity(owner_scope, ScopeActivity::Suspended);
            assert!(!has_pending_ancestor_owner(leaf));
            assert!(!ancestor_owner_will_run(leaf));

            set_scope_activity(owner_scope, ScopeActivity::Active);
            assert!(has_pending_ancestor_owner(leaf));
            in_scope(owner_scope, || throw_ui_error("fault"));
            assert!(!has_pending_ancestor_owner(leaf));
            assert!(!ancestor_owner_will_run(leaf));

            dispose_scope(child);
            assert!(!is_effect_pending(eff));
            assert_eq!(effect_dirty_count(eff), 0);
        });
    }

    #[test]
    fn f8_has_pending_wave_effects_filters_faulted_disposed_and_payloadless_entries() {
        let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
        let (f_scope, sig_f, d_scope, sig_d, p_sig) = rt.run(|| {
            let b = create_child_scope(current_scope_id()).expect("b");
            provide_context_in_scope(b, ErrorContext::new_in_scope(b));
            let f_scope = create_child_scope(b).expect("f");
            let sig_f = Signal::new(0i32);
            create_effect_in_scope(f_scope, move || {
                let _ = sig_f.get();
            });
            let d_scope = create_child_scope(current_scope_id()).expect("d");
            let sig_d = Signal::new(0i32);
            create_effect_in_scope(d_scope, move || {
                let _ = sig_d.get();
            });
            let p_sig = Signal::new(0i32);
            crate::create_effect_with_payload(move |_| {
                let _ = p_sig.get();
            });
            (f_scope, sig_f, d_scope, sig_d, p_sig)
        });
        let mut dummy = ();
        rt.flush_with_payload(&mut dummy);
        rt.run(|| {
            assert!(!has_pending_wave_effects());
            assert!(!is_payloadless_flush());
            in_scope(f_scope, || throw_ui_error("f"));
            sig_f.set(1);
            assert!(!has_pending_wave_effects());

            sig_d.set(1);
            assert!(has_pending_wave_effects());
            dispose_scope(d_scope);
            assert!(!has_pending_wave_effects());

            // During payload-less flush, deferred WithPayload effects are not runnable in that flush.
            p_sig.set(1);
            assert!(has_pending_wave_effects());
            let saw_payloadless = Rc::new(Cell::new(false));
            let saw_runnable = Rc::new(Cell::new(true));
            let sp = Rc::clone(&saw_payloadless);
            let sr = Rc::clone(&saw_runnable);
            crate::on_post_mount(move || {
                sp.set(is_payloadless_flush());
                sr.set(has_pending_wave_effects());
            });
            let _ = crate::flush();
            assert!(saw_payloadless.get());
            assert!(!saw_runnable.get());
        });
    }

    #[test]
    fn effect_and_ancestor_will_run_respect_memo_early_cutoff_and_never_unwind() {
        let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
        let leaf_slot = Rc::new(Cell::new(None::<ScopeId>));
        let leaf_cb = Rc::clone(&leaf_slot);
        let (pair, eff, bad, boom_eff, err_ctx) = rt.run(|| {
            let pair = LocalSignal::new((1i32, 0i32));
            let first = Memo::new(move || pair.get().0);
            let show = Memo::new(move || pair.get().0 > 0);
            assert!(first.read_only().is_memo());
            assert!(!pair.read_only().is_memo());
            let eff = create_effect(move || {
                let _ = first.get();
            });
            let parent = current_scope_id();
            create_effect(move || {
                if show.get() {
                    untrack(|| {
                        let b = create_child_scope(parent).expect("branch");
                        leaf_cb.set(Some(b));
                    });
                }
            });

            let bscope = create_child_scope(parent).expect("bscope");
            let err_ctx = ErrorContext::new_in_scope(bscope);
            provide_context_in_scope(bscope, err_ctx.clone());
            let bad = Signal::new(false);
            let inner = create_child_scope(bscope).expect("inner");
            let boom_eff = in_scope(inner, || {
                let m = Memo::new(move || {
                    assert!(!bad.get(), "memo-boom");
                    1i32
                });
                create_effect(move || {
                    let _ = m.get();
                })
            });
            (pair, eff, bad, boom_eff, err_ctx)
        });
        rt.flush();
        let leaf = leaf_slot.get().expect("leaf");
        rt.run(|| {
            pair.with_mut(|p| p.1 += 1);
            assert!(is_effect_pending(eff));
            assert!(!effect_will_run(eff));
            assert!(!ancestor_owner_will_run(leaf));

            pair.with_mut(|p| p.0 = 0);
            assert!(effect_will_run(eff));
            assert!(ancestor_owner_will_run(leaf));

            // F2: panicking memo must return true without unwinding or tripping ErrorContext early.
            bad.set(true);
            assert!(effect_will_run(boom_eff));
            assert!(!err_ctx.is_tripped_untracked());
        });
        rt.flush();
        assert!(err_ctx.is_tripped_untracked());
    }

    #[test]
    fn f6_clear_errors_reenqueues_dirty_effects_dirtied_while_faulted() {
        let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
        let runs = Rc::new(Cell::new(0usize));
        let last = Rc::new(Cell::new(0i32));
        let runs_c = Rc::clone(&runs);
        let last_c = Rc::clone(&last);
        let (sig, err_ctx, child) = rt.run(|| {
            let bscope = create_child_scope(current_scope_id()).expect("bscope");
            let err_ctx = ErrorContext::new_in_scope(bscope);
            provide_context_in_scope(bscope, err_ctx.clone());
            let child = create_child_scope(bscope).expect("child");
            let sig = Signal::new(0i32);
            in_scope(child, || {
                create_effect(move || {
                    last_c.set(sig.get());
                    runs_c.set(runs_c.get() + 1);
                });
            });
            (sig, err_ctx, child)
        });
        rt.flush();
        assert_eq!((runs.get(), last.get()), (1, 0));

        rt.run(|| {
            in_scope(child, || throw_ui_error("boom"));
            sig.set(1);
            err_ctx.clear_errors();
        });
        rt.flush();
        assert_eq!(
            (runs.get(), last.get()),
            (2, 1),
            "F6: clear_errors must re-enqueue effects dirtied while faulted"
        );
    }

    #[test]
    fn f2_clear_subtree_faults_does_not_cross_nested_error_boundary() {
        let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
        let runs = Rc::new(Cell::new(0usize));
        let last = Rc::new(Cell::new(0i32));
        let runs_c = Rc::clone(&runs);
        let last_c = Rc::clone(&last);
        let (sig, outer_ctx, inner_ctx, inner_child) = rt.run(|| {
            let outer_scope = create_child_scope(current_scope_id()).expect("outer");
            let outer_ctx = ErrorContext::new_in_scope(outer_scope);
            provide_context_in_scope(outer_scope, outer_ctx.clone());
            let inner_scope = create_child_scope(outer_scope).expect("inner");
            let inner_ctx = ErrorContext::new_in_scope(inner_scope);
            provide_context_in_scope(inner_scope, inner_ctx.clone());
            let inner_child = create_child_scope(inner_scope).expect("inner_child");
            let sig = Signal::new(0i32);
            in_scope(inner_child, || {
                create_effect(move || {
                    last_c.set(sig.get());
                    runs_c.set(runs_c.get() + 1);
                });
            });
            (sig, outer_ctx, inner_ctx, inner_child)
        });
        rt.flush();
        assert_eq!((runs.get(), last.get()), (1, 0));

        rt.run(|| {
            in_scope(inner_child, || throw_ui_error("inner-boom"));
            sig.set(1);
            outer_ctx.clear_errors();
        });
        rt.flush();
        assert_eq!(
            (runs.get(), last.get()),
            (1, 0),
            "F2: outer clear_errors must not un-fault or run effects inside nested inner ErrorContext"
        );

        rt.run(|| inner_ctx.clear_errors());
        rt.flush();
        assert_eq!(
            (runs.get(), last.get()),
            (2, 1),
            "F2: inner clear_errors must un-fault and run inner_child effect"
        );
    }

    #[test]
    fn f5a_flush_preserves_dirty_on_faulted_effect_until_clear_errors() {
        let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
        let runs = Rc::new(Cell::new(0usize));
        let last = Rc::new(Cell::new(0i32));
        let runs_c = Rc::clone(&runs);
        let last_c = Rc::clone(&last);
        let (sig, err_ctx, child) = rt.run(|| {
            let bscope = create_child_scope(current_scope_id()).expect("bscope");
            let err_ctx = ErrorContext::new_in_scope(bscope);
            provide_context_in_scope(bscope, err_ctx.clone());
            let child = create_child_scope(bscope).expect("child");
            let sig = Signal::new(0i32);
            in_scope(child, || {
                create_effect(move || {
                    last_c.set(sig.get());
                    runs_c.set(runs_c.get() + 1);
                });
            });
            (sig, err_ctx, child)
        });
        rt.flush();
        assert_eq!((runs.get(), last.get()), (1, 0));

        rt.run(|| {
            sig.set(1);
            in_scope(child, || throw_ui_error("boom"));
        });
        rt.flush();
        assert_eq!((runs.get(), last.get()), (1, 0));

        rt.run(|| err_ctx.clear_errors());
        rt.flush();
        assert_eq!(
            (runs.get(), last.get()),
            (2, 1),
            "F5a: flush must preserve dirty=true on faulted effects until clear_errors"
        );
    }
}
