//! Wire encoding, event/tick dispatch, `StateSlab` snapshot helpers, and input interceptor
//! methods for [`ReactiveSurface`].

use std::collections::BTreeSet;

use nativeview_abi::FrameId;
use nativeview_engine::{LayoutRect, StoreBackend};
use nativeview_reactive::{SlabConflictPolicy, SnapshotError, StateSlab};
use nativeview_store::{NodeId, ValidatedEvents};

use super::ReactiveSurface;

impl ReactiveSurface {
    /// Reconciles `frame_id` and encodes the resulting `ChangeSet` into `out` as `NV02` wire bytes.
    pub fn render_nv02(&mut self, frame_id: FrameId, out: &mut Vec<u8>) {
        let _ = self.reconcile(frame_id);
        out.clear();
        self.wire_encoder
            .encode(&self.store, &self.last_changes, out);
    }

    /// Reconciles `frame_id` and returns a borrowed `NV02` slice valid until the next frame
    /// (returns `&[]` on clean frames once already mounted).
    pub fn render_nv02_slice(&mut self, frame_id: FrameId) -> &[u8] {
        let was_mounted = self.root_mounted;
        let _ = self.reconcile(frame_id);
        self.wire_buf.clear();
        if was_mounted && self.last_changes.is_empty() {
            return &[];
        }
        self.wire_encoder
            .encode(&self.store, &self.last_changes, &mut self.wire_buf);
        &self.wire_buf
    }

    /// Resets the `NV02` wire encoder so the next frame re-declares all tables.
    #[inline]
    pub fn reset_wire_encoder(&mut self) {
        self.wire_encoder.reset();
    }

    /// Dispatches a validated event batch against this surface (zero heap allocations on steady
    /// state bubbling; buffers re-entrant dispatches into reusable `EventBatchBuf`).
    pub fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        let _enter = self.runtime.enter();
        self.events.dispatch_batch(
            &self.store,
            &mut self.node_rects,
            events,
            #[cfg(any(test, feature = "probe"))]
            &mut self.probe,
        )
    }

    /// Runs the surface's frame-clock work due at frame-clock `now_ms` (registered
    /// [`crate::ViewFrameTick`]s, such as the Stage 3 gesture engine's deadlines) and lets the
    /// queued [`crate::FrameJob`]s run in the next [`Self::reconcile`]; returns `true` when it
    /// ran app callbacks or a job is ready. Hosts call it on the frame [`Self::tick_demand`] asked for.
    ///
    /// It never mounts the root or flushes effects: a surface that was never
    /// [`Self::reconcile`]d has no frame-clock work, so `tick` returns `false` and the store stays
    /// empty. Mount with `reconcile(FrameId)` first.
    pub fn tick(&mut self, now_ms: u64) -> bool {
        let _enter = self.runtime.enter();
        self.events.tick_frame(&self.store, self.surface_id, now_ms)
    }

    /// The frame the surface's frame-clock work needs next at `now_ms` (`Idle` without any).
    pub fn tick_demand(&self, now_ms: u64) -> nativeview_engine::ext::frame::TickDemand {
        let _enter = self.runtime.enter();
        self.events.frame_demand(now_ms)
    }

    /// Takes the close-request flag from the last [`Self::dispatch_events`].
    #[inline]
    pub fn take_close_request(&mut self) -> bool {
        self.events.take_close_request()
    }

    /// Takes the [`nativeview_abi::KeyOutcome`] of the last `KeyDown` of [`Self::dispatch_events`].
    #[inline]
    pub fn take_key_outcome(&mut self) -> nativeview_abi::KeyOutcome {
        self.events.take_key_outcome()
    }

    /// Drains the W3C pointer capture requests listeners made during the last
    /// [`Self::dispatch_events`].
    #[inline]
    pub fn drain_pointer_capture_requests(
        &mut self,
        sink: &mut dyn FnMut(nativeview_engine::tracker::PointerCaptureRequest),
    ) {
        self.events.drain_pointer_capture_requests(sink);
    }

    /// Pushes a laid-out [`LayoutRect`] directly to any [`crate::use_node_rect`] observers bound
    /// to `node`.
    #[inline]
    pub fn set_node_rect(&mut self, node: NodeId, rect: LayoutRect) -> bool {
        let _enter = self.runtime.enter();
        self.node_rects.update_rect(node, rect)
    }

    // StateSlab Snapshot / Hot-Reload Staging Helpers
    /// Runs `f` with shared access to this surface's [`StateSlab`].
    #[inline]
    pub fn with_state_slab<R>(&self, f: impl FnOnce(&StateSlab) -> R) -> R {
        self.runtime.with_state_slab(f)
    }

    /// Runs `f` with mutable access to this surface's [`StateSlab`].
    #[inline]
    pub fn with_state_slab_mut<R>(&self, f: impl FnOnce(&mut StateSlab) -> R) -> R {
        self.runtime.with_state_slab_mut(f)
    }

    /// Serializes all slab-backed state entries (for hot-reload transfer).
    #[inline]
    pub fn dump_all_state(&self) -> Vec<u8> {
        self.runtime.dump_all_state()
    }

    /// Serializes persisted slab-backed state entries (for durable disk storage).
    #[inline]
    pub fn dump_persisted_state(&self) -> Vec<u8> {
        self.runtime.dump_persisted_state()
    }

    /// Restores slab-backed state from a previously serialized snapshot buffer.
    #[inline]
    pub fn load_state_snapshot(&self, raw: &[u8]) -> Result<(), SnapshotError> {
        self.runtime.load_state_snapshot(raw)
    }

    /// Stages a hot-reload state snapshot with 3-way conflict resolution according to `policy`.
    #[inline]
    pub fn stage_hot_reload(
        &self,
        base: Option<&[u8]>,
        archived: &[u8],
        policy: SlabConflictPolicy,
    ) -> Result<(), SnapshotError> {
        self.runtime.stage_hot_reload(base, archived, policy)
    }

    /// Registers a pre-dispatch [`crate::events::ViewInputInterceptor`] (X1) on this surface.
    #[inline]
    pub fn add_input_interceptor_with_priority(
        &mut self,
        kinds: nativeview_engine::ext::input::InputKinds,
        priority: nativeview_engine::ext::input::InputPriority,
        interceptor: Box<crate::events::ViewInputInterceptor>,
    ) -> nativeview_engine::ext::input::InputHookId {
        self.events
            .add_input_interceptor_with_priority(kinds, priority, interceptor)
    }

    /// Drains any pending backend extensions queued during reconciliation into `backend` via
    /// [`StoreBackend::apply_extension`], returning the number of extensions applied.
    ///
    /// Fast-paths to zero allocations and zero dynamic calls when no extensions are pending.
    #[inline]
    pub fn flush_pending_extensions<B: StoreBackend>(&mut self, backend: &mut B) -> usize {
        if self.pending_extensions.is_empty() {
            return 0;
        }
        let mut applied = 0usize;
        for ext in self.pending_extensions.drain(..) {
            let mut slot = Some(ext);
            backend.apply_extension(&mut |any| {
                if let Some(f) = slot.take() {
                    f(any);
                }
            });
            applied += 1;
        }
        applied
    }

    /// Returns `true` if any backend extension callbacks are waiting to be flushed before the
    /// next [`StoreBackend::commit`].
    #[inline]
    #[must_use]
    pub fn has_pending_extensions(&self) -> bool {
        !self.pending_extensions.is_empty()
    }

    /// Returns the sorted set of split chunk IDs recorded via [`crate::MountCx::record_split_chunk`]
    /// during reconciliation on this surface (used by SSR/SSG to emit route-scoped preloads).
    #[inline]
    #[must_use]
    pub fn mounted_split_chunks(&self) -> &BTreeSet<&'static str> {
        &self.mounted_split_chunks
    }

    /// Removes a previously registered [`crate::events::ViewInputInterceptor`] from this surface.
    #[inline]
    pub fn remove_input_interceptor(
        &mut self,
        id: nativeview_engine::ext::input::InputHookId,
    ) -> bool {
        self.events.remove_input_interceptor(id)
    }
}
