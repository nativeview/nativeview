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

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use nativeview_abi::{ColorScheme, LocalAsyncTable, NvModStatus, SurfaceId, SurfaceToken};
    use nativeview_app_scene::{
        AppPresence, AppSceneBackend, DirectAppSceneClient, FlyoutAnchorKind, FlyoutEdge,
        FlyoutReanchorSpec, SceneState, ScreenRect, SurfaceOpenSpec,
    };
    use nativeview_engine::Viewport;
    use nv_runtime::direct::DirectSurfaceBinding;
    use nv_runtime::WakeBridge;

    use super::{register_global_app_scene, TuiAppScene};
    use crate::cli::LaunchTarget;
    use crate::host::AppHost;

    #[test]
    fn tui_app_scene_handles_title_quit_capabilities_displays_and_unsupported() {
        let wakes = Arc::new(AtomicUsize::new(0));
        let wakes_cb = Arc::clone(&wakes);
        let scene = Arc::new(TuiAppScene::new(
            Viewport {
                width: 640.0,
                height: 384.0,
                scale_factor: 1.0,
            },
            Arc::new(move || {
                wakes_cb.fetch_add(1, Ordering::AcqRel);
            }),
        ));
        let _guard = register_global_app_scene(&scene);

        let wake_bridge = Arc::new(WakeBridge::new());
        let (binding, _) =
            DirectSurfaceBinding::new(SurfaceToken::new(SurfaceId::ROOT, 1), wake_bridge);
        // SAFETY: `binding` and `_guard` outlive `client`.
        let client = unsafe {
            DirectAppSceneClient::from_env(binding.env(), Arc::new(LocalAsyncTable::new()))
                .expect("global DirectAppSceneClient must resolve")
        };

        let caps = client.capabilities().expect("capabilities");
        assert!(!caps.supports_multi_surface);
        assert!(!caps.supports_accessory_mode);
        assert!(!caps.supports_anchored_flyout);
        assert!(!caps.supports_status_item_anchor);
        assert!(!caps.supports_global_positioning);
        assert!(!caps.supports_sheet);
        assert!(!caps.supports_pip);
        assert!(!caps.supports_backdrop_material);
        assert!(!caps.supports_app_badge);

        let displays = client.list_displays().expect("list_displays");
        assert_eq!(displays.len(), 1);
        assert_eq!(displays[0].display_id, 1);
        assert!(displays[0].is_primary);
        assert_eq!(displays[0].bounds_width, 640.0);
        assert_eq!(displays[0].bounds_height, 384.0);
        assert_eq!(displays[0].work_width, 640.0);
        assert_eq!(displays[0].work_height, 384.0);

        scene.update_viewport(Viewport {
            width: 960.0,
            height: 480.0,
            scale_factor: 1.0,
        });
        let updated = client.list_displays().expect("updated list_displays");
        assert_eq!(updated[0].bounds_width, 960.0);
        assert_eq!(updated[0].bounds_height, 480.0);

        client
            .set_surface_title(SurfaceId::ROOT.raw(), "Terminal App")
            .expect("set_surface_title ROOT");
        assert_eq!(wakes.load(Ordering::Acquire), 1);
        let queued = scene.take_pending_title().expect("queued title");
        assert_eq!(queued, "Terminal App");
        assert!(scene.take_pending_title().is_none());

        let mut host =
            AppHost::open(&LaunchTarget::Demo, 80, 24, ColorScheme::Dark, None, &[]).unwrap();
        assert!(host.backend_mut().set_window_title(Some(queued)));
        assert!(host.backend().has_pending_chrome());
        let mut ansi = Vec::new();
        assert!(host.backend_mut().flush_pending_chrome(&mut ansi));
        assert_eq!(ansi, b"\x1b]0;Terminal App\x1b\\");

        assert_eq!(
            client.set_surface_title(0, "Bad"),
            Err(NvModStatus::InvalidArg)
        );
        assert_eq!(
            client.set_surface_title(2, "Bad"),
            Err(NvModStatus::InvalidArg)
        );
        assert_eq!(
            client.set_surface_title(SurfaceId::ROOT.raw(), "Has\0Nul"),
            Err(NvModStatus::InvalidArg)
        );

        assert_eq!(
            client.set_app_presence(AppPresence::Accessory),
            Err(NvModStatus::Unsupported)
        );
        assert_eq!(
            client.set_app_badge(Some("3".into())),
            Err(NvModStatus::Unsupported)
        );
        assert_eq!(
            client.open_surface(SurfaceOpenSpec::secondary_singleton("s", "S", 200.0, 200.0)),
            Err(NvModStatus::Unsupported)
        );
        assert_eq!(
            client.toggle_surface(SurfaceOpenSpec::secondary_singleton("s", "S", 200.0, 200.0)),
            Err(NvModStatus::Unsupported)
        );
        assert_eq!(
            client.focus_surface(SurfaceId::ROOT.raw()),
            Err(NvModStatus::Unsupported)
        );
        assert_eq!(
            client.set_surface_bounds(
                SurfaceId::ROOT.raw(),
                ScreenRect::new(0.0, 0.0, 320.0, 240.0),
            ),
            Err(NvModStatus::Unsupported)
        );
        assert_eq!(
            client.set_surface_state(SurfaceId::ROOT.raw(), SceneState::Maximized),
            Err(NvModStatus::Unsupported)
        );
        assert_eq!(
            client.reanchor_flyout(FlyoutReanchorSpec {
                surface_id: 2,
                anchor_kind: FlyoutAnchorKind::ScreenRect,
                anchor_id: 0,
                anchor_rect: Some(ScreenRect::new(0.0, 0.0, 10.0, 10.0)),
                preferred_edge: FlyoutEdge::Bottom,
            }),
            Err(NvModStatus::Unsupported)
        );
        assert_eq!(
            client.respond_close_request(SurfaceId::ROOT.raw(), true),
            Err(NvModStatus::Unsupported)
        );

        assert_eq!(client.close_surface(2, true), Err(NvModStatus::InvalidArg));
        assert!(!scene.quit_requested());

        client
            .close_surface(SurfaceId::ROOT.raw(), false)
            .expect("close_surface ROOT");
        assert!(scene.quit_requested());
        assert_eq!(wakes.load(Ordering::Acquire), 2);

        let wakes2 = Arc::new(AtomicUsize::new(0));
        let wakes2_cb = Arc::clone(&wakes2);
        let scene2 = TuiAppScene::new(
            Viewport {
                width: 320.0,
                height: 192.0,
                scale_factor: 1.0,
            },
            Arc::new(move || {
                wakes2_cb.fetch_add(1, Ordering::AcqRel);
            }),
        );
        assert!(!scene2.quit_requested());
        scene2.request_app_quit().expect("request_app_quit");
        assert!(scene2.quit_requested());
        assert_eq!(wakes2.load(Ordering::Acquire), 1);
    }
}
