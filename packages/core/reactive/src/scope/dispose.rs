//! Stack-local 3-phase panic-isolated `dispose_scope` implementation (0 heap allocs in steady state).

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

use crate::boundary::catch_boundary_panic;
use crate::effect::EffectFn;
use crate::ids::{
    next_gen, CallbackId, DerivedPropId, DrainHookSlotId, EffectSlotId, FieldId, InlineVec,
    LocalId, MemoId, ScopeId, SlotId, StoredId, TriggerId,
};
use crate::local_slab::DeferredSlotDrop;
use crate::runtime::RuntimeInner;

use super::{NodeCleanupEntry, ScopeState};

/// Zero-allocation deferred-drop wrapper so Phase 3 drops `Rc<dyn Fn()>`, `EffectFn`, and
/// `Rc<dyn Any>` strictly outside runtime borrows without wrapping `Rc<dyn Fn()>` in another `Rc`.
pub(crate) enum DeferredDrop {
    Any(Rc<dyn Any>),
    Fn0(Rc<dyn Fn()>),
    FnMut0(Rc<RefCell<dyn FnMut()>>),
    Effect(EffectFn),
}

impl DeferredDrop {
    #[inline]
    fn drop_payload(self) {
        match self {
            Self::Any(rc) => drop(rc),
            Self::Fn0(rc) => drop(rc),
            Self::FnMut0(rc) => drop(rc),
            Self::Effect(eff) => drop(eff),
        }
    }
}

/// Stack-local 3-phase panic-isolated scope disposal (`dispose_scope_with_payload`).
///
/// Uses strictly stack-local [`InlineVec`] buffers (zero shared runtime scratch `RefCell`
/// borrows), so nested / re-entrant `dispose_scope` calls inside `on_cleanup` or `T::drop` are
/// 100% sound and perform **0 heap allocations** for small subtrees.
pub(crate) fn dispose_scope_inner(
    rt: &Rc<RuntimeInner>,
    target: ScopeId,
    mut node_payload: Option<&mut dyn Any>,
) {
    // Stack-local stolen resources (zero shared runtime scratch!).
    let mut scopes_postorder: InlineVec<ScopeId, 16> = InlineVec::new();
    let mut stolen_tasks: InlineVec<
        std::pin::Pin<Box<dyn std::future::Future<Output = ()> + 'static>>,
        8,
    > = InlineVec::new();
    let mut stolen_cleanups: InlineVec<Box<dyn FnOnce()>, 16> = InlineVec::new();
    let mut stolen_node_cleanups: InlineVec<NodeCleanupEntry, 16> = InlineVec::new();
    let mut stolen_flat: InlineVec<SlotId, 16> = InlineVec::new();
    let mut stolen_local: InlineVec<LocalId, 16> = InlineVec::new();
    let mut stolen_stored: InlineVec<StoredId, 16> = InlineVec::new();
    let mut stolen_triggers: InlineVec<TriggerId, 16> = InlineVec::new();
    let mut stolen_memos: InlineVec<MemoId, 16> = InlineVec::new();
    let mut stolen_effects: InlineVec<EffectSlotId, 16> = InlineVec::new();
    let mut stolen_callbacks: InlineVec<CallbackId, 8> = InlineVec::new();
    let mut stolen_drain_hooks: InlineVec<DrainHookSlotId, 4> = InlineVec::new();
    let mut stolen_derived_props: InlineVec<DerivedPropId, 8> = InlineVec::new();
    let mut stolen_fields: InlineVec<FieldId, 8> = InlineVec::new();
    let mut stolen_contexts: InlineVec<Rc<dyn Any>, 8> = InlineVec::new();
    let mut stolen_activity_hooks: InlineVec<Rc<RefCell<dyn FnMut()>>, 8> = InlineVec::new();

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
            core.scopes.records[sid.index as usize].state = ScopeState::Disposing;
            stack.push((sid, true));
            let child_count = core.scopes.records[sid.index as usize].children.len();
            for i in 0..child_count {
                let child = core.scopes.records[sid.index as usize].children[i];
                if core.scopes.is_alive(child) {
                    stack.push((child, false));
                }
            }
        }

        // Detach target from its parent's children list.
        if let Some(parent_id) = core.scopes.records[target.index as usize].parent
            && core.scopes.is_alive(parent_id)
        {
            core.scopes.records[parent_id.index as usize]
                .children
                .retain(|&c| c != target);
        }

        let mut scope_list: InlineVec<ScopeId, 16> = InlineVec::new();
        scopes_postorder.drain_fifo(|sid| scope_list.push(sid));

        // Walk post-order (children first, then parents) to steal tasks/handles.
        let mut post_copy: InlineVec<ScopeId, 16> = InlineVec::new();
        scope_list.drain_fifo(|sid| {
            post_copy.push(sid);
            let core = &mut *core;
            let node = &mut core.scopes.records[sid.index as usize];
            node.children.clear();
            for tid in node.owned_tasks.drain(..) {
                if let Some(fut) = core.executor.cancel_and_take_task(tid) {
                    stolen_tasks.push(fut);
                }
            }
            // Pop cleanups in LIFO order per scope so FIFO drain runs child cleanups LIFO
            // before parent cleanups LIFO.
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
            for hook in node.activate_hooks.drain(..) {
                stolen_activity_hooks.push(hook);
            }
            for hook in node.deactivate_hooks.drain(..) {
                stolen_activity_hooks.push(hook);
            }
            node.activity_signal = None;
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
    let mut deferred_objs: InlineVec<DeferredDrop, 16> = InlineVec::new();

    {
        let mut core = rt.core.borrow_mut();

        stolen_effects.drain_fifo(|eid| {
            if let Some(eff_fn) = core.dispose_effect_slot(eid) {
                deferred_objs.push(DeferredDrop::Effect(eff_fn));
            }
        });
        stolen_memos.drain_fifo(|mid| {
            if let Some(rc) = core.dispose_memo_slot(mid) {
                deferred_objs.push(DeferredDrop::Any(rc));
            }
        });
        let mut flat_to_free: InlineVec<SlotId, 16> = InlineVec::new();
        stolen_flat.drain_fifo(|sid| {
            core.dispose_flat_dep(sid);
            flat_to_free.push(sid);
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
                deferred_objs.push(DeferredDrop::Any(rc));
            }
        });
        stolen_drain_hooks.drain_fifo(|dhid| {
            if let Some(rc) = core.executor.remove_drain_hook(dhid) {
                deferred_objs.push(DeferredDrop::Fn0(rc));
            }
        });
        stolen_derived_props.drain_fifo(|dpid| {
            if let Some(rc) = core.dispose_derived_prop(dpid) {
                deferred_objs.push(DeferredDrop::Any(rc));
            }
        });
        stolen_fields.drain_fifo(|fid| {
            if let Some(rc) = core.dispose_field_entry(fid) {
                deferred_objs.push(DeferredDrop::Any(rc));
            }
        });

        // Bump generation and recycle scope indices (never recycle ROOT index 0 into free_list).
        scopes_postorder.drain_fifo(|sid| {
            let node = &mut core.scopes.records[sid.index as usize];
            if node.generation == sid.generation {
                node.generation = next_gen(node.generation);
                node.state = ScopeState::Dead;
                node.self_suspended = false;
                node.suspended_depth = 0;
                node.parent = None;
                node.faulted = false;
                node.has_error_boundary = false;
                node.recycle();
                if sid.index != 0 {
                    core.scopes.free_list.push_back(sid.index);
                }
            }
        });

        let mut deferred_flat = if !core.pending_free_flat.is_empty() {
            core::mem::take(&mut core.pending_free_flat)
        } else {
            Vec::new()
        };

        drop(core);

        if !flat_to_free.is_empty() || !deferred_flat.is_empty() {
            if let Ok(mut slab) = rt.state_slab.try_borrow_mut() {
                for sid in deferred_flat.drain(..) {
                    let _ = slab.free_slot(sid);
                }
                flat_to_free.drain_fifo(|sid| {
                    let _ = slab.free_slot(sid);
                });
            } else {
                // `state_slab` is borrowed re-entrantly (e.g. inside `Signal::with_view` or a
                // custom `FlatState` impl); defer freeing to the next disposal or runtime drop.
                let mut core = rt.core.borrow_mut();
                core.pending_free_flat.append(&mut deferred_flat);
                flat_to_free.drain_fifo(|sid| core.pending_free_flat.push(sid));
            }
        }
    }

    // Drop extracted user payloads strictly outside all runtime borrows (panic-isolated!).
    stolen_activity_hooks.drain_fifo(|hook| {
        let _ = catch_boundary_panic(move || drop(DeferredDrop::FnMut0(hook)));
    });
    deferred_drops.drain_fifo(|dd| {
        let _ = catch_boundary_panic(move || dd.run());
    });
    deferred_objs.drain_fifo(|obj| {
        let _ = catch_boundary_panic(move || obj.drop_payload());
    });
}
