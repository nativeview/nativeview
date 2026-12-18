//! Generic Skia Ganesh hardware GPU frame presenter (`GaneshPresenter<S>`) shared across
//! Apple Metal, Vulkan, and Direct3D 12 swapchains.
//!
//! Centralizes the frame lifecycle state machine (`Idle -> Begun -> Rendered -> Submitted -> Idle`),
//! per-stage timing telemetry, `SkiaCanvasRenderer` dispatch, offscreen readback, and HiDPI resize
//! guards so each platform backend implements only its thin [`NativeSwapchain`] surface hooks.

use std::time::Instant;

use nativeview_abi::ColorRgba;
use skia_safe::{
    gpu::{self, surfaces, DirectContext, SurfaceOrigin, SyncCpu},
    ImageInfo, Surface,
};

use super::skia::damage_clip::{PresentedFrameHistory, RetainedSurfaceState};
use super::skia_renderer::{
    read_surface_to_pixel_buffer, to_skia_color, RendererCacheStats, SkiaCanvasRenderer,
};
use super::{
    FrameLifecycleState, FrameTelemetry, GpuBackendKind, GpuContextLossReason, GpuFramePresenter,
    GpuSurfaceError, MemoryPressureLevel, SkiaPluginContext, SwapchainExtent,
};
use crate::PixelBuffer;
use crate::retained::CompositorScene;
use crate::DisplayList;

pub use super::native_swapchain::NativeSwapchain;

/// Allocates a budgeted GPU-resident offscreen Skia `Surface` for any Ganesh backend.
pub(crate) fn create_ganesh_offscreen_surface(
    direct_context: &mut DirectContext,
    extent: SwapchainExtent,
    backend_label: &'static str,
) -> Result<Surface, GpuSurfaceError> {
    let info = ImageInfo::new_n32_premul((extent.width as i32, extent.height as i32), None);
    surfaces::render_target(
        direct_context,
        gpu::Budgeted::Yes,
        &info,
        None,
        SurfaceOrigin::TopLeft,
        None,
        None,
        None,
    )
    .ok_or_else(|| {
        GpuSurfaceError::SurfaceCreationFailed(format!(
            "{backend_label} GPU render_target returned None for {}x{}",
            extent.width, extent.height
        ))
    })
}

/// Shared Skia Ganesh frame presenter parameterized over a platform [`NativeSwapchain`].
pub struct GaneshPresenter<S: NativeSwapchain> {
    // Drop order invariant: `renderer` owns GPU-backed `skia_safe::Image` textures tied to
    // `inner`'s `DirectContext` and MUST drop (and evict GPU caches) strictly BEFORE `inner`.
    pub(super) renderer: SkiaCanvasRenderer,
    pub(super) inner: S,
    extent: SwapchainExtent,
    state: FrameLifecycleState,
    frame_index: u64,
    swapchain_recreations: u64,
    frame_start: Option<Instant>,
    acquire_us: u64,
    record_us: u64,
    submit_us: u64,
    last_telemetry: Option<FrameTelemetry>,
    readback_rgba: Vec<u8>,
    retained_offscreen: Option<RetainedSurfaceState>,
    window_history: PresentedFrameHistory,
    pending_window_state: Option<RetainedSurfaceState>,
    last_damage: nativeview_compositor::DamageRegion,
}

impl<S: NativeSwapchain> Drop for GaneshPresenter<S> {
    fn drop(&mut self) {
        if !self.inner.is_context_lost() {
            self.inner.sync_gpu_before_evict();
        }
        self.renderer.evict_gpu_caches();
    }
}

impl<S: NativeSwapchain> GaneshPresenter<S> {
    /// Wraps a constructed platform [`NativeSwapchain`] with lifecycle state & telemetry tracking.
    pub fn new(inner: S, extent: SwapchainExtent) -> Self {
        let renderer = SkiaCanvasRenderer::new();
        #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
        if let Some(device) = inner.metal_device() {
            renderer.caches.borrow_mut().external_textures.set_metal_device(device);
        }
        #[cfg(all(feature = "skia-d3d", target_os = "windows"))]
        if let Some(device) = inner.d3d12_device() {
            renderer.caches.borrow_mut().external_textures.set_d3d12_device(device);
        }
        #[cfg(feature = "skia-vulkan")]
        if let Some(ctx) = inner.vulkan_external_context() {
            renderer.caches.borrow_mut().external_textures.set_vulkan_context(ctx);
        }
        Self {
            renderer,
            inner,
            extent,
            state: FrameLifecycleState::Idle,
            frame_index: 0,
            swapchain_recreations: 0,
            frame_start: None,
            acquire_us: 0,
            record_us: 0,
            submit_us: 0,
            last_telemetry: None,
            readback_rgba: Vec::new(),
            retained_offscreen: None,
            window_history: PresentedFrameHistory::default(),
            pending_window_state: None,
            last_damage: nativeview_compositor::DamageRegion::empty(),
        }
    }

    /// Returns `true` when this presenter renders directly into a native window swapchain.
    pub fn is_window_attached(&self) -> bool {
        self.inner.is_window_attached()
    }

    #[cfg(test)]
    pub(crate) fn inner_mut(&mut self) -> &mut S {
        &mut self.inner
    }

    /// Returns cumulative Skia renderer cache telemetry for this presenter.
    pub fn cache_stats(&self) -> RendererCacheStats {
        self.renderer.cache_stats()
    }

    /// Resets renderer cache hit/miss counters without evicting live entries.
    pub fn reset_cache_stats(&self) {
        self.renderer.reset_cache_stats();
    }

    /// Returns the owned [`SkiaCanvasRenderer`] holding per-presenter caches.
    pub fn renderer(&self) -> &SkiaCanvasRenderer {
        &self.renderer
    }

    /// Immediately evicts all GPU-backed textures retained by this presenter's renderer.
    pub fn evict_gpu_caches(&self) {
        self.renderer.evict_gpu_caches();
    }

    /// Inspects a direct-paint plugin's per-presenter cache for `slot`.
    pub fn inspect_direct_cache<T: crate::DirectPluginCache, R>(&self, slot: nativeview_store::TableSlot, f: impl FnOnce(&T) -> R) -> Option<R> {
        self.renderer.inspect_direct_cache(slot, f)
    }
    /// Mutably inspects a direct-paint plugin's per-presenter cache for `slot`.
    pub fn inspect_direct_cache_mut<T: crate::DirectPluginCache, R>(&self, slot: nativeview_store::TableSlot, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        self.renderer.inspect_direct_cache_mut(slot, f)
    }

    /// Returns `true` when the underlying native GPU swapchain or `DirectContext` is lost.
    pub fn is_context_lost(&mut self) -> bool {
        self.inner.is_context_lost()
    }

    /// Enforces `[INV:gpu-context-loss-drop-order]`: drops all GPU-backed renderer textures first,
    /// aborts any active per-frame surface/drawable, and marks the native swapchain lost/abandoned.
    pub fn evict_and_abandon_for_loss(&mut self, reason: GpuContextLossReason) {
        self.retained_offscreen = None;
        self.window_history.clear();
        self.pending_window_state = None;
        self.renderer.evict_gpu_caches();
        self.abort_frame();
        self.inner.mark_context_lost(reason);
    }

    /// Trims renderer caches and `DirectContext` GPU memory according to `level`.
    pub fn trim_gpu_memory(&mut self, level: MemoryPressureLevel) {
        if matches!(level, MemoryPressureLevel::Background | MemoryPressureLevel::Critical)
            && !self.inner.is_context_lost()
        {
            self.inner.sync_gpu_before_evict();
        }
        self.renderer.trim_memory(level);
        self.inner.trim_gpu_memory(level);
    }

    fn render_offscreen_with(
        &mut self,
        clear_color: Option<ColorRgba>,
        paint: impl FnOnce(&SkiaCanvasRenderer, &skia_safe::Canvas, &mut DirectContext),
    ) -> Result<bool, GpuSurfaceError> {
        let (active, completed) = (self.inner.current_gpu_ticket(), self.inner.completed_gpu_ticket());
        let Some((surface, dc)) = self.inner.offscreen_surface_and_context_mut() else {
            return Ok(false);
        };
        self.renderer.caches.borrow_mut().external_textures.sync_gpu_frame(active, completed);
        let canvas = surface.canvas();
        if let Some(color) = clear_color {
            canvas.clear(to_skia_color(color));
        }
        paint(&self.renderer, canvas, dc);
        if let Err(e) = dc.flush_and_submit_surface(surface, SyncCpu::Yes) {
            if dc.abandoned() {
                self.evict_and_abandon_for_loss(GpuContextLossReason::ContextAbandoned);
                return Err(self.inner.context_lost_error());
            }
            return Err(GpuSurfaceError::FlushFailed(e.to_string()));
        }
        self.inner.mark_offscreen_synced();
        let done = self.inner.completed_gpu_ticket();
        self.renderer.caches.borrow_mut().external_textures.finish_gpu_frame(done);
        Ok(true)
    }

    /// Renders `display_list` using this presenter's owned GPU-cached [`SkiaCanvasRenderer`] and
    /// `DirectContext` (uploading images and plugins to VRAM once and reusing across warm frames).
    pub fn render_cached_with_plugins(
        &mut self,
        display_list: &DisplayList,
        scale_factor: f32,
        clear_color: ColorRgba,
        plugins: Option<SkiaPluginContext<'_>>,
    ) -> Result<(), GpuSurfaceError> {
        if self.inner.is_context_lost() {
            return Err(self.inner.context_lost_error());
        }
        self.retained_offscreen = None;
        if self.render_offscreen_with(Some(clear_color), |r, c, dc| {
            r.paint_display_list_with_gpu_context(display_list, c, scale_factor, plugins, Some(dc));
        })? {
            Ok(())
        } else {
            self.execute_frame_with_plugins(display_list, scale_factor, clear_color, None, plugins)
                .map(|_| ())
        }
    }

    /// Renders `scene` directly using this presenter's owned GPU-cached [`SkiaCanvasRenderer`]
    /// and `DirectContext` with zero intermediate `DisplayList` allocation.
    pub fn render_scene_cached_with_plugins(
        &mut self,
        scene: &CompositorScene,
        scale_factor: f32,
        clear_color: ColorRgba,
        plugins: Option<SkiaPluginContext<'_>>,
    ) -> Result<(), GpuSurfaceError> {
        self.render_scene_cached_with_overlays(
            scene, scale_factor, clear_color, crate::FramePaintLayers::default(), plugins,
        )
    }

    /// Renders `scene` plus post-scene [`crate::FramePaintLayers`] using this presenter's GPU-cached
    /// [`SkiaCanvasRenderer`] and `DirectContext`, clipping to incremental damage on retained
    /// offscreen surfaces.
    pub fn render_scene_cached_with_overlays(
        &mut self,
        scene: &CompositorScene,
        scale_factor: f32,
        clear_color: ColorRgba,
        overlays: crate::FramePaintLayers<'_>,
        plugins: Option<SkiaPluginContext<'_>>,
    ) -> Result<(), GpuSurfaceError> {
        if self.inner.is_context_lost() {
            return Err(self.inner.context_lost_error());
        }
        let has_overlays = !overlays.layers.is_empty() || overlays.hud_banner.is_some();
        let damage = RetainedSurfaceState::resolve_damage(
            self.retained_offscreen,
            scene,
            self.extent,
            scale_factor,
            clear_color,
            has_overlays,
            plugins.is_some(),
        );
        if !self.inner.is_window_attached() && damage.is_empty() && !has_overlays {
            self.last_damage = damage;
            return Ok(());
        }
        if self.render_offscreen_with(None, |r, c, dc| {
            r.paint_scene_with_damage_and_overlays_gpu(
                c,
                scene,
                &damage,
                scale_factor,
                clear_color,
                overlays,
                plugins,
                Some(dc),
            );
        })? {
            self.last_damage = damage;
            self.retained_offscreen = (!has_overlays).then(|| {
                RetainedSurfaceState::from_frame(scene, self.extent, scale_factor, clear_color)
            });
            Ok(())
        } else {
            self.execute_scene_with_debug_overlays(scene, scale_factor, clear_color, overlays, plugins)
                .map(|_| ())
        }
    }

    /// Reads back pixels from an offscreen GPU render target into `target`.
    pub fn copy_to_pixel_buffer(&mut self, target: &mut PixelBuffer) -> Result<(), GpuSurfaceError> {
        if self.inner.is_context_lost() {
            return Err(self.inner.context_lost_error());
        }
        if let Some((surface, direct_context)) = self.inner.offscreen_surface_and_context_mut() {
            if let Err(e) = direct_context.flush_and_submit_surface(surface, SyncCpu::Yes) {
                if direct_context.abandoned() {
                    self.evict_and_abandon_for_loss(GpuContextLossReason::ContextAbandoned);
                    return Err(self.inner.context_lost_error());
                }
                return Err(GpuSurfaceError::FlushFailed(e.to_string()));
            }
            read_surface_to_pixel_buffer(
                surface,
                self.extent.width,
                self.extent.height,
                &mut self.readback_rgba,
                target,
            )
        } else {
            Err(GpuSurfaceError::ReadbackFailed(
                S::WINDOW_READBACK_ERROR.to_string(),
            ))
        }
    }
}

impl<S: NativeSwapchain> GpuFramePresenter for GaneshPresenter<S> {
    fn kind(&self) -> GpuBackendKind {
        S::KIND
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
        None
    }

    fn resize(
        &mut self,
        width: u32,
        height: u32,
        scale_factor: f32,
    ) -> Result<(), GpuSurfaceError> {
        if self.inner.is_context_lost() {
            return Err(self.inner.context_lost_error());
        }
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

        let recreated = self.inner.resize_native(self.extent, next)?;
        self.extent = next;
        self.retained_offscreen = None;
        self.window_history.clear();
        self.pending_window_state = None;
        if recreated {
            self.swapchain_recreations += 1;
        }
        Ok(())
    }

    fn begin_frame(&mut self) -> Result<(), GpuSurfaceError> {
        if self.inner.is_context_lost() {
            return Err(self.inner.context_lost_error());
        }
        if self.state != FrameLifecycleState::Idle {
            return Err(GpuSurfaceError::InvalidFrameState {
                expected: FrameLifecycleState::Idle.as_str(),
                actual: self.state.as_str(),
            });
        }
        let t0 = Instant::now();
        self.frame_start = Some(t0);
        self.record_us = 0;
        self.submit_us = 0;

        let prev_recreations = self.swapchain_recreations;
        self.inner.begin_native_frame(self.extent, &mut self.swapchain_recreations)?;
        if self.swapchain_recreations != prev_recreations {
            self.window_history.clear();
            self.pending_window_state = None;
        }
        let (active, completed) = (self.inner.current_gpu_ticket(), self.inner.completed_gpu_ticket());
        self.renderer.caches.borrow_mut().external_textures.sync_gpu_frame(active, completed);

        self.acquire_us = t0.elapsed().as_micros() as u64;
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
        self.render_display_list_with_plugins(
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
        self.retained_offscreen = None;
        self.pending_window_state = None;
        self.last_damage = nativeview_compositor::DamageRegion::empty();
        let (surface, direct_context) = self.inner.active_surface_and_context_mut()?;
        let canvas = surface.canvas();
        canvas.clear(to_skia_color(clear_color));
        self.renderer.paint_display_list_with_gpu_context(
            display_list,
            canvas,
            scale_factor,
            plugins,
            Some(direct_context),
        );
        if let Some(banner) = hud_banner {
            self.renderer.paint_hud_banner(canvas, scale_factor, banner);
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
        let has_overlays = !overlays.layers.is_empty() || overlays.hud_banner.is_some();
        let retained = if !self.inner.is_window_attached() {
            self.retained_offscreen
        } else {
            self.window_history.at_age(self.inner.buffer_age()).flatten()
        };
        let damage = RetainedSurfaceState::resolve_damage(
            retained,
            scene,
            self.extent,
            scale_factor,
            clear_color,
            has_overlays,
            plugins.is_some(),
        );
        let (surface, direct_context) = self.inner.active_surface_and_context_mut()?;
        self.renderer.paint_scene_with_damage_and_overlays_gpu(
            surface.canvas(),
            scene,
            &damage,
            scale_factor,
            clear_color,
            overlays,
            plugins,
            Some(direct_context),
        );
        self.last_damage = damage;
        let next_state = (!has_overlays).then(|| {
            RetainedSurfaceState::from_frame(scene, self.extent, scale_factor, clear_color)
        });
        if !self.inner.is_window_attached() {
            self.retained_offscreen = next_state;
        } else {
            self.pending_window_state = next_state;
        }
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
        self.inner.submit_native_frame()?;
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
        let batch = self.renderer.caches.borrow_mut().external_textures.drain_retired_for_commit();
        if !batch.is_empty()
            && let Some(unattached) = self.inner.attach_gpu_retirement(Box::new(batch))
            && let Ok(batch) = unattached.downcast::<Vec<super::external_texture::RetiredExternalTexture>>()
        {
            self.renderer.caches.borrow_mut().external_textures.requeue_retired(*batch);
        }
        if !self.last_damage.is_full() && !self.last_damage.is_empty() {
            self.inner
                .present_native_frame_with_damage(self.last_damage.rects())?;
        } else {
            self.inner.present_native_frame()?;
        }
        self.last_damage = nativeview_compositor::DamageRegion::empty();
        if self.inner.is_window_attached() {
            self.window_history.push(self.pending_window_state.take());
        }
        let done = self.inner.completed_gpu_ticket();
        self.renderer.caches.borrow_mut().external_textures.finish_gpu_frame(done);

        self.frame_index += 1;
        let present_us = t_present.elapsed().as_micros() as u64;
        let total_us = self.frame_start.take().map_or(
            self.acquire_us + self.record_us + self.submit_us + present_us,
            |t| t.elapsed().as_micros() as u64,
        );
        let telemetry = FrameTelemetry {
            backend: S::KIND,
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
            fallback_reason: None,
        };
        self.last_telemetry = Some(telemetry.clone());
        self.state = FrameLifecycleState::Idle;
        Ok(telemetry)
    }

    fn abort_frame(&mut self) {
        self.inner.abort_native_frame();
        self.retained_offscreen = None;
        self.window_history.clear();
        self.pending_window_state = None;
        self.last_damage = nativeview_compositor::DamageRegion::empty();
        self.frame_start = None;
        self.state = FrameLifecycleState::Idle;
    }

    fn is_context_lost(&mut self) -> bool {
        GaneshPresenter::is_context_lost(self)
    }

    fn evict_and_abandon_for_loss(&mut self, reason: GpuContextLossReason) {
        GaneshPresenter::evict_and_abandon_for_loss(self, reason);
    }

    fn trim_gpu_memory(&mut self, level: MemoryPressureLevel) {
        GaneshPresenter::trim_gpu_memory(self, level);
    }
}
