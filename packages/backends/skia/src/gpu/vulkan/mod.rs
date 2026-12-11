//! Cross-platform Vulkan hardware GPU swapchain and offscreen render target
//! (`--features skia-vulkan`).
//!
//! Uses `ash` directly (zero `vulkano` bloat) + `skia_safe::gpu::vk::BackendContext` +
//! `direct_contexts::make_vulkan` + `backend_render_targets::make_vk` + explicit
//! `VkSemaphore` acquire/signal synchronization (`BackendSemaphore` +
//! `FlushInfo::set_signal_semaphores` + `MutableTextureState` layout transition to
//! `PRESENT_SRC_KHR`).

pub mod errors;
#[cfg(feature = "skia-vulkan")]
mod guards;
#[cfg(feature = "skia-vulkan")]
mod init;
#[cfg(any(feature = "skia-vulkan", test))]
pub(crate) mod pipeline_cache;
#[cfg(feature = "skia-vulkan")]
mod setup;

pub use errors::{
    classify_vk_raw_error, VK_ERROR_DEVICE_LOST_RAW, VK_ERROR_OUT_OF_DEVICE_MEMORY_RAW,
    VK_ERROR_SURFACE_LOST_KHR_RAW,
};
use super::{GpuSurfaceConfig, GpuSurfaceError, SwapchainExtent};

/// Configuration for Vulkan swapchain creation and synchronization.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VulkanSwapchainConfig {
    /// Physical pixel extent and HiDPI backing scale factor.
    pub extent: SwapchainExtent,
    /// Whether presentation prefers FIFO/mailbox VSync over immediate mode.
    pub vsync: bool,
    /// Minimum requested `VkSwapchainKHR` image count (clamped to `2..=4`).
    pub min_image_count: u32,
    /// Number of concurrent GPU frames-in-flight semaphore/fence slots.
    pub frames_in_flight: usize,
}

impl VulkanSwapchainConfig {
    /// Derives a validated [`VulkanSwapchainConfig`] from a generic [`GpuSurfaceConfig`].
    pub fn from_surface_config(config: GpuSurfaceConfig) -> Result<Self, GpuSurfaceError> {
        let extent = config.extent()?;
        let min_image_count = config.swapchain_image_count.clamp(2, 4);
        Ok(Self {
            extent,
            vsync: config.vsync,
            min_image_count,
            frames_in_flight: min_image_count as usize,
        })
    }
}

#[cfg(feature = "skia-vulkan")]
mod imp {
    use ash::vk as ash_vk;
    use ash::vk::Handle as AshHandle;
    use skia_safe::{
        gpu::{
            backend_semaphores, vk, DirectContext, FlushInfo, SemaphoresSubmitted, SubmitInfo,
            SyncCpu,
        },
        ConditionallySend, Surface,
    };

    use super::errors::{classify_vk_present_err, classify_vk_surface_err, vk_context_lost_error};
    use super::guards::{
        SwapchainGuard, VulkanDeviceOwner, VulkanRetirementPool, VulkanWindowState,
    };
    use super::pipeline_cache::VulkanPipelineCache;
    use super::setup::{
        create_sync_objects, create_vk_swapchain, destroy_sync_objects, wrap_vk_swapchain_surface,
        VkSwapchainParams,
    };
    use crate::gpu::async_retirement::GpuDropToken;
    use crate::gpu::external_texture_vulkan::{VulkanExternalCaps, VulkanExternalContext};
    use crate::gpu::ganesh::{
        create_ganesh_offscreen_surface, GaneshPresenter, NativeSwapchain,
    };
    use crate::gpu::memory_pressure::trim_direct_context_memory;
    use crate::gpu::{
        GpuBackendKind, GpuContextLossReason, GpuSurfaceError, MemoryPressureLevel,
        SwapchainExtent,
    };

    /// Platform-specific Vulkan swapchain resources managed by [`GaneshPresenter`].
    pub struct VulkanNativeSwapchain {
        // Strict Rust field drop order [INV:gpu-context-loss-drop-order] (top to bottom):
        //   1. `surface` (Skia `Surface`)
        //   2. `staged_retired` + `retirement` (push-based async GPU retirement worker)
        //   3. `direct_context` (Skia `GrDirectContext`)
        //   4. `window` (`sync_frames` -> `VkSwapchainKHR` -> `VkSurfaceKHR`)
        //   5. `owner` (`VkDevice` -> `VkInstance` -> `ash::Entry`)
        surface: Option<Surface>,
        staged_retired: Vec<GpuDropToken>,
        retirement: VulkanRetirementPool,
        pipeline_cache: Option<VulkanPipelineCache>,
        direct_context: DirectContext,
        window: Option<Box<VulkanWindowState>>,
        queue: ash_vk::Queue,
        queue_family_index: u32,
        physical_device: ash_vk::PhysicalDevice,
        external_caps: VulkanExternalCaps,
        next_gpu_ticket: u64,
        completed_gpu_ticket: u64,
        owner: VulkanDeviceOwner,
        context_lost: bool,
        loss_reason: Option<GpuContextLossReason>,
        loss_code: i32,
        loss_detail: Option<String>,
    }

    /// Real Vulkan hardware GPU swapchain & offscreen render-target presenter.
    pub type VulkanSwapchain = GaneshPresenter<VulkanNativeSwapchain>;

    impl VulkanNativeSwapchain {
        #[allow(clippy::too_many_arguments)]
        pub(super) fn new_raw(
            surface: Option<Surface>, direct_context: DirectContext,
            pipeline_cache: Option<VulkanPipelineCache>,
            window: Option<Box<VulkanWindowState>>, queue: ash_vk::Queue,
            queue_family_index: u32, physical_device: ash_vk::PhysicalDevice,
            external_caps: VulkanExternalCaps, owner: VulkanDeviceOwner,
        ) -> Self {
            Self {
                surface, staged_retired: Vec::new(), retirement: VulkanRetirementPool::new(),
                pipeline_cache, direct_context, window, queue, queue_family_index, physical_device,
                external_caps, next_gpu_ticket: 1, completed_gpu_ticket: 0, owner,
                context_lost: false, loss_reason: None, loss_code: 0, loss_detail: None,
            }
        }

        fn refresh_completed_ticket(&mut self) {
            let min_pending = self
                .window
                .as_ref()
                .and_then(|win| win.sync_frames.iter().filter(|s| s.in_flight_pending).map(|s| s.ticket).min());
            let done = min_pending.map_or(self.next_gpu_ticket.saturating_sub(1), |t| t.saturating_sub(1));
            self.completed_gpu_ticket = self.completed_gpu_ticket.max(done);
        }

        fn poll_completed_fences(&mut self) {
            if let Some(win) = self.window.as_mut() {
                for sync in &mut win.sync_frames {
                    if sync.in_flight_pending
                        // SAFETY: `sync.in_flight` is a live fence owned by `self.owner.device`.
                        && unsafe { self.owner.device.get_fence_status(sync.in_flight) }.unwrap_or(false)
                    {
                        sync.in_flight_pending = false;
                    }
                }
            }
            self.refresh_completed_ticket();
        }

        fn record_context_loss(
            &mut self, reason: GpuContextLossReason, code: i32, detail: impl Into<String>,
        ) {
            self.context_lost = true;
            if let Some(win) = self.window.as_mut() {
                win.context_lost = true;
                win.active_image_index = None;
                win.swapchain_dirty = true;
            }
            self.owner.context_lost = true;
            if self.loss_reason.is_none() {
                self.loss_reason = Some(reason);
                self.loss_code = code;
                self.loss_detail = Some(detail.into());
            }
            self.surface.take();
            self.staged_retired.clear();
            self.retirement.mark_device_lost();
            self.direct_context.abandon();
        }

        fn classify_and_record_err(&mut self, err: GpuSurfaceError) -> GpuSurfaceError {
            if let GpuSurfaceError::ContextLost { reason, code, ref detail, .. } = err {
                self.record_context_loss(reason, code, detail.clone());
                return err;
            }
            if self.direct_context.abandoned() || self.direct_context.is_device_lost() {
                self.record_context_loss(GpuContextLossReason::ContextAbandoned, 0, err.to_string());
                return self.context_lost_error();
            }
            err
        }

        fn handle_present_or_retire_err(
            &mut self,
            err: GpuSurfaceError,
            extra_batch: Vec<GpuDropToken>,
        ) -> GpuSurfaceError {
            if err.is_context_lost() {
                drop(extra_batch);
                return self.classify_and_record_err(err);
            }
            // SAFETY: `self.owner.device` is live; wait idle strictly BEFORE dropping retired handles.
            if unsafe { self.owner.device.device_wait_idle() }.is_ok() {
                drop(extra_batch);
                self.staged_retired.clear();
                self.retirement.wait_drained();
            } else {
                self.retirement.mark_device_lost();
                drop(extra_batch);
                self.staged_retired.clear();
            }
            err
        }

        fn recreate_window_swapchain(&mut self, next: SwapchainExtent) -> Result<(), GpuSurfaceError> {
            if self.is_context_lost() { return Err(self.context_lost_error()); }
            let Some(win) = self.window.as_mut() else { return Ok(()); };
            let frame_count = win.sync_frames.len().max(win.min_image_count as usize);
            let _ = self.direct_context.flush_submit_and_sync_cpu();
            // SAFETY: `self.owner.device` is live; waiting for idle drains GPU work before replacing swapchain & sync objects.
            if let Err(e) = unsafe { self.owner.device.device_wait_idle() } {
                let err = classify_vk_present_err(e, "vkDeviceWaitIdle");
                return Err(self.classify_and_record_err(err));
            }
            self.surface.take();
            win.active_image_index = None;
            win.swapchain_dirty = true;
            // Destroy and recreate binary semaphores & fences across swapchain recreation so no
            // signaled/unconsumed semaphore from an aborted or failed frame leaks (VUID 01286).
            destroy_sync_objects(&self.owner.device, &mut win.sync_frames);
            win.sync_frames.clear();
            win.current_sync = 0;
            self.staged_retired.clear();
            self.retirement.wait_drained();
            self.completed_gpu_ticket = self.completed_gpu_ticket.max(self.next_gpu_ticket.saturating_sub(1));

            let old = win.swapchain_khr.take();
            let created_res = create_vk_swapchain(&VkSwapchainParams {
                surface_loader: &win.surface_loader, swapchain_loader: &win.swapchain_loader,
                physical_device: self.physical_device, surface: win.surface_khr, extent: next,
                vsync: win.vsync, requested_images: win.min_image_count,
                old_swapchain: old.unwrap_or_else(ash_vk::SwapchainKHR::null),
            });
            // Destroy `old` immediately whether creation succeeded or failed (VUID 01933).
            if let Some(old_sc) = old {
                // SAFETY: Device is idle and all Skia surfaces referencing `old_sc` were dropped above.
                unsafe { win.swapchain_loader.destroy_swapchain(old_sc, None); }
            }
            let created = match created_res {
                Ok(c) => c,
                Err(err) => return Err(self.classify_and_record_err(err)),
            };
            let swapchain_guard = SwapchainGuard::new(&win.swapchain_loader, created.swapchain);
            let new_sync = match create_sync_objects(&self.owner.device, frame_count) {
                Ok(s) => s,
                Err(err) => {
                    drop(swapchain_guard);
                    return Err(self.classify_and_record_err(err));
                }
            };
            win.swapchain_khr = Some(swapchain_guard.disarm());
            win.images = created.images;
            win.vk_extent = created.extent;
            win.format = created.format;
            win.color_type = created.color_type;
            win.sync_frames = new_sync;
            win.current_sync = 0;
            win.swapchain_dirty = false;
            Ok(())
        }
    }

    impl Drop for VulkanNativeSwapchain {
        fn drop(&mut self) {
            let lost = self.context_lost
                || self.direct_context.abandoned()
                || self.direct_context.is_device_lost();
            if lost {
                self.context_lost = true;
                if let Some(win) = self.window.as_mut() {
                    win.context_lost = true;
                }
                self.owner.context_lost = true;
            } else {
                let _ = self.direct_context.flush_submit_and_sync_cpu();
                // SAFETY: `self.owner.device` is still live because field drops run AFTER `Drop::drop`.
                unsafe {
                    let _ = self.owner.device.device_wait_idle();
                }
            }
            // Stop & join async retirement worker and drop all retired handles/leases BEFORE
            // abandoning DirectContext and BEFORE `owner` destroys `VkDevice`.
            if lost {
                self.retirement.mark_device_lost();
            }
            self.surface.take();
            self.staged_retired.clear();
            self.retirement.shutdown(&self.owner.device);
            if let Some(mut cache) = self.pipeline_cache.take() {
                cache.flush_and_destroy(&self.owner.device, &mut self.direct_context, lost);
            }
            if lost {
                self.direct_context.abandon();
            } else {
                self.direct_context.release_resources_and_abandon();
            }
            // If an external Skia handle still retains a reference to `GrDirectContext`, leak the
            // device owner to prevent use-after-free (`VulkanDeviceOwner::drop` warns once).
            if !self.direct_context.can_send() {
                self.owner.skip_destroy = true;
            }
        }
    }

    #[cfg(test)]
    impl VulkanNativeSwapchain {
        pub(crate) fn direct_context_mut(&mut self) -> &mut DirectContext {
            &mut self.direct_context
        }

        pub(crate) fn leaked_owner_flag_for_test(&self) -> std::sync::Arc<std::sync::atomic::AtomicBool> {
            std::sync::Arc::clone(&self.owner.leaked_flag)
        }
    }

    impl NativeSwapchain for VulkanNativeSwapchain {
        const KIND: GpuBackendKind = GpuBackendKind::Vulkan;
        const WINDOW_READBACK_ERROR: &'static str =
            "window-attached Vulkan swapchain presents directly without CPU readback";

        fn is_window_attached(&self) -> bool {
            self.window.is_some()
        }

        fn offscreen_surface_and_context_mut(
            &mut self,
        ) -> Option<(&mut Surface, &mut DirectContext)> {
            if self.window.is_some() {
                return None;
            }
            self.surface
                .as_mut()
                .map(|surface| (surface, &mut self.direct_context))
        }

        fn is_context_lost(&mut self) -> bool {
            if !self.context_lost {
                if self.retirement.is_device_lost() {
                    self.record_context_loss(
                        GpuContextLossReason::DeviceLost,
                        ash_vk::Result::ERROR_DEVICE_LOST.as_raw(),
                        "Vulkan async retirement worker observed device loss",
                    );
                } else if self.direct_context.abandoned() || self.direct_context.is_device_lost() {
                    self.context_lost = true;
                    if let Some(win) = self.window.as_mut() {
                        win.context_lost = true;
                    }
                    self.owner.context_lost = true;
                }
            }
            self.context_lost
        }

        fn context_lost_error(&self) -> GpuSurfaceError {
            vk_context_lost_error(
                self.loss_reason.unwrap_or(GpuContextLossReason::ContextAbandoned),
                self.loss_code,
                self.loss_detail
                    .as_deref()
                    .unwrap_or("Vulkan GPU DirectContext lost or abandoned"),
            )
        }

        fn mark_context_lost(&mut self, reason: GpuContextLossReason) {
            self.record_context_loss(reason, 0, format!("Vulkan context marked lost ({reason})"));
        }

        fn trim_gpu_memory(&mut self, level: MemoryPressureLevel) {
            trim_direct_context_memory(&mut self.direct_context, level);
        }

        fn vulkan_external_context(&self) -> Option<VulkanExternalContext> {
            Some(VulkanExternalContext::new(
                std::sync::Arc::new(self.owner.instance.clone()),
                self.physical_device,
                std::sync::Arc::new(self.owner.device.clone()),
                self.external_caps,
            ))
        }

        fn current_gpu_ticket(&self) -> u64 { self.next_gpu_ticket }
        fn completed_gpu_ticket(&self) -> u64 {
            self.completed_gpu_ticket.max(self.retirement.completed_ticket())
        }

        fn attach_gpu_retirement(&mut self, token: GpuDropToken) -> Option<GpuDropToken> {
            if self.window.is_some() { self.staged_retired.push(token); None } else { Some(token) }
        }

        fn sync_gpu_before_evict(&mut self) {
            if !self.context_lost
                && !self.direct_context.abandoned()
                && !self.direct_context.is_device_lost()
                && !self.retirement.is_device_lost()
            {
                let flush_ok = self.direct_context.flush_submit_and_sync_cpu().is_ok();
                // SAFETY: `self.owner.device` is live and healthy; sync BEFORE dropping retired handles.
                let idle_ok = unsafe { self.owner.device.device_wait_idle() }.is_ok();
                if flush_ok && idle_ok {
                    self.staged_retired.clear();
                    self.retirement.wait_drained();
                } else {
                    self.retirement.mark_device_lost();
                    self.staged_retired.clear();
                }
            } else {
                self.retirement.mark_device_lost();
                self.staged_retired.clear();
            }
        }

        fn mark_offscreen_synced(&mut self) {
            self.completed_gpu_ticket = self.next_gpu_ticket;
            self.next_gpu_ticket = self.next_gpu_ticket.saturating_add(1);
        }

        fn resize_native(&mut self, prev: SwapchainExtent, next: SwapchainExtent) -> Result<bool, GpuSurfaceError> {
            if self.is_context_lost() { return Err(self.context_lost_error()); }
            if next.width == prev.width && next.height == prev.height { return Ok(false); }
            if self.window.is_some() {
                // Propagate fatal context loss; swallow transient 0x0/minimization errors (`swapchain_dirty` stays true).
                return match self.recreate_window_swapchain(next) {
                    Ok(()) => Ok(true),
                    Err(err) if err.is_context_lost() => Err(err),
                    Err(_) => Ok(false),
                };
            }
            let _ = self.direct_context.flush_submit_and_sync_cpu();
            let created = create_ganesh_offscreen_surface(&mut self.direct_context, next, "Vulkan")
                .map_err(|err| self.classify_and_record_err(err))?;
            self.surface = Some(created);
            Ok(true)
        }

        fn begin_native_frame(&mut self, extent: SwapchainExtent, recreations: &mut u64) -> Result<(), GpuSurfaceError> {
            if self.is_context_lost() { return Err(self.context_lost_error()); }
            self.poll_completed_fences();
            if self.window.as_ref().is_some_and(|w| w.swapchain_dirty || w.swapchain_khr.is_none() || w.sync_frames.is_empty()) {
                self.recreate_window_swapchain(extent)?;
                *recreations += 1;
            }
            if let Some(win) = self.window.as_mut() {
                let swapchain_khr = win.swapchain_khr.ok_or(GpuSurfaceError::DrawableUnavailable)?;
                let sync = &mut win.sync_frames[win.current_sync];
                if sync.in_flight_pending {
                    // SAFETY: `sync.in_flight` is a live fence owned by `self.owner.device`.
                    if let Err(e) = unsafe { self.owner.device.wait_for_fences(&[sync.in_flight], true, u64::MAX) } {
                        return Err(self.classify_and_record_err(classify_vk_present_err(e, "vkWaitForFences")));
                    }
                    sync.in_flight_pending = false;
                }
                // SAFETY: `swapchain_khr` and `sync.image_available` are live handles on `self.owner.device`.
                let (image_index, suboptimal) = match unsafe {
                    win.swapchain_loader.acquire_next_image(swapchain_khr, u64::MAX, sync.image_available, ash_vk::Fence::null())
                } {
                    Ok(pair) => pair,
                    Err(e) => {
                        win.swapchain_dirty = true;
                        return Err(self.classify_and_record_err(classify_vk_surface_err(e, "vkAcquireNextImageKHR")));
                    }
                };
                // On `SUBOPTIMAL_KHR`, `sync.image_available` is already signaled: keep presenting and rebuild next frame.
                if suboptimal { win.swapchain_dirty = true; }
                let Some(&image) = win.images.get(image_index as usize) else {
                    win.swapchain_dirty = true;
                    return Err(GpuSurfaceError::DrawableUnavailable);
                };
                let Some(surface) = wrap_vk_swapchain_surface(
                    &mut self.direct_context, image, win.vk_extent, win.format, win.color_type,
                    self.queue_family_index, sync.image_available,
                ) else {
                    win.swapchain_dirty = true;
                    let err = GpuSurfaceError::SurfaceCreationFailed("wrap_backend_render_target returned None for VkImage".to_string());
                    return Err(self.classify_and_record_err(err));
                };
                win.active_image_index = Some(image_index);
                self.surface = Some(surface);
                self.refresh_completed_ticket();
            }
            Ok(())
        }

        fn active_surface_and_context_mut(
            &mut self,
        ) -> Result<(&mut Surface, &mut DirectContext), GpuSurfaceError> {
            if self.is_context_lost() {
                return Err(self.context_lost_error());
            }
            let s = self.surface.as_mut().ok_or(GpuSurfaceError::DrawableUnavailable)?;
            Ok((s, &mut self.direct_context))
        }

        fn submit_native_frame(&mut self) -> Result<(), GpuSurfaceError> {
            if self.is_context_lost() {
                return Err(self.context_lost_error());
            }
            if let Some(win) = self.window.as_mut() {
                let sync = &win.sync_frames[win.current_sync];
                // SAFETY: `sync.render_finished` is a live `VkSemaphore` kept alive inside `VulkanWindowState`.
                let mut signal_sem = [unsafe {
                    backend_semaphores::make_vk(sync.render_finished.as_raw() as _)
                }];
                let mut flush_info = FlushInfo::default();
                // SAFETY: `signal_sem` stays live on the stack throughout `flush_surface_with_texture_state`.
                unsafe {
                    flush_info.set_signal_semaphores(&mut signal_sem);
                }
                let present_state = vk::mutable_texture_states::new_vulkan(
                    vk::ImageLayout::PRESENT_SRC_KHR,
                    self.queue_family_index,
                );
                let mut surface = self.surface.take().ok_or(GpuSurfaceError::DrawableUnavailable)?;
                let flush_res = self.direct_context.flush_surface_with_texture_state(
                    &mut surface,
                    &flush_info,
                    Some(&present_state),
                );
                drop(surface);
                match flush_res {
                    Ok(SemaphoresSubmitted::Yes) => {}
                    Ok(SemaphoresSubmitted::No) => {
                        win.swapchain_dirty = true;
                        let err = GpuSurfaceError::FlushFailed(
                            "DirectContext did not submit render_finished semaphore".to_string(),
                        );
                        return Err(self.classify_and_record_err(err));
                    }
                    Err(e) => {
                        win.swapchain_dirty = true;
                        return Err(self.classify_and_record_err(GpuSurfaceError::FlushFailed(e.to_string())));
                    }
                }
                if !self.direct_context.submit(SubmitInfo {
                    sync: SyncCpu::No,
                    ..SubmitInfo::default()
                }) {
                    win.swapchain_dirty = true;
                    let err = GpuSurfaceError::FlushFailed("DirectContext::submit returned false".to_string());
                    return Err(self.classify_and_record_err(err));
                }
            } else {
                let surface = self.surface.as_mut().ok_or(GpuSurfaceError::DrawableUnavailable)?;
                if let Err(e) = self.direct_context.flush_and_submit_surface(surface, SyncCpu::Yes) {
                    return Err(self.classify_and_record_err(GpuSurfaceError::FlushFailed(e.to_string())));
                }
                self.mark_offscreen_synced();
            }
            Ok(())
        }

        fn present_native_frame(&mut self) -> Result<(), GpuSurfaceError> {
            if self.is_context_lost() {
                return Err(self.context_lost_error());
            }
            if let Some(win) = self.window.as_mut() {
                let image_index = win.active_image_index.take().ok_or(GpuSurfaceError::DrawableUnavailable)?;
                let swapchain_khr = win.swapchain_khr.ok_or(GpuSurfaceError::DrawableUnavailable)?;
                let sync = &mut win.sync_frames[win.current_sync];
                let wait_sems = [sync.render_finished];
                let swapchains = [swapchain_khr];
                let image_indices = [image_index];
                let present_info = ash_vk::PresentInfoKHR::default()
                    .wait_semaphores(&wait_sems)
                    .swapchains(&swapchains)
                    .image_indices(&image_indices);
                // SAFETY: `self.queue`, `swapchain_khr`, `sync.render_finished`, and `image_index` are valid handles.
                let present_err = match unsafe { win.swapchain_loader.queue_present(self.queue, &present_info) } {
                    Ok(suboptimal) => {
                        if suboptimal {
                            win.swapchain_dirty = true;
                        }
                        None
                    }
                    Err(ash_vk::Result::ERROR_OUT_OF_DATE_KHR) => {
                        win.swapchain_dirty = true;
                        None
                    }
                    Err(e) => {
                        win.swapchain_dirty = true;
                        Some(classify_vk_present_err(e, "vkQueuePresentKHR"))
                    }
                };
                if let Some(err) = present_err {
                    sync.in_flight_pending = false;
                    return Err(self.handle_present_or_retire_err(err, Vec::new()));
                }
                // SAFETY: `self.owner.device`, `self.queue`, and `sync.in_flight` are valid live handles.
                let fence_res = unsafe {
                    self.owner
                        .device
                        .reset_fences(&[sync.in_flight])
                        .map_err(|e| classify_vk_present_err(e, "vkResetFences"))
                        .and_then(|()| {
                            self.owner
                                .device
                                .queue_submit(self.queue, &[], sync.in_flight)
                                .map_err(|e| classify_vk_present_err(e, "vkQueueSubmit"))
                        })
                };
                if let Err(err) = fence_res {
                    win.swapchain_dirty = true;
                    sync.in_flight_pending = false;
                    return Err(self.handle_present_or_retire_err(err, Vec::new()));
                }
                let ticket = self.next_gpu_ticket;
                self.next_gpu_ticket = ticket.saturating_add(1);
                sync.ticket = ticket;
                sync.in_flight_pending = true;
                win.current_sync = (win.current_sync + 1) % win.sync_frames.len();
                let batch = std::mem::take(&mut self.staged_retired);
                if !batch.is_empty()
                    && let Err((err, rejected_batch)) =
                        self.retirement.submit_and_enqueue(&self.owner.device, self.queue, ticket, batch)
                {
                    return Err(self.handle_present_or_retire_err(err, rejected_batch));
                }
            }
            Ok(())
        }

        fn abort_native_frame(&mut self) {
            if let Some(win) = self.window.as_mut() {
                if win.active_image_index.is_some() {
                    win.swapchain_dirty = true;
                }
                self.surface.take();
                win.active_image_index = None;
            }
        }
    }

}

#[cfg(feature = "skia-vulkan")]
pub use imp::{VulkanNativeSwapchain, VulkanSwapchain};
