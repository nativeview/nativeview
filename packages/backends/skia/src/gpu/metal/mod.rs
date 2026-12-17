//! Apple Metal hardware GPU swapchain and offscreen render target (`--features skia-metal`).
//!
//! Uses `MTLCreateSystemDefaultDevice` + `MTLCommandQueue` + `CAMetalLayer` +
//! `skia_safe::gpu::direct_contexts::make_metal` + `backend_render_targets::make_mtl` (with
//! `wrap_mtk_view` helper for native `MTKView` embedding), non-blocking 3-slot command-buffer
//! error observation, and safe `CAMetalLayer` detachment on context loss or teardown.

#[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
mod setup;

use super::{GpuContextLossReason, GpuSurfaceConfig, SwapchainExtent};

/// Raw `MTLCommandBufferError::Timeout` error code (`NSError.code`).
pub const MTL_CMD_BUF_ERR_TIMEOUT: isize = 2;
/// Raw `MTLCommandBufferError::OutOfMemory` error code (`NSError.code`).
pub const MTL_CMD_BUF_ERR_OUT_OF_MEMORY: isize = 8;
/// Raw `MTLCommandBufferError::DeviceRemoved` error code (`NSError.code`).
pub const MTL_CMD_BUF_ERR_DEVICE_REMOVED: isize = 11;

/// Classifies an `MTLCommandBufferError` integer code (`NSError.code`) into a structured
/// [`GpuContextLossReason`].
#[inline]
pub const fn classify_metal_cmd_error_code(code: isize) -> GpuContextLossReason {
    match code {
        MTL_CMD_BUF_ERR_DEVICE_REMOVED => GpuContextLossReason::DeviceRemoved,
        MTL_CMD_BUF_ERR_TIMEOUT => GpuContextLossReason::DeviceHung,
        MTL_CMD_BUF_ERR_OUT_OF_MEMORY => GpuContextLossReason::OutOfDeviceMemory,
        _ => GpuContextLossReason::DeviceLost,
    }
}

/// Configuration summary for the Apple Metal swapchain.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MetalSwapchainConfig {
    /// Physical pixel extent and HiDPI backing scale factor.
    pub extent: SwapchainExtent,
    /// Whether `CAMetalLayer` presentation synchronizes to display VSync.
    pub vsync: bool,
    /// Maximum number of drawables in the `CAMetalLayer` pool (`2` or `3`).
    pub maximum_drawable_count: u32,
    /// Whether presentation participates in Core Animation `CATransaction` commits.
    pub presents_with_transaction: bool,
}

impl MetalSwapchainConfig {
    /// Derives a validated [`MetalSwapchainConfig`] from a generic [`GpuSurfaceConfig`].
    pub fn from_surface_config(
        config: GpuSurfaceConfig,
    ) -> Result<Self, super::GpuSurfaceError> {
        let extent = config.extent()?;
        Ok(Self {
            extent,
            vsync: config.vsync,
            maximum_drawable_count: config.swapchain_image_count.clamp(2, 3),
            presents_with_transaction: false,
        })
    }
}

#[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
mod imp {
    use nativeview_abi::ColorRgba;
    use objc2::{rc::Retained, runtime::ProtocolObject};
    use objc2_core_foundation::CGSize;
    use objc2_metal::{MTLCommandBuffer, MTLCommandBufferError, MTLCommandQueue, MTLDevice};
    use objc2_quartz_core::{CAMetalDrawable, CAMetalLayer};
    use raw_window_handle::HasWindowHandle;
    use skia_safe::{
        gpu::{mtl, DirectContext, SyncCpu},
        Surface,
    };

    #[cfg(target_os = "macos")]
    use objc2_app_kit::NSView;

    #[cfg(test)]
    use super::setup::{create_metal_context_with_options, create_metal_context_with_warmup};
    use super::setup::{
        acquire_metal_drawable_surface, commit_cmd_buf_with_retired, create_and_attach_metal_layer,
        create_metal_context_for_offscreen, create_metal_context_for_window, detach_metal_layer,
        render_mtk_view_with_overlays, GpuDropToken, PendingCmdRing,
    };
    use super::{
        classify_metal_cmd_error_code, MetalSwapchainConfig, MTL_CMD_BUF_ERR_DEVICE_REMOVED,
        MTL_CMD_BUF_ERR_OUT_OF_MEMORY, MTL_CMD_BUF_ERR_TIMEOUT,
    };

    const _: () = {
        assert!(MTLCommandBufferError::Timeout.0 as isize == MTL_CMD_BUF_ERR_TIMEOUT);
        assert!(MTLCommandBufferError::OutOfMemory.0 as isize == MTL_CMD_BUF_ERR_OUT_OF_MEMORY);
        assert!(MTLCommandBufferError::DeviceRemoved.0 as isize == MTL_CMD_BUF_ERR_DEVICE_REMOVED);
    };
    use crate::gpu::ganesh::{
        create_ganesh_offscreen_surface, GaneshPresenter, NativeSwapchain,
    };
    use crate::gpu::memory_pressure::trim_direct_context_memory;
    use crate::gpu::{
        GpuBackendKind, GpuContextLossReason, GpuSurfaceConfig, GpuSurfaceError,
        MemoryPressureLevel, SwapchainExtent,
    };
    use crate::DisplayList;

    const MAX_CONSECUTIVE_DRAWABLE_MISSES: u8 = 5;

    enum MetalTarget {
        /// Attached to a native window's `CAMetalLayer` (zero-copy hardware presentation).
        /// Drop order: Skia `active_surface` drops BEFORE `active_drawable` which drops BEFORE `layer`.
        WindowLayer {
            active_surface: Option<Surface>,
            active_drawable: Option<Retained<ProtocolObject<dyn CAMetalDrawable>>>,
            layer: Retained<CAMetalLayer>,
            #[cfg(target_os = "macos")]
            ns_view: Option<Retained<NSView>>,
        },
        /// GPU-resident offscreen `SkSurface` render target backed by a Metal texture in VRAM.
        /// Wrapped in `Option` so `Drop` releases it strictly BEFORE `DirectContext` abandon.
        Offscreen { surface: Option<Surface> },
    }

    /// Platform-specific Apple Metal swapchain resources managed by [`GaneshPresenter`].
    pub struct MetalNativeSwapchain {
        // Drop order invariant [INV:gpu-context-loss-drop-order]: Skia surfaces & DirectContext
        // must drop strictly BEFORE command queue & MTLDevice.
        target: MetalTarget,
        pending_cmd_bufs: PendingCmdRing,
        staged_retired: Vec<GpuDropToken>,
        direct_context: DirectContext,
        command_queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
        _device: Retained<ProtocolObject<dyn MTLDevice>>,
        consecutive_drawable_misses: u8,
        deferred_pso_stage: u8,
        context_lost: bool,
        loss_reason: Option<GpuContextLossReason>,
        loss_code: i32,
        loss_detail: Option<String>,
    }

    impl MetalNativeSwapchain {
        fn new_inner(
            target: MetalTarget,
            direct_context: DirectContext,
            command_queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
            device: Retained<ProtocolObject<dyn MTLDevice>>,
        ) -> Self {
            let deferred_pso_stage = if matches!(target, MetalTarget::Offscreen { .. }) {
                crate::gpu::pso::DEFERRED_PSO_STAGE_COUNT
            } else {
                0
            };
            Self {
                target, pending_cmd_bufs: PendingCmdRing::new(), staged_retired: Vec::new(),
                direct_context, command_queue, _device: device, consecutive_drawable_misses: 0,
                deferred_pso_stage, context_lost: false, loss_reason: None, loss_code: 0,
                loss_detail: None,
            }
        }

        fn record_context_loss(
            &mut self,
            reason: GpuContextLossReason,
            code: i32,
            detail: impl Into<String>,
        ) {
            self.context_lost = true;
            if self.loss_reason.is_none() {
                self.loss_reason = Some(reason);
                self.loss_code = code;
                self.loss_detail = Some(detail.into());
            }
            match &mut self.target {
                MetalTarget::WindowLayer {
                    active_surface,
                    active_drawable,
                    ..
                } => {
                    active_surface.take();
                    active_drawable.take();
                }
                MetalTarget::Offscreen { surface } => {
                    surface.take();
                }
            }
            self.pending_cmd_bufs.clear();
            self.staged_retired.clear();
            self.direct_context.abandon();
        }

        fn record_cmd_buf_error(
            &mut self,
            cb: &ProtocolObject<dyn MTLCommandBuffer>,
        ) -> GpuSurfaceError {
            let code = cb.error().map_or(0isize, |err| {
                // SAFETY: `MTLCommandBuffer::error` returns a live `NSError` whose `code` selector
                // returns `NSInteger` (`isize`).
                unsafe { objc2::msg_send![&*err, code] }
            });
            let reason = classify_metal_cmd_error_code(code);
            self.record_context_loss(
                reason,
                code as i32,
                format!("MTLCommandBuffer failed with error code {code}"),
            );
            self.context_lost_error()
        }

        fn poll_pending_command_buffers(&mut self) -> Result<(), GpuSurfaceError> {
            if let Some(cb) = self.pending_cmd_bufs.poll() {
                return Err(self.record_cmd_buf_error(&cb));
            }
            Ok(())
        }

        fn push_pending_command_buffer(
            &mut self,
            cmd_buf: Retained<ProtocolObject<dyn MTLCommandBuffer>>,
        ) -> Result<(), GpuSurfaceError> {
            if let Some(err_cb) = self.pending_cmd_bufs.push(cmd_buf) {
                return Err(self.record_cmd_buf_error(&err_cb));
            }
            Ok(())
        }

        #[cfg(test)]
        pub(crate) fn direct_context_mut(&mut self) -> &mut DirectContext {
            &mut self.direct_context
        }

        #[cfg(test)]
        pub(crate) fn commit_retired_on_gpu_for_test(
            &mut self,
            batch: Vec<crate::gpu::external_texture::RetiredExternalTexture>,
        ) -> Result<(), GpuSurfaceError> {
            let tokens: Vec<GpuDropToken> = if batch.is_empty() { Vec::new() } else { vec![Box::new(batch)] };
            let cb = commit_cmd_buf_with_retired(&self.command_queue, None, tokens)?;
            self.push_pending_command_buffer(cb)
        }
    }

    impl Drop for MetalNativeSwapchain {
        fn drop(&mut self) {
            let lost = self.context_lost || self.direct_context.abandoned();
            if !lost {
                let _ = self.direct_context.flush_submit_and_sync_cpu();
            }
            match &mut self.target {
                MetalTarget::WindowLayer {
                    active_surface,
                    active_drawable,
                    layer,
                    #[cfg(target_os = "macos")]
                    ns_view,
                } => {
                    active_surface.take();
                    active_drawable.take();
                    #[cfg(target_os = "macos")]
                    detach_metal_layer(layer, ns_view);
                    #[cfg(target_os = "ios")]
                    detach_metal_layer(layer);
                }
                MetalTarget::Offscreen { surface } => {
                    // Drop offscreen Skia `Surface` strictly BEFORE abandoning `DirectContext`.
                    surface.take();
                }
            }
            self.pending_cmd_bufs.clear();
            self.staged_retired.clear();
            if lost {
                self.direct_context.abandon();
            } else {
                self.direct_context.release_resources_and_abandon();
            }
            crate::gpu::pso::flush_persistent_cache();
        }
    }

    /// Real Apple Metal hardware GPU swapchain & offscreen render-target presenter.
    pub type MetalSwapchain = GaneshPresenter<MetalNativeSwapchain>;

    impl NativeSwapchain for MetalNativeSwapchain {
        const KIND: GpuBackendKind = GpuBackendKind::Metal;
        const WINDOW_READBACK_ERROR: &'static str =
            "window-attached CAMetalLayer presents directly without CPU readback";

        fn is_window_attached(&self) -> bool {
            matches!(self.target, MetalTarget::WindowLayer { .. })
        }

        fn is_context_lost(&mut self) -> bool {
            if !self.context_lost && self.direct_context.abandoned() {
                self.context_lost = true;
            }
            self.context_lost
        }

        fn context_lost_error(&self) -> GpuSurfaceError {
            GpuSurfaceError::context_lost(
                GpuBackendKind::Metal,
                self.loss_reason.unwrap_or(GpuContextLossReason::ContextAbandoned),
                self.loss_code,
                self.loss_detail
                    .as_deref()
                    .unwrap_or("Metal GPU DirectContext lost or abandoned"),
            )
        }

        fn mark_context_lost(&mut self, reason: GpuContextLossReason) {
            self.record_context_loss(reason, 0, format!("Metal context marked lost ({reason})"));
        }

        fn trim_gpu_memory(&mut self, level: MemoryPressureLevel) {
            trim_direct_context_memory(&mut self.direct_context, level);
        }

        fn metal_device(&self) -> Option<crate::gpu::external_texture_metal::MetalDeviceHandle> {
            Some(self._device.clone())
        }

        fn current_gpu_ticket(&self) -> u64 {
            self.pending_cmd_bufs.current_ticket()
        }

        fn completed_gpu_ticket(&self) -> u64 {
            self.pending_cmd_bufs.completed_ticket()
        }

        fn attach_gpu_retirement(&mut self, token: GpuDropToken) -> Option<GpuDropToken> {
            if matches!(self.target, MetalTarget::WindowLayer { .. }) {
                self.staged_retired.push(token);
                None
            } else {
                Some(token)
            }
        }

        fn sync_gpu_before_evict(&mut self) {
            if !self.context_lost && !self.direct_context.abandoned() {
                let _ = self.direct_context.flush_submit_and_sync_cpu();
            }
            self.staged_retired.clear();
        }

        fn mark_offscreen_synced(&mut self) {
            self.pending_cmd_bufs.mark_sync_completed();
        }

        fn offscreen_surface_and_context_mut(
            &mut self,
        ) -> Option<(&mut Surface, &mut DirectContext)> {
            match &mut self.target {
                MetalTarget::Offscreen { surface } => {
                    surface.as_mut().map(|s| (s, &mut self.direct_context))
                }
                MetalTarget::WindowLayer { .. } => None,
            }
        }

        fn resize_native(
            &mut self,
            prev: SwapchainExtent,
            next: SwapchainExtent,
        ) -> Result<bool, GpuSurfaceError> {
            if self.is_context_lost() {
                return Err(self.context_lost_error());
            }
            let dims_changed = next.width != prev.width || next.height != prev.height;
            match &mut self.target {
                MetalTarget::WindowLayer { layer, .. } => {
                    layer.setContentsScale(next.scale_factor as f64);
                    if dims_changed {
                        layer.setDrawableSize(CGSize::new(next.width as f64, next.height as f64));
                    }
                    Ok(dims_changed)
                }
                MetalTarget::Offscreen { surface } => {
                    if dims_changed {
                        let _ = self.direct_context.flush_submit_and_sync_cpu();
                        let created = match create_ganesh_offscreen_surface(
                            &mut self.direct_context,
                            next,
                            "Metal",
                        ) {
                            Ok(s) => s,
                            Err(err) => {
                                if self.direct_context.abandoned() {
                                    self.record_context_loss(
                                        GpuContextLossReason::ContextAbandoned,
                                        0,
                                        err.to_string(),
                                    );
                                    return Err(self.context_lost_error());
                                }
                                return Err(err);
                            }
                        };
                        *surface = Some(created);
                    }
                    Ok(dims_changed)
                }
            }
        }

        fn begin_native_frame(
            &mut self,
            _extent: SwapchainExtent,
            _recreations: &mut u64,
        ) -> Result<(), GpuSurfaceError> {
            if self.is_context_lost() {
                return Err(self.context_lost_error());
            }
            self.poll_pending_command_buffers()?;
            if let MetalTarget::WindowLayer {
                layer,
                active_drawable,
                active_surface,
                ..
            } = &mut self.target
            {
                let acquired = acquire_metal_drawable_surface(layer, &mut self.direct_context);
                match acquired {
                    Ok((drawable, surface)) => {
                        self.consecutive_drawable_misses = 0;
                        *active_drawable = Some(drawable);
                        *active_surface = Some(surface);
                    }
                    Err(GpuSurfaceError::DrawableUnavailable) => {
                        self.consecutive_drawable_misses =
                            self.consecutive_drawable_misses.saturating_add(1);
                        if self.consecutive_drawable_misses >= MAX_CONSECUTIVE_DRAWABLE_MISSES {
                            self.record_context_loss(
                                GpuContextLossReason::SurfaceLost,
                                0,
                                "CAMetalLayer::nextDrawable returned None 5 consecutive frames",
                            );
                            return Err(self.context_lost_error());
                        }
                        return Err(GpuSurfaceError::DrawableUnavailable);
                    }
                    Err(err) => {
                        if self.direct_context.abandoned() {
                            self.record_context_loss(
                                GpuContextLossReason::ContextAbandoned,
                                0,
                                err.to_string(),
                            );
                            return Err(self.context_lost_error());
                        }
                        return Err(err);
                    }
                }
            }
            Ok(())
        }

        fn active_surface_and_context_mut(
            &mut self,
        ) -> Result<(&mut Surface, &mut DirectContext), GpuSurfaceError> {
            if self.is_context_lost() {
                return Err(self.context_lost_error());
            }
            match &mut self.target {
                MetalTarget::WindowLayer { active_surface, .. } => active_surface
                    .as_mut()
                    .map(|s| (s, &mut self.direct_context))
                    .ok_or(GpuSurfaceError::DrawableUnavailable),
                MetalTarget::Offscreen { surface } => surface
                    .as_mut()
                    .map(|s| (s, &mut self.direct_context))
                    .ok_or(GpuSurfaceError::DrawableUnavailable),
            }
        }

        fn submit_native_frame(&mut self) -> Result<(), GpuSurfaceError> {
            if self.is_context_lost() {
                return Err(self.context_lost_error());
            }
            let flush_res = match &mut self.target {
                MetalTarget::WindowLayer { active_surface, .. } => {
                    let res = self.direct_context.flush_and_submit();
                    active_surface.take();
                    res
                }
                MetalTarget::Offscreen { surface } => {
                    let s = surface.as_mut().ok_or(GpuSurfaceError::DrawableUnavailable)?;
                    let res = self.direct_context.flush_and_submit_surface(s, SyncCpu::Yes);
                    if res.is_ok() {
                        self.mark_offscreen_synced();
                    }
                    res
                }
            };
            if let Err(e) = flush_res {
                if self.direct_context.abandoned() {
                    self.record_context_loss(
                        GpuContextLossReason::ContextAbandoned,
                        0,
                        e.to_string(),
                    );
                    return Err(self.context_lost_error());
                }
                return Err(GpuSurfaceError::FlushFailed(e.to_string()));
            }
            Ok(())
        }

        fn present_native_frame(&mut self) -> Result<(), GpuSurfaceError> {
            if self.is_context_lost() {
                return Err(self.context_lost_error());
            }
            if let MetalTarget::WindowLayer {
                active_drawable, ..
            } = &mut self.target
            {
                let drawable = active_drawable.take().ok_or(GpuSurfaceError::DrawableUnavailable)?;
                let retired = std::mem::take(&mut self.staged_retired);
                let committed = commit_cmd_buf_with_retired(&self.command_queue, Some(&drawable), retired)?;
                self.push_pending_command_buffer(committed)?;
                self.poll_pending_command_buffers()?;
                if self.deferred_pso_stage < crate::gpu::pso::DEFERRED_PSO_STAGE_COUNT {
                    crate::gpu::pso::maybe_warmup_deferred_ui_pipeline_stage(
                        &mut self.direct_context,
                        self.deferred_pso_stage,
                    );
                    self.deferred_pso_stage += 1;
                }
            }
            Ok(())
        }

        fn abort_native_frame(&mut self) {
            if let MetalTarget::WindowLayer {
                active_drawable,
                active_surface,
                ..
            } = &mut self.target
            {
                active_surface.take();
                active_drawable.take();
            }
        }
    }

    impl MetalSwapchain {
        fn build_offscreen(
            config: GpuSurfaceConfig,
            ctx: Result<super::setup::MetalContextInit, GpuSurfaceError>,
        ) -> Result<Self, GpuSurfaceError> {
            let mtl_cfg = MetalSwapchainConfig::from_surface_config(config)?;
            let (device, command_queue, mut direct_context) = ctx?;
            let surface = create_ganesh_offscreen_surface(&mut direct_context, mtl_cfg.extent, "Metal")?;
            let sw = MetalNativeSwapchain::new_inner(MetalTarget::Offscreen { surface: Some(surface) }, direct_context, command_queue, device);
            Ok(Self::new(sw, mtl_cfg.extent))
        }

        /// Creates an offscreen hardware Metal GPU context and GPU-backed Skia render target.
        pub fn new_offscreen(config: GpuSurfaceConfig) -> Result<Self, GpuSurfaceError> {
            Self::build_offscreen(config, create_metal_context_for_offscreen())
        }

        #[cfg(test)]
        pub(crate) fn new_offscreen_with_warmup(config: GpuSurfaceConfig, warmup: bool) -> Result<Self, GpuSurfaceError> {
            Self::build_offscreen(config, create_metal_context_with_warmup(warmup))
        }

        #[cfg(test)]
        pub(crate) fn new_offscreen_with_options(config: GpuSurfaceConfig, opts: skia_safe::gpu::ContextOptions) -> Result<Self, GpuSurfaceError> {
            Self::build_offscreen(config, create_metal_context_with_options(opts))
        }

        /// Attaches a `CAMetalLayer` swapchain directly to a `raw-window-handle` window (`NSView`
        /// on macOS, `UIView` on iOS) with HiDPI backing scale factor and VSync configuration.
        pub fn from_window<W: HasWindowHandle>(window: &W, config: GpuSurfaceConfig) -> Result<Self, GpuSurfaceError> {
            let mtl_cfg = MetalSwapchainConfig::from_surface_config(config)?;
            let handle = window.window_handle().map_err(|e| GpuSurfaceError::WindowHandleError(e.to_string()))?;
            let (device, command_queue, direct_context) = create_metal_context_for_window()?;
            #[cfg(target_os = "macos")]
            let (layer, ns_view) = create_and_attach_metal_layer(&device, handle.as_raw(), mtl_cfg)?;
            #[cfg(target_os = "ios")]
            let layer = create_and_attach_metal_layer(&device, handle.as_raw(), mtl_cfg)?;
            Ok(Self::new(
                MetalNativeSwapchain::new_inner(
                    MetalTarget::WindowLayer {
                        layer,
                        active_drawable: None,
                        active_surface: None,
                        #[cfg(target_os = "macos")]
                        ns_view,
                    },
                    direct_context,
                    command_queue,
                    device,
                ),
                mtl_cfg.extent,
            ))
        }

        /// Renders a [`DisplayList`] directly into a host-managed `MTKView*` using
        /// `skia_safe::gpu::surfaces::wrap_mtk_view`.
        ///
        /// # Safety
        /// `mtk_view` must be a valid, live `MTKView*` pointer on the main thread whose
        /// `currentDrawable` is ready for rendering.
        pub unsafe fn render_to_mtk_view(
            &mut self, mtk_view: mtl::Handle, display_list: &DisplayList,
            scale_factor: f32, clear_color: ColorRgba, hud_banner: Option<&str>,
        ) -> Result<(), GpuSurfaceError> {
            // SAFETY: Caller upholds `render_to_mtk_view`'s contract (`mtk_view` is a live main-thread `MTKView*`).
            unsafe {
                self.render_to_mtk_view_with_overlays(
                    mtk_view, display_list, scale_factor, clear_color,
                    crate::FramePaintLayers::hud(hud_banner),
                )
            }
        }

        /// Renders a [`DisplayList`] with optional post-scene debug overlays directly into `MTKView*`.
        ///
        /// # Safety
        /// `mtk_view` must be a valid, live `MTKView*` pointer on the main thread.
        pub unsafe fn render_to_mtk_view_with_overlays(
            &mut self, mtk_view: mtl::Handle, display_list: &DisplayList,
            scale_factor: f32, clear_color: ColorRgba, overlays: crate::FramePaintLayers<'_>,
        ) -> Result<(), GpuSurfaceError> {
            if self.inner.is_context_lost() {
                return Err(self.inner.context_lost_error());
            }
            // SAFETY: Caller guarantees `mtk_view` is a live main-thread `MTKView*`.
            let abandoned = unsafe {
                render_mtk_view_with_overlays(
                    &mut self.inner.direct_context, &mut self.renderer,
                    mtk_view, display_list, scale_factor, clear_color, overlays,
                )
            }?;
            if abandoned {
                self.evict_and_abandon_for_loss(GpuContextLossReason::ContextAbandoned);
                return Err(self.inner.context_lost_error());
            }
            Ok(())
        }
    }
}

#[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
pub use imp::{MetalNativeSwapchain, MetalSwapchain};
