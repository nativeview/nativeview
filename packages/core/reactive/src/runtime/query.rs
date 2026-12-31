//! Read-only causal pending queries for effects and ancestor-owning scopes.

use crate::ids::{EffectId, ScopeId};
use crate::runtime::try_with_runtime;
use crate::scope::ScopeState;

/// Returns `true` if `effect` is alive on the current thread's [`crate::ReactiveRuntime`] and
/// currently dirty and queued in a wave awaiting execution.
#[inline]
#[must_use]
pub fn is_effect_pending(effect: EffectId) -> bool {
    try_with_runtime(|rt| {
        if effect.runtime_id != rt.id {
            return false;
        }
        rt.core.try_borrow().is_ok_and(|core| {
            core.effects
                .get(effect.index as usize)
                .is_some_and(|e| e.live && e.generation == effect.generation && e.dirty && e.queued)
        })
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

/// Returns `true` if any live effect that created `scope` or an ancestor of `scope` (such as an
/// enclosing `Show`, `Match`, `For`, or `ErrorBoundary` effect) is currently dirty and queued.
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
                && core.effects.get(eid.index as usize).is_some_and(|e| {
                    e.live && e.generation == eid.generation && e.dirty && e.queued
                })
            {
                return true;
            }
            cur = rec.parent;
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
        FlushMode, LocalSignal, ReactiveRuntime, ScopeActivity, Signal, create_child_scope,
        create_effect, create_effect_in_scope, current_scope_id, dispose_scope, in_scope,
        set_scope_activity, untrack,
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
            assert_eq!(effect_dirty_count(eff), 2);

            // Reasserting an already-queued LocalSignal still bumps dirty_count.
            local.set("a".into());
            assert!(is_effect_pending(eff));
            assert_eq!(effect_dirty_count(eff), 3);
        });
        rt.flush();
        rt.run(|| assert!(!is_effect_pending(eff)));
    }

    #[test]
    fn suspended_and_disposed_effects_report_not_pending() {
        let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
        let (sig, child, eff) = rt.run(|| {
            let sig = Signal::new(0i32);
            let child = create_child_scope(current_scope_id()).expect("child");
            let eff = create_effect_in_scope(child, move || {
                let _ = sig.get();
            });
            (sig, child, eff)
        });
        rt.flush();
        rt.run(|| {
            set_scope_activity(child, ScopeActivity::Suspended);
            sig.set(1);
            assert!(!is_effect_pending(eff));
            dispose_scope(child);
            assert!(!is_effect_pending(eff));
            assert_eq!(effect_dirty_count(eff), 0);
        });
    }

    #[test]
    fn ancestor_owner_pending_tracks_enclosing_branch_creator_only() {
        let rt = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
        let leaf_slot = Rc::new(Cell::new(None::<ScopeId>));
        let leaf_cb = Rc::clone(&leaf_slot);
        let (show, unrelated) = rt.run(|| {
            let show = Signal::new(true);
            let unrelated = Signal::new(0i32);
            let parent = current_scope_id();
            create_effect(move || {
                if show.get() {
                    untrack(|| {
                        let branch = create_child_scope(parent).expect("branch");
                        let leaf = in_scope(branch, || {
                            create_child_scope(current_scope_id()).expect("leaf")
                        });
                        leaf_cb.set(Some(leaf));
                    });
                }
            });
            create_effect(move || {
                let _ = unrelated.get();
            });
            (show, unrelated)
        });
        rt.flush();
        let leaf = leaf_slot.get().expect("leaf mounted");
        rt.run(|| {
            assert!(!has_pending_ancestor_owner(leaf));
            unrelated.set(1);
            assert!(!has_pending_ancestor_owner(leaf));
            show.set(false);
            assert!(has_pending_ancestor_owner(leaf));
        });
    }
}
