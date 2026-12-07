//! DXGI / Win32 `HRESULT` context-loss classification and [`D3D12SwapchainConfig`] settings.

use crate::gpu::{GpuContextLossReason, GpuSurfaceConfig, GpuSurfaceError, SwapchainExtent};

/// Raw Win32/DXGI `HRESULT` for `DXGI_ERROR_DEVICE_REMOVED`.
pub const DXGI_ERROR_DEVICE_REMOVED_RAW: i32 = 0x887A_0005_u32 as i32;
/// Raw Win32/DXGI `HRESULT` for `DXGI_ERROR_DEVICE_HUNG`.
pub const DXGI_ERROR_DEVICE_HUNG_RAW: i32 = 0x887A_0006_u32 as i32;
/// Raw Win32/DXGI `HRESULT` for `DXGI_ERROR_DEVICE_RESET`.
pub const DXGI_ERROR_DEVICE_RESET_RAW: i32 = 0x887A_0007_u32 as i32;
/// Raw Win32/DXGI `HRESULT` for `DXGI_ERROR_DRIVER_INTERNAL_ERROR`.
pub const DXGI_ERROR_DRIVER_INTERNAL_ERROR_RAW: i32 = 0x887A_0020_u32 as i32;
/// Raw Win32 `HRESULT` for `E_OUTOFMEMORY`.
pub const E_OUTOFMEMORY_RAW: i32 = 0x8007_000E_u32 as i32;

/// Classifies a Win32/DXGI `HRESULT` (optionally refined by `ID3D12Device::GetDeviceRemovedReason`)
/// into a [`GpuContextLossReason`] when the D3D12 device is lost.
#[inline]
pub const fn classify_d3d12_hresult_code(
    hr: i32,
    removed_reason: Option<i32>,
) -> Option<GpuContextLossReason> {
    match hr {
        DXGI_ERROR_DEVICE_REMOVED_RAW => match removed_reason {
            Some(DXGI_ERROR_DEVICE_HUNG_RAW) => Some(GpuContextLossReason::DeviceHung),
            Some(DXGI_ERROR_DEVICE_RESET_RAW) => Some(GpuContextLossReason::DeviceReset),
            Some(DXGI_ERROR_DRIVER_INTERNAL_ERROR_RAW) => Some(GpuContextLossReason::DeviceLost),
            Some(E_OUTOFMEMORY_RAW) => Some(GpuContextLossReason::OutOfDeviceMemory),
            _ => Some(GpuContextLossReason::DeviceRemoved),
        },
        DXGI_ERROR_DEVICE_HUNG_RAW => Some(GpuContextLossReason::DeviceHung),
        DXGI_ERROR_DEVICE_RESET_RAW => Some(GpuContextLossReason::DeviceReset),
        DXGI_ERROR_DRIVER_INTERNAL_ERROR_RAW => Some(GpuContextLossReason::DeviceLost),
        E_OUTOFMEMORY_RAW => Some(GpuContextLossReason::OutOfDeviceMemory),
        _ => None,
    }
}

/// Configuration for Direct3D 12 DXGI swapchain creation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct D3D12SwapchainConfig {
    /// Physical pixel extent and HiDPI backing scale factor.
    pub extent: SwapchainExtent,
    /// Whether DXGI presentation waits for display VSync.
    pub vsync: bool,
    /// Number of DXGI flip-discard backbuffers (clamped to `2..=4`).
    pub buffer_count: u32,
}

impl D3D12SwapchainConfig {
    /// Derives a validated [`D3D12SwapchainConfig`] from a generic [`GpuSurfaceConfig`].
    pub fn from_surface_config(config: GpuSurfaceConfig) -> Result<Self, GpuSurfaceError> {
        let extent = config.extent()?;
        Ok(Self {
            extent,
            vsync: config.vsync,
            buffer_count: config.swapchain_image_count.clamp(2, 4),
        })
    }
}
