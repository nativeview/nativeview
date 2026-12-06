//! Window-independent controller driving rendering, resize, swapchain presentation, 2-tier hot
//! reload, and snapshot persistence for any [`DesktopApp`]. Interactive click/scroll/focus/
//! keyboard/IME dispatch methods live in [`crate::input`].

use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use nativeview_abi::{
    ColorRgba, EventBatchBuf, EventFlags, FrameId, NodeId, SurfaceId, SurfaceToken, TimestampUs,
};
use nativeview_backend_skia::gpu::{FrameTelemetry, GpuBackendKind, MemoryPressureLevel};
use nativeview_backend_skia::{CursorKind, GpuSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend};
use nativeview_engine::{LayoutRect, StoreBackend, StoreWireReplica, Viewport};
use nativeview_layout::DynLayoutEngine;
use nativeview_store::{ChangeSet, NodeStore};
use nativeview_tables::tables::{core_realization_order, register_core_tables};

use crate::debug_overlay::{DebugOverlayHost, NoopDebugOverlay};
use crate::host_bridge::{DesktopHostBridge, DesktopHostEvent};
pub use crate::session_raster::prewarm_frame0_into_replica;

pub(crate) mod raster;
#[cfg(test)]
mod pair_tests;
use crate::text_exchange::{default_text_exchange, TextExchange};
use crate::{DesktopApp, DesktopHostError, LayoutEngineChoice};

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
    next_frame_id: FrameId,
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
    pub(crate) picker_suppress_up: bool,
    pub(crate) text_exchange: Box<dyn TextExchange>,
    pub(crate) status_banner: Option<String>,
    pub(crate) show_hud: bool,
    pub(crate) last_frame_bytes: Vec<u8>,
    pub(crate) frame_counter: FrameId,
    pub(crate) store_generation: u32,
    pub(crate) a11y_synced_wire_frame: u64,
    pub(crate) a11y_dirty_nodes: Vec<NodeId>,
    pub(crate) a11y_needs_full_sync: bool,
    pub(crate) last_telemetry: Option<FrameTelemetry>,
    /// Wall-clock instant of the previous animation tick (`None` while idle).
    pub(crate) frame_clock: nativeview_engine::ext::frame::FrameClock,
    pub(crate) monotonic_origin: Instant,
    pub(crate) tick_wake_bridge: Arc<nativeview_engine::WakeBridge>,
    pub(crate) tick_hooks: nativeview_engine::FrameTickRegistry,
    /// Reusable event batch scratch buffer for zero-alloc keydown & focus-recovery dispatch.
    pub(crate) event_batch_scratch: EventBatchBuf,
    /// The one raw pointer sample fed to the core pointer stage (`crate::pointer`).
    pub(crate) raw_pointer_scratch: EventBatchBuf,
    /// Reusable batch of a routed close request (`crate::app_dispatch`).
    pub(crate) close_request_batch: EventBatchBuf,
    /// Pre-dispatch key interceptors (`crate::key_routing`) and the consuming one's result.
    pub(crate) key_interceptors: crate::key_routing::ShellKeyInterceptors<A>,
    pub(crate) key_route: crate::key_routing::KeyRouteResult,
    pub(crate) gpu_surface: Option<GpuSurface>,
}

impl<A: DesktopApp> DesktopSession<A> {
    pub fn new(
        app: A,
        surface_id: SurfaceId,
        viewport: Viewport,
        clear_color: ColorRgba,
        show_hud: bool,
    ) -> Self {
        Self::new_with_layout(
            app,
            surface_id,
            viewport,
            clear_color,
            show_hud,
            LayoutEngineChoice::Taffy,
        )
        .expect("default Taffy layout engine")
    }

    pub fn new_with_layout(
        app: A,
        surface_id: SurfaceId,
        viewport: Viewport,
        clear_color: ColorRgba,
        show_hud: bool,
        layout_choice: LayoutEngineChoice,
    ) -> Result<Self, DesktopHostError> {
        Self::new_with_bridge(app, surface_id, viewport, clear_color, show_hud, layout_choice, None)
    }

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
        let replica = new_shell_skia_replica_with_layout(surface_id, viewport, layout);
        let mut session = Self::from_parts(
            app,
            replica,
            PixelBuffer::new(0, 0),
            Vec::new(),
            surface_id,
            viewport,
            clear_color,
            show_hud,
        )
        .with_layout_choice(layout_choice);
        if let Some(b) = bridge {
            session.attach_host_bridge(b);
        }
        Ok(session)
    }

    pub fn with_layout_choice(mut self, layout_choice: LayoutEngineChoice) -> Self {
        self.layout_choice = layout_choice;
        self
    }

    /// Attaches `bridge` (overlay, text exchange, and host-bridge slot) without re-running
    /// [`DesktopHostBridge::configure_backend`] — for replicas already configured via
    /// [`new_shell_skia_replica_with_bridge`] or [`prewarm_frame0_into_replica`].
    pub fn attach_configured_host_bridge(&mut self, bridge: Arc<dyn DesktopHostBridge>) {
        self.debug_overlay = bridge.create_debug_overlay();
        self.text_exchange = bridge.create_text_exchange();
        self.host_bridge = Some(bridge);
    }

    pub fn attach_host_bridge(&mut self, bridge: Arc<dyn DesktopHostBridge>) {
        bridge.configure_backend(self.replica.backend_mut());
        self.attach_configured_host_bridge(bridge);
        if self.replica.store().frame() > 0 {
            let (store, backend) = self.replica.store_and_backend_mut();
            let _ = nativeview_engine::StoreBackend::commit(backend, store, &nativeview_store::ChangeSet::default());
            self.pixel_buffer_dirty = true;
        }
    }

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
        let (tick_wake_bridge, tick_hooks) = {
            let b = Arc::new(nativeview_engine::WakeBridge::new());
            let w = Arc::clone(&b);
            (b, nativeview_engine::FrameTickRegistry::with_on_wake(Arc::new(move || w.trigger())))
        };
        Self {
            app,
            replica,
            layout_choice: LayoutEngineChoice::Taffy,
            host_bridge: None,
            surface_id,
            next_frame_id: FrameId(1),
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
            picker_suppress_up: false,
            text_exchange: default_text_exchange(),
            status_banner: None,
            show_hud,
            last_frame_bytes,
            frame_counter: FrameId::ZERO,
            store_generation: 1,
            a11y_synced_wire_frame: 0,
            a11y_dirty_nodes: Vec::new(),
            a11y_needs_full_sync: false,
            last_telemetry: None,
            frame_clock: nativeview_engine::ext::frame::FrameClock::new(),
            monotonic_origin: Instant::now(),
            tick_wake_bridge,
            tick_hooks,
            event_batch_scratch: EventBatchBuf::with_capacity(4, 64),
            raw_pointer_scratch: EventBatchBuf::with_capacity(1, 32),
            close_request_batch: Self::new_close_request_batch(),
            key_interceptors: Self::shell_key_interceptors(),
            key_route: Ok(true),
            gpu_surface: None,
        }
    }

    #[inline]
    pub fn physical_size(&self) -> (u32, u32) {
        self.physical_size
    }

    #[inline]
    pub fn offscreen_mode(&self) -> OffscreenMode {
        self.offscreen_mode
    }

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

    #[inline]
    pub fn store_generation(&self) -> u32 {
        self.store_generation
    }

    pub fn app(&self) -> &A {
        &self.app
    }

    pub fn app_mut(&mut self) -> &mut A {
        &mut self.app
    }

    pub fn backend(&self) -> &ShellSkiaBackend {
        self.replica.backend()
    }

    pub fn backend_mut(&mut self) -> &mut ShellSkiaBackend {
        self.replica.backend_mut()
    }

    pub fn store(&self) -> &NodeStore {
        self.replica.store()
    }

    pub fn active_cursor(&self) -> CursorKind {
        self.drag
            .active_cursor()
            .unwrap_or_else(|| self.replica.backend().current_cursor(self.replica.store()))
    }

    pub fn pixel_buffer(&self) -> &PixelBuffer {
        &self.pixel_buffer
    }

    pub fn last_frame_bytes(&self) -> &[u8] {
        &self.last_frame_bytes
    }

    pub fn viewport(&self) -> Viewport {
        self.viewport
    }

    pub fn status_banner(&self) -> Option<&str> {
        self.status_banner.as_deref()
    }

    pub fn set_status_banner(&mut self, banner: Option<String>) {
        if self.status_banner != banner {
            self.status_banner = banner;
            self.pixel_buffer_dirty = true;
        }
    }

    pub fn focused_node(&self) -> Option<NodeId> {
        self.replica.backend().focused_node()
    }

    pub fn layout_of(&self, node_id: NodeId) -> Option<LayoutRect> {
        self.replica.backend().layout_tree().layout_of(node_id)
    }

    pub fn selected_text(&self) -> Option<String> {
        self.replica
            .backend()
            .focused_selected_text(self.replica.store())
    }

    /// Logical viewport rectangle of the live caret or active IME preedit span.
    pub fn ime_cursor_rect_logical(&self) -> Option<LayoutRect> {
        self.replica.backend().ime_cursor_rect(self.replica.store())
    }

    /// Physical-pixel viewport rectangle of the live caret or active IME preedit span.
    pub fn ime_cursor_rect_physical(&self) -> Option<LayoutRect> {
        let r = self.ime_cursor_rect_logical()?;
        let s = self.viewport.scale_factor;
        Some(LayoutRect {
            x: r.x * s,
            y: r.y * s,
            width: r.width * s,
            height: r.height * s,
        })
    }

    pub fn with_text_exchange(mut self, exchange: Box<dyn TextExchange>) -> Self {
        self.text_exchange = exchange;
        self
    }

    pub fn set_text_exchange(&mut self, exchange: Box<dyn TextExchange>) {
        self.text_exchange = exchange;
    }

    pub fn text_exchange_mut(&mut self) -> &mut dyn TextExchange {
        self.text_exchange.as_mut()
    }

    pub fn active_backend(&self) -> GpuBackendKind {
        self.gpu_surface
            .as_ref()
            .map_or(GpuBackendKind::CpuRaster, GpuSurfaceBackend::kind)
    }

    pub fn last_frame_telemetry(&self) -> Option<&FrameTelemetry> {
        self.last_telemetry.as_ref()
    }

    /// Dispatches a direct typed [`DesktopHostEvent`] into the mounted app.
    pub fn dispatch_host_event(&mut self, event: &DesktopHostEvent) -> bool {
        if let DesktopHostEvent::DirectEvent {
            reduce_animations: Some(rm),
            ..
        } = event
        {
            let (store, backend) = self.replica.store_and_backend_mut();
            backend.set_reduce_animations(store, *rm);
        }
        self.app.dispatch_host_event(event)
    }

    /// Dispatches a canonical `NvHostEventBatch` (`NVHB` v1) drained from `CompletionSink`.
    pub fn dispatch_host_batch(&mut self, batch: &[u8]) -> bool {
        self.app.dispatch_host_batch(batch)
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

    pub fn cursor_logical(&self) -> (f32, f32) {
        self.cursor_logical
    }

    /// Updates physical surface dimensions and HiDPI scale factor, then re-layouts and re-blits.
    pub fn resize(
        &mut self,
        physical_width: u32,
        physical_height: u32,
        scale_factor: f32,
    ) -> Result<(), DesktopHostError> {
        let pw = physical_width.max(1);
        let ph = physical_height.max(1);
        let scale = if scale_factor.is_finite() && scale_factor > 0.0 { scale_factor } else { 1.0 };
        self.physical_size = (pw, ph);
        self.viewport = Viewport {
            width: pw as f32 / scale,
            height: ph as f32 / scale,
            scale_factor: scale,
        };
        self.replica
            .backend_mut()
            .set_viewport(self.surface_id, self.viewport);
        if self.offscreen_mode == OffscreenMode::Lazy {
            self.pixel_buffer.resize(pw, ph);
        }
        self.pixel_buffer_dirty = true;

        let app_handled_resize = self.notify_viewport_resize();
        self.a11y_needs_full_sync = true;

        if app_handled_resize || self.last_frame_bytes.is_empty() {
            self.render_and_rasterize()?;
        } else {
            self.replica.commit_changes(&ChangeSet::default())?;
            self.rasterize_current();
        }
        Ok(())
    }

    /// Updates only the logical-to-physical scale factor while preserving the current logical
    /// viewport extent so interim `CursorMoved`, IME, and a11y coordinates stay aligned
    /// between `ScaleFactorChanged` and the OS-applied `Resized` physical extent.
    pub fn set_scale_factor(&mut self, scale_factor: f32) -> Result<(), DesktopHostError> {
        let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
            scale_factor
        } else {
            1.0
        };
        if (self.viewport.scale_factor - scale).abs() <= f32::EPSILON {
            return Ok(());
        }
        self.viewport.scale_factor = scale;
        self.replica
            .backend_mut()
            .set_viewport(self.surface_id, self.viewport);
        self.pixel_buffer_dirty = true;
        self.a11y_needs_full_sync = true;
        self.replica.commit_changes(&ChangeSet::default())?;
        if self.offscreen_mode == OffscreenMode::Lazy {
            self.rasterize_current();
        }
        Ok(())
    }

    /// Ingests the next app or queued remote frame into `SkiaBackend` without allocating or
    /// rasterizing an offscreen CPU/GPU `PixelBuffer`, running bounded 1-pass post-commit
    /// unmount focus recovery before returning.
    pub fn ingest_frame(&mut self) -> Result<(), DesktopHostError> {
        for pass in 0..2u8 {
            let mut saw_queued = false;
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
                        if self.replica.reset_epoch() != prev_reset_epoch {
                            self.store_generation = self.store_generation.wrapping_add(1).max(1);
                            self.a11y_synced_wire_frame = 0;
                            self.latched_scroll_target = None;
                            self.debug_overlay.reset();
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
            if !saw_queued && !self.app.uses_queued_wire_frames() {
                let frame_id = self.next_frame_id;
                self.next_frame_id = self.next_frame_id.next();
                let bytes = self.app.render(frame_id);
                if !bytes.is_empty() {
                    let prev_reset_epoch = self.replica.reset_epoch();
                    self.replica.submit_nv02_frame(bytes)?;
                    if self.replica.reset_epoch() != prev_reset_epoch {
                        self.store_generation = self.store_generation.wrapping_add(1).max(1);
                        self.a11y_synced_wire_frame = 0;
                        self.latched_scroll_target = None;
                        self.debug_overlay.reset();
                    }
                    self.debug_overlay.record_commit(self.replica.backend(), self.replica.store(), self.replica.last_changes());
                    self.tick_hooks.refresh_active_with_store(self.replica.store(), self.replica.last_changes(), self.monotonic_origin.elapsed().as_millis() as u64);
                    self.last_frame_bytes.clear();
                    self.last_frame_bytes.extend_from_slice(bytes);
                    self.pixel_buffer_dirty = true;
                }
            }
            let Some((prev, next, focus_visible)) =
                self.replica.backend_mut().take_focus_transition()
            else {
                break;
            };
            if let Some(old_id) = prev {
                self.mark_a11y_dirty(old_id);
            }
            if let Some(new_id) = next {
                self.mark_a11y_dirty(new_id);
            }
            if pass > 0 {
                break;
            }
            let mut batch = std::mem::take(&mut self.event_batch_scratch);
            batch.clear();
            let ts = TimestampUs(now_us());
            if let Some(old_id) = prev {
                batch.push_blur(self.surface_id, old_id, ts);
            }
            if let Some(new_id) = next {
                let flags = if focus_visible {
                    EventFlags::FOCUS_VISIBLE
                } else {
                    EventFlags::EMPTY
                };
                batch.push_focus_with_flags(self.surface_id, new_id, ts, flags);
            }
            let handled = !batch.is_empty() && self.dispatch_app_events(batch.as_validated());
            self.event_batch_scratch = batch;
            if !handled {
                break;
            }
        }
        Ok(())
    }

    /// Renders a frame (or drains ordered queued remote frames) into `SkiaBackend` and rasterizes.
    pub fn render_and_rasterize(&mut self) -> Result<&PixelBuffer, DesktopHostError> {
        self.ingest_frame()?;
        self.rasterize_current();
        Ok(&self.pixel_buffer)
    }

    pub fn replica(&self) -> &StoreWireReplica<ShellSkiaBackend> {
        &self.replica
    }

    pub fn replica_mut(&mut self) -> &mut StoreWireReplica<ShellSkiaBackend> {
        &mut self.replica
    }

    pub fn set_replica(&mut self, replica: StoreWireReplica<ShellSkiaBackend>) {
        self.replica = replica;
    }

    pub fn mark_pixel_buffer_dirty(&mut self) {
        self.pixel_buffer_dirty = true;
    }
}
