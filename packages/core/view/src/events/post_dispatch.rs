//! Zero-allocation scope-owned post-dispatch batch flush hooks.
//!
//! Controllers register a hook once at mount via [`on_dispatch_batch_end`] (or
//! [`super::EventRegistry::add_post_dispatch_hook`]), and during event dispatch listeners mark it
//! pending via [`super::EventCx::mark_post_dispatch`] with zero heap allocations. After
//! [`super::EventRegistry::dispatch_batch`] finishes all events in a batch and before
//! [`crate::ReactiveSurface::dispatch_events`] returns, every pending hook runs once in
//! registration order.

use std::rc::Rc;

use nativeview_engine::tracker::{PointerCaptureRequests, PointerKey};
use nativeview_reactive::{
    ScopeId, catch_boundary_panic, current_scope_id, in_scope, is_scope_alive, is_scope_faulted,
    on_node_cleanup_in_scope, throw_error,
};
use nativeview_store::{NodeId, Transaction};
use smallvec::SmallVec;

use crate::context::{MountCx, with_mount_cx};
use crate::modifier::Modifier;

/// The hooks a batch armed, with the scope each runs in.
pub(crate) type PendingHooks = SmallVec<[(ScopeId, Rc<dyn Fn()>); 4]>;

/// Opaque handle uniquely identifying one registered post-dispatch batch flush hook.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PostDispatchHookId(u64);

/// Opaque handle uniquely identifying one registered post-reconcile hook.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ReconcileHookId(u64);

struct PostDispatchHook {
    id: PostDispatchHookId,
    scope: ScopeId,
    pending: bool,
    watch: Option<(PointerKey, NodeId)>,
    handler: Rc<dyn Fn()>,
}

type ReconcileHandler = Rc<dyn Fn(&mut Transaction<'_>, NodeId)>;
type LiveReconcileHooks = SmallVec<[(ScopeId, NodeId, ReconcileHandler); 4]>;

struct ReconcileHook {
    id: ReconcileHookId,
    scope: ScopeId,
    node: NodeId,
    handler: ReconcileHandler,
}

/// Reusable zero-alloc queue of scope-owned post-dispatch batch flush and post-reconcile hooks.
#[derive(Default)]
pub(crate) struct PostDispatchQueue {
    hooks: SmallVec<[PostDispatchHook; 4]>,
    reconcile_hooks: SmallVec<[ReconcileHook; 2]>,
    has_pending: bool,
    next_id: u64,
}

impl PostDispatchQueue {
    pub(crate) fn add(&mut self, scope: ScopeId, handler: Rc<dyn Fn()>) -> PostDispatchHookId {
        self.next_id = self.next_id.wrapping_add(1).max(1);
        let id = PostDispatchHookId(self.next_id);
        self.hooks.push(PostDispatchHook {
            id,
            scope,
            pending: false,
            watch: None,
            handler,
        });
        id
    }

    pub(crate) fn remove(&mut self, id: PostDispatchHookId) -> bool {
        let Some(pos) = self.hooks.iter().position(|h| h.id == id) else {
            return false;
        };
        let removed_pending = self.hooks[pos].pending;
        self.hooks.remove(pos);
        if removed_pending {
            self.has_pending = self.hooks.iter().any(|h| h.pending);
        }
        true
    }

    #[inline]
    pub(crate) fn mark(&mut self, id: PostDispatchHookId) -> bool {
        for h in &mut self.hooks {
            if h.id == id {
                h.pending = true;
                self.has_pending = true;
                return true;
            }
        }
        false
    }

    pub(super) fn watch_claim(&mut self, id: PostDispatchHookId, key: PointerKey, node: NodeId) {
        if let Some(hook) = self.hooks.iter_mut().find(|h| h.id == id) {
            hook.watch = Some((key, node));
        }
    }

    /// Only the last request per pointer survives the batch. A release withdraws the claim.
    pub(super) fn mark_claims(&mut self, requests: &PointerCaptureRequests) {
        if requests.is_empty() {
            return;
        }
        for hook in &mut self.hooks {
            if let Some((key, node)) = hook.watch
                && let Some(request) = requests.get(key).filter(|r| r.capture)
            {
                hook.watch = None;
                if request.node != node {
                    hook.pending = true;
                    self.has_pending = true;
                }
            }
        }
    }

    #[inline]
    pub(crate) fn has_pending(&self) -> bool {
        self.has_pending
    }

    pub(crate) fn clear_pending(&mut self) {
        if !self.has_pending {
            return;
        }
        self.has_pending = false;
        for h in &mut self.hooks {
            h.pending = false;
        }
    }

    pub(crate) fn take_pending(&mut self) -> PendingHooks {
        self.has_pending = false;
        let mut out = SmallVec::new();
        let mut i = 0;
        while i < self.hooks.len() {
            if !nativeview_reactive::is_scope_alive(self.hooks[i].scope) {
                self.hooks.remove(i);
                continue;
            }
            if self.hooks[i].pending {
                self.hooks[i].pending = false;
                out.push((self.hooks[i].scope, Rc::clone(&self.hooks[i].handler)));
            }
            i += 1;
        }
        out
    }

    pub(crate) fn add_reconcile_hook(
        &mut self,
        scope: ScopeId,
        node: NodeId,
        handler: ReconcileHandler,
    ) -> ReconcileHookId {
        self.next_id = self.next_id.wrapping_add(1).max(1);
        let id = ReconcileHookId(self.next_id);
        self.reconcile_hooks.push(ReconcileHook {
            id,
            scope,
            node,
            handler,
        });
        id
    }

    pub(crate) fn remove_reconcile_hook(&mut self, id: ReconcileHookId) -> bool {
        let Some(pos) = self.reconcile_hooks.iter().position(|h| h.id == id) else {
            return false;
        };
        self.reconcile_hooks.remove(pos);
        true
    }

    /// Runs all live post-reconcile hooks on connected nodes before transaction commit.
    pub(crate) fn run_reconcile_hooks(&mut self, tx: &mut Transaction<'_>) -> bool {
        if self.reconcile_hooks.is_empty() {
            return false;
        }
        let mut live: LiveReconcileHooks = SmallVec::new();
        let mut i = 0;
        while i < self.reconcile_hooks.len() {
            if !is_scope_alive(self.reconcile_hooks[i].scope) {
                self.reconcile_hooks.remove(i);
                continue;
            }
            live.push((
                self.reconcile_hooks[i].scope,
                self.reconcile_hooks[i].node,
                Rc::clone(&self.reconcile_hooks[i].handler),
            ));
            i += 1;
        }
        let mut ran = false;
        for (scope, node, handler) in live {
            if !is_scope_alive(scope) || is_scope_faulted(scope) || !tx.store().is_connected(node) {
                continue;
            }
            ran = true;
            let outcome = in_scope(scope, || {
                catch_boundary_panic(|| {
                    (handler)(tx, node);
                })
            });
            if let Err(captured) = outcome {
                in_scope(scope, || {
                    throw_error(captured);
                });
            }
        }
        ran
    }
}

/// [`Modifier`] registering a scope-owned post-reconcile store observer on a mounted node.
pub struct ReconcileEndModifier {
    handler: ReconcileHandler,
}

/// Creates a [`ReconcileEndModifier`] invoking `handler(&mut tx, node)` at the end of every
/// [`crate::ReactiveSurface::reconcile`] pass while `node` stays connected (zero idle wakeups).
pub fn on_reconcile_end(
    handler: impl Fn(&mut Transaction<'_>, NodeId) + 'static,
) -> ReconcileEndModifier {
    ReconcileEndModifier {
        handler: Rc::new(handler),
    }
}

impl Modifier for ReconcileEndModifier {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let cur_scope = current_scope_id();
        let node_scope = cx.node_scope(node).unwrap_or(cur_scope);
        let id = cx
            .events
            .post_dispatch
            .add_reconcile_hook(cur_scope, node, self.handler);
        on_node_cleanup_in_scope(cur_scope, node_scope, move |payload, _| {
            let _ = with_mount_cx(payload, |cx| {
                cx.events.post_dispatch.remove_reconcile_hook(id);
            });
        });
    }
}

impl super::EventCx<'_, nativeview_abi::ValidatedEvent<'_>> {
    /// Arms a batch-end hook for another node's next explicit claim on this pointer. This
    /// includes a claim that keeps the same target and stops the event from bubbling.
    pub fn watch_pointer_claim(&mut self, hook: PostDispatchHookId) {
        if let Some(key) = self.pointer_key() {
            self.post_dispatch.watch_claim(hook, key, self.current_target());
        }
    }
}

/// [`Modifier`] registering a scope-owned zero-alloc post-dispatch batch flush hook on mount and
/// removing it automatically on scope cleanup.
pub struct PostDispatchModifier {
    bind: Box<dyn Fn(Option<PostDispatchHookId>)>,
    handler: Rc<dyn Fn()>,
}

/// Creates a [`PostDispatchModifier`] that binds `Some(hook_id)` on mount, invokes `handler` once
/// at the end of any event batch where [`super::EventCx::mark_post_dispatch`] was called with
/// `hook_id`, and unbinds (`None`) + unregisters on scope disposal.
pub fn on_dispatch_batch_end(
    bind: impl Fn(Option<PostDispatchHookId>) + 'static,
    handler: impl Fn() + 'static,
) -> PostDispatchModifier {
    PostDispatchModifier {
        bind: Box::new(bind),
        handler: Rc::new(handler),
    }
}

impl Modifier for PostDispatchModifier {
    fn apply(self, cx: &mut MountCx<'_>, node: NodeId) {
        let cur_scope = current_scope_id();
        let node_scope = cx.node_scope(node).unwrap_or(cur_scope);
        let id = cx.events.add_post_dispatch_hook(cur_scope, self.handler);
        let bind = self.bind;
        bind(Some(id));
        on_node_cleanup_in_scope(cur_scope, node_scope, move |payload, _| {
            bind(None);
            let _ = with_mount_cx(payload, |cx| {
                cx.events.remove_post_dispatch_hook(id);
            });
        });
    }
}
