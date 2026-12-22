//! [`DesktopApp`] adapters for apps that are not a loaded `cdylib`: a paired remote session
//! ([`PairReplicaClient`]) and any in-process [`RuntimeApp`] ([`RuntimeAppDesktopBridge`]).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use nativeview_abi::{FrameId, SurfaceId, SurfaceToken, ValidatedEvents};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_engine::{AppFrame, HotPatchMsg, RuntimeApp, WakeBridge};
use nativeview_view::{ReactiveSurface, View};
use nv_runtime::{HostBindingState, PairReplicaClient};
use nativeview_store::wire::WireEncoder;

use crate::app::hot_slot::dispatch_desktop_host_event;
use crate::core_services::CoreHostServices;
use crate::host_bridge::{DesktopHostBridge, DesktopHostEvent, MinimalDesktopHostBridge};
use crate::{session, DesktopApp, DesktopHostError, DesktopPreviewOptions, DesktopWindowHost};

impl DesktopApp for PairReplicaClient {
    fn generation(&self) -> u64 { self.frames_received().max(1) }
    fn render(&mut self, _frame_id: FrameId) -> &[u8] { &[] }
    fn uses_queued_wire_frames(&self) -> bool { true }
    fn take_queued_wire_frame(&mut self) -> Option<(bool, Vec<u8>)> { PairReplicaClient::take_queued_wire_frame(self) }
    fn on_queued_wire_frame_applied(&mut self, is_keyframe: bool) { PairReplicaClient::on_queued_wire_frame_applied(self, is_keyframe); }
    fn on_queued_wire_frame_error(&mut self) { PairReplicaClient::on_queued_wire_frame_error(self); }
    fn route_pending_remote_outcomes(&mut self, scene: &nativeview_layout::LaidOutScene<nativeview_layout::DynLayoutEngine>, key_scratch: &mut nativeview_abi::EventBatchBuf, close_batch: &mut nativeview_abi::EventBatchBuf) -> bool {
        PairReplicaClient::route_pending_dispatch_outcomes(self, scene, key_scratch, close_batch)
    }
    fn ack_presented_frame(&mut self) { PairReplicaClient::ack_presented_frame(self); }
    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool { self.send_events(events) }
    /// Forwards the window state (host environment, insets) to the remote app; the local replica
    /// itself does not change.
    fn dispatch_host_batch(&mut self, batch: &[u8]) -> bool { let _ = self.report_host_events(batch); false }
    fn apply_hot_patch(&mut self, _patch: &[u8]) -> bool { false }
    fn reload(&mut self, _: &Path, _: SurfaceId) -> Result<u64, DesktopHostError> { Err(DesktopHostError::Reload("paired remote session does not support local dylib reload".into())) }
    fn install_wake_callback(&mut self, wake: Arc<dyn Fn() + Send + Sync>) { self.set_wake_callback(Some(wake)); }
    fn has_pending_remote_frame(&self) -> bool { self.has_pending_frame() }
    fn remote_status_banner(&self) -> Option<String> { Some(PairReplicaClient::remote_status_banner(self)) }
}

/// Generic [`DesktopApp`] adapter hosting any [`nativeview_engine::RuntimeApp`] (such as
/// [`ReactiveRuntimeApp`]) inside [`crate::DesktopSession`] / [`DesktopWindowHost`].
pub struct RuntimeAppDesktopBridge<A: RuntimeApp> {
    // Field order is load-bearing: `app` MUST drop before `bindings` and `wake` so the app never
    // observes a dangling `env_ctx` or `host_ctx` pointer during `Drop`.
    app: Option<A>,
    surface_id: SurfaceId,
    wake: Arc<WakeBridge>,
    bindings: HostBindingState,
    encoder: WireEncoder,
    changes_scratch: nativeview_store::ChangeSet,
    wire_buf: Vec<u8>,
    generation: u64,
}

impl<A: RuntimeApp> RuntimeAppDesktopBridge<A> {
    /// Wraps an in-process [`RuntimeApp`] in a [`DesktopApp`] bridge targeting [`SurfaceId::ROOT`].
    pub fn new(mut app: A) -> Self {
        let wake = Arc::new(WakeBridge::new());
        if app.install_wake_bridge(Arc::clone(&wake)) {
            wake.trigger();
        }
        Self {
            app: Some(app),
            surface_id: SurfaceId::ROOT,
            wake,
            bindings: HostBindingState::default(),
            encoder: WireEncoder::default(),
            changes_scratch: nativeview_store::ChangeSet::default(),
            wire_buf: Vec::new(),
            generation: 1,
        }
    }

    /// Assigns the [`SurfaceId`] associated with this bridged app.
    pub fn with_surface_id(mut self, surface_id: SurfaceId) -> Self {
        self.surface_id = surface_id;
        self
    }

    /// Returns an immutable reference to the wrapped [`RuntimeApp`].
    pub fn app(&self) -> &A {
        self.app.as_ref().expect("RuntimeAppDesktopBridge app live until drop")
    }

    /// Returns a mutable reference to the wrapped [`RuntimeApp`].
    pub fn app_mut(&mut self) -> &mut A {
        self.app.as_mut().expect("RuntimeAppDesktopBridge app live until drop")
    }
}

impl<A: RuntimeApp> Drop for RuntimeAppDesktopBridge<A> {
    fn drop(&mut self) {
        self.bindings.deactivate_direct();
        if let Some(app) = self.app.as_mut() {
            app.bind_direct_host(None);
            app.bind_host(None);
        }
        self.app.take();
        self.bindings.take_and_discard();
        self.wake.clear_sink();
    }
}

impl<A: RuntimeApp> DesktopApp for RuntimeAppDesktopBridge<A> {
    fn generation(&self) -> u64 { self.generation }
    fn render(&mut self, frame_id: FrameId) -> &[u8] {
        self.wire_buf.clear();
        let Some(app) = self.app.as_mut() else { return &[]; };
        let direct_ready = match app.render_frame(frame_id) {
            AppFrame::Clean => return &[],
            AppFrame::Wire(bytes) => { self.wire_buf.extend_from_slice(bytes); false }
            AppFrame::Direct { changes } => { self.changes_scratch.copy_from(changes); true }
        };
        if direct_ready && let Some(store) = app.direct_store() {
            self.encoder.encode(store, &self.changes_scratch, &mut self.wire_buf);
        }
        &self.wire_buf
    }
    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool { !events.is_empty() && self.app.as_mut().is_some_and(|a| a.dispatch_events(events)) }
    fn take_close_request(&mut self) -> bool { self.app.as_mut().is_some_and(RuntimeApp::take_close_request) }
    fn take_key_outcome(&mut self) -> nativeview_abi::KeyOutcome { self.app.as_mut().map_or(nativeview_abi::KeyOutcome::Consumed, RuntimeApp::take_key_outcome) }
    fn drain_pointer_capture_requests(&mut self, sink: &mut dyn FnMut(nativeview_engine::tracker::PointerCaptureRequest)) {
        if let Some(app) = self.app.as_mut() { app.drain_pointer_capture_requests(sink); }
    }
    fn apply_hot_patch(&mut self, patch: &[u8]) -> bool {
        let Ok(msg) = HotPatchMsg::from_bytes(patch) else { return false; };
        if self.app.as_mut().is_some_and(|a| a.apply_hot_patch(&msg) == Ok(true)) {
            self.generation = self.generation.saturating_add(1);
            true
        } else { false }
    }
    fn reload(&mut self, _: &Path, _: SurfaceId) -> Result<u64, DesktopHostError> { Err(DesktopHostError::Reload("in-process RuntimeApp does not support dylib reload".into())) }
    fn has_host_interface(&self) -> bool { self.app.is_some() }
    fn has_direct_host_interface(&self) -> bool { self.app.is_some() }
    fn bind_host_services(&mut self, services: Option<Arc<CoreHostServices>>) -> bool {
        let attaching = services.is_some();
        let bound = self.bindings.bind(self.surface_id, services, self.app.as_mut(), |app, cb, env| match (cb, env) {
            (Some(cb), Some(env)) => { app.bind_host(Some(cb)); app.bind_direct_host(Some(env)); true }
            _ => { app.bind_direct_host(None); app.bind_host(None); true }
        });
        if attaching && bound { let _ = self.drain_direct_host_events(); }
        bound
    }
    fn dispatch_host_event(&mut self, event: &DesktopHostEvent) -> bool { dispatch_desktop_host_event(self.app.as_mut(), event, RuntimeApp::dispatch_direct_event) }
    fn install_wake_callback(&mut self, wake: Arc<dyn Fn() + Send + Sync>) { self.wake.set_sink(wake); }
    fn poll_async_work(&mut self) -> bool { let _ = self.wake.take_pending(); self.app.as_mut().is_some_and(RuntimeApp::poll_async_work) }
    fn dispatch_host_batch(&mut self, batch: &[u8]) -> bool { self.app.as_mut().is_some_and(|a| a.dispatch_host_events(batch)) }
    fn drain_direct_host_events(&mut self) -> bool { self.bindings.drain_direct(self.app.as_mut(), RuntimeApp::dispatch_direct_completion, RuntimeApp::dispatch_direct_event) }
    fn host_owner_tag(&self) -> u64 { self.bindings.owner_tag() }
    fn direct_surface_token(&self) -> SurfaceToken { self.bindings.surface_token() }
    fn set_color_scheme(&mut self, scheme: nativeview_abi::ColorScheme) -> bool {
        self.app.as_mut().is_some_and(|a| a.set_color_scheme(scheme))
    }
    fn tick(&mut self, now_ms: u64) -> bool { self.app.as_mut().is_some_and(|a| a.tick(now_ms)) }
    fn tick_demand(&self, now_ms: u64) -> nativeview_engine::TickDemand {
        self.app.as_ref().map_or(nativeview_engine::TickDemand::Idle, |a| a.tick_demand(now_ms))
    }
    #[cfg(feature = "devtools")]
    fn anchor_of(&self, node: nativeview_abi::NodeId) -> u64 {
        self.app.as_ref().map_or(0, |a| a.anchor_of(node))
    }
    #[cfg(feature = "devtools")]
    fn component_stack_of(&self, node: nativeview_abi::NodeId) -> Vec<String> {
        self.app.as_ref().map_or_else(Vec::new, |a| a.component_stack_of(node))
    }
    #[cfg(feature = "devtools")]
    fn reactivity_graph(&self) -> nativeview_engine::devtools::ReactiveGraphWire {
        self.app.as_ref().map_or_else(Default::default, |a| a.reactivity_graph())
    }
}

impl<A: RuntimeApp> DesktopWindowHost<RuntimeAppDesktopBridge<A>> {
    /// Creates a [`DesktopWindowHost`] directly hosting any [`nativeview_engine::RuntimeApp`]
    /// (such as [`ReactiveRuntimeApp`]) with zero `cdylib` boundary.
    pub fn new_runtime_app(
        app: A,
        options: DesktopPreviewOptions,
    ) -> Result<Self, DesktopHostError> {
        Self::new_runtime_app_with_bridge(
            app,
            options,
            crate::host_bridge::MinimalDesktopHostBridge::new(),
        )
    }

    /// Creates a [`DesktopWindowHost`] hosting any [`RuntimeApp`] with an explicit [`DesktopHostBridge`].
    pub fn new_runtime_app_with_bridge(
        app: A,
        options: DesktopPreviewOptions,
        host_services: Arc<dyn crate::host_bridge::DesktopHostBridge>,
    ) -> Result<Self, DesktopHostError> {
        let scale = if options.scale_factor.is_finite() && options.scale_factor > 0.0 {
            options.scale_factor
        } else {
            1.0
        };
        let initial_viewport = nativeview_engine::Viewport {
            width: options.width,
            height: options.height,
            scale_factor: scale,
        };
        let mut session = session::DesktopSession::new_with_bridge(
            RuntimeAppDesktopBridge::new(app).with_surface_id(options.surface_id),
            options.surface_id,
            initial_viewport,
            options.clear_color,
            options.show_hud,
            options.layout_engine,
            Some(Arc::clone(&host_services)),
        )?;
        let _ = session
            .app_mut()
            .bind_host_services(Some(Arc::clone(host_services.core_services())));
        let initial_scheme = options
            .initial_color_scheme
            .unwrap_or_else(crate::detect_os_color_scheme);
        let _ = session.app_mut().set_color_scheme(initial_scheme);
        let _ = session.notify_viewport_resize();
        if options.initial_debug_overlay_flags != 0 {
            session.set_debug_overlay_flags_bits(options.initial_debug_overlay_flags);
        }
        session.ingest_frame()?;
        Ok(Self::from_primary_session_with_bridge(
            options,
            session,
            host_services,
        ))
    }
}

/// Type alias for hosting a [`ReactiveRuntimeApp`] in-process inside [`crate::DesktopSession`] /
/// [`DesktopWindowHost`] via [`RuntimeAppDesktopBridge`].
pub type ReactiveSkiaApp = RuntimeAppDesktopBridge<ReactiveRuntimeApp>;

impl ReactiveSkiaApp {
    /// Wraps an existing [`ReactiveSurface`] in a [`ReactiveSkiaApp`] adapter.
    pub fn from_reactive_surface(surface: ReactiveSurface) -> Self {
        let sid = surface.surface_id();
        Self::new(ReactiveRuntimeApp::new(surface)).with_surface_id(sid)
    }

    /// Builds a [`ReactiveSkiaApp`] adapter directly from a root [`View`] factory.
    pub fn from_reactive_view<V: View + 'static>(sid: SurfaceId, root: impl FnOnce() -> V + 'static) -> Self {
        Self::new(ReactiveRuntimeApp::from_view(sid, root)).with_surface_id(sid)
    }
}

/// Runs an in-process reactive [`View`] in a live Skia desktop window using [`MinimalDesktopHostBridge`].
pub fn run_reactive_app<V: View + 'static>(options: DesktopPreviewOptions, root: impl FnOnce() -> V + 'static) -> Result<(), DesktopHostError> {
    run_reactive_app_with_bridge(options, MinimalDesktopHostBridge::new(), root)
}

/// Runs an in-process reactive [`View`] in a live Skia desktop window using `host_bridge`.
pub fn run_reactive_app_with_bridge<V: View + 'static>(options: DesktopPreviewOptions, host_bridge: Arc<dyn DesktopHostBridge>, root: impl FnOnce() -> V + 'static) -> Result<(), DesktopHostError> {
    nativeview_backend_skia::CosmicTextEngine::prewarm_shared();
    DesktopWindowHost::new_runtime_app_with_bridge(ReactiveRuntimeApp::from_view(options.surface_id, root), options, host_bridge)?.run()
}

/// Headlessly renders one frame of an in-process reactive [`View`] using `host_bridge` and writes PNG or `P6` PPM.
pub fn render_reactive_headless_screenshot_with_bridge<V: View + 'static>(options: DesktopPreviewOptions, screenshot_path: PathBuf, host_bridge: Arc<dyn DesktopHostBridge>, root: impl FnOnce() -> V + 'static) -> Result<(), DesktopHostError> {
    let mut host = DesktopWindowHost::new_runtime_app_with_bridge(ReactiveRuntimeApp::from_view(options.surface_id, root), options, host_bridge)?;
    host.session_mut().write_screenshot(&screenshot_path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::task::{Poll, Waker};

    use nativeview_abi::{ColorRgba, EventBatchBuf, HostServiceId, SurfaceId, TimestampUs};
    use nativeview_app::use_direct_event;
    use nativeview_engine::Viewport;
    use nativeview_reactive::{spawn, LocalSignal};
    use nativeview_tables::tables::TextContent;
    use nativeview_tables::TestIdExt;
    use nativeview_view::{AnchoredView, Node, Text};

    use super::*;
    use crate::DesktopSession;

    #[test]
    fn reactive_skia_app_renders_handles_events_and_wakes_from_background_thread() {
        #[derive(Clone, Default)]
        struct Gate {
            ready: Arc<AtomicBool>,
            waker: Arc<Mutex<Option<Waker>>>,
        }

        let gate = Gate::default();
        let gate_view = gate.clone();

        let mut app = ReactiveSkiaApp::from_reactive_view(SurfaceId::ROOT, move || {
            let count = LocalSignal::new(0u32);
            let status = LocalSignal::new("PENDING".to_owned());
            let g = gate_view.clone();
            spawn(async move {
                core::future::poll_fn(|cx| {
                    if g.ready.load(Ordering::Acquire) {
                        Poll::Ready(())
                    } else {
                        *g.waker.lock().unwrap() = Some(cx.waker().clone());
                        if g.ready.load(Ordering::Acquire) {
                            Poll::Ready(())
                        } else {
                            Poll::Pending
                        }
                    }
                })
                .await;
                status.set("DONE".to_owned());
            });
            Node::new()
                .child(Text(move || format!("count={} status={}", count.get(), status.get())).test_id("lbl"))
                .child(
                    Node::new()
                        .test_id("btn")
                        .on_press(move |_| count.with_mut(|v| *v += 1))
                        .child(Text("+1")),
                )
        });

        let wake_hits = Arc::new(AtomicUsize::new(0));
        let hits_cb = Arc::clone(&wake_hits);
        app.install_wake_callback(Arc::new(move || {
            hits_cb.fetch_add(1, Ordering::SeqCst);
        }));

        let mut session = DesktopSession::new(
            app,
            SurfaceId::ROOT,
            Viewport {
                width: 320.0,
                height: 200.0,
                scale_factor: 1.0,
            },
            ColorRgba::BLACK,
            false,
        );
        session.render_and_rasterize().unwrap();
        while session.app_mut().poll_async_work() {
            session.render_and_rasterize().unwrap();
        }
        assert!(session.replica().store().live_nodes().count() > 1);
        let read_replica_lbl = |s: &DesktopSession<ReactiveSkiaApp>| {
            let id = s.replica().store().get_by_test_id("lbl").expect("replica lbl");
            s.replica()
                .store()
                .try_row::<TextContent>(id)
                .expect("replica TextContent")
                .text()
                .to_owned()
        };
        assert_eq!(read_replica_lbl(&session), "count=0 status=PENDING");

        // Press event increments reactive signal and emits updated NV02 frame.
        let btn = session.app().app().surface().store().get_by_test_id("btn").unwrap();
        let mut batch = EventBatchBuf::with_capacity(1, 0);
        batch.push_press(SurfaceId::ROOT, btn, TimestampUs::ZERO, 2.0, 2.0);
        assert!(session.app_mut().dispatch_events(batch.as_validated()));
        let bytes_before_press = session.last_frame_bytes().to_vec();
        session.render_and_rasterize().unwrap();
        assert_ne!(session.last_frame_bytes(), bytes_before_press.as_slice());
        assert_eq!(read_replica_lbl(&session), "count=1 status=PENDING");

        // Background thread async wake triggers wake callback and updates frame.
        let before_wake = wake_hits.load(Ordering::SeqCst);
        let bg_gate = gate.clone();
        std::thread::spawn(move || {
            bg_gate.ready.store(true, Ordering::Release);
            if let Some(w) = bg_gate.waker.lock().unwrap().take() {
                w.wake();
            }
        })
        .join()
        .unwrap();

        assert!(wake_hits.load(Ordering::SeqCst) > before_wake);
        assert!(session.app_mut().poll_async_work());
        let bytes_before_wake = session.last_frame_bytes().to_vec();
        session.render_and_rasterize().unwrap();
        assert_ne!(session.last_frame_bytes(), bytes_before_wake.as_slice());
        assert_eq!(read_replica_lbl(&session), "count=1 status=DONE");
        assert!(!session.app_mut().poll_async_work());

        // Verify `DesktopWindowHost::new_runtime_app` binds host services + Direct-FFI and
        // supports Tier-1 hot-patching via `nativeview-app/hot-reload`.
        const ANCHOR: u64 = 0x51A1_0000_0000_0001;
        let direct_seen = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
        let direct_seen_view = Arc::clone(&direct_seen);
        let mut host = DesktopWindowHost::new_runtime_app(
            ReactiveRuntimeApp::from_view(SurfaceId::ROOT, move || {
                let seen = Arc::clone(&direct_seen_view);
                use_direct_event(HostServiceId(0x0044), 9, move |payload| {
                    seen.lock().unwrap().push(payload.to_vec());
                });
                AnchoredView::new(ANCHOR, Node::new().child(Text("host-ok").test_id("host-lbl")))
            }),
            DesktopPreviewOptions::default(),
        )
        .expect("DesktopWindowHost::new_runtime_app for ReactiveRuntimeApp");
        assert_eq!(host.window_count(), 0);
        assert!(host.session().app().has_host_interface());
        assert!(host.session().app().has_direct_host_interface());
        assert_ne!(host.session().host_owner_tag(), 0);
        assert_ne!(host.session().direct_surface_token(), SurfaceToken::NULL);

        let ev = DesktopHostEvent::DirectEvent {
            service_id: HostServiceId(0x0044),
            event_id: 9,
            flags: 0,
            payload: b"ping-skia".to_vec(),
            reduce_animations: None,
            font_scale_x1000: None,
        };
        let _ = host.session_mut().app_mut().dispatch_host_event(&ev);
        assert_eq!(direct_seen.lock().unwrap().as_slice(), &[b"ping-skia".to_vec()]);

        // Live OS font_scale_x1000 changes delivered via `DesktopHostEvent::DirectEvent` must
        // invalidate `SkiaBackend`'s text caches and advance `font_epoch`.
        let scale_init = DesktopHostEvent::DirectEvent {
            service_id: HostServiceId(0x0044),
            event_id: 10,
            flags: 0,
            payload: Vec::new(),
            reduce_animations: None,
            font_scale_x1000: Some(1000),
        };
        let _ = host.session_mut().dispatch_host_event(&scale_init);
        let text_engine = host.session().backend().text_engine().clone();
        let _ = text_engine.measure_text("Scale invalidation probe", 16.0, None);
        assert!(text_engine.measure_cache_len() >= 1);
        let epoch_before = text_engine.font_epoch();
        let scale_bumped = DesktopHostEvent::DirectEvent {
            service_id: HostServiceId(0x0044),
            event_id: 10,
            flags: 0,
            payload: Vec::new(),
            reduce_animations: None,
            font_scale_x1000: Some(1500),
        };
        assert!(host.session_mut().dispatch_host_event(&scale_bumped));
        assert_eq!(text_engine.font_epoch(), epoch_before + 1);
        let len_after_commit = text_engine.measure_cache_len();
        let _ = text_engine.measure_text("Scale invalidation probe", 16.0, None);
        assert_eq!(
            text_engine.measure_cache_len(),
            len_after_commit + 1,
            "prior measure_cache probe must have been evicted on font_scale_x1000 change"
        );

        let patch_bytes = HotPatchMsg::TemplatePatch {
            generation: 2,
            template_key: ANCHOR,
            node_path: Vec::new(),
            target_test_id: None,
            row_patch_words: Vec::new(),
            text_updates: vec![(0, "host-patched".into())],
            text_replacements: Vec::new(),
        }
        .to_bytes()
        .expect("encode hot patch");
        assert!(host.session_mut().app_mut().apply_hot_patch(&patch_bytes));
        host.session_mut().render_and_rasterize().unwrap();
        let lbl_id = host.session().replica().store().get_by_test_id("host-lbl").unwrap();
        assert_eq!(
            host.session()
                .replica()
                .store()
                .try_row::<TextContent>(lbl_id)
                .unwrap()
                .text(),
            "host-patched"
        );
    }
}
