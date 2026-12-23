//! Offscreen Skia rendering, Frame-0 pre-warm, and on-demand screenshot helpers for
//! [`DesktopSession`].

use std::path::Path;
use std::time::Instant;

use nativeview_abi::{ColorRgba, SurfaceId};
use nativeview_backend_skia::gpu::{
    FrameTelemetry, GpuBackendKind, GpuFramePresenter, GpuSurfaceConfig, GpuSurfaceError,
    GpuSwapchain, SkiaCanvasRenderer,
};
use nativeview_backend_skia::{FramePaintLayers, GpuSurface, GpuSurfaceBackend, PaintLayer, PixelBuffer};
use nativeview_engine::{Frame0File, Frame0Footer, Frame0Meta, StoreWireReplica, Viewport};

use crate::host_bridge::DesktopHostBridge;
use crate::session::{
    new_shell_skia_replica_with_bridge, DesktopSession, OffscreenMode, ShellSkiaBackend,
};
use crate::{
    write_pixel_buffer_ppm, write_pixel_buffer_screenshot, DesktopApp, DesktopHostError,
    LayoutEngineChoice,
};

/// Pre-warms a cold [`StoreWireReplica<ShellSkiaBackend>`] and [`PixelBuffer`] from a Frame-0
/// `frame0.nv02` file on disk, running live `layout_choice` layout against `viewport`.
pub fn prewarm_frame0_into_replica(
    path: &Path,
    expected: Frame0Meta,
    surface_id: SurfaceId,
    viewport: Viewport,
    clear_color: ColorRgba,
    layout_choice: LayoutEngineChoice,
    bridge: Option<&dyn DesktopHostBridge>,
) -> Result<(StoreWireReplica<ShellSkiaBackend>, PixelBuffer, Frame0Footer), DesktopHostError> {
    let layout = layout_choice.build_layout_engine_with(bridge)?;
    let mut replica = new_shell_skia_replica_with_bridge(surface_id, viewport, layout, bridge);
    let (footer, _) = Frame0File::boot_into_replica(path, expected, &mut replica)?;
    let phys_w = ((viewport.width * viewport.scale_factor).round() as u32).max(1);
    let phys_h = ((viewport.height * viewport.scale_factor).round() as u32).max(1);
    let mut pixel_buffer = PixelBuffer::new(phys_w, phys_h);
    let (store, backend) = replica.store_and_backend_mut();
    backend.rasterize_with_store(store, &mut pixel_buffer, clear_color);
    Ok((replica, pixel_buffer, footer))
}

impl<A: DesktopApp> DesktopSession<A> {
    /// Atomically persists the current `NodeStore` as a Frame-0 `frame0.nv02` keyframe on disk.
    pub fn save_frame0(
        &self,
        path: &Path,
        meta: Frame0Meta,
    ) -> Result<Frame0Footer, DesktopHostError> {
        Ok(Frame0File::save(path, self.replica.store(), meta)?)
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

    /// Returns `true` when this session's store contains an active live external-texture plugin node.
    pub fn has_external_texture_ops(&self) -> bool {
        let (_, reg) = self.replica.backend().scene_paint_parts();
        let store = self.replica.store();
        reg.retained().any_in_mask(reg.external_texture_mask(), |s| {
            let Some(storage) = store.table_storage(s.slot()) else {
                return false;
            };
            if storage.row_count == 0 {
                return false;
            }
            let probe = nativeview_engine::LayoutRect { x: 0.0, y: 0.0, width: 1.0, height: 1.0 };
            let active = |id| s.external_texture(store, id, probe, &mut nativeview_backend_skia::ExternalTextureQuery::fixed_size(1, 1)).is_some();
            if !storage.owners.is_empty() {
                storage.owners.iter().any(|&id| store.is_live(id) && active(id))
            } else {
                store.live_nodes().any(|id| store.has_slot(id, s.slot()) && active(id))
            }
        })
    }

    /// Returns `true` when this session's store contains at least one row for a registered
    /// direct-paint plugin (`SkiaTableSystem::paints_directly`), gating `PluginInvalidated` redraws.
    pub fn has_direct_paint_ops(&self) -> bool {
        let (_, reg) = self.replica.backend().scene_paint_parts();
        let store = self.replica.store();
        reg.retained().any_in_mask(reg.paints_directly_mask(), |s| {
            store.table_storage(s.slot()).is_some_and(|st| st.row_count > 0)
        })
    }

    /// Writes the current rasterized [`PixelBuffer`] to a binary `P6` PPM file.
    pub fn write_screenshot_ppm(&self, path: &Path) -> Result<(), DesktopHostError> {
        write_pixel_buffer_ppm(&self.pixel_buffer, path)?;
        Ok(())
    }

    /// Captures a CPU [`PixelBuffer`] snapshot of the current scene on demand (reusable for
    /// Frame-0 pixel cache persistence in both hardware and CPU window modes).
    pub(crate) fn capture_snapshot_buffer(&mut self) -> Option<PixelBuffer> {
        let (pw, ph) = self.physical_size;
        if pw == 0 || ph == 0 {
            return None;
        }
        if self.offscreen_mode != OffscreenMode::Lazy {
            let mut surface = GpuSurface::new_cpu(pw, ph).ok()?;
            let mut tmp = PixelBuffer::new(pw, ph);
            self.render_onto(&mut surface, &mut tmp).ok()?;
            return Some(tmp);
        }
        if self.pixel_buffer_dirty || self.pixel_buffer.width() == 0 || self.pixel_buffer.height() == 0 {
            self.rasterize_current();
        }
        Some(self.pixel_buffer.clone())
    }

    /// Writes a screenshot of the current scene as PNG (for `.png` paths) or `P6` PPM.
    /// In live window modes (`HardwareWindow` and `CpuOnly`), renders on demand onto a temporary
    /// Skia CPU raster surface without retaining a persistent offscreen `DirectContext` or
    /// `PixelBuffer`.
    pub fn write_screenshot(&mut self, path: &Path) -> Result<(), DesktopHostError> {
        if self.offscreen_mode != OffscreenMode::Lazy {
            let (pw, ph) = self.physical_size;
            let mut surface = GpuSurface::new_cpu(pw, ph).map_err(surface_error)?;
            let mut tmp = PixelBuffer::new(pw, ph);
            self.render_onto(&mut surface, &mut tmp)
                .map_err(surface_error)?;
            write_pixel_buffer_screenshot(&tmp, path)?;
            return Ok(());
        }
        if self.pixel_buffer_dirty
            || self.pixel_buffer.width() == 0
            || self.pixel_buffer.height() == 0
        {
            self.rasterize_current();
        }
        write_pixel_buffer_screenshot(&self.pixel_buffer, path)?;
        Ok(())
    }

    /// Prepares debug/drag/HUD overlay layers and invokes `f` with the live store, backend,
    /// and assembled [`FramePaintLayers`].
    pub(crate) fn with_frame_paint_layers<R>(
        &mut self,
        f: impl FnOnce(&nativeview_store::NodeStore, &ShellSkiaBackend, FramePaintLayers<'_>) -> R,
    ) -> R {
        self.prepare_debug_overlays();
        if let Some(ov) = self.transient_overlay.as_mut() {
            let store = self.replica.store();
            let default_is_dark = self.clear_color.r < 96 && self.clear_color.g < 96 && self.clear_color.b < 96;
            ov.prepare_paint(store, default_is_dark);
        }
        let hud = self.show_hud.then_some(self.status_banner.as_deref()).flatten();
        let mut layers: [&dyn PaintLayer; 3] = [&(); 3];
        let mut layer_count = 0usize;
        if let Some(ov_layer) = self.transient_overlay.as_deref().and_then(|o| o.paint_layer()) {
            layers[layer_count] = ov_layer;
            layer_count += 1;
        }
        if let Some(overlay) = self.debug_overlay.overlay_layer() {
            layers[layer_count] = overlay;
            layer_count += 1;
        }
        if let Some(ghost) = self.drag.ghost_layer() {
            layers[layer_count] = ghost;
            layer_count += 1;
        }
        let overlays = FramePaintLayers::new(hud, &layers[..layer_count]);
        let (store, backend) = self.replica.store_and_backend_mut();
        f(store, backend, overlays)
    }

    fn finish_cpu_present_telemetry(
        &mut self,
        width: u32,
        height: u32,
        scale: f32,
        record_us: u64,
        fallback_reason: Option<&str>,
    ) -> FrameTelemetry {
        self.pixel_buffer_dirty = false;
        self.frame_counter = self.frame_counter.next();
        let telemetry = FrameTelemetry {
            backend: GpuBackendKind::CpuRaster,
            frame_index: self.frame_counter.raw(),
            width,
            height,
            scale_factor: scale,
            acquire_us: 0,
            record_us,
            submit_us: 0,
            present_us: 0,
            total_us: record_us,
            swapchain_recreations: 0,
            fallback_reason: fallback_reason.map(str::to_owned),
        };
        self.last_telemetry = Some(telemetry.clone());
        telemetry
    }

    /// Renders the retained `CompositorScene` plus overlays directly into a caller-owned
    /// little-endian BGRA8888 byte buffer with stride `row_bytes` (e.g. a locked macOS
    /// `IOSurface`) in a single zero-copy pass using a persistent [`SkiaCanvasRenderer`].
    #[cfg(target_os = "macos")]
    #[allow(clippy::too_many_arguments)]
    pub fn present_to_bgra8888_bytes(
        &mut self,
        renderer: &SkiaCanvasRenderer,
        bytes: &mut [u8],
        width: u32,
        height: u32,
        row_bytes: usize,
        fallback_reason: Option<&str>,
    ) -> Result<FrameTelemetry, GpuSurfaceError> {
        let t0 = Instant::now();
        let scale = self.viewport.scale_factor;
        let clear = self.clear_color;
        self.with_frame_paint_layers(|store, backend, overlays| {
            renderer.render_scene_into_bgra8888_bytes(
                bytes,
                width,
                height,
                row_bytes,
                backend.scene(),
                scale,
                clear,
                overlays,
                Some((store, backend.table_registry())),
            )
        })?;
        Ok(self.finish_cpu_present_telemetry(
            width,
            height,
            scale,
            t0.elapsed().as_micros() as u64,
            fallback_reason,
        ))
    }

    /// Renders the retained `CompositorScene` plus overlays directly into a `softbuffer` pixel
    /// slice in a single zero-copy pass using a persistent [`SkiaCanvasRenderer`].
    pub fn present_to_softbuffer_pixels(
        &mut self,
        renderer: &SkiaCanvasRenderer,
        pixels: &mut [u32],
        width: u32,
        height: u32,
        fallback_reason: Option<&str>,
    ) -> Result<FrameTelemetry, GpuSurfaceError> {
        let t0 = Instant::now();
        let scale = self.viewport.scale_factor;
        let clear = self.clear_color;
        self.with_frame_paint_layers(|store, backend, overlays| {
            renderer.render_scene_into_xrgb8888_pixels(
                pixels,
                width,
                height,
                backend.scene(),
                scale,
                clear,
                overlays,
                Some((store, backend.table_registry())),
            )
        })?;
        Ok(self.finish_cpu_present_telemetry(
            width,
            height,
            scale,
            t0.elapsed().as_micros() as u64,
            fallback_reason,
        ))
    }

    /// Renders the scene plus debug, drag-ghost and HUD overlays onto `surface` and reads the
    /// frame back into `target`.
    fn render_onto(
        &mut self,
        surface: &mut GpuSurface,
        target: &mut PixelBuffer,
    ) -> Result<(), GpuSurfaceError> {
        let scale = self.viewport.scale_factor;
        let clear = self.clear_color;
        surface.resize(target.width(), target.height())?;
        self.with_frame_paint_layers(|store, backend, overlays| {
            surface.render_scene_cached_with_overlays(
                backend.scene(),
                scale,
                clear,
                overlays,
                Some((store, backend.table_registry())),
            )
        })?;
        surface.copy_to_pixel_buffer(target)
    }

    /// Rasterizes the current retained scene into the lazy offscreen [`PixelBuffer`] if enabled.
    pub fn rasterize_current(&mut self) {
        if self.offscreen_mode != OffscreenMode::Lazy {
            return;
        }
        let (pw, ph) = self.physical_size;
        if self.pixel_buffer.width() != pw || self.pixel_buffer.height() != ph {
            self.pixel_buffer.resize(pw, ph);
        }
        let t0 = Instant::now();
        let surface = match self.gpu_surface.take() {
            Some(surface) => Ok(surface),
            None => GpuSurface::new(GpuSurfaceConfig {
                width: pw,
                height: ph,
                scale_factor: self.viewport.scale_factor,
                ..Default::default()
            }),
        };
        let mut surface = match surface {
            Ok(surface) => surface,
            Err(err) => {
                eprintln!("[nativeview-backend-skia-desktop] offscreen Skia surface unavailable: {err}");
                return;
            }
        };
        let mut pixels = std::mem::replace(&mut self.pixel_buffer, PixelBuffer::new(0, 0));
        let rendered = self.render_onto(&mut surface, &mut pixels);
        self.pixel_buffer = pixels;
        let kind = surface.kind();
        let fallback_reason = surface.fallback_reason().map(str::to_owned);
        match rendered {
            // A lost GPU context drops the surface; the next frame re-runs the selection ladder.
            Err(err) if surface.is_context_lost() => {
                eprintln!("[nativeview-backend-skia-desktop] offscreen GPU context lost: {err}");
                return;
            }
            Err(err) => {
                eprintln!("[nativeview-backend-skia-desktop] offscreen Skia render failed: {err}");
                self.gpu_surface = Some(surface);
                return;
            }
            Ok(()) => self.gpu_surface = Some(surface),
        }
        self.pixel_buffer_dirty = false;
        let elapsed_us = t0.elapsed().as_micros() as u64;
        self.frame_counter = self.frame_counter.next();
        self.last_telemetry = Some(FrameTelemetry {
            backend: kind,
            frame_index: self.frame_counter.raw(),
            width: self.pixel_buffer.width(),
            height: self.pixel_buffer.height(),
            scale_factor: self.viewport.scale_factor,
            acquire_us: 0,
            record_us: elapsed_us,
            submit_us: 0,
            present_us: 0,
            total_us: elapsed_us,
            swapchain_recreations: 0,
            fallback_reason,
        });
    }
}

fn surface_error(err: GpuSurfaceError) -> DesktopHostError {
    DesktopHostError::Surface(err.to_string())
}
