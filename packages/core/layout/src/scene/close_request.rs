//! Close-request routing ([INV:close-request-single-path]): an `Escape` / `GoBack` key down that
//! no listener consumed closes the topmost open overlay that owns close requests.
//!
//! Walking the [`crate::TopLayerIndex::hoisted`] roots front-to-back (reverse paint order, the
//! published `NveOverlayItem` order) with their resolved flags, the first overlay that is modal
//! or has `CLOSE_ON_ESCAPE` owns the
//! request. It receives a target-only `Custom { name: "close" }` only when it has
//! `CLOSE_ON_ESCAPE`; a non-escapable modal (`closedby="none"`) swallows the request, so nothing
//! beneath it closes — HTML close-watcher semantics.
//!
//! Every host that owns a scene dispatches through [`LaidOutScene::dispatch_routing_close_request`]
//! (or its fallible twin): the one funnel that dispatches a batch, then routes the close request
//! the dispatch reported.

use std::convert::Infallible;

use nve_abi::DispatchResult;
use nve_store::{EventBatchBuf, EventFlags, NodeId, ValidatedEvents};

use super::LaidOutScene;
use crate::StoreLayoutEngine;

impl<L: StoreLayoutEngine> LaidOutScene<L> {
    /// The overlay an unconsumed close request closes (see the module docs). O(open overlays).
    #[inline]
    pub fn close_request_target(&self) -> Option<NodeId> {
        let owner = self
            .top_layer()
            .hoisted()
            .iter()
            .rev()
            .filter_map(|&id| self.resolved_overlay(id))
            .find(|ro| ro.is_modal || ro.close_on_escape)?;
        owner.close_on_escape.then_some(owner.node)
    }

    /// Dispatches `events` through `dispatch`; when it reports a close request, dispatches one
    /// target-only `close` to [`Self::close_request_target`] through `dispatch` too (its own
    /// close request is ignored: a `close` is no close key). `batch` is the host's reused close
    /// batch. Returns whether either dispatch dirtied app state. Zero steady-state allocations.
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
        let result = dispatch(events)?;
        let mut dirty = result.is_dirty();
        if result.is_close_request()
            && let Some(close) = self.close_request_events(events, batch)
        {
            dirty |= dispatch(close)?.is_dirty();
        }
        Ok(dirty)
    }

    /// One target-only `close` to [`Self::close_request_target`], stamped with the surface and
    /// timestamp of `trigger`'s last event, written into the reused `batch`. `None` when no open
    /// overlay closes. Zero allocations once `batch` holds one custom event.
    fn close_request_events<'b>(
        &self,
        trigger: ValidatedEvents<'_>,
        batch: &'b mut EventBatchBuf,
    ) -> Option<ValidatedEvents<'b>> {
        batch.clear();
        let target = self.close_request_target()?;
        let last = trigger.iter().last()?;
        batch.push_custom_with_flags(
            last.surface(),
            target,
            last.timestamp(),
            "close",
            &[],
            EventFlags::NO_BUBBLE,
        );
        Some(batch.as_validated())
    }
}
