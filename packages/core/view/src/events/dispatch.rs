//! Zero-alloc stack-bubbling event dispatch, global key fallback, close-request / unconsumed-key
//! tracking, and re-entrant [`nativeview_abi::EventBatchBuf`] draining.

use std::rc::Rc;

use nativeview_abi::{
    DragDropEvent, EventBatchBuf, InteractionEvent, LayoutEvent, NV_TABLE_CUSTOM,
    NV_TABLE_DRAG_DROP, NV_TABLE_GESTURE, NV_TABLE_INTERACTION, NV_TABLE_LAYOUT, NV_TABLE_SCROLL,
    ScrollEvent,
};
use nativeview_engine::{LayoutRect, is_subtree_disabled};
use nativeview_reactive::{
    ScopeId, catch_boundary_panic, in_scope, is_scope_alive, is_scope_faulted, throw_error,
};
use nativeview_store::{MAX_TREE_DEPTH, NodeId, NodeStore, ValidatedEvent, ValidatedEvents};
use smallvec::SmallVec;

use crate::context::NodeRectRegistry;

use super::{EventCx, EventListener, EventRegistry};

const MAX_REENTRANT_ROUNDS: usize = 16;

/// Stack RAII guard restoring `dispatching = false` and `drain_buf` capacity even on unwind.
struct DispatchGuard<'a> {
    registry: &'a mut EventRegistry,
    active_drain: Option<EventBatchBuf>,
}

impl Drop for DispatchGuard<'_> {
    fn drop(&mut self) {
        if let Some(mut buf) = self.active_drain.take() {
            buf.clear();
            self.registry.drain_buf = buf;
        } else {
            self.registry.drain_buf.clear();
        }
        self.registry.reentrant_buf.clear();
        self.registry.post_dispatch.clear_pending();
        self.registry.dispatching = false;
    }
}

#[inline]
fn event_bubbles(ev: ValidatedEvent<'_>) -> bool {
    match ev.table() {
        NV_TABLE_INTERACTION => match ev.interaction() {
            Some(
                InteractionEvent::PointerEnter
                | InteractionEvent::PointerLeave
                | InteractionEvent::Focus
                | InteractionEvent::Blur,
            ) => false,
            _ => ev.bubbles(),
        },
        // A recognized gesture belongs to its node's own recognizer slot.
        NV_TABLE_SCROLL | NV_TABLE_LAYOUT | NV_TABLE_GESTURE => false,
        NV_TABLE_DRAG_DROP => match ev.drag_drop() {
            Some(DragDropEvent::DragEnter | DragDropEvent::DragLeave) => false,
            _ => ev.bubbles(),
        },
        _ => ev.bubbles(),
    }
}

#[cfg(feature = "origins")]
fn inert_component_preview_wrapper(store: &NodeStore, mut id: NodeId) -> Option<NodeId> {
    for _ in 0..MAX_TREE_DEPTH {
        if !store.is_live(id) {
            return None;
        }
        if store
            .try_row::<nativeview_tables::tables::DebugId>(id)
            .is_some_and(|d| d.test_id() == crate::origins::component_page::INERT_PREVIEW_TEST_ID)
        {
            return Some(id);
        }
        match store.parent(id) {
            Some(p) if p != id => id = p,
            _ => return None,
        }
    }
    None
}

impl EventRegistry {
    /// Dispatches a validated event batch against `store` with **0 heap allocations** on steady
    /// state bubbling and automatic re-entrant buffering via `EventBatchBuf`.
    pub(crate) fn dispatch_batch(
        &mut self,
        store: &NodeStore,
        node_rects: &mut NodeRectRegistry,
        events: ValidatedEvents<'_>,
        #[cfg(any(test, feature = "probe"))] probe: &mut crate::context::RenderProbe,
    ) -> bool {
        if self.dispatching {
            self.reentrant_buf.extend_from_validated(events);
            return false;
        }

        self.dispatching = true;
        self.close_request = false;
        self.default_prevented = false;
        self.key_outcome = nativeview_abi::KeyOutcome::Consumed;

        let mut guard = DispatchGuard {
            registry: self,
            active_drain: None,
        };

        let mut handled = guard.registry.dispatch_slice(
            store,
            node_rects,
            events,
            #[cfg(any(test, feature = "probe"))]
            probe,
        );

        let mut rounds = 0usize;
        while !guard.registry.reentrant_buf.is_empty() && rounds < MAX_REENTRANT_ROUNDS {
            rounds += 1;
            guard.registry.drain_buf.clear();
            core::mem::swap(
                &mut guard.registry.reentrant_buf,
                &mut guard.registry.drain_buf,
            );
            // Move `drain_buf` into the stack guard so listeners can still append into
            // `reentrant_buf` with 0 allocations and capacity is restored on unwind.
            guard.active_drain = Some(core::mem::take(&mut guard.registry.drain_buf));
            if let Some(ref drain) = guard.active_drain {
                handled |= guard.registry.dispatch_slice(
                    store,
                    node_rects,
                    drain.as_validated(),
                    #[cfg(any(test, feature = "probe"))]
                    probe,
                );
            }
            if let Some(mut buf) = guard.active_drain.take() {
                buf.clear();
                guard.registry.drain_buf = buf;
            }
        }
        if !guard.registry.reentrant_buf.is_empty() {
            guard.registry.reentrant_overflow_count =
                guard.registry.reentrant_overflow_count.saturating_add(1);
            debug_assert!(
                false,
                "EventRegistry exceeded MAX_REENTRANT_ROUNDS ({MAX_REENTRANT_ROUNDS}); dropping remaining re-entrant events"
            );
        }
        guard.registry.post_dispatch.mark_claims(&guard.registry.capture_requests);
        if guard.registry.post_dispatch.has_pending() {
            handled |= guard.registry.flush_post_dispatch();
        }
        handled
    }

    fn flush_post_dispatch(&mut self) -> bool {
        let pending = self.post_dispatch.take_pending();
        let mut ran_any = false;
        for (scope, handler) in pending {
            if !is_scope_alive(scope) || is_scope_faulted(scope) {
                continue;
            }
            ran_any = true;
            let outcome = catch_boundary_panic(|| {
                in_scope(scope, || {
                    handler();
                });
            });
            if let Err(captured) = outcome {
                in_scope(scope, || {
                    throw_error(captured);
                });
            }
        }
        ran_any
    }

    fn dispatch_slice(
        &mut self,
        store: &NodeStore,
        node_rects: &mut NodeRectRegistry,
        events: ValidatedEvents<'_>,
        #[cfg(any(test, feature = "probe"))] probe: &mut crate::context::RenderProbe,
    ) -> bool {
        let mut any_handled = false;

        for ev in events.iter() {
            #[cfg(any(test, feature = "probe"))]
            {
                probe.events_dispatched += 1;
            }
            let target = ev.node();

            // Update `use_node_rect` observers on `LayoutEvent::Layout` for connected nodes only.
            if ev.table() == NV_TABLE_LAYOUT
                && ev.layout_event() == Some(LayoutEvent::Layout)
                && store.is_live(target)
                && store.is_connected(target)
            {
                let rect = LayoutRect {
                    x: ev.x(),
                    y: ev.y(),
                    width: ev.width(),
                    height: ev.height(),
                };
                if node_rects.update_rect(target, rect) {
                    any_handled = true;
                }
            }
            if ev.table() == NV_TABLE_SCROLL
                && ev.scroll_event() == Some(ScrollEvent::Scroll)
                && store.is_live(target)
                && store.is_connected(target)
            {
                node_rects.record_scroll_offset(target, ev.x(), ev.y());
            }

            let bubbles = event_bubbles(ev);
            let is_key_down = ev.table() == NV_TABLE_INTERACTION
                && ev.interaction() == Some(InteractionEvent::KeyDown);
            let is_global_key_fallback = is_key_down
                || (ev.table() == NV_TABLE_INTERACTION
                    && ev.interaction() == Some(InteractionEvent::KeyUp))
                || (ev.table() == NV_TABLE_CUSTOM
                    && ev.is_custom()
                    && ev.custom_name() == "window_blur");
            let is_close_key = is_key_down && ev.is_close_request_key_down();

            // Suppress ALL user/input/keyboard/focus/change/submit/scroll/drag/gesture/custom
            // events targeting nodes inside an inert Component Page preview cell (preserving only
            // layout measurement events, and letting Escape/Tab bypass preview nodes to reach the
            // enclosing Component Page overlay root).
            #[cfg(feature = "origins")]
            let inert_wrapper = if ev.table() != NV_TABLE_LAYOUT && !target.is_null() {
                inert_component_preview_wrapper(store, target)
            } else {
                None
            };
            #[cfg(feature = "origins")]
            if inert_wrapper.is_some() && !(is_key_down && matches!(ev.key(), "Escape" | "Tab")) {
                continue;
            }

            if ev.table() == NV_TABLE_INTERACTION {
                self.pointer_captures.observe(store, &ev);
            }
            #[cfg(feature = "origins")]
            let skip_interceptors = inert_wrapper.is_some();
            #[cfg(not(feature = "origins"))]
            let skip_interceptors = false;
            if !skip_interceptors && !self.interceptors.is_empty() && self.interceptors.matches(&ev)
            {
                let mut icx = super::ViewInputCtx::new(
                    store,
                    &mut self.capture_requests,
                    &mut self.pointer_captures,
                );
                let d = self
                    .interceptors
                    .run(&ev, |hook| hook.intercept(&ev, &mut icx));
                any_handled |= icx.changed();
                if d.is_consumed() {
                    any_handled = true;
                    if d.prevents_default() {
                        self.default_prevented = true;
                    }
                    if ev.table() == NV_TABLE_INTERACTION {
                        self.pointer_captures.observe_end(&ev);
                    }
                    if ev.interaction() == Some(InteractionEvent::KeyDown) {
                        self.key_outcome = if d.prevents_default() {
                            nativeview_abi::KeyOutcome::DefaultPrevented
                        } else {
                            nativeview_abi::KeyOutcome::Consumed
                        };
                    }
                    continue;
                }
            }

            // Suppress `ScrollEvent::Snap` callbacks on disabled nodes/subtrees (matching
            // `dispatch_haptic_event` and native hosts).
            if ev.table() == NV_TABLE_SCROLL
                && ev.scroll_event() == Some(ScrollEvent::Snap)
                && !target.is_null()
                && is_subtree_disabled(store, target)
            {
                continue;
            }

            // Snapshot ancestor chain strictly on stack (0 heap allocations!).
            // For `InteractionEvent::Paste`, stop bubbling at any open `OverlayLayer::Modal`
            // boundary so pasting inside a modal never leaks to background ancestors behind it.
            let is_paste = ev.table() == NV_TABLE_INTERACTION
                && ev.interaction() == Some(InteractionEvent::Paste);
            let mut chain = [NodeId::NULL; MAX_TREE_DEPTH];
            let mut chain_len = 0usize;
            if !target.is_null() && store.is_live(target) && store.is_connected(target) {
                chain[0] = target;
                chain_len = 1;
                let stop_at_target = is_paste
                    && nativeview_engine::semantics::is_open_modal(
                        store,
                        &nativeview_engine::semantics::StaticSemanticOracle,
                        target,
                    );
                if bubbles && !stop_at_target {
                    let mut cur = store.parent(target);
                    while let Some(p) = cur {
                        if chain_len >= MAX_TREE_DEPTH || !store.is_live(p) {
                            break;
                        }
                        chain[chain_len] = p;
                        chain_len += 1;
                        if is_paste
                            && nativeview_engine::semantics::is_open_modal(
                                store,
                                &nativeview_engine::semantics::StaticSemanticOracle,
                                p,
                            )
                        {
                            break;
                        }
                        let next = store.parent(p);
                        if next == Some(p) {
                            break;
                        }
                        cur = next;
                    }
                }
            }

            let mut invoked = false;
            let mut propagation_stopped = false;
            let mut default_prevented = false;

            #[cfg(feature = "origins")]
            let mut passed_inert = inert_wrapper.is_none();
            let keeper = self.pointer_captures.keeper(&ev);

            for &nid in &chain[..chain_len] {
                #[cfg(feature = "origins")]
                if !passed_inert {
                    if Some(nid) == inert_wrapper {
                        passed_inert = true;
                    }
                    continue;
                }
                if Some(nid) == keeper || !store.is_live(nid) || !store.is_connected(nid) {
                    continue;
                }
                let matched = self.snapshot_node_listeners(nid, ev);
                if matched.is_empty() {
                    continue;
                }
                let (ran_any, stopped, prevented) =
                    self.invoke_matched(store, target, nid, ev, &matched, default_prevented);
                if ran_any {
                    invoked = true;
                    propagation_stopped |= stopped;
                    default_prevented |= prevented;
                    if propagation_stopped {
                        break;
                    }
                }
            }

            // Fallback to connected `global_key_targets` for unhandled `KeyDown`/`KeyUp` and
            // surface-level `"window_blur"` (an ancestor listener that inspected the key without
            // calling `prevent_default()` or `stop_propagation()` must not block global shortcuts,
            // held-modifier release, or `SystemBackBridge`).
            if is_global_key_fallback
                && !default_prevented
                && !propagation_stopped
                && !self.global_key_targets.is_empty()
            {
                // Prioritize open `OverlayLayer::Modal` global targets in LIFO order first so a
                // topmost modal (such as the Component Page overlay) receives Escape before
                // earlier app-level global shortcut listeners, while preserving FIFO (oldest-first)
                // dispatch order for all non-modal global listeners.
                let mut globals: SmallVec<[NodeId; 8]> = SmallVec::new();
                for &gid in self.global_key_targets.iter().rev() {
                    if store.is_live(gid)
                        && store.is_connected(gid)
                        && !chain[..chain_len].contains(&gid)
                        && nativeview_engine::semantics::is_open_modal(
                            store,
                            &nativeview_engine::semantics::StaticSemanticOracle,
                            gid,
                        )
                    {
                        globals.push(gid);
                    }
                }
                for &gid in &self.global_key_targets {
                    if store.is_live(gid)
                        && store.is_connected(gid)
                        && !chain[..chain_len].contains(&gid)
                        && !nativeview_engine::semantics::is_open_modal(
                            store,
                            &nativeview_engine::semantics::StaticSemanticOracle,
                            gid,
                        )
                    {
                        globals.push(gid);
                    }
                }
                for gid in globals {
                    if !store.is_live(gid) || !store.is_connected(gid) {
                        continue;
                    }
                    let matched = self.snapshot_node_listeners(gid, ev);
                    if matched.is_empty() {
                        continue;
                    }
                    let (ran_any, stopped, prevented) =
                        self.invoke_matched(store, target, gid, ev, &matched, default_prevented);
                    if ran_any {
                        invoked = true;
                        propagation_stopped |= stopped;
                        default_prevented |= prevented;
                        if propagation_stopped || default_prevented {
                            break;
                        }
                    }
                }
            }

            if invoked {
                any_handled = true;
                if default_prevented {
                    self.default_prevented = true;
                }
            }
            if ev.table() == NV_TABLE_INTERACTION {
                self.pointer_captures.observe_end(&ev);
            }
            if is_key_down {
                // `prevent_default()` both consumes the key and suppresses the platform default;
                // `stop_propagation()` alone consumes it and keeps the default (W3C `keydown`).
                self.key_outcome = match (
                    invoked && default_prevented,
                    invoked && bubbles && propagation_stopped,
                ) {
                    (true, _) => nativeview_abi::KeyOutcome::DefaultPrevented,
                    (false, true) => nativeview_abi::KeyOutcome::Consumed,
                    (false, false) => nativeview_abi::KeyOutcome::Unconsumed,
                };
                self.close_request |= is_close_key && self.key_outcome.is_unconsumed();
            }
        }

        any_handled
    }

    /// Snapshots matching listeners on `node` into a stack `SmallVec` (0 heap allocations for
    /// `<= 4` listeners per node) so all `EventRegistry` borrows end before invoking user code.
    fn snapshot_node_listeners(
        &self,
        node: NodeId,
        ev: ValidatedEvent<'_>,
    ) -> SmallVec<[(ScopeId, EventListener); 4]> {
        let mut out = SmallVec::new();
        let Some(nl) = self.nodes.get(node) else {
            return out;
        };
        if ev.table() == NV_TABLE_CUSTOM && ev.is_custom() {
            let name = ev.custom_name();
            for bucket in &nl.custom {
                if bucket.name.as_ref() == name {
                    for reg in &bucket.listeners {
                        out.push((reg.scope, Rc::clone(&reg.handler)));
                    }
                }
            }
        } else {
            let table = ev.table();
            let event_id = ev.event();
            for bucket in &nl.buckets {
                if bucket.table == table && bucket.event == event_id {
                    for reg in &bucket.listeners {
                        out.push((reg.scope, Rc::clone(&reg.handler)));
                    }
                }
            }
        }
        out
    }

    fn invoke_matched(
        &mut self,
        store: &NodeStore,
        target: NodeId,
        current_target: NodeId,
        ev: ValidatedEvent<'_>,
        matched: &[(ScopeId, EventListener)],
        already_default_prevented: bool,
    ) -> (bool, bool, bool) {
        let mut cx = EventCx::new(ev, target, current_target, store, self);
        if already_default_prevented {
            cx.prevent_default();
        }
        let mut ran_any = false;
        for (scope, handler) in matched {
            if !is_scope_alive(*scope) || is_scope_faulted(*scope) {
                continue;
            }
            ran_any = true;
            cx.set_current_target(current_target);
            let outcome = catch_boundary_panic(|| {
                in_scope(*scope, || {
                    handler(&mut cx);
                });
            });
            if let Err(captured) = outcome {
                in_scope(*scope, || {
                    throw_error(captured);
                });
            }
        }
        (
            ran_any,
            cx.is_propagation_stopped(),
            cx.is_default_prevented(),
        )
    }

    /// Takes and clears whether any listener or interceptor called `prevent_default()` during the
    /// last `dispatch_events` call.
    #[inline]
    pub fn take_default_prevented(&mut self) -> bool {
        core::mem::take(&mut self.default_prevented)
    }
}
