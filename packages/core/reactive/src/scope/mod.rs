//! Scope ownership tree, typed context lookup, `on_cleanup` / `on_node_cleanup`, and
//! stack-local 3-phase panic-isolated `dispose_scope`.

mod activity;
mod dispose;
mod place;

use std::any::{Any, TypeId};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use nativeview_abi::xxh64;

use crate::boundary::ErrorContext;
use crate::ids::{
    CallbackId, DerivedPropId, DrainHookSlotId, EffectSlotId, FieldId, InlineVec, LocalId, MemoId,
    RuntimeId, ScopeId, SlotId, StoredId, TaskSlotId, TriggerId,
};
use crate::runtime::{with_pinned_runtime, with_runtime, RuntimeCore};
use crate::signal::Signal;

pub use activity::{
    is_scope_active, on_activate, on_activate_in_scope, on_deactivate, on_deactivate_in_scope,
    set_scope_activity, use_is_active, ScopeActivity,
};
pub(crate) use dispose::dispose_scope_inner;
pub use place::{create_keyed_child_scope, ChildPlace};
pub(crate) use place::CallsiteOrdinals;

/// Lifecycle state of a scope.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ScopeState {
    /// Scope is active and may own signals, effects, tasks, and children.
    Alive,
    /// Scope is currently running its 3-phase disposal sequence.
    Disposing,
    /// Scope has finished disposal and its slot may be recycled with a new generation.
    Dead,
}

/// Type-erased node cleanup callback invoked during Phase 2 of `dispose_scope_with_payload`.
///
/// The boolean argument is `true` when the owning node's scope itself is being disposed (so
/// modifiers like `WhenModifier` can skip redundant table detach/re-attach work).
pub type NodeCleanupFn = Box<dyn FnOnce(&mut dyn Any, bool)>;

pub(crate) struct NodeCleanupEntry {
    pub(crate) node_scope: ScopeId,
    pub(crate) func: NodeCleanupFn,
}

/// One reactive ownership scope (per component instance / effect owner, not per scene node), with
/// its owned handles, contexts, and type-erased cleanup closures.
pub(crate) struct ScopeRecord {
    pub(crate) generation: u32,
    pub(crate) parent: Option<ScopeId>,
    pub(crate) depth: u32,
    pub(crate) path_hash: u64,
    pub(crate) signal_callsites: CallsiteOrdinals,
    pub(crate) next_child_ordinal: u32,
    pub(crate) children: Vec<ScopeId>,
    pub(crate) state: ScopeState,
    pub(crate) self_suspended: bool,
    pub(crate) suspended_depth: u32,
    pub(crate) faulted: bool,
    pub(crate) has_error_boundary: bool,
    pub(crate) contexts: Vec<(TypeId, Rc<dyn Any>)>,
    pub(crate) cleanups: Vec<Box<dyn FnOnce()>>,
    pub(crate) node_cleanups: Vec<NodeCleanupEntry>,
    pub(crate) activate_hooks: Vec<Rc<RefCell<dyn FnMut()>>>,
    pub(crate) deactivate_hooks: Vec<Rc<RefCell<dyn FnMut()>>>,
    pub(crate) activity_signal: Option<Signal<bool>>,
    pub(crate) owned_flat: Vec<SlotId>,
    pub(crate) owned_local: Vec<LocalId>,
    pub(crate) owned_stored: Vec<StoredId>,
    pub(crate) owned_triggers: Vec<TriggerId>,
    pub(crate) owned_memos: Vec<MemoId>,
    pub(crate) owned_effects: Vec<EffectSlotId>,
    pub(crate) owned_callbacks: Vec<CallbackId>,
    pub(crate) owned_tasks: Vec<TaskSlotId>,
    pub(crate) owned_drain_hooks: Vec<DrainHookSlotId>,
    pub(crate) owned_derived_props: Vec<DerivedPropId>,
    pub(crate) owned_fields: Vec<FieldId>,
}

impl ScopeRecord {
    pub(crate) fn new_root() -> Self {
        Self {
            generation: 1,
            parent: None,
            depth: 0,
            path_hash: xxh64(b"nv.scope.root", 0),
            signal_callsites: CallsiteOrdinals::default(),
            next_child_ordinal: 0,
            children: Vec::new(),
            state: ScopeState::Alive,
            self_suspended: false,
            suspended_depth: 0,
            faulted: false,
            has_error_boundary: false,
            contexts: Vec::new(),
            cleanups: Vec::new(),
            node_cleanups: Vec::new(),
            activate_hooks: Vec::new(),
            deactivate_hooks: Vec::new(),
            activity_signal: None,
            owned_flat: Vec::new(),
            owned_local: Vec::new(),
            owned_stored: Vec::new(),
            owned_triggers: Vec::new(),
            owned_memos: Vec::new(),
            owned_effects: Vec::new(),
            owned_callbacks: Vec::new(),
            owned_tasks: Vec::new(),
            owned_drain_hooks: Vec::new(),
            owned_derived_props: Vec::new(),
            owned_fields: Vec::new(),
        }
    }

    fn reset_as_child(
        &mut self,
        parent: ScopeId,
        depth: u32,
        path_hash: u64,
        suspended_depth: u32,
    ) {
        self.parent = Some(parent);
        self.depth = depth;
        self.path_hash = path_hash;
        self.signal_callsites.clear();
        self.next_child_ordinal = 0;
        self.children.clear();
        self.state = ScopeState::Alive;
        self.self_suspended = false;
        self.suspended_depth = suspended_depth;
        self.faulted = false;
        self.has_error_boundary = false;
        self.contexts.clear();
        self.cleanups.clear();
        self.node_cleanups.clear();
        self.activate_hooks.clear();
        self.deactivate_hooks.clear();
        self.activity_signal = None;
        self.owned_flat.clear();
        self.owned_local.clear();
        self.owned_stored.clear();
        self.owned_triggers.clear();
        self.owned_memos.clear();
        self.owned_effects.clear();
        self.owned_callbacks.clear();
        self.owned_tasks.clear();
        self.owned_drain_hooks.clear();
        self.owned_derived_props.clear();
        self.owned_fields.clear();
    }
}

pub(crate) struct ScopeTree {
    pub(crate) runtime_id: RuntimeId,
    pub(crate) records: Vec<ScopeRecord>,
    /// Whether any scope faulted yet; until then no ancestor walk can find one.
    pub(crate) ever_faulted: bool,
    pub(crate) free_list: VecDeque<u32>,
}

impl ScopeTree {
    pub(crate) fn new(runtime_id: RuntimeId) -> Self {
        Self {
            runtime_id,
            records: vec![ScopeRecord::new_root()],
            ever_faulted: false,
            free_list: VecDeque::new(),
        }
    }

    #[inline]
    pub(crate) fn is_alive(&self, id: ScopeId) -> bool {
        id.belongs_to(self.runtime_id)
            && self
                .records
                .get(id.index as usize)
                .is_some_and(|n| n.generation == id.generation && n.state == ScopeState::Alive)
    }

    #[inline]
    pub(crate) fn is_active(&self, id: ScopeId) -> bool {
        id.belongs_to(self.runtime_id)
            && self.records.get(id.index as usize).is_some_and(|n| {
                n.generation == id.generation
                    && n.state == ScopeState::Alive
                    && n.suspended_depth == 0
            })
    }

    #[inline]
    pub(crate) fn is_disposing_or_dead(&self, id: ScopeId) -> bool {
        !self.is_alive(id)
    }

    /// Walks `id` and its `parent` chain up to (and stopping at) the nearest `ErrorContext`
    /// boundary scope, returning `true` if `id` or any ancestor inside the same boundary faulted.
    #[inline]
    pub(crate) fn is_faulted(&self, mut id: ScopeId) -> bool {
        if !self.ever_faulted || !id.belongs_to(self.runtime_id) {
            return false;
        }
        loop {
            let Some(node) = self.records.get(id.index as usize) else {
                return false;
            };
            if node.generation != id.generation || node.state == ScopeState::Dead {
                return false;
            }
            if node.has_error_boundary {
                return node.faulted;
            }
            if node.faulted {
                return true;
            }
            match node.parent {
                Some(parent) => id = parent,
                None => return false,
            }
        }
    }

    /// Clears `faulted` across `root` and all live descendant scopes (used on `ErrorContext::clear_errors`).
    pub(crate) fn clear_subtree_faults(&mut self, root: ScopeId) {
        if !self.is_alive(root) {
            return;
        }
        let mut stack: InlineVec<ScopeId, 16> = InlineVec::new();
        stack.push(root);
        while let Some(sid) = stack.pop() {
            if !self.is_alive(sid) {
                continue;
            }
            let node = &mut self.records[sid.index as usize];
            node.faulted = false;
            let child_count = node.children.len();
            for i in 0..child_count {
                let child = self.records[sid.index as usize].children[i];
                if self.is_alive(child) {
                    stack.push(child);
                }
            }
        }
    }

    #[inline]
    pub(crate) fn depth(&self, id: ScopeId) -> u32 {
        self.records
            .get(id.index as usize)
            .filter(|n| n.generation == id.generation)
            .map_or(0, |n| n.depth)
    }

    /// Creates a child whose place in the tree is `place` (an ordinal: 4 bytes, a key: 8 bytes).
    pub(crate) fn create_child_at(&mut self, parent: ScopeId, place: &[u8]) -> Option<ScopeId> {
        if !self.is_alive(parent) {
            return None;
        }
        let p = &self.records[parent.index as usize];
        let depth = p.depth.saturating_add(1);
        let parent_suspended_depth = p.suspended_depth;
        let mut hbuf = [0u8; 16];
        hbuf[0..8].copy_from_slice(&p.path_hash.to_le_bytes());
        hbuf[8..8 + place.len()].copy_from_slice(place);
        let path_hash = xxh64(&hbuf[..8 + place.len()], 0);

        let id = if let Some(idx) = self.free_list.pop_front() {
            let node = &mut self.records[idx as usize];
            let generation = node.generation;
            node.reset_as_child(parent, depth, path_hash, parent_suspended_depth);
            ScopeId::new_owned(idx, generation, self.runtime_id)
        } else {
            let idx = u32::try_from(self.records.len()).expect("ScopeTree limit exceeded");
            let mut node = ScopeRecord::new_root();
            node.reset_as_child(parent, depth, path_hash, parent_suspended_depth);
            self.records.push(node);
            ScopeId::new_owned(idx, 1, self.runtime_id)
        };
        self.records[parent.index as usize].children.push(id);
        Some(id)
    }

    pub(crate) fn is_in_subtree(&self, candidate: ScopeId, root: ScopeId) -> bool {
        if !candidate.belongs_to(self.runtime_id) || !root.belongs_to(self.runtime_id) {
            return false;
        }
        let mut cur = candidate;
        loop {
            if cur == root {
                return true;
            }
            let Some(node) = self.records.get(cur.index as usize) else {
                return false;
            };
            if node.generation != cur.generation || node.state == ScopeState::Dead {
                return false;
            }
            match node.parent {
                Some(parent) => cur = parent,
                None => return false,
            }
        }
    }

    pub(crate) fn collect_subtree_flat_slots(&self, root: ScopeId) -> (Option<u64>, Vec<SlotId>) {
        if !self.is_alive(root) {
            return (None, Vec::new());
        }
        let root_path_hash = self.records[root.index as usize].path_hash;
        let mut slots = Vec::new();
        let mut stack: InlineVec<ScopeId, 16> = InlineVec::new();
        stack.push(root);
        while let Some(sid) = stack.pop() {
            if !self.is_alive(sid) {
                continue;
            }
            let node = &self.records[sid.index as usize];
            slots.extend_from_slice(&node.owned_flat);
            for &child in node.children.iter().rev() {
                if self.is_alive(child) {
                    stack.push(child);
                }
            }
        }
        (Some(root_path_hash), slots)
    }

    pub(crate) fn restore_fresh_path_hash(&mut self, scope: ScopeId, path_hash: u64) {
        if !self.is_alive(scope) {
            return;
        }
        let node = &mut self.records[scope.index as usize];
        if node.signal_callsites.is_empty() && node.next_child_ordinal == 0 {
            node.path_hash = path_hash;
        }
    }

    pub(crate) fn next_signal_key_parts(
        &mut self,
        scope: ScopeId,
        callsite_hash: Option<u64>,
    ) -> Option<(u64, u32)> {
        if !self.is_alive(scope) {
            return None;
        }
        let n = &mut self.records[scope.index as usize];
        let ord = match callsite_hash {
            Some(hash) => n.signal_callsites.next_for(hash),
            None => 0,
        };
        Some((n.path_hash, ord))
    }

    pub(crate) fn provide_context<T: 'static>(
        &mut self,
        scope: ScopeId,
        value: T,
    ) -> Result<Option<Rc<dyn Any>>, T> {
        if !self.is_alive(scope) {
            return Err(value);
        }
        let tid = TypeId::of::<T>();
        let rc: Rc<dyn Any> = Rc::new(value);
        let node = &mut self.records[scope.index as usize];
        if tid == TypeId::of::<ErrorContext>() {
            node.has_error_boundary = true;
        }
        let ctxs = &mut node.contexts;
        if let Some(entry) = ctxs.iter_mut().find(|(t, _)| *t == tid) {
            Ok(Some(core::mem::replace(&mut entry.1, rc)))
        } else {
            ctxs.push((tid, rc));
            Ok(None)
        }
    }

    pub(crate) fn find_context<T: 'static>(&self, mut scope: ScopeId) -> Option<Rc<T>> {
        if !scope.belongs_to(self.runtime_id) {
            return None;
        }
        let tid = TypeId::of::<T>();
        loop {
            let node = self.records.get(scope.index as usize)?;
            if node.generation != scope.generation || node.state == ScopeState::Dead {
                return None;
            }
            if let Some((_, rc)) = node.contexts.iter().find(|(t, _)| *t == tid) {
                return Rc::clone(rc).downcast::<T>().ok();
            }
            scope = node.parent?;
        }
    }

    /// Walks from `start` up through ancestors, invoking `f` on each scope's context `T` until
    /// `f` returns `Some(R)`.
    pub(crate) fn find_context_matching<T: 'static, R>(
        &self,
        mut scope: ScopeId,
        mut f: impl FnMut(ScopeId, &T) -> Option<R>,
    ) -> Option<R> {
        if !scope.belongs_to(self.runtime_id) {
            return None;
        }
        let tid = TypeId::of::<T>();
        loop {
            let node = self.records.get(scope.index as usize)?;
            if node.generation != scope.generation || node.state == ScopeState::Dead {
                return None;
            }
            #[expect(
                clippy::disallowed_methods,
                reason = "ScopeRecord::contexts is a TypeId-indexed heterogeneous context map"
            )]
            if let Some((_, rc)) = node.contexts.iter().find(|(t, _)| *t == tid)
                && let Some(val) = rc.downcast_ref::<T>()
                && let Some(found) = f(scope, val)
            {
                return Some(found);
            }
            scope = node.parent?;
        }
    }
}

// ---------------------------------------------------------------------------
// Public Scope & Context APIs
// ---------------------------------------------------------------------------

/// Returns the active [`ScopeId`] on the current thread's [`crate::ReactiveRuntime`].
#[inline]
pub fn current_scope_id() -> ScopeId {
    with_runtime(|rt| rt.current_scope.get())
}

/// Returns `true` if `scope` is currently alive in the active [`crate::ReactiveRuntime`].
#[inline]
pub fn is_scope_alive(scope: ScopeId) -> bool { with_runtime(|rt| rt.core.borrow().scopes.is_alive(scope)) }

/// Returns the parent [`ScopeId`] of `scope`, if `scope` is alive and has one.
#[inline]
pub fn parent_scope_of(scope: ScopeId) -> Option<ScopeId> {
    with_runtime(|rt| { let c = rt.core.borrow(); c.scopes.is_alive(scope).then(|| c.scopes.records[scope.index as usize].parent).flatten() })
}

/// Returns `true` if `scope` (or any ancestor up to the nearest `ErrorContext` boundary) is faulted.
#[inline]
pub fn is_scope_faulted(scope: ScopeId) -> bool {
    with_runtime(|rt| rt.core.borrow().scopes.is_faulted(scope))
}

/// Returns `true` if the active scope (or any ancestor up to the nearest boundary) is faulted.
#[inline]
pub fn current_scope_is_faulted() -> bool {
    with_runtime(|rt| {
        let sid = rt.current_scope.get();
        rt.core.borrow().scopes.is_faulted(sid)
    })
}

/// Creates a new child [`ScopeId`] owned by `parent` (or `None` if `parent` is not alive).
#[inline]
pub fn create_child_scope(parent: ScopeId) -> Option<ScopeId> {
    with_runtime(|rt| rt.core.borrow_mut().scopes.create_child(parent))
}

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
            self.scopes.ever_faulted = true;
        }
    }
}
