//! Word-table `NodeStore` backend trait (`StoreBackend`) and cross-boundary `NV02` replica
//! adapter (`StoreWireReplica`).
//!
//! In-process backends consume `(&NodeStore, &ChangeSet)` directly with zero encoding, zero
//! copying, zero `ComponentKind`, and zero `set_raw_prop`. Cross-boundary callers (`dlopen`,
//! `nativeview-wire`, remote hosts) decode `NV02` frames into a replica [`NodeStore`] via
//! [`StoreWireReplica`] and forward `(&store, &changes)` into the exact same [`StoreBackend`].

use nativeview_abi::{EventBatchBuf, NodeId, SurfaceId};
use nativeview_store::wire::{WireDecoder, WireError};
use nativeview_store::{ChangeSet, NodeStore, RealizationOrder};

use crate::{BackendApplyStats, BackendError, LayoutRect, Viewport};

/// Type-erased handle to a backend or runtime's active text measurer (downcast by higher layers
/// to `std::sync::Arc<dyn nativeview_layout::TextMeasurer>` without introducing a crate cycle).
#[derive(Clone)]
pub struct HostTextMeasurer(pub std::sync::Arc<dyn core::any::Any + Send + Sync>);

impl HostTextMeasurer {
    /// Wraps any `Send + Sync + 'static` measurer handle (typically `Arc<dyn TextMeasurer>`).
    #[inline]
    pub fn new<T: Send + Sync + 'static>(measurer: T) -> Self {
        Self(std::sync::Arc::new(measurer))
    }

    /// Borrows the wrapped value when its concrete type matches `T`.
    #[inline]
    #[expect(
        clippy::disallowed_methods,
        reason = "HostTextMeasurer is a crate-boundary type-erased handle breaking the engine<->layout cycle"
    )]
    pub fn downcast_ref<T: 'static>(&self) -> Option<&T> {
        self.0.downcast_ref::<T>()
    }

    /// Returns `true` when two handles share the same underlying allocation.
    #[inline]
    pub fn ptr_eq(&self, other: &Self) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0)
    }
}

/// Structured error returned by [`StoreWireReplica::submit_frame0_nv02`] so `Frame0File`
/// distinguishes corrupt wire/footer payloads from transient allocation or backend commit errors.
pub(crate) enum Frame0SubmitError {
    Wire,
    Alloc,
    NodeCountMismatch,
    Backend(BackendError),
}

/// Universal backend trait implemented by every NV renderer:
/// - `nativeview-backend-headless` (pure-Rust `TaffyStoreLayout` + `NvSceneView` publisher)
/// - `nativeview-backend-skia` (macOS, Windows, Linux, iOS, Android GPU Skia + `SkiaTableRegistry`)
/// - `nativeview-backend-web` (WASM DOM + SSR + hydration + `WebTableRegistry`)
pub trait StoreBackend {
    /// Human-readable backend identifier (e.g. `"headless"`, `"skia"`, `"web"`).
    fn name(&self) -> &'static str;

    /// Updates the active viewport for `surface_id`.
    fn set_viewport(&mut self, surface_id: SurfaceId, viewport: Viewport);

    /// Applies one committed `(&NodeStore, &ChangeSet)` frame in place with zero copies.
    fn commit(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
    ) -> Result<BackendApplyStats, BackendError>;

    /// Drains any pending native input/layout events since the last frame into `out`.
    fn drain_events(&mut self, _out: &mut EventBatchBuf) {}

    /// Returns computed layout rectangle for a node if available.
    fn layout_of(&self, _node_id: NodeId) -> Option<LayoutRect> {
        None
    }

    /// Applies an opaque, backend-specific extension callback (e.g. lazily registering
    /// `WebTableSystem`s when a code-split chunk mounts) before [`Self::commit`] runs.
    #[inline]
    fn apply_extension(&mut self, _ext: &mut dyn FnMut(&mut dyn core::any::Any)) {}

    /// Returns the backend's active text measurer (type-erased `Arc<dyn TextMeasurer>`) when
    /// available, allowing surfaces to share shaped geometry with layout without a crate cycle.
    #[inline]
    fn host_text_measurer(&self) -> Option<HostTextMeasurer> {
        None
    }

    /// Resets backend-retained state (e.g. surface teardown or full keyframe resync).
    fn reset(&mut self);
}

/// Extension registrar implemented by mount contexts (such as `nativeview_view::MountCx`) so
/// backends can expose typed lazy-registration helpers without depending on `nativeview-view`.
pub trait BackendExtensionRegistrar {
    /// Queues a one-shot backend extension keyed by `key` to run before the next
    /// [`StoreBackend::commit`]. Returns `true` on first registration and `false` (allocating
    /// nothing) on subsequent calls with the same `key`.
    fn register_backend_extension_once(
        &mut self,
        key: &'static str,
        f: impl FnOnce(&mut dyn core::any::Any) + 'static,
    ) -> bool;
}

/// Cross-boundary `NV02` wire replica pairing a [`NodeStore::replica`], [`WireDecoder`], and
/// reusable [`ChangeSet`] with any [`StoreBackend`].
pub struct StoreWireReplica<B: StoreBackend> {
    store: NodeStore,
    realization_order: RealizationOrder,
    decoder: WireDecoder,
    changes: ChangeSet,
    needs_keyframe: bool,
    reset_epoch: u64,
    backend: B,
}

impl<B: StoreBackend> StoreWireReplica<B> {
    /// Creates a new replica wrapping `backend` with the given `realization_order`.
    pub fn new(backend: B, realization_order: RealizationOrder) -> Self {
        nativeview_tables::tables::register_core_tables();
        let mut store = NodeStore::replica();
        store.set_realization_order(realization_order.clone());
        Self {
            store,
            realization_order,
            decoder: WireDecoder::default(),
            changes: ChangeSet::default(),
            needs_keyframe: false,
            reset_epoch: 0,
            backend,
        }
    }

    /// Monotonically increasing counter incremented every time [`Self::reset`] clears the replica
    /// store (e.g. on `frame == 1`, explicit `submit_nv02_keyframe`, or mid-frame decode error).
    #[inline]
    pub fn reset_epoch(&self) -> u64 {
        self.reset_epoch
    }

    /// Returns `true` after a mid-frame decode failure reset the replica; subsequent deltas are
    /// rejected with [`BackendError::NeedsKeyframe`] until a `frame == 1` keyframe succeeds.
    #[inline]
    pub fn needs_keyframe(&self) -> bool {
        self.needs_keyframe
    }

    /// Borrows the replicated [`NodeStore`].
    #[inline]
    pub fn store(&self) -> &NodeStore {
        &self.store
    }

    /// Borrows the [`ChangeSet`] decoded by the most recent frame commit.
    #[inline]
    pub fn last_changes(&self) -> &ChangeSet {
        &self.changes
    }

    /// Borrows the underlying [`StoreBackend`].
    #[inline]
    pub fn backend(&self) -> &B {
        &self.backend
    }

    /// Mutably borrows the underlying [`StoreBackend`].
    #[inline]
    pub fn backend_mut(&mut self) -> &mut B {
        &mut self.backend
    }

    /// Splits borrows into an immutable [`NodeStore`] and mutable [`StoreBackend`].
    #[inline]
    pub fn store_and_backend_mut(&mut self) -> (&NodeStore, &mut B) {
        (&self.store, &mut self.backend)
    }

    /// Splits borrows into the replicated [`NodeStore`], latest [`ChangeSet`], and mutable backend.
    #[inline]
    pub fn parts_mut(&mut self) -> (&NodeStore, &ChangeSet, &mut B) {
        (&self.store, &self.changes, &mut self.backend)
    }

    /// Runs an in-place [`nativeview_store::Transaction`] over the replica store (e.g. per-frame
    /// [`crate::FrameTickHook`] mutations) and commits any resulting changes into `backend`,
    /// reusing the replica's `ChangeSet` buffer with zero steady-state allocations.
    ///
    /// Returns `(closure_result, did_commit_changes)`.
    pub fn edit_and_commit<R>(
        &mut self,
        f: impl FnOnce(&mut nativeview_store::Transaction<'_>) -> R,
    ) -> Result<(R, bool), BackendError> {
        let res = {
            let mut tx = self.store.tx();
            let res = f(&mut tx);
            tx.commit_into(&mut self.changes);
            res
        };
        if self.changes.is_empty() {
            return Ok((res, false));
        }
        self.backend.commit(&self.store, &self.changes)?;
        Ok((res, true))
    }

    /// Consumes the replica, returning its decoded `NodeStore` and committed backend.
    #[inline]
    pub fn into_parts(self) -> (NodeStore, B) {
        (self.store, self.backend)
    }

    /// Decodes one `NV02` wire frame into the replica `NodeStore` and commits it to `backend`.
    ///
    /// Validates the `NV02` header before resetting on `frame == 1` (preventing corrupt packets
    /// from wiping live state), and resets the replica cleanly if mid-frame decoding fails so
    /// partial uncommitted mutations can never leak into live state.
    pub fn submit_nv02_frame(
        &mut self,
        wire_bytes: &[u8],
    ) -> Result<BackendApplyStats, BackendError> {
        self.submit_nv02_frame_with_hint(wire_bytes, 0)
    }

    /// Decodes a full `SceneKeyframe` `NV02` payload, unconditionally resetting prior replica state
    /// (even when the `NV02` header carries `frame > 1`) once the header validates.
    pub fn submit_nv02_keyframe(
        &mut self,
        wire_bytes: &[u8],
    ) -> Result<BackendApplyStats, BackendError> {
        self.decode_nv02_into_replica(wire_bytes, 0, true)?;
        self.commit_decoded_or_reset()
    }

    /// Like [`Self::submit_nv02_frame`], additionally pre-sizing `NodeStore` and `ChangeSet` for
    /// `node_count_hint` nodes before decoding a Frame-0 keyframe (`frame == 1`).
    pub fn submit_nv02_frame_with_hint(
        &mut self,
        wire_bytes: &[u8],
        node_count_hint: usize,
    ) -> Result<BackendApplyStats, BackendError> {
        self.decode_nv02_into_replica(wire_bytes, node_count_hint, false)?;
        self.commit_decoded_or_reset()
    }

    /// Frame-0 boot path: validates `live_nodes == expected_live_nodes` **before** invoking
    /// `backend.commit`, and resets the replica cleanly on any decode, mismatch, allocation, or
    /// backend commit failure so the store and backend never diverge.
    pub(crate) fn submit_frame0_nv02(
        &mut self,
        wire_bytes: &[u8],
        expected_live_nodes: usize,
    ) -> Result<BackendApplyStats, Frame0SubmitError> {
        if let Err(err) = self.decode_nv02_into_replica(wire_bytes, expected_live_nodes, false) {
            return Err(match err {
                BackendError::Wire(WireError::Alloc) => Frame0SubmitError::Alloc,
                BackendError::Wire(_) | BackendError::NeedsKeyframe(Some(_)) => {
                    Frame0SubmitError::Wire
                }
                other => Frame0SubmitError::Backend(other),
            });
        }
        if self.store.stats().live_nodes != expected_live_nodes {
            self.reset();
            self.needs_keyframe = true;
            return Err(Frame0SubmitError::NodeCountMismatch);
        }
        self.commit_decoded_or_reset()
            .map_err(Frame0SubmitError::Backend)
    }

    /// `is_keyframe` resets prior state whatever the header's `frame`; otherwise only `frame == 1`
    /// does, and deltas are refused while [`Self::needs_keyframe`].
    fn decode_nv02_into_replica(
        &mut self,
        wire_bytes: &[u8],
        node_count_hint: usize,
        is_keyframe: bool,
    ) -> Result<(), BackendError> {
        let (frame, _ops) = WireDecoder::validate_header(wire_bytes)?;
        if !is_keyframe && self.needs_keyframe && frame != 1 {
            return Err(BackendError::NeedsKeyframe(None));
        }
        if (is_keyframe || frame == 1)
            && (self.needs_keyframe || self.store.frame() > 0 || self.store.capacity() > 1)
        {
            self.reset();
        }
        if frame == 1 && node_count_hint > 0 {
            let bounded_hint =
                node_count_hint.min(WireDecoder::max_frame0_node_hint(wire_bytes.len()));
            // Pre-size only `ChangeSet` here; `WireDecoder::apply` sizes `NodeStore` inside
            // `Op::CreateNodes` under `SessionBudget` so hostile hints can never bypass budgets.
            if self
                .changes
                .reserve_for_frame0(bounded_hint, wire_bytes.len())
                .is_err()
            {
                self.reset();
                self.needs_keyframe = true;
                return Err(BackendError::Wire(WireError::Alloc));
            }
        }
        let apply_res = {
            let mut tx = self.store.tx();
            let res = self.decoder.apply(&mut tx, wire_bytes);
            if res.is_ok() {
                tx.commit_into(&mut self.changes);
            }
            res
        };
        if let Err(err) = apply_res {
            self.reset();
            self.needs_keyframe = true;
            return Err(match err {
                WireError::Alloc => BackendError::Wire(WireError::Alloc),
                other => BackendError::NeedsKeyframe(Some(other)),
            });
        }
        Ok(())
    }

    fn commit_decoded_or_reset(&mut self) -> Result<BackendApplyStats, BackendError> {
        match self.backend.commit(&self.store, &self.changes) {
            Ok(stats) => {
                self.needs_keyframe = false;
                Ok(stats)
            }
            Err(err) => {
                self.reset();
                self.needs_keyframe = true;
                Err(err)
            }
        }
    }

    /// Commits an explicit [`ChangeSet`] against the replica `NodeStore` into `backend`.
    pub fn commit_changes(
        &mut self,
        changes: &ChangeSet,
    ) -> Result<BackendApplyStats, BackendError> {
        self.backend.commit(&self.store, changes)
    }

    /// Transforms the wrapped backend in place while preserving the decoded replica `NodeStore`.
    pub fn map_backend<B2: StoreBackend>(self, f: impl FnOnce(B) -> B2) -> StoreWireReplica<B2> {
        StoreWireReplica {
            store: self.store,
            realization_order: self.realization_order,
            decoder: self.decoder,
            changes: self.changes,
            needs_keyframe: self.needs_keyframe,
            reset_epoch: self.reset_epoch,
            backend: f(self.backend),
        }
    }

    /// Resets both the replica `NodeStore` and underlying backend.
    pub fn reset(&mut self) {
        self.store = NodeStore::replica();
        self.store
            .set_realization_order(self.realization_order.clone());
        self.decoder = WireDecoder::default();
        self.changes = ChangeSet::default();
        self.needs_keyframe = false;
        self.reset_epoch = self.reset_epoch.wrapping_add(1);
        self.backend.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_store::wire::{WireEncoder, MAGIC};
    use nativeview_store::{NvTable};

    #[expect(dead_code, reason = "test NvTable schema exercised via generated Table::DESC")]
    #[derive(NvTable)]
    #[nv_table(name = "engine.test.tag", storage = "sparse")]
    struct TestTag {
        #[effect(paint)]
        val: u32,
    }

    struct CountingBackend {
        commits: usize,
        resets: usize,
    }

    impl StoreBackend for CountingBackend {
        fn name(&self) -> &'static str {
            "counting"
        }
        fn set_viewport(&mut self, _: SurfaceId, _: Viewport) {}
        fn commit(
            &mut self,
            _: &NodeStore,
            _: &ChangeSet,
        ) -> Result<BackendApplyStats, BackendError> {
            self.commits += 1;
            Ok(BackendApplyStats::default())
        }
        fn reset(&mut self) {
            self.resets += 1;
        }
    }

    #[test]
    fn corrupt_header_does_not_wipe_live_replica_and_mid_frame_error_resets_cleanly() {
        let mut src = NodeStore::new();
        let mut changes = ChangeSet::default();
        let mut enc = WireEncoder::default();
        let mut frame1 = Vec::new();
        let child = {
            let mut tx = src.tx();
            let c = tx.create();
            tx.set_children(NodeId::ROOT, &[c]);
            tx.edit::<TestTag>(c).val(42);
            tx.commit_into(&mut changes);
            c
        };
        enc.encode(&src, &changes, &mut frame1);

        let mut replica = StoreWireReplica::new(
            CountingBackend {
                commits: 0,
                resets: 0,
            },
            RealizationOrder::default(),
        );
        replica.submit_nv02_frame(&frame1).expect("frame 1");
        assert!(replica.store().is_live(child));
        assert_eq!(replica.backend().commits, 1);
        let epoch_after_f1 = replica.reset_epoch();
        assert_eq!(epoch_after_f1, 0, "initial frame must not bump reset_epoch");

        // Normal delta frame (`frame == 2`) must NOT bump reset_epoch.
        let mut delta_ok = Vec::new();
        {
            let mut tx = src.tx();
            tx.edit::<TestTag>(child).val(43);
            tx.commit_into(&mut changes);
        }
        enc.encode(&src, &changes, &mut delta_ok);
        replica.submit_nv02_frame(&delta_ok).expect("delta frame 2");
        assert_eq!(replica.reset_epoch(), epoch_after_f1, "delta frame must not bump reset_epoch");
        // Re-submitting the same cached delta frame must NOT bump reset_epoch either.
        replica.submit_nv02_frame(&delta_ok).expect("repeated cached frame 2");
        assert_eq!(
            replica.reset_epoch(),
            epoch_after_f1,
            "repeated frame number must not bump reset_epoch"
        );

        // Corrupt magic claiming frame 1 must fail header validation BEFORE resetting live replica.
        let mut bad_hdr = frame1.clone();
        bad_hdr[0] ^= 0xFF;
        assert!(replica.submit_nv02_frame(&bad_hdr).is_err());
        assert!(
            replica.store().is_live(child),
            "corrupt header must not wipe live replica"
        );
        assert_eq!(replica.backend().resets, 0);
        assert_eq!(replica.reset_epoch(), epoch_after_f1);

        // Valid header (`frame == 2`, total_words == 7) with truncated op body fails mid-apply
        // and resets cleanly so partial uncommitted state never leaks.
        let mut truncated_f2 = Vec::new();
        truncated_f2.extend_from_slice(&MAGIC.to_le_bytes());
        truncated_f2.extend_from_slice(&nativeview_store::wire::VERSION.to_le_bytes());
        truncated_f2.extend_from_slice(&0u16.to_le_bytes());
        truncated_f2.extend_from_slice(&2u64.to_le_bytes());
        truncated_f2.extend_from_slice(&1u32.to_le_bytes());
        truncated_f2.extend_from_slice(&7u32.to_le_bytes());
        // Op header claiming 16 bytes, but 0 bytes follow.
        truncated_f2.extend_from_slice(&((1u32) | (16u32 << 16)).to_le_bytes());
        assert!(matches!(
            replica.submit_nv02_frame(&truncated_f2),
            Err(BackendError::NeedsKeyframe(Some(_)))
        ));
        assert!(replica.needs_keyframe());
        assert_eq!(replica.backend().resets, 1);
        assert_eq!(replica.reset_epoch(), epoch_after_f1 + 1);
        assert!(!replica.store().is_live(child));

        // Subsequent delta frame (`frame == 3`) must be rejected until a fresh keyframe arrives.
        let mut delta_f3 = Vec::new();
        {
            let mut tx = src.tx();
            tx.edit::<TestTag>(child).val(99);
            tx.commit_into(&mut changes);
        }
        enc.encode(&src, &changes, &mut delta_f3);
        // Force header frame to 3 so we specifically test delta rejection after reset.
        delta_f3[8..16].copy_from_slice(&3u64.to_le_bytes());
        assert!(matches!(
            replica.submit_nv02_frame(&delta_f3),
            Err(BackendError::NeedsKeyframe(None))
        ));
        assert!(replica.needs_keyframe());
        assert_eq!(replica.backend().commits, 3);

        // Fresh keyframe (`frame == 1`) clears `needs_keyframe` and restores live state.
        replica.submit_nv02_frame(&frame1).expect("keyframe resync");
        assert!(!replica.needs_keyframe());
        assert!(replica.store().is_live(child));
        assert_eq!(replica.backend().commits, 4);
        assert_eq!(replica.reset_epoch(), epoch_after_f1 + 2);
    }
}
