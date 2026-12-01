//! Offscreen Skia rendering, Frame-0 pre-warm, and on-demand screenshot helpers for
//! [`DesktopSession`].

use std::path::Path;
use std::time::Instant;

use nve_abi::{ColorRgba, SurfaceId};
use nve_backend_skia::gpu::{FrameTelemetry, GpuSurfaceConfig, GpuSurfaceError};
use nve_backend_skia::{FramePaintLayers, GpuSurface, GpuSurfaceBackend, PaintLayer, PixelBuffer};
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
    /// In `HardwareWindow` mode this renders on demand onto a temporary Skia CPU raster surface
    /// without creating a persistent offscreen `DirectContext` or retaining a `PixelBuffer`.
    pub fn write_screenshot(&mut self, path: &Path) -> Result<(), DesktopHostError> {
        if self.offscreen_mode == OffscreenMode::HardwareWindow {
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

    /// Renders the scene plus inspector, drag-ghost and HUD overlays onto `surface` and reads the
    /// frame back into `target`.
    fn render_onto(
        &mut self,
        surface: &mut GpuSurface,
        target: &mut PixelBuffer,
    ) -> Result<(), GpuSurfaceError> {
        self.prepare_inspector_overlays();
        let hud = self
            .status_banner
            .as_deref()
            .filter(|_| self.show_hud);
        let mut layers: [&dyn PaintLayer; 2] = [&(); 2];
        let mut layer_count = 0usize;
        if let Some(insp) = self.inspector.overlays() {
            layers[layer_count] = insp;
            layer_count += 1;
        }
        if let Some(ghost) = self.drag.ghost_layer() {
            layers[layer_count] = ghost;
            layer_count += 1;
        }
        let overlays = FramePaintLayers::new(hud, &layers[..layer_count]);
        let (store, backend) = self.replica.store_and_backend_mut();
        let scene = backend.scene();
        let registry = backend.table_registry();
        surface.resize(target.width(), target.height())?;
        surface.render_scene_cached_with_overlays(
            scene,
            self.viewport.scale_factor,
            self.clear_color,
            overlays,
            Some((store, registry)),
        )?;
        surface.copy_to_pixel_buffer(target)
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
        let surface = match self.gpu_surface.take() {
            Some(surface) => Ok(surface),
            None if self.offscreen_mode == OffscreenMode::Lazy => GpuSurface::new(GpuSurfaceConfig {
                width: pw,
                height: ph,
                scale_factor: self.viewport.scale_factor,
                ..Default::default()
            }),
            None => GpuSurface::new_cpu(pw, ph),
        };
        let mut surface = match surface {
            Ok(surface) => surface,
            Err(err) => {
                eprintln!("[nve-skia-shell] offscreen Skia surface unavailable: {err}");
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
                eprintln!("[nve-skia-shell] offscreen GPU context lost: {err}");
                return;
            }
            Err(err) => {
                eprintln!("[nve-skia-shell] offscreen Skia render failed: {err}");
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
