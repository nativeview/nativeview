//! GPU context-loss classification and OS memory-pressure severity levels.
//!
//! Defined locally in `nve-backend-skia` for Slice 1 (zero `nve-abi` schema churn); Slice 2 lifts
//! [`MemoryPressureLevel`] into `nve-abi` and re-exports it here without duplicating discriminants.

use std::fmt;

/// Strict monotonically ordered OS memory-pressure severity levels.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, nve_abi::ReprEnum)]
pub enum MemoryPressureLevel {
    /// Trim ~50% of caches and perform deferred GPU scratch cleanup.
    Moderate = 1,
    /// App entered background / occluded: release GPU resources and trim CPU caches.
    Background = 2,
    /// Purge 100% of evictable CPU/GPU caches immediately to avoid OS termination.
    Critical = 3,
}

impl MemoryPressureLevel {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Moderate => "moderate",
            Self::Background => "background",
            Self::Critical => "critical",
        }
    }
}

impl fmt::Display for MemoryPressureLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Structured cause of a hardware GPU device, swapchain surface, or Ganesh `DirectContext` loss.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, nve_abi::ReprEnum)]
pub enum GpuContextLossReason {
    /// Driver or GPU execution fault (`VK_ERROR_DEVICE_LOST`, `MTLCommandBufferErrorInternal`,
    /// `DXGI_ERROR_DRIVER_INTERNAL_ERROR`).
    DeviceLost = 1,
    /// Physical or virtual GPU was removed / unplugged (`MTLCommandBufferErrorDeviceRemoved`,
    /// `DXGI_ERROR_DEVICE_REMOVED`).
    DeviceRemoved = 2,
    /// GPU driver or OS reset the logical device (`DXGI_ERROR_DEVICE_RESET`).
    DeviceReset = 3,
    /// GPU command buffer timed out / TDR watchdog tripped (`DXGI_ERROR_DEVICE_HUNG`,
    /// `MTLCommandBufferErrorTimeout`).
    DeviceHung = 4,
    /// Native presentation surface became permanently invalid (`VK_ERROR_SURFACE_LOST_KHR`,
    /// repeated `CAMetalLayer::nextDrawable == nil`).
    SurfaceLost = 5,
    /// Device VRAM exhausted (`VK_ERROR_OUT_OF_DEVICE_MEMORY`, `E_OUTOFMEMORY`,
    /// `MTLCommandBufferErrorOutOfMemory`).
    OutOfDeviceMemory = 6,
    /// Skia Ganesh `DirectContext` reported `abandoned()`.
    ContextAbandoned = 7,
    /// Host OS resumed from sleep/hibernate and invalidated prior GPU state.
    SystemWake = 8,
    /// Deterministic test-injected context loss.
    SyntheticTest = 9,
}

impl GpuContextLossReason {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DeviceLost => "device-lost",
            Self::DeviceRemoved => "device-removed",
            Self::DeviceReset => "device-reset",
            Self::DeviceHung => "device-hung",
            Self::SurfaceLost => "surface-lost",
            Self::OutOfDeviceMemory => "out-of-device-memory",
            Self::ContextAbandoned => "context-abandoned",
            Self::SystemWake => "system-wake",
            Self::SyntheticTest => "synthetic-test",
        }
    }
}

impl fmt::Display for GpuContextLossReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Releases deferred or all Ganesh `DirectContext` GPU resources according to `level`.
#[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
pub(crate) fn trim_direct_context_memory(
    dc: &mut skia_safe::gpu::DirectContext,
    level: MemoryPressureLevel,
) {
    if dc.abandoned() {
        return;
    }
    match level {
        MemoryPressureLevel::Moderate => {
            dc.perform_deferred_cleanup(std::time::Duration::ZERO, None);
        }
        MemoryPressureLevel::Background | MemoryPressureLevel::Critical => {
            dc.free_gpu_resources();
        }
    }
}

/// Trims per-presenter [`super::renderer_cache::SkiaRendererCaches`] according to `level`,
/// preserving zero-copy mmap `base_typefaces` so text shaping recovers with minimal cost.
#[cfg(feature = "skia")]
pub(crate) fn trim_renderer_caches(
    caches: &mut super::renderer_cache::SkiaRendererCaches,
    level: MemoryPressureLevel,
) {
    use super::renderer_cache::{MAX_SKIA_IMAGE_BYTES, MAX_SKIA_PLUGIN_BYTES};

    match level {
        MemoryPressureLevel::Moderate => {
            caches.images.trim_to_bytes(MAX_SKIA_IMAGE_BYTES / 2);
            caches.plugins.trim_to_bytes(MAX_SKIA_PLUGIN_BYTES / 2);
        }
        MemoryPressureLevel::Background => {
            caches.evict_gpu_entries();
        }
        MemoryPressureLevel::Critical => {
            caches.evict_gpu_entries();
            caches.images.clear();
            caches.plugins.clear();
            caches.text_blobs.clear();
            caches.paragraph_blobs.clear();
            caches.release_plugin_scratch();
        }
    }
}
