//! Read-only causal pending queries for effects and ancestor-owning scopes.

use crate::effect::effect_deps_changed;
use crate::ids::{EffectId, EffectSlotId, ScopeId};
use crate::runtime::{RuntimeCore, try_with_pinned_runtime, try_with_runtime};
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
/// upstream [`crate::Memo`] dependencies to respect Push-Pull early cutoff).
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
        pending && effect_deps_changed(rt, eid)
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

/// Returns `true` if any live, active, unfaulted effect that created `scope` or an ancestor of
/// `scope` is pending and will actually run on the next flush (respecting [`crate::Memo`] early
/// cutoff).
#[inline]
#[must_use]
pub fn ancestor_owner_will_run(scope: ScopeId) -> bool {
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
                let creator = rec.creator_effect.filter(|&eid| is_slot_pending(&core, eid));
                (creator, rec.parent)
            };
            if let Some(eid) = creator
                && effect_deps_changed(rt, eid)
            {
                return true;
            }
            cur = parent;
        }
        false
    })
    .unwrap_or(false)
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
            assert!(is_effect_pending(eff));
            assert_eq!(effect_dirty_count(eff), 1);
            (sig, local, unrelated, eff)
        });
        rt.flush();
        rt.run(|| {
            assert!(!is_effect_pending(eff));
            unrelated.set(1);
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
            // F8: dirty BEFORE suspending must immediately report false.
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

            // F8: dirty BEFORE faulting must also report false.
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
    fn effect_and_ancestor_will_run_respect_memo_early_cutoff() {
        let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
        let leaf_slot = Rc::new(Cell::new(None::<ScopeId>));
        let leaf_cb = Rc::clone(&leaf_slot);
        let (pair, eff) = rt.run(|| {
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
            (pair, eff)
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
        });
    }
}
