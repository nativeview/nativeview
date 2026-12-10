//! Zero-allocation scope-owned post-dispatch batch flush hooks.
//!
//! Controllers register a hook once at mount via [`on_dispatch_batch_end`] (or
//! [`super::EventRegistry::add_post_dispatch_hook`]), and during event dispatch listeners mark it
//! pending via [`super::EventCx::mark_post_dispatch`] with zero heap allocations. After
//! [`super::EventRegistry::dispatch_batch`] finishes all events in a batch and before
//! [`crate::ReactiveSurface::dispatch_events`] returns, every pending hook runs once in
//! registration order.

use std::rc::Rc;

use nativeview_reactive::{current_scope_id, on_node_cleanup_in_scope, ScopeId};
use nativeview_store::NodeId;
use smallvec::SmallVec;

use crate::context::{with_mount_cx, MountCx};
use crate::modifier::Modifier;

/// The hooks a batch armed, with the scope each runs in.
pub(crate) type PendingHooks = SmallVec<[(ScopeId, Rc<dyn Fn()>); 4]>;

/// Opaque handle uniquely identifying one registered post-dispatch batch flush hook.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PostDispatchHookId(u64);

struct PostDispatchHook {
    id: PostDispatchHookId,
    scope: ScopeId,
    pending: bool,
    handler: Rc<dyn Fn()>,
}

/// Reusable zero-alloc queue of scope-owned post-dispatch batch flush hooks.
#[derive(Default)]
pub(crate) struct PostDispatchQueue {
    hooks: SmallVec<[PostDispatchHook; 4]>,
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
