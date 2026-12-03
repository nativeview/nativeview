//! Window-independent controller driving rendering, resize, swapchain presentation, 2-tier hot
//! reload, and snapshot persistence for any [`DesktopApp`]. Interactive click/scroll/focus/
//! keyboard/IME dispatch methods live in [`super::input`].

use std::path::Path;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use nve_abi::{
    ColorRgba, EventBatchBuf, EventFlags, FrameId, NodeId, SurfaceId, SurfaceToken, TimestampUs,
};
use nve_backend_skia::gpu::{
    FrameTelemetry, GpuBackendKind, GpuFramePresenter, GpuSurfaceError, GpuSwapchain,
    MemoryPressureLevel,
};
use nve_backend_skia::{CursorKind, GpuSurface, GpuSurfaceBackend, PixelBuffer, SkiaBackend};
use nve_canvas_skia::CanvasSkiaSystem;
use nve_tables::tables::{core_realization_order, register_core_tables};
use nve_engine::{
    Frame0File, Frame0Footer, Frame0Meta, LayoutRect, StoreBackend, StoreWireReplica, Viewport,
};
use nve_layout::DynLayoutEngine;
use nve_store::{ChangeSet, NveTable};
#[cfg(test)]
use nve_store::NodeStore;
use nve_motion_skia::MotionDriver;
use nve_svg_skia::SvgSkiaSystem;

use super::clipboard::{default_clipboard, ClipboardProvider};
pub(crate) use super::session_raster::prewarm_frame0_into_replica;
use super::{DesktopApp, DesktopHostError, LayoutEngineChoice};
use crate::host_services::SkiaHostEvent;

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
pub(super) fn now_us() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_micros() as u64)
        .unwrap_or(0)
}

/// Creates a [`StoreWireReplica<ShellSkiaBackend>`] configured with shell table systems (`Canvas` +
/// `Svg`), the `nve-motion` frame hook, and an explicit pluggable [`DynLayoutEngine`].
pub fn new_shell_skia_replica_with_layout(
    surface_id: SurfaceId,
    viewport: Viewport,
    layout: DynLayoutEngine,
) -> StoreWireReplica<ShellSkiaBackend> {
    register_core_tables();
    let _ = nve_camera::CameraPreviewTable::slot();
    let mut backend = SkiaBackend::with_layout(layout);
    backend.register_table_system(CanvasSkiaSystem::new());
    backend.register_table_system(nve_charts_skia::ChartSkiaSystem);
    backend.register_table_system(nve_progress_skia::ProgressSkiaSystem::new());
    backend.register_table_system(nve_gauge_skia::GaugeSkiaSystem);
    backend.register_table_system(SvgSkiaSystem);
    backend.register_frame_hook(MotionDriver::new());
    backend.set_viewport(surface_id, viewport);
    StoreWireReplica::new(backend, core_realization_order())
}

/// Window-independent controller driving rendering, hit-test -> event dispatch, 2-tier hot
/// reload, and Frame-0 `frame0.nve2` persistence for any [`DesktopApp`].
pub struct DesktopSession<A: DesktopApp> {
    pub(super) app: A,
    pub(super) replica: StoreWireReplica<ShellSkiaBackend>,
    pub(super) layout_choice: LayoutEngineChoice,
    pub(super) surface_id: SurfaceId,
    next_frame_id: FrameId,
    pub(super) viewport: Viewport,
    pub(super) physical_size: (u32, u32),
    pub(super) offscreen_mode: OffscreenMode,
    pub(super) pixel_buffer: PixelBuffer,
    pub(super) pixel_buffer_dirty: bool,
    pub(super) clear_color: ColorRgba,
    pub(super) cursor_logical: (f32, f32),
    pub(super) pointer_buttons: u16,
    pub(super) modifiers: winit::keyboard::ModifiersState,
    pub(super) dragging_text_node: Option<NodeId>,
    pub(super) latched_scroll_target: Option<NodeId>,
    pub(super) drag: super::drag::DragSession,
    pub(super) inspector: nve_inspector_skia::SkiaInspector,
    pub(super) picker_suppress_up: bool,
    pub(super) last_click_time: Option<Instant>,
    pub(super) last_click_pos: (f32, f32),
    pub(super) last_click_node: Option<NodeId>,
    pub(super) last_click_count: u8,
    pub(super) clipboard: Box<dyn ClipboardProvider>,
    pub(super) status_banner: Option<String>,
    pub(super) show_hud: bool,
    pub(super) last_frame_bytes: Vec<u8>,
    pub(super) frame_counter: FrameId,
    pub(super) store_generation: u32,
    pub(super) a11y_synced_wire_frame: u64,
    pub(super) a11y_dirty_nodes: Vec<NodeId>,
    pub(super) a11y_needs_full_sync: bool,
    pub(super) last_telemetry: Option<FrameTelemetry>,
    /// Wall-clock instant of the previous animation tick (`None` while idle).
    pub(super) frame_clock: nve_engine::ext::frame::FrameClock,
    /// Reusable event batch scratch buffer for zero-alloc keydown & focus-recovery dispatch.
    pub(super) event_batch_scratch: EventBatchBuf,
    /// Reusable batch of a routed close request (`super::app_dispatch`).
    pub(super) close_request_batch: EventBatchBuf,
    /// Pre-dispatch key interceptors (`super::key_routing`) and the consuming one's result.
    pub(super) key_interceptors: super::key_routing::ShellKeyInterceptors<A>,
    pub(super) key_route: super::key_routing::KeyRouteResult,
    pub(super) gpu_surface: Option<GpuSurface>,
    pub(super) camera_hub: Option<std::sync::Arc<nve_camera_skia::CameraFrameHub>>,
}

impl<A: DesktopApp> DesktopSession<A> {
    #[cfg(test)]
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
        let layout = layout_choice.build_layout_engine()?;
        let replica = new_shell_skia_replica_with_layout(surface_id, viewport, layout);
        Ok(Self::from_parts(
            app,
            replica,
            PixelBuffer::new(0, 0),
            Vec::new(),
            surface_id,
            viewport,
            clear_color,
            show_hud,
        )
        .with_layout_choice(layout_choice))
    }

    pub fn with_layout_choice(mut self, layout_choice: LayoutEngineChoice) -> Self {
        self.layout_choice = layout_choice;
        self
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
        Self {
            app,
            replica,
            layout_choice: LayoutEngineChoice::Taffy,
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
            dragging_text_node: None,
            latched_scroll_target: None,
            drag: super::drag::DragSession::default(),
            inspector: nve_inspector_skia::SkiaInspector::new(),
            picker_suppress_up: false,
            last_click_time: None,
            last_click_pos: (0.0, 0.0),
            last_click_node: None,
            last_click_count: 0,
            clipboard: default_clipboard(),
            status_banner: None,
            show_hud,
            last_frame_bytes,
            frame_counter: FrameId::ZERO,
            store_generation: 1,
            a11y_synced_wire_frame: 0,
            a11y_dirty_nodes: Vec::new(),
            a11y_needs_full_sync: false,
            last_telemetry: None,
            frame_clock: nve_engine::ext::frame::FrameClock::new(),
            event_batch_scratch: EventBatchBuf::with_capacity(4, 64),
            close_request_batch: Self::new_close_request_batch(),
            key_interceptors: Self::shell_key_interceptors(),
            key_route: Ok(true),
            gpu_surface: None,
            camera_hub: None,
        }
    }

    /// Physical surface dimensions tracked independently of `pixel_buffer` so hardware windows
    /// never allocate an unused CPU framebuffer.
    #[inline]
    pub fn physical_size(&self) -> (u32, u32) {
        self.physical_size
    }

    #[cfg(test)]
    #[inline]
    pub fn offscreen_mode(&self) -> OffscreenMode {
        self.offscreen_mode
    }

    #[cfg(test)]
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
        self.replica.backend().table_registry().trim_memory(level);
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

    #[cfg(test)]
    pub fn backend(&self) -> &ShellSkiaBackend {
        self.replica.backend()
    }

    #[cfg(test)]
    pub fn store(&self) -> &NodeStore {
        self.replica.store()
    }

    pub fn active_cursor(&self) -> CursorKind {
        self.drag
            .active_cursor()
            .unwrap_or_else(|| self.replica.backend().current_cursor(self.replica.store()))
    }

    #[cfg(test)]
    pub fn pixel_buffer(&self) -> &PixelBuffer {
        &self.pixel_buffer
    }

    #[cfg(test)]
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

    #[cfg(test)]
    pub fn focused_node(&self) -> Option<NodeId> {
        self.replica.backend().focused_node()
    }

    #[cfg(test)]
    pub fn layout_of(&self, node_id: NodeId) -> Option<LayoutRect> {
        self.replica.backend().layout_tree().layout_of(node_id)
    }

    #[cfg(test)]
    pub fn selected_text(&self) -> Option<String> {
        let id = self.replica.backend().focused_node()?;
        let (s, e) = self.replica.backend().focus_state().selection_range()?;
        let val = self
            .replica
            .backend()
            .text_input_value(self.replica.store(), id)?;
        val.get(s..e).map(str::to_owned)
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

    #[cfg(test)]
    pub fn with_clipboard(mut self, clipboard: Box<dyn ClipboardProvider>) -> Self {
        self.clipboard = clipboard;
        self
    }

    #[cfg(test)]
    pub fn clipboard_mut(&mut self) -> &mut dyn ClipboardProvider {
        self.clipboard.as_mut()
    }

    pub fn active_backend(&self) -> GpuBackendKind {
        self.gpu_surface
            .as_ref()
            .map_or(GpuBackendKind::CpuRaster, GpuSurfaceBackend::kind)
    }

    pub fn last_frame_telemetry(&self) -> Option<&FrameTelemetry> {
        self.last_telemetry.as_ref()
    }

    /// Atomically persists the current `NodeStore` as a Frame-0 `frame0.nve2` keyframe on disk.
    pub fn save_frame0(
        &self,
        path: &Path,
        meta: Frame0Meta,
    ) -> Result<Frame0Footer, DesktopHostError> {
        Ok(Frame0File::save(path, self.replica.store(), meta)?)
    }

    /// Dispatches a direct typed [`SkiaHostEvent`] into the mounted app with zero serialization.
    pub fn dispatch_host_event(&mut self, event: &SkiaHostEvent) -> bool {
        #[allow(irrefutable_let_patterns)]
        if let SkiaHostEvent::ThemeChanged(theme) = event {
            let (store, backend) = self.replica.store_and_backend_mut();
            backend.set_reduced_motion(store, theme.reduced_motion);
        }
        self.app.dispatch_host_event(event)
    }

    /// Dispatches a canonical `NveHostEventBatch` (`NVHB` v1) drained from `CompletionSink`.
    pub fn dispatch_host_batch(&mut self, batch: &[u8]) -> bool {
        self.app.dispatch_host_batch(batch)
    }

    /// Drains queued Direct-First (`NVE_IFACE_DIRECT_HOST = 6`) completions and push events.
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

    /// Presents the current retained `CompositorScene` directly through a hardware or offscreen
    /// [`GpuSwapchain`] without touching the CPU software `PixelBuffer`.
    pub fn present_to_swapchain(
        &mut self,
        swapchain: &mut GpuSwapchain,
    ) -> Result<FrameTelemetry, GpuSurfaceError> {
        let scale = self.viewport.scale_factor;
        let clear = self.clear_color;
        let telemetry = self.with_frame_paint_layers(|store, backend, overlays| {
            swapchain.execute_scene_with_debug_overlays(
                backend.scene(),
                scale,
                clear,
                overlays,
                Some((store, backend.table_registry())),
            )
        })?;
        self.last_telemetry = Some(telemetry.clone());
        Ok(telemetry)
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
    /// viewport extent so interim `CursorMoved`, IME, and AccessKit coordinates stay aligned
    /// between `ScaleFactorChanged` and the OS-applied `Resized` physical extent (or the
    /// `RedrawRequested` fallback reconcile for fixed-physical-size windows).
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
                    self.replica.submit_nve2_keyframe(&bytes)
                } else {
                    self.replica.submit_nve2_frame(&bytes)
                };
                match res {
                    Ok(_) => {
                        if self.replica.reset_epoch() != prev_reset_epoch {
                            self.store_generation = self.store_generation.wrapping_add(1).max(1);
                            self.a11y_synced_wire_frame = 0;
                            self.latched_scroll_target = None;
                            self.inspector.reset();
                        }
                        self.inspector.record_commit(
                            self.replica.backend(),
                            self.replica.store(),
                            self.replica.last_changes(),
                        );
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
                    self.replica.submit_nve2_frame(bytes)?;
                    if self.replica.reset_epoch() != prev_reset_epoch {
                        self.store_generation = self.store_generation.wrapping_add(1).max(1);
                        self.a11y_synced_wire_frame = 0;
                        self.latched_scroll_target = None;
                        self.inspector.reset();
                    }
                    self.inspector.record_commit(
                        self.replica.backend(),
                        self.replica.store(),
                        self.replica.last_changes(),
                    );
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

    pub(crate) fn has_external_texture_ops(&self) -> bool {
        let (_, reg) = self.replica.backend().scene_paint_parts();
        let store = self.replica.store();
        reg.any_in_mask(reg.external_texture_mask(), |s| {
            let Some(storage) = store.table_storage(s.slot()) else {
                return false;
            };
            if storage.row_count == 0 {
                return false;
            }
            if !storage.owners.is_empty() {
                storage
                    .owners
                    .iter()
                    .any(|&id| store.is_live(id) && s.external_texture(store, id).is_some())
            } else {
                store
                    .live_nodes()
                    .any(|id| store.has_slot(id, s.slot()) && s.external_texture(store, id).is_some())
            }
        })
    }
}
