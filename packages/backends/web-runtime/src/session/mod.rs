//! Cross-target Web shell session ([`WebAppSession`]), hot-reload dispatch (`HotReloadAction`,
//! feature `dev`), and canonical 0ms snapshot capture.

use std::sync::Arc;

use nativeview_abi::{
    xxh64, EventBatchBuf, EventFlags, FrameId, MemoryPressureLevel, SurfaceId, TimestampUs,
    ROOT_NODE_ID,
};
use nativeview_app::ReactiveRuntimeApp;
#[cfg(feature = "ssr")]
use nativeview_backend_web::{SsrDocumentOptions, SsrOutput, WebSnapshotPayload};
use nativeview_backend_web::{WebBackend, WebTableRegistry};
use nativeview_engine::ext::frame::FrameClock;
use nativeview_engine::{
    BackendError, FrameTickHook, FrameTickRegistry, FrameTiming, FrameWaker, SlotWaker,
    FrameDeadline, StoreBackend, TickDemand, TickHookId, TickPriority, Viewport, WakeBridge,
};
use nativeview_resources::{MemoryPressureHub, MemoryTrimReport};
use nativeview_store::{ChangeSet, NodeStore};
use nativeview_view::ReactiveSurface;

use crate::session_app::{ReactiveWebApp, WebSessionApp};
use crate::session_host::OwnedHostBridge;
use crate::wake::RafVsyncPacer;

pub mod app;
pub mod host_bridge;
#[cfg(feature = "dev")]
pub mod hot_reload;

/// Surface ID of the first (primary) app mounted into the page.
pub const DEFAULT_SURFACE_ID: SurfaceId = SurfaceId::ROOT;

/// Builds a `LayoutEvent::Layout` batch for `ROOT_NODE_ID` when `viewport` has finite positive dimensions.
pub(crate) fn viewport_layout_batch(sid: SurfaceId, vp: Viewport) -> Option<EventBatchBuf> {
    if !(vp.width.is_finite() && vp.height.is_finite() && vp.width > 0.0 && vp.height > 0.0) { return None; }
    let mut batch = EventBatchBuf::with_capacity(1, 0);
    batch.push_viewport(sid, TimestampUs::ZERO, vp.width, vp.height);
    Some(batch)
}

/// Result of one bounded [`WebAppSession::pump_async_work_with`] tick.
#[derive(Debug, Clone, Copy)]
pub struct AsyncPumpOutcome {
    /// Timing of the last rendered frame during this pump tick, if any work rendered.
    pub timing: Option<FrameTiming>,
    /// `true` when the per-tick pump cap (`MAX_PUMPS`) was reached while async work may still be
    /// pending; browser hosts must yield to paint and continue via a macrotask (`setTimeout(0)`).
    pub hit_cap: bool,
}

/// Optional host cleanup hook invoked before unbinding/dropping a [`WebAppSession`].
pub type SessionCleanupHook = Box<dyn FnMut(&mut WebBackend)>;

/// Cross-target session binding any [`WebSessionApp`] directly to a [`WebBackend`].
///
/// Runs identically in browser WASM (`web-dom-wasm`) and in host unit tests (`web-dom-mirror`).
pub struct WebAppSession {
    surface_id: SurfaceId,
    frame_id: FrameId,
    // Field order is load-bearing: `app` MUST drop before `host_bridge` (and `Drop` explicitly
    // unbinds `app` first) so the app never observes a dangling `host_ctx` pointer.
    pub(crate) app: Box<dyn WebSessionApp>,
    pub(crate) host_bridge: Option<Box<dyn OwnedHostBridge>>,
    pub(crate) on_unbind: Option<SessionCleanupHook>,
    pub(crate) backend: WebBackend,
    frame_clock: FrameClock,
    tick_wake_bridge: Arc<WakeBridge>,
    tick_hooks: FrameTickRegistry,
    reduced_motion: bool,
    /// When the app's own frame-clock work ([`WebSessionApp::tick`]) is due, on the tick clock.
    app_deadline: FrameDeadline,
    hook_changes: ChangeSet,
    pacer: RafVsyncPacer,
    #[cfg(feature = "dev")]
    pub(crate) devtools: nativeview_engine::devtools::DevToolsAgent,
}

impl Drop for WebAppSession {
    fn drop(&mut self) {
        self.pacer.cancel_all();
        self.tick_wake_bridge.clear_sink();
        self.unbind_host();
    }
}

impl WebAppSession {
    /// Hosts a reactive [`ReactiveRuntimeApp`] alongside its web table registrar.
    pub fn new_reactive(sid: SurfaceId, app: ReactiveRuntimeApp, register: fn(&mut WebTableRegistry), backend: WebBackend, vp: Viewport) -> Self {
        Self::with_app(sid, Box::new(ReactiveWebApp::new(app, register)), backend, vp)
    }

    /// Hosts a reactive [`ReactiveSurface`] wrapped in a default [`ReactiveRuntimeApp`].
    pub fn new_reactive_surface(sid: SurfaceId, surface: ReactiveSurface, register: fn(&mut WebTableRegistry), backend: WebBackend, vp: Viewport) -> Self {
        Self::new_reactive(sid, ReactiveRuntimeApp::new(surface), register, backend, vp)
    }

    /// Hosts any [`WebSessionApp`] implementation on `backend`.
    pub fn with_app(
        surface_id: SurfaceId,
        mut app: Box<dyn WebSessionApp>,
        mut backend: WebBackend,
        viewport: Viewport,
    ) -> Self {
        #[cfg(target_arch = "wasm32")]
        crate::wasm::view_host::install();
        app.register_web_systems(&mut backend);
        // Controls pick native leaves or their own drawing when they mount: report first.
        let _ = app.dispatch_host_events(&backend.host_environment_batch());
        backend.set_viewport(surface_id, viewport);
        app.apply_initial_viewport(surface_id, viewport);
        let tick_wake_bridge = Arc::new(WakeBridge::new());
        let wake_for_hooks = Arc::clone(&tick_wake_bridge);
        let tick_hooks = FrameTickRegistry::with_on_wake(Arc::new(move || {
            wake_for_hooks.trigger();
        }));
        Self {
            surface_id,
            frame_id: FrameId::ZERO,
            app,
            host_bridge: None,
            on_unbind: None,
            backend,
            frame_clock: FrameClock::new(),
            tick_wake_bridge,
            tick_hooks,
            reduced_motion: false,
            app_deadline: FrameDeadline::default(),
            hook_changes: ChangeSet::default(),
            pacer: RafVsyncPacer::new(),
            #[cfg(feature = "dev")]
            devtools: nativeview_engine::devtools::DevToolsAgent::new(),
        }
    }

    /// Installs an optional host-side cleanup hook invoked on [`Self::unbind_host`] and [`Drop`].
    pub fn set_on_unbind(&mut self, hook: Option<SessionCleanupHook>) {
        self.on_unbind = hook;
    }

    /// Returns the [`SurfaceId`] hosted by this session.
    pub fn surface_id(&self) -> SurfaceId {
        self.surface_id
    }

    /// Returns the last committed [`FrameId`] (`FrameId::ZERO` before initial render).
    #[inline]
    pub fn frame_id(&self) -> FrameId {
        self.frame_id
    }

    /// Returns a shared reference to the hosted [`WebSessionApp`].
    pub fn app(&self) -> &dyn WebSessionApp {
        self.app.as_ref()
    }

    /// Returns a mutable reference to the hosted [`WebSessionApp`].
    pub fn app_mut(&mut self) -> &mut dyn WebSessionApp {
        self.app.as_mut()
    }

    /// Returns the app's stable persistence slug, if configured.
    pub fn app_slug(&self) -> Option<&'static str> {
        self.app.app_slug()
    }

    /// Returns the app's persisted snapshot schema version.
    pub fn schema_version(&self) -> u32 {
        self.app.schema_version()
    }

    /// Replaces the pre-frame backend and installs the live browser viewport once hydration vs.
    /// clean mount has been decided.
    pub fn replace_backend_with_viewport(&mut self, mut backend: WebBackend, viewport: Viewport) {
        self.app.register_web_systems(&mut backend);
        if let Some(bridge) = &self.host_bridge {
            bridge.register_web_systems(&mut backend);
        }
        let _ = self.app.dispatch_host_events(&backend.host_environment_batch());
        backend.set_viewport(self.surface_id, viewport);
        self.backend = backend;
        self.app.apply_initial_viewport(self.surface_id, viewport);
    }

    /// Returns a shared reference to the underlying [`WebBackend`].
    pub fn backend(&self) -> &WebBackend {
        &self.backend
    }

    /// Returns a mutable reference to the underlying [`WebBackend`].
    pub fn backend_mut(&mut self) -> &mut WebBackend {
        &mut self.backend
    }

    /// Returns a shared reference to the active [`NodeStore`].
    pub fn store(&self) -> &NodeStore {
        self.app.store()
    }

    /// Returns the number of live nodes currently mounted in the store.
    pub fn node_count(&self) -> usize {
        self.app.store().live_nodes().count()
    }

    /// Renders the live mirror tree as an HTML fragment string.
    #[cfg(feature = "ssr")]
    pub fn render_html(&self) -> String {
        self.backend.render_html(self.app.store())
    }

    /// Renders a complete [`SsrOutput`] (HTML, CSS, hash, and rule hashes) from the live store.
    #[cfg(feature = "ssr")]
    pub fn render_ssr(&self) -> SsrOutput {
        self.backend.render_ssr(self.app.store())
    }

    /// Renders a complete standalone HTML5 document using `opts`.
    #[cfg(feature = "ssr")]
    pub fn render_ssr_document(&self, opts: &SsrDocumentOptions) -> String {
        self.backend.render_ssr_document(self.app.store(), opts)
    }

    /// Captures the app's binary state payload, if supported.
    pub fn snapshot_state(&mut self) -> Option<Vec<u8>> {
        self.app.snapshot_state()
    }

    /// Restores the app's binary state payload, returning `true` on success.
    pub fn try_restore_state(&mut self, bytes: &[u8]) -> bool {
        self.app.try_restore_state(bytes)
    }

    /// Forwards host key-value props (`NV_IFACE_COMPONENT::set_props`) to the hosted app,
    /// returning `true` when application state changed.
    pub fn set_props(&mut self, props: nativeview_abi::NvPropsRef<'_>) -> bool {
        self.app.set_props(props)
    }

    /// Computes a fast XXH64 fingerprint of `(state_bytes, viewport, scroll_offsets)` so
    /// debounced & lifecycle snapshot hooks skip redundant work when state has not changed.
    pub fn snapshot_fingerprint(&mut self, scroll_offsets: &[(u32, u32)]) -> Option<(Vec<u8>, u64)> {
        let state_bytes = self.snapshot_state()?;
        let vp = self.backend.viewport();
        let mut buf = Vec::with_capacity(state_bytes.len() + 12 + scroll_offsets.len() * 8);
        buf.extend_from_slice(&state_bytes);
        buf.extend_from_slice(&vp.width.to_bits().to_le_bytes());
        buf.extend_from_slice(&vp.height.to_bits().to_le_bytes());
        for &(idx, top) in scroll_offsets {
            buf.extend_from_slice(&idx.to_le_bytes());
            buf.extend_from_slice(&top.to_le_bytes());
        }
        let hash = xxh64(&buf, 0);
        Some((state_bytes, hash))
    }

    /// Captures binary state + a **canonical Frame-0 SSR snapshot** whose `data-nv-id`s,
    /// `data-nv-ssr-hash`, and `rule_hashes` match fresh restored Frame-0 WASM boot bit-for-bit.
    #[cfg(feature = "ssr")]
    pub fn capture_canonical_snapshot(
        &mut self,
        scroll_offsets: Vec<(u32, u32)>,
    ) -> Option<(Vec<u8>, WebSnapshotPayload)> {
        let state_bytes = self.snapshot_state()?;
        let payload = self.render_canonical_snapshot_for_state(&state_bytes, scroll_offsets)?;
        Some((state_bytes, payload))
    }

    /// Renders a canonical Frame-0 [`WebSnapshotPayload`] from pre-captured `state_bytes`.
    #[cfg(feature = "ssr")]
    pub fn render_canonical_snapshot_for_state(
        &self,
        state_bytes: &[u8],
        scroll_offsets: Vec<(u32, u32)>,
    ) -> Option<WebSnapshotPayload> {
        let surface_id = self.surface_id;
        let viewport = self.backend.viewport();
        let schema_version = self.schema_version();
        let canonical_app = self
            .app
            .build_canonical_for_state(surface_id, viewport, state_bytes)?;
        let mut canonical = Self::with_app(surface_id, canonical_app, WebBackend::new(), viewport);
        canonical.render_initial().ok()?;
        let ssr = canonical.render_ssr();
        Some(WebSnapshotPayload::from_ssr(&ssr, schema_version, scroll_offsets))
    }

    /// Renders and mounts the initial frame.
    pub fn render_initial(&mut self) -> Result<FrameTiming, BackendError> {
        self.render_and_submit()
    }

    /// Updates `WebBackend`'s viewport and dispatches `LayoutEvent::Layout` on `ROOT_NODE_ID`,
    /// re-rendering immediately if the application changed responsive layout.
    pub fn resize_viewport(
        &mut self,
        viewport: Viewport,
    ) -> Result<Option<FrameTiming>, BackendError> {
        let surface_id = self.surface_id;
        self.backend.set_viewport(surface_id, viewport);
        let Some(batch) = viewport_layout_batch(surface_id, viewport) else {
            return Ok(None);
        };
        let timing = if self.dispatch_app_events(batch.as_validated()) {
            Some(self.render_and_submit()?)
        } else {
            None
        };
        Ok(timing)
    }

    /// Dispatches a `keydown` event on `ROOT_NODE_ID` and commits an incremental frame if handled.
    pub fn dispatch_keydown(
        &mut self,
        key: &str,
        meta: bool,
        ctrl: bool,
    ) -> Result<Option<FrameTiming>, BackendError> {
        let surface_id = self.surface_id;
        let mut batch = EventBatchBuf::with_capacity(1, 0);
        batch.push_key_down(nativeview_abi::KeyEventInput { surface: surface_id, node: ROOT_NODE_ID, timestamp: TimestampUs::ZERO, key, code: "", flags: EventFlags::from_modifiers(meta, ctrl, false, false, false), key_code: 0 });
        if !self.dispatch_app_events(batch.as_validated()) {
            return Ok(None);
        }
        self.render_and_submit().map(Some)
    }

    /// Returns `true` when DOM or table-plugin events are still queued on the underlying backend.
    #[inline]
    pub fn has_pending_events(&self) -> bool {
        self.backend.has_pending_events()
    }

    /// Drains pending DOM events, dispatches them to the app, and commits an incremental frame if
    /// handled. Bounded inline draining (`MAX_EVENT_DRAIN_PASSES`) ensures synchronous re-entrant
    /// DOM events queued while committing finish in the same turn without an extra `rAF` hop.
    pub fn pump_events(&mut self) -> Result<Option<FrameTiming>, BackendError> {
        const MAX_EVENT_DRAIN_PASSES: usize = 3;
        let mut last = None;
        let mut events = EventBatchBuf::new();
        for _ in 0..MAX_EVENT_DRAIN_PASSES {
            events.clear();
            self.backend.drain_events(&mut events);
            if events.is_empty() {
                break;
            }
            if self.dispatch_app_events(events.as_validated()) {
                last = Some(self.render_and_submit()?);
            }
        }
        Ok(last)
    }

    /// Polls ready async tasks/effects and renders incremental frames until the scheduler
    /// rests with `waker` armed, bounded to avoid starving browser painting.
    pub fn pump_async_work_with<F: FnMut()>(
        &mut self,
        waker: &core::task::Waker,
        mut on_before_poll: F,
    ) -> Result<AsyncPumpOutcome, BackendError> {
        const MAX_PUMPS: usize = 8;
        let mut last = None;
        let mut hit_cap = true;
        for _ in 0..MAX_PUMPS {
            on_before_poll();
            if !self.app.poll_work(waker) {
                hit_cap = false;
                break;
            }
            last = Some(self.render_and_submit()?);
        }
        Ok(AsyncPumpOutcome {
            timing: last,
            hit_cap,
        })
    }

    fn dispatch_app_events(&mut self, events: nativeview_abi::ValidatedEvents<'_>) -> bool {
        let changed = self.app.dispatch_events(events);
        self.backend
            .report_key_outcome(self.app.take_key_outcome());
        let backend = &mut self.backend;
        self.app.drain_pointer_capture_requests(&mut |req| backend.request_pointer_capture(req));
        self.refresh_app_deadline();
        changed
    }

    /// Asks the app for its frame-clock demand after a dispatch or a render, at the latest tick
    /// time (the clock its deadlines run on); a new deadline re-arms the pacer.
    fn refresh_app_deadline(&mut self) {
        let app = &self.app;
        if self.app_deadline.ask(|now| app.tick_demand(now)) {
            let now_ms = self.app_deadline.now_ms();
            let demand = self.next_demand(now_ms);
            self.pacer.apply_demand(demand);
        }
    }

    /// The aggregate demand of the frame tick hooks and the app at `now_ms`.
    fn next_demand(&mut self, now_ms: u64) -> TickDemand {
        self.tick_hooks.next_demand(now_ms).merge(self.app_deadline.demand(now_ms))
    }

    /// Advances the frame counter, reconciles the app, and commits mutations into `WebBackend`.
    pub fn render_and_submit(&mut self) -> Result<FrameTiming, BackendError> {
        self.frame_id = self.frame_id.next();
        let frame_id = self.frame_id;
        let (reconcile_us, stats) = self.app.commit_to_timed(frame_id, &mut self.backend)?;
        // Rendering can leave work for the next frame (`nativeview_view::FrameJob`).
        self.refresh_app_deadline();
        Ok(FrameTiming {
            frame_id,
            op_count: stats.op_count,
            mutation_count: stats.mutation_count,
            reconcile_us: nativeview_abi::DurationUs(reconcile_us),
            encode_us: nativeview_abi::DurationUs::ZERO,
            decode_us: stats.decode_us,
            layout_us: stats.layout_us,
            diff_us: stats.diff_us,
            mount_us: stats.mount_us,
        })
    }

    /// Returns a thread-safe [`FrameWaker`] bound to this session's tick-hook wake bridge.
    #[inline]
    pub fn frame_waker(&self) -> FrameWaker {
        self.tick_hooks.waker()
    }

    /// Registers a [`FrameTickHook`] at [`TickPriority::NORMAL`], returning `(id, slot_waker)`.
    pub fn add_tick_hook(&mut self, hook: Box<dyn FrameTickHook>) -> (TickHookId, SlotWaker) {
        self.add_tick_hook_with_priority(TickPriority::NORMAL, hook)
    }

    #[inline]
    fn current_tick_now_ms(&self) -> u64 {
        #[cfg(target_arch = "wasm32")]
        {
            crate::wake::raf::browser_now_ms()
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.tick_hooks.last_now_ms().unwrap_or(0)
        }
    }

    /// Registers a [`FrameTickHook`] at explicit `priority`, returning `(id, slot_waker)`.
    pub fn add_tick_hook_with_priority(
        &mut self,
        priority: TickPriority,
        mut hook: Box<dyn FrameTickHook>,
    ) -> (TickHookId, SlotWaker) {
        let now_ms = self.current_tick_now_ms();
        let extra = if self.reduced_motion {
            hook.set_reduced_motion(true).normalize()
        } else {
            TickDemand::Idle
        };
        let (id, slot, demand) = self.tick_hooks.push_with_priority_at(priority, hook, now_ms);
        if !extra.is_idle() {
            self.tick_hooks.merge_slot_demand(slot, extra);
        }
        let merged = self.next_demand(now_ms);
        self.pacer.apply_demand(merged);
        if !demand.merge(extra).is_idle() {
            self.tick_wake_bridge.trigger();
        }
        (id, self.tick_hooks.slot_waker(slot))
    }

    /// Forwards `NV_EVENT_WINDOW_REDUCED_MOTION` records in `batch` to live [`FrameTickHook`]s
    /// and updates the pacer, matching native `SurfaceRuntime`.
    pub(crate) fn sync_tick_hook_env(&mut self, batch: &[u8]) {
        let Ok(records) = nativeview_abi::NvHostEventBatchRef::parse(batch) else {
            return;
        };
        let mut next = None;
        for rec in records.iter() {
            if rec.kind == nativeview_abi::NvHostEventKind::Push
                && rec.service_id == nativeview_abi::HostServiceId(nativeview_abi::SERVICE_WINDOW)
                && rec.method_or_event_or_channel == nativeview_abi::NV_EVENT_WINDOW_REDUCED_MOTION
                && let Some(reduced) =
                    nativeview_interop::traits::decode_reduced_motion_payload(rec.payload)
            {
                next = Some(reduced);
            }
        }
        let Some(reduced) = next.filter(|&r| r != self.reduced_motion) else {
            return;
        };
        self.reduced_motion = reduced;
        let now_ms = self.current_tick_now_ms();
        self.tick_hooks.set_reduced_motion(reduced, now_ms);
        let merged = self.next_demand(now_ms);
        self.pacer.apply_demand(merged);
        if !merged.is_idle() {
            self.tick_wake_bridge.trigger();
        }
    }

    /// Removes a previously registered [`FrameTickHook`] by `id` and re-applies remaining demand.
    pub fn remove_tick_hook(&mut self, id: TickHookId) -> bool {
        let removed = self.tick_hooks.remove(id);
        if removed {
            let now_ms = self.current_tick_now_ms();
            let remaining = self.next_demand(now_ms);
            self.pacer.apply_demand(remaining);
        }
        removed
    }

    /// Installs or clears the wake callback invoked when an off-tick [`SlotWaker`] wakes a hook.
    pub fn set_tick_wake_callback(&self, cb: Option<Arc<dyn Fn() + Send + Sync>>) {
        self.tick_wake_bridge.set_sink_opt(cb);
    }

    /// Returns a shared reference to the session's [`RafVsyncPacer`].
    #[inline]
    pub fn pacer(&self) -> &RafVsyncPacer {
        &self.pacer
    }

    /// Returns a mutable reference to the session's [`RafVsyncPacer`].
    #[inline]
    pub fn pacer_mut(&mut self) -> &mut RafVsyncPacer {
        &mut self.pacer
    }

    /// Replaces the session's [`RafVsyncPacer`] (canceling the previous one first).
    pub fn set_pacer(&mut self, pacer: RafVsyncPacer) {
        self.pacer.cancel_all();
        self.pacer = pacer;
    }

    /// Queries aggregate [`TickDemand`] at monotonic `now_ms` and applies it to the pacer.
    pub fn sync_tick_demand(&mut self, now_ms: u64) -> TickDemand {
        self.tick_hooks.refresh_active(now_ms);
        let demand = self.next_demand(now_ms);
        self.pacer.apply_demand(demand);
        demand
    }

    /// Runs the app's due frame-clock work ([`WebSessionApp::tick`], rendering when it dirtied
    /// the app) and advances due [`FrameTickHook`]s at monotonic `now_ms`, committing any store
    /// mutations into `WebBackend` and updating `RafVsyncPacer` (`NextFrame` -> rAF,
    /// `AfterMs(ms)` -> `setTimeout`, `Idle` -> cancel both at 0% CPU).
    pub fn tick_at(&mut self, now_ms: u64) -> Result<(Option<FrameTiming>, TickDemand), BackendError> {
        let _ = self.tick_wake_bridge.take_pending();
        let app = &mut self.app;
        let mut timing = if self.app_deadline.run_due(now_ms, |now| (app.tick(now), app.tick_demand(now))) {
            Some(self.render_and_submit()?)
        } else {
            None
        };
        if !self.tick_hooks.has_due(now_ms) {
            self.frame_clock.reset();
            let demand = self.next_demand(now_ms);
            self.pacer.apply_demand(demand);
            return Ok((timing, demand));
        }
        let dt_s = self
            .frame_clock
            .step_at(true, (now_ms as f64) * 1e-3)
            .unwrap_or(0.0);
        #[cfg(feature = "dev")]
        let dt_s = {
            let tc = self.devtools.time_control();
            if tc.paused {
                self.frame_clock.reset();
                self.pacer.apply_demand(TickDemand::Idle);
                return Ok((timing, TickDemand::Idle));
            }
            dt_s * tc.time_scale
        };
        if let Some(store) = self.app.store_mut() {
            {
                let mut tx = store.tx();
                let _ = self.tick_hooks.tick_active(&mut tx, dt_s, now_ms);
                tx.commit_into(&mut self.hook_changes);
            }
            if !self.hook_changes.is_empty() {
                self.frame_id = self.frame_id.next();
                let stats = self.backend.commit(store, &self.hook_changes)?;
                self.tick_hooks
                    .refresh_active_with_store(store, &self.hook_changes, now_ms);
                timing = Some(FrameTiming {
                    frame_id: self.frame_id,
                    op_count: stats.op_count,
                    mutation_count: stats.mutation_count,
                    reconcile_us: nativeview_abi::DurationUs::ZERO,
                    encode_us: nativeview_abi::DurationUs::ZERO,
                    decode_us: stats.decode_us,
                    layout_us: stats.layout_us,
                    diff_us: stats.diff_us,
                    mount_us: stats.mount_us,
                });
            }
        }
        let demand = self.next_demand(now_ms);
        if demand != TickDemand::NextFrame {
            self.frame_clock.reset();
        }
        self.pacer.apply_demand(demand);
        Ok((timing, demand))
    }

    /// Broadcasts OS/browser memory pressure `level` to [`MemoryPressureHub::global`] and trims
    /// registered [`nativeview_backend_web::WebTableSystem`] plugins on this session's backend.
    pub fn notify_memory_pressure(&self, level: MemoryPressureLevel) -> MemoryTrimReport {
        let report = MemoryPressureHub::global().notify(level);
        self.backend.trim_memory(level);
        report
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tick_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
mod host_env_tests;
