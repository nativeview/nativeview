//! Concrete enum dispatch over Skia rendering surfaces, backed by real
//! offscreen hardware GPU render targets when `skia-metal` / `skia-vulkan` / `skia-d3d` are
//! active, with automatic fallback to [`CpuSkiaSurface`].

use nativeview_abi::ColorRgba;

#[cfg(all(feature = "skia-d3d", target_os = "windows"))]
use super::d3d12;
#[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
use super::metal;
use super::select::{select_backend, NoWindow, SelectedBackend, SelectionMode};
#[cfg(feature = "skia-vulkan")]
use super::vulkan;
#[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
use super::GpuFramePresenter;
use super::{
    CpuSkiaSurface, GpuBackendKind, GpuContextLossReason, GpuSurfaceBackend, GpuSurfaceConfig,
    GpuSurfaceError, MemoryPressureLevel, RendererCacheStats, SkiaPluginContext,
};
use crate::retained::CompositorScene;
use crate::{DisplayList, PixelBuffer};

/// Concrete enum dispatch over Skia rendering surfaces, backed by real
/// offscreen hardware GPU render targets when `skia-metal` / `skia-vulkan` / `skia-d3d` are
/// active, with automatic fallback to [`CpuSkiaSurface`].
pub enum GpuSurface {
    /// Apple Metal offscreen GPU surface (`skia-metal` on macOS/iOS).
    #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
    Metal(Box<metal::MetalSwapchain>),
    /// Vulkan offscreen GPU surface (`skia-vulkan`).
    #[cfg(feature = "skia-vulkan")]
    Vulkan(Box<vulkan::VulkanSwapchain>),
    /// Direct3D 12 offscreen GPU surface (`skia-d3d` on Windows).
    #[cfg(all(feature = "skia-d3d", target_os = "windows"))]
    Direct3D12(Box<d3d12::D3D12Swapchain>),
    /// Always-compiled CPU Skia raster surface.
    CpuRaster(Box<CpuSkiaSurface>),
}

impl GpuSurface {
    /// Creates a Skia surface according to `config`, initializing a real hardware GPU context
    /// when compiled and available, and falling back to [`CpuSkiaSurface`] when
    /// `config.allow_cpu_fallback` is enabled.
    pub fn new(config: GpuSurfaceConfig) -> Result<Self, GpuSurfaceError> {
        match select_backend::<NoWindow>(config, SelectionMode::SkiaSurface)? {
            #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
            SelectedBackend::Metal(sw) => Ok(Self::Metal(sw)),
            #[cfg(feature = "skia-vulkan")]
            SelectedBackend::Vulkan(sw) => Ok(Self::Vulkan(sw)),
            #[cfg(all(feature = "skia-d3d", target_os = "windows"))]
            SelectedBackend::Direct3D12(sw) => Ok(Self::Direct3D12(sw)),
            SelectedBackend::CpuSkia(cpu) => Ok(Self::CpuRaster(cpu)),
        }
    }

    /// Creates a CPU-backed Skia raster surface directly (`skia_safe::surfaces::raster_n32_premul`).
    pub fn new_cpu(width: u32, height: u32) -> Result<Self, GpuSurfaceError> {
        Ok(Self::CpuRaster(Box::new(CpuSkiaSurface::new(
            width, height,
        )?)))
    }

    /// Returns the reason CPU raster fallback was selected, if applicable.
    pub fn fallback_reason(&self) -> Option<&str> {
        match self {
            #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
            Self::Metal(sw) => sw.fallback_reason(),
            #[cfg(feature = "skia-vulkan")]
            Self::Vulkan(sw) => sw.fallback_reason(),
            #[cfg(all(feature = "skia-d3d", target_os = "windows"))]
            Self::Direct3D12(sw) => sw.fallback_reason(),
            Self::CpuRaster(cpu) => cpu.fallback_reason(),
        }
    }

    /// Returns cumulative Skia renderer cache telemetry for this surface.
    pub fn cache_stats(&self) -> RendererCacheStats {
        match self {
            #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
            Self::Metal(sw) => sw.cache_stats(),
            #[cfg(feature = "skia-vulkan")]
            Self::Vulkan(sw) => sw.cache_stats(),
            #[cfg(all(feature = "skia-d3d", target_os = "windows"))]
            Self::Direct3D12(sw) => sw.cache_stats(),
            Self::CpuRaster(cpu) => cpu.cache_stats(),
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
            Self::CpuRaster(cpu) => cpu.reset_cache_stats(),
        }
    }

    /// Immediately evicts all GPU-backed textures retained by this surface's renderer.
    pub fn evict_gpu_caches(&self) {
        match self {
            #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
            Self::Metal(sw) => sw.evict_gpu_caches(),
            #[cfg(feature = "skia-vulkan")]
            Self::Vulkan(sw) => sw.evict_gpu_caches(),
            #[cfg(all(feature = "skia-d3d", target_os = "windows"))]
            Self::Direct3D12(sw) => sw.evict_gpu_caches(),
            Self::CpuRaster(cpu) => cpu.evict_gpu_caches(),
        }
    }

    /// Inspects a direct-paint plugin's per-surface cache for `slot`.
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
            Self::CpuRaster(cpu) => cpu.inspect_direct_cache(slot, f),
        }
    }

    /// Mutably inspects a direct-paint plugin's per-surface cache for `slot`.
    pub fn inspect_direct_cache_mut<T: crate::DirectPluginCache, R>(
        &self,
        slot: nativeview_store::TableSlot,
        f: impl FnOnce(&mut T) -> R,
    ) -> Option<R> {
        match self {
            #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
            Self::Metal(sw) => sw.inspect_direct_cache_mut(slot, f),
            #[cfg(feature = "skia-vulkan")]
            Self::Vulkan(sw) => sw.inspect_direct_cache_mut(slot, f),
            #[cfg(all(feature = "skia-d3d", target_os = "windows"))]
            Self::Direct3D12(sw) => sw.inspect_direct_cache_mut(slot, f),
            Self::CpuRaster(cpu) => cpu.inspect_direct_cache_mut(slot, f),
        }
    }

    /// Returns `true` if the underlying hardware GPU device or context has been lost.
    pub fn is_context_lost(&mut self) -> bool {
        match self {
            #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
            Self::Metal(sw) => sw.is_context_lost(),
            #[cfg(feature = "skia-vulkan")]
            Self::Vulkan(sw) => sw.is_context_lost(),
            #[cfg(all(feature = "skia-d3d", target_os = "windows"))]
            Self::Direct3D12(sw) => sw.is_context_lost(),
            Self::CpuRaster(_) => false,
        }
    }

    /// Evicts GPU caches and abandons the Ganesh `DirectContext` before tearing down a lost surface.
    pub fn evict_and_abandon_for_loss(&mut self, reason: GpuContextLossReason) {
        match self {
            #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
            Self::Metal(sw) => sw.evict_and_abandon_for_loss(reason),
            #[cfg(feature = "skia-vulkan")]
            Self::Vulkan(sw) => sw.evict_and_abandon_for_loss(reason),
            #[cfg(all(feature = "skia-d3d", target_os = "windows"))]
            Self::Direct3D12(sw) => sw.evict_and_abandon_for_loss(reason),
            Self::CpuRaster(cpu) => {
                let _ = reason;
                cpu.evict_gpu_caches();
            }
        }
    }

    /// Trims GPU and CPU renderer caches in response to OS memory pressure `level`.
    pub fn trim_gpu_memory(&mut self, level: MemoryPressureLevel) {
        match self {
            #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
            Self::Metal(sw) => sw.trim_gpu_memory(level),
            #[cfg(feature = "skia-vulkan")]
            Self::Vulkan(sw) => sw.trim_gpu_memory(level),
            #[cfg(all(feature = "skia-d3d", target_os = "windows"))]
            Self::Direct3D12(sw) => sw.trim_gpu_memory(level),
            Self::CpuRaster(cpu) => {
                cpu.trim_memory(level);
            }
        }
    }

    /// Renders `display_list` using the surface's own GPU-cached [`super::SkiaCanvasRenderer`] and
    /// `DirectContext` (preserving strict drop-order soundness).
    pub fn render_cached_with_plugins(
        &mut self,
        display_list: &DisplayList,
        scale_factor: f32,
        clear_color: ColorRgba,
        plugins: Option<SkiaPluginContext<'_>>,
    ) -> Result<(), GpuSurfaceError> {
        match self {
            #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
            Self::Metal(sw) => {
                sw.render_cached_with_plugins(display_list, scale_factor, clear_color, plugins)
            }
            #[cfg(feature = "skia-vulkan")]
            Self::Vulkan(sw) => {
                sw.render_cached_with_plugins(display_list, scale_factor, clear_color, plugins)
            }
            #[cfg(all(feature = "skia-d3d", target_os = "windows"))]
            Self::Direct3D12(sw) => {
                sw.render_cached_with_plugins(display_list, scale_factor, clear_color, plugins)
            }
            Self::CpuRaster(cpu) => {
                cpu.render_cached_with_plugins(display_list, scale_factor, clear_color, plugins)
            }
        }
    }

    /// Renders retained [`CompositorScene`] directly using the surface's own GPU-cached
    /// [`super::SkiaCanvasRenderer`] and `DirectContext` with zero intermediate `DisplayList` allocation.
    pub fn render_scene_cached_with_plugins(
        &mut self,
        scene: &CompositorScene,
        scale_factor: f32,
        clear_color: ColorRgba,
        plugins: Option<SkiaPluginContext<'_>>,
    ) -> Result<(), GpuSurfaceError> {
        self.render_scene_cached_with_overlays(
            scene,
            scale_factor,
            clear_color,
            crate::FramePaintLayers::default(),
            plugins,
        )
    }

    /// Renders retained [`CompositorScene`] with post-scene [`crate::FramePaintLayers`].
    pub fn render_scene_cached_with_overlays(
        &mut self,
        scene: &CompositorScene,
        scale_factor: f32,
        clear_color: ColorRgba,
        overlays: crate::FramePaintLayers<'_>,
        plugins: Option<SkiaPluginContext<'_>>,
    ) -> Result<(), GpuSurfaceError> {
        match self {
            #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
            Self::Metal(sw) => sw.render_scene_cached_with_overlays(
                scene,
                scale_factor,
                clear_color,
                overlays,
                plugins,
            ),
            #[cfg(feature = "skia-vulkan")]
            Self::Vulkan(sw) => sw.render_scene_cached_with_overlays(
                scene,
                scale_factor,
                clear_color,
                overlays,
                plugins,
            ),
            #[cfg(all(feature = "skia-d3d", target_os = "windows"))]
            Self::Direct3D12(sw) => sw.render_scene_cached_with_overlays(
                scene,
                scale_factor,
                clear_color,
                overlays,
                plugins,
            ),
            Self::CpuRaster(cpu) => cpu.render_scene_cached_with_overlays(
                scene,
                scale_factor,
                clear_color,
                overlays,
                plugins,
            ),
        }
    }
}

impl GpuSurfaceBackend for GpuSurface {
    fn kind(&self) -> GpuBackendKind {
        match self {
            #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
            Self::Metal(_) => GpuBackendKind::Metal,
            #[cfg(feature = "skia-vulkan")]
            Self::Vulkan(_) => GpuBackendKind::Vulkan,
            #[cfg(all(feature = "skia-d3d", target_os = "windows"))]
            Self::Direct3D12(_) => GpuBackendKind::Direct3D12,
            Self::CpuRaster(_) => GpuBackendKind::CpuRaster,
        }
    }

    fn size(&self) -> (u32, u32) {
        match self {
            #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
            Self::Metal(sw) => {
                let e = sw.extent();
                (e.width, e.height)
            }
            #[cfg(feature = "skia-vulkan")]
            Self::Vulkan(sw) => {
                let e = sw.extent();
                (e.width, e.height)
            }
            #[cfg(all(feature = "skia-d3d", target_os = "windows"))]
            Self::Direct3D12(sw) => {
                let e = sw.extent();
                (e.width, e.height)
            }
            Self::CpuRaster(cpu) => cpu.size(),
        }
    }

    fn resize(&mut self, width: u32, height: u32) -> Result<(), GpuSurfaceError> {
        match self {
            #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
            Self::Metal(sw) => {
                let scale = sw.extent().scale_factor;
                sw.resize(width, height, scale)
            }
            #[cfg(feature = "skia-vulkan")]
            Self::Vulkan(sw) => {
                let scale = sw.extent().scale_factor;
                sw.resize(width, height, scale)
            }
            #[cfg(all(feature = "skia-d3d", target_os = "windows"))]
            Self::Direct3D12(sw) => {
                let scale = sw.extent().scale_factor;
                sw.resize(width, height, scale)
            }
            Self::CpuRaster(cpu) => GpuSurfaceBackend::resize(cpu.as_mut(), width, height),
        }
    }

    fn copy_to_pixel_buffer(&mut self, target: &mut PixelBuffer) -> Result<(), GpuSurfaceError> {
        match self {
            #[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
            Self::Metal(sw) => sw.copy_to_pixel_buffer(target),
            #[cfg(feature = "skia-vulkan")]
            Self::Vulkan(sw) => sw.copy_to_pixel_buffer(target),
            #[cfg(all(feature = "skia-d3d", target_os = "windows"))]
            Self::Direct3D12(sw) => sw.copy_to_pixel_buffer(target),
            Self::CpuRaster(cpu) => cpu.copy_to_pixel_buffer(target),
        }
    }
}
