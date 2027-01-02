//! Hardware GPU & CPU Skia swapchain/surface architecture.
//!
//! Every surface draws through the same Skia API: hardware swapchains sit behind opt-in Cargo
//! features and the always-available CPU fallback is a Skia raster surface.
//!
//! - `skia-metal` (`macos` / `ios`): `MTLDevice` + `MTLCommandQueue` + `CAMetalLayer` +
//!   `skia_safe::gpu::direct_contexts::make_metal` + `backend_render_targets::make_mtl` /
//!   `wrap_mtk_view`.
//! - `skia-vulkan`: `ash` Vulkan instance/device/swapchain +
//!   `skia_safe::gpu::direct_contexts::make_vulkan` + `backend_render_targets::make_vk` +
//!   `BackendSemaphore` acquire/signal synchronization hooks.
//! - `skia-d3d` (`windows`): `IDXGIFactory4` + `ID3D12Device` + `IDXGISwapChain3` +
//!   `skia_safe::gpu::direct_contexts::make_d3d` + `backend_render_targets::make_d3d`.
//! - CPU (always): `CpuSkiaSurface` (`skia_safe::surfaces::raster_n32_premul`) +
//!   `SkiaCanvasRenderer`; hosts without a GPU swapchain blit its pixels (e.g. `softbuffer`).

#[cfg(any(feature = "skia-vulkan", all(feature = "skia-d3d", target_os = "windows"), test))]
pub(crate) mod async_retirement;
pub mod cpu_surface;
pub mod d3d12;
pub(crate) mod external;
pub(crate) use external as external_texture;
#[cfg(all(feature = "skia-d3d", target_os = "windows"))]
pub(crate) use external::d3d12 as external_texture_d3d12;
#[cfg(all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")))]
pub(crate) use external::metal as external_texture_metal;
#[cfg(feature = "skia-vulkan")]
pub(crate) use external::vulkan as external_texture_vulkan;
#[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
pub mod ganesh;
pub mod memory_pressure;
pub mod metal;
#[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
mod native_swapchain;
pub(crate) mod paragraph_blob;
pub(crate) mod plugin;
pub(crate) use plugin as plugin_pictures;
#[cfg(any(
    all(feature = "skia-metal", any(target_os = "macos", target_os = "ios")),
    feature = "skia-vulkan",
    all(feature = "skia-d3d", target_os = "windows"),
))]
pub(crate) mod pso;
pub(crate) mod renderer_cache;
pub mod picker;
pub(crate) mod shadow_geometry;
pub mod skia;
pub(crate) use skia::graphics as skia_graphics;
pub use skia::{primitives as skia_primitives, renderer as skia_renderer};
pub mod surface;
pub(crate) mod text_blob;
pub mod vulkan;

use std::fmt;
use std::sync::Arc;

use nativeview_abi::ColorRgba;

use crate::table_system::FramePaintLayers;
use crate::retained::CompositorScene;
use crate::table_system::SkiaTableRegistry;
use crate::DisplayList;
use nativeview_store::NodeStore;

/// Borrowed plugin context (`NodeStore` + `SkiaTableRegistry`) threaded into the Skia frame
/// presenters so `PaintOp::Plugin` nodes (`Svg`, `Canvas`, 3P) draw through the plugin picture
/// cache.
pub type SkiaPluginContext<'a> = (&'a NodeStore, &'a SkiaTableRegistry);

#[cfg(any(feature = "skia-metal", feature = "skia-vulkan", feature = "skia-d3d"))]
pub use ganesh::{GaneshPresenter, NativeSwapchain};
pub use memory_pressure::{GpuContextLossReason, MemoryPressureLevel};
pub use picker::GpuSwapchain;
pub use surface::GpuSurface;
pub use skia_renderer::{CpuSkiaSurface, GpuSurfaceBackend, RendererCacheStats, SkiaCanvasRenderer};

/// Identifies the active rendering / presentation backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GpuBackendKind {
    /// Apple Metal GPU backend (macOS / iOS).
    Metal,
    /// Direct3D 12 GPU backend (Windows).
    Direct3D12,
    /// Vulkan GPU backend (Linux / Android / Windows / MoltenVK).
    Vulkan,
    /// CPU-backed Skia raster surface (`skia_safe::surfaces::raster_n32_premul`), always compiled.
    CpuRaster,
}

impl GpuBackendKind {
    /// Returns the preferred hardware backend for the current compilation target.
    pub const fn platform_preferred() -> Self {
        if cfg!(any(target_os = "macos", target_os = "ios")) {
            Self::Metal
        } else if cfg!(target_os = "windows") {
            Self::Direct3D12
        } else if cfg!(any(target_os = "linux", target_os = "android")) {
            Self::Vulkan
        } else {
            Self::CpuRaster
        }
    }

    /// Returns `true` if this backend executes draw calls on a hardware GPU API.
    pub const fn is_hardware(self) -> bool {
        matches!(self, Self::Metal | Self::Direct3D12 | Self::Vulkan)
    }

    /// Returns `true` if this backend's Cargo feature and target OS are compiled into this binary.
    pub const fn is_compiled(self) -> bool {
        match self {
            Self::Metal => cfg!(all(
                feature = "skia-metal",
                any(target_os = "macos", target_os = "ios")
            )),
            Self::Direct3D12 => cfg!(all(feature = "skia-d3d", target_os = "windows")),
            Self::Vulkan => cfg!(feature = "skia-vulkan"),
            Self::CpuRaster => true,
        }
    }

    /// Computes the ordered backend selection priority for a requested backend and fallback policy.
    pub fn selection_priority(preferred: Self, allow_cpu_fallback: bool) -> Vec<Self> {
        let mut order = Vec::with_capacity(4);
        let push_unique = |list: &mut Vec<Self>, candidate: Self| {
            if !list.contains(&candidate) {
                list.push(candidate);
            }
        };

        if preferred.is_compiled() || !allow_cpu_fallback {
            push_unique(&mut order, preferred);
        }

        if allow_cpu_fallback {
            if preferred.is_hardware() {
                let plat = Self::platform_preferred();
                if plat.is_hardware() && plat.is_compiled() {
                    push_unique(&mut order, plat);
                }
                for hw in [Self::Metal, Self::Direct3D12, Self::Vulkan] {
                    if hw.is_compiled() {
                        push_unique(&mut order, hw);
                    }
                }
            }
            push_unique(&mut order, Self::CpuRaster);
        }

        order
    }

    /// Returns the stable kebab-case name of this backend (`"metal"`, `"d3d12"`, `"vulkan"`, `"cpu-raster"`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Metal => "metal",
            Self::Direct3D12 => "d3d12",
            Self::Vulkan => "vulkan",
            Self::CpuRaster => "cpu-raster",
        }
    }
}

impl fmt::Display for GpuBackendKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Validated physical pixel extent and HiDPI backing scale factor for a swapchain.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SwapchainExtent {
    /// Physical surface width in pixels (`> 0`).
    pub width: u32,
    /// Physical surface height in pixels (`> 0`).
    pub height: u32,
    /// Sanitized HiDPI backing scale factor (`>= 0.25`).
    pub scale_factor: f32,
}

impl SwapchainExtent {
    /// Validates physical dimensions (`width > 0 && height > 0`) and sanitizes `scale_factor`.
    pub fn new(width: u32, height: u32, scale_factor: f32) -> Result<Self, GpuSurfaceError> {
        if width == 0 || height == 0 {
            return Err(GpuSurfaceError::InvalidDimensions { width, height });
        }
        Ok(Self {
            width,
            height,
            scale_factor: sanitize_scale_factor(scale_factor),
        })
    }

    /// Logical size in device-independent points.
    pub fn logical_size(self) -> (f32, f32) {
        (
            self.width as f32 / self.scale_factor,
            self.height as f32 / self.scale_factor,
        )
    }
}

pub use nativeview_compositor::sanitize_scale as sanitize_scale_factor;

/// Configuration for creating a Skia GPU swapchain or rendering surface.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GpuSurfaceConfig {
    /// Initial physical surface width in pixels.
    pub width: u32,
    /// Initial physical surface height in pixels.
    pub height: u32,
    /// Display HiDPI scale factor.
    pub scale_factor: f32,
    /// Preferred rendering backend to try first.
    pub preferred_backend: GpuBackendKind,
    /// When `true`, automatically falls back to `CpuRaster` if a hardware GPU
    /// device or swapchain cannot be initialized on the current display/headless environment.
    pub allow_cpu_fallback: bool,
    /// Enables VSync / display-sync presentation when supported by the swapchain.
    pub vsync: bool,
    /// Requested swapchain backbuffer count (clamped to at least 2 by hardware swapchains).
    pub swapchain_image_count: u32,
}

impl Default for GpuSurfaceConfig {
    fn default() -> Self {
        Self {
            width: 800,
            height: 600,
            scale_factor: 1.0,
            preferred_backend: GpuBackendKind::platform_preferred(),
            allow_cpu_fallback: true,
            vsync: true,
            swapchain_image_count: 2,
        }
    }
}

impl GpuSurfaceConfig {
    /// Validates and returns the [`SwapchainExtent`] encoded by this configuration.
    pub fn extent(&self) -> Result<SwapchainExtent, GpuSurfaceError> {
        SwapchainExtent::new(self.width, self.height, self.scale_factor)
    }
}

/// Per-frame timing and diagnostic telemetry emitted by [`GpuFramePresenter`] / [`GpuSwapchain`].
#[derive(Debug, Clone, PartialEq)]
pub struct FrameTelemetry {
    /// Active backend that rendered and presented this frame.
    pub backend: GpuBackendKind,
    /// Monotonic 1-based frame counter for this presenter.
    pub frame_index: u64,
    /// Physical surface width in pixels for this frame.
    pub width: u32,
    /// Physical surface height in pixels for this frame.
    pub height: u32,
    /// HiDPI backing scale factor applied during this frame.
    pub scale_factor: f32,
    /// Time spent acquiring the swapchain drawable in microseconds.
    pub acquire_us: u64,
    /// Time spent recording Skia draw commands in microseconds.
    pub record_us: u64,
    /// Time spent flushing and submitting GPU work in microseconds.
    pub submit_us: u64,
    /// Time spent presenting the swapchain image in microseconds.
    pub present_us: u64,
    /// Total end-to-end frame duration in microseconds.
    pub total_us: u64,
    /// Cumulative number of swapchain recreations since creation.
    pub swapchain_recreations: u64,
    /// Optional reason CPU raster fallback was chosen instead of a hardware GPU backend.
    pub fallback_reason: Option<Arc<str>>,
}

/// Explicit state machine enforcing the `begin_frame -> render -> submit -> present` frame contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameLifecycleState {
    /// No frame is in flight; `resize` and `begin_frame` are valid.
    Idle,
    /// Drawable acquired; `render_*` is valid.
    Begun,
    /// Scene recorded into the surface; `submit_frame` is valid.
    Rendered,
    /// Commands submitted to the GPU/queue; `present_frame` is valid.
    Submitted,
}

impl FrameLifecycleState {
    /// Returns the lowercase diagnostic label for this lifecycle state.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Begun => "begun",
            Self::Rendered => "rendered",
            Self::Submitted => "submitted",
        }
    }
}

/// Errors returned while creating, resizing, rendering, submitting, or presenting a surface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GpuSurfaceError {
    /// Requested surface or swapchain dimensions were zero or overflowed bounds.
    InvalidDimensions {
        /// Requested width in pixels.
        width: u32,
        /// Requested height in pixels.
        height: u32,
    },
    /// Requested backend is not compiled or unsupported on this target.
    UnsupportedBackend(GpuBackendKind),
    /// No suitable hardware GPU adapter/device could be initialized.
    DeviceUnavailable(String),
    /// Skia failed to allocate or wrap a GPU/CPU render target surface.
    SurfaceCreationFailed(String),
    /// Native swapchain is out of date and must be resized or recreated.
    SwapchainOutOfDate(String),
    /// Native swapchain returned no drawable for this frame (transient timeout/occlusion).
    DrawableUnavailable,
    /// Flushing or submitting recorded commands to Skia/GPU failed.
    FlushFailed(String),
    /// Presenting the rendered swapchain image failed.
    PresentFailed(String),
    /// Reading back pixels from the surface into CPU memory failed.
    ReadbackFailed(String),
    /// Failed to extract a valid native `raw-window-handle` from the host window.
    WindowHandleError(String),
    /// Frame lifecycle method was called out of order.
    InvalidFrameState {
        /// Lifecycle state required by the called method.
        expected: &'static str,
        /// Actual lifecycle state at the time of the call.
        actual: &'static str,
    },
    /// Hardware GPU device, native surface, or Ganesh `DirectContext` was lost and must be
    /// evicted, torn down, and recreated cleanly.
    ContextLost {
        /// Backend whose GPU context was lost.
        backend: GpuBackendKind,
        /// Structured cause of the context loss.
        reason: GpuContextLossReason,
        /// Raw platform/driver error code (e.g. `VkResult`, `HRESULT`, `NSError.code`).
        code: i32,
        /// Human-readable diagnostic detail.
        detail: String,
    },
}

impl GpuSurfaceError {
    /// Returns `true` when this error signals an unrecoverable GPU context or device loss.
    #[inline]
    pub const fn is_context_lost(&self) -> bool {
        matches!(self, Self::ContextLost { .. })
    }

    /// Returns the structured [`GpuContextLossReason`] when `self` is [`Self::ContextLost`].
    #[inline]
    pub const fn context_loss_reason(&self) -> Option<GpuContextLossReason> {
        match self {
            Self::ContextLost { reason, .. } => Some(*reason),
            _ => None,
        }
    }

    /// Constructs a [`Self::ContextLost`] error with backend, reason, native error code, and detail.
    pub fn context_lost(
        backend: GpuBackendKind,
        reason: GpuContextLossReason,
        code: i32,
        detail: impl Into<String>,
    ) -> Self {
        Self::ContextLost {
            backend,
            reason,
            code,
            detail: detail.into(),
        }
    }
}

impl fmt::Display for GpuSurfaceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidDimensions { width, height } => {
                write!(f, "invalid Skia surface dimensions: {width}x{height}")
            }
            Self::UnsupportedBackend(kind) => {
                write!(f, "Skia GPU backend `{kind}` is not available on this host")
            }
            Self::DeviceUnavailable(msg) => {
                write!(f, "hardware GPU device unavailable: {msg}")
            }
            Self::SurfaceCreationFailed(msg) => {
                write!(f, "failed to allocate Skia surface: {msg}")
            }
            Self::SwapchainOutOfDate(msg) => {
                write!(f, "GPU swapchain out of date: {msg}")
            }
            Self::DrawableUnavailable => {
                write!(f, "GPU swapchain returned no available drawable for frame")
            }
            Self::FlushFailed(msg) => {
                write!(f, "GPU context flush/submit failed: {msg}")
            }
            Self::PresentFailed(msg) => {
                write!(f, "GPU swapchain present failed: {msg}")
            }
            Self::ReadbackFailed(msg) => {
                write!(f, "failed to read back Skia surface pixels: {msg}")
            }
            Self::WindowHandleError(msg) => {
                write!(f, "failed to extract native window handle: {msg}")
            }
            Self::InvalidFrameState { expected, actual } => {
                write!(
                    f,
                    "invalid GPU frame lifecycle transition: expected `{expected}`, got `{actual}`"
                )
            }
            Self::ContextLost {
                backend,
                reason,
                code,
                detail,
            } => {
                write!(
                    f,
                    "GPU context lost on `{backend}` ({reason}, code {code:#x}): {detail}"
                )
            }
        }
    }
}

impl std::error::Error for GpuSurfaceError {}

/// Uniform frame presentation trait implemented by every hardware GPU swapchain
/// (Metal, Vulkan, Direct3D 12) and the CPU raster `CpuSkiaSurface`.
pub trait GpuFramePresenter {
    /// Returns the active rendering backend kind for this presenter.
    fn kind(&self) -> GpuBackendKind;
    /// Returns the current physical extent and HiDPI scale factor.
    fn extent(&self) -> SwapchainExtent;
    /// Returns the current stage in the frame lifecycle state machine.
    fn lifecycle_state(&self) -> FrameLifecycleState;
    /// Returns the cumulative number of swapchain recreations performed.
    fn swapchain_recreations(&self) -> u64;
    /// Returns telemetry from the most recently presented frame, if any.
    fn last_telemetry(&self) -> Option<&FrameTelemetry>;
    /// Returns the fallback explanation if CPU raster fallback was selected.
    fn fallback_reason(&self) -> Option<&str>;

    /// Resizes the presenter to physical `(width, height)` and `scale_factor` while [`FrameLifecycleState::Idle`].
    fn resize(
        &mut self,
        width: u32,
        height: u32,
        scale_factor: f32,
    ) -> Result<(), GpuSurfaceError>;

    /// Acquires the next drawable and transitions `Idle -> Begun`.
    fn begin_frame(&mut self) -> Result<(), GpuSurfaceError>;

    /// Records a flat [`DisplayList`] (plus optional HUD banner) and transitions `Begun -> Rendered`.
    fn render_display_list(
        &mut self,
        display_list: &DisplayList,
        scale_factor: f32,
        clear_color: ColorRgba,
        hud_banner: Option<&str>,
    ) -> Result<(), GpuSurfaceError>;

    /// Records a flat [`DisplayList`] with optional capability plugins and transitions `Begun -> Rendered`.
    fn render_display_list_with_plugins(
        &mut self,
        display_list: &DisplayList,
        scale_factor: f32,
        clear_color: ColorRgba,
        hud_banner: Option<&str>,
        _plugins: Option<SkiaPluginContext<'_>>,
    ) -> Result<(), GpuSurfaceError> {
        self.render_display_list(display_list, scale_factor, clear_color, hud_banner)
    }

    /// Records a retained [`CompositorScene`] plus post-scene [`FramePaintLayers`] and optional plugins (`Begun -> Rendered`).
    fn render_scene_with_debug_overlays(
        &mut self,
        scene: &CompositorScene,
        scale_factor: f32,
        clear_color: ColorRgba,
        overlays: FramePaintLayers<'_>,
        plugins: Option<SkiaPluginContext<'_>>,
    ) -> Result<(), GpuSurfaceError>;

    /// Records a retained [`CompositorScene`] with an optional HUD banner and capability plugins (`Begun -> Rendered`).
    fn render_scene_with_plugins(
        &mut self,
        scene: &CompositorScene,
        scale_factor: f32,
        clear_color: ColorRgba,
        hud_banner: Option<&str>,
        plugins: Option<SkiaPluginContext<'_>>,
    ) -> Result<(), GpuSurfaceError> {
        self.render_scene_with_debug_overlays(
            scene,
            scale_factor,
            clear_color,
            FramePaintLayers::hud(hud_banner),
            plugins,
        )
    }

    /// Flushes and submits recorded Skia draw commands (`Rendered -> Submitted`).
    fn submit_frame(&mut self) -> Result<(), GpuSurfaceError>;

    /// Presents the submitted drawable and returns per-frame [`FrameTelemetry`] (`Submitted -> Idle`).
    fn present_frame(&mut self) -> Result<FrameTelemetry, GpuSurfaceError>;

    /// Aborts any in-progress frame and resets the lifecycle back to [`FrameLifecycleState::Idle`].
    fn abort_frame(&mut self);

    /// Returns `true` when the underlying GPU context, device, or surface is lost.
    fn is_context_lost(&mut self) -> bool {
        false
    }

    /// Evicts GPU-backed renderer caches strictly before marking the swapchain lost and abandoning
    /// its `DirectContext` so subsequent drops never block on a dead GPU.
    fn evict_and_abandon_for_loss(&mut self, _reason: GpuContextLossReason) {}

    /// Releases deferred or all GPU-resident resources in response to OS memory pressure or occlusion.
    fn trim_gpu_memory(&mut self, _level: MemoryPressureLevel) {}

    /// Executes a complete `begin -> render_display_list -> submit -> present` frame without plugins.
    fn execute_frame(
        &mut self,
        display_list: &DisplayList,
        scale_factor: f32,
        clear_color: ColorRgba,
        hud_banner: Option<&str>,
    ) -> Result<FrameTelemetry, GpuSurfaceError> {
        self.execute_frame_with_plugins(display_list, scale_factor, clear_color, hud_banner, None)
    }

    /// Executes a complete `begin -> render_display_list_with_plugins -> submit -> present` frame.
    fn execute_frame_with_plugins(
        &mut self,
        display_list: &DisplayList,
        scale_factor: f32,
        clear_color: ColorRgba,
        hud_banner: Option<&str>,
        plugins: Option<SkiaPluginContext<'_>>,
    ) -> Result<FrameTelemetry, GpuSurfaceError> {
        execute_presenter_frame(self, |p| {
            p.render_display_list_with_plugins(
                display_list,
                scale_factor,
                clear_color,
                hud_banner,
                plugins,
            )
        })
    }

    /// Executes a complete `begin -> render_scene_with_debug_overlays -> submit -> present` frame.
    fn execute_scene_with_debug_overlays(
        &mut self,
        scene: &CompositorScene,
        scale_factor: f32,
        clear_color: ColorRgba,
        overlays: FramePaintLayers<'_>,
        plugins: Option<SkiaPluginContext<'_>>,
    ) -> Result<FrameTelemetry, GpuSurfaceError> {
        execute_presenter_frame(self, |p| {
            p.render_scene_with_debug_overlays(scene, scale_factor, clear_color, overlays, plugins)
        })
    }

    /// Executes a complete `begin -> render_scene_with_plugins -> submit -> present` frame.
    fn execute_scene_with_plugins(
        &mut self,
        scene: &CompositorScene,
        scale_factor: f32,
        clear_color: ColorRgba,
        hud_banner: Option<&str>,
        plugins: Option<SkiaPluginContext<'_>>,
    ) -> Result<FrameTelemetry, GpuSurfaceError> {
        self.execute_scene_with_debug_overlays(
            scene,
            scale_factor,
            clear_color,
            FramePaintLayers::hud(hud_banner),
            plugins,
        )
    }
}

/// Executes `begin_frame -> render -> submit_frame -> present_frame`, aborting on error.
fn execute_presenter_frame<P: GpuFramePresenter + ?Sized>(
    presenter: &mut P,
    render: impl FnOnce(&mut P) -> Result<(), GpuSurfaceError>,
) -> Result<FrameTelemetry, GpuSurfaceError> {
    presenter.begin_frame()?;
    if let Err(err) = render(presenter) {
        presenter.abort_frame();
        return Err(err);
    }
    if let Err(err) = presenter.submit_frame() {
        presenter.abort_frame();
        return Err(err);
    }
    match presenter.present_frame() {
        Ok(telemetry) => Ok(telemetry),
        Err(err) => {
            presenter.abort_frame();
            Err(err)
        }
    }
}

/// Validates `Rendered -> Submitted`, runs `submit`, and records submit timing in microseconds.
pub(super) fn run_submit_stage(
    state: &mut FrameLifecycleState,
    submit_us: &mut u64,
    submit: impl FnOnce() -> Result<(), GpuSurfaceError>,
) -> Result<(), GpuSurfaceError> {
    if *state != FrameLifecycleState::Rendered {
        return Err(GpuSurfaceError::InvalidFrameState {
            expected: FrameLifecycleState::Rendered.as_str(),
            actual: state.as_str(),
        });
    }
    let t0 = std::time::Instant::now();
    submit()?;
    *submit_us = t0.elapsed().as_micros() as u64;
    *state = FrameLifecycleState::Submitted;
    Ok(())
}

#[cfg(test)]
mod context_loss_unit_tests;
#[cfg(test)]
mod shadow_nine_slice_tests;
#[cfg(test)]
mod tests;
