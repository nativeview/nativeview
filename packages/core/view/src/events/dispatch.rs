//! Zero-alloc stack-bubbling event dispatch, global key fallback, close-request / unconsumed-key
//! tracking, and re-entrant [`nativeview_abi::EventBatchBuf`] draining.

use std::rc::Rc;

use nativeview_abi::{
    DragDropEvent, InteractionEvent, LayoutEvent, NV_TABLE_CUSTOM, NV_TABLE_DRAG_DROP,
    NV_TABLE_INTERACTION, NV_TABLE_LAYOUT, NV_TABLE_SCROLL,
};
use nativeview_engine::LayoutRect;
use nativeview_reactive::{
    catch_boundary_panic, in_scope, is_scope_alive, is_scope_faulted, throw_error, ScopeId,
};
use nativeview_store::{NodeId, NodeStore, ValidatedEvent, ValidatedEvents, MAX_TREE_DEPTH};
use smallvec::SmallVec;

use crate::context::NodeRectRegistry;

use super::{EventCx, EventListener, EventRegistry};

const MAX_REENTRANT_ROUNDS: usize = 16;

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
        NV_TABLE_SCROLL | NV_TABLE_LAYOUT => false,
        NV_TABLE_DRAG_DROP => match ev.drag_drop() {
            Some(DragDropEvent::DragEnter | DragDropEvent::DragLeave) => false,
            _ => ev.bubbles(),
        },
        _ => ev.bubbles(),
    }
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
        self.unconsumed_key = false;

        let mut handled = self.dispatch_slice(
            store,
            node_rects,
            events,
            #[cfg(any(test, feature = "probe"))]
            probe,
        );

        let mut rounds = 0usize;
        while !self.reentrant_buf.is_empty() && rounds < MAX_REENTRANT_ROUNDS {
            rounds += 1;
            self.drain_buf.clear();
            core::mem::swap(&mut self.reentrant_buf, &mut self.drain_buf);
            // Borrow `drain_buf` temporarily by taking it out of `self` so listeners can still
            // append into `self.reentrant_buf` cleanly with 0 allocations!
            let drain = core::mem::take(&mut self.drain_buf);
            handled |= self.dispatch_slice(
                store,
                node_rects,
                drain.as_validated(),
                #[cfg(any(test, feature = "probe"))]
                probe,
            );
            self.drain_buf = drain;
            self.drain_buf.clear();
        }
        self.reentrant_buf.clear();
        self.dispatching = false;
        handled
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

            // Update `use_node_rect` observers on `LayoutEvent::Layout`.
            if ev.table() == NV_TABLE_LAYOUT
                && ev.layout_event() == Some(LayoutEvent::Layout)
                && store.is_live(target)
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

            let bubbles = event_bubbles(ev);
            let is_key_down = ev.table() == NV_TABLE_INTERACTION
                && ev.interaction() == Some(InteractionEvent::KeyDown);
            let is_close_key = is_key_down && ev.is_close_request_key_down();

            // Snapshot ancestor chain strictly on stack (0 heap allocations!).
            let mut chain = [NodeId::NULL; MAX_TREE_DEPTH];
            let mut chain_len = 0usize;
            if !target.is_null() && store.is_live(target) && store.is_connected(target) {
                chain[0] = target;
                chain_len = 1;
                if bubbles {
                    let mut cur = store.parent(target);
                    while let Some(p) = cur {
                        if chain_len >= MAX_TREE_DEPTH || !store.is_live(p) {
                            break;
                        }
                        chain[chain_len] = p;
                        chain_len += 1;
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

            for &nid in &chain[..chain_len] {
                if !store.is_live(nid) || !store.is_connected(nid) {
                    continue;
                }
                let matched = self.snapshot_node_listeners(nid, ev);
                if matched.is_empty() {
                    continue;
                }
                invoked = true;
                let (stopped, prevented) = self.invoke_matched(target, nid, ev, &matched);
                propagation_stopped |= stopped;
                default_prevented |= prevented;
                if propagation_stopped {
                    break;
                }
            }

            // Fallback to connected `global_key_targets` for unhandled `KeyDown`.
            if is_key_down && !invoked && !self.global_key_targets.is_empty() {
                let mut globals: SmallVec<[NodeId; 8]> = SmallVec::new();
                for &gid in &self.global_key_targets {
                    if store.is_live(gid) && store.is_connected(gid) {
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
                    invoked = true;
                    let (stopped, prevented) = self.invoke_matched(target, gid, ev, &matched);
                    propagation_stopped |= stopped;
                    default_prevented |= prevented;
                    if propagation_stopped {
                        break;
                    }
                }
            }

            if invoked {
                any_handled = true;
            }
            if is_key_down {
                let consumed = invoked && ((bubbles && propagation_stopped) || default_prevented);
                self.unconsumed_key = !consumed;
                self.close_request |= is_close_key && !consumed;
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
        target: NodeId,
        current_target: NodeId,
        ev: ValidatedEvent<'_>,
        matched: &[(ScopeId, EventListener)],
    ) -> (bool, bool) {
        let mut cx = EventCx::new(
            ev,
            target,
            current_target,
            &mut self.drag_scratch,
            &mut self.reentrant_buf,
        );
        for (scope, handler) in matched {
            if !is_scope_alive(*scope) || is_scope_faulted(*scope) {
                continue;
            }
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
        (cx.is_propagation_stopped(), cx.is_default_prevented())
    }
}
