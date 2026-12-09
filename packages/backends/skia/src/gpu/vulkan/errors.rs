//! Vulkan `VkResult` error classification for hardware GPU context-loss detection and recovery.

use crate::gpu::GpuContextLossReason;
#[cfg(feature = "skia-vulkan")]
use crate::gpu::{GpuBackendKind, GpuSurfaceError};

/// Raw `VkResult` integer code for `VK_ERROR_OUT_OF_DEVICE_MEMORY`.
pub const VK_ERROR_OUT_OF_DEVICE_MEMORY_RAW: i32 = -2;
/// Raw `VkResult` integer code for `VK_ERROR_DEVICE_LOST`.
pub const VK_ERROR_DEVICE_LOST_RAW: i32 = -4;
/// Raw `VkResult` integer code for `VK_ERROR_SURFACE_LOST_KHR`.
pub const VK_ERROR_SURFACE_LOST_KHR_RAW: i32 = -1_000_000_000;

/// Maps a raw Vulkan `VkResult` integer code to a [`GpuContextLossReason`] if fatal.
#[inline]
pub const fn classify_vk_raw_error(raw: i32) -> Option<GpuContextLossReason> {
    match raw {
        VK_ERROR_DEVICE_LOST_RAW => Some(GpuContextLossReason::DeviceLost),
        VK_ERROR_SURFACE_LOST_KHR_RAW => Some(GpuContextLossReason::SurfaceLost),
        VK_ERROR_OUT_OF_DEVICE_MEMORY_RAW => Some(GpuContextLossReason::OutOfDeviceMemory),
        _ => None,
    }
}

#[cfg(feature = "skia-vulkan")]
mod imp {
    use ash::vk as ash_vk;

    use super::{
        classify_vk_raw_error, VK_ERROR_DEVICE_LOST_RAW, VK_ERROR_OUT_OF_DEVICE_MEMORY_RAW,
        VK_ERROR_SURFACE_LOST_KHR_RAW,
    };
    use crate::gpu::{GpuBackendKind, GpuContextLossReason, GpuSurfaceError};

    const _: () = {
        assert!(ash_vk::Result::ERROR_OUT_OF_DEVICE_MEMORY.as_raw() == VK_ERROR_OUT_OF_DEVICE_MEMORY_RAW);
        assert!(ash_vk::Result::ERROR_DEVICE_LOST.as_raw() == VK_ERROR_DEVICE_LOST_RAW);
        assert!(ash_vk::Result::ERROR_SURFACE_LOST_KHR.as_raw() == VK_ERROR_SURFACE_LOST_KHR_RAW);
    };

    /// Classifies an `ash::vk::Result` into [`GpuContextLossReason`] when fatal.
    #[inline]
    pub(in crate::gpu::vulkan) const fn vk_loss_reason(
        res: ash_vk::Result,
    ) -> Option<GpuContextLossReason> {
        classify_vk_raw_error(res.as_raw())
    }

    /// Classifies a Vulkan surface/swapchain creation or acquisition error.
    pub(in crate::gpu::vulkan) fn classify_vk_surface_err(
        res: ash_vk::Result,
        op: &'static str,
    ) -> GpuSurfaceError {
        if let Some(reason) = vk_loss_reason(res) {
            return GpuSurfaceError::context_lost(
                GpuBackendKind::Vulkan,
                reason,
                res.as_raw(),
                format!("{op}: {res}"),
            );
        }
        if res == ash_vk::Result::ERROR_OUT_OF_DATE_KHR {
            return GpuSurfaceError::SwapchainOutOfDate(format!("{op}: {res}"));
        }
        GpuSurfaceError::SurfaceCreationFailed(format!("{op}: {res}"))
    }

    /// Classifies a Vulkan fence wait/reset, queue submit, or present error.
    pub(in crate::gpu::vulkan) fn classify_vk_present_err(
        res: ash_vk::Result,
        op: &'static str,
    ) -> GpuSurfaceError {
        if let Some(reason) = vk_loss_reason(res) {
            return GpuSurfaceError::context_lost(
                GpuBackendKind::Vulkan,
                reason,
                res.as_raw(),
                format!("{op}: {res}"),
            );
        }
        if res == ash_vk::Result::ERROR_OUT_OF_DATE_KHR {
            return GpuSurfaceError::SwapchainOutOfDate(format!("{op}: {res}"));
        }
        GpuSurfaceError::PresentFailed(format!("{op}: {res}"))
    }
}

#[cfg(feature = "skia-vulkan")]
pub(super) use imp::{classify_vk_present_err, classify_vk_surface_err};

/// Helper constructing a Vulkan [`GpuSurfaceError::ContextLost`] for tests or fallback paths.
#[cfg(feature = "skia-vulkan")]
pub(crate) fn vk_context_lost_error(
    reason: GpuContextLossReason,
    code: i32,
    detail: impl Into<String>,
) -> GpuSurfaceError {
    GpuSurfaceError::context_lost(GpuBackendKind::Vulkan, reason, code, detail)
}
