//! Internal [`SurfaceState`] and [`RuntimeInner`] owning `LaidOutScene`, reusable `ChangeSet`
//! scratch buffers, `WireDecoder`, and `FrameTickHook`s (publication lives in `publish.rs`).

use nativeview_abi::table::{effect, NvTableView};
use nativeview_abi::{
    EventBatchBuf, FrameId, NodeId, NvHostEventBatchBuilder, NvLayoutRect, NvNodeRow,
    NvOverlayItem, NvRuntimeMetrics, NvSceneView, NvScrollOffset,
    NV_LAYOUT_FLAG_SCROLL_ONLY,
};
use nativeview_engine::LayoutRect;
use nativeview_layout::{DynLayoutEngine, LaidOutScene, LeafMeasureHook};
use nativeview_store::wire::WireDecoder;
use nativeview_store::{ChangeSet, NodeStore, RealizationOrder, ResourceStore, TableSlot};

use nativeview_engine::ext::frame::{FrameTickRegistry, ScenePublishOverrides};
use crate::app::{AppFrame, RuntimeApp};
use crate::builder::{RuntimeError, Timer};
use crate::delta::SceneDelta;
use crate::direct::{DirectDrainScratch, DirectSurfaceBinding};
use crate::host_router::OwnerBindingHandle;
use crate::pair::{PairInboundEvent, PairSession};

/// Returns `true` when `changes` can affect intrinsic or laid-out surface dimensions.
#[inline]
pub(crate) fn changes_affect_layout(changes: &ChangeSet) -> bool {
    !changes.created.is_empty()
        || !changes.removed.is_empty()
        || !changes.children.is_empty()
        || changes
            .effects
            .iter()
            .any(|&fx| fx & (effect::LAYOUT | effect::MEASURE) != 0)
}

// Full field-by-field + little-endian proof (including `pub(crate)` `flags` and
// `ChildSpan::{off, len}`) is enforced at compile time in `nativeview_store::store`.
const _: () = {
    use core::mem::{align_of, size_of};
    assert!(cfg!(target_endian = "little"));
    assert!(size_of::<nativeview_store::NodeRow>() == size_of::<NvNodeRow>());
    assert!(align_of::<nativeview_store::NodeRow>() >= align_of::<NvNodeRow>());
};

/// Upper bound on synchronous `render_frame -> poll_async_work` pumps within a single `tick()`.
pub(crate) const MAX_RENDER_PUMPS: usize = 4;

/// Upper bound on synchronous `commit_frame -> LayoutEvent::Layout -> render_frame` passes before
/// publishing a single `NvSceneView` (Pass 0 + up to 3 follow-up settle passes).
pub(crate) const MAX_LAYOUT_FEEDBACK_PASSES: usize = 4;

/// Upper bound on paired inbound wire events drained in a single `tick()` to prevent UI starvation.
const MAX_PAIR_FRAMES_PER_TICK: usize = 64;

/// Factory producing a [`LeafMeasureHook`] bound to a resolved [`TableSlot`].
pub(crate) type LeafMeasureHookFactory =
    Box<dyn Fn(TableSlot) -> std::sync::Arc<dyn LeafMeasureHook> + Send + Sync>;

/// Factory entry for a host-registered C-ABI leaf measurer bound dynamically by `Key64`.
pub(crate) struct KeyedLeafHookEntry {
    pub(crate) key: nativeview_abi::Key64,
    pub(crate) make: LeafMeasureHookFactory,
}

/// Disjoint non-store surface state so `app` / `replica_store` and `state` can be borrowed
/// simultaneously with zero `unsafe` pointer gymnastics or `Box` moves.
pub(crate) struct SurfaceState {
    pub(crate) headless: bool,
    pub(crate) frame_id: FrameId,
    /// Reused copy of a dispatched batch with its raw pointer samples resolved and its
    /// `TARGET_LOCAL_NORM`s annotated.
    pub(crate) pointer_scratch: nativeview_abi::EventBatchBuf,
    /// Reused batch of the events core gestures emit between samples (long press, fling
    /// `Scroll` events).
    pub(crate) gesture_scratch: nativeview_abi::EventBatchBuf,
    /// Reused batch of per-node `LayoutEvent::Layout` notifications collected post-`commit_frame`.
    pub(crate) layout_event_scratch: nativeview_abi::EventBatchBuf,
    /// Live OS gesture settings (`set_gesture_settings`, resolved against `GESTURE_POLICY`).
    pub(crate) gesture: nativeview_abi::runtime::NvGestureSettings,
    /// `NvSceneView::scene_epoch`: bumped by every scene reset.
    pub(crate) scene_epoch: u32,
    /// Cached engine name so `layout_engine_name()` never touches `&StoreLayoutEngine` cross-thread.
    pub(crate) layout_engine_name: &'static str,
    pub(crate) realization_order: RealizationOrder,
    pub(crate) wire_decoder: WireDecoder,
    pub(crate) has_replica_state: bool,
    pub(crate) wire_changes: ChangeSet,
    pub(crate) hook_changes: ChangeSet,
    pub(crate) merged_changes: ChangeSet,
    /// Reused `ChangeSet` for Pass 1 of same-frame layout-feedback relayout (0-alloc once warm).
    pub(crate) pass1_changes: ChangeSet,
    pub(crate) empty_changes: ChangeSet,
    /// Snapshot of Pass 0's incremental rect/paragraph sets carried into `publish_scene_with_carry`.
    pub(crate) pass0_delta_carry: crate::delta::Pass0DeltaCarry,
    /// `None` when `headless == true` (zero layout engine / scene allocation).
    pub(crate) scene: Option<LaidOutScene<DynLayoutEngine>>,
    /// Host-registered C-ABI leaf-measurement hooks keyed by `Key64` for static + dynamic slots.
    pub(crate) keyed_measure_hooks: Vec<KeyedLeafHookEntry>,
    /// Bitmask of `TableSlot`s currently bound from `keyed_measure_hooks` on `scene`.
    pub(crate) keyed_measure_bound_slots: u128,
    /// Bitmask of `store.table_slots()` seen on the last `sync_keyed_measure_hooks` pass.
    pub(crate) keyed_measure_seen_slots: u128,
    /// `NodeStore::instance_id()` synced against (`0` = force re-sync on next layout pass).
    pub(crate) keyed_measure_store_id: u64,
    pub(crate) tick_hooks: FrameTickRegistry,
    /// Reusable publish-time overrides collected from [`FrameTickHook`]s immediately before publish.
    pub(crate) publish_overrides: ScenePublishOverrides,
    /// Reusable shadow slabs patching [`Self::publish_overrides`] into `NvSceneView`.
    pub(crate) override_buffers: crate::publish::PublishOverrideBuffers,
    /// Owned resources publishing the border shapes of [`Self::publish_overrides`].
    pub(crate) override_resources: crate::publish::OverrideResources,
    /// Shadow `top_layer_states` fact for `OVERRIDE_TOP_LAYER_PROMOTE` nodes.
    pub(crate) top_layer_shadow: crate::publish::TopLayerShadow,
    /// Process-unique source id for [`crate::publish::PublishHitOverrides::overrides_epoch`].
    pub(crate) hit_overrides_source_id: nativeview_layout::HitOverrideSourceId,
    /// Monotonic epoch bumped whenever stacking-relevant publish overrides change.
    pub(crate) hit_overrides_epoch: u64,
    /// Last `xxh64` fingerprint of stacking-relevant publish overrides (`transform`/`clip`/`promoted`).
    pub(crate) hit_overrides_fingerprint: u64,
    /// Published rects and dirty / moved / removed sets.
    pub(crate) delta: SceneDelta,
    pub(crate) published_tables: Vec<NvTableView>,
    pub(crate) published_dirty_buf: Vec<NodeId>,
    /// Visual scroll shifts published through `NvSceneView::scroll_offsets`.
    pub(crate) published_scroll: Vec<NvScrollOffset>,
    /// Incremental index of cascaded scroll-container descriptors for `FrameTickHook::on_scroll`.
    pub(crate) scroll_containers: crate::publish::ScrollContainerIndex,
    /// Sorted, deduplicated live resource ids (re)defined on the published frame.
    pub(crate) dirty_resources: Vec<u32>,
    /// Open top-layer overlays in back-to-front paint order published through `NvSceneView::overlays`.
    pub(crate) published_overlays: Vec<NvOverlayItem>,
    /// `NvSceneView::facts` and the scalar facts it borrows.
    pub(crate) published_facts: crate::scene_facts::PublishedFacts,
    pub(crate) published_view: NvSceneView,
    /// `ResourceStore` of the store `published_view` borrows; lets `resource_payload` serve any
    /// `scene_acquire` thread without touching `!Sync` apps.
    pub(crate) published_resources: PublishedResources,
    /// [`NodeStore::instance_id`] last committed (`0` after reset); a different store resets epoch.
    pub(crate) committed_store: u64,
    pub(crate) metrics: NvRuntimeMetrics,
    pub(crate) host_batch_builder: NvHostEventBatchBuilder,
    pub(crate) direct_drain_scratch: DirectDrainScratch,
    /// Reused one-event batch carrying a routed close request (`crate::input`).
    pub(crate) close_request_batch: EventBatchBuf,
    /// Pre-dispatch input interceptor chain (empty by default: 1 branch).
    pub(crate) input_interceptors: crate::input::RuntimeInterceptorChain,
    /// Post-dispatch dynamic default-action chain running strictly after static #0 `CloseRequestAction`.
    pub(crate) default_actions: crate::input::RuntimeDefaultActionChain,
    /// Reused scratch batch for filtered events when an interceptor consumes part of a batch.
    pub(crate) input_filter_scratch: EventBatchBuf,
    /// Reused scratch batch for non-recursive synthetic follow-up events emitted by input hooks.
    pub(crate) input_synthetic_scratch: EventBatchBuf,
    /// Focus tracker fallback for headless surfaces (scenes use `LaidOutScene::interaction_tracker`).
    pub(crate) headless_focused: Option<NodeId>,
    pub(crate) direct_reload_gen: u32,
    pub(crate) active_host_owner_tag: u64,
    pub(crate) intrinsic_size_dirty: bool,
    pub(crate) needs_render: bool,
    pub(crate) needs_publish: bool,
    /// The app's root `Layout` event and scheduled work (`crate::input::AppClock`).
    pub(crate) app_clock: crate::input::AppClock,
    /// The host's `tick_ex` clock between ticks (`crate::input::HostClock`).
    pub(crate) host_clock: crate::input::HostClock,
    /// Live OS `prefers-reduced-motion` flag (`set_reduced_motion`), forwarded to scroll physics,
    /// `@media` `MediaEnv`, and every registered (or subsequently added) `FrameTickHook`.
    pub(crate) reduced_motion: bool,
    /// Host compositor animation offload capability bitmask (`NvCompositorAnimCaps`, default `0`).
    pub(crate) compositor_anim_caps: u32,
}

/// Which `ResourceStore` the published view borrows. The replica store lives inline in
/// [`RuntimeInner`] (it moves with `SurfaceRuntime`), so it is resolved at read time instead of
/// being cached as an address; a direct app's store lives behind its `Box<dyn RuntimeApp>`, whose
/// heap address survives runtime moves.
/// Each source carries its store's [`NodeStore::instance_id`], so an in-place store replacement
/// at the same address never compares equal.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PublishedResources {
    /// Invalidated: no resource reads.
    None,
    /// `RuntimeInner::replica_store.resources()`.
    Replica(u64),
    /// The attached app's `direct_store().resources()`.
    App(u64, *const ResourceStore),
}

pub(crate) struct RuntimeInner {
    // `app` MUST be declared before `host_binding` and `direct_binding` so Rust's field drop order
    // destroys the app before its host bindings even if `SurfaceRuntime::drop` ever skips cleanup.
    pub(crate) app: Option<Box<dyn RuntimeApp>>,
    /// Tick hooks `app` registered through `install_tick_hooks`; removed (destroying them in the
    /// app's still-loaded image) before `app` is dropped, detached, or swapped.
    pub(crate) app_tick_hooks: Vec<nativeview_engine::TickHookId>,
    pub(crate) host_binding: Option<OwnerBindingHandle>,
    pub(crate) direct_binding: Option<DirectSurfaceBinding>,
    pub(crate) module_attachment: Option<crate::module::ModuleAttachmentGuard>,
    pub(crate) pair: Option<PairSession>,
    pub(crate) replica_store: NodeStore,
    pub(crate) state: SurfaceState,
}

impl Drop for RuntimeInner {
    /// `app_tick_hooks` never outlive `app`: they are destroyed (running code in the app's
    /// image) before the fields drop, whatever teardown path got here.
    fn drop(&mut self) {
        self.remove_app_tick_hooks();
    }
}

impl RuntimeInner {
    #[inline]
    pub(crate) fn has_non_empty_scene(&self) -> bool {
        self.active_store().stats().live_nodes > 0 || self.state.metrics.live_nodes > 0
    }

    /// Resets `replica_store`, `wire_decoder`, `scene`, `rects`, and `published_view` when
    /// attaching, replacing, or detaching an app/pair or recovering from wire corruption.
    pub(crate) fn reset_for_app_change(&mut self) {
        Self::reset_replica_and_state(&mut self.replica_store, &mut self.state);
    }

    #[inline]
    pub(crate) fn active_store(&self) -> &NodeStore {
        self.app
            .as_ref()
            .and_then(|a| a.direct_store())
            .unwrap_or(&self.replica_store)
    }

    /// The active store, which `ResourceStore` publishing it borrows, and the disjoint state.
    #[inline]
    pub(crate) fn split_store_and_state(
        &mut self,
    ) -> (&NodeStore, PublishedResources, &mut SurfaceState) {
        match self.app.as_ref().and_then(|a| a.direct_store()) {
            Some(store) => (
                store,
                PublishedResources::App(store.instance_id(), store.resources()),
                &mut self.state,
            ),
            None => (
                &self.replica_store,
                PublishedResources::Replica(self.replica_store.instance_id()),
                &mut self.state,
            ),
        }
    }

    /// `true` while every pointer in `published_view` (and its resource source) still matches
    /// the active store.
    pub(crate) fn published_view_is_current(&mut self) -> bool {
        let (store, resources, state) = self.split_store_and_state();
        state.published_view_matches_store(store, resources)
    }

    /// Resources of the published view; `None` while invalidated.
    #[inline]
    pub(crate) fn published_resources(&self) -> Option<&ResourceStore> {
        match self.state.published_resources {
            PublishedResources::None => None,
            PublishedResources::Replica(_) => Some(self.replica_store.resources()),
            // SAFETY: Set by `publish_scene` from the attached app's boxed store; any app detach,
            // swap, or store move invalidates the view (`published_view_is_current`) first.
            PublishedResources::App(_, p) => Some(unsafe { &*p }),
        }
    }

    #[inline]
    pub(crate) fn split_store_mut_and_state(&mut self) -> (&mut NodeStore, &mut SurfaceState) {
        let store = self
            .app
            .as_mut()
            .and_then(|a| a.direct_store_mut())
            .unwrap_or(&mut self.replica_store);
        (store, &mut self.state)
    }

    pub(crate) fn record_changes(dst: &mut ChangeSet, has_changes: &mut bool, src: &ChangeSet) {
        if !*has_changes {
            dst.copy_from(src);
            *has_changes = true;
        } else {
            dst.merge_from(src);
        }
    }

    pub(crate) fn apply_wire_into(
        replica_store: &mut NodeStore,
        state: &mut SurfaceState,
        bytes: &[u8],
        is_keyframe: bool,
        count_wire_bytes: bool,
        has_changes: &mut bool,
    ) -> Result<(), RuntimeError> {
        let (frame_num, _ops) = WireDecoder::validate_header(bytes)
            .map_err(|e| RuntimeError::WireDecode(e.to_string()))?;
        let had_live_nodes =
            replica_store.stats().live_nodes > 0 || state.metrics.live_nodes > 0;
        if (is_keyframe || frame_num == 1) && state.has_replica_state {
            if had_live_nodes {
                state.intrinsic_size_dirty = true;
            }
            Self::reset_replica_and_state(replica_store, state);
            state.merged_changes.copy_from(&state.empty_changes);
            *has_changes = false;
        } else {
            state.invalidate_published_view();
        }
        let apply_res = {
            let mut tx = replica_store.tx();
            let res = state.wire_decoder.apply(&mut tx, bytes);
            if res.is_ok() {
                tx.commit_into(&mut state.wire_changes);
            }
            res
        };
        if let Err(err) = apply_res {
            // Discard mid-frame partial mutations immediately so `replica_store` and
            // `LaidOutScene` stay synchronized across `submit_nv02`, `AppFrame::Wire`, and pair.
            if had_live_nodes {
                state.intrinsic_size_dirty = true;
            }
            Self::reset_replica_and_state(replica_store, state);
            state.merged_changes.copy_from(&state.empty_changes);
            *has_changes = false;
            state.needs_publish = true;
            return Err(RuntimeError::WireDecode(err.to_string()));
        }
        state.has_replica_state = true;
        if count_wire_bytes {
            state.metrics.wire_bytes_rx = state
                .metrics
                .wire_bytes_rx
                .saturating_add(bytes.len() as u64);
        }
        Self::record_changes(&mut state.merged_changes, has_changes, &state.wire_changes);
        state.needs_publish = true;
        Ok(())
    }

    fn reset_replica_and_state(replica_store: &mut NodeStore, state: &mut SurfaceState) {
        state.reset_scene_epoch();
        state.app_clock.reset();
        state.headless_focused = None;
        state.metrics.live_nodes = 0;
        state.wire_decoder = WireDecoder::default();
        state.has_replica_state = false;
        *replica_store = NodeStore::replica();
        replica_store.set_realization_order(state.realization_order.clone());
    }

    fn apply_wire_bytes(
        &mut self,
        bytes: &[u8],
        is_keyframe: bool,
        count_wire_bytes: bool,
        has_changes: &mut bool,
    ) -> Result<(), RuntimeError> {
        Self::apply_wire_into(
            &mut self.replica_store,
            &mut self.state,
            bytes,
            is_keyframe,
            count_wire_bytes,
            has_changes,
        )
    }

    /// Runs up to `MAX_RENDER_PUMPS` synchronous `render_frame -> poll_async_work` pumps on the
    /// attached app, recording mutations into `self.state.merged_changes`. Returns `true` when
    /// this call recorded at least one `Direct` or non-empty `Wire` mutation.
    pub(crate) fn pump_app_renders(
        &mut self,
        next_frame: FrameId,
        has_changes: &mut bool,
    ) -> Result<bool, RuntimeError> {
        let mut pumps = 0usize;
        let mut produced_changes = false;
        while self.state.needs_render && pumps < MAX_RENDER_PUMPS {
            let Some(ref mut app) = self.app else {
                self.state.needs_render = false;
                break;
            };
            self.state.needs_render = false;
            pumps += 1;
            let has_direct_store = app.direct_store().is_some();
            let t_rec = Timer::start();
            match app.render_frame(next_frame) {
                AppFrame::Clean => {
                    self.state.metrics.reconcile_us = t_rec.elapsed_us();
                }
                AppFrame::Direct { changes } => {
                    self.state.metrics.reconcile_us = t_rec.elapsed_us();
                    if !has_direct_store {
                        return Err(RuntimeError::InvalidArg(
                            "AppFrame::Direct returned by app without direct_store()",
                        ));
                    }
                    Self::record_changes(&mut self.state.merged_changes, has_changes, changes);
                    produced_changes = true;
                    self.state.needs_publish = true;
                }
                AppFrame::Wire(bytes) => {
                    self.state.metrics.reconcile_us = t_rec.elapsed_us();
                    if !bytes.is_empty() {
                        Self::apply_wire_into(
                            &mut self.replica_store,
                            &mut self.state,
                            bytes,
                            false,
                            true,
                            has_changes,
                        )?;
                        produced_changes = true;
                    }
                }
            }
            if app.poll_async_work() {
                self.state.needs_render = true;
            }
        }
        if pumps > 0 {
            let _ = self.refresh_app_demand();
        }
        Ok(produced_changes)
    }

    pub(crate) fn commit_and_publish(&mut self, has_changes: bool, now_ms: Option<u64>) {
        let (store, resources, state) = self.split_store_and_state();
        if state.scene.is_none() {
            state.frame_id = state.frame_id.next();
            state.metrics.frame_id = state.frame_id.raw();
            state.needs_publish = false;
            return;
        }
        state.invalidate_published_view();
        state.frame_id = state.frame_id.next();
        state.adopt_store(store);
        // Clean ticks commit the empty change set: wheel / physics scrolling since the last tick
        // re-resolves anchored overlays inside `commit_frame` exactly once.
        let changes = if has_changes {
            std::mem::take(&mut state.merged_changes)
        } else {
            std::mem::take(&mut state.empty_changes)
        };
        let t_lay = Timer::start();
        let outcome = state
            .scene
            .as_mut()
            .expect("checked scene.is_some()")
            .commit_frame(store, &changes);
        state.metrics.layout_us = t_lay.elapsed_us();
        let layout_flags = if outcome.scroll_only_anchor_update {
            NV_LAYOUT_FLAG_SCROLL_ONLY
        } else {
            0
        };
        state.publish_scene(
            store,
            resources,
            &changes,
            outcome.layout_ran,
            layout_flags,
            now_ms,
        );
        if has_changes {
            state.merged_changes = changes;
        } else {
            state.empty_changes = changes;
        }
    }

    fn reset_pair_replica(&mut self, has_changes: &mut bool) {
        if self.replica_store.stats().live_nodes > 0 || self.state.metrics.live_nodes > 0 {
            self.state.intrinsic_size_dirty = true;
        }
        self.reset_for_app_change();
        self.state
            .merged_changes
            .copy_from(&self.state.empty_changes);
        *has_changes = false;
        self.state.needs_publish = true;
    }

    /// Drains bounded paired wire events, delegating resync rules to `WireResyncState` across
    /// reconnects, queue overflows, and mid-frame/multi-frame decode failures without aborting `tick()`.
    pub(crate) fn drain_pair_frames(&mut self, has_changes: &mut bool) -> (bool, bool) {
        let (mut drained, mut armed_ack) = (0usize, false);
        while drained < MAX_PAIR_FRAMES_PER_TICK {
            let Some(ev) = self.pair.as_ref().and_then(PairSession::try_recv_event) else { break; };
            drained += 1;
            match ev {
                PairInboundEvent::SessionStarted { session_id, reconnected } => {
                    let vp = self.state.scene.as_ref().map(|s| s.viewport());
                    if let Some(ref mut pair) = self.pair {
                        pair.on_session_started(session_id, reconnected, self.state.has_replica_state);
                        if let Some(viewport) = vp {
                            pair.send_viewport_layout(viewport);
                        }
                    }
                }
                PairInboundEvent::Overflowed { session_id } => {
                    self.reset_pair_replica(has_changes);
                    if let Some(ref mut pair) = self.pair { pair.on_overflowed(session_id); }
                }
                PairInboundEvent::Keyframe { session_id, sequence, payload } => {
                    if payload.is_empty() { continue; }
                    match self.apply_wire_bytes(&payload, true, false, has_changes) {
                        Ok(()) => if let Some(ref mut pair) = self.pair {
                            pair.mark_keyframe_applied();
                            pair.arm_frame_ack(session_id, sequence);
                            armed_ack = true;
                        },
                        Err(_) => {
                            self.reset_pair_replica(has_changes);
                            if let Some(ref mut pair) = self.pair { pair.on_decode_error(session_id, sequence); }
                        }
                    }
                }
                PairInboundEvent::DispatchOutcome {
                    session_id,
                    event_sequence,
                    outcome,
                } => {
                    if let Some(ref mut pair) = self.pair {
                        pair.queue_dispatch_outcome(session_id, event_sequence, outcome);
                    }
                }
                PairInboundEvent::Delta { session_id, sequence, payload } => {
                    if payload.is_empty() { continue; }
                    let is_frame1 = WireDecoder::validate_header(&payload).is_ok_and(|(n, _)| n == 1);
                    if !self.pair.as_ref().is_none_or(|p| p.should_apply(false, is_frame1)) { continue; }
                    match self.apply_wire_bytes(&payload, false, false, has_changes) {
                        Ok(()) => if let Some(ref mut pair) = self.pair {
                            if is_frame1 { pair.mark_keyframe_applied(); }
                            pair.arm_frame_ack(session_id, sequence);
                            armed_ack = true;
                        },
                        Err(_) => {
                            self.reset_pair_replica(has_changes);
                            if let Some(ref mut pair) = self.pair { pair.on_decode_error(session_id, sequence); }
                        }
                    }
                }
            }
        }
        let follow_up = self.pair.as_mut().is_some_and(|pair| {
            pair.sync_metrics(&mut self.state.metrics);
            pair.pending_inbound() != 0
        });
        (follow_up, armed_ack)
    }

    pub(crate) fn submit_nv02(&mut self, bytes: &[u8]) -> Result<(bool, bool), RuntimeError> {
        if self.app.is_some() {
            return Err(RuntimeError::InvalidArg(
                "cannot submit NV02 wire frames while an app is attached",
            ));
        }
        if self.pair.is_some() {
            return Err(RuntimeError::InvalidArg(
                "cannot submit NV02 wire frames while a pair session is attached",
            ));
        }
        if bytes.is_empty() {
            return Ok((false, false));
        }
        let mut has_changes = false;
        self.apply_wire_bytes(bytes, false, true, &mut has_changes)?;
        let now_ms = self.state.host_now_ms();
        if has_changes {
            self.state.tick_hooks.refresh_active_with_store(
                &self.replica_store,
                &self.state.merged_changes,
                now_ms,
            );
        }
        let layout_invalidated = self.state.intrinsic_size_dirty
            || (has_changes && changes_affect_layout(&self.state.merged_changes));
        self.state.intrinsic_size_dirty = false;
        self.commit_and_publish(has_changes, None);
        let needs_wake = has_changes
            && (!self.state.tick_hooks.next_demand(now_ms).is_idle()
                || self.state.tick_hooks.has_pending_wakes());
        Ok((layout_invalidated, needs_wake))
    }

    /// Atomically decodes a pre-validated Frame-0 `NV02` keyframe payload into a staging
    /// `NodeStore`, verifies `expected_nodes`, and ONLY swaps/publishes on success so any failure
    /// preserves the prior live scene intact.
    pub(crate) fn boot_validated_frame0(
        &mut self,
        payload: &[u8],
        expected_nodes: usize,
    ) -> Result<(), RuntimeError> {
        if self.app.is_some() {
            return Err(RuntimeError::InvalidArg(
                "cannot boot frame0 while an app is attached",
            ));
        }
        if self.pair.is_some() {
            return Err(RuntimeError::InvalidArg(
                "cannot boot frame0 while a pair session is attached",
            ));
        }
        let mut staging = NodeStore::replica();
        staging.set_realization_order(self.state.realization_order.clone());
        let mut decoder = WireDecoder::default();
        let mut changes = ChangeSet::default();
        let decode_res = {
            let mut tx = staging.tx();
            let res = decoder.apply(&mut tx, payload);
            if res.is_ok() {
                tx.commit_into(&mut changes);
            }
            res
        };
        if decode_res.is_err() {
            return Err(RuntimeError::NotFound("frame0.nv02 NV02 decode failed"));
        }
        if staging.stats().live_nodes != expected_nodes {
            return Err(RuntimeError::NotFound("frame0.nv02 node_count mismatch"));
        }
        self.state.reset_scene_epoch();
        self.replica_store = staging;
        self.state.wire_decoder = decoder;
        self.state.has_replica_state = true;
        self.state.merged_changes.copy_from(&changes);
        let now_ms = self.state.host_now_ms();
        self.state.tick_hooks.refresh_active_with_store(
            &self.replica_store,
            &self.state.merged_changes,
            now_ms,
        );
        self.state.needs_publish = true;
        self.commit_and_publish(true, None);
        Ok(())
    }
}

#[inline]
pub(crate) fn layout_rect_to_abi(r: LayoutRect) -> NvLayoutRect {
    NvLayoutRect {
        x: r.x,
        y: r.y,
        width: r.width,
        height: r.height,
    }
}
