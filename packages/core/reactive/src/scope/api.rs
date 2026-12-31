//! Public scope context, cleanup, disposal, and scoped-snapshot helpers.

use std::any::{Any, TypeId};
use std::rc::Rc;

use crate::ids::ScopeId;
use crate::runtime::{with_pinned_runtime, with_runtime, RuntimeCore};

use super::{dispose_scope_inner, NodeCleanupEntry, NodeCleanupFn, ScopeState};

#[cfg_attr(target_arch = "wasm32", inline(never))]
fn push_cleanup_boxed(scope: Option<ScopeId>, f: Box<dyn FnOnce()>) {
    let rejected = with_runtime(|rt| {
        let sid = scope.unwrap_or_else(|| rt.current_scope.get());
        let mut core = rt.core.borrow_mut();
        if core.scopes.is_alive(sid) {
            core.scopes.records[sid.index as usize].cleanups.push(f);
            None
        } else {
            Some(f)
        }
    });
    drop(rejected);
}

#[cfg_attr(target_arch = "wasm32", inline(never))]
fn push_node_cleanup_boxed(scope: Option<ScopeId>, node_scope: ScopeId, f: NodeCleanupFn) {
    #[cfg(feature = "origins")]
    let f = crate::origins::keep_writer_of_cleanup(f);
    let rejected = with_runtime(|rt| {
        let sid = scope.unwrap_or_else(|| rt.current_scope.get());
        let mut core = rt.core.borrow_mut();
        if core.scopes.is_alive(sid) {
            core.scopes.records[sid.index as usize]
                .node_cleanups
                .push(NodeCleanupEntry { node_scope, func: f });
            None
        } else {
            Some(f)
        }
    });
    drop(rejected);
}

#[cfg_attr(target_arch = "wasm32", inline(never))]
fn find_context_any_current(tid: TypeId) -> Option<Rc<dyn Any>> {
    crate::runtime::try_with_runtime(|rt| {
        let mut scope = rt.current_scope.get();
        let core = rt.core.borrow();
        if !scope.belongs_to(core.scopes.runtime_id) {
            return None;
        }
        loop {
            let node = core.scopes.records.get(scope.index as usize)?;
            if node.generation != scope.generation || node.state == ScopeState::Dead {
                return None;
            }
            if let Some((_, rc)) = node.contexts.iter().find(|(t, _)| *t == tid) {
                return Some(Rc::clone(rc));
            }
            scope = node.parent?;
        }
    })
    .ok()
    .flatten()
}

/// Provides a typed context value on the current scope (shadowing any ancestor context of type `T`).
#[inline]
pub fn provide_context<T: 'static>(value: T) {
    let displaced = with_runtime(|rt| {
        let sid = rt.current_scope.get();
        rt.core.borrow_mut().scopes.provide_context(sid, value)
    });
    drop(displaced);
}

/// Provides a typed context value on an explicit `scope`.
#[inline]
pub fn provide_context_in_scope<T: 'static>(scope: ScopeId, value: T) {
    let displaced = with_runtime(|rt| rt.core.borrow_mut().scopes.provide_context(scope, value));
    drop(displaced);
}

/// Looks up a `Clone` context of type `T` walking up from the current scope.
///
/// Returns `None` if no context of type `T` is provided or if no reactive runtime is active.
#[inline(always)]
pub fn try_use_context<T: Clone + 'static>() -> Option<T> {
    let rc = find_context_any_current(TypeId::of::<T>())?;
    #[expect(
        clippy::disallowed_methods,
        reason = "find_context_any_current matched TypeId::of::<T>() against ScopeRecord::contexts"
    )]
    rc.downcast_ref::<T>().cloned()
}

/// Borrows a context of type `T` from the nearest ancestor scope without requiring `T: Clone`.
///
/// Returns `None` if no context of type `T` is provided or if no reactive runtime is active.
#[inline(always)]
pub fn with_context<T: 'static, R>(f: impl FnOnce(&T) -> R) -> Option<R> {
    let rc = find_context_any_current(TypeId::of::<T>())?;
    #[expect(
        clippy::disallowed_methods,
        reason = "find_context_any_current matched TypeId::of::<T>() against ScopeRecord::contexts"
    )]
    let val = rc.downcast_ref::<T>()?;
    Some(f(val))
}

/// Registers a cleanup closure to run LIFO when the current scope is disposed.
#[inline(always)]
pub fn on_cleanup(f: impl FnOnce() + 'static) {
    push_cleanup_boxed(None, Box::new(f));
}

/// Registers a cleanup closure to run LIFO when an explicit `scope` is disposed.
#[inline(always)]
pub fn on_cleanup_in_scope(scope: ScopeId, f: impl FnOnce() + 'static) {
    push_cleanup_boxed(Some(scope), Box::new(f));
}

/// Registers a type-erased node cleanup callback on the current scope, receiving `&mut dyn Any`
/// (e.g. `&mut Transaction` passed by `core/view`) and `node_scope_disposing: bool`.
#[inline(always)]
pub fn on_node_cleanup(node_scope: ScopeId, f: impl FnOnce(&mut dyn Any, bool) + 'static) {
    push_node_cleanup_boxed(None, node_scope, Box::new(f));
}

/// Registers a type-erased node cleanup callback on an explicit `scope`.
#[inline(always)]
pub fn on_node_cleanup_in_scope(
    scope: ScopeId,
    node_scope: ScopeId,
    f: impl FnOnce(&mut dyn Any, bool) + 'static,
) {
    push_node_cleanup_boxed(Some(scope), node_scope, Box::new(f));
}

/// Disposes `scope` and all its descendants using 3-phase stack-local panic-isolated teardown.
#[inline]
pub fn dispose_scope(scope: ScopeId) {
    with_pinned_runtime(|rt| dispose_scope_inner(rt, scope, None));
}

/// Disposes `scope` and all its descendants, forwarding `payload` to registered `on_node_cleanup`
/// callbacks.
#[inline]
pub fn dispose_scope_with_payload(scope: ScopeId, payload: &mut dyn Any) {
    with_pinned_runtime(|rt| dispose_scope_inner(rt, scope, Some(payload)));
}

/// Captures all live, non-volatile [`crate::StateSlab`] slots owned by `scope` and its alive
/// descendant scopes into an `NVSS` v2 binary snapshot.
///
/// The snapshot preserves the subtree root's deterministic `path_hash` so remounting the subtree
/// later via [`with_scope_snapshot`] restores every call-site-keyed [`crate::Signal`] and
/// [`crate::use_local_from`] / [`crate::Rehydrate`] handle inside it.
pub fn dump_scope_subtree(scope: ScopeId) -> Vec<u8> {
    with_runtime(|rt| crate::state_slab::scoped::dump_scope_subtree_inner(rt, scope))
}

/// Executes `f` inside `scope` with `bytes` (produced by [`dump_scope_subtree`]) staged for
/// mount-time rehydration of matching [`crate::StateSlab`] slots within `scope`'s subtree.
///
/// Nested calls compose cleanly on a stack, and an RAII guard guarantees the staged snapshot is
/// always popped even if `f` panics.
pub fn with_scope_snapshot<R>(
    scope: ScopeId,
    bytes: &[u8],
    f: impl FnOnce() -> R,
) -> Result<R, crate::state_slab::SnapshotError> {
    with_pinned_runtime(|rt| crate::state_slab::scoped::with_scope_snapshot_inner(rt, scope, bytes, f))
}

impl RuntimeCore {
    pub(crate) fn mark_scope_faulted(&mut self, scope: ScopeId) {
        if !scope.belongs_to(self.scopes.runtime_id) {
            return;
        }
        if let Some(node) = self.scopes.records.get_mut(scope.index as usize)
            && node.generation == scope.generation
        {
            node.faulted = true;
            node.fault_epoch = node.fault_epoch.wrapping_add(1);
            self.scopes.ever_faulted = true;
        }
    }

    pub(crate) fn bump_scope_fault_epoch(&mut self, scope: ScopeId) {
        if !scope.belongs_to(self.scopes.runtime_id) {
            return;
        }
        if let Some(node) = self.scopes.records.get_mut(scope.index as usize)
            && node.generation == scope.generation
        {
            node.fault_epoch = node.fault_epoch.wrapping_add(1);
            self.scopes.ever_faulted = true;
        }
    }
}
