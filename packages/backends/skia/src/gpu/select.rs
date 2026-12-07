//! Unified GPU backend selection & fallback ladder plus zero-dynamic-allocation enum dispatch
//! for [`GpuSwapchain`] and [`super::GpuSurface`].
//!
//! Eliminates duplication across offscreen swapchain, window-attached swapchain, and Skia
//! `GpuSurface` initialization by running one shared candidate-selection ladder.

use nativeview_abi::ColorRgba;

#[cfg(all(feature = "skia-d3d", target_os = "windows"))]
use super::d3d12;
#[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
use super::metal;
#[cfg(feature = "skia-vulkan")]
use super::vulkan;
use super::{
    CpuSkiaSurface, FrameLifecycleState, FrameTelemetry, GpuBackendKind, GpuContextLossReason,
    GpuFramePresenter, GpuSurfaceBackend, GpuSurfaceConfig, GpuSurfaceError, MemoryPressureLevel,
    RendererCacheStats, SkiaPluginContext, SwapchainExtent,
};
use crate::retained::CompositorScene;
use crate::{DisplayList, PixelBuffer};

/// Hardware backend selected by the unified candidate ladder.
#[allow(dead_code)]
pub(super) enum SelectedBackend {
    #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
    Metal(Box<metal::MetalSwapchain>),
    #[cfg(feature = "skia-vulkan")]
    Vulkan(Box<vulkan::VulkanSwapchain>),
    #[cfg(all(feature = "skia-d3d", target_os = "windows"))]
    Direct3D12(Box<d3d12::D3D12Swapchain>),
    CpuSkia(Box<CpuSkiaSurface>),
}

pub(super) enum SelectionMode<'a, W> {
    OffscreenSwapchain,
    WindowSwapchain(&'a W),
    SkiaSurface,
}

fn format_fallback_reason(
    fallback_reasons: &[String],
    default_msg: Option<String>,
) -> Option<String> {
    if fallback_reasons.is_empty() {
        default_msg
    } else {
        Some(fallback_reasons.join("; "))
    }
}

/// Executes the single canonical GPU backend priority & fallback ladder for offscreen swapchains,
/// native window-attached swapchains, and Skia `GpuSurface` targets.
pub(super) fn select_backend<W>(
    config: GpuSurfaceConfig,
    mode: SelectionMode<'_, W>,
) -> Result<SelectedBackend, GpuSurfaceError>
where
    W: raw_window_handle::HasWindowHandle + raw_window_handle::HasDisplayHandle,
{
    let extent = config.extent()?;
    let candidates =
        GpuBackendKind::selection_priority(config.preferred_backend, config.allow_cpu_fallback);
    let mut fallback_reasons: Vec<String> = Vec::new();
    let is_window = match mode {
        SelectionMode::WindowSwapchain(w) => {
            let _ = w;
            true
        }
        _ => false,
    };

    for candidate in candidates {
        match candidate {
            #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
            GpuBackendKind::Metal => {
                let res = match mode {
                    SelectionMode::WindowSwapchain(window) => {
                        metal::MetalSwapchain::from_window(window, config)
                    }
                    _ => metal::MetalSwapchain::new_offscreen(config),
                };
                match res {
                    Ok(sw) => return Ok(SelectedBackend::Metal(Box::new(sw))),
                    Err(err) => {
                        if !config.allow_cpu_fallback {
                            return Err(err);
                        }
                        fallback_reasons.push(format!("metal: {err}"));
                    }
                }
            }
            #[cfg(feature = "skia-vulkan")]
            GpuBackendKind::Vulkan => {
                let res = match mode {
                    SelectionMode::WindowSwapchain(window) => {
                        vulkan::VulkanSwapchain::from_window(window, config)
                    }
                    _ => vulkan::VulkanSwapchain::new_offscreen(config),
                };
                match res {
                    Ok(sw) => return Ok(SelectedBackend::Vulkan(Box::new(sw))),
                    Err(err) => {
                        if !config.allow_cpu_fallback {
                            return Err(err);
                        }
                        fallback_reasons.push(format!("vulkan: {err}"));
                    }
                }
            }
            #[cfg(all(feature = "skia-d3d", target_os = "windows"))]
            GpuBackendKind::Direct3D12 => {
                let res = match mode {
                    SelectionMode::WindowSwapchain(window) => {
                        d3d12::D3D12Swapchain::from_window(window, config)
                    }
                    _ => d3d12::D3D12Swapchain::new_offscreen(config),
                };
                match res {
                    Ok(sw) => return Ok(SelectedBackend::Direct3D12(Box::new(sw))),
                    Err(err) => {
                        if !config.allow_cpu_fallback {
                            return Err(err);
                        }
                        fallback_reasons.push(format!("d3d12: {err}"));
                    }
                }
            }
            GpuBackendKind::CpuRaster => {
                let default_msg = if is_window && config.preferred_backend.is_hardware() {
                    Some(format!(
                        "{} backend not compiled; using Skia CPU raster",
                        config.preferred_backend
                    ))
                } else {
                    None
                };
                let mut cpu = CpuSkiaSurface::new_with_scale(
                    extent.width,
                    extent.height,
                    extent.scale_factor,
                )?;
                cpu.set_fallback_reason(format_fallback_reason(&fallback_reasons, default_msg));
                return Ok(SelectedBackend::CpuSkia(Box::new(cpu)));
            }
            #[allow(unreachable_patterns)]
            other => {
                if !config.allow_cpu_fallback {
                    return Err(GpuSurfaceError::UnsupportedBackend(other));
                }
                fallback_reasons.push(format!("{other}: not compiled for this target"));
            }
        }
    }

    Err(GpuSurfaceError::UnsupportedBackend(
        config.preferred_backend,
    ))
}

/// Zero-sized placeholder window type used when calling [`select_backend`] in offscreen modes.
pub(super) struct NoWindow;

impl raw_window_handle::HasWindowHandle for NoWindow {
    fn window_handle(
        &self,
    ) -> Result<raw_window_handle::WindowHandle<'_>, raw_window_handle::HandleError> {
        Err(raw_window_handle::HandleError::Unavailable)
    }
}

impl raw_window_handle::HasDisplayHandle for NoWindow {
    fn display_handle(
        &self,
    ) -> Result<raw_window_handle::DisplayHandle<'_>, raw_window_handle::HandleError> {
        Err(raw_window_handle::HandleError::Unavailable)
    }
}

/// Zero-dynamic-allocation enum dispatch across all compiled hardware GPU swapchains and the
/// CPU Skia raster surface.
pub enum GpuSwapchain {
    /// Apple Metal hardware swapchain (`skia-metal` on macOS/iOS).
    #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
    Metal(Box<metal::MetalSwapchain>),
    /// Vulkan hardware swapchain (`skia-vulkan`).
    #[cfg(feature = "skia-vulkan")]
    Vulkan(Box<vulkan::VulkanSwapchain>),
    /// Direct3D 12 hardware swapchain (`skia-d3d` on Windows).
    #[cfg(all(feature = "skia-d3d", target_os = "windows"))]
    Direct3D12(Box<d3d12::D3D12Swapchain>),
    /// Always-compiled CPU Skia raster fallback swapchain.
    CpuSkia(Box<CpuSkiaSurface>),
}

impl From<SelectedBackend> for GpuSwapchain {
    fn from(selected: SelectedBackend) -> Self {
        match selected {
            #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
            SelectedBackend::Metal(sw) => Self::Metal(sw),
            #[cfg(feature = "skia-vulkan")]
            SelectedBackend::Vulkan(sw) => Self::Vulkan(sw),
            #[cfg(all(feature = "skia-d3d", target_os = "windows"))]
            SelectedBackend::Direct3D12(sw) => Self::Direct3D12(sw),
            SelectedBackend::CpuSkia(cpu) => Self::CpuSkia(cpu),
        }
    }
}

impl GpuSwapchain {
    /// Creates an offscreen/headless swapchain according to `config`, honoring
    /// `config.preferred_backend` and `config.allow_cpu_fallback`.
    pub fn new_offscreen(config: GpuSurfaceConfig) -> Result<Self, GpuSurfaceError> {
        select_backend::<NoWindow>(config, SelectionMode::OffscreenSwapchain).map(Self::from)
    }

    /// Attaches a hardware GPU swapchain directly to a native `raw-window-handle` window,
    /// automatically falling back to `CpuSkia` when hardware GPU initialization is
    /// unavailable and `config.allow_cpu_fallback` is `true`.
    pub fn attach_window<W>(
        window: &W,
        config: GpuSurfaceConfig,
    ) -> Result<Self, GpuSurfaceError>
    where
        W: raw_window_handle::HasWindowHandle + raw_window_handle::HasDisplayHandle,
    {
        select_backend(config, SelectionMode::WindowSwapchain(window)).map(Self::from)
    }

    /// Returns `true` when this swapchain presents directly to a native GPU surface (no
    /// CPU `softbuffer` blit required).
    pub fn presents_directly(&self) -> bool {
        match self {
            #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
            Self::Metal(sw) => sw.is_window_attached(),
            #[cfg(feature = "skia-vulkan")]
            Self::Vulkan(sw) => sw.is_window_attached(),
            #[cfg(all(feature = "skia-d3d", target_os = "windows"))]
            Self::Direct3D12(sw) => sw.is_window_attached(),
            Self::CpuSkia(_) => false,
        }
    }

    /// Returns live Skia renderer cache telemetry.
    pub fn cache_stats(&self) -> RendererCacheStats {
        match self {
            #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
            Self::Metal(sw) => sw.cache_stats(),
            #[cfg(feature = "skia-vulkan")]
            Self::Vulkan(sw) => sw.cache_stats(),
            #[cfg(all(feature = "skia-d3d", target_os = "windows"))]
            Self::Direct3D12(sw) => sw.cache_stats(),
            Self::CpuSkia(cpu) => cpu.cache_stats(),
        }
    }

    /// Resets renderer cache hit/miss counters to zero.
    pub fn reset_cache_stats(&self) {
        match self {
            #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
            Self::Metal(sw) => sw.reset_cache_stats(),
            #[cfg(feature = "skia-vulkan")]
            Self::Vulkan(sw) => sw.reset_cache_stats(),
            #[cfg(all(feature = "skia-d3d", target_os = "windows"))]
            Self::Direct3D12(sw) => sw.reset_cache_stats(),
            Self::CpuSkia(cpu) => cpu.reset_cache_stats(),
        }
    }

    /// Immediately evicts all GPU-backed textures retained by this swapchain's renderer.
    pub fn evict_gpu_caches(&self) {
        match self {
            #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
            Self::Metal(sw) => sw.evict_gpu_caches(),
            #[cfg(feature = "skia-vulkan")]
            Self::Vulkan(sw) => sw.evict_gpu_caches(),
            #[cfg(all(feature = "skia-d3d", target_os = "windows"))]
            Self::Direct3D12(sw) => sw.evict_gpu_caches(),
            Self::CpuSkia(cpu) => cpu.evict_gpu_caches(),
        }
    }

    /// Inspects a direct-paint plugin's per-swapchain cache for `slot`.
    pub fn inspect_direct_cache<T: crate::DirectPluginCache, R>(
        &self,
        slot: nativeview_store::TableSlot,
        f: impl FnOnce(&T) -> R,
    ) -> Option<R> {
        match self {
            #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
            Self::Metal(sw) => sw.inspect_direct_cache(slot, f),
            #[cfg(feature = "skia-vulkan")]
            Self::Vulkan(sw) => sw.inspect_direct_cache(slot, f),
            #[cfg(all(feature = "skia-d3d", target_os = "windows"))]
            Self::Direct3D12(sw) => sw.inspect_direct_cache(slot, f),
            Self::CpuSkia(cpu) => cpu.inspect_direct_cache(slot, f),
        }
    }

    /// Reads back the last rendered frame into `target` (CPU raster and offscreen GPU surfaces).
    pub fn copy_to_pixel_buffer(&mut self, target: &mut PixelBuffer) -> Result<(), GpuSurfaceError> {
        match self {
            #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
            Self::Metal(sw) => sw.copy_to_pixel_buffer(target),
            #[cfg(feature = "skia-vulkan")]
            Self::Vulkan(sw) => sw.copy_to_pixel_buffer(target),
            #[cfg(all(feature = "skia-d3d", target_os = "windows"))]
            Self::Direct3D12(sw) => sw.copy_to_pixel_buffer(target),
            Self::CpuSkia(cpu) => cpu.copy_to_pixel_buffer(target),
        }
    }
}

macro_rules! dispatch_swapchain_ref {
    ($self:expr, $var:ident => $body:expr) => {
        match $self {
            #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
            Self::Metal($var) => {
                let $var: &metal::MetalSwapchain = $var;
                $body
            }
            #[cfg(feature = "skia-vulkan")]
            Self::Vulkan($var) => {
                let $var: &vulkan::VulkanSwapchain = $var;
                $body
            }
            #[cfg(all(feature = "skia-d3d", target_os = "windows"))]
            Self::Direct3D12($var) => {
                let $var: &d3d12::D3D12Swapchain = $var;
                $body
            }
            Self::CpuSkia($var) => {
                let $var: &CpuSkiaSurface = $var;
                $body
            }
        }
    };
}

impl GpuSwapchain {
    /// Returns the underlying [`crate::SkiaCanvasRenderer`] holding warm text and plugin caches.
    pub fn renderer(&self) -> &crate::SkiaCanvasRenderer {
        dispatch_swapchain_ref!(self, sw => sw.renderer())
    }
}

macro_rules! dispatch_swapchain_mut {
    ($self:expr, $var:ident => $body:expr) => {
        match $self {
            #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
            Self::Metal($var) => {
                let $var: &mut metal::MetalSwapchain = $var;
                $body
            }
            #[cfg(feature = "skia-vulkan")]
            Self::Vulkan($var) => {
                let $var: &mut vulkan::VulkanSwapchain = $var;
                $body
            }
            #[cfg(all(feature = "skia-d3d", target_os = "windows"))]
            Self::Direct3D12($var) => {
                let $var: &mut d3d12::D3D12Swapchain = $var;
                $body
            }
            Self::CpuSkia($var) => {
                let $var: &mut CpuSkiaSurface = $var;
                $body
            }
        }
    };
}

impl GpuFramePresenter for GpuSwapchain {
    fn kind(&self) -> GpuBackendKind {
        dispatch_swapchain_ref!(self, inner => GpuFramePresenter::kind(inner))
    }

    fn extent(&self) -> SwapchainExtent {
        dispatch_swapchain_ref!(self, inner => GpuFramePresenter::extent(inner))
    }

    fn lifecycle_state(&self) -> FrameLifecycleState {
        dispatch_swapchain_ref!(self, inner => GpuFramePresenter::lifecycle_state(inner))
    }

    fn swapchain_recreations(&self) -> u64 {
        dispatch_swapchain_ref!(self, inner => GpuFramePresenter::swapchain_recreations(inner))
    }

    fn last_telemetry(&self) -> Option<&FrameTelemetry> {
        dispatch_swapchain_ref!(self, inner => GpuFramePresenter::last_telemetry(inner))
    }

    fn fallback_reason(&self) -> Option<&str> {
        dispatch_swapchain_ref!(self, inner => GpuFramePresenter::fallback_reason(inner))
    }

    fn resize(
        &mut self,
        width: u32,
        height: u32,
        scale_factor: f32,
    ) -> Result<(), GpuSurfaceError> {
        dispatch_swapchain_mut!(self, inner => GpuFramePresenter::resize(inner, width, height, scale_factor))
    }

    fn begin_frame(&mut self) -> Result<(), GpuSurfaceError> {
        dispatch_swapchain_mut!(self, inner => GpuFramePresenter::begin_frame(inner))
    }

    fn render_display_list(
        &mut self,
        display_list: &DisplayList,
        scale_factor: f32,
        clear_color: ColorRgba,
        hud_banner: Option<&str>,
    ) -> Result<(), GpuSurfaceError> {
        dispatch_swapchain_mut!(self, inner => GpuFramePresenter::render_display_list(inner, display_list, scale_factor, clear_color, hud_banner))
    }

    fn render_display_list_with_plugins(
        &mut self,
        display_list: &DisplayList,
        scale_factor: f32,
        clear_color: ColorRgba,
        hud_banner: Option<&str>,
        plugins: Option<SkiaPluginContext<'_>>,
    ) -> Result<(), GpuSurfaceError> {
        dispatch_swapchain_mut!(self, inner => GpuFramePresenter::render_display_list_with_plugins(inner, display_list, scale_factor, clear_color, hud_banner, plugins))
    }

    fn render_scene_with_debug_overlays(
        &mut self,
        scene: &CompositorScene,
        scale_factor: f32,
        clear_color: ColorRgba,
        overlays: crate::FramePaintLayers<'_>,
        plugins: Option<SkiaPluginContext<'_>>,
    ) -> Result<(), GpuSurfaceError> {
        dispatch_swapchain_mut!(self, inner => GpuFramePresenter::render_scene_with_debug_overlays(inner, scene, scale_factor, clear_color, overlays, plugins))
    }

    fn submit_frame(&mut self) -> Result<(), GpuSurfaceError> {
        dispatch_swapchain_mut!(self, inner => GpuFramePresenter::submit_frame(inner))
    }

    fn present_frame(&mut self) -> Result<FrameTelemetry, GpuSurfaceError> {
        dispatch_swapchain_mut!(self, inner => GpuFramePresenter::present_frame(inner))
    }

    fn abort_frame(&mut self) {
        dispatch_swapchain_mut!(self, inner => GpuFramePresenter::abort_frame(inner))
    }

    fn is_context_lost(&mut self) -> bool {
        dispatch_swapchain_mut!(self, inner => GpuFramePresenter::is_context_lost(inner))
    }

    fn evict_and_abandon_for_loss(&mut self, reason: GpuContextLossReason) {
        dispatch_swapchain_mut!(self, inner => GpuFramePresenter::evict_and_abandon_for_loss(inner, reason))
    }

    fn trim_gpu_memory(&mut self, level: MemoryPressureLevel) {
        dispatch_swapchain_mut!(self, inner => GpuFramePresenter::trim_gpu_memory(inner, level))
    }
}
