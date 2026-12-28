//! Apple Metal device/queue/`DirectContext` creation and `CAMetalLayer` attachment helpers
//! (`--features skia-metal`).

use nativeview_abi::ColorRgba;
use objc2::{
    rc::{autoreleasepool, Retained},
    runtime::ProtocolObject,
};
use objc2_core_foundation::CGSize;
use std::ptr::NonNull;
use std::sync::Mutex;

use block2::RcBlock;
use objc2_metal::{
    MTLCommandBuffer, MTLCommandBufferStatus, MTLCommandQueue, MTLCreateSystemDefaultDevice,
    MTLDevice, MTLPixelFormat,
};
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

pub(super) fn create_metal_context_for_window() -> Result<MetalContextInit, GpuSurfaceError> {
    let mut ctx = create_metal_context_cold()?;
    // Warm only Frame-1 critical primitives (solid rect/rrect/drrect/stroke); heavier shaders
    // (blur, mipmaps, gradients, save_layer) defer until after Frame 1 is presented.
    crate::gpu::pso::maybe_warmup_critical_ui_pipelines(&mut ctx.2);
    Ok(ctx)
}

pub(super) fn create_metal_context_for_offscreen() -> Result<MetalContextInit, GpuSurfaceError> {
    // Offscreen contexts (e.g. headless `--screenshot`) rely on the persistent shader cache and
    // compile only the shaders the scene actually draws (zero speculative warmup stall).
    create_metal_context_cold()
}

#[cfg(test)]
pub(super) fn create_metal_context_with_warmup(
    warmup: bool,
) -> Result<MetalContextInit, GpuSurfaceError> {
    let mut ctx = create_metal_context_cold()?;
    if warmup {
        crate::gpu::pso::warmup_ui_pipelines(&mut ctx.2);
    }
    Ok(ctx)
}

#[cfg(test)]
pub(super) fn create_metal_context_with_options(
    opts: skia_safe::gpu::ContextOptions,
) -> Result<MetalContextInit, GpuSurfaceError> {
    create_metal_context_with_custom_opts(Some(opts))
}

fn create_metal_context_cold() -> Result<MetalContextInit, GpuSurfaceError> {
    create_metal_context_with_custom_opts(None)
}

fn create_metal_context_with_custom_opts(
    explicit_opts: Option<skia_safe::gpu::ContextOptions>,
) -> Result<MetalContextInit, GpuSurfaceError> {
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
    let opts = explicit_opts.unwrap_or_else(|| {
        let device_name = device.name().to_string();
        crate::gpu::pso::tuned_context_options_for_device("metal", &device_name)
    });
    let direct_context = direct_contexts::make_metal(&backend, &opts).ok_or_else(|| {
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
    overlays: crate::FramePaintLayers<'_>,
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
    let mut layer_ctx = crate::LayerPaintCtx::new_gpu(canvas, scale_factor, renderer, None, Some(direct_context));
    for layer in overlays.layers {
        layer.paint_with_ctx(&mut layer_ctx);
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

pub(super) type MtlCmdBuf = Retained<ProtocolObject<dyn MTLCommandBuffer>>;

pub(super) type GpuDropToken = Box<dyn std::any::Any + Send>;

/// Detaches a `CAMetalLayer` from its host `NSView` / superlayer safely on swapchain teardown.
pub(super) fn detach_metal_layer(
    layer: &CAMetalLayer,
    #[cfg(target_os = "macos")] ns_view: &mut Option<Retained<NSView>>,
) {
    layer.setDevice(None);
    #[cfg(target_os = "macos")]
    if let Some(view) = ns_view.take()
        && objc2::MainThreadMarker::new().is_some()
    {
        let our = std::ptr::from_ref(layer).cast::<std::ffi::c_void>();
        if view.layer().is_some_and(|cur| Retained::as_ptr(&cur).cast::<std::ffi::c_void>() == our) {
            view.setLayer(None);
            view.setWantsLayer(false);
        }
    }
    #[cfg(target_os = "ios")]
    layer.removeFromSuperlayer();
}

/// Commits a Metal command buffer on `queue` (optionally presenting `drawable`) and attaches
/// `retired` to `MTLCommandBuffer::addCompletedHandler` so GPU leases drop on completion.
pub(super) fn commit_cmd_buf_with_retired(
    queue: &ProtocolObject<dyn MTLCommandQueue>,
    drawable: Option<&Retained<ProtocolObject<dyn CAMetalDrawable>>>,
    retired: Vec<GpuDropToken>,
) -> Result<MtlCmdBuf, GpuSurfaceError> {
    autoreleasepool(|_| {
        let cmd_buf = queue.commandBuffer().ok_or_else(|| {
            GpuSurfaceError::PresentFailed("MTLCommandQueue::commandBuffer returned None".into())
        })?;
        if let Some(d) = drawable {
            let mtl_d: Retained<ProtocolObject<dyn objc2_metal::MTLDrawable>> = d.into();
            cmd_buf.presentDrawable(&mtl_d);
        }
        if !retired.is_empty() {
            let pending = Mutex::new(retired);
            let block = RcBlock::new(move |_cb: NonNull<ProtocolObject<dyn MTLCommandBuffer>>| {
                drop(std::mem::take(&mut *pending.lock().unwrap_or_else(|e| e.into_inner())));
            });
            // SAFETY: `RcBlock::as_ptr` is a valid Objective-C block copied by Metal before return.
            unsafe { cmd_buf.addCompletedHandler(RcBlock::as_ptr(&block)) };
        }
        cmd_buf.commit();
        Ok(cmd_buf)
    })
}

pub(super) trait CmdBufState {
    fn is_completed(&self) -> bool;
    fn is_error(&self) -> bool;
    fn wait_completed(&self);
}

impl CmdBufState for MtlCmdBuf {
    #[inline] fn is_completed(&self) -> bool { self.status() == MTLCommandBufferStatus::Completed }
    #[inline] fn is_error(&self) -> bool { self.status() == MTLCommandBufferStatus::Error }
    #[inline] fn wait_completed(&self) { self.waitUntilCompleted(); }
}

/// Strictly-ordered 3-slot FIFO in-flight command-buffer ring tracking monotonic GPU tickets.
/// Active slots occupy `slots[0..len]` in strictly ascending ticket order (`slots[0]` is oldest).
pub(super) struct PendingCmdRing<B = MtlCmdBuf> {
    slots: [Option<(u64, B)>; 3],
    len: usize,
    next_ticket: u64,
    completed_ticket: u64,
}

impl<B: CmdBufState> PendingCmdRing<B> {
    pub(super) fn new() -> Self {
        Self { slots: [None, None, None], len: 0, next_ticket: 1, completed_ticket: 0 }
    }

    pub(super) fn clear(&mut self) {
        self.slots = [None, None, None];
        self.len = 0;
    }

    #[inline] pub(super) fn current_ticket(&self) -> u64 { self.next_ticket }
    #[inline] pub(super) fn completed_ticket(&self) -> u64 { self.completed_ticket }

    pub(super) fn mark_sync_completed(&mut self) {
        self.completed_ticket = self.next_ticket;
        self.next_ticket = self.next_ticket.saturating_add(1);
    }

    fn refresh_completed(&mut self) {
        let done = self.slots[0]
            .as_ref()
            .map_or(self.next_ticket.saturating_sub(1), |(t, _)| t.saturating_sub(1));
        self.completed_ticket = self.completed_ticket.max(done);
    }

    /// Polls all in-flight slots in FIFO order, preserving ascending ticket order when clearing.
    pub(super) fn poll(&mut self) -> Option<B> {
        let mut write = 0usize;
        let mut err: Option<B> = None;
        for read in 0..self.len {
            let Some((ticket, cb)) = self.slots[read].take() else { continue };
            if err.is_none() && cb.is_error() {
                err = Some(cb);
            } else if !cb.is_completed() {
                self.slots[write] = Some((ticket, cb));
                write += 1;
            }
        }
        self.len = write;
        self.refresh_completed();
        err
    }

    /// Appends `cmd_buf` at the tail, strictly evicting `slots[0]` (the oldest ticket) when full.
    pub(super) fn push(&mut self, cmd_buf: B) -> Option<B> {
        let ticket = self.next_ticket;
        self.next_ticket = ticket.saturating_add(1);
        let mut err: Option<B> = None;
        if self.len == 3 {
            if let Some((_, evicted)) = self.slots[0].take() {
                if !evicted.is_completed() && !evicted.is_error() {
                    evicted.wait_completed();
                }
                if evicted.is_error() {
                    err = Some(evicted);
                }
            }
            self.slots[0] = self.slots[1].take();
            self.slots[1] = self.slots[2].take();
            self.len = 2;
        }
        self.slots[self.len] = Some((ticket, cmd_buf));
        self.len += 1;
        self.refresh_completed();
        err
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;

    use super::{CmdBufState, PendingCmdRing};

    #[derive(Clone)]
    struct MockCmdBuf {
        id: u64,
        completed: Arc<AtomicBool>,
        errored: Arc<AtomicBool>,
        waits: Arc<AtomicUsize>,
    }

    impl MockCmdBuf {
        fn new(id: u64) -> Self {
            Self {
                id,
                completed: Arc::new(AtomicBool::new(false)),
                errored: Arc::new(AtomicBool::new(false)),
                waits: Arc::new(AtomicUsize::new(0)),
            }
        }
    }

    impl CmdBufState for MockCmdBuf {
        fn is_completed(&self) -> bool { self.completed.load(Ordering::Acquire) }
        fn is_error(&self) -> bool { self.errored.load(Ordering::Acquire) }
        fn wait_completed(&self) {
            self.waits.fetch_add(1, Ordering::AcqRel);
            self.completed.store(true, Ordering::Release);
        }
    }

    #[test]
    fn pending_cmd_ring_preserves_strict_fifo_eviction_across_out_of_order_holes() {
        let mut ring = PendingCmdRing::new();
        let b1 = MockCmdBuf::new(1);
        let b2 = MockCmdBuf::new(2);
        let b3 = MockCmdBuf::new(3);
        let b4 = MockCmdBuf::new(4);
        let b5 = MockCmdBuf::new(5);

        assert!(ring.push(b1.clone()).is_none());
        assert!(ring.push(b2.clone()).is_none());
        assert!(ring.push(b3.clone()).is_none());
        assert_eq!(ring.completed_ticket(), 0);

        // Complete slot 0 (ticket 1) -> hole cleared, tickets [2, 3] stay in ascending order.
        b1.completed.store(true, Ordering::Release);
        assert!(ring.poll().is_none());
        assert_eq!(ring.completed_ticket(), 1);

        // Push ticket 4 -> ring holds [2, 3, 4].
        assert!(ring.push(b4.clone()).is_none());
        assert_eq!(ring.completed_ticket(), 1);

        // Push ticket 5 -> MUST evict oldest ticket 2 (waiting on b2, NOT b4/b5!).
        assert!(ring.push(b5.clone()).is_none());
        assert_eq!(b2.waits.load(Ordering::Acquire), 1, "oldest ticket 2 must be waited & evicted");
        assert_eq!(b3.waits.load(Ordering::Acquire), 0);
        assert_eq!(b4.waits.load(Ordering::Acquire), 0);
        assert_eq!(b5.waits.load(Ordering::Acquire), 0);
        assert_eq!(ring.completed_ticket(), 2, "completed ticket advances to evicted ticket 2");

        // Complete b4 out-of-order while b3 is still pending -> completed_ticket stays 2!
        b4.completed.store(true, Ordering::Release);
        assert!(ring.poll().is_none());
        assert_eq!(ring.completed_ticket(), 2);

        // Complete b3 and b5 -> completed_ticket catches up to 5!
        b3.completed.store(true, Ordering::Release);
        b5.completed.store(true, Ordering::Release);
        assert!(ring.poll().is_none());
        assert_eq!(ring.completed_ticket(), 5);
    }

    #[test]
    fn pending_cmd_ring_propagates_errors_on_poll_and_eviction() {
        let mut ring = PendingCmdRing::new();
        let b1 = MockCmdBuf::new(1);
        let b2 = MockCmdBuf::new(2);
        let b3 = MockCmdBuf::new(3);
        let b4 = MockCmdBuf::new(4);

        b1.errored.store(true, Ordering::Release);
        assert!(ring.push(b1).is_none());
        assert!(ring.push(b2.clone()).is_none());
        assert!(ring.push(b3).is_none());
        // Pushing 4th evicts errored oldest slot (b1) without blocking and returns it.
        let evicted = ring.push(b4).expect("errored eviction returned");
        assert_eq!(evicted.id, 1);
        assert_eq!(evicted.waits.load(Ordering::Acquire), 0);

        // Marking b2 errored is surfaced on poll().
        b2.errored.store(true, Ordering::Release);
        let polled = ring.poll().expect("errored poll returned");
        assert_eq!(polled.id, 2);
    }
}
