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

/// Platform-specific Skia Ganesh swapchain & offscreen render-target hooks driven by
/// [`GaneshPresenter`].
pub trait NativeSwapchain {
    /// Hardware backend kind reported in telemetry and [`GpuFramePresenter::kind`].
    const KIND: GpuBackendKind;

    /// Diagnostic message returned when CPU pixel readback is requested on a window-attached
    /// swapchain that presents directly to the compositor.
    const WINDOW_READBACK_ERROR: &'static str;

    /// Returns `true` when presenting directly to a native window surface.
    fn is_window_attached(&self) -> bool;

    /// Returns the offscreen GPU [`Surface`] and [`DirectContext`] when offscreen, or `None` when
    /// attached to a native window.
    fn offscreen_surface_and_context_mut(&mut self) -> Option<(&mut Surface, &mut DirectContext)>;

    /// Resizes the native swapchain or offscreen GPU render target to `next`.
    ///
    /// Returns `Ok(true)` if underlying GPU swapchain/render-target resources were recreated
    /// (incrementing `swapchain_recreations`), or `Ok(false)` for either a scale-factor-only
    /// metadata update or a deferred recreation handled by [`Self::begin_native_frame`].
    fn resize_native(
        &mut self,
        prev: SwapchainExtent,
        next: SwapchainExtent,
    ) -> Result<bool, GpuSurfaceError>;

    /// Acquires the next drawable / swapchain image for rendering.
    ///
    /// Increments `recreations` immediately if an internal dirty swapchain is recreated so the
    /// counter is preserved even if a subsequent acquire step fails.
    fn begin_native_frame(
        &mut self,
        extent: SwapchainExtent,
        recreations: &mut u64,
    ) -> Result<(), GpuSurfaceError>;

    /// Returns the active [`Surface`] and [`DirectContext`] to record Skia draw commands into.
    fn active_surface_and_context_mut(
        &mut self,
    ) -> Result<(&mut Surface, &mut DirectContext), GpuSurfaceError>;

    /// Flushes and submits recorded GPU commands for the current frame.
    fn submit_native_frame(&mut self) -> Result<(), GpuSurfaceError>;

    /// Presents the submitted drawable/image on window targets (no-op for offscreen targets).
    fn present_native_frame(&mut self) -> Result<(), GpuSurfaceError>;

    /// Releases any per-frame acquired drawable/surface after an error or explicit abort.
    fn abort_native_frame(&mut self);

    /// Returns `true` when the underlying native GPU device, surface, or `DirectContext` is lost.
    fn is_context_lost(&mut self) -> bool {
        false
    }

    /// Constructs a structured [`GpuSurfaceError::ContextLost`] describing the active loss state.
    fn context_lost_error(&self) -> GpuSurfaceError {
        GpuSurfaceError::context_lost(
            Self::KIND,
            GpuContextLossReason::ContextAbandoned,
            0,
            "GPU context previously lost or abandoned",
        )
    }

    /// Marks the swapchain lost, drops native/Skia render-target surfaces, and abandons the
    /// `DirectContext` so teardown never waits on a lost GPU device.
    fn mark_context_lost(&mut self, _reason: GpuContextLossReason) {}

    /// Trims Skia `DirectContext` GPU memory according to `level`.
    fn trim_gpu_memory(&mut self, _level: MemoryPressureLevel) {}

    /// Optional retained `id<MTLDevice>` handle for zero-copy external-texture import.
    #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
    fn metal_device(&self) -> Option<super::external_texture_metal::MetalDeviceHandle> {
        None
    }

    /// Optional D3D12 device + command queue handles for zero-copy shared-handle import.
    #[cfg(all(feature = "skia-d3d", target_os = "windows"))]
    fn d3d12_device(&self) -> Option<super::external_texture_d3d12::D3d12DeviceHandle> {
        None
    }

    /// Optional Vulkan device/instance context for zero-copy DMA-BUF / AHardwareBuffer import.
    #[cfg(feature = "skia-vulkan")]
    fn vulkan_external_context(
        &self,
    ) -> Option<super::external_texture_vulkan::VulkanExternalContext> {
        None
    }

    /// Monotonic GPU submit ticket for the frame currently being recorded (`0` = synchronous/CPU).
    fn current_gpu_ticket(&self) -> u64 {
        0
    }

    /// Highest GPU submit ticket known completed by hardware (`u64::MAX` = synchronous/no pending work).
    fn completed_gpu_ticket(&self) -> u64 {
        u64::MAX
    }

    /// Hands off an opaque `Send` retirement payload to drop on async GPU completion (push-based).
    /// Returns `Some(token)` when unsupported so synchronous/non-Metal swapchains keep pull-based retirement.
    fn attach_gpu_retirement(
        &mut self,
        token: Box<dyn std::any::Any + Send>,
    ) -> Option<Box<dyn std::any::Any + Send>> {
        Some(token)
    }

    /// Waits for in-flight GPU work before evicting GPU-retained external textures on teardown or
    /// memory pressure (never called when context is lost).
    fn sync_gpu_before_evict(&mut self) {}

    /// Advances completion tracking after a synchronous offscreen `SyncCpu::Yes` flush.
    fn mark_offscreen_synced(&mut self) {}
}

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
        }
    }

    pub fn is_window_attached(&self) -> bool {
        self.inner.is_window_attached()
    }

    #[cfg(test)]
    pub(crate) fn inner_mut(&mut self) -> &mut S {
        &mut self.inner
    }

    pub fn cache_stats(&self) -> RendererCacheStats {
        self.renderer.cache_stats()
    }

    pub fn reset_cache_stats(&self) {
        self.renderer.reset_cache_stats();
    }

    pub fn renderer(&self) -> &SkiaCanvasRenderer {
        &self.renderer
    }

    pub fn evict_gpu_caches(&self) {
        self.renderer.evict_gpu_caches();
    }

    pub fn inspect_direct_cache<T: crate::DirectPluginCache, R>(&self, slot: nativeview_store::TableSlot, f: impl FnOnce(&T) -> R) -> Option<R> {
        self.renderer.inspect_direct_cache(slot, f)
    }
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
        clear_color: ColorRgba,
        paint: impl FnOnce(&SkiaCanvasRenderer, &skia_safe::Canvas, &mut DirectContext),
    ) -> Result<bool, GpuSurfaceError> {
        let (active, completed) = (self.inner.current_gpu_ticket(), self.inner.completed_gpu_ticket());
        let Some((surface, dc)) = self.inner.offscreen_surface_and_context_mut() else {
            return Ok(false);
        };
        self.renderer.caches.borrow_mut().external_textures.sync_gpu_frame(active, completed);
        let canvas = surface.canvas();
        canvas.clear(to_skia_color(clear_color));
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
        if self.render_offscreen_with(clear_color, |r, c, dc| {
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
        if self.render_offscreen_with(clear_color, |r, c, dc| {
            r.paint_scene_with_gpu_context(scene, c, scale_factor, plugins, Some(dc));
            for layer in overlays.layers {
                layer.paint(c, scale_factor);
            }
            if let Some(banner) = overlays.hud_banner {
                r.paint_hud_banner(c, scale_factor, banner);
            }
        })? {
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

        self.inner.begin_native_frame(self.extent, &mut self.swapchain_recreations)?;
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
        let (surface, direct_context) = self.inner.active_surface_and_context_mut()?;
        let canvas = surface.canvas();
        canvas.clear(to_skia_color(clear_color));
        self.renderer.paint_scene_with_gpu_context(
            scene,
            canvas,
            scale_factor,
            plugins,
            Some(direct_context),
        );
        for layer in overlays.layers {
            layer.paint(canvas, scale_factor);
        }
        if let Some(banner) = overlays.hud_banner {
            self.renderer.paint_hud_banner(canvas, scale_factor, banner);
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
        self.inner.present_native_frame()?;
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
