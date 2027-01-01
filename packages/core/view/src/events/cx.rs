//! Per-dispatch event context ([`EventCx`]) and zero-alloc borrowed [`DragPayloadView`].

use nativeview_abi::{
    DragFileEntry, DragPayload, EventBatchBuf, InteractionEvent, PastePayloadView, ValidatedEvent, VisibilityChange,
};
use nativeview_engine::tracker::PointerCaptureRequests;
use nativeview_store::{NodeId, NodeStore};

use super::{ContactWatcher, EventRegistry, PostDispatchHookId, capture, post_dispatch};
use crate::context::NodeRectRegistry;

/// Zero-alloc borrowed view over a decoded [`DragPayload`] backed by [`EventRegistry`]'s reusable
/// scratch buffer.
#[derive(Debug, Clone, Copy)]
pub struct DragPayloadView<'a> {
    payload: &'a DragPayload,
}

impl<'a> DragPayloadView<'a> {
    /// Returns the primary MIME type carried by this drag payload.
    #[inline]
    pub fn mime(&self) -> &'a str {
        &self.payload.mime
    }

    /// Returns the optional plain-text string carried by this drag payload.
    #[inline]
    pub fn text(&self) -> Option<&'a str> {
        self.payload.text.as_deref()
    }

    /// Returns the list of URI strings attached to this drag payload.
    #[inline]
    pub fn uris(&self) -> &'a [String] {
        &self.payload.uris
    }

    /// Returns opaque application-defined binary payload bytes.
    #[inline]
    pub fn custom(&self) -> &'a [u8] {
        &self.payload.custom
    }

    /// Returns metadata entries for dropped OS files.
    #[inline]
    pub fn files(&self) -> &'a [DragFileEntry] {
        &self.payload.files
    }

    /// Returns `true` when the payload carries no text, URIs, files, or custom bytes.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.payload.is_empty()
    }
}

/// Mutable per-dispatch event context passed to every [`super::EventListener`].
pub struct EventCx<'a, E> {
    pub(super) event: E,
    pub(super) target: NodeId,
    pub(super) current_target: NodeId,
    pub(super) store: &'a NodeStore,
    pub(super) node_rects: &'a NodeRectRegistry,
    pub(super) propagation_stopped: bool,
    pub(super) default_prevented: bool,
    pub(super) drag_scratch: &'a mut DragPayload,
    pub(super) reentrant_buf: &'a mut EventBatchBuf,
    pub(super) capture_requests: &'a mut PointerCaptureRequests,
    touch_slop_dp: f32,
    pub(super) captures: &'a mut capture::CaptureMirror,
    pub(super) post_dispatch: &'a mut post_dispatch::PostDispatchQueue,
    pub(super) contact_watchers: &'a [(u64, ContactWatcher)],
}

impl<'a, E> EventCx<'a, E> {
    #[inline]
    pub(crate) fn new(
        event: E,
        target: NodeId,
        current_target: NodeId,
        store: &'a NodeStore,
        node_rects: &'a NodeRectRegistry,
        registry: &'a mut EventRegistry,
    ) -> Self {
        Self {
            event,
            target,
            current_target,
            store,
            node_rects,
            propagation_stopped: false,
            default_prevented: false,
            drag_scratch: &mut registry.drag_scratch,
            reentrant_buf: &mut registry.reentrant_buf,
            capture_requests: &mut registry.capture_requests,
            touch_slop_dp: registry.touch_slop_dp,
            captures: &mut registry.pointer_captures,
            post_dispatch: &mut registry.post_dispatch,
            contact_watchers: &registry.contact_watchers,
        }
    }

    /// Touch and pen travel in logical pixels before the surface's scroll arena decides.
    /// Surfaces without a host use the same policy default as layout.
    #[inline]
    pub fn touch_slop_dp(&self) -> f32 {
        if self.touch_slop_dp > 0. {
            self.touch_slop_dp
        } else {
            nativeview_abi::NvGestureSettings::DEFAULT.touch_slop_dp
        }
    }

    /// Borrows the surface's live [`NodeStore`] during dispatch.
    #[inline]
    pub fn store(&self) -> &'a NodeStore {
        self.store
    }

    /// Returns the last host-delivered `(scroll_x, scroll_y)` offset observed for `node` via
    /// [`nativeview_abi::ScrollEvent::Scroll`], if any.
    #[inline]
    pub fn last_scroll_offset(&self, node: NodeId) -> Option<(f32, f32)> {
        self.node_rects.scrolls.at(node)
    }

    /// Borrows the underlying event payload.
    #[inline]
    pub fn event(&self) -> &E {
        &self.event
    }

    /// Original hit-tested target [`NodeId`].
    #[inline]
    pub fn target(&self) -> NodeId {
        self.target
    }

    /// Ancestor (or target) [`NodeId`] whose listener is currently executing.
    #[inline]
    pub fn current_target(&self) -> NodeId {
        self.current_target
    }

    /// Stops bubbling to further ancestor nodes after the current node finishes.
    #[inline]
    pub fn stop_propagation(&mut self) {
        self.propagation_stopped = true;
    }

    /// Returns `true` if a listener called [`Self::stop_propagation`].
    #[inline]
    pub fn is_propagation_stopped(&self) -> bool {
        self.propagation_stopped
    }

    /// Marks the event's default host action (e.g. close request) as prevented.
    #[inline]
    pub fn prevent_default(&mut self) {
        self.default_prevented = true;
    }

    /// Returns `true` if a listener called [`Self::prevent_default`].
    #[inline]
    pub fn is_default_prevented(&self) -> bool {
        self.default_prevented
    }

    /// Mutable access to the reusable re-entrant [`EventBatchBuf`] drained immediately after the
    /// active dispatch pass completes.
    #[inline]
    pub fn reentrant_buf(&mut self) -> &mut EventBatchBuf {
        self.reentrant_buf
    }

    /// Enqueues a re-entrant [`ValidatedEvent`] to be dispatched after the current pass finishes.
    #[inline]
    pub fn emit_reentrant(&mut self, ev: ValidatedEvent<'_>) {
        self.reentrant_buf.push_validated(ev);
    }

    /// Marks a registered post-dispatch hook `id` to flush once after the active event batch
    /// completes (0 heap allocations). Returns `true` when `id` is registered.
    #[inline]
    pub fn mark_post_dispatch(&mut self, id: PostDispatchHookId) -> bool {
        self.post_dispatch.mark(id)
    }

    #[inline]
    pub(crate) fn set_current_target(&mut self, node: NodeId) {
        self.current_target = node;
    }
}

impl<'a> EventCx<'a, ValidatedEvent<'_>> {
    /// Decodes a `NV_TABLE_DRAG_DROP` payload into the registry's reusable scratch buffer and
    /// returns a zero-alloc [`DragPayloadView`] (`None` if payload bytes are malformed).
    pub fn decode_drag_payload(&mut self) -> Option<DragPayloadView<'_>> {
        if self.event.bytes().is_empty() {
            self.drag_scratch.clear();
        } else if self
            .event
            .decode_drag_payload_into(self.drag_scratch)
            .is_err()
        {
            self.drag_scratch.clear();
            return None;
        }
        Some(DragPayloadView {
            payload: self.drag_scratch,
        })
    }

    /// Zero-copy, zero-allocation [`PastePayloadView`] for [`nativeview_abi::InteractionEvent::Paste`].
    #[inline]
    pub fn paste_payload(&self) -> Option<PastePayloadView<'_>> {
        self.event.paste_payload()
    }

    /// Decoded [`VisibilityChange`] for [`nativeview_abi::LayoutEvent::Visibility`].
    #[inline]
    pub fn visibility_change(&self) -> Option<VisibilityChange> {
        self.event.visibility_change()
    }

    /// Returns whether the node is currently visible (`Some(true/false)`) for
    /// [`nativeview_abi::LayoutEvent::Visibility`].
    #[inline]
    pub fn is_visible(&self) -> Option<bool> {
        self.event.is_visible()
    }

    /// Returns the intersection ratio (`0.0..=1.0`) for [`nativeview_abi::LayoutEvent::Visibility`].
    #[inline]
    pub fn intersection_ratio(&self) -> Option<f32> {
        self.event.intersection_ratio()
    }
}

/// Per-dispatch context passed to pre-dispatch [`super::ViewInputInterceptor`]s on [`super::EventRegistry`].
pub struct ViewInputCtx<'a> {
    store: &'a NodeStore,
    capture_requests: &'a mut PointerCaptureRequests,
    captures: &'a mut capture::CaptureMirror,
    changed: bool,
}

impl<'a> ViewInputCtx<'a> {
    #[inline]
    pub(crate) fn new(
        store: &'a NodeStore,
        capture_requests: &'a mut PointerCaptureRequests,
        captures: &'a mut capture::CaptureMirror,
    ) -> Self {
        Self {
            store,
            capture_requests,
            captures,
            changed: false,
        }
    }

    /// Borrows the surface's live [`NodeStore`].
    #[inline]
    pub fn store(&self) -> &NodeStore {
        self.store
    }

    /// W3C `setPointerCapture` from a pre-dispatch interceptor for the pointer carrying `ev`.
    #[inline]
    pub fn set_pointer_capture(&mut self, ev: &ValidatedEvent<'_>, node: NodeId) -> bool {
        capture::request_capture_for(self.captures, self.capture_requests, ev, node, true)
    }

    /// Gives the pointer of `ev` to `node`, whose recognizer took it. Whoever follows the pointer too learns of it and
    /// lets go, also `before`, which had claimed it by then ([`Self::pointer_claimant`]). Says no if something in the
    /// node has claimed the pointer, or if it was claimed since.
    #[inline]
    pub fn claim_pointer(&mut self, ev: &ValidatedEvent<'_>, node: NodeId, before: Option<NodeId>) -> bool {
        let after_down = ev.interaction() != Some(InteractionEvent::PointerDown);
        capture::pointer_key_of(ev).is_some_and(|key| {
            let taken = capture::Taken { key, node, before, after_down };
            capture::claim(self.store, self.captures, self.capture_requests, taken)
        })
    }

    /// The node that claimed the pointer of `ev`. None while it is free, or only kept at its hit.
    #[inline]
    pub fn pointer_claimant(&self, ev: &ValidatedEvent<'_>) -> Option<NodeId> {
        self.captures.claimant(capture::pointer_key_of(ev)?)
    }

    /// The node that has the pointer of `ev`, or gets it with its next sample.
    #[inline]
    pub fn pointer_owner(&self, ev: &ValidatedEvent<'_>) -> Option<NodeId> {
        self.captures.owner(ev)
    }

    /// W3C `releasePointerCapture` from a pre-dispatch interceptor for the pointer carrying `ev`.
    #[inline]
    pub fn release_pointer_capture(&mut self, ev: &ValidatedEvent<'_>, node: NodeId) -> bool {
        capture::request_capture_for(self.captures, self.capture_requests, ev, node, false)
    }

    /// A pass-through interceptor ran app code that may have changed state (it still lets the
    /// event through): the batch reports handled, so the host renders after it.
    #[inline]
    pub fn mark_changed(&mut self) {
        self.changed = true;
    }

    #[inline]
    pub(crate) fn changed(&self) -> bool {
        self.changed
    }
}
