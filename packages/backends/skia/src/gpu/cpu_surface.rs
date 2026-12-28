//! CPU-backed Skia raster surface (`CpuSkiaSurface`), [`GpuSurfaceBackend`] trait, and
//! zero-copy-readback pixel extraction.

use std::time::Instant;

use nativeview_abi::ColorRgba;
use skia_safe::{AlphaType, Canvas, ColorType, ImageInfo, Surface};

use super::skia::damage_clip::RetainedSurfaceState;
use super::skia_renderer::{to_skia_color, RendererCacheStats, SkiaCanvasRenderer};
use super::{
    FrameLifecycleState, FrameTelemetry, GpuBackendKind, GpuFramePresenter, GpuSurfaceError,
    SkiaPluginContext, SwapchainExtent,
};
use crate::PixelBuffer;
use crate::retained::CompositorScene;
use crate::DisplayList;

/// Reads back a Skia [`Surface`] into a [`PixelBuffer`] reusing `scratch_rgba` to avoid
/// per-frame heap allocations.
pub(crate) fn read_surface_to_pixel_buffer(
    surface: &mut Surface,
    width: u32,
    height: u32,
    scratch_rgba: &mut Vec<u8>,
    target: &mut PixelBuffer,
) -> Result<(), GpuSurfaceError> {
    let needed = (width as usize) * (height as usize) * 4;
    if scratch_rgba.len() != needed {
        scratch_rgba.resize(needed, 0);
    }
    let info = ImageInfo::new(
        (width as i32, height as i32),
        ColorType::RGBA8888,
        AlphaType::Unpremul,
        None,
    );
    let row_bytes = (width as usize) * 4;
    let ok = surface.read_pixels(&info, scratch_rgba, row_bytes, (0, 0));
    if !ok {
        return Err(GpuSurfaceError::ReadbackFailed(
            "skia_safe::Surface::read_pixels returned false".to_string(),
        ));
    }
    target.write_unpremul_rgba8(width, height, scratch_rgba);
    Ok(())
}

/// Unified Skia surface abstraction implemented by CPU raster surfaces and native
/// GPU surface adapters (Metal on macOS, Direct3D 12 on Windows, Vulkan on Linux).
pub trait GpuSurfaceBackend {
    /// Returns the active rendering backend kind for this surface.
    fn kind(&self) -> GpuBackendKind;
    /// Returns the current physical `(width, height)` in pixels.
    fn size(&self) -> (u32, u32);
    /// Resizes the surface to `(width, height)` physical pixels.
    fn resize(&mut self, width: u32, height: u32) -> Result<(), GpuSurfaceError>;
    /// Reads back the surface contents into `target`.
    fn copy_to_pixel_buffer(&mut self, target: &mut PixelBuffer) -> Result<(), GpuSurfaceError>;
}

/// CPU-backed Skia raster surface (`skia_safe::surfaces::raster_n32_premul`).
pub struct CpuSkiaSurface {
    extent: SwapchainExtent,
    renderer: SkiaCanvasRenderer,
    surface: Surface,
    readback_rgba: Vec<u8>,
    state: FrameLifecycleState,
    frame_index: u64,
    swapchain_recreations: u64,
    frame_start: Option<Instant>,
    acquire_us: u64,
    record_us: u64,
    submit_us: u64,
    last_telemetry: Option<FrameTelemetry>,
    fallback_reason: Option<String>,
    retained_frame: Option<RetainedSurfaceState>,
    last_damage: nativeview_compositor::DamageRegion,
}

impl CpuSkiaSurface {
    /// Allocates a `width x height` CPU Skia raster surface at scale factor `1.0`.
    pub fn new(width: u32, height: u32) -> Result<Self, GpuSurfaceError> {
        Self::new_with_scale(width, height, 1.0)
    }

    /// Allocates a `width x height` CPU Skia raster surface with the given HiDPI `scale_factor`.
    pub fn new_with_scale(
        width: u32,
        height: u32,
        scale_factor: f32,
    ) -> Result<Self, GpuSurfaceError> {
        Self::with_text_engine(
            width,
            height,
            scale_factor,
            crate::text::CosmicTextEngine::shared(),
        )
    }

    /// Allocates a CPU Skia raster surface bound to a specific [`crate::text::CosmicTextEngine`].
    pub fn with_text_engine(
        width: u32,
        height: u32,
        scale_factor: f32,
        text_engine: std::sync::Arc<crate::text::CosmicTextEngine>,
    ) -> Result<Self, GpuSurfaceError> {
        let extent = SwapchainExtent::new(width, height, scale_factor)?;
        let surface =
            skia_safe::surfaces::raster_n32_premul((extent.width as i32, extent.height as i32))
                .ok_or_else(|| {
                    GpuSurfaceError::SurfaceCreationFailed(format!(
                        "raster_n32_premul returned None for {}x{}",
                        extent.width, extent.height
                    ))
                })?;
        Ok(Self {
            extent,
            renderer: SkiaCanvasRenderer::with_text_engine(text_engine),
            surface,
            readback_rgba: vec![0u8; (extent.width as usize) * (extent.height as usize) * 4],
            state: FrameLifecycleState::Idle,
            frame_index: 0,
            swapchain_recreations: 0,
            frame_start: None,
            acquire_us: 0,
            record_us: 0,
            submit_us: 0,
            last_telemetry: None,
            fallback_reason: None,
            retained_frame: None,
            last_damage: nativeview_compositor::DamageRegion::empty(),
        })
    }

    /// Returns the internal [`SkiaCanvasRenderer`] holding warm text/shadow/plugin caches.
    pub fn renderer(&self) -> &SkiaCanvasRenderer {
        &self.renderer
    }

    /// Returns cumulative renderer cache hit/miss statistics.
    pub fn cache_stats(&self) -> RendererCacheStats {
        self.renderer.cache_stats()
    }

    /// Resets renderer cache hit/miss counters to zero.
    pub fn reset_cache_stats(&self) {
        self.renderer.reset_cache_stats();
    }

    /// Evicts any GPU-backed cache entries held by the renderer.
    pub fn evict_gpu_caches(&self) {
        self.renderer.evict_gpu_caches();
    }

    /// Inspects a direct-paint plugin's per-presenter cache for `slot`.
    pub fn inspect_direct_cache<T: crate::DirectPluginCache, R>(
        &self,
        slot: nativeview_store::TableSlot,
        f: impl FnOnce(&T) -> R,
    ) -> Option<R> {
        self.renderer.inspect_direct_cache(slot, f)
    }

    /// Mutably inspects a direct-paint plugin's per-presenter cache for `slot`.
    pub fn inspect_direct_cache_mut<T: crate::DirectPluginCache, R>(
        &self,
        slot: nativeview_store::TableSlot,
        f: impl FnOnce(&mut T) -> R,
    ) -> Option<R> {
        self.renderer.inspect_direct_cache_mut(slot, f)
    }

    /// Trims cached renderer memory in response to `level`.
    pub fn trim_memory(&self, level: super::MemoryPressureLevel) {
        self.renderer.trim_memory(level);
    }

    /// Clears and renders a flat [`DisplayList`] (with optional plugins) into this raster surface.
    pub fn render_cached_with_plugins(
        &mut self,
        display_list: &DisplayList,
        scale_factor: f32,
        clear_color: ColorRgba,
        plugins: Option<SkiaPluginContext<'_>>,
    ) -> Result<(), GpuSurfaceError> {
        self.retained_frame = None;
        let target = self.surface.canvas();
        target.clear(to_skia_color(clear_color));
        self.renderer
            .paint_display_list_opt_plugins(display_list, target, scale_factor, plugins);
        Ok(())
    }

    /// Clears and renders a retained [`CompositorScene`] (with optional plugins) into this surface.
    pub fn render_scene_cached_with_plugins(
        &mut self,
        scene: &CompositorScene,
        scale_factor: f32,
        clear_color: ColorRgba,
        plugins: Option<SkiaPluginContext<'_>>,
    ) -> Result<(), GpuSurfaceError> {
        self.render_scene_cached_with_overlays(
            scene,
            scale_factor,
            clear_color,
            crate::FramePaintLayers::default(),
            plugins,
        )
    }

    /// Clears and renders a retained [`CompositorScene`] plus post-scene [`crate::FramePaintLayers`],
    /// using damage-clipped incremental painting when the surface retains the previous frame.
    pub fn render_scene_cached_with_overlays(
        &mut self,
        scene: &CompositorScene,
        scale_factor: f32,
        clear_color: ColorRgba,
        overlays: crate::FramePaintLayers<'_>,
        plugins: Option<SkiaPluginContext<'_>>,
    ) -> Result<(), GpuSurfaceError> {
        let has_overlays = !overlays.layers.is_empty() || overlays.hud_banner.is_some();
        let damage = RetainedSurfaceState::resolve_damage(
            self.retained_frame,
            scene,
            self.extent,
            scale_factor,
            clear_color,
            has_overlays,
            plugins.is_some(),
        );
        self.renderer.paint_scene_with_damage_and_overlays(
            self.surface.canvas(),
            scene,
            &damage,
            scale_factor,
            clear_color,
            overlays,
            plugins,
        );
        self.last_damage = damage;
        self.retained_frame = (!has_overlays)
            .then(|| RetainedSurfaceState::from_frame(scene, self.extent, scale_factor, clear_color));
        Ok(())
    }

    /// Returns the [`nativeview_compositor::DamageRegion`] used during the most recent scene render.
    pub fn last_render_damage(&self) -> nativeview_compositor::DamageRegion {
        self.last_damage
    }

    /// Records the human-readable reason this CPU surface was chosen as a GPU fallback.
    pub fn set_fallback_reason(&mut self, reason: Option<String>) {
        self.fallback_reason = reason;
    }

    /// Returns the recorded GPU fallback reason, if this surface was created as a fallback.
    pub fn fallback_reason(&self) -> Option<&str> {
        self.fallback_reason.as_deref()
    }

    /// Returns the underlying Skia [`Canvas`] for direct drawing.
    pub fn canvas(&mut self) -> &Canvas {
        self.retained_frame = None;
        self.surface.canvas()
    }
}

impl SkiaCanvasRenderer {
    pub(crate) fn paint_scene_with_overlays(
        &self,
        target: &Canvas,
        scene: &CompositorScene,
        scale_factor: f32,
        clear_color: ColorRgba,
        overlays: crate::FramePaintLayers<'_>,
        plugins: Option<SkiaPluginContext<'_>>,
    ) {
        target.clear(to_skia_color(clear_color));
        self.paint_scene_opt_plugins(scene, target, scale_factor, plugins);
        let mut layer_ctx = crate::LayerPaintCtx::new(target, scale_factor, self, plugins);
        for layer in overlays.layers {
            layer.paint_with_ctx(&mut layer_ctx);
        }
        if let Some(banner) = overlays.hud_banner {
            self.paint_hud_banner(target, scale_factor, banner);
        }
    }

    /// Renders `scene` and `overlays` directly into a caller-owned little-endian BGRA8888 byte
    /// buffer with arbitrary row stride `row_bytes` (e.g. a locked macOS `IOSurface` or
    /// `softbuffer` frame buffer) in a single zero-copy pass using
    /// `skia_safe::surfaces::wrap_pixels`, preserving this renderer's warm caches across frames.
    #[allow(clippy::too_many_arguments)]
    pub fn render_scene_into_bgra8888_bytes(
        &self,
        bytes: &mut [u8],
        width: u32,
        height: u32,
        row_bytes: usize,
        scene: &CompositorScene,
        scale_factor: f32,
        clear_color: ColorRgba,
        overlays: crate::FramePaintLayers<'_>,
        plugins: Option<SkiaPluginContext<'_>>,
    ) -> Result<(), GpuSurfaceError> {
        let (Ok(w_i32), Ok(h_i32)) = (i32::try_from(width), i32::try_from(height)) else {
            return Err(GpuSurfaceError::InvalidDimensions { width, height });
        };
        let Some(min_row_bytes) = (width as usize).checked_mul(4) else {
            return Err(GpuSurfaceError::InvalidDimensions { width, height });
        };
        let Some(needed_bytes) = row_bytes.checked_mul(height as usize) else {
            return Err(GpuSurfaceError::InvalidDimensions { width, height });
        };
        if width == 0
            || height == 0
            || row_bytes < min_row_bytes
            || (row_bytes & 3) != 0
            || bytes.len() < needed_bytes
        {
            return Err(GpuSurfaceError::InvalidDimensions { width, height });
        }
        let alpha = if clear_color.a == 255 {
            AlphaType::Opaque
        } else {
            AlphaType::Premul
        };
        let info = ImageInfo::new((w_i32, h_i32), ColorType::BGRA8888, alpha, None);
        let mut surface = skia_safe::surfaces::wrap_pixels(
            &info,
            &mut bytes[..needed_bytes],
            Some(row_bytes),
            None,
        )
        .ok_or_else(|| {
            GpuSurfaceError::SurfaceCreationFailed(format!(
                "wrap_pixels returned None for {width}x{height} (row_bytes={row_bytes})"
            ))
        })?;
        self.paint_scene_with_overlays(
            surface.canvas(),
            scene,
            scale_factor,
            clear_color,
            overlays,
            plugins,
        );
        Ok(())
    }

    /// Renders `scene` and `overlays` directly into a caller-owned `0x00RRGGBB` / `0xXXRRGGBB`
    /// pixel slice (e.g. a `softbuffer` frame buffer) in a single zero-copy pass using
    /// `skia_safe::surfaces::wrap_pixels`, preserving this renderer's warm caches across frames.
    #[allow(clippy::too_many_arguments)]
    pub fn render_scene_into_xrgb8888_pixels(
        &self,
        pixels: &mut [u32],
        width: u32,
        height: u32,
        scene: &CompositorScene,
        scale_factor: f32,
        clear_color: ColorRgba,
        overlays: crate::FramePaintLayers<'_>,
        plugins: Option<SkiaPluginContext<'_>>,
    ) -> Result<(), GpuSurfaceError> {
        let Some(pixel_count) = (width as usize).checked_mul(height as usize) else {
            return Err(GpuSurfaceError::InvalidDimensions { width, height });
        };
        if width == 0 || height == 0 || pixels.len() < pixel_count {
            return Err(GpuSurfaceError::InvalidDimensions { width, height });
        }
        #[cfg(target_endian = "little")]
        {
            let Some(byte_len) = pixel_count.checked_mul(4) else {
                return Err(GpuSurfaceError::InvalidDimensions { width, height });
            };
            let row_bytes = (width as usize) * 4;
            // SAFETY: `u32` has no uninitialized padding bytes, `byte_len == pixel_count * 4 <=
            // pixels.len() * 4`, and the wrapped `Surface` is dropped before `bytes` leaves scope.
            let bytes = unsafe {
                std::slice::from_raw_parts_mut(pixels.as_mut_ptr().cast::<u8>(), byte_len)
            };
            self.render_scene_into_bgra8888_bytes(
                bytes,
                width,
                height,
                row_bytes,
                scene,
                scale_factor,
                clear_color,
                overlays,
                plugins,
            )
        }
        #[cfg(not(target_endian = "little"))]
        {
            let mut tmp = CpuSkiaSurface::new_with_scale(width, height, scale_factor)?;
            tmp.render_scene_cached_with_overlays(
                scene,
                scale_factor,
                clear_color,
                overlays,
                plugins,
            )?;
            let mut pb = PixelBuffer::new(width, height);
            tmp.copy_to_pixel_buffer(&mut pb)?;
            pixels[..pixel_count].copy_from_slice(&pb.pixels()[..pixel_count]);
            Ok(())
        }
    }
}

impl GpuSurfaceBackend for CpuSkiaSurface {
    fn kind(&self) -> GpuBackendKind {
        GpuBackendKind::CpuRaster
    }

    fn size(&self) -> (u32, u32) {
        (self.extent.width, self.extent.height)
    }

    fn resize(&mut self, width: u32, height: u32) -> Result<(), GpuSurfaceError> {
        let scale = self.extent.scale_factor;
        <Self as GpuFramePresenter>::resize(self, width, height, scale)
    }

    fn copy_to_pixel_buffer(&mut self, target: &mut PixelBuffer) -> Result<(), GpuSurfaceError> {
        read_surface_to_pixel_buffer(
            &mut self.surface,
            self.extent.width,
            self.extent.height,
            &mut self.readback_rgba,
            target,
        )
    }
}

impl GpuFramePresenter for CpuSkiaSurface {
    fn kind(&self) -> GpuBackendKind {
        GpuBackendKind::CpuRaster
    }

    fn extent(&self) -> SwapchainExtent {
        self.extent
    }

    fn lifecycle_state(&self) -> FrameLifecycleState {
        self.state
    }

    fn swapchain_recreations(&self) -> u64 {
        self.swapchain_recreations
    }

    fn last_telemetry(&self) -> Option<&FrameTelemetry> {
        self.last_telemetry.as_ref()
    }

    fn fallback_reason(&self) -> Option<&str> {
        self.fallback_reason.as_deref()
    }

    fn resize(
        &mut self,
        width: u32,
        height: u32,
        scale_factor: f32,
    ) -> Result<(), GpuSurfaceError> {
        if self.state != FrameLifecycleState::Idle {
            return Err(GpuSurfaceError::InvalidFrameState {
                expected: FrameLifecycleState::Idle.as_str(),
                actual: self.state.as_str(),
            });
        }
        let next = SwapchainExtent::new(width, height, scale_factor)?;
        if next.width == self.extent.width
            && next.height == self.extent.height
            && (next.scale_factor - self.extent.scale_factor).abs() <= f32::EPSILON
        {
            return Ok(());
        }
        if next.width != self.extent.width || next.height != self.extent.height {
            let next_surface =
                skia_safe::surfaces::raster_n32_premul((next.width as i32, next.height as i32))
                    .ok_or_else(|| {
                        GpuSurfaceError::SurfaceCreationFailed(format!(
                            "raster_n32_premul returned None for {}x{}",
                            next.width, next.height
                        ))
                    })?;
            self.surface = next_surface;
            self.readback_rgba
                .resize((next.width as usize) * (next.height as usize) * 4, 0);
        }
        self.extent = next;
        self.retained_frame = None;
        self.swapchain_recreations += 1;
        Ok(())
    }

    fn begin_frame(&mut self) -> Result<(), GpuSurfaceError> {
        if self.state != FrameLifecycleState::Idle {
            return Err(GpuSurfaceError::InvalidFrameState {
                expected: FrameLifecycleState::Idle.as_str(),
                actual: self.state.as_str(),
            });
        }
        let t0 = Instant::now();
        self.frame_start = Some(t0);
        self.acquire_us = t0.elapsed().as_micros() as u64;
        self.record_us = 0;
        self.submit_us = 0;
        self.state = FrameLifecycleState::Begun;
        Ok(())
    }

    fn render_display_list(
        &mut self,
        display_list: &DisplayList,
        scale_factor: f32,
        clear_color: ColorRgba,
        hud_banner: Option<&str>,
    ) -> Result<(), GpuSurfaceError> {
        GpuFramePresenter::render_display_list_with_plugins(
            self,
            display_list,
            scale_factor,
            clear_color,
            hud_banner,
            None,
        )
    }

    fn render_display_list_with_plugins(
        &mut self,
        display_list: &DisplayList,
        scale_factor: f32,
        clear_color: ColorRgba,
        hud_banner: Option<&str>,
        plugins: Option<SkiaPluginContext<'_>>,
    ) -> Result<(), GpuSurfaceError> {
        if self.state != FrameLifecycleState::Begun {
            return Err(GpuSurfaceError::InvalidFrameState {
                expected: FrameLifecycleState::Begun.as_str(),
                actual: self.state.as_str(),
            });
        }
        let t0 = Instant::now();
        self.retained_frame = None;
        let target = self.surface.canvas();
        target.clear(to_skia_color(clear_color));
        self.renderer
            .paint_display_list_opt_plugins(display_list, target, scale_factor, plugins);
        if let Some(banner) = hud_banner {
            self.renderer.paint_hud_banner(target, scale_factor, banner);
        }
        self.record_us = t0.elapsed().as_micros() as u64;
        self.state = FrameLifecycleState::Rendered;
        Ok(())
    }

    fn render_scene_with_debug_overlays(
        &mut self,
        scene: &CompositorScene,
        scale_factor: f32,
        clear_color: ColorRgba,
        overlays: crate::FramePaintLayers<'_>,
        plugins: Option<SkiaPluginContext<'_>>,
    ) -> Result<(), GpuSurfaceError> {
        if self.state != FrameLifecycleState::Begun {
            return Err(GpuSurfaceError::InvalidFrameState {
                expected: FrameLifecycleState::Begun.as_str(),
                actual: self.state.as_str(),
            });
        }
        let t0 = Instant::now();
        self.render_scene_cached_with_overlays(
            scene,
            scale_factor,
            clear_color,
            overlays,
            plugins,
        )?;
        self.record_us = t0.elapsed().as_micros() as u64;
        self.state = FrameLifecycleState::Rendered;
        Ok(())
    }

    fn submit_frame(&mut self) -> Result<(), GpuSurfaceError> {
        if self.state != FrameLifecycleState::Rendered {
            return Err(GpuSurfaceError::InvalidFrameState {
                expected: FrameLifecycleState::Rendered.as_str(),
                actual: self.state.as_str(),
            });
        }
        let t0 = Instant::now();
        self.submit_us = t0.elapsed().as_micros() as u64;
        self.state = FrameLifecycleState::Submitted;
        Ok(())
    }

    fn present_frame(&mut self) -> Result<FrameTelemetry, GpuSurfaceError> {
        if self.state != FrameLifecycleState::Submitted {
            return Err(GpuSurfaceError::InvalidFrameState {
                expected: FrameLifecycleState::Submitted.as_str(),
                actual: self.state.as_str(),
            });
        }
        let t_present = Instant::now();
        self.frame_index += 1;
        let present_us = t_present.elapsed().as_micros() as u64;
        let total_us = self
            .frame_start
            .take()
            .map_or(self.acquire_us + self.record_us + self.submit_us + present_us, |t| {
                t.elapsed().as_micros() as u64
            });
        let telemetry = FrameTelemetry {
            backend: GpuBackendKind::CpuRaster,
            frame_index: self.frame_index,
            width: self.extent.width,
            height: self.extent.height,
            scale_factor: self.extent.scale_factor,
            acquire_us: self.acquire_us,
            record_us: self.record_us,
            submit_us: self.submit_us,
            present_us,
            total_us,
            swapchain_recreations: self.swapchain_recreations,
            fallback_reason: self.fallback_reason.clone(),
        };
        self.last_telemetry = Some(telemetry.clone());
        self.state = FrameLifecycleState::Idle;
        Ok(telemetry)
    }

    fn abort_frame(&mut self) {
        self.retained_frame = None;
        self.frame_start = None;
        self.state = FrameLifecycleState::Idle;
    }

    fn trim_gpu_memory(&mut self, level: super::MemoryPressureLevel) {
        self.renderer.trim_memory(level);
    }
}
