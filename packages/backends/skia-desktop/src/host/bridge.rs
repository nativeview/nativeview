//! Extensible [`DesktopHostBridge`] trait and module-free [`MinimalDesktopHostBridge`] decoupling
//! `nativeview-backend-skia-desktop` from all optional `packages/modules/*` OS/UI capabilities.

use std::any::Any;
use std::sync::{Arc, Mutex};

use nativeview_abi::{HostServiceId, NvHostEventBatchBuilder, SurfaceId, SurfaceToken};
use nativeview_interop::{
    AppPresence, DismissPolicy, FlyoutSizing, SurfaceMaterial, SurfacePresentation,
    WindowChromeHit, WindowLifecycleEvent, WindowManager, WindowRect, WindowState,
};
use nativeview_layout::DynLayoutEngine;
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::window::{ResizeDirection, Theme as WinitTheme, Window};

use crate::a11y::{A11yWindowAdapter, NoopA11yAdapter};
pub use crate::core_services::{CoreHostServices, SlotHostBinding};
use crate::debug_overlay::{DebugOverlayHost, NoopDebugOverlay, TransientOverlayHost};
use crate::multi_window::HostWakeEvent;
use crate::session::ShellSkiaBackend;
use nativeview_engine::{default_text_exchange, TextExchange};
use crate::DesktopHostError;

/// Maps a frameless resize-border [`WindowChromeHit`] onto `winit`'s [`ResizeDirection`].
#[inline]
#[must_use]
pub const fn chrome_hit_to_resize_direction(hit: WindowChromeHit) -> Option<ResizeDirection> {
    match hit {
        WindowChromeHit::ResizeLeft => Some(ResizeDirection::West),
        WindowChromeHit::ResizeRight => Some(ResizeDirection::East),
        WindowChromeHit::ResizeTop => Some(ResizeDirection::North),
        WindowChromeHit::ResizeBottom => Some(ResizeDirection::South),
        WindowChromeHit::ResizeTopLeft => Some(ResizeDirection::NorthWest),
        WindowChromeHit::ResizeTopRight => Some(ResizeDirection::NorthEast),
        WindowChromeHit::ResizeBottomLeft => Some(ResizeDirection::SouthWest),
        WindowChromeHit::ResizeBottomRight => Some(ResizeDirection::SouthEast),
        _ => None,
    }
}

/// Converts a primary-pointer frameless [`WindowChromeHit`] into a [`DesktopSceneCommand`]
/// (`Caption` → [`DesktopSceneCommand::StartDragWindow`], resize edge/corner →
/// [`DesktopSceneCommand::StartDragResizeWindow`]).
#[inline]
#[must_use]
pub fn chrome_hit_to_scene_command(
    surface_id: SurfaceId,
    hit: WindowChromeHit,
) -> Option<DesktopSceneCommand> {
    if hit == WindowChromeHit::Caption {
        Some(DesktopSceneCommand::StartDragWindow { surface_id })
    } else if chrome_hit_to_resize_direction(hit).is_some() {
        Some(DesktopSceneCommand::StartDragResizeWindow { surface_id, hit })
    } else {
        None
    }
}

/// Converts a logical HiDPI scale factor to fixed-point `x100` (`u16`), defaulting to `100`.
pub fn scale_to_x100(scale_factor: f32) -> u16 {
    if scale_factor.is_finite() && scale_factor > 0.0 {
        (scale_factor * 100.0)
            .round()
            .clamp(1.0, f32::from(u16::MAX)) as u16
    } else {
        100
    }
}

/// Resolves an effective [`SurfaceToken`] from `(surface_id, token)`.
pub fn resolve_surface_token(surface_id: SurfaceId, token: SurfaceToken) -> SurfaceToken {
    if !token.is_null() {
        token
    } else if !surface_id.is_null() {
        SurfaceToken::new(surface_id, 0)
    } else {
        SurfaceToken::NULL
    }
}

/// Direct typed host event delivered in-process to mounted desktop apps without coupling
/// `nativeview-backend-skia-desktop` to optional module schemas.
#[derive(Debug, Clone, PartialEq)]
pub enum DesktopHostEvent {
    /// Direct-First service push event delivered to an app's direct host callback.
    DirectEvent {
        /// Target host service identifier.
        service_id: HostServiceId,
        /// Service-specific event discriminant.
        event_id: u32,
        /// Service-specific event flags bitmask.
        flags: u32,
        /// Encoded binary event payload bytes.
        payload: Vec<u8>,
        /// Optional OS reduced-motion preference override carried alongside theme/system events.
        reduce_animations: Option<bool>,
        /// Optional OS font-scale factor (`1000` = `1.0x`) carried alongside theme/system events.
        font_scale_x1000: Option<u16>,
    },
    /// Batch of OS window lifecycle events (focus, resize, close, state transitions).
    WindowLifecycle(Vec<WindowLifecycleEvent>),
}

/// Surface role classification carried by [`SurfaceOpenRequest`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesktopSurfaceRole {
    /// Standard top-level decorated or borderless window.
    Standard,
    /// Anchor-positioned transient flyout/popover surface.
    AnchoredFlyout,
    /// Auxiliary floating utility panel.
    FloatingPanel,
    /// Picture-in-picture always-on-top media surface.
    PictureInPicture,
    /// Custom or module-defined surface role.
    Other,
}

/// Module-free surface open specification consumed by [`crate::window::DesktopWindowHost`].
#[derive(Debug, Clone)]
pub struct SurfaceOpenRequest {
    /// Logical app-defined route or surface template key.
    pub surface_key: String,
    /// Initial serialized properties passed to the mounted surface.
    pub initial_props: Vec<u8>,
    /// Visual and behavioral role of the requested surface.
    pub role: DesktopSurfaceRole,
    /// Preferred flyout sizing strategy (fixed vs content-measured).
    pub sizing: FlyoutSizing,
    /// Dismissal rules (click-outside, Escape, manual).
    pub dismiss: DismissPolicy,
    /// Window surface material / vibrancy hint.
    pub material: SurfaceMaterial,
    /// Whether the surface follows the user across macOS Spaces / virtual desktops.
    pub follow_active_space: bool,
    /// Initial logical window bounds.
    pub initial_bounds: WindowRect,
    /// Optional minimum logical `(width, height)` constraint.
    pub min_size: Option<(f32, f32)>,
    /// Optional maximum logical `(width, height)` constraint.
    pub max_size: Option<(f32, f32)>,
}

/// Module-free window/scene lifecycle command routed through [`HostWakeEvent::SceneCommand`].
#[derive(Debug, Clone)]
pub enum DesktopSceneCommand {
    /// Updates the application's OS dock/taskbar presence policy.
    SetPresence(AppPresence),
    /// Requests orderly shutdown of the desktop event loop.
    RequestAppQuit,
    /// Opens a new OS window or flyout surface.
    OpenSurface {
        /// Assigned [`SurfaceId`] for the new surface.
        surface_id: SurfaceId,
        /// Surface role, sizing, material, and initial mount props.
        spec: SurfaceOpenRequest,
        /// Presentation descriptor (primary, secondary, modal, flyout).
        presentation: SurfacePresentation,
        /// Pre-computed initial logical window rectangle.
        computed_bounds: WindowRect,
    },
    /// Shows or wakes a previously hibernated or hidden surface.
    ShowSurface {
        /// Target [`SurfaceId`] to reveal.
        surface_id: SurfaceId,
        /// Updated surface open specification.
        spec: SurfaceOpenRequest,
        /// Optional updated logical bounds to apply before showing.
        computed_bounds: Option<WindowRect>,
    },
    /// Hides a surface and releases its GPU swapchain while preserving session state.
    HibernateSurface {
        /// Target [`SurfaceId`] to hibernate.
        surface_id: SurfaceId,
    },
    /// Closes one or more surfaces (including any dependent modal/child surfaces).
    CloseSurface {
        /// Surfaces to tear down.
        closed_ids: Vec<SurfaceId>,
    },
    /// Brings `surface_id` to front and focuses its OS window.
    FocusSurface {
        /// Target [`SurfaceId`] to focus.
        surface_id: SurfaceId,
    },
    /// Updates the native title-bar text of `surface_id`.
    SetTitle {
        /// Target [`SurfaceId`].
        surface_id: SurfaceId,
        /// New window title string.
        title: String,
    },
    /// Moves and/or resizes `surface_id` to `bounds` in logical coordinates.
    SetBounds {
        /// Target [`SurfaceId`].
        surface_id: SurfaceId,
        /// New logical window rectangle.
        bounds: WindowRect,
    },
    /// Transitions `surface_id` to `state` (normal, minimized, maximized, fullscreen, hibernated).
    SetSceneState {
        /// Target [`SurfaceId`].
        surface_id: SurfaceId,
        /// Target window state.
        state: WindowState,
    },
    /// Repositions an anchored flyout surface to updated logical `bounds`.
    ReanchorFlyout {
        /// Target flyout [`SurfaceId`].
        surface_id: SurfaceId,
        /// Updated logical anchor rectangle.
        bounds: WindowRect,
    },
    /// Resolves a pending close-request veto decision from the app.
    RespondCloseRequest {
        /// Whether the app approved closing the surface(s).
        allow: bool,
        /// Surfaces to close when `allow` is `true`.
        closed_ids: Vec<SurfaceId>,
    },
    /// Toggles OS window chrome / titlebar decorations on `surface_id`.
    SetDecorations {
        /// Target [`SurfaceId`].
        surface_id: SurfaceId,
        /// `true` for OS frame, `false` for frameless borderless chrome.
        decorated: bool,
    },
    /// Initiates a native OS window move drag on `surface_id`.
    StartDragWindow {
        /// Target [`SurfaceId`].
        surface_id: SurfaceId,
    },
    /// Initiates a native OS edge/corner resize drag for a frameless [`WindowChromeHit`].
    StartDragResizeWindow {
        /// Target [`SurfaceId`].
        surface_id: SurfaceId,
        /// Frameless resize-border hit.
        hit: WindowChromeHit,
    },
}

/// OS close-button disposition returned by [`DesktopHostBridge::request_os_close`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesktopCloseAction {
    /// Closing is blocked by an active modal child surface; focus the returned blocker instead.
    BlockedByModal(SurfaceId),
    /// Hide and hibernate the surface instead of destroying it.
    Hibernate,
    /// Emit a close request to the app / tear down the surface.
    CloseRequested,
    /// Ignore the OS close button press.
    Ignore,
}

/// Host capability bridge injected into [`crate::DesktopWindowHost`] by a runnable shell
/// (e.g. `hosts/skia-shell`).
///
/// Keeps `nativeview-backend-skia-desktop` strictly free of optional `packages/modules/*` dependencies
/// while preserving zero-overhead Direct-FFI, component plugin registration, accessibility,
/// multi-window scene coordination, and theme/DPI isolation.
pub trait DesktopHostBridge: Send + Sync {
    /// Returns the shared [`CoreHostServices`] backing `NV_IFACE_HOST = 5` and wake latches.
    fn core_services(&self) -> &Arc<CoreHostServices>;

    /// Wires `proxy` into [`CoreHostServices`] wake and debug-overlay sinks.
    fn attach_event_loop_proxy(&self, proxy: EventLoopProxy<HostWakeEvent>) {
        let core = self.core_services();
        let wake_proxy = proxy.clone();
        core.attach_wake_sink(Arc::new(move || {
            let _ = wake_proxy.send_event(HostWakeEvent::AppWake);
        }));
        let overlay_proxy = proxy;
        core.attach_overlay_sink(Arc::new(move |owner_tag, flags| {
            let _ = overlay_proxy.send_event(HostWakeEvent::SetDebugOverlay { owner_tag, flags });
        }));
    }

    /// Clears any coalesced wake flag associated with external camera/video frame delivery.
    fn clear_external_frame_wake(&self) {}

    /// Registers optional Skia table systems and frame hooks on every newly created backend.
    fn configure_backend(&self, _backend: &mut ShellSkiaBackend) {}

    /// Creates a per-session post-scene debug overlay controller.
    fn create_debug_overlay(&self) -> Box<dyn DebugOverlayHost> {
        Box::new(NoopDebugOverlay)
    }

    /// Creates an optional per-session interactive [`TransientOverlayHost`] wired to `backend`.
    fn create_transient_overlay(
        &self,
        _backend: &mut ShellSkiaBackend,
    ) -> Option<Box<dyn TransientOverlayHost>> {
        None
    }

    /// Creates a per-session plain-text copy/cut/paste exchange adapter.
    fn create_text_exchange(&self) -> Box<dyn TextExchange> {
        default_text_exchange()
    }

    /// Creates a per-window OS accessibility adapter (dropped strictly before `window`).
    fn create_a11y_adapter(
        &self,
        _event_loop: &ActiveEventLoop,
        _window: &Window,
        _proxy: EventLoopProxy<HostWakeEvent>,
    ) -> Box<dyn A11yWindowAdapter> {
        Box::new(NoopA11yAdapter)
    }

    /// Attaches a Win32 touch-keyboard (`IInputPaneInterop`) observer to `window`, returning an
    /// RAII guard dropped strictly before `window` on its STA owner thread. Default returns `None`.
    fn attach_win32_input_pane(
        &self,
        _window: &Window,
        _window_id: winit::window::WindowId,
        _proxy: EventLoopProxy<HostWakeEvent>,
    ) -> Option<Box<dyn Any>> {
        None
    }

    /// Optional Yoga layout engine builder (injected by shells compiled with `--features yoga`).
    fn build_alt_layout_engine(&self) -> Result<DynLayoutEngine, DesktopHostError> {
        Err(DesktopHostError::Layout(
            "alternate layout engine is not enabled in this host".to_string(),
        ))
    }

    /// Optional RAII display/OS-event guard bound to the live `EventLoop` (dropped before loop exit).
    fn on_event_loop_created(&self, _event_loop: &EventLoop<HostWakeEvent>) -> Option<Box<dyn Any>> {
        None
    }

    /// Called when [`crate::DesktopWindowHost`] drops to detach any external wake sinks.
    fn on_host_drop(&self) {}

    // --- Window / Scene lifecycle coordination ---

    /// Returns the requested OS app presence mode (standard, accessory, adaptive).
    fn requested_presence(&self) -> AppPresence {
        AppPresence::Standard
    }

    /// Registers the initial primary or headless surface with the bridge's window coordinator.
    fn register_initial_surface(
        &self,
        _surface_id: SurfaceId,
        _surface_key: &str,
        _presentation: SurfacePresentation,
        _presence: AppPresence,
    ) {
    }

    /// Evaluates what action to take when the user clicks the OS close button on `surface_id`.
    fn request_os_close(&self, _surface_id: SurfaceId) -> DesktopCloseAction {
        DesktopCloseAction::CloseRequested
    }

    /// Returns `true` when `surface_id` has an active pending close request awaiting app approval.
    fn is_close_pending(&self, _surface_id: SurfaceId) -> bool {
        true
    }

    /// Records the app's approval or veto for a pending close request on `surface_id`.
    fn respond_close_request(&self, _surface_id: SurfaceId, _allow: bool) {}

    /// Notifies the bridge that the OS window backing `surface_id` has been closed.
    fn on_os_surface_closed(&self, _surface_id: SurfaceId) {}

    /// Notifies the bridge of a focus change on `surface_id`; returns `Err(blocker)` if modal-blocked.
    fn on_os_surface_focused(&self, _surface_id: SurfaceId, _focused: bool) -> Result<(), SurfaceId> {
        Ok(())
    }

    /// Notifies the bridge that `surface_id`'s logical bounds or scale factor changed.
    fn on_os_surface_bounds_changed(&self, _surface_id: SurfaceId, _bounds: WindowRect, _scale: f32) {}

    /// Returns the last tracked logical bounds for `surface_id`, if known.
    fn window_bounds(&self, _surface_id: SurfaceId) -> Option<WindowRect> {
        None
    }

    /// Returns the modal child surface blocking interaction on `surface_id`, if any.
    fn active_modal_blocker(&self, _surface_id: SurfaceId) -> Option<SurfaceId> {
        None
    }

    /// Classifies a logical primary-pointer press on `surface_id` for frameless chrome drag/resize.
    fn classify_chrome_hit(&self, _surface_id: SurfaceId, _x: f32, _y: f32) -> WindowChromeHit {
        WindowChromeHit::Client
    }

    /// Evaluates transient flyout dismissal on `Escape` or outside pointer press.
    fn handle_transient_dismiss(
        &self,
        _surface_id: SurfaceId,
        _escape: bool,
        _pointer: Option<(f32, f32)>,
    ) -> Option<DesktopSceneCommand> {
        None
    }

    /// Computes updated anchor bounds for a content-sized flyout given intrinsic `(width, height)`.
    fn compute_flyout_bounds_for_size(
        &self,
        _surface_id: SurfaceId,
        _width: f32,
        _height: f32,
    ) -> Option<WindowRect> {
        None
    }

    /// Returns `true` if the event loop should exit once the last OS window closes.
    fn should_exit_on_last_window_closed(&self) -> bool {
        true
    }

    /// Returns `true` if an explicit application quit has been requested.
    fn quit_requested(&self) -> bool {
        false
    }

    /// Applies platform-specific window styling/level polish to a newly spawned flyout `window`.
    fn apply_flyout_window_polish(&self, _window: &Window, _spec: &SurfaceOpenRequest, _bounds: WindowRect) {}

    /// Repositions an existing flyout `window` to `bounds`, returning `true` if handled natively.
    fn reposition_flyout_window(&self, _window: &Window, _bounds: WindowRect) -> bool {
        false
    }

    // --- Theme & per-surface DPI scale isolation ---

    /// Builds a [`DesktopHostEvent`] representing the current global OS theme, if available.
    fn current_global_theme_event(&self) -> Option<DesktopHostEvent> {
        None
    }

    /// Publishes the current global OS theme directly to active Direct-First listeners.
    fn publish_global_theme_direct(&self) {}

    /// Updates cached global theme state from a `winit` theme change, returning `true` if changed.
    fn update_global_theme_from_winit(&self, _theme: WinitTheme) -> bool {
        false
    }

    /// Re-queries OS theme settings on window focus (e.g. reduced motion/contrast), returning `true` if changed.
    fn refresh_os_theme_on_focus(&self) -> bool {
        false
    }

    /// Associates the app's primary OS window with services that target its taskbar entry.
    fn set_primary_window(&self, _window: Option<&Window>) {}

    /// Records the display HiDPI `scale_factor` associated with `surface_id`.
    fn register_surface_scale(&self, _surface_id: SurfaceId, _scale_factor: f32) {}

    /// Removes per-surface HiDPI scale tracking when `surface_id` closes.
    fn remove_surface_scale(&self, _surface_id: SurfaceId) {}

    /// Publishes and returns a theme/scale event scoped to `surface_id` and `token`.
    fn publish_theme_for_surface(
        &self,
        _surface_id: SurfaceId,
        _token: SurfaceToken,
        _fallback_scale: f32,
    ) -> Option<DesktopHostEvent> {
        None
    }

    /// Updates `surface_id`'s tracked scale factor and returns a scoped theme/scale event if needed.
    fn update_scale_factor_for_surface(
        &self,
        _surface_id: SurfaceId,
        _token: SurfaceToken,
        _scale_factor: f32,
    ) -> Option<DesktopHostEvent> {
        None
    }

    // --- Convenience delegations onto `CoreHostServices` ---

    /// Allocates a new owner-scoped [`SlotHostBinding`] from [`Self::core_services`].
    fn new_slot_binding(&self) -> Arc<SlotHostBinding> {
        self.core_services().new_slot_binding()
    }

    /// Triggers a coalesced frame-wake signal on [`Self::core_services`].
    fn request_frame_wake(&self) {
        self.core_services().request_frame_wake();
    }

    /// Atomically consumes the coalesced app-wake latch from [`Self::core_services`].
    fn take_pending_app_wake(&self) -> bool {
        self.core_services().take_pending_app_wake()
    }

    /// Drains broadcast host events into `builder`, returning the number drained.
    fn drain_broadcasts_into(&self, builder: &mut NvHostEventBatchBuilder) -> usize {
        self.core_services().drain_broadcasts_into(builder)
    }

    /// Drains owner-scoped host completions/events for `owner_tag` into `builder`.
    fn drain_batch_for_owner_into(
        &self,
        owner_tag: u64,
        builder: &mut NvHostEventBatchBuilder,
    ) -> usize {
        self.core_services()
            .drain_batch_for_owner_into(owner_tag, builder)
    }

    /// Discards any pending async host completions tagged for `owner_tag`.
    fn discard_pending_for_owner(&self, owner_tag: u64) -> usize {
        self.core_services().discard_pending_for_owner(owner_tag)
    }
}

/// Default module-free [`DesktopHostBridge`] backed solely by [`CoreHostServices`] and
/// [`WindowManager`] (used by tests and standalone embedders without optional modules).
pub struct MinimalDesktopHostBridge {
    core: Arc<CoreHostServices>,
    wm: Mutex<WindowManager>,
}

impl MinimalDesktopHostBridge {
    /// Creates a new [`MinimalDesktopHostBridge`] with a fresh [`CoreHostServices`].
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            core: CoreHostServices::new(),
            wm: Mutex::new(WindowManager::new()),
        })
    }

    /// Creates a [`MinimalDesktopHostBridge`] wrapping an existing [`CoreHostServices`] instance.
    pub fn with_core(core: Arc<CoreHostServices>) -> Arc<Self> {
        Arc::new(Self {
            core,
            wm: Mutex::new(WindowManager::new()),
        })
    }
}

impl DesktopHostBridge for MinimalDesktopHostBridge {
    fn core_services(&self) -> &Arc<CoreHostServices> {
        &self.core
    }

    fn register_initial_surface(
        &self,
        surface_id: SurfaceId,
        _surface_key: &str,
        presentation: SurfacePresentation,
        _presence: AppPresence,
    ) {
        let _ = self
            .wm
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .open_window(surface_id, presentation);
    }

    fn on_os_surface_closed(&self, surface_id: SurfaceId) {
        let _ = self
            .wm
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .close_window(surface_id);
    }

    fn active_modal_blocker(&self, surface_id: SurfaceId) -> Option<SurfaceId> {
        self.wm
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .active_modal_blocker(surface_id)
    }
}
