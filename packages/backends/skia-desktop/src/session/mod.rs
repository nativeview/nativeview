//! Window-independent controller driving rendering, resize, swapchain presentation, 2-tier hot
//! reload, and snapshot persistence for any [`DesktopApp`]. Interactive click/scroll/focus/
//! keyboard/IME dispatch methods live in [`crate::input`].

use std::sync::Arc;
#[cfg(not(target_os = "macos"))]
use std::time::Instant;
use std::time::{SystemTime, UNIX_EPOCH};

use nativeview_abi::{ColorRgba, EventBatchBuf, FrameId, NodeId, SurfaceId, SurfaceToken, TimestampUs};
use nativeview_backend_skia::gpu::{FrameTelemetry, MemoryPressureLevel};
use nativeview_backend_skia::{AppTickHooksCompositorHook, GpuSurface, PixelBuffer, SkiaBackend};
use nativeview_engine::{SharedTickHooks, StoreBackend, StoreWireReplica, Viewport};
use nativeview_layout::DynLayoutEngine;
use nativeview_store::ChangeSet;
use nativeview_tables::tables::{core_realization_order, register_core_tables};

use crate::debug_overlay::{DebugOverlayHost, NoopDebugOverlay, TransientOverlayHost};
use crate::host_bridge::{DesktopHostBridge, DesktopHostEvent};
pub use crate::session_raster::prewarm_frame0_into_replica;

mod accessors;
pub(crate) mod raster;
#[cfg(test)]
mod pair_tests;
use nativeview_engine::{default_text_exchange, TextExchange};
use crate::{DesktopApp, DesktopHostError, LayoutEngineChoice};

/// Upper bound on synchronous render + post-commit layout-feedback settle passes in
/// [`DesktopSession::ingest_frame`] (Pass 0 + up to 3 follow-up passes).
pub(crate) const MAX_INGEST_FEEDBACK_PASSES: u8 = 4;

/// Shell Skia backend parameterized over a pluggable [`DynLayoutEngine`] (Taffy default or Yoga opt-in).
pub type ShellSkiaBackend = SkiaBackend<DynLayoutEngine>;

/// Controls whether [`DesktopSession`] maintains an offscreen `GpuSurface` + CPU `PixelBuffer`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OffscreenMode {
    /// Headless / test default: allocate `PixelBuffer` and `GpuSurface` lazily on first rasterize.
    Lazy,
    /// Attached to a live hardware GPU swapchain: zero offscreen `DirectContext` and zero
    /// `PixelBuffer` memory (`write_screenshot` rasterizes on demand into a temporary CPU surface).
    HardwareWindow,
    /// Attached to live CPU `Softbuffer` (initial fallback or post-GPU-loss degradation): zero
    /// persistent offscreen `GpuSurface` or `PixelBuffer` — frames render directly into
    /// `softbuffer`'s pixel slice via `present_to_softbuffer_pixels` (screenshots render on demand).
    CpuOnly,
}

#[inline]
pub(crate) fn now_us() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_micros() as u64)
        .unwrap_or(0)
}

/// Creates a module-free [`StoreWireReplica<ShellSkiaBackend>`] configured with core tables, an
/// explicit [`DynLayoutEngine`], and optional shell-injected backend extensions from `bridge`.
pub fn new_shell_skia_replica_with_layout(
    surface_id: SurfaceId,
    viewport: Viewport,
    layout: DynLayoutEngine,
) -> StoreWireReplica<ShellSkiaBackend> {
    new_shell_skia_replica_with_bridge(surface_id, viewport, layout, None)
}

/// Creates a [`StoreWireReplica<ShellSkiaBackend>`] and invokes `bridge.configure_backend` when
/// supplied by a runnable shell.
pub fn new_shell_skia_replica_with_bridge(
    surface_id: SurfaceId,
    viewport: Viewport,
    layout: DynLayoutEngine,
    bridge: Option<&dyn DesktopHostBridge>,
) -> StoreWireReplica<ShellSkiaBackend> {
    register_core_tables();
    let mut backend = SkiaBackend::with_layout(layout);
    if let Some(b) = bridge {
        b.configure_backend(&mut backend);
    }
    backend.set_viewport(surface_id, viewport);
    StoreWireReplica::new(backend, core_realization_order())
}

/// Window-independent controller driving rendering, hit-test -> event dispatch, 2-tier hot
/// reload, and Frame-0 `frame0.nv02` persistence for any [`DesktopApp`].
pub struct DesktopSession<A: DesktopApp> {
    pub(crate) app: A,
    pub(crate) replica: StoreWireReplica<ShellSkiaBackend>,
    pub(crate) layout_choice: LayoutEngineChoice,
    pub(crate) host_bridge: Option<Arc<dyn DesktopHostBridge>>,
    pub(crate) surface_id: SurfaceId,
    retained_clock: nv_runtime::RetainedFrameClock,
    pub(crate) viewport: Viewport,
    pub(crate) physical_size: (u32, u32),
    pub(crate) offscreen_mode: OffscreenMode,
    pub(crate) pixel_buffer: PixelBuffer,
    pub(crate) pixel_buffer_dirty: bool,
    pub(crate) clear_color: ColorRgba,
    pub(crate) cursor_logical: (f32, f32),
    pub(crate) pointer_buttons: u16,
    pub(crate) modifiers: winit::keyboard::ModifiersState,
    pub(crate) latched_scroll_target: Option<NodeId>,
    pub(crate) drag: crate::drag::DragSession,
    pub(crate) debug_overlay: Box<dyn DebugOverlayHost>,
    pub(crate) transient_overlay: Option<Box<dyn TransientOverlayHost>>,
    pub(crate) transient_overlay_mouse: crate::pointer::overlay_scrub::TransientOverlayMouseState,
    /// Optional touch contact latched by an open transient overlay.
    pub(crate) transient_overlay_touch: Option<u32>,
    pub(crate) focus_press: nativeview_engine::FocusPress,
    #[cfg(feature = "devtools")]
    pub(crate) devtools: nativeview_layout::DevToolsAgent,
    pub(crate) picker_suppress_up: bool,
    pub(crate) text_exchange: Box<dyn TextExchange>,
    pub(crate) paste_snapshot_scratch: nativeview_engine::PasteClipboardSnapshot,
    pub(crate) canvas_selection: crate::input::selection::SceneTextSelectionState,
    pub(crate) status_banner: Option<String>,
    pub(crate) pending_dev_statuses: Vec<String>,
    pub(crate) show_hud: bool,
    pub(crate) last_frame_bytes: Vec<u8>,
    pub(crate) frame_counter: FrameId,
    pub(crate) store_generation: u32,
    pub(crate) a11y_synced_wire_frame: u64,
    pub(crate) a11y_dirty_nodes: Vec<NodeId>,
    pub(crate) a11y_needs_full_sync: bool,
    pub(crate) last_telemetry: Option<FrameTelemetry>,
    pub(crate) frame_clock: nativeview_engine::ext::frame::FrameClock,
    #[cfg(not(target_os = "macos"))] pub(crate) monotonic_origin: Instant,
    #[cfg(target_os = "macos")] pub(crate) monotonic_origin_ns: u64,
    pub(crate) tick_wake_bridge: Arc<nativeview_engine::WakeBridge>,
    pub(crate) tick_hooks: nativeview_engine::FrameTickRegistry,
    pub(crate) app_tick_hooks: SharedTickHooks,
    pub(crate) app_deadline: nativeview_engine::FrameDeadline,
    pub(crate) event_batch_scratch: EventBatchBuf,
    /// Reusable deduplicated node list across coalesced wheel/scroll input steps.
    pub(crate) scroll_changed_scratch: Vec<NodeId>,
    /// The one raw pointer sample fed to the core pointer stage (`crate::pointer`).
    pub(crate) raw_pointer_scratch: EventBatchBuf,
    /// Reusable batch of a routed close request (`crate::app_dispatch`).
    pub(crate) close_request_batch: EventBatchBuf,
    /// Pre-dispatch key interceptors (`crate::key_routing`) and the consuming one's result.
    pub(crate) key_interceptors: crate::key_routing::ShellKeyInterceptors<A>,
    pub(crate) key_route: crate::key_routing::KeyRouteResult,
    pub(crate) gpu_surface: Option<GpuSurface>, pub(crate) last_font_scale_x1000: Option<u16>, pub(crate) last_keyboard_insets: Option<nativeview_abi::KeyboardInsets>,
}

impl<A: DesktopApp> DesktopSession<A> {
    /// Creates a new [`DesktopSession`] using the default Taffy layout engine and no host bridge.
    pub fn new(
        app: A,
        surface_id: SurfaceId,
        viewport: Viewport,
        clear_color: ColorRgba,
        show_hud: bool,
    ) -> Self {
        Self::with_engine(app, surface_id, viewport, clear_color, show_hud, Box::new(nativeview_layout::TaffyStoreLayout::new()))
    }

    fn with_engine(
        app: A, surface_id: SurfaceId, viewport: Viewport, clear_color: ColorRgba, show_hud: bool, layout: DynLayoutEngine,
    ) -> Self {
        let replica = new_shell_skia_replica_with_layout(surface_id, viewport, layout);
        Self::from_parts(app, replica, PixelBuffer::new(0, 0), Vec::new(), surface_id, viewport, clear_color, show_hud)
    }

    /// Creates a new [`DesktopSession`] with an explicit [`LayoutEngineChoice`].
    pub fn new_with_layout(
        app: A, surface_id: SurfaceId, viewport: Viewport, clear_color: ColorRgba, show_hud: bool, layout_choice: LayoutEngineChoice,
    ) -> Result<Self, DesktopHostError> {
        Self::new_with_bridge(app, surface_id, viewport, clear_color, show_hud, layout_choice, None)
    }

    /// Creates a new [`DesktopSession`] with an explicit layout engine and optional [`DesktopHostBridge`].
    pub fn new_with_bridge(
        app: A,
        surface_id: SurfaceId,
        viewport: Viewport,
        clear_color: ColorRgba,
        show_hud: bool,
        layout_choice: LayoutEngineChoice,
        bridge: Option<Arc<dyn DesktopHostBridge>>,
    ) -> Result<Self, DesktopHostError> {
        let layout = layout_choice.build_layout_engine_with(bridge.as_deref())?;
        let mut session = Self::with_engine(app, surface_id, viewport, clear_color, show_hud, layout)
            .with_layout_choice(layout_choice);
        if let Some(b) = bridge {
            session.attach_host_bridge(b);
        }
        Ok(session)
    }

    /// Attaches `bridge` (overlay, text exchange, and host-bridge slot) without re-running
    /// [`DesktopHostBridge::configure_backend`] — for replicas already configured via
    /// [`new_shell_skia_replica_with_bridge`] or [`prewarm_frame0_into_replica`].
    pub fn attach_configured_host_bridge(&mut self, bridge: Arc<dyn DesktopHostBridge>) {
        self.debug_overlay = bridge.create_debug_overlay();
        let overlay = bridge.create_transient_overlay(self.replica.backend_mut());
        self.set_transient_overlay(overlay);
        self.text_exchange = bridge.create_text_exchange();
        self.host_bridge = Some(bridge);
    }

    /// Configures the backend with `bridge` and attaches its debug overlay and text exchange.
    pub fn attach_host_bridge(&mut self, bridge: Arc<dyn DesktopHostBridge>) {
        bridge.configure_backend(self.replica.backend_mut());
        self.attach_configured_host_bridge(bridge);
        let _ = self.report_host_environment();
        if self.replica.store().frame() > 0 {
            let (store, backend) = self.replica.store_and_backend_mut();
            let _ = nativeview_engine::StoreBackend::commit(backend, store, &nativeview_store::ChangeSet::default());
            self.pixel_buffer_dirty = true;
        }
    }

    /// Constructs a [`DesktopSession`] from pre-built replica, pixel buffer, and frame bytes
    /// (for example after Frame-0 pre-warming).
    #[allow(clippy::too_many_arguments)]
    pub fn from_parts(
        app: A,
        replica: StoreWireReplica<ShellSkiaBackend>,
        pixel_buffer: PixelBuffer,
        last_frame_bytes: Vec<u8>,
        surface_id: SurfaceId,
        viewport: Viewport,
        clear_color: ColorRgba,
        show_hud: bool,
    ) -> Self {
        let has_pixels = pixel_buffer.width() > 0 && pixel_buffer.height() > 0;
        let physical_size = if has_pixels {
            (pixel_buffer.width(), pixel_buffer.height())
        } else {
            (
                ((viewport.width * viewport.scale_factor).round() as u32).max(1),
                ((viewport.height * viewport.scale_factor).round() as u32).max(1),
            )
        };
        let (tick_wake_bridge, tick_hooks, app_tick_hooks) = {
            let b = Arc::new(nativeview_engine::WakeBridge::new());
            let w1 = Arc::clone(&b);
            let w2 = Arc::clone(&b);
            (
                b,
                nativeview_engine::FrameTickRegistry::with_on_wake(Arc::new(move || w1.trigger())),
                SharedTickHooks::with_on_wake(Arc::new(move || w2.trigger())),
            )
        };
        let mut session = Self {
            app,
            replica,
            layout_choice: LayoutEngineChoice::Taffy,
            host_bridge: None,
            surface_id,
            retained_clock: nv_runtime::RetainedFrameClock::new(60_000),
            viewport,
            physical_size,
            offscreen_mode: OffscreenMode::Lazy,
            pixel_buffer,
            pixel_buffer_dirty: !has_pixels,
            clear_color,
            cursor_logical: (0.0, 0.0),
            pointer_buttons: 0,
            modifiers: winit::keyboard::ModifiersState::empty(),
            latched_scroll_target: None,
            drag: crate::drag::DragSession::default(),
            debug_overlay: Box::new(NoopDebugOverlay),
            transient_overlay: None,
            transient_overlay_mouse: Default::default(),
            transient_overlay_touch: None,
            focus_press: Default::default(),
            #[cfg(feature = "devtools")]
            devtools: nativeview_layout::DevToolsAgent::new(),
            picker_suppress_up: false,
            text_exchange: default_text_exchange(), paste_snapshot_scratch: Default::default(),
            canvas_selection: crate::input::selection::SceneTextSelectionState::default(),
            status_banner: None,
            pending_dev_statuses: Vec::new(),
            show_hud,
            last_frame_bytes,
            frame_counter: FrameId::ZERO,
            store_generation: 1,
            a11y_synced_wire_frame: 0,
            a11y_dirty_nodes: Vec::new(),
            a11y_needs_full_sync: false,
            last_telemetry: None,
            frame_clock: nativeview_engine::ext::frame::FrameClock::new(),
            #[cfg(not(target_os = "macos"))] monotonic_origin: Instant::now(),
            #[cfg(target_os = "macos")] monotonic_origin_ns: crate::surface::vsync::mach_uptime_ns(),
            tick_wake_bridge,
            tick_hooks,
            app_tick_hooks,
            app_deadline: nativeview_engine::FrameDeadline::default(),
            event_batch_scratch: EventBatchBuf::with_capacity(4, 64),
            scroll_changed_scratch: Vec::with_capacity(4),
            raw_pointer_scratch: EventBatchBuf::with_capacity(1, 32),
            close_request_batch: Self::new_close_request_batch(),
            key_interceptors: Self::shell_key_interceptors(),
            key_route: Ok(true),
            gpu_surface: None, last_font_scale_x1000: None, last_keyboard_insets: None,
        };
        session
            .replica
            .backend_mut()
            .register_frame_hook(AppTickHooksCompositorHook::new(
                session.app_tick_hooks.clone(),
            ));
        let _ = session.app.bind_tick_hooks(Some(session.app_tick_hooks.clone()));
        let _ = session.report_host_environment();
        session.app.apply_initial_viewport(session.surface_id, session.viewport);
        session
    }

    /// Returns the current physical surface `(width, height)` in pixels.
    #[inline]
    pub fn physical_size(&self) -> (u32, u32) {
        self.physical_size
    }

    /// Returns the active [`OffscreenMode`] governing offscreen surface allocation.
    #[inline]
    pub fn offscreen_mode(&self) -> OffscreenMode {
        self.offscreen_mode
    }

    /// Returns `true` if a lazy offscreen [`GpuSurface`] is currently allocated.
    #[inline]
    pub fn has_offscreen_gpu_surface(&self) -> bool {
        self.gpu_surface.is_some()
    }

    /// Updates offscreen rasterization policy: live window modes (`HardwareWindow`, `CpuOnly`)
    /// drop any persistent offscreen `GpuSurface` and `PixelBuffer` so presentation happens
    /// strictly on `RedrawRequested` with zero intermediate framebuffer copy.
    pub fn set_offscreen_mode(&mut self, mode: OffscreenMode) {
        self.offscreen_mode = mode;
        if mode != OffscreenMode::Lazy {
            self.gpu_surface = None;
            self.pixel_buffer = PixelBuffer::new(0, 0);
            self.pixel_buffer_dirty = true;
        }
    }

    #[inline]
    pub(crate) fn clear_latched_scroll_target(&mut self) {
        self.latched_scroll_target = None;
    }

    /// Trims any lazily allocated offscreen Skia surface caches and registered plugin caches on
    /// OS memory pressure.
    pub fn trim_memory(&mut self, level: MemoryPressureLevel) {
        self.replica.backend().trim_memory(level);
        if let Some(surface) = self.gpu_surface.as_mut() {
            surface.trim_gpu_memory(level);
        }
    }

    /// Drains any pending settled scroll-snap nodes into `event_batch_scratch` and dispatches
    /// them to the app with zero steady-state allocations.
    pub(crate) fn dispatch_pending_scroll_snaps(&mut self) -> bool {
        if self.replica.backend().last_physics_snapped_nodes().is_empty() {
            return false;
        }
        let mut batch = std::mem::take(&mut self.event_batch_scratch);
        batch.clear();
        let ts = TimestampUs(now_us());
        {
            let (store, backend) = self.replica.store_and_backend_mut();
            let scene = backend.layout_tree().scene();
            scene.push_scroll_snap_events(
                store,
                self.surface_id,
                ts,
                scene.last_physics_snapped_nodes(),
                false,
                &mut batch,
            );
            backend.clear_physics_snapped_nodes();
        }
        let handled = if !batch.is_empty() {
            self.dispatch_app_events(batch.as_validated())
        } else {
            false
        };
        self.event_batch_scratch = batch;
        handled
    }

    /// Dispatches a direct typed [`DesktopHostEvent`] into the mounted app.
    pub fn dispatch_host_event(&mut self, event: &DesktopHostEvent) -> bool {
        let mut scale_invalidated = false;
        let mut snap_handled = false;
        let mut reduced_snapped_visual = false;
        if let DesktopHostEvent::DirectEvent {
            reduce_animations,
            font_scale_x1000,
            ..
        } = event
        {
            if let Some(rm) = reduce_animations {
                let (store, backend) = self.replica.store_and_backend_mut();
                backend.set_reduce_animations(store, *rm);
                if !backend.last_physics_snapped_nodes().is_empty() {
                    reduced_snapped_visual = true;
                    snap_handled = self.dispatch_pending_scroll_snaps();
                }
            }
            if let Some(fs) = font_scale_x1000 {
                if self.last_font_scale_x1000.is_some_and(|prev| prev != *fs) {
                    self.replica.backend_mut().invalidate_text_scale();
                    self.pixel_buffer_dirty = true;
                    scale_invalidated = true;
                }
                self.last_font_scale_x1000 = Some(*fs);
            }
        }
        let mut app_handled = self.app.dispatch_host_event(event);
        if let DesktopHostEvent::DirectEvent { font_scale_x1000: Some(fs), .. } = event {
            // Propagate OS dynamic text scaling to the app's `TextScale` trait identically to
            // native host shells (`NV_EVENT_WINDOW_TEXT_SCALE`).
            let scale = if *fs == 0 { 1.0f32 } else { f32::from(*fs) / 1000.0 };
            const LEN: usize = match nativeview_abi::single_record_batch_len(4) { Some(n) => n, None => 0 };
            let mut buf = [0u8; LEN];
            if let Ok(batch) = nativeview_abi::encode_single_push_into(
                &mut buf,
                nativeview_abi::NV_SERVICE_WINDOW,
                nativeview_abi::NV_EVENT_WINDOW_TEXT_SCALE,
                &scale.to_le_bytes(),
            ) {
                app_handled |= self.app.dispatch_host_batch(batch);
            }
        }
        if let DesktopHostEvent::DirectEvent { reduce_animations: Some(rm), .. } = event {
            // The OS preference also reaches the app's `ReducedMotion` trait, which declarative
            // motion (presence, content transitions) reads to swap movement for a cross-fade.
            const LEN: usize = match nativeview_abi::single_record_batch_len(4) { Some(n) => n, None => 0 };
            let mut buf = [0u8; LEN];
            if let Ok(batch) = nativeview_abi::encode_single_push_into(
                &mut buf,
                nativeview_abi::NV_SERVICE_WINDOW,
                nativeview_abi::NV_EVENT_WINDOW_REDUCED_MOTION,
                &u32::from(*rm).to_le_bytes(),
            ) {
                app_handled |= self.app.dispatch_host_batch(batch);
            }
            let now_ms = self.monotonic_now_ms();
            self.tick_hooks.set_reduced_motion(*rm, now_ms);
            if !self.tick_hooks.next_demand(now_ms).is_idle() {
                self.tick_wake_bridge.trigger();
            }
        }
        if scale_invalidated && !app_handled {
            let _ = self.replica.commit_changes(&ChangeSet::default());
        }
        if snap_handled {
            let _ = self.render_and_rasterize();
        } else if reduced_snapped_visual {
            self.pixel_buffer_dirty = true;
        }
        app_handled || snap_handled || reduced_snapped_visual || scale_invalidated
    }

    /// Dispatches a canonical `NvHostEventBatch` (`NVHB` v1) drained from `CompletionSink`.
    pub fn dispatch_host_batch(&mut self, batch: &[u8]) -> bool {
        self.app.dispatch_host_batch(batch)
    }

    /// Reports the backend's host environment (Skia toolkit, registered table systems) to the
    /// app. Runs whenever the backend's systems or the app instance change, before the next
    /// frame: controls choose native leaves or their own drawing when they mount.
    pub fn report_host_environment(&mut self) -> bool {
        let batch = self.replica.backend().host_environment_batch();
        self.app.dispatch_host_batch(&batch)
    }

    /// Pushes hardware or simulated [`nativeview_abi::DisplayCutout`] geometry to the app via the
    /// canonical zero-alloc `NV_EVENT_WINDOW_DISPLAY_CUTOUT` host event.
    pub fn set_display_cutout(&mut self, cutout: nativeview_abi::DisplayCutout) -> bool {
        let (payload, len) = cutout.to_le_bytes();
        const MAX_BATCH: usize = match nativeview_abi::single_record_batch_len(
            nativeview_abi::NV_DISPLAY_CUTOUT_MAX_BYTES as usize,
        ) {
            Some(n) => n,
            None => 0,
        };
        let mut buf = [0u8; MAX_BATCH];
        match nativeview_abi::encode_single_push_into(
            &mut buf,
            nativeview_abi::NV_SERVICE_WINDOW,
            nativeview_abi::NV_EVENT_WINDOW_DISPLAY_CUTOUT,
            &payload[..len],
        ) {
            Ok(batch) => self.app.dispatch_host_batch(batch),
            Err(_) => false,
        }
    }

    /// Drains queued Direct-First (`NV_IFACE_DIRECT_HOST = 6`) completions and push events.
    pub fn drain_direct_host_events(&mut self) -> bool {
        self.app.drain_direct_host_events()
    }

    /// Returns this session's active host-services owner tag (0 when unbound).
    pub fn host_owner_tag(&self) -> u64 {
        self.app.host_owner_tag()
    }

    /// Returns this session's live Direct-First [`SurfaceToken`] (`SurfaceToken::NULL` if unbound).
    pub fn direct_surface_token(&self) -> SurfaceToken {
        self.app.direct_surface_token()
    }

    /// Updates physical surface dimensions and HiDPI scale factor, then re-layouts and re-blits.
    pub fn resize(
        &mut self,
        physical_width: u32,
        physical_height: u32,
        scale_factor: f32,
    ) -> Result<(), DesktopHostError> {
        // A minimized window has no drawable. Keep the last viewport until restore.
        if physical_width == 0 || physical_height == 0 {
            return Ok(());
        }
        let scale = nativeview_layout::sanitize_scale_factor(scale_factor);
        self.physical_size = (physical_width, physical_height);
        self.viewport = Viewport {
            width: physical_width as f32 / scale,
            height: physical_height as f32 / scale,
            scale_factor: scale,
        };
        self.commit_viewport(true)
    }

    /// Preserves the logical viewport until the OS applies the new physical extent.
    pub fn set_scale_factor(&mut self, scale_factor: f32) -> Result<(), DesktopHostError> {
        let scale = nativeview_layout::sanitize_scale_factor(scale_factor);
        if (self.viewport.scale_factor - scale).abs() <= f32::EPSILON {
            return Ok(());
        }
        self.viewport.scale_factor = scale;
        self.commit_viewport(false)
    }

    fn commit_viewport(&mut self, resize: bool) -> Result<(), DesktopHostError> {
        self.replica.backend_mut().set_viewport(self.surface_id, self.viewport);
        self.pixel_buffer_dirty = true;
        self.a11y_needs_full_sync = true;
        // A handled viewport event can produce a clean frame (or an asynchronous pair reply).
        // Only a real wire commit consumes the backend's pending viewport change.
        let render = resize && (self.notify_viewport_resize() || self.last_frame_bytes.is_empty());
        if !render || !self.ingest_frames()? {
            self.replica.commit_changes(&ChangeSet::default())?;
            if self.dispatch_changed_layout_events() {
                self.ingest_frame()?;
            }
        }
        self.rasterize_current();
        Ok(())
    }

    /// Ingests the next app or queued remote frame into `SkiaBackend` without allocating or
    /// rasterizing an offscreen CPU/GPU `PixelBuffer`, running bounded multi-pass post-commit
    /// focus recovery and dynamic-height layout-feedback settle passes before returning.
    pub fn ingest_frame(&mut self) -> Result<(), DesktopHostError> {
        self.ingest_frames().map(|_| ())
    }

    fn ingest_frames(&mut self) -> Result<bool, DesktopHostError> {
        let mut committed = false;
        for pass in 0..MAX_INGEST_FEEDBACK_PASSES {
            let mut saw_queued = false;
            let mut frame_committed = false;
            while let Some((is_keyframe, bytes)) = self.app.take_queued_wire_frame() {
                saw_queued = true;
                if bytes.is_empty() {
                    continue;
                }
                let prev_reset_epoch = self.replica.reset_epoch();
                let res = if is_keyframe {
                    self.replica.submit_nv02_keyframe(&bytes)
                } else {
                    self.replica.submit_nv02_frame(&bytes)
                };
                match res {
                    Ok(_) => {
                        frame_committed = true;
                        if self.replica.reset_epoch() != prev_reset_epoch {
                            self.store_generation = self.store_generation.wrapping_add(1).max(1);
                            self.a11y_synced_wire_frame = 0;
                            self.latched_scroll_target = None;
                            self.debug_overlay.reset();
                            if let Some(ov) = self.transient_overlay.as_mut() {
                                let _ = ov.dismiss(self.surface_id, TimestampUs(now_us()), None);
                            }
                        }
                        self.debug_overlay.record_commit(self.replica.backend(), self.replica.store(), self.replica.last_changes());
                        self.tick_hooks.refresh_active_with_store(self.replica.store(), self.replica.last_changes(), self.monotonic_now_ms());
                        self.app.on_queued_wire_frame_applied(is_keyframe);
                        self.last_frame_bytes = bytes;
                        self.pixel_buffer_dirty = true;
                    }
                    Err(_) => {
                        self.app.on_queued_wire_frame_error();
                        break;
                    }
                }
            }
            if self.app.uses_queued_wire_frames() {
                let (mut ks, mut cb) = (std::mem::take(&mut self.event_batch_scratch), std::mem::take(&mut self.close_request_batch));
                let _ = self.app.route_pending_remote_outcomes(self.replica.backend().layout_tree().scene(), &mut ks, &mut cb);
                (self.event_batch_scratch, self.close_request_batch) = (ks, cb);
            }
            if !saw_queued && !self.app.uses_queued_wire_frames() {
                let frame_id = self.retained_clock.next_frame(now_us());
                self.app.set_host_text_measurer(self.replica.backend().host_text_measurer());
                let bytes = self.app.render(frame_id);
                if !bytes.is_empty() {
                    let prev_reset_epoch = self.replica.reset_epoch();
                    self.replica.submit_nv02_frame(bytes)?;
                    frame_committed = true;
                    if self.replica.reset_epoch() != prev_reset_epoch {
                        self.store_generation = self.store_generation.wrapping_add(1).max(1);
                        self.a11y_synced_wire_frame = 0;
                        self.latched_scroll_target = None;
                        self.debug_overlay.reset();
                        if let Some(ov) = self.transient_overlay.as_mut() {
                            let _ = ov.dismiss(self.surface_id, TimestampUs(now_us()), None);
                        }
                    }
                    self.last_frame_bytes.clear();
                    self.last_frame_bytes.extend_from_slice(bytes);
                    self.debug_overlay.record_commit(self.replica.backend(), self.replica.store(), self.replica.last_changes());
                    self.tick_hooks.refresh_active_with_store(self.replica.store(), self.replica.last_changes(), self.monotonic_now_ms());
                    self.pixel_buffer_dirty = true;
                }
            }
            committed |= frame_committed;
            if !self.dispatch_post_commit_events(pass, frame_committed) {
                break;
            }
        }
        Ok(committed)
    }

    /// Renders a frame (or drains ordered queued remote frames) into `SkiaBackend` and rasterizes.
    pub fn render_and_rasterize(&mut self) -> Result<&PixelBuffer, DesktopHostError> {
        self.ingest_frame()?;
        self.rasterize_current();
        Ok(&self.pixel_buffer)
    }
}
