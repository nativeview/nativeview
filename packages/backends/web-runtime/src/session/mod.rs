//! Cross-target Web shell session ([`WebAppSession`]), hot-reload dispatch (`HotReloadAction`,
//! feature `dev`), and canonical 0ms snapshot capture.

use std::sync::Arc;

use nativeview_abi::{xxh64, EventBatchBuf, EventFlags, FrameId, SurfaceId, TimestampUs, ROOT_NODE_ID};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_web::{SsrDocumentOptions, SsrOutput, WebBackend, WebSnapshotPayload, WebTableRegistry};
use nativeview_dioxus::DioxusSurface;
use nativeview_engine::ext::frame::FrameClock;
use nativeview_engine::{
    BackendError, FrameTickHook, FrameTickRegistry, FrameTiming, FrameWaker, SlotWaker,
    StoreBackend, TickDemand, TickHookId, TickPriority, Viewport, WakeBridge,
};
use nativeview_store::{ChangeSet, NodeStore};
use nativeview_view::ReactiveSurface;

use crate::session_app::{DioxusWebApp, ReactiveWebApp, WebSessionApp};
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
    batch.push_layout(sid, ROOT_NODE_ID, TimestampUs::ZERO, 0.0, 0.0, vp.width, vp.height);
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
    hook_changes: ChangeSet,
    pacer: RafVsyncPacer,
}

impl Drop for WebAppSession {
    fn drop(&mut self) {
        self.pacer.cancel_all();
        self.tick_wake_bridge.clear_sink();
        self.unbind_host();
    }
}

impl WebAppSession {
    /// Hosts a Dioxus `surface`; `register` installs its app family's web plugins (the same
    /// function its SSR server calls), so client and server resolve identical tags.
    pub fn new(
        surface_id: SurfaceId,
        surface: DioxusSurface,
        register: fn(&mut WebTableRegistry),
        backend: WebBackend,
        viewport: Viewport,
    ) -> Self {
        Self::with_app(
            surface_id,
            Box::new(DioxusWebApp::new(surface, register)),
            backend,
            viewport,
        )
    }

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
        app: Box<dyn WebSessionApp>,
        mut backend: WebBackend,
        viewport: Viewport,
    ) -> Self {
        app.register_web_systems(&mut backend);
        backend.set_viewport(surface_id, viewport);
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
            hook_changes: ChangeSet::default(),
            pacer: RafVsyncPacer::new(),
        }
    }

    /// Installs an optional host-side cleanup hook invoked on [`Self::unbind_host`] and [`Drop`].
    pub fn set_on_unbind(&mut self, hook: Option<SessionCleanupHook>) {
        self.on_unbind = hook;
    }

    pub fn surface_id(&self) -> SurfaceId {
        self.surface_id
    }

    pub fn app(&self) -> &dyn WebSessionApp {
        self.app.as_ref()
    }

    pub fn app_mut(&mut self) -> &mut dyn WebSessionApp {
        self.app.as_mut()
    }

    pub fn app_slug(&self) -> Option<&'static str> {
        self.app.app_slug()
    }

    pub fn schema_version(&self) -> u32 {
        self.app.schema_version()
    }

    /// Applies the active backend viewport layout event before Frame 0 for apps that consume it.
    pub fn apply_initial_viewport(&mut self) {
        let vp = self.backend.viewport();
        self.app.apply_initial_viewport(self.surface_id, vp);
    }

    /// Replaces the pre-frame backend and installs the live browser viewport once hydration vs.
    /// clean mount has been decided.
    pub fn replace_backend_with_viewport(&mut self, mut backend: WebBackend, viewport: Viewport) {
        self.app.register_web_systems(&mut backend);
        if let Some(bridge) = &self.host_bridge {
            bridge.register_web_systems(&mut backend);
        }
        backend.set_viewport(self.surface_id, viewport);
        self.backend = backend;
    }

    pub fn backend(&self) -> &WebBackend {
        &self.backend
    }

    pub fn backend_mut(&mut self) -> &mut WebBackend {
        &mut self.backend
    }

    pub fn store(&self) -> &NodeStore {
        self.app.store()
    }

    pub fn node_count(&self) -> usize {
        self.app.store().live_nodes().count()
    }

    pub fn render_html(&self) -> String {
        self.backend.render_html(self.app.store())
    }

    pub fn render_ssr(&self) -> SsrOutput {
        self.backend.render_ssr(self.app.store())
    }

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
    pub fn capture_canonical_snapshot(
        &mut self,
        scroll_offsets: Vec<(u32, u32)>,
    ) -> Option<(Vec<u8>, WebSnapshotPayload)> {
        let state_bytes = self.snapshot_state()?;
        let payload = self.render_canonical_snapshot_for_state(&state_bytes, scroll_offsets)?;
        Some((state_bytes, payload))
    }

    /// Renders a canonical Frame-0 [`WebSnapshotPayload`] from pre-captured `state_bytes`.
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
        batch.push_key_down(
            surface_id,
            ROOT_NODE_ID,
            TimestampUs::ZERO,
            key,
            "",
            EventFlags::from_modifiers(meta, ctrl, false, false, false),
            0,
        );
        if !self.dispatch_app_events(batch.as_validated()) {
            return Ok(None);
        }
        self.render_and_submit().map(Some)
    }

    /// Drains pending DOM events, dispatches them to the app, and commits an incremental frame if handled.
    pub fn pump_events(&mut self) -> Result<Option<FrameTiming>, BackendError> {
        let mut events = EventBatchBuf::new();
        self.backend.drain_events(&mut events);
        if events.is_empty() {
            return Ok(None);
        }
        let changed = self.dispatch_app_events(events.as_validated());
        if !changed {
            return Ok(None);
        }
        self.render_and_submit().map(Some)
    }

    /// Polls ready Dioxus async tasks/effects and renders incremental frames until the scheduler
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
            .report_key_unconsumed(self.app.take_unconsumed_key());
        changed
    }

    pub fn render_and_submit(&mut self) -> Result<FrameTiming, BackendError> {
        self.frame_id = self.frame_id.next();
        let frame_id = self.frame_id;
        let (reconcile_us, stats) = self.app.commit_to_timed(frame_id, &mut self.backend)?;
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
        hook: Box<dyn FrameTickHook>,
    ) -> (TickHookId, SlotWaker) {
        let now_ms = self.current_tick_now_ms();
        let (id, slot, demand) = self.tick_hooks.push_with_priority_at(priority, hook, now_ms);
        let merged = self.tick_hooks.next_demand(now_ms);
        self.pacer.apply_demand(merged);
        if demand != TickDemand::Idle {
            self.tick_wake_bridge.trigger();
        }
        (id, self.tick_hooks.slot_waker(slot))
    }

    /// Removes a previously registered [`FrameTickHook`] by `id` and re-applies remaining demand.
    pub fn remove_tick_hook(&mut self, id: TickHookId) -> bool {
        let removed = self.tick_hooks.remove(id);
        if removed {
            let now_ms = self.current_tick_now_ms();
            let remaining = self.tick_hooks.next_demand(now_ms);
            self.pacer.apply_demand(remaining);
        }
        removed
    }

    /// Installs or clears the wake callback invoked when an off-tick [`SlotWaker`] wakes a hook.
    pub fn set_tick_wake_callback(&self, cb: Option<Arc<dyn Fn() + Send + Sync>>) {
        self.tick_wake_bridge.set_sink_opt(cb);
    }

    #[inline]
    pub fn pacer(&self) -> &RafVsyncPacer {
        &self.pacer
    }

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
        let demand = self.tick_hooks.next_demand(now_ms);
        self.pacer.apply_demand(demand);
        demand
    }

    /// Advances due [`FrameTickHook`]s at monotonic `now_ms`, committing any store mutations into
    /// `WebBackend` and updating `RafVsyncPacer` (`NextFrame` -> rAF, `AfterMs(ms)` -> `setTimeout`,
    /// `Idle` -> cancel both at 0% CPU).
    pub fn tick_at(&mut self, now_ms: u64) -> Result<(Option<FrameTiming>, TickDemand), BackendError> {
        let _ = self.tick_wake_bridge.take_pending();
        if !self.tick_hooks.has_due(now_ms) {
            self.frame_clock.reset();
            let demand = self.tick_hooks.next_demand(now_ms);
            self.pacer.apply_demand(demand);
            return Ok((None, demand));
        }
        let dt_s = self
            .frame_clock
            .step_at(true, (now_ms as f64) * 1e-3)
            .unwrap_or(0.0);
        let mut timing = None;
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
        let demand = self.tick_hooks.next_demand(now_ms);
        if demand != TickDemand::NextFrame {
            self.frame_clock.reset();
        }
        self.pacer.apply_demand(demand);
        Ok((timing, demand))
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tick_tests {
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Mutex;

    use nativeview_engine::VsyncPacer;
    use nativeview_store::Transaction;

    use super::*;
    use crate::wake::RafDriverHooks;

    struct ScriptedWebHook {
        demand: Arc<AtomicU32>,
        ticks: Arc<AtomicU32>,
    }

    impl ScriptedWebHook {
        fn current(&self) -> TickDemand {
            match self.demand.load(Ordering::Acquire) {
                0 => TickDemand::Idle,
                1 => TickDemand::NextFrame,
                ms => TickDemand::AfterMs(ms),
            }
        }
    }

    impl FrameTickHook for ScriptedWebHook {
        fn demand(&self) -> TickDemand {
            self.current()
        }

        fn tick(&mut self, _tx: &mut Transaction<'_>, _dt_s: f32, _now_ms: u64) -> TickDemand {
            self.ticks.fetch_add(1, Ordering::AcqRel);
            self.current()
        }
    }

    #[test]
    fn web_app_session_drives_raf_timeout_and_idle_zero_cpu() {
        let surface = ReactiveSurface::new(SurfaceId::ROOT, || ());
        let mut session = WebAppSession::new_reactive_surface(
            SurfaceId::ROOT,
            surface,
            |_| {},
            WebBackend::new(),
            Viewport::default(),
        );
        let events: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let raf_ev = Arc::clone(&events);
        let to_ev = Arc::clone(&events);
        session.set_pacer(RafVsyncPacer::with_hooks(RafDriverHooks {
            on_raf: Box::new(move |on| raf_ev.lock().unwrap().push(format!("raf:{on}"))),
            on_timeout: Box::new(move |ms| to_ev.lock().unwrap().push(format!("to:{ms:?}"))),
        }));

        let code = Arc::new(AtomicU32::new(0));
        let ticks = Arc::new(AtomicU32::new(0));
        let (id, waker) = session.add_tick_hook_with_priority(
            TickPriority::MOTION,
            Box::new(ScriptedWebHook {
                demand: Arc::clone(&code),
                ticks: Arc::clone(&ticks),
            }),
        );

        let (_, d0) = session.tick_at(100).unwrap();
        assert_eq!(d0, TickDemand::Idle);
        assert!(!session.pacer().is_active());
        assert_eq!(session.pacer().pending_timeout_ms(), None);

        // Wake via SlotWaker -> NextFrame arms rAF.
        code.store(1, Ordering::Release);
        waker.wake();
        let (_, d1) = session.tick_at(116).unwrap();
        assert_eq!(d1, TickDemand::NextFrame);
        assert!(session.pacer().is_active());
        assert_eq!(ticks.load(Ordering::Acquire), 1);

        // Transition to AfterMs(300) -> disarms rAF, arms timeout(300).
        code.store(300, Ordering::Release);
        let (_, d2) = session.tick_at(132).unwrap();
        assert_eq!(d2, TickDemand::AfterMs(300));
        assert!(!session.pacer().is_active());
        assert_eq!(session.pacer().pending_timeout_ms(), Some(300));

        // Transition to Idle -> cancels timeout (0% CPU).
        code.store(0, Ordering::Release);
        let (_, d3) = session.tick_at(432).unwrap();
        assert_eq!(d3, TickDemand::Idle);
        assert!(!session.pacer().is_active());
        assert_eq!(session.pacer().pending_timeout_ms(), None);
        assert!(session.remove_tick_hook(id));
        assert!(!events.lock().unwrap().is_empty());
    }

    #[test]
    fn web_app_session_merges_coexisting_hooks_on_add_and_remove() {
        let surface = ReactiveSurface::new(SurfaceId::ROOT, || ());
        let mut session = WebAppSession::new_reactive_surface(
            SurfaceId::ROOT,
            surface,
            |_| {},
            WebBackend::new(),
            Viewport::default(),
        );
        session.set_pacer(RafVsyncPacer::with_hooks(RafDriverHooks {
            on_raf: Box::new(|_| {}),
            on_timeout: Box::new(|_| {}),
        }));

        // Add NextFrame hook -> rAF active.
        let (nf_id, _) = session.add_tick_hook_with_priority(
            TickPriority::MOTION,
            Box::new(ScriptedWebHook {
                demand: Arc::new(AtomicU32::new(1)),
                ticks: Arc::new(AtomicU32::new(0)),
            }),
        );
        assert!(session.pacer().is_active());
        assert_eq!(session.pacer().pending_timeout_ms(), None);

        // Adding an AfterMs(400) hook must NOT downgrade active rAF!
        let (after_long_id, _) = session.add_tick_hook_with_priority(
            TickPriority::TIMER,
            Box::new(ScriptedWebHook {
                demand: Arc::new(AtomicU32::new(400)),
                ticks: Arc::new(AtomicU32::new(0)),
            }),
        );
        assert!(session.pacer().is_active());
        assert_eq!(session.pacer().pending_timeout_ms(), None);

        // Removing the NextFrame hook re-applies the remaining AfterMs(400) demand.
        assert!(session.remove_tick_hook(nf_id));
        assert!(!session.pacer().is_active());
        assert_eq!(session.pacer().pending_timeout_ms(), Some(400));

        // Adding a later AfterMs(900) hook must NOT extend the earlier AfterMs(400) timeout.
        let (after_later_id, _) = session.add_tick_hook_with_priority(
            TickPriority::TIMER,
            Box::new(ScriptedWebHook {
                demand: Arc::new(AtomicU32::new(900)),
                ticks: Arc::new(AtomicU32::new(0)),
            }),
        );
        assert_eq!(session.pacer().pending_timeout_ms(), Some(400));

        // Removing the earlier hook falls back to the remaining AfterMs(900), then Idle.
        assert!(session.remove_tick_hook(after_long_id));
        assert_eq!(session.pacer().pending_timeout_ms(), Some(900));
        assert!(session.remove_tick_hook(after_later_id));
        assert!(!session.pacer().is_active());
        assert_eq!(session.pacer().pending_timeout_ms(), None);
    }
}
