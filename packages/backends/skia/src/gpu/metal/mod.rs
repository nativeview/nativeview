//! Apple Metal hardware GPU swapchain and offscreen render target (`--features skia-metal`).
//!
//! Uses `MTLCreateSystemDefaultDevice` + `MTLCommandQueue` + `CAMetalLayer` +
//! `skia_safe::gpu::direct_contexts::make_metal` + `backend_render_targets::make_mtl` (with
//! `wrap_mtk_view` helper for native `MTKView` embedding), non-blocking 3-slot command-buffer
//! error observation, and safe `CAMetalLayer` detachment on context loss or teardown.

#[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
mod setup;

use super::{GpuContextLossReason, GpuSurfaceConfig, SwapchainExtent};

/// Apple `MTLCommandBufferError` integer codes mapped to structured context-loss reasons.
pub const MTL_CMD_BUF_ERR_TIMEOUT: isize = 2;
pub const MTL_CMD_BUF_ERR_OUT_OF_MEMORY: isize = 8;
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
    pub extent: SwapchainExtent,
    pub vsync: bool,
    pub maximum_drawable_count: u32,
    pub presents_with_transaction: bool,
}

impl MetalSwapchainConfig {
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
    use nve_abi::ColorRgba;
    use objc2::{
        rc::{autoreleasepool, Retained},
        runtime::ProtocolObject,
    };
    use objc2_core_foundation::CGSize;
    use objc2_metal::{
        MTLCommandBuffer, MTLCommandBufferError, MTLCommandBufferStatus, MTLCommandQueue,
        MTLDevice, MTLDrawable,
    };
    use objc2_quartz_core::{CAMetalDrawable, CAMetalLayer};
    use raw_window_handle::HasWindowHandle;
    use skia_safe::{
        gpu::{backend_render_targets, mtl, surfaces, DirectContext, SurfaceOrigin, SyncCpu},
        ColorType, Surface,
    };

    #[cfg(target_os = "macos")]
    use objc2_app_kit::NSView;

    use super::setup::{
        create_and_attach_metal_layer, create_metal_context, render_mtk_view_with_overlays,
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
            ns_view: Option<std::ptr::NonNull<NSView>>,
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
        pending_cmd_bufs: [Option<Retained<ProtocolObject<dyn MTLCommandBuffer>>>; 3],
        direct_context: DirectContext,
        command_queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
        _device: Retained<ProtocolObject<dyn MTLDevice>>,
        consecutive_drawable_misses: u8,
        context_lost: bool,
        loss_reason: Option<GpuContextLossReason>,
        loss_code: i32,
        loss_detail: Option<String>,
    }

    impl MetalNativeSwapchain {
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
            self.pending_cmd_bufs = [None, None, None];
            self.direct_context.abandon();
        }

        fn poll_pending_command_buffers(&mut self) -> Result<(), GpuSurfaceError> {
            for slot in &mut self.pending_cmd_bufs {
                let Some(cb) = slot.as_ref() else { continue };
                match cb.status() {
                    MTLCommandBufferStatus::Completed => *slot = None,
                    MTLCommandBufferStatus::Error => {
                        let code = cb.error().map_or(0isize, |err| {
                            // SAFETY: `MTLCommandBuffer::error` returns a live `NSError` whose
                            // `code` selector returns `NSInteger` (`isize`).
                            unsafe { objc2::msg_send![&*err, code] }
                        });
                        let reason = classify_metal_cmd_error_code(code);
                        *slot = None;
                        self.record_context_loss(
                            reason,
                            code as i32,
                            format!("MTLCommandBuffer failed with error code {code}"),
                        );
                        return Err(self.context_lost_error());
                    }
                    _ => {}
                }
            }
            Ok(())
        }

        fn push_pending_command_buffer(
            &mut self,
            cmd_buf: Retained<ProtocolObject<dyn MTLCommandBuffer>>,
        ) {
            for slot in &mut self.pending_cmd_bufs {
                if slot.is_none() {
                    *slot = Some(cmd_buf);
                    return;
                }
            }
            self.pending_cmd_bufs[0] = self.pending_cmd_bufs[1].take();
            self.pending_cmd_bufs[1] = self.pending_cmd_bufs[2].take();
            self.pending_cmd_bufs[2] = Some(cmd_buf);
        }

        #[cfg(test)]
        pub(crate) fn direct_context_mut(&mut self) -> &mut DirectContext {
            &mut self.direct_context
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
                    layer.setDevice(None);
                    #[cfg(target_os = "macos")]
                    if let Some(view_ptr) = ns_view.take() {
                        // SAFETY: `[INV:gpu-context-loss-drop-order]` guarantees `presenter` drops
                        // strictly before `window`, so `ns_view` is live on the main thread.
                        let view = unsafe { view_ptr.as_ref() };
                        let our_layer = Retained::as_ptr(layer).cast::<std::ffi::c_void>();
                        if view.layer().is_some_and(|cur| {
                            Retained::as_ptr(&cur).cast::<std::ffi::c_void>() == our_layer
                        }) {
                            view.setLayer(None);
                            view.setWantsLayer(false);
                        }
                    }
                    #[cfg(target_os = "ios")]
                    layer.removeFromSuperlayer();
                }
                MetalTarget::Offscreen { surface } => {
                    // Drop offscreen Skia `Surface` strictly BEFORE abandoning `DirectContext`.
                    surface.take();
                }
            }
            self.pending_cmd_bufs = [None, None, None];
            if lost {
                self.direct_context.abandon();
            } else {
                self.direct_context.release_resources_and_abandon();
            }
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
                let acquired = autoreleasepool(|_| {
                    let Some(drawable) = layer.nextDrawable() else {
                        return Err(GpuSurfaceError::DrawableUnavailable);
                    };
                    let drawable_size = layer.drawableSize();
                    let w = (drawable_size.width.round() as i32).max(1);
                    let h = (drawable_size.height.round() as i32).max(1);
                    let texture = drawable.texture();
                    // SAFETY: `drawable` retains `texture` for the lifetime of the wrapped surface.
                    let texture_info = unsafe {
                        mtl::TextureInfo::new(Retained::as_ptr(&texture) as mtl::Handle)
                    };
                    let backend_rt = backend_render_targets::make_mtl((w, h), &texture_info);
                    let surface = surfaces::wrap_backend_render_target(
                        &mut self.direct_context,
                        &backend_rt,
                        SurfaceOrigin::TopLeft,
                        ColorType::BGRA8888,
                        None,
                        None,
                    )
                    .ok_or_else(|| {
                        GpuSurfaceError::SurfaceCreationFailed(
                            "wrap_backend_render_target returned None for CAMetalDrawable"
                                .to_string(),
                        )
                    })?;
                    Ok::<_, GpuSurfaceError>((drawable, surface))
                });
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
                    self.direct_context.flush_and_submit_surface(s, SyncCpu::Yes)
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
                let drawable = active_drawable
                    .take()
                    .ok_or(GpuSurfaceError::DrawableUnavailable)?;
                let committed = autoreleasepool(|_| {
                    let cmd_buf = self.command_queue.commandBuffer().ok_or_else(|| {
                        GpuSurfaceError::PresentFailed(
                            "MTLCommandQueue::commandBuffer returned None".to_string(),
                        )
                    })?;
                    let mtl_drawable: Retained<ProtocolObject<dyn MTLDrawable>> =
                        (&drawable).into();
                    cmd_buf.presentDrawable(&mtl_drawable);
                    cmd_buf.commit();
                    Ok::<_, GpuSurfaceError>(cmd_buf)
                })?;
                self.push_pending_command_buffer(committed);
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
        /// Creates an offscreen hardware Metal GPU context and GPU-backed Skia render target.
        pub fn new_offscreen(config: GpuSurfaceConfig) -> Result<Self, GpuSurfaceError> {
            let mtl_cfg = MetalSwapchainConfig::from_surface_config(config)?;
            let (device, command_queue, mut direct_context) = create_metal_context()?;
            let surface =
                create_ganesh_offscreen_surface(&mut direct_context, mtl_cfg.extent, "Metal")?;
            Ok(Self::new(
                MetalNativeSwapchain {
                    target: MetalTarget::Offscreen {
                        surface: Some(surface),
                    },
                    pending_cmd_bufs: [None, None, None],
                    direct_context,
                    command_queue,
                    _device: device,
                    consecutive_drawable_misses: 0,
                    context_lost: false,
                    loss_reason: None,
                    loss_code: 0,
                    loss_detail: None,
                },
                mtl_cfg.extent,
            ))
        }

        /// Attaches a `CAMetalLayer` swapchain directly to a `raw-window-handle` window (`NSView`
        /// on macOS, `UIView` on iOS) with HiDPI backing scale factor and VSync configuration.
        pub fn from_window<W: HasWindowHandle>(
            window: &W,
            config: GpuSurfaceConfig,
        ) -> Result<Self, GpuSurfaceError> {
            let mtl_cfg = MetalSwapchainConfig::from_surface_config(config)?;
            let handle = window
                .window_handle()
                .map_err(|e| GpuSurfaceError::WindowHandleError(e.to_string()))?;
            let (device, command_queue, direct_context) = create_metal_context()?;
            #[cfg(target_os = "macos")]
            let (layer, ns_view) =
                create_and_attach_metal_layer(&device, handle.as_raw(), mtl_cfg)?;
            #[cfg(target_os = "ios")]
            let layer = create_and_attach_metal_layer(&device, handle.as_raw(), mtl_cfg)?;
            Ok(Self::new(
                MetalNativeSwapchain {
                    target: MetalTarget::WindowLayer {
                        layer,
                        active_drawable: None,
                        active_surface: None,
                        #[cfg(target_os = "macos")]
                        ns_view,
                    },
                    pending_cmd_bufs: [None, None, None],
                    direct_context,
                    command_queue,
                    _device: device,
                    consecutive_drawable_misses: 0,
                    context_lost: false,
                    loss_reason: None,
                    loss_code: 0,
                    loss_detail: None,
                },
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
            &mut self,
            mtk_view: mtl::Handle,
            display_list: &DisplayList,
            scale_factor: f32,
            clear_color: ColorRgba,
            hud_banner: Option<&str>,
        ) -> Result<(), GpuSurfaceError> {
            // SAFETY: Caller upholds `render_to_mtk_view`'s contract (`mtk_view` is a live main-thread `MTKView*`).
            unsafe {
                self.render_to_mtk_view_with_overlays(
                    mtk_view,
                    display_list,
                    scale_factor,
                    clear_color,
                    crate::inspector::FrameDebugOverlays::hud(hud_banner),
                )
            }
        }

        /// Renders a [`DisplayList`] with optional post-scene debug overlays directly into `MTKView*`.
        ///
        /// # Safety
        /// `mtk_view` must be a valid, live `MTKView*` pointer on the main thread.
        pub unsafe fn render_to_mtk_view_with_overlays(
            &mut self,
            mtk_view: mtl::Handle,
            display_list: &DisplayList,
            scale_factor: f32,
            clear_color: ColorRgba,
            overlays: crate::inspector::FrameDebugOverlays<'_>,
        ) -> Result<(), GpuSurfaceError> {
            if self.inner.is_context_lost() {
                return Err(self.inner.context_lost_error());
            }
            // SAFETY: Caller guarantees `mtk_view` is a live main-thread `MTKView*`.
            let abandoned = unsafe {
                render_mtk_view_with_overlays(
                    &mut self.inner.direct_context,
                    &mut self.renderer,
                    mtk_view,
                    display_list,
                    scale_factor,
                    clear_color,
                    overlays,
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
