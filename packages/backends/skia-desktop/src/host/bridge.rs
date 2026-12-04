//! Extensible [`DesktopHostBridge`] trait and module-free [`MinimalDesktopHostBridge`] decoupling
//! `nativeview-backend-skia-desktop` from all optional `packages/modules/*` OS/UI capabilities.

use std::any::Any;
use std::sync::{Arc, Mutex};

use nativeview_abi::{HostServiceId, NvHostEventBatchBuilder, SurfaceId, SurfaceToken};
use nativeview_interop::{
    AppPresence, DismissPolicy, FlyoutSizing, SurfaceMaterial, SurfacePresentation,
    WindowLifecycleEvent, WindowManager, WindowRect, WindowState,
};
use nativeview_layout::DynLayoutEngine;
use winit::event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy};
use winit::window::{Theme as WinitTheme, Window};

use crate::a11y::{A11yWindowAdapter, NoopA11yAdapter};
pub use crate::core_services::{CoreHostServices, SlotHostBinding};
use crate::debug_overlay::{DebugOverlayHost, NoopDebugOverlay};
use crate::multi_window::HostWakeEvent;
use crate::session::ShellSkiaBackend;
use crate::text_exchange::{default_text_exchange, TextExchange};
use crate::DesktopHostError;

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
    DirectEvent {
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: Vec<u8>,
        reduce_animations: Option<bool>,
    },
    WindowLifecycle(Vec<WindowLifecycleEvent>),
}

/// Surface role classification carried by [`SurfaceOpenRequest`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesktopSurfaceRole {
    Standard,
    AnchoredFlyout,
    FloatingPanel,
    PictureInPicture,
    Other,
}

/// Module-free surface open specification consumed by [`crate::window_host::DesktopWindowHost`].
#[derive(Debug, Clone)]
pub struct SurfaceOpenRequest {
    pub surface_key: String,
    pub initial_props: Vec<u8>,
    pub role: DesktopSurfaceRole,
    pub sizing: FlyoutSizing,
    pub dismiss: DismissPolicy,
    pub material: SurfaceMaterial,
    pub follow_active_space: bool,
    pub initial_bounds: WindowRect,
    pub min_size: Option<(f32, f32)>,
    pub max_size: Option<(f32, f32)>,
}

/// Module-free window/scene lifecycle command routed through [`HostWakeEvent::SceneCommand`].
#[derive(Debug, Clone)]
pub enum DesktopSceneCommand {
    SetPresence(AppPresence),
    RequestAppQuit,
    OpenSurface {
        surface_id: SurfaceId,
        spec: SurfaceOpenRequest,
        presentation: SurfacePresentation,
        computed_bounds: WindowRect,
    },
    ShowSurface {
        surface_id: SurfaceId,
        spec: SurfaceOpenRequest,
        computed_bounds: Option<WindowRect>,
    },
    HibernateSurface {
        surface_id: SurfaceId,
    },
    CloseSurface {
        closed_ids: Vec<SurfaceId>,
    },
    FocusSurface {
        surface_id: SurfaceId,
    },
    SetTitle {
        surface_id: SurfaceId,
        title: String,
    },
    SetBounds {
        surface_id: SurfaceId,
        bounds: WindowRect,
    },
    SetSceneState {
        surface_id: SurfaceId,
        state: WindowState,
    },
    ReanchorFlyout {
        surface_id: SurfaceId,
        bounds: WindowRect,
    },
    RespondCloseRequest {
        allow: bool,
        closed_ids: Vec<SurfaceId>,
    },
}

/// OS close-button disposition returned by [`DesktopHostBridge::request_os_close`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesktopCloseAction {
    BlockedByModal(SurfaceId),
    Hibernate,
    CloseRequested,
    Ignore,
}

/// Host capability bridge injected into [`crate::DesktopWindowHost`] by a runnable shell
/// (e.g. `hosts/skia-shell`).
///
/// Keeps `nativeview-backend-skia-desktop` strictly free of optional `packages/modules/*` dependencies
/// while preserving zero-overhead Direct-FFI, component plugin registration, accessibility,
/// multi-window scene coordination, and theme/DPI isolation.
pub trait DesktopHostBridge: Send + Sync {
    fn core_services(&self) -> &Arc<CoreHostServices>;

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

    fn clear_external_frame_wake(&self) {}

    /// Registers optional Skia table systems and frame hooks on every newly created backend.
    fn configure_backend(&self, _backend: &mut ShellSkiaBackend) {}

    /// Creates a per-session post-scene debug overlay controller.
    fn create_debug_overlay(&self) -> Box<dyn DebugOverlayHost> {
        Box::new(NoopDebugOverlay)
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

    fn requested_presence(&self) -> AppPresence {
        AppPresence::Standard
    }

    fn register_initial_surface(
        &self,
        _surface_id: SurfaceId,
        _surface_key: &str,
        _presentation: SurfacePresentation,
        _presence: AppPresence,
    ) {
    }

    fn request_os_close(&self, _surface_id: SurfaceId) -> DesktopCloseAction {
        DesktopCloseAction::CloseRequested
    }

    fn is_close_pending(&self, _surface_id: SurfaceId) -> bool {
        true
    }

    fn respond_close_request(&self, _surface_id: SurfaceId, _allow: bool) {}

    fn on_os_surface_closed(&self, _surface_id: SurfaceId) {}

    fn on_os_surface_focused(&self, _surface_id: SurfaceId, _focused: bool) -> Result<(), SurfaceId> {
        Ok(())
    }

    fn on_os_surface_bounds_changed(&self, _surface_id: SurfaceId, _bounds: WindowRect, _scale: f32) {}

    fn window_bounds(&self, _surface_id: SurfaceId) -> Option<WindowRect> {
        None
    }

    fn active_modal_blocker(&self, _surface_id: SurfaceId) -> Option<SurfaceId> {
        None
    }

    fn handle_transient_dismiss(
        &self,
        _surface_id: SurfaceId,
        _escape: bool,
        _pointer: Option<(f32, f32)>,
    ) -> Option<DesktopSceneCommand> {
        None
    }

    fn compute_flyout_bounds_for_size(
        &self,
        _surface_id: SurfaceId,
        _width: f32,
        _height: f32,
    ) -> Option<WindowRect> {
        None
    }

    fn should_exit_on_last_window_closed(&self) -> bool {
        true
    }

    fn quit_requested(&self) -> bool {
        false
    }

    fn apply_flyout_window_polish(&self, _window: &Window, _spec: &SurfaceOpenRequest, _bounds: WindowRect) {}

    fn reposition_flyout_window(&self, _window: &Window, _bounds: WindowRect) -> bool {
        false
    }

    // --- Theme & per-surface DPI scale isolation ---

    fn current_global_theme_event(&self) -> Option<DesktopHostEvent> {
        None
    }

    fn publish_global_theme_direct(&self) {}

    fn update_global_theme_from_winit(&self, _theme: WinitTheme) -> bool {
        false
    }

    fn refresh_os_theme_on_focus(&self) -> bool {
        false
    }

    fn register_surface_scale(&self, _surface_id: SurfaceId, _scale_factor: f32) {}

    fn remove_surface_scale(&self, _surface_id: SurfaceId) {}

    fn publish_theme_for_surface(
        &self,
        _surface_id: SurfaceId,
        _token: SurfaceToken,
        _fallback_scale: f32,
    ) -> Option<DesktopHostEvent> {
        None
    }

    fn update_scale_factor_for_surface(
        &self,
        _surface_id: SurfaceId,
        _token: SurfaceToken,
        _scale_factor: f32,
    ) -> Option<DesktopHostEvent> {
        None
    }

    // --- Convenience delegations onto `CoreHostServices` ---

    fn new_slot_binding(&self) -> Arc<SlotHostBinding> {
        self.core_services().new_slot_binding()
    }

    fn request_frame_wake(&self) {
        self.core_services().request_frame_wake();
    }

    fn take_pending_app_wake(&self) -> bool {
        self.core_services().take_pending_app_wake()
    }

    fn drain_broadcasts_into(&self, builder: &mut NvHostEventBatchBuilder) -> usize {
        self.core_services().drain_broadcasts_into(builder)
    }

    fn drain_batch_for_owner_into(
        &self,
        owner_tag: u64,
        builder: &mut NvHostEventBatchBuilder,
    ) -> usize {
        self.core_services()
            .drain_batch_for_owner_into(owner_tag, builder)
    }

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
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            core: CoreHostServices::new(),
            wm: Mutex::new(WindowManager::new()),
        })
    }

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
