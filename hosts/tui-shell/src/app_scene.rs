//! Single-surface terminal [`AppSceneBackend`] Direct-FFI provider for `nativeview-tui-shell`.
//!
//! Routes `set_surface_title(ROOT, ...)` to [`TerminalChrome`](nativeview_backend_tui::TerminalChrome)
//! (`OSC 0`), routes `request_app_quit()` and `close_surface(ROOT, _)` to clean loop shutdown,
//! exposes single-surface terminal capabilities and a synthetic primary display matching the live
//! viewport, and returns [`NvModStatus::Unsupported`] for multi-window / flyout / badge calls.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{NvModStatus, OwnedHostOps, SurfaceId};
use nativeview_app_scene::{
    validate_surface_id, validate_title, AppPresence, AppSceneBackend, AppSceneCapabilities,
    AppSceneService, DisplayInfo, FlyoutReanchorSpec, NvModAppSceneHostOps, SceneState, ScreenRect,
    SurfaceOpenSpec,
};
use nativeview_engine::Viewport;

/// Terminal single-surface [`AppSceneBackend`] provider registered globally on interactive startup.
pub(crate) struct TuiAppScene {
    viewport: Mutex<Viewport>,
    pending_title: Mutex<Option<String>>,
    quit_requested: AtomicBool,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl TuiAppScene {
    pub(crate) fn new(viewport: Viewport, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self {
            viewport: Mutex::new(viewport),
            pending_title: Mutex::new(None),
            quit_requested: AtomicBool::new(false),
            wake,
        }
    }

    pub(crate) fn update_viewport(&self, viewport: Viewport) {
        *self.viewport.lock().unwrap_or_else(|e| e.into_inner()) = viewport;
    }

    pub(crate) fn take_pending_title(&self) -> Option<String> {
        self.pending_title
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
    }

    pub(crate) fn has_pending_title(&self) -> bool {
        self.pending_title
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
    }

    #[inline]
    pub(crate) fn quit_requested(&self) -> bool {
        self.quit_requested.load(Ordering::Acquire)
    }
}

impl AppSceneBackend for TuiAppScene {
    fn capabilities(&self) -> Result<AppSceneCapabilities, NvModStatus> {
        Ok(AppSceneCapabilities {
            supports_multi_surface: false,
            supports_accessory_mode: false,
            supports_anchored_flyout: false,
            supports_status_item_anchor: false,
            supports_global_positioning: false,
            supports_sheet: false,
            supports_pip: false,
            supports_backdrop_material: false,
            supports_app_badge: false,
            reserved0: 0,
            reserved1: 0,
            reserved2: 0,
        })
    }

    fn set_app_presence(&self, _presence: AppPresence) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }

    fn set_app_badge(&self, _label: Option<String>) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }

    fn request_app_quit(&self) -> Result<(), NvModStatus> {
        self.quit_requested.store(true, Ordering::Release);
        (self.wake)();
        Ok(())
    }

    fn open_surface(&self, _spec: SurfaceOpenSpec) -> Result<u32, NvModStatus> {
        Err(NvModStatus::Unsupported)
    }

    fn toggle_surface(&self, _spec: SurfaceOpenSpec) -> Result<Option<u32>, NvModStatus> {
        Err(NvModStatus::Unsupported)
    }

    fn close_surface(&self, surface_id: u32, _force: bool) -> Result<(), NvModStatus> {
        let sid = validate_surface_id(surface_id)?;
        if sid != SurfaceId::ROOT {
            return Err(NvModStatus::InvalidArg);
        }
        self.quit_requested.store(true, Ordering::Release);
        (self.wake)();
        Ok(())
    }

    fn focus_surface(&self, _surface_id: u32) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }

    fn set_surface_title(&self, surface_id: u32, title: &str) -> Result<(), NvModStatus> {
        let sid = validate_surface_id(surface_id)?;
        if sid != SurfaceId::ROOT {
            return Err(NvModStatus::InvalidArg);
        }
        validate_title(title)?;
        *self.pending_title.lock().unwrap_or_else(|e| e.into_inner()) = Some(title.to_owned());
        (self.wake)();
        Ok(())
    }

    fn set_surface_bounds(
        &self,
        _surface_id: u32,
        _bounds: ScreenRect,
    ) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }

    fn set_surface_state(&self, _surface_id: u32, _state: SceneState) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }

    fn reanchor_flyout(&self, _spec: FlyoutReanchorSpec) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }

    fn respond_close_request(&self, _surface_id: u32, _allow: bool) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }

    fn list_displays(&self) -> Result<Vec<DisplayInfo>, NvModStatus> {
        let vp = *self.viewport.lock().unwrap_or_else(|e| e.into_inner());
        let w = vp.width.max(1.0);
        let h = vp.height.max(1.0);
        Ok(vec![DisplayInfo {
            display_id: 1,
            bounds_x: 0.0,
            bounds_y: 0.0,
            bounds_width: w,
            bounds_height: h,
            work_x: 0.0,
            work_y: 0.0,
            work_width: w,
            work_height: h,
            scale_factor: 1.0,
            is_primary: true,
            reserved0: 0,
            reserved1: 0,
            reserved2: 0,
        }])
    }
}

pub(crate) struct AppSceneOpsGuard {
    ops: OwnedHostOps<NvModAppSceneHostOps>,
}

impl Drop for AppSceneOpsGuard {
    fn drop(&mut self) {
        self.ops.unregister_global();
    }
}

pub(crate) fn register_global_app_scene(scene: &Arc<TuiAppScene>) -> AppSceneOpsGuard {
    let service = AppSceneService::new(Arc::clone(scene));
    let ops = service.host_ops();
    let _ = ops.register_global();
    AppSceneOpsGuard { ops }
}
