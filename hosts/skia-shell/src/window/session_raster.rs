//! Offscreen rasterization, Frame-0 pre-warm, and on-demand screenshot helpers for
//! [`DesktopSession`].

use std::path::Path;
use std::time::Instant;

use nve_abi::{ColorRgba, SurfaceId};
use nve_backend_skia::gpu::{FrameTelemetry, GpuBackendKind};
#[cfg(feature = "skia")]
use nve_backend_skia::gpu::GpuSurfaceConfig;
use nve_backend_skia::raster::{draw_hud_banner, PixelBuffer};
#[cfg(feature = "skia")]
use nve_backend_skia::{GpuSurface, GpuSurfaceBackend};
use nve_engine::{Frame0File, Frame0Footer, Frame0Meta, StoreWireReplica, Viewport};

use super::session::{
    new_shell_skia_replica_with_layout, DesktopSession, OffscreenMode, ShellSkiaBackend,
};
#[cfg(test)]
use super::write_pixel_buffer_ppm;
use super::{write_pixel_buffer_screenshot, DesktopApp, DesktopHostError, LayoutEngineChoice};

/// Pre-warms a cold [`StoreWireReplica<ShellSkiaBackend>`] and [`PixelBuffer`] from a Frame-0
/// `frame0.nve2` file on disk, running live `layout_choice` layout against `viewport`.
pub(crate) fn prewarm_frame0_into_replica(
    path: &Path,
    expected: Frame0Meta,
    surface_id: SurfaceId,
    viewport: Viewport,
    clear_color: ColorRgba,
    layout_choice: LayoutEngineChoice,
) -> Result<(StoreWireReplica<ShellSkiaBackend>, PixelBuffer, Frame0Footer), DesktopHostError> {
    let layout = layout_choice.build_layout_engine()?;
    let mut replica = new_shell_skia_replica_with_layout(surface_id, viewport, layout);
    let (footer, _) = Frame0File::boot_into_replica(path, expected, &mut replica)?;
    let phys_w = ((viewport.width * viewport.scale_factor).round() as u32).max(1);
    let phys_h = ((viewport.height * viewport.scale_factor).round() as u32).max(1);
    let mut pixel_buffer = PixelBuffer::new(phys_w, phys_h);
    let (store, backend) = replica.store_and_backend_mut();
    backend.rasterize_with_store(store, &mut pixel_buffer, clear_color);
    Ok((replica, pixel_buffer, footer))
}

impl<A: DesktopApp> DesktopSession<A> {
    /// Writes the current rasterized [`PixelBuffer`] to a binary `P6` PPM file.
    #[cfg(test)]
    pub fn write_screenshot_ppm(&self, path: &Path) -> Result<(), DesktopHostError> {
        write_pixel_buffer_ppm(&self.pixel_buffer, path)?;
        Ok(())
    }

    /// Writes a screenshot of the current scene as PNG (for `.png` paths) or `P6` PPM.
    /// In `HardwareWindow` mode this rasterizes on demand into a temporary CPU buffer without
    /// creating a persistent offscreen `DirectContext` or retaining a `PixelBuffer`.
    pub fn write_screenshot(&mut self, path: &Path) -> Result<(), DesktopHostError> {
        if self.offscreen_mode == OffscreenMode::HardwareWindow {
            let (pw, ph) = self.physical_size;
            let mut tmp = PixelBuffer::new(pw, ph);
            self.prepare_inspector_overlays();
            #[cfg(feature = "skia")]
            let painted_cpu_skia = {
                if let Ok(mut surface) = GpuSurface::new_cpu(pw, ph) {
                    let ghost = self.drag.ghost_overlay();
                    let (store, backend) = self.replica.store_and_backend_mut();
                    let (scene, inspector, registry, events) =
                        backend.scene_and_inspector_parts_mut();
                    let overlays = nve_backend_skia::FrameDebugOverlays::inspector(inspector)
                        .with_drag_ghost(ghost);
                    surface
                        .render_scene_cached_with_overlays(
                            scene,
                            self.viewport.scale_factor,
                            self.clear_color,
                            overlays,
                            Some((store, registry, events)),
                        )
                        .is_ok()
                        && surface.copy_to_pixel_buffer(&mut tmp).is_ok()
                } else {
                    false
                }
            };
            #[cfg(not(feature = "skia"))]
            let painted_cpu_skia = false;
            if !painted_cpu_skia {
                let (store, backend) = self.replica.store_and_backend_mut();
                backend.rasterize_with_store(store, &mut tmp, self.clear_color);
            }
            if self.show_hud && let Some(banner) = &self.status_banner {
                draw_hud_banner(&mut tmp, self.viewport.scale_factor, banner);
            }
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

    pub(super) fn rasterize_current(&mut self) {
        if self.offscreen_mode == OffscreenMode::HardwareWindow {
            return;
        }
        let (pw, ph) = self.physical_size;
        if self.pixel_buffer.width() != pw || self.pixel_buffer.height() != ph {
            self.pixel_buffer.resize(pw, ph);
        }
        let t0 = Instant::now();
        self.prepare_inspector_overlays();
        #[cfg(feature = "skia")]
        let (painted_via_skia, active_kind, fallback_reason) = {
            if self.gpu_surface.is_none() {
                let cfg = GpuSurfaceConfig {
                    width: pw,
                    height: ph,
                    scale_factor: self.viewport.scale_factor,
                    ..Default::default()
                };
                self.gpu_surface = match self.offscreen_mode {
                    OffscreenMode::CpuOnly => GpuSurface::new_cpu(pw, ph).ok(),
                    OffscreenMode::Lazy => GpuSurface::new(cfg).ok(),
                    OffscreenMode::HardwareWindow => None,
                };
            }
            let (ok, kind, reason, lost) = if let Some(surface) = self.gpu_surface.as_mut() {
                let ghost = self.drag.ghost_overlay();
                let (store, backend) = self.replica.store_and_backend_mut();
                let (scene, inspector, registry, events) = backend.scene_and_inspector_parts_mut();
                let overlays = nve_backend_skia::FrameDebugOverlays::inspector(inspector)
                    .with_drag_ghost(ghost);
                let ok = surface.resize(pw, ph).is_ok()
                    && surface
                        .render_scene_cached_with_overlays(
                            scene,
                            self.viewport.scale_factor,
                            self.clear_color,
                            overlays,
                            Some((store, registry, events)),
                        )
                        .is_ok()
                    && surface.copy_to_pixel_buffer(&mut self.pixel_buffer).is_ok();
                let kind = surface.kind();
                let reason = surface.fallback_reason().map(str::to_owned);
                let lost = !ok && surface.is_context_lost();
                (ok, kind, reason, lost)
            } else {
                (false, GpuBackendKind::Softbuffer, None, false)
            };
            if lost {
                self.gpu_surface = None;
            }
            (ok, kind, reason)
        };
        #[cfg(not(feature = "skia"))]
        let (painted_via_skia, active_kind, fallback_reason): (
            bool,
            GpuBackendKind,
            Option<String>,
        ) = (false, GpuBackendKind::Softbuffer, None);

        if !painted_via_skia {
            let (store, backend) = self.replica.store_and_backend_mut();
            backend.rasterize_with_store(store, &mut self.pixel_buffer, self.clear_color);
            self.draw_software_inspector_overlays();
        }
        if self.show_hud && let Some(banner) = &self.status_banner {
            draw_hud_banner(&mut self.pixel_buffer, self.viewport.scale_factor, banner);
        }
        self.pixel_buffer_dirty = false;
        let elapsed_us = t0.elapsed().as_micros() as u64;
        self.frame_counter = self.frame_counter.next();
        self.last_telemetry = Some(FrameTelemetry {
            backend: if painted_via_skia {
                active_kind
            } else {
                GpuBackendKind::Softbuffer
            },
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
