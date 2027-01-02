//! Multi-window helper primitives for `hosts/skia-shell`:
//! - [`HostWakeEvent`] (including `WindowCommand`, OS wake, and memory pressure)
//! - [`SurfaceWindow`] owning per-window `presenter`, `a11y_adapter`, `winit::Window`,
//!   `DesktopSession`, and bounded GPU recovery state in strict drop order
//!   (`[INV:gpu-context-loss-drop-order]`).

use std::any::Any;
use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::Instant;

use nativeview_abi::SurfaceId;
use nativeview_backend_skia::gpu::{
    FrameTelemetry, GpuBackendKind, GpuContextLossReason, GpuFramePresenter, GpuSurfaceConfig,
    GpuSurfaceError, GpuSwapchain, MemoryPressureLevel, SkiaCanvasRenderer,
};
use nativeview_backend_skia::CursorKind;
use nativeview_engine::{LayoutRect, TickDemand};
use nativeview_interop::{WindowDescriptor, WindowFlags, WindowState};
use softbuffer::{Context, Surface};
use winit::dpi::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize};
use winit::keyboard::ModifiersState;
use winit::window::{Cursor, Fullscreen, Window, WindowAttributes, WindowId, WindowLevel};

pub use crate::pointer::helpers::cursor_kind_to_winit;

use crate::a11y::A11yWindowAdapter;
use crate::host_bridge::DesktopSceneCommand;
use crate::recovery::PresenterRecoveryState;
use crate::session::DesktopSession;
use crate::vsync::WindowVsyncPacer;
use crate::{DesktopApp, DesktopHostError};

/// Cross-thread event loop wake signals for [`crate::DesktopWindowHost`].
#[derive(Debug)]
pub enum HostWakeEvent {
    /// Incoming Tier-1/Tier-2 hot-reload message arrived from `nv dev`.
    HotReload,
    /// Remote paired `nv pair` frame arrived over WebSocket.
    RemoteFrame,
    /// Hosted app or async host completion requested a frame pump.
    AppWake,
    /// Window or scene lifecycle command dispatched by the host bridge.
    SceneCommand(Box<DesktopSceneCommand>),
    /// Debug overlay flags updated via `METHOD_WINDOW_SET_INSPECTOR`.
    SetDebugOverlay {
        /// Owner tag of the requesting app slot (`0` for broadcast).
        owner_tag: u64,
        /// Explicit overlay flag bits, or `None` to toggle.
        flags: Option<u8>,
    },
    /// Asynchronous OS accessibility event routed to a specific window.
    A11y {
        /// Target `winit` window identifier.
        window_id: WindowId,
        /// Opaque adapter-specific event payload.
        payload: Box<dyn Any + Send>,
    },
    /// Host OS resumed from sleep/hibernate.
    SystemWake,
    /// Host OS signaled memory pressure at the given severity level.
    MemoryPressure(MemoryPressureLevel),
    /// Direct-paint plugin invalidated one or more nodes asynchronously.
    PluginInvalidated,
    /// Live external texture source (camera/video) published a new frame.
    ExternalFrame,
    /// Display-link or vblank tick fired for `WindowId`.
    VsyncTick(WindowId),
    /// Soft/touch keyboard occlusion geometry changed for `window_id` (Win32 `IInputPane`).
    KeyboardInsets {
        /// Target winit window receiving the updated touch-keyboard occlusion.
        window_id: WindowId,
        /// Canonical bottom-docked keyboard occlusion geometry in client DIPs.
        insets: nativeview_abi::KeyboardInsets,
    },
    /// OS window visibility, miniaturization, or active-Space state changed (macOS AppKit).
    WindowVisibilityChanged,
}

/// Optional callback invoked before closing a surface; returning `false` vetoes the close.
pub type CloseVetoHandler = Box<dyn FnMut(SurfaceId) -> bool>;
/// Factory instantiating secondary surface apps (`(surface_id, surface_key, initial_props)`).
pub type SecondaryAppFactory<A> =
    Box<dyn FnMut(SurfaceId, &str, &[u8]) -> Result<A, DesktopHostError>>;

pub(crate) enum WindowPresenter {
    Hardware(GpuSwapchain),
    #[cfg(target_os = "macos")]
    IoSurface {
        presenter: Box<crate::iosurface_presenter::IoSurfacePresenter>,
        renderer: Box<SkiaCanvasRenderer>,
        fallback_reason: Option<Arc<str>>,
    },
    Softbuffer {
        _context: Context<Arc<Window>>,
        surface: Surface<Arc<Window>, Arc<Window>>,
        renderer: Box<SkiaCanvasRenderer>,
        fallback_reason: Option<Arc<str>>,
    },
    /// No active presenter (suspended on backgrounding or awaiting bounded GPU recovery backoff).
    Vacant,
}

impl WindowPresenter {
    /// Returns `true` when this window presents through a CPU backing store (`IOSurface` /
    /// `Softbuffer`) that cannot stall in `CAMetalLayer::nextDrawable` or trip `SurfaceLost`.
    #[inline]
    pub(crate) const fn is_cpu(&self) -> bool {
        #[cfg(target_os = "macos")]
        {
            matches!(self, Self::IoSurface { .. } | Self::Softbuffer { .. })
        }
        #[cfg(not(target_os = "macos"))]
        {
            matches!(self, Self::Softbuffer { .. })
        }
    }
}

#[cfg(target_os = "macos")]
#[inline]
fn window_is_on_active_space(window: &Window) -> bool {
    objc2::rc::autoreleasepool(|_| {
        crate::macos_fast_launch::ns_window_obj(window)
            .is_some_and(|ns_win| ns_win.isOnActiveSpace())
    })
}

#[cfg(not(target_os = "macos"))]
#[inline]
fn window_is_on_active_space(_window: &Window) -> bool {
    false
}

/// Per-OS-window state managed by [`crate::DesktopWindowHost`].
pub struct SurfaceWindow<A: DesktopApp> {
    // Drop order invariant [INV:gpu-context-loss-drop-order]: GPU swapchain (`presenter`),
    // accessibility adapter (`a11y_adapter`), and per-window display link (`vsync_pacer`) MUST
    // drop strictly BEFORE `window` so Metal `CAMetalLayer`, Vulkan `VkSurfaceKHR`, DXGI
    // `IDXGISwapChain3`, AccessKit hooks, and `NSWindow`-bound `CADisplayLink` are always torn
    // down while the native OS window handle is still alive.
    pub(crate) presenter: WindowPresenter,
    pub(crate) a11y_adapter: Box<dyn A11yWindowAdapter>,
    pub(crate) vsync_pacer: WindowVsyncPacer,
    pub(crate) _input_pane_guard: Option<Box<dyn Any>>,
    pub(crate) window: Arc<Window>,
    pub(crate) session: DesktopSession<A>,
    pub(crate) recovery: PresenterRecoveryState,
    pub(crate) occluded: bool,
    pub(crate) hibernated: bool,
    pub(crate) scale_reconcile: crate::physical_size::ScaleReconcile,
    pub(crate) surface_id: SurfaceId,
    pub(crate) base_title: String,
    pub(crate) modifiers: ModifiersState,
    pub(crate) ime_allowed: bool,
    pub(crate) last_ime_cursor_rect: Option<LayoutRect>,
    pub(crate) last_cursor: CursorKind,
    pub(crate) last_display_corners: Option<nativeview_abi::DisplayCornerRadii>,
    pub(crate) last_telemetry: Option<FrameTelemetry>,
    pub(crate) a11y_synced_store_gen: u32,
    pub(crate) redraw_pending: bool,
    pub(crate) deferred_redraw: bool,
    pub(crate) tick_demand: TickDemand,
    pub(crate) next_tick_deadline: Option<Instant>,
    pub(crate) last_frame_time: Option<Instant>,
    pub(crate) clock_origin: Instant,
    pub(crate) pending_input: crate::scroll_input::PendingWindowInput,
    pub(crate) transient_flyout: bool,
}

impl<A: DesktopApp> SurfaceWindow<A> {
    // AppKit reports a covered window as occluded even while its CPU backing store is
    // visible to window capture on the active Space. Pause vsync, keep hardware Metal
    // swapchains gated while occluded (avoiding 1s nextDrawable stalls and false SurfaceLost),
    // and still present explicit invalidations for active-Space CPU presenters.
    pub(crate) fn can_present(&self) -> bool {
        !self.hibernated
            && !self.recovery.suspended
            && crate::vsync::drawable(self.occluded, self.presenter.is_cpu(), || {
                self.window.is_visible() == Some(true)
                    && self.window.is_minimized() == Some(false)
                    && window_is_on_active_space(&self.window)
            })
    }

    /// Coalesce explicit invalidations until winit delivers the next redraw, or defer damage
    /// while `!can_present()` so becoming presentable again (even behind another window) repaints.
    #[inline]
    pub(crate) fn request_redraw(&mut self) {
        if crate::vsync::request_redraw_gate(
            self.can_present(),
            &mut self.redraw_pending,
            &mut self.deferred_redraw,
        ) {
            self.window.request_redraw();
        }
    }

    /// Records explicit damage deferred while `!can_present()` without scheduling a redraw yet.
    #[inline]
    pub(crate) fn mark_deferred_redraw(&mut self) {
        self.deferred_redraw = true;
    }

    /// Schedules a single redraw if explicit damage was deferred while `!can_present()`.
    #[inline]
    pub(crate) fn flush_deferred_redraw(&mut self) {
        if crate::vsync::flush_deferred_redraw_gate(
            self.can_present(),
            &mut self.redraw_pending,
            &mut self.deferred_redraw,
        ) {
            self.window.request_redraw();
        }
    }

    /// Returns the active [`GpuBackendKind`] currently presenting for this window.
    pub fn active_backend(&self) -> GpuBackendKind {
        match &self.presenter {
            WindowPresenter::Hardware(sw) => sw.kind(),
            #[cfg(target_os = "macos")]
            WindowPresenter::IoSurface { .. } => self.session.active_backend(),
            WindowPresenter::Softbuffer { .. } => self.session.active_backend(),
            WindowPresenter::Vacant => self.recovery.preferred_backend,
        }
    }

    pub(crate) fn sync_ime_state(&mut self) {
        let next_area = self.session.ime_cursor_rect_physical();
        let next_allowed = next_area.is_some();
        if self.ime_allowed != next_allowed {
            self.ime_allowed = next_allowed;
            self.window.set_ime_allowed(next_allowed);
        }
        if self.last_ime_cursor_rect != next_area {
            self.last_ime_cursor_rect = next_area;
            if let Some(r) = next_area {
                self.window.set_ime_cursor_area(
                    PhysicalPosition::new(r.x as f64, r.y as f64),
                    PhysicalSize::new(r.width as f64, r.height as f64),
                );
            }
        }
    }

    pub(crate) fn sync_cursor_state(&mut self) {
        let next = self.session.active_cursor();
        if self.last_cursor != next {
            self.last_cursor = next;
            self.window.set_cursor(Cursor::Icon(cursor_kind_to_winit(next)));
        }
    }

    pub(crate) fn sync_display_corners(&mut self) -> bool {
        let next = crate::host::display_corners::query_window_display_corners(&self.window);
        if self.last_display_corners == Some(next) {
            return false;
        }
        self.last_display_corners = Some(next);
        self.session.set_display_corners(next)
    }

    pub(crate) fn sync_title(&self) {
        let gen_num = self.session.app().generation();
        let backend_label = self.active_backend().as_str();
        let title = match self.session.status_banner() {
            Some(banner) => format!("{} [{backend_label}] — {banner}", self.base_title),
            None => format!("{} [{backend_label}] — gen #{gen_num}", self.base_title),
        };
        self.window.set_title(&title);
    }

    pub(crate) fn present_pixels(&mut self) -> bool {
        if !self.can_present() {
            return false;
        }
        let mut presented = false;
        let mut lost_reason: Option<GpuContextLossReason> = None;
        match &mut self.presenter {
            WindowPresenter::Hardware(swapchain) => {
                if swapchain.is_context_lost() {
                    lost_reason = Some(
                        self.recovery
                            .last_loss_reason
                            .unwrap_or(GpuContextLossReason::ContextAbandoned),
                    );
                } else {
                    match self.session.present_to_swapchain(swapchain) {
                        Ok(telemetry) => {
                            self.last_telemetry = Some(telemetry);
                            presented = true;
                        }
                        Err(GpuSurfaceError::SwapchainOutOfDate(_)) => {
                            let (pw, ph) = self.session.physical_size();
                            let scale = self.session.viewport().scale_factor;
                            match swapchain.resize(pw, ph, scale) {
                                Ok(()) => match self.session.present_to_swapchain(swapchain) {
                                    Ok(telemetry) => {
                                        self.last_telemetry = Some(telemetry);
                                        presented = true;
                                    }
                                    Err(err) => {
                                        if let Some(reason) = err.context_loss_reason() {
                                            lost_reason = Some(reason);
                                        } else {
                                            eprintln!(
                                                "[nativeview-backend-skia-desktop] hardware swapchain post-resize present error: {err}"
                                            );
                                        }
                                    }
                                },
                                Err(err) => {
                                    if let Some(reason) = err.context_loss_reason() {
                                        lost_reason = Some(reason);
                                    } else {
                                        eprintln!(
                                            "[nativeview-backend-skia-desktop] hardware swapchain resize error: {err}"
                                        );
                                    }
                                }
                            }
                        }
                        Err(err) => {
                            if let Some(reason) = err.context_loss_reason() {
                                lost_reason = Some(reason);
                            } else {
                                eprintln!("[nativeview-backend-skia-desktop] hardware swapchain present error: {err}");
                            }
                        }
                    }
                }
            }
            #[cfg(target_os = "macos")]
            WindowPresenter::IoSurface { presenter, renderer, fallback_reason } => {
                let (pw, ph) = self.session.physical_size();
                if pw == 0 || ph == 0 {
                    return false;
                }
                let scale = f64::from(self.session.viewport().scale_factor);
                let clear_color = self.session.clear_color;
                match presenter.present_with(pw, ph, scale, clear_color, |bytes, row_bytes| {
                    self.session.present_to_bgra8888_bytes(
                        renderer,
                        bytes,
                        pw,
                        ph,
                        row_bytes,
                        fallback_reason.clone(),
                    )
                }) {
                    Ok(Ok((mut tel, present_us))) => {
                        tel.present_us = present_us;
                        tel.total_us = tel.total_us.saturating_add(present_us);
                        self.last_telemetry = Some(tel);
                        presented = true;
                    }
                    Ok(Err(err)) => {
                        eprintln!("[nativeview-backend-skia-desktop] IOSurface render error: {err}");
                    }
                    Err(err) => {
                        eprintln!("[nativeview-backend-skia-desktop] IOSurface present error: {err}");
                    }
                }
            }
            WindowPresenter::Softbuffer { surface, renderer, fallback_reason, .. } => {
                let (pw, ph) = self.session.physical_size();
                let (Some(w), Some(h)) = (NonZeroU32::new(pw), NonZeroU32::new(ph)) else {
                    return false;
                };
                if surface.resize(w, h).is_err() {
                    return false;
                }
                if let Ok(mut frame) = surface.buffer_mut() {
                    let telemetry = match self.session.present_to_softbuffer_pixels(
                        renderer,
                        &mut frame,
                        pw,
                        ph,
                        fallback_reason.clone(),
                    ) {
                        Ok(tel) => Some(tel),
                        Err(err) => {
                            eprintln!("[nativeview-backend-skia-desktop] softbuffer render error: {err}");
                            None
                        }
                    };
                    let t_present = Instant::now();
                    if frame.present().is_ok() {
                        presented = true;
                    }
                    let present_us = t_present.elapsed().as_micros() as u64;
                    if let Some(mut tel) = telemetry {
                        tel.present_us = present_us;
                        tel.total_us = tel.total_us.saturating_add(present_us);
                        self.last_telemetry = Some(tel);
                    }
                }
            }
            WindowPresenter::Vacant => {}
        }
        if presented {
            self.deferred_redraw = false;
        }
        if let Some(reason) = lost_reason {
            self.handle_context_loss(reason, Instant::now());
        }
        presented
    }
}

pub(crate) fn build_window_attributes(desc: &WindowDescriptor) -> WindowAttributes {
    // Windows start hidden so `accesskit_winit::Adapter` attaches before first presentation.
    let mut attrs = Window::default_attributes()
        .with_visible(false)
        .with_title(desc.title.clone())
        .with_inner_size(LogicalSize::new(desc.bounds.width as f64, desc.bounds.height as f64))
        .with_resizable(desc.flags.contains(WindowFlags::RESIZABLE))
        .with_decorations(desc.flags.contains(WindowFlags::DECORATED))
        .with_transparent(desc.flags.contains(WindowFlags::TRANSPARENT));
    if desc.bounds.x != 0.0 || desc.bounds.y != 0.0 {
        attrs = attrs.with_position(LogicalPosition::new(desc.bounds.x as f64, desc.bounds.y as f64));
    }
    if let Some((min_w, min_h)) = desc.min_size {
        attrs = attrs.with_min_inner_size(LogicalSize::new(min_w as f64, min_h as f64));
    }
    if let Some((max_w, max_h)) = desc.max_size {
        attrs = attrs.with_max_inner_size(LogicalSize::new(max_w as f64, max_h as f64));
    }
    if desc.flags.contains(WindowFlags::ALWAYS_ON_TOP) {
        attrs = attrs.with_window_level(WindowLevel::AlwaysOnTop);
    }
    attrs
}

pub(crate) fn apply_window_state(window: &Window, state: WindowState) {
    match state {
        WindowState::Normal => {
            window.set_fullscreen(None);
            window.set_maximized(false);
            window.set_minimized(false);
        }
        WindowState::Minimized => {
            window.set_fullscreen(None);
            window.set_minimized(true);
        }
        WindowState::Maximized => {
            window.set_fullscreen(None);
            window.set_maximized(true);
        }
        WindowState::Fullscreen => {
            window.set_fullscreen(Some(Fullscreen::Borderless(None)));
        }
        WindowState::Hibernated => {
            window.set_visible(false);
        }
    }
}

pub(crate) fn attach_hardware_presenter(
    window: &Arc<Window>,
    preferred_backend: GpuBackendKind,
    vsync: bool,
) -> Result<GpuSwapchain, GpuSurfaceError> {
    if !preferred_backend.is_hardware()
        || !GpuBackendKind::selection_priority(preferred_backend, true)
            .iter()
            .any(|k| k.is_hardware() && k.is_compiled())
    {
        return Err(GpuSurfaceError::UnsupportedBackend(preferred_backend));
    }
    let size = window.inner_size();
    let scale = window.scale_factor() as f32;
    let gpu_cfg = GpuSurfaceConfig {
        width: size.width.max(1),
        height: size.height.max(1),
        scale_factor: scale,
        preferred_backend,
        allow_cpu_fallback: false,
        vsync,
        ..Default::default()
    };
    let sw = GpuSwapchain::attach_window(window.as_ref(), gpu_cfg)?;
    if sw.presents_directly() {
        Ok(sw)
    } else {
        Err(GpuSurfaceError::DeviceUnavailable(
            sw.fallback_reason()
                .unwrap_or("hardware swapchain does not present directly")
                .to_string(),
        ))
    }
}

pub(crate) fn create_softbuffer_presenter(
    window: &Arc<Window>,
    fallback_reason: Option<Arc<str>>,
) -> Result<WindowPresenter, DesktopHostError> {
    let context = Context::new(window.clone())
        .map_err(|e| DesktopHostError::Surface(format!("softbuffer context: {e}")))?;
    let surface = Surface::new(&context, window.clone())
        .map_err(|e| DesktopHostError::Surface(format!("softbuffer surface: {e}")))?;
    Ok(WindowPresenter::Softbuffer {
        _context: context,
        surface,
        renderer: Box::new(SkiaCanvasRenderer::new()),
        fallback_reason,
    })
}

pub(crate) fn create_cpu_presenter(
    window: &Arc<Window>,
    fallback_reason: Option<Arc<str>>,
) -> Result<WindowPresenter, DesktopHostError> {
    #[cfg(target_os = "macos")]
    {
        match crate::iosurface_presenter::IoSurfacePresenter::new(window.as_ref()) {
            Ok(presenter) => {
                return Ok(WindowPresenter::IoSurface {
                    presenter: Box::new(presenter),
                    renderer: Box::new(SkiaCanvasRenderer::new()),
                    fallback_reason,
                });
            }
            Err(err) => {
                eprintln!(
                    "[nativeview-backend-skia-desktop] warning: IOSurface CPU presenter unavailable ({err}); \
                     falling back to softbuffer"
                );
            }
        }
    }
    create_softbuffer_presenter(window, fallback_reason)
}

pub(crate) fn create_presenter(
    window: &Arc<Window>,
    preferred_backend: GpuBackendKind,
    vsync: bool,
) -> Result<WindowPresenter, DesktopHostError> {
    let fallback_reason = match attach_hardware_presenter(window, preferred_backend, vsync) {
        Ok(sw) => return Ok(WindowPresenter::Hardware(sw)),
        Err(GpuSurfaceError::UnsupportedBackend(kind)) => {
            if preferred_backend.is_hardware() {
                eprintln!(
                    "[nativeview-backend-skia-desktop] warning: hardware GPU backend '{kind}' is not compiled in; \
                     falling back to CPU presenter (rebuild with `--features skia-metal|skia-vulkan|skia-d3d`)"
                );
                Some(Arc::from(format!("{kind} backend not compiled")))
            } else {
                None
            }
        }
        Err(err) => {
            eprintln!(
                "[nativeview-backend-skia-desktop] warning: hardware GPU swapchain unavailable ({err}); \
                 falling back to CPU presenter"
            );
            Some(Arc::from(err.to_string()))
        }
    };
    create_cpu_presenter(window, fallback_reason)
}
