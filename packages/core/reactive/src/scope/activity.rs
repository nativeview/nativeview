//! Subtree scope suspension (`ScopeActivity`), `on_activate` / `on_deactivate` lifecycle hooks,
//! and reactive `use_is_active()` signal.

use std::cell::RefCell;
use std::rc::Rc;

use crate::boundary::{catch_boundary_panic, report_error_in_scope};
use crate::effect::WaveKey;
use crate::ids::{EffectSlotId, InlineVec, ScopeId};
use crate::runtime::{with_pinned_runtime, with_runtime, BatchGuard, ScopeRefGuard};
use crate::signal::{ReadSignal, Signal};

/// Execution activity state of a reactive scope subtree.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ScopeActivity {
    /// Effects run normally and `is_scope_active` returns `true`.
    #[default]
    Active,
    /// Effects in this scope and its descendants mark `dirty = true` without enqueuing or running
    /// until the scope is reactivated.
    Suspended,
}

/// Returns `true` if `scope` is alive and neither it nor any ancestor is suspended.
#[inline]
pub fn is_scope_active(scope: ScopeId) -> bool {
    with_runtime(|rt| rt.core.borrow().scopes.is_active(scope))
}

/// Sets the activity state of `scope` (and transitively its live descendant subtree).
///
/// - Transitioning `Active -> Suspended` increments `suspended_depth` across the subtree and
///   fires `on_deactivate` hooks bottom-up (deepest descendants first, LIFO within each scope).
/// - Transitioning `Suspended -> Active` decrements `suspended_depth` across the subtree,
///   fires `on_activate` hooks top-down (ancestors first, FIFO within each scope), and enqueues
///   all dirty effects in newly active scopes into the next flush wave as a single coalesced pass.
/// - Repeated calls with the same state on the same `scope` are idempotent no-ops.
pub fn set_scope_activity(scope: ScopeId, activity: ScopeActivity) {
    with_pinned_runtime(|rt| {
        match activity {
            ScopeActivity::Suspended => suspend_scope_inner(rt, scope),
            ScopeActivity::Active => activate_scope_inner(rt, scope),
        }
    });
}

/// A scope's activity hook, collected under the core borrow and run after it is released.
type ScopeHook = (ScopeId, Rc<RefCell<dyn FnMut()>>);

fn suspend_scope_inner(rt: &Rc<crate::runtime::RuntimeInner>, root: ScopeId) {
    let mut signals: InlineVec<Signal<bool>, 8> = InlineVec::new();
    let mut hooks: InlineVec<ScopeHook, 16> = InlineVec::new();

    {
        let mut core = rt.core.borrow_mut();
        if !core.scopes.is_alive(root) {
            return;
        }
        if core.scopes.records[root.index as usize].self_suspended {
            return;
        }
        core.scopes.records[root.index as usize].self_suspended = true;

        // Post-order traversal (deepest descendants first) for bottom-up `on_deactivate`.
        let mut stack: InlineVec<(ScopeId, bool), 16> = InlineVec::new();
        stack.push((root, false));
        while let Some((sid, visited)) = stack.pop() {
            if visited {
                let node = &core.scopes.records[sid.index as usize];
                if node.suspended_depth == 1 {
                    if let Some(sig) = node.activity_signal {
                        signals.push(sig);
                    }
                    for hook in node.deactivate_hooks.iter().rev() {
                        hooks.push((sid, Rc::clone(hook)));
                    }
                }
                continue;
            }
            if !core.scopes.is_alive(sid) {
                continue;
            }
            let node = &mut core.scopes.records[sid.index as usize];
            node.suspended_depth = node.suspended_depth.saturating_add(1);
            stack.push((sid, true));
            let child_count = node.children.len();
            // Push children in forward order so LIFO stack visits them in reverse order,
            // yielding reverse-child post-order (matching `dispose_scope`).
            for i in 0..child_count {
                let child = core.scopes.records[sid.index as usize].children[i];
                if core.scopes.is_alive(child) {
                    stack.push((child, false));
                }
            }
        }
    }

    if signals.is_empty() && hooks.is_empty() {
        return;
    }

    let _batch = BatchGuard::enter();
    signals.drain_fifo(|sig| {
        let _ = sig.try_set(false);
    });
    hooks.drain_fifo(|(sid, hook)| {
        let core = rt.core.borrow();
        if !core.scopes.is_alive(sid) || core.scopes.is_active(sid) {
            return;
        }
        drop(core);
        let _scope_guard = ScopeRefGuard::enter(rt, sid);
        if let Err(captured) = catch_boundary_panic(move || {
            if let Ok(mut cb) = hook.try_borrow_mut() {
                cb();
            }
        }) {
            report_error_in_scope(rt, sid, captured);
        }
    });
}

fn activate_scope_inner(rt: &Rc<crate::runtime::RuntimeInner>, root: ScopeId) {
    let mut signals: InlineVec<Signal<bool>, 8> = InlineVec::new();
    let mut hooks: InlineVec<ScopeHook, 16> = InlineVec::new();

    {
        let mut core = rt.core.borrow_mut();
        if !core.scopes.is_alive(root) {
            return;
        }
        if !core.scopes.records[root.index as usize].self_suspended {
            return;
        }
        core.scopes.records[root.index as usize].self_suspended = false;

        // Pre-order traversal (parents before children) for top-down `on_activate`.
        let mut dirty_effects: InlineVec<EffectSlotId, 16> = InlineVec::new();
        let mut stack: InlineVec<ScopeId, 16> = InlineVec::new();
        stack.push(root);
        while let Some(sid) = stack.pop() {
            if !core.scopes.is_alive(sid) {
                continue;
            }
            let node = &mut core.scopes.records[sid.index as usize];
            node.suspended_depth = node.suspended_depth.saturating_sub(1);
            if node.suspended_depth == 0 {
                if let Some(sig) = node.activity_signal {
                    signals.push(sig);
                }
                for hook in &node.activate_hooks {
                    hooks.push((sid, Rc::clone(hook)));
                }
                for &eid in &node.owned_effects {
                    dirty_effects.push(eid);
                }
            }
            let child_count = node.children.len();
            // Push children in reverse so pre-order visits them in creation order.
            for i in (0..child_count).rev() {
                let child = core.scopes.records[sid.index as usize].children[i];
                if core.scopes.is_alive(child) {
                    stack.push(child);
                }
            }
        }

        // Enqueue every live dirty effect in the newly active scopes into the next flush wave.
        let is_flushing = core.is_flushing;
        dirty_effects.drain_fifo(|eid| {
            let Some(slot) = core.effects.get_mut(eid.index as usize) else {
                return;
            };
            if !slot.live || slot.generation != eid.generation || !slot.dirty || slot.queued {
                return;
            }
            slot.queued = true;
            let key = WaveKey {
                scope_depth: slot.scope_depth,
                creation_order: slot.creation_order,
                effect_id: eid,
            };
            if is_flushing {
                core.next_wave.push(key);
            } else {
                core.current_wave.push(key);
            }
        });
    }

    let _batch = BatchGuard::enter();
    signals.drain_fifo(|sig| {
        let _ = sig.try_set(true);
    });
    hooks.drain_fifo(|(sid, hook)| {
        if !rt.core.borrow().scopes.is_active(sid) {
            return;
        }
        let _scope_guard = ScopeRefGuard::enter(rt, sid);
        if let Err(captured) = catch_boundary_panic(move || {
            if let Ok(mut cb) = hook.try_borrow_mut() {
                cb();
            }
        }) {
            report_error_in_scope(rt, sid, captured);
        }
    });
}

/// Registers a callback invoked top-down whenever the current scope transitions from
/// [`ScopeActivity::Suspended`] back to [`ScopeActivity::Active`].
#[inline]
pub fn on_activate(f: impl FnMut() + 'static) {
    let scope = super::current_scope_id();
    on_activate_in_scope(scope, f);
}

/// Registers an activation callback on an explicit `scope`.
#[inline]
pub fn on_activate_in_scope(scope: ScopeId, f: impl FnMut() + 'static) {
    let rejected = with_runtime(|rt| {
        let mut core = rt.core.borrow_mut();
        if core.scopes.is_alive(scope) {
            core.scopes.records[scope.index as usize]
                .activate_hooks
                .push(Rc::new(RefCell::new(f)));
            None
        } else {
            Some(f)
        }
    });
    drop(rejected);
}

/// Registers a callback invoked bottom-up whenever the current scope transitions from
/// [`ScopeActivity::Active`] to [`ScopeActivity::Suspended`].
#[inline]
pub fn on_deactivate(f: impl FnMut() + 'static) {
    let scope = super::current_scope_id();
    on_deactivate_in_scope(scope, f);
}

/// Registers a deactivation callback on an explicit `scope`.
#[inline]
pub fn on_deactivate_in_scope(scope: ScopeId, f: impl FnMut() + 'static) {
    let rejected = with_runtime(|rt| {
        let mut core = rt.core.borrow_mut();
        if core.scopes.is_alive(scope) {
            core.scopes.records[scope.index as usize]
                .deactivate_hooks
                .push(Rc::new(RefCell::new(f)));
            None
        } else {
            Some(f)
        }
    });
    drop(rejected);
}

/// Returns a reactive [`ReadSignal<bool>`] tracking whether the current scope is currently active.
///
/// The signal is lazily allocated per scope (volatile, excluded from state snapshots) and updates
/// automatically whenever the scope or an ancestor transitions between [`ScopeActivity::Active`]
/// and [`ScopeActivity::Suspended`].
pub fn use_is_active() -> ReadSignal<bool> {
    let (scope, existing, active) = with_runtime(|rt| {
        let scope = rt.current_scope.get();
        let core = rt.core.borrow();
        let active = core.scopes.is_active(scope);
        let existing = if core.scopes.is_alive(scope) {
            core.scopes.records[scope.index as usize].activity_signal
        } else {
            None
        };
        (scope, existing, active)
    });
    if let Some(sig) = existing {
        return sig.read_only();
    }
    let sig = Signal::new_volatile_in_scope(scope, active);
    with_runtime(|rt| {
        let mut core = rt.core.borrow_mut();
        if core.scopes.is_alive(scope) {
            core.scopes.records[scope.index as usize].activity_signal = Some(sig);
        }
    });
    sig.read_only()
}
