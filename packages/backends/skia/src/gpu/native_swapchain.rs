//! Platform-specific [`NativeSwapchain`] hook trait implemented by Metal, Vulkan, and Direct3D 12
//! swapchains and driven by [`super::ganesh::GaneshPresenter`].

use skia_safe::{gpu::DirectContext, Surface};

use super::{
    GpuBackendKind, GpuContextLossReason, GpuSurfaceError, MemoryPressureLevel, SwapchainExtent,
};
#[cfg(doc)]
use super::ganesh::GaneshPresenter;
#[cfg(doc)]
use super::GpuFramePresenter;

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

    /// Returns the acquired backbuffer age in frames (`0` = unknown/full redraw required,
    /// `1..=4` = retains the frame from `age` presents ago).
    fn buffer_age(&self) -> u8 {
        0
    }

    /// Presents the submitted drawable/image with logical-space damage rectangles.
    /// Defaults to [`Self::present_native_frame`] when partial presentation is unsupported.
    fn present_native_frame_with_damage(
        &mut self,
        _damage: &[nativeview_engine::LayoutRect],
    ) -> Result<(), GpuSurfaceError> {
        self.present_native_frame()
    }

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
