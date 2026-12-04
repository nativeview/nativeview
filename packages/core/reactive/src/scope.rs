//! Scope ownership tree, typed context lookup, `on_cleanup` / `on_node_cleanup`, and
//! stack-local 3-phase panic-isolated `dispose_scope`.

use std::any::{Any, TypeId};
use std::collections::VecDeque;
use std::rc::Rc;

use nativeview_abi::xxh64;

use crate::boundary::catch_boundary_panic;
use crate::ids::{
    next_gen, CallbackId, DerivedPropId, DrainHookId, EffectId, FieldId, InlineVec, LocalId,
    MemoId, ScopeId, SlotId, StoredId, TaskId, TriggerId,
};
use crate::local_slab::DeferredSlotDrop;
use crate::runtime::{with_runtime, RuntimeCore, RuntimeInner};

/// Lifecycle state of a scope node.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ScopeState {
    Alive,
    Disposing,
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

pub(crate) struct ScopeNode {
    pub(crate) generation: u32,
    pub(crate) parent: Option<ScopeId>,
    pub(crate) depth: u32,
    pub(crate) path_hash: u64,
    pub(crate) next_signal_ordinal: u32,
    pub(crate) next_child_ordinal: u32,
    pub(crate) children: Vec<ScopeId>,
    pub(crate) state: ScopeState,
    pub(crate) faulted: bool,
    pub(crate) contexts: Vec<(TypeId, Rc<dyn Any>)>,
    pub(crate) cleanups: Vec<Box<dyn FnOnce()>>,
    pub(crate) node_cleanups: Vec<NodeCleanupEntry>,
    pub(crate) owned_flat: Vec<SlotId>,
    pub(crate) owned_local: Vec<LocalId>,
    pub(crate) owned_stored: Vec<StoredId>,
    pub(crate) owned_triggers: Vec<TriggerId>,
    pub(crate) owned_memos: Vec<MemoId>,
    pub(crate) owned_effects: Vec<EffectId>,
    pub(crate) owned_callbacks: Vec<CallbackId>,
    pub(crate) owned_tasks: Vec<TaskId>,
    pub(crate) owned_drain_hooks: Vec<DrainHookId>,
    pub(crate) owned_derived_props: Vec<DerivedPropId>,
    pub(crate) owned_fields: Vec<FieldId>,
}

impl ScopeNode {
    pub(crate) fn new_root() -> Self {
        Self {
            generation: 1,
            parent: None,
            depth: 0,
            path_hash: xxh64(b"nv.scope.root", 0),
            next_signal_ordinal: 0,
            next_child_ordinal: 0,
            children: Vec::new(),
            state: ScopeState::Alive,
            faulted: false,
            contexts: Vec::new(),
            cleanups: Vec::new(),
            node_cleanups: Vec::new(),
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

    fn reset_as_child(&mut self, parent: ScopeId, depth: u32, path_hash: u64) {
        self.parent = Some(parent);
        self.depth = depth;
        self.path_hash = path_hash;
        self.next_signal_ordinal = 0;
        self.next_child_ordinal = 0;
        self.children.clear();
        self.state = ScopeState::Alive;
        self.faulted = false;
        self.contexts.clear();
        self.cleanups.clear();
        self.node_cleanups.clear();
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
    pub(crate) nodes: Vec<ScopeNode>,
    pub(crate) free_list: VecDeque<u32>,
}

impl ScopeTree {
    pub(crate) fn new() -> Self {
        Self {
            nodes: vec![ScopeNode::new_root()],
            free_list: VecDeque::new(),
        }
    }

    #[inline]
    pub(crate) fn is_alive(&self, id: ScopeId) -> bool {
        self.nodes
            .get(id.index as usize)
            .is_some_and(|n| n.generation == id.generation && n.state == ScopeState::Alive)
    }

    #[inline]
    pub(crate) fn is_disposing_or_dead(&self, id: ScopeId) -> bool {
        !self.is_alive(id)
    }

    #[inline]
    pub(crate) fn is_faulted(&self, id: ScopeId) -> bool {
        self.nodes
            .get(id.index as usize)
            .is_some_and(|n| n.generation == id.generation && n.faulted)
    }

    #[inline]
    pub(crate) fn depth(&self, id: ScopeId) -> u32 {
        self.nodes
            .get(id.index as usize)
            .filter(|n| n.generation == id.generation)
            .map_or(0, |n| n.depth)
    }

    pub(crate) fn create_child(&mut self, parent: ScopeId) -> Option<ScopeId> {
        if !self.is_alive(parent) {
            return None;
        }
        let p = &mut self.nodes[parent.index as usize];
        let depth = p.depth.saturating_add(1);
        let child_ord = p.next_child_ordinal;
        p.next_child_ordinal = child_ord.wrapping_add(1);
        let mut hbuf = [0u8; 12];
        hbuf[0..8].copy_from_slice(&p.path_hash.to_le_bytes());
        hbuf[8..12].copy_from_slice(&child_ord.to_le_bytes());
        let path_hash = xxh64(&hbuf, 0);

        let id = if let Some(idx) = self.free_list.pop_front() {
            let node = &mut self.nodes[idx as usize];
            let generation = node.generation;
            node.reset_as_child(parent, depth, path_hash);
            ScopeId::new(idx, generation)
        } else {
            let idx = u32::try_from(self.nodes.len()).expect("ScopeTree limit exceeded");
            let mut node = ScopeNode::new_root();
            node.reset_as_child(parent, depth, path_hash);
            self.nodes.push(node);
            ScopeId::new(idx, 1)
        };
        self.nodes[parent.index as usize].children.push(id);
        Some(id)
    }

    pub(crate) fn next_signal_key_parts(&mut self, scope: ScopeId) -> Option<(u64, u32)> {
        if !self.is_alive(scope) {
            return None;
        }
        let n = &mut self.nodes[scope.index as usize];
        let ord = n.next_signal_ordinal;
        n.next_signal_ordinal = ord.wrapping_add(1);
        Some((n.path_hash, ord))
    }

    pub(crate) fn provide_context<T: 'static>(&mut self, scope: ScopeId, value: T) -> bool {
        if !self.is_alive(scope) {
            return false;
        }
        let tid = TypeId::of::<T>();
        let rc: Rc<dyn Any> = Rc::new(value);
        let ctxs = &mut self.nodes[scope.index as usize].contexts;
        if let Some(entry) = ctxs.iter_mut().find(|(t, _)| *t == tid) {
            entry.1 = rc;
        } else {
            ctxs.push((tid, rc));
        }
        true
    }

    pub(crate) fn find_context<T: 'static>(&self, mut scope: ScopeId) -> Option<Rc<T>> {
        let tid = TypeId::of::<T>();
        loop {
            let node = self.nodes.get(scope.index as usize)?;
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
        let tid = TypeId::of::<T>();
        loop {
            let node = self.nodes.get(scope.index as usize)?;
            if node.generation != scope.generation || node.state == ScopeState::Dead {
                return None;
            }
            #[expect(
                clippy::disallowed_methods,
                reason = "ScopeNode::contexts is a TypeId-indexed heterogeneous context map"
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

/// Stack-local 3-phase panic-isolated scope disposal (`dispose_scope_with_payload`).
///
/// Uses strictly stack-local [`InlineVec`] buffers (zero shared runtime scratch `RefCell`
/// borrows), so nested / re-entrant `dispose_scope` calls inside `on_cleanup` or `T::drop` are
/// 100% sound.
pub(crate) fn dispose_scope_inner(
    rt: &RuntimeInner,
    target: ScopeId,
    mut node_payload: Option<&mut dyn Any>,
) {
    // Stack-local stolen resources (zero shared runtime scratch!).
    let mut scopes_postorder: InlineVec<ScopeId, 16> = InlineVec::new();
    let mut stolen_tasks: InlineVec<std::pin::Pin<Box<dyn std::future::Future<Output = ()> + 'static>>, 8> =
        InlineVec::new();
    let mut stolen_cleanups: InlineVec<Box<dyn FnOnce()>, 16> = InlineVec::new();
    let mut stolen_node_cleanups: InlineVec<NodeCleanupEntry, 16> = InlineVec::new();
    let mut stolen_flat: InlineVec<SlotId, 16> = InlineVec::new();
    let mut stolen_local: InlineVec<LocalId, 16> = InlineVec::new();
    let mut stolen_stored: InlineVec<StoredId, 16> = InlineVec::new();
    let mut stolen_triggers: InlineVec<TriggerId, 16> = InlineVec::new();
    let mut stolen_memos: InlineVec<MemoId, 16> = InlineVec::new();
    let mut stolen_effects: InlineVec<EffectId, 16> = InlineVec::new();
    let mut stolen_callbacks: InlineVec<CallbackId, 8> = InlineVec::new();
    let mut stolen_drain_hooks: InlineVec<DrainHookId, 4> = InlineVec::new();
    let mut stolen_derived_props: InlineVec<DerivedPropId, 8> = InlineVec::new();
    let mut stolen_fields: InlineVec<FieldId, 8> = InlineVec::new();
    let mut stolen_contexts: InlineVec<Rc<dyn Any>, 8> = InlineVec::new();

    // -----------------------------------------------------------------------
    // Phase 1: Mark & Steal (brief mutable borrow of RuntimeCore)
    // -----------------------------------------------------------------------
    {
        let mut core = rt.core.borrow_mut();
        if !core.scopes.is_alive(target) {
            return;
        }

        // Collect subtree in post-order (deepest descendants first) without recursion overflow.
        let mut stack: InlineVec<(ScopeId, bool), 16> = InlineVec::new();
        stack.push((target, false));
        while let Some((sid, visited)) = stack.pop() {
            if visited {
                scopes_postorder.push(sid);
                continue;
            }
            if !core.scopes.is_alive(sid) {
                continue;
            }
            // Mark Disposing immediately so any subsequent checks see `is_alive == false`.
            core.scopes.nodes[sid.index as usize].state = ScopeState::Disposing;
            stack.push((sid, true));
            let child_count = core.scopes.nodes[sid.index as usize].children.len();
            for i in 0..child_count {
                let child = core.scopes.nodes[sid.index as usize].children[i];
                if core.scopes.is_alive(child) {
                    stack.push((child, false));
                }
            }
        }

        // Detach target from its parent's children list.
        if let Some(parent_id) = core.scopes.nodes[target.index as usize].parent
            && core.scopes.is_alive(parent_id)
        {
            core.scopes.nodes[parent_id.index as usize]
                .children
                .retain(|&c| c != target);
        }

        // Steal all owned handles, tasks, cleanups, and contexts from collected scopes.
        // We iterate post-order (children before parents) and push cleanups so LIFO drain runs
        // parents' cleanups after children's (or within each scope LIFO).
        // Specifically: push parent-to-child? Wait: `scopes_postorder` is [child, ..., target].
        // Pushing cleanups in FIFO order within each scope from target -> child means `drain_lifo`
        // runs child cleanups LIFO first, then parent cleanups LIFO!
        // Let's collect scopes into a small list and iterate in reverse (parent -> child) for
        // cleanups, or drain each scope's cleanups LIFO in post-order directly!
        let mut scope_list: InlineVec<ScopeId, 16> = InlineVec::new();
        scopes_postorder.drain_fifo(|sid| scope_list.push(sid));

        // Walk post-order (children first, then parents) to steal tasks/handles.
        let mut post_copy: InlineVec<ScopeId, 16> = InlineVec::new();
        scope_list.drain_fifo(|sid| {
            post_copy.push(sid);
            let core = &mut *core;
            let node = &mut core.scopes.nodes[sid.index as usize];
            node.children.clear();
            for tid in node.owned_tasks.drain(..) {
                if let Some(fut) = core.executor.cancel_and_take_task(tid) {
                    stolen_tasks.push(fut);
                }
            }
            // Reverse each scope's cleanups onto `stolen_cleanups`? Better: push in reverse so
            // FIFO drain executes child cleanups in LIFO order before parent cleanups in LIFO order!
            while let Some(cb) = node.cleanups.pop() {
                stolen_cleanups.push(cb);
            }
            while let Some(ncb) = node.node_cleanups.pop() {
                stolen_node_cleanups.push(ncb);
            }
            for id in node.owned_flat.drain(..) {
                stolen_flat.push(id);
            }
            for id in node.owned_local.drain(..) {
                stolen_local.push(id);
            }
            for id in node.owned_stored.drain(..) {
                stolen_stored.push(id);
            }
            for id in node.owned_triggers.drain(..) {
                stolen_triggers.push(id);
            }
            for id in node.owned_memos.drain(..) {
                stolen_memos.push(id);
            }
            for id in node.owned_effects.drain(..) {
                stolen_effects.push(id);
            }
            for id in node.owned_callbacks.drain(..) {
                stolen_callbacks.push(id);
            }
            for id in node.owned_drain_hooks.drain(..) {
                stolen_drain_hooks.push(id);
            }
            for id in node.owned_derived_props.drain(..) {
                stolen_derived_props.push(id);
            }
            for id in node.owned_fields.drain(..) {
                stolen_fields.push(id);
            }
            for (_, ctx) in node.contexts.drain(..) {
                stolen_contexts.push(ctx);
            }
        });
        scopes_postorder = post_copy;
    }
    // `core` borrow is RELEASED here!

    // -----------------------------------------------------------------------
    // Phase 2: Panic-Isolated User Teardown (outside ALL runtime borrows!)
    // -----------------------------------------------------------------------
    stolen_tasks.drain_fifo(|fut| {
        let _ = catch_boundary_panic(move || drop(fut));
    });

    stolen_cleanups.drain_fifo(|cb| {
        let _ = catch_boundary_panic(cb);
    });

    let mut fallback_unit: () = ();
    stolen_node_cleanups.drain_fifo(|entry| {
        let node_scope_disposing = rt.core.borrow().scopes.is_disposing_or_dead(entry.node_scope);
        let payload_ref: &mut dyn Any = match node_payload.as_deref_mut() {
            Some(p) => p,
            None => &mut fallback_unit,
        };
        let _ = catch_boundary_panic(move || (entry.func)(payload_ref, node_scope_disposing));
    });

    // Drop stolen contexts outside borrows (in case a context holds a custom `Drop` like SuspendGuard).
    stolen_contexts.drain_lifo(|ctx| {
        let _ = catch_boundary_panic(move || drop(ctx));
    });

    // -----------------------------------------------------------------------
    // Phase 3: Unlink & Recycle (brief borrow to unlink & extract deferred drops,
    // then drop payloads strictly outside borrows!)
    // -----------------------------------------------------------------------
    let mut deferred_drops: InlineVec<DeferredSlotDrop, 16> = InlineVec::new();
    let mut deferred_anys: InlineVec<Rc<dyn Any>, 16> = InlineVec::new();

    {
        let mut core = rt.core.borrow_mut();

        stolen_effects.drain_fifo(|eid| {
            if let Some(rc) = core.dispose_effect_slot(eid) {
                deferred_anys.push(rc);
            }
        });
        stolen_memos.drain_fifo(|mid| {
            if let Some(rc) = core.dispose_memo_slot(mid) {
                deferred_anys.push(rc);
            }
        });
        stolen_flat.drain_fifo(|sid| {
            let _ = core.state_slab.free_slot(sid);
        });
        stolen_local.drain_fifo(|lid| {
            if let Some(dd) = core.dispose_local_entry(lid) {
                deferred_drops.push(dd);
            }
        });
        stolen_stored.drain_fifo(|sid| {
            if let Some(dd) = core.dispose_stored_entry(sid) {
                deferred_drops.push(dd);
            }
        });
        stolen_triggers.drain_fifo(|tid| {
            core.dispose_trigger_slot(tid);
        });
        stolen_callbacks.drain_fifo(|cid| {
            if let Some(rc) = core.dispose_callback_slot(cid) {
                deferred_anys.push(rc);
            }
        });
        stolen_drain_hooks.drain_fifo(|dhid| {
            if let Some(rc) = core.executor.remove_drain_hook(dhid) {
                deferred_anys.push(rc);
            }
        });
        stolen_derived_props.drain_fifo(|dpid| {
            if let Some(rc) = core.dispose_derived_prop(dpid) {
                deferred_anys.push(rc);
            }
        });
        stolen_fields.drain_fifo(|fid| {
            if let Some(rc) = core.dispose_field_entry(fid) {
                deferred_anys.push(rc);
            }
        });

        // Bump generation and recycle scope indices (never recycle ROOT index 0 into free_list).
        scopes_postorder.drain_fifo(|sid| {
            let node = &mut core.scopes.nodes[sid.index as usize];
            if node.generation == sid.generation {
                node.generation = next_gen(node.generation);
                node.state = ScopeState::Dead;
                node.parent = None;
                if sid.index != 0 {
                    core.scopes.free_list.push_back(sid.index);
                }
            }
        });
    }

    // Drop extracted user payloads strictly outside all runtime borrows (panic-isolated!).
    deferred_drops.drain_fifo(|dd| {
        let _ = catch_boundary_panic(move || dd.run());
    });
    deferred_anys.drain_fifo(|rc| {
        let _ = catch_boundary_panic(move || drop(rc));
    });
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
pub fn is_scope_alive(scope: ScopeId) -> bool {
    with_runtime(|rt| rt.core.borrow().scopes.is_alive(scope))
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

/// Provides a typed context value on the current scope (shadowing any ancestor context of type `T`).
#[inline]
pub fn provide_context<T: 'static>(value: T) {
    with_runtime(|rt| {
        let sid = rt.current_scope.get();
        rt.core.borrow_mut().scopes.provide_context(sid, value);
    });
}

/// Provides a typed context value on an explicit `scope`.
#[inline]
pub fn provide_context_in_scope<T: 'static>(scope: ScopeId, value: T) {
    with_runtime(|rt| {
        rt.core.borrow_mut().scopes.provide_context(scope, value);
    });
}

/// Looks up a `Clone` context of type `T` walking up from the current scope.
#[inline]
pub fn try_use_context<T: Clone + 'static>() -> Option<T> {
    with_runtime(|rt| {
        let sid = rt.current_scope.get();
        let rc = rt.core.borrow().scopes.find_context::<T>(sid)?;
        Some((*rc).clone())
    })
}

/// Borrows a context of type `T` from the nearest ancestor scope without requiring `T: Clone`.
#[inline]
pub fn with_context<T: 'static, R>(f: impl FnOnce(&T) -> R) -> Option<R> {
    let rc = with_runtime(|rt| {
        let sid = rt.current_scope.get();
        rt.core.borrow().scopes.find_context::<T>(sid)
    })?;
    Some(f(&rc))
}

/// Registers a cleanup closure to run LIFO when the current scope is disposed.
#[inline]
pub fn on_cleanup(f: impl FnOnce() + 'static) {
    with_runtime(|rt| {
        let sid = rt.current_scope.get();
        let mut core = rt.core.borrow_mut();
        if core.scopes.is_alive(sid) {
            core.scopes.nodes[sid.index as usize]
                .cleanups
                .push(Box::new(f));
        }
    });
}

/// Registers a type-erased node cleanup callback on the current scope, receiving `&mut dyn Any`
/// (e.g. `&mut Transaction` passed by `core/view`) and `node_scope_disposing: bool`.
#[inline]
pub fn on_node_cleanup(node_scope: ScopeId, f: impl FnOnce(&mut dyn Any, bool) + 'static) {
    with_runtime(|rt| {
        let sid = rt.current_scope.get();
        let mut core = rt.core.borrow_mut();
        if core.scopes.is_alive(sid) {
            core.scopes.nodes[sid.index as usize]
                .node_cleanups
                .push(NodeCleanupEntry {
                    node_scope,
                    func: Box::new(f),
                });
        }
    });
}

/// Disposes `scope` and all its descendants using 3-phase stack-local panic-isolated teardown.
#[inline]
pub fn dispose_scope(scope: ScopeId) {
    with_runtime(|rt| dispose_scope_inner(rt, scope, None));
}

/// Disposes `scope` and all its descendants, forwarding `payload` to registered `on_node_cleanup`
/// callbacks.
#[inline]
pub fn dispose_scope_with_payload(scope: ScopeId, payload: &mut dyn Any) {
    with_runtime(|rt| dispose_scope_inner(rt, scope, Some(payload)));
}

impl RuntimeCore {
    pub(crate) fn mark_scope_faulted(&mut self, scope: ScopeId) {
        if let Some(node) = self.scopes.nodes.get_mut(scope.index as usize)
            && node.generation == scope.generation
        {
            node.faulted = true;
        }
    }
}
