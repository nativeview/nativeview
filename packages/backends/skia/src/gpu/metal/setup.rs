//! Apple Metal device/queue/`DirectContext` creation and `CAMetalLayer` attachment helpers
//! (`--features skia-metal`).

use nve_abi::ColorRgba;
use objc2::{
    rc::{autoreleasepool, Retained},
    runtime::ProtocolObject,
};
use objc2_core_foundation::CGSize;
use objc2_metal::{MTLCommandQueue, MTLCreateSystemDefaultDevice, MTLDevice, MTLPixelFormat};
use objc2_quartz_core::{CAMetalDrawable, CAMetalLayer};
use raw_window_handle::RawWindowHandle;
use skia_safe::{
    gpu::{
        backend_render_targets, direct_contexts, mtl, surfaces, DirectContext, SurfaceOrigin,
        SyncCpu,
    },
    ColorType, Surface,
};

#[cfg(target_os = "macos")]
use objc2_app_kit::NSView;
#[cfg(target_os = "ios")]
use objc2_ui_kit::UIView;

use super::MetalSwapchainConfig;
use crate::gpu::skia_renderer::{to_skia_color, SkiaCanvasRenderer};
use crate::gpu::GpuSurfaceError;
use crate::DisplayList;

pub(super) type MetalContextInit = (
    Retained<ProtocolObject<dyn MTLDevice>>,
    Retained<ProtocolObject<dyn MTLCommandQueue>>,
    DirectContext,
);

#[cfg(target_os = "macos")]
pub(super) type AttachedMetalLayer = (Retained<CAMetalLayer>, Option<Retained<NSView>>);
#[cfg(target_os = "ios")]
pub(super) type AttachedMetalLayer = Retained<CAMetalLayer>;

pub(super) fn create_metal_context() -> Result<MetalContextInit, GpuSurfaceError> {
    let device = MTLCreateSystemDefaultDevice().ok_or_else(|| {
        GpuSurfaceError::DeviceUnavailable(
            "MTLCreateSystemDefaultDevice returned None".to_string(),
        )
    })?;
    let command_queue = device.newCommandQueue().ok_or_else(|| {
        GpuSurfaceError::DeviceUnavailable("MTLDevice::newCommandQueue returned None".to_string())
    })?;
    // SAFETY: `device` and `command_queue` are valid retained Metal objects kept alive in `MetalNativeSwapchain`.
    let backend = unsafe {
        mtl::BackendContext::new(
            Retained::as_ptr(&device) as mtl::Handle,
            Retained::as_ptr(&command_queue) as mtl::Handle,
        )
    };
    let direct_context = direct_contexts::make_metal(&backend, None).ok_or_else(|| {
        GpuSurfaceError::SurfaceCreationFailed(
            "skia_safe::gpu::direct_contexts::make_metal returned None".to_string(),
        )
    })?;
    Ok((device, command_queue, direct_context))
}

pub(super) fn create_and_attach_metal_layer(
    device: &ProtocolObject<dyn MTLDevice>,
    raw_handle: RawWindowHandle,
    cfg: MetalSwapchainConfig,
) -> Result<AttachedMetalLayer, GpuSurfaceError> {
    let layer = CAMetalLayer::new();
    layer.setDevice(Some(device));
    layer.setPixelFormat(MTLPixelFormat::BGRA8Unorm);
    layer.setPresentsWithTransaction(cfg.presents_with_transaction);
    // Required so Skia blend modes & readbacks can sample from the drawable texture.
    layer.setFramebufferOnly(false);
    layer.setContentsScale(cfg.extent.scale_factor as f64);
    layer.setDrawableSize(CGSize::new(
        cfg.extent.width as f64,
        cfg.extent.height as f64,
    ));
    #[cfg(target_os = "macos")]
    {
        layer.setDisplaySyncEnabled(cfg.vsync);
        layer.setMaximumDrawableCount(cfg.maximum_drawable_count as usize);
    }

    match raw_handle {
        #[cfg(target_os = "macos")]
        RawWindowHandle::AppKit(appkit) => {
            let view_ptr = appkit.ns_view.as_ptr() as *mut NSView;
            // SAFETY: Caller supplies a valid main-thread AppKit `NSView*` raw window handle.
            // Retaining `NSView` eliminates any UAF if a caller drops the window before
            // `MetalSwapchain` (zero retain cycle: `NSView` retains `CAMetalLayer`, not us).
            let view = unsafe { Retained::retain(view_ptr) }.ok_or_else(|| {
                GpuSurfaceError::WindowHandleError("AppKit ns_view pointer is null".to_string())
            })?;
            view.setWantsLayer(true);
            view.setLayer(Some(&layer.clone().into_super()));
            Ok((layer, Some(view)))
        }
        #[cfg(target_os = "ios")]
        RawWindowHandle::UiKit(uikit) => {
            let view_ptr = uikit.ui_view.as_ptr() as *mut UIView;
            // SAFETY: Caller supplies a valid main-thread UiKit `UIView*` raw window handle.
            let view = unsafe { view_ptr.as_ref() }.ok_or_else(|| {
                GpuSurfaceError::WindowHandleError("UiKit ui_view pointer is null".to_string())
            })?;
            layer.setFrame(view.layer().frame());
            view.layer().addSublayer(&layer);
            Ok(layer)
        }
        other => Err(GpuSurfaceError::WindowHandleError(format!(
            "unsupported RawWindowHandle for Metal: {other:?}"
        ))),
    }
}

pub(super) fn acquire_metal_drawable_surface(
    layer: &CAMetalLayer,
    direct_context: &mut DirectContext,
) -> Result<(Retained<ProtocolObject<dyn CAMetalDrawable>>, Surface), GpuSurfaceError> {
    autoreleasepool(|_| {
        let Some(drawable) = layer.nextDrawable() else {
            return Err(GpuSurfaceError::DrawableUnavailable);
        };
        let drawable_size = layer.drawableSize();
        let w = (drawable_size.width.round() as i32).max(1);
        let h = (drawable_size.height.round() as i32).max(1);
        let texture = drawable.texture();
        // SAFETY: `drawable` retains `texture` for the lifetime of the wrapped surface.
        let texture_info =
            unsafe { mtl::TextureInfo::new(Retained::as_ptr(&texture) as mtl::Handle) };
        let backend_rt = backend_render_targets::make_mtl((w, h), &texture_info);
        let surface = surfaces::wrap_backend_render_target(
            direct_context,
            &backend_rt,
            SurfaceOrigin::TopLeft,
            ColorType::BGRA8888,
            None,
            None,
        )
        .ok_or_else(|| {
            GpuSurfaceError::SurfaceCreationFailed(
                "wrap_backend_render_target returned None for CAMetalDrawable".to_string(),
            )
        })?;
        Ok((drawable, surface))
    })
}

/// Renders a [`DisplayList`] with optional overlays into a host-managed `MTKView*`.
/// Returns `Ok(true)` when the `DirectContext` became abandoned during flush so the caller
/// can invoke `evict_and_abandon_for_loss`.
///
/// # Safety
/// `mtk_view` must be a valid, live `MTKView*` pointer on the main thread.
pub(super) unsafe fn render_mtk_view_with_overlays(
    direct_context: &mut DirectContext,
    renderer: &mut SkiaCanvasRenderer,
    mtk_view: mtl::Handle,
    display_list: &DisplayList,
    scale_factor: f32,
    clear_color: ColorRgba,
    overlays: crate::inspector::FrameDebugOverlays<'_>,
) -> Result<bool, GpuSurfaceError> {
    if mtk_view.is_null() {
        return Err(GpuSurfaceError::SurfaceCreationFailed(
            "MTKView pointer is null".to_string(),
        ));
    }
    // SAFETY: Non-null `mtk_view` checked above; caller guarantees a valid live `MTKView*` on the main thread.
    let mut surface = unsafe {
        surfaces::wrap_mtk_view(
            direct_context,
            mtk_view,
            SurfaceOrigin::TopLeft,
            None,
            ColorType::BGRA8888,
            None,
            None,
        )
    }
    .ok_or_else(|| {
        GpuSurfaceError::SurfaceCreationFailed("wrap_mtk_view returned None".to_string())
    })?;
    let canvas = surface.canvas();
    canvas.clear(to_skia_color(clear_color));
    renderer.paint_display_list_with_gpu_context(
        display_list,
        canvas,
        scale_factor,
        None,
        Some(direct_context),
    );
    if let Some(inspector) = overlays.inspector {
        renderer.paint_inspector_overlays(canvas, scale_factor, inspector);
    }
    if let Some(ghost) = overlays.drag_ghost {
        renderer.paint_inspector_overlays(canvas, scale_factor, ghost);
    }
    if let Some(banner) = overlays.hud_banner {
        renderer.paint_hud_banner(canvas, scale_factor, banner);
    }
    if let Err(e) = direct_context.flush_and_submit_surface(&mut surface, SyncCpu::No) {
        drop(surface);
        if direct_context.abandoned() {
            return Ok(true);
        }
        return Err(GpuSurfaceError::FlushFailed(e.to_string()));
    }
    Ok(false)
}
