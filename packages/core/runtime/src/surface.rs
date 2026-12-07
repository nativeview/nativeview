//! Core [`SurfaceRuntime`] facade: owner-thread affinity, panic/unwind invalidation,
//! reader/writer scene lock guards, and safe Rust / shared FFI operations.

use std::sync::atomic::Ordering;
use std::sync::Arc;

use nativeview_abi::{Key64, MemoryPressureLevel, NvRuntimeMetrics, NvSceneView, SurfaceId};
use nativeview_engine::Viewport;
use nativeview_resources::{MemoryPressureHub, MemoryTrimReport};
use nativeview_layout::{
    DynLayoutEngine, FocusMove, FocusTraversalOutcome, FocusTraversalPolicy, FocusTraverseFlags,
};
use nativeview_store::{ChangeSet, NodeId, ResourceId};
use nativeview_tables::tables::{Overflow, Scroll, Visual};

use crate::app::RuntimeApp;
use crate::builder::{RuntimeBuilder, RuntimeError};
use crate::direct::unbind_and_drop_app_with_direct;
use crate::pair::{PairSession, WIRE_PAIRING_SUPPORTED};
use crate::state::RuntimeInner;
use crate::control_block::SurfaceRuntimeCore;
use crate::wake::{WakeBridge, WakeCallback};

/// RAII read guard returned by [`SurfaceRuntime::acquire_scene`].
///
/// Guarantees that the zero-copy [`NvSceneView`] pointers stay valid and immutable until
/// this guard is dropped.
pub struct SceneReadGuard<'a> {
    runtime: &'a SurfaceRuntime,
    view: NvSceneView,
    /// `view`'s fact table, resolved lazily once on first `facts()` read.
    facts: std::cell::OnceCell<
        Result<crate::scene_fact_reader::ResolvedFacts, crate::scene_fact_reader::SceneFactError>,
    >,
}

impl<'a> SceneReadGuard<'a> {
    /// Borrows the zero-copy [`NvSceneView`] locked for this guard's lifetime.
    #[inline]
    pub fn view(&self) -> &NvSceneView {
        &self.view
    }

    #[inline]
    pub(crate) fn resolved_facts(
        &self,
    ) -> &Result<crate::scene_fact_reader::ResolvedFacts, crate::scene_fact_reader::SceneFactError> {
        self.facts.get_or_init(|| {
            // SAFETY: `self` holds the scene reader lock, so every published table and slab is readable.
            unsafe { crate::scene_fact_reader::ResolvedFacts::resolve(&self.view) }
        })
    }

    /// Kind and canonical payload bytes of published resource `id` (`None` when stale).
    pub fn resource_payload(&self, id: ResourceId) -> Option<(Key64, &[u8])> {
        // SAFETY: `self` holds a scene reader lock for the returned borrow's lifetime.
        unsafe { self.runtime.published_resource(id) }
    }
}

impl Drop for SceneReadGuard<'_> {
    fn drop(&mut self) {
        let _ = self.runtime.release_scene_read();
    }
}

/// Framework-agnostic per-surface host runtime.
///
/// # Threading Contract
/// - **Owner-thread only**: mutating, layout, and app/pairing operations (`attach_app`,
///   `detach_app`, `pair_connect`, `pair_disconnect`, `add_tick_hook`, `set_viewport`,
///   `swap_layout_engine`, `set_paragraph_measurer`, `set_props`, `drain_emitted_events`,
///   `snapshot_state`, `restore_state`, `submit_nv02`, `tick`, `dispatch_events`, `apply_hot_patch`,
///   `hit_test`, `hit_test_interaction`, `scroll_by`, and FFI `destroy`) MUST execute on the
///   thread that created the runtime. Cross-thread calls fail with [`RuntimeError::InvalidArg`].
/// - **Cross-thread safe**: `acquire_scene` / `scene_acquire` (+ `resource_payload` while it is
///   held), `scene_release`, `metrics`, `notify_memory_pressure`, `memory_pressure_hub`,
///   `layout_engine_name`, `pair_is_connected`, `set_wake_callback`, `clear_wake_callback`, and
///   [`WakeBridge::trigger`].
pub struct SurfaceRuntime {
    pub(crate) core: Arc<SurfaceRuntimeCore>,
}

impl Drop for SurfaceRuntime {
    fn drop(&mut self) {
        // Mark closing and clear host callbacks immediately even if a concurrent
        // `RuntimeModule::reload` transiently holds an upgraded `Arc<SurfaceRuntimeCore>`.
        self.core.destroyed.store(true, Ordering::Release);
        self.core.wake.clear_sink();
        self.core.intrinsic_size.clear();
        self.core.host_router.shutdown();
        self.core.pair_connected.store(false, Ordering::Release);
    }
}

impl SurfaceRuntime {
    /// Creates a default [`SurfaceRuntime`] for `surface_id` and initial `viewport`.
    pub fn new(surface_id: SurfaceId, viewport: Viewport) -> Self {
        RuntimeBuilder::new()
            .surface_id(surface_id)
            .viewport(viewport)
            .build()
    }

    #[inline]
    pub(crate) fn check_owner_thread(&self) -> Result<(), RuntimeError> {
        self.core.check_owner_thread()
    }

    #[inline]
    pub(crate) fn check_not_poisoned(&self) -> Result<(), RuntimeError> {
        self.core.check_not_poisoned()
    }

    /// Acquires the exclusive write lock, verifies owner-thread affinity and poison state, defers
    /// synchronous host wake callbacks until strictly after unlock, and structurally invalidates
    /// `published_view` on any panic, error, or store pointer drift.
    pub(crate) fn with_write<T>(
        &self,
        f: impl FnOnce(&mut RuntimeInner) -> Result<T, RuntimeError>,
    ) -> Result<T, RuntimeError> {
        self.core.with_write(f)
    }

    /// Borrows the cross-thread [`WakeBridge`] driving host redraw notifications.
    #[inline]
    pub fn wake_bridge(&self) -> &Arc<WakeBridge> {
        &self.core.wake
    }

    /// Installs a coalesced wake callback invoked when the runtime schedules new work.
    pub fn set_wake_callback(&self, cb: WakeCallback) {
        self.core.wake.set_sink(cb);
    }

    /// Clears the installed wake callback, synchronizing with any in-flight call.
    pub fn clear_wake_callback(&self) {
        self.core.wake.clear_sink();
    }

    /// Returns the [`MemoryPressureHub`] bound to this surface (defaults to
    /// [`MemoryPressureHub::global`]).
    #[inline]
    pub fn memory_pressure_hub(&self) -> &Arc<MemoryPressureHub> {
        &self.core.memory_pressure
    }

    /// Broadcasts OS memory pressure `level` to this surface's [`MemoryPressureHub`] (any thread).
    pub fn notify_memory_pressure(
        &self,
        level: MemoryPressureLevel,
    ) -> Result<MemoryTrimReport, RuntimeError> {
        self.check_not_poisoned()?;
        let hub = Arc::clone(&self.core.memory_pressure);
        Ok(hub.notify(level))
    }

    /// Attaches a [`RuntimeApp`] to this surface, replacing any prior app or pairing session.
    pub fn attach_app(&mut self, app: Box<dyn RuntimeApp>) -> Result<(), RuntimeError> {
        self.attach_app_shared(app)
    }

    /// Connects this surface as a thin client to a live `nv pair` / `nativeview-wire` server,
    /// replacing any local app or previous pairing.
    pub fn pair_connect(&mut self, uri: &str, token: &str) -> Result<(), RuntimeError> {
        self.pair_connect_shared(uri, token)
    }

    pub(crate) fn pair_connect_shared(&self, uri: &str, token: &str) -> Result<(), RuntimeError> {
        if !WIRE_PAIRING_SUPPORTED {
            self.check_not_poisoned()?;
            self.check_owner_thread()?;
            return Err(RuntimeError::Unsupported(
                "nativeview-runtime built without wire pairing support",
            ));
        }
        // Validate URI/token/cert pin up front BEFORE mutating or disconnecting any live session.
        self.check_not_poisoned()?;
        self.check_owner_thread()?;
        let mut validated = Some(PairSession::validate_and_parse(uri, token)?);
        let (was_non_empty, old_pair, old_app, old_binding, old_direct) = self.with_write(|inner| {
            let was_non_empty = inner.has_non_empty_scene();
            if let Some(existing) = inner.pair.take() {
                existing.disable_wake();
                inner.reset_for_app_change();
                inner.state.needs_render = false;
                inner.state.needs_publish = false;
                inner.state.metrics.pair_connected = 0;
                return Ok((was_non_empty, Some(existing), None, None, None));
            }
            let Some(parsed) = validated.take() else {
                return Err(RuntimeError::InvalidArg("invalid pairing URI"));
            };
            self.core.pair_connected.store(false, Ordering::Release);
            let _ = self.core.wake.take_pending();
            let session = PairSession::spawn_parsed(
                parsed,
                self.core.surface_id,
                Arc::clone(&self.core.wake),
                Arc::clone(&self.core.pair_connected),
            )?;
            let old_app = inner.app.take();
            let old_binding = inner.host_binding.take();
            let old_direct = inner.direct_binding.take();
            drop(inner.module_attachment.take());
            inner.state.active_host_owner_tag = 0;
            inner.reset_for_app_change();
            inner.state.needs_render = false;
            inner.state.needs_publish = false;
            inner.state.metrics.pair_connected = 0;
            inner.pair = Some(session);
            Ok((was_non_empty, None, old_app, old_binding, old_direct))
        })?;
        unbind_and_drop_app_with_direct(
            old_app,
            old_binding,
            old_direct,
            &self.core.host_router,
        );
        if let Some(mut old) = old_pair {
            old.shutdown();
            self.core.pair_connected.store(false, Ordering::Release);
            let _ = self.core.wake.take_pending();
            let Some(parsed) = validated.take() else {
                return Err(RuntimeError::InvalidArg("invalid pairing URI"));
            };
            self.with_write(|inner| {
                let session = PairSession::spawn_parsed(
                    parsed,
                    self.core.surface_id,
                    Arc::clone(&self.core.wake),
                    Arc::clone(&self.core.pair_connected),
                )?;
                inner.pair = Some(session);
                Ok(())
            })?;
        }
        if was_non_empty {
            self.core.intrinsic_size.notify();
        }
        Ok(())
    }

    /// Disconnects any active embedded `nativeview-wire` pairing session and invalidates its scene view.
    pub fn pair_disconnect(&mut self) -> Result<(), RuntimeError> {
        self.pair_disconnect_shared()
    }

    pub(crate) fn pair_disconnect_shared(&self) -> Result<(), RuntimeError> {
        if !WIRE_PAIRING_SUPPORTED {
            self.check_not_poisoned()?;
            self.check_owner_thread()?;
            return Err(RuntimeError::Unsupported(
                "nativeview-runtime built without wire pairing support",
            ));
        }
        let (was_non_empty, old_pair) = self.with_write(|inner| {
            let old_pair = inner.pair.take();
            inner.state.metrics.pair_connected = 0;
            let was_non_empty = if let Some(ref pair) = old_pair {
                pair.disable_wake();
                let had_scene = inner.has_non_empty_scene();
                inner.reset_for_app_change();
                inner.state.needs_render = false;
                inner.state.needs_publish = false;
                had_scene
            } else {
                false
            };
            Ok((was_non_empty, old_pair))
        })?;
        if let Some(mut pair) = old_pair {
            pair.shutdown();
            self.core.pair_connected.store(false, Ordering::Release);
            let _ = self.core.wake.take_pending();
        }
        if was_non_empty {
            self.core.intrinsic_size.notify();
        }
        Ok(())
    }

    /// Returns whether an embedded pairing session is currently connected (cross-thread safe).
    #[inline]
    pub fn pair_is_connected(&self) -> bool {
        if self.core.poisoned.load(Ordering::Acquire) || self.core.is_destroyed() {
            return false;
        }
        self.core.pair_connected.load(Ordering::Acquire)
    }

    /// Detaches and drops the currently attached app, clearing its scene and direct bindings.
    pub fn detach_app(&mut self) -> Result<(), RuntimeError> {
        self.detach_app_shared()
    }

    pub(crate) fn detach_app_shared(&self) -> Result<(), RuntimeError> {
        let (was_non_empty, old_app, old_binding, old_direct, old_attachment) =
            self.with_write(|inner| {
                let was_non_empty = inner.app.is_some() && inner.has_non_empty_scene();
                let old_app = inner.app.take();
                let old_binding = inner.host_binding.take();
                let old_direct = inner.direct_binding.take();
                let old_attachment = inner.module_attachment.take();
                if old_app.is_some() {
                    inner.state.active_host_owner_tag = 0;
                    inner.reset_for_app_change();
                    inner.state.needs_render = false;
                    inner.state.needs_publish = false;
                }
                Ok((was_non_empty, old_app, old_binding, old_direct, old_attachment))
            })?;
        drop(old_attachment);
        unbind_and_drop_app_with_direct(
            old_app,
            old_binding,
            old_direct,
            &self.core.host_router,
        );
        if was_non_empty {
            self.core.intrinsic_size.notify();
        }
        Ok(())
    }

    /// Updates the surface [`Viewport`], returning `true` if dimensions or scale changed.
    pub fn set_viewport(&mut self, viewport: Viewport) -> Result<bool, RuntimeError> {
        self.set_viewport_shared(viewport)
    }

    pub(crate) fn set_viewport_shared(&self, viewport: Viewport) -> Result<bool, RuntimeError> {
        if !viewport.width.is_finite()
            || viewport.width <= 0.0
            || !viewport.height.is_finite()
            || viewport.height <= 0.0
            || !viewport.scale_factor.is_finite()
            || viewport.scale_factor <= 0.0
        {
            return Err(RuntimeError::InvalidArg(
                "viewport dimensions and scale_factor must be finite and > 0",
            ));
        }
        self.with_write(|inner| {
            let Some(scene) = inner.state.scene.as_mut() else {
                return Ok(false);
            };
            let changed = scene.set_viewport(viewport);
            if changed {
                inner.state.needs_publish = true;
                if let Some(ref pair) = inner.pair {
                    pair.send_viewport_layout(viewport);
                }
            }
            Ok(changed)
        })
    }

    /// Replaces the active [`DynLayoutEngine`] and republishes the laid-out scene.
    pub fn swap_layout_engine(&mut self, engine: DynLayoutEngine) -> Result<(), RuntimeError> {
        self.with_write(|inner| {
            let (store, resources, state) = inner.split_store_and_state();
            if state.scene.is_none() {
                return Err(RuntimeError::Unsupported(
                    "headless surface has no layout engine",
                ));
            }
            state.invalidate_published_view();
            state.adopt_store(store);
            let scene = state.scene.as_mut().expect("checked scene.is_some()");
            scene.replace_layout_engine(engine);
            state.layout_engine_name = scene.layout_engine_name();
            state.frame_id = state.frame_id.next();
            let mut full = ChangeSet::default();
            full.created.extend(store.live_nodes());
            let laid_out = scene.commit_frame(store, &full).layout_ran;
            state.publish_scene(store, resources, &full, laid_out, 0, None);
            Ok(())
        })?;
        self.core.intrinsic_size.notify();
        Ok(())
    }

    /// Returns the static name of the active layout engine (cross-thread safe).
    pub fn layout_engine_name(&self) -> Result<&'static str, RuntimeError> {
        self.check_not_poisoned()?;
        let _guard = self.core.lock.read_guard().ok_or(RuntimeError::SceneBusy)?;
        // SAFETY: Reader lock held for `_guard`'s lifetime; reads cached `&'static str` only
        // without touching `!Sync` `StoreLayoutEngine`.
        Ok(unsafe { &*self.core.inner.get() }.state.layout_engine_name)
    }

    /// Decodes and applies an `NV02` wire frame directly onto the runtime's scene store.
    pub fn submit_nv02(&mut self, bytes: &[u8]) -> Result<(), RuntimeError> {
        self.submit_nv02_shared(bytes)
    }

    pub(crate) fn submit_nv02_shared(&self, bytes: &[u8]) -> Result<(), RuntimeError> {
        let (layout_invalidated, needs_wake) = self.with_write(|inner| inner.submit_nv02(bytes))?;
        if layout_invalidated {
            self.core.intrinsic_size.notify();
        }
        if needs_wake {
            self.core.wake.trigger();
        }
        Ok(())
    }

    /// Runs an owner-thread app mutation `f`; when it reports a change, schedules a re-render
    /// and wakes the host so the next `tick` renders it (no mutation outside `tick` stalls).
    pub(crate) fn render_if_changed(
        &self,
        f: impl FnOnce(&mut RuntimeInner) -> Result<bool, RuntimeError>,
    ) -> Result<bool, RuntimeError> {
        let changed = self.with_write(|inner| {
            let changed = f(inner)?;
            inner.state.needs_render |= changed;
            Ok(changed)
        })?;
        if changed {
            self.core.wake.trigger();
        }
        Ok(changed)
    }

    fn hit_test_query(
        &self,
        x: f32,
        y: f32,
        accepts: impl Fn(&nativeview_layout::LaidOutScene<DynLayoutEngine>, &nativeview_store::NodeStore, NodeId) -> bool,
    ) -> Result<Option<NodeId>, RuntimeError> {
        self.check_not_poisoned()?;
        self.check_owner_thread()?;
        let _guard = self.core.lock.hit_read_guard().ok_or(RuntimeError::SceneBusy)?;
        // SAFETY: Owner-thread affinity protects `!Send`/`!Sync` `RuntimeApp::direct_store` and
        // `StoreLayoutEngine`, and `_guard` serializes `stacking_cache` against concurrent writers.
        let inner = unsafe { &*self.core.inner.get() };
        let store = inner.active_store();
        let (ov, buf) = (&inner.state.publish_overrides, &inner.state.override_buffers);
        let rects = buf.rects_active();
        Ok(inner.state.scene.as_ref().and_then(|s| {
            if rects || ov.has_transform_overrides() {
                s.hit_test_where_with_overrides(store, x, y, rects, |id, b| ov.resolve_transform(id, b), |id, b| buf.resolve_rect(id, b), |id| accepts(s, store, id))
            } else {
                s.hit_test_where(store, x, y, |id| accepts(s, store, id))
            }
        }))
    }

    /// Hit-tests the deepest pointer-eligible node at logical coordinates `(x, y)`.
    pub fn hit_test(&self, x: f32, y: f32) -> Result<Option<NodeId>, RuntimeError> {
        self.hit_test_query(x, y, |_, store, id| nativeview_layout::LaidOutScene::<DynLayoutEngine>::is_event_target(store, id))
    }

    /// The deepest painted node at `(x, y)`: the press hit of the top-layer policy.
    pub fn hit_test_painted(&self, x: f32, y: f32) -> Result<Option<NodeId>, RuntimeError> {
        self.hit_test_query(x, y, |_, _, _| true)
    }

    /// Hit-tests the deepest interactive node at logical coordinates `(x, y)`.
    pub fn hit_test_interaction(&self, x: f32, y: f32) -> Result<Option<NodeId>, RuntimeError> {
        self.hit_test_query(x, y, |s, store, id| s.is_interaction_target(store, id))
    }

    /// Scrolls `node_id` by logical delta `(dx, dy)` and returns the clamped `(scroll_x, scroll_y)`.
    pub fn scroll_by(
        &mut self,
        node_id: NodeId,
        dx: f32,
        dy: f32,
    ) -> Result<(f32, f32), RuntimeError> {
        self.scroll_by_shared(node_id, dx, dy)
    }

    pub(crate) fn scroll_by_shared(
        &self,
        node_id: NodeId,
        dx: f32,
        dy: f32,
    ) -> Result<(f32, f32), RuntimeError> {
        if !dx.is_finite() || !dy.is_finite() {
            return Err(RuntimeError::InvalidArg("scroll deltas must be finite"));
        }
        self.with_write(|inner| {
            let (store, _, state) = inner.split_store_and_state();
            let Some(scene) = state.scene.as_mut() else {
                return Err(RuntimeError::NotFound(
                    "headless surface has no scroll containers",
                ));
            };
            let id = node_id;
            if !store.is_live(id) {
                return Err(RuntimeError::NotFound("scroll target node is not live"));
            }
            let is_scrollable = store.has::<Scroll>(id)
                || scene.scroll_offsets().contains(node_id)
                || store.try_row::<Visual>(id).is_some_and(|v| {
                    matches!(v.overflow_x(), Overflow::Scroll | Overflow::Auto)
                        || matches!(v.overflow_y(), Overflow::Scroll | Overflow::Auto)
                });
            if !is_scrollable {
                return Err(RuntimeError::NotFound(
                    "target node is not a scroll container",
                ));
            }
            let (x, y, changed) = scene.apply_scroll_delta(store, id, dx, dy);
            let active_physics = scene.has_active_scroll_physics();
            state.needs_publish |= changed;
            Ok((x, y, changed || active_physics))
        })
        .map(|(x, y, should_wake)| {
            if should_wake {
                self.core.wake.trigger();
            }
            (x, y)
        })
    }

    /// Installs a custom [`FocusTraversalPolicy`] on this surface's scene (no-op on headless
    /// surfaces).
    pub fn set_focus_traversal_policy(
        &mut self,
        policy: Box<dyn FocusTraversalPolicy>,
    ) -> Result<(), RuntimeError> {
        self.with_write(|inner| {
            if let Some(scene) = inner.state.scene.as_mut() {
                scene.set_focus_traversal_policy(policy);
            }
            Ok(())
        })
    }

    /// Runs the surface's [`FocusTraversalPolicy`] for `(current, direction, flags)`.
    /// Headless surfaces cleanly return [`FocusTraversalOutcome::default()`].
    pub fn traverse_focus(
        &mut self,
        current: Option<NodeId>,
        direction: FocusMove,
        flags: FocusTraverseFlags,
    ) -> Result<FocusTraversalOutcome, RuntimeError> {
        self.traverse_focus_shared(current, direction, flags)
    }

    pub(crate) fn traverse_focus_shared(
        &self,
        current: Option<NodeId>,
        direction: FocusMove,
        flags: FocusTraverseFlags,
    ) -> Result<FocusTraversalOutcome, RuntimeError> {
        let outcome = self.with_write(|inner| {
            let (store, _, state) = inner.split_store_and_state();
            let Some(scene) = state.scene.as_mut() else {
                return Ok(FocusTraversalOutcome::default());
            };
            let (ov, buf) = (&state.publish_overrides, &state.override_buffers);
            let outcome = if buf.rects_active() || ov.has_transform_overrides() {
                scene.traverse_focus_with_overrides(store, current, direction, flags, |id, b| ov.resolve_transform(id, b), |id, b| buf.resolve_rect(id, b))
            } else {
                scene.traverse_focus(store, current, direction, flags)
            };
            state.needs_publish |= outcome.scrolled;
            Ok(outcome)
        })?;
        if outcome.scrolled {
            self.core.wake.trigger();
        }
        Ok(outcome)
    }

    /// Releases one scene reader lock and, when it was the final reader, flushes any armed paired
    /// `FrameAck` while still excluding writers via a short internal `ReadGuard`.
    pub(crate) fn release_scene_read(&self) -> bool {
        match self.core.lock.release_read_for_ack() {
            crate::lock::SceneReleaseOutcome::Invalid => false,
            crate::lock::SceneReleaseOutcome::Released => true,
            crate::lock::SceneReleaseOutcome::LastReader(_guard) => {
                // SAFETY: `_guard` holds an internal reader lock excluding all writers.
                if let Some(pair) = unsafe { &*self.core.inner.get() }.pair.as_ref() {
                    pair.flush_pending_ack();
                }
                true
            }
        }
    }

    /// Acquires a zero-copy [`NvSceneView`] guarded by the surface's reader lock.
    pub fn acquire_scene(&self) -> Result<SceneReadGuard<'_>, RuntimeError> {
        self.check_not_poisoned()?;
        if !self.core.lock.try_acquire_read() {
            return Err(RuntimeError::SceneBusy);
        }
        // SAFETY: Reader lock held until `SceneReadGuard` drops.
        let view = unsafe { &*self.core.inner.get() }.state.published_view;
        Ok(SceneReadGuard {
            runtime: self,
            view,
            facts: std::cell::OnceCell::new(),
        })
    }

    /// Kind and canonical payload of `id` in the store `published_view` borrows.
    ///
    /// # Safety
    /// The caller holds a scene (or scene-bound internal) reader lock for the borrow's lifetime.
    pub(crate) unsafe fn published_resource(&self, id: ResourceId) -> Option<(Key64, &[u8])> {
        // SAFETY: The caller's reader lock excludes writers, so `inner` and the published
        // `ResourceStore` (set and cleared only under the write lock) are immutable.
        let resources = unsafe { &*self.core.inner.get() }.published_resources()?;
        Some((resources.kind(id)?, resources.payload_bytes(id)?))
    }

    /// Returns a snapshot of this runtime's [`NvRuntimeMetrics`] (cross-thread safe).
    pub fn metrics(&self) -> Result<NvRuntimeMetrics, RuntimeError> {
        self.check_not_poisoned()?;
        let _guard = self.core.lock.read_guard().ok_or(RuntimeError::SceneBusy)?;
        // SAFETY: `read_guard()` prevents concurrent writes to `inner` while `overlay_live_metrics`
        // reads `&self` atomics.
        let inner = unsafe { &*self.core.inner.get() };
        let mut m = inner.state.metrics;
        if let Some(pair) = inner.pair.as_ref() {
            pair.overlay_live_metrics(&mut m);
        } else {
            m.pair_connected = u32::from(self.pair_is_connected());
        }
        Ok(m)
    }

    /// Inbound pair frames dropped by bounded-queue overflow since `pair_connect` (cumulative
    /// across reconnects). Non-zero means an `Overflowed` resync sentinel was (or is being) queued.
    pub fn pair_dropped_inbound(&self) -> Result<u64, RuntimeError> {
        self.check_not_poisoned()?;
        let _guard = self.core.lock.read_guard().ok_or(RuntimeError::SceneBusy)?;
        // SAFETY: `read_guard()` prevents concurrent writes to `inner`; the counter is atomic.
        let inner = unsafe { &*self.core.inner.get() };
        Ok(inner.pair.as_ref().map_or(0, |pair| pair.dropped_inbound()))
    }

    /// Inbound pair items already queued for the next `tick()`. Unlike `wire_bytes_rx`, which
    /// counts frames when the socket reader routes them, this only counts items a `tick()` sees.
    pub fn pair_pending_inbound(&self) -> Result<usize, RuntimeError> {
        self.check_not_poisoned()?;
        let _guard = self.core.lock.read_guard().ok_or(RuntimeError::SceneBusy)?;
        // SAFETY: `read_guard()` prevents concurrent writes to `inner`; the queue length is atomic.
        let inner = unsafe { &*self.core.inner.get() };
        Ok(inner.pair.as_ref().map_or(0, |pair| pair.pending_inbound()))
    }
}
