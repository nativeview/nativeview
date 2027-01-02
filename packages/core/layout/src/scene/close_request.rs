//! Close-request routing ([INV:close-request-single-path]): an `Escape` / `GoBack` key down that
//! no listener consumed closes the topmost open overlay that owns close requests.
//!
//! Walking the [`crate::TopLayerIndex::hoisted`] roots front-to-back (reverse paint order, the
//! published `NvOverlayItem` order) with their resolved flags, the first overlay that is modal
//! or has `CLOSE_ON_ESCAPE` owns the request. It receives a target-only
//! `Custom { name: "close" }` only when it has `CLOSE_ON_ESCAPE`; a non-escapable modal
//! (`closedby="none"`) swallows the request, so nothing beneath it closes — HTML close-watcher
//! semantics.
//!
//! [`CloseRequestAction`] is the built-in, statically ordered `DefaultAction` #0 of every host
//! that owns a scene; they dispatch through [`LaidOutScene::dispatch_routing_close_request`] (or
//! its fallible twin): the one funnel that dispatches a batch, then runs #0 on the close key the
//! dispatch reported unconsumed. The app reports a close request as one bit
//! (`DispatchResult::CLOSE_REQUEST`, the C ABI), so the funnel cuts the batch after every close
//! key: each part holds at most one, as its last event, and the bit names that key.

use std::convert::Infallible;

use nativeview_abi::{DispatchResult, MenuInput, MenuSource, SurfaceId, TimestampUs, ROOT_NODE_ID};
use nativeview_engine::ext::input::{local_norm, nearest, takes_menu_request, DefaultAction, Disposition};
use nativeview_store::{EventBatchBuf, EventFlags, NodeId, NodeStore, ValidatedEvent, ValidatedEvents};

use super::{LaidOutScene, close_request_owner};
use crate::StoreLayoutEngine;

/// Built-in default action #0: an unconsumed close-request key down writes one target-only
/// `close` to [`LaidOutScene::close_request_target`] into the context batch (cleared first) and
/// is consumed; anything else passes through. Zero allocations once the batch holds one custom
/// event.
pub struct CloseRequestAction<'s, L: StoreLayoutEngine>(pub &'s LaidOutScene<L>);

impl<L: StoreLayoutEngine> DefaultAction<EventBatchBuf> for CloseRequestAction<'_, L> {
    fn run(&mut self, ev: &ValidatedEvent<'_>, out: &mut EventBatchBuf) -> Disposition {
        out.clear();
        if !ev.is_close_request_key_down() {
            return Disposition::PassThrough;
        }
        let Some(target) = self.0.close_request_target() else {
            return Disposition::PassThrough;
        };
        out.push_custom_with_flags(ev.surface(), target, ev.timestamp(), "close", &[], EventFlags::NO_BUBBLE);
        Disposition::Consumed
    }
}

impl<L: StoreLayoutEngine> LaidOutScene<L> {
    /// The overlay an unconsumed close request closes (see the module docs). O(open overlays).
    #[inline]
    pub fn close_request_target(&self) -> Option<NodeId> {
        close_request_owner(self.open_overlays())
    }

    /// Synthesizes one `InteractionEvent::ContextMenu` into `out` (cleared first) for an
    /// unconsumed `ContextMenu` / `Shift+F10` key down, sent to the nearest `ContextMenu` listener around
    /// the focused node (or `ev.node()` when it targets an explicit unfocused node), at the center
    /// of that node's visible box. Nothing without a listener or in a disabled subtree. Zero allocations once `out` has capacity 1.
    pub fn synthesize_context_menu_key(
        &self,
        store: &NodeStore,
        ev: &ValidatedEvent<'_>,
        out: &mut EventBatchBuf,
    ) -> bool {
        out.clear();
        if !ev.is_context_menu_key_down() {
            return false;
        }
        let ev_node = ev.node();
        let target = match self.interaction.focused().filter(|&f| store.is_connected(f)) {
            Some(f)
                if ev_node.is_null()
                    || ev_node == ROOT_NODE_ID
                    || nativeview_engine::is_within_subtree(store, f, ev_node) =>
            {
                f
            }
            _ if !ev_node.is_null() && store.is_connected(ev_node) => ev_node,
            _ => ROOT_NODE_ID,
        };
        if self.is_subtree_disabled(store, target) {
            return false;
        }
        let Some(listener) = nearest(store, target, |id| takes_menu_request(store, id, MenuInput::Keyboard)) else {
            return false;
        };
        let at = self
            .visual_rect_of(store, target)
            .map_or([0.0, 0.0], |r| [r.x + r.width * 0.5, r.y + r.height * 0.5]);
        // The modifiers of `Shift+F10` belong to the key and say nothing about the menu.
        let source = MenuSource { input: MenuInput::Keyboard, ..MenuSource::default() };
        self.push_context_menu(store, out, ev.surface(), listener, ev.timestamp(), at, source);
        true
    }

    /// Pushes `ContextMenu` at `at` to `target`, the node that asked for it, with the position
    /// inside its visible box: `Layout` rects do not follow scrolling, a menu that covers its
    /// trigger has to.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn push_context_menu(
        &self,
        store: &NodeStore,
        out: &mut EventBatchBuf,
        surface: SurfaceId,
        target: NodeId,
        timestamp: TimestampUs,
        at: [f32; 2],
        source: MenuSource,
    ) {
        out.push_context_menu_from(surface, target, timestamp, at[0], at[1], source);
        if let Some((nx, ny)) = local_norm(&self.pointer_geometry(store), target, at[0], at[1]) {
            out.set_target_local_norm(out.len() - 1, nx, ny);
        }
    }

    /// Dispatches `events` through `dispatch`, cut after every close key (a batch without one is
    /// one dispatch); when a part reports a close request, its close key is unconsumed, so
    /// [`CloseRequestAction`] runs on it and its `close` goes through `dispatch` too, before the
    /// events that follow the key (that dispatch's own close request is ignored: a `close` is no
    /// close key). One `close` per call: the scene is not laid out again in between, so a second
    /// would hit the same overlay. `batch` is the host's reused close batch. Returns whether any
    /// dispatch dirtied app state. Zero steady-state allocations.
    #[inline]
    pub fn dispatch_routing_close_request(
        &self,
        events: ValidatedEvents<'_>,
        batch: &mut EventBatchBuf,
        mut dispatch: impl FnMut(ValidatedEvents<'_>) -> DispatchResult,
    ) -> bool {
        let Ok(dirty) = self.try_dispatch_routing_close_request(events, batch, |ev| {
            Ok::<_, Infallible>(dispatch(ev))
        });
        dirty
    }

    /// [`Self::dispatch_routing_close_request`] for a fallible `dispatch` (e.g. a sandboxed
    /// plugin slot): the first error aborts and is returned.
    pub fn try_dispatch_routing_close_request<E>(
        &self,
        events: ValidatedEvents<'_>,
        batch: &mut EventBatchBuf,
        mut dispatch: impl FnMut(ValidatedEvents<'_>) -> Result<DispatchResult, E>,
    ) -> Result<bool, E> {
        let (mut dirty, mut closed, mut rest) = (false, false, events);
        loop {
            let end = rest.iter().position(|ev| ev.is_close_request_key_down()).map_or(rest.len(), |i| i + 1);
            let (part, tail) = rest.split_at(end);
            let result = dispatch(part)?;
            dirty |= result.is_dirty();
            if !closed
                && result.is_close_request()
                && let Some(key) = end.checked_sub(1).and_then(|last| part.get(last))
                && key.is_close_request_key_down()
                && CloseRequestAction(self).run(&key, batch).is_consumed()
            {
                closed = true;
                dirty |= dispatch(batch.as_validated())?.is_dirty();
            }
            if tail.is_empty() {
                break;
            }
            rest = tail;
        }
        Ok(dirty)
    }
}
