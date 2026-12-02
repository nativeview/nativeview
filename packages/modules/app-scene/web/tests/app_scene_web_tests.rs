//! Comprehensive unit tests for `nve-app-scene-web`:
//! - SSR / headless zero-panic all-false capability & `Unsupported` contract
//! - Browser Extension mode (`chrome.action` badge, status-item anchor, `800×600` intrinsic sizing)
//! - Document Picture-in-Picture (`supports_pip` true vs false)
//! - Standard Web / PWA (`window.open` popup-blocker rollback, DOM `[popover]`, `navigator.setAppBadge`, `list_displays`)
//! - Direct-FFI `NveModAppSceneHostOps` / `DirectAppSceneClient` roundtrip + zero-alloc `capabilities()`

use std::sync::{Arc, Mutex};

use nve_abi::{NveModStatus, SurfaceId, SurfaceToken};
use nve_app_scene::generated::AppSceneBackend as GeneratedAppSceneBackend;
use nve_app_scene::{
    AppPresence, AppSceneBackend, DirectAppSceneClient, DismissPolicy, DisplayInfo,
    FlyoutAnchorKind, FlyoutEdge, FlyoutReanchorSpec, SceneState, ScreenRect, Size2f,
    SurfaceOpenSpec, SurfaceRole,
};
use nve_app_scene_web::{
    clamp_extension_popup_size, display_info_from_web_metrics, parse_navigator_badge_count,
    WebAppScene, WebEnvironmentCaps, WebSceneDriver, EXTENSION_POPUP_MAX_HEIGHT_PX,
    EXTENSION_POPUP_MAX_WIDTH_PX, WEB_CAP_BACKDROP_FILTER, WEB_CAP_BROWSER, WEB_CAP_DOCUMENT_PIP,
    WEB_CAP_EXTENSION_ACTION, WEB_CAP_EXTENSION_POPUP, WEB_CAP_NAVIGATOR_BADGE,
    WEB_CAP_POPOVER_API,
};
use nve_host_services::ServiceError;
use nve_test_support::{install_counting_allocator, measure_allocs};

install_counting_allocator!();

#[derive(Default)]
struct MockDriverState {
    caps: WebEnvironmentCaps,
    badges: Vec<Option<String>>,
    popup_sizes: Vec<Size2f>,
    opened_secondary: Vec<(SurfaceId, String, f32, f32)>,
    opened_pip: Vec<(SurfaceId, String, f32, f32)>,
    opened_popovers: Vec<(SurfaceId, ScreenRect, bool)>,
    closed: Vec<(SurfaceId, SurfaceRole)>,
    focused: Vec<SurfaceId>,
    titles: Vec<(SurfaceId, String)>,
    bounds: Vec<(SurfaceId, ScreenRect)>,
    displays: Vec<DisplayInfo>,
    block_secondary_popups: bool,
}

struct MockWebDriver {
    state: Mutex<MockDriverState>,
}

impl MockWebDriver {
    fn new(caps: WebEnvironmentCaps) -> Arc<Self> {
        let mut st = MockDriverState {
            caps,
            ..Default::default()
        };
        if caps.is_browser {
            st.displays.push(display_info_from_web_metrics(
                1920.0, 1080.0, 0.0, 25.0, 1920.0, 1055.0, 0.0, 0.0, 1440.0, 900.0, 2.0,
            ));
        }
        Arc::new(Self {
            state: Mutex::new(st),
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, MockDriverState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl WebSceneDriver for MockWebDriver {
    fn environment_caps(&self) -> WebEnvironmentCaps {
        self.lock().caps
    }

    fn set_badge(&self, label: Option<&str>) -> Result<(), ServiceError> {
        let mut st = self.lock();
        if !st.caps.is_browser || (!st.caps.is_extension_mode() && !st.caps.has_navigator_badge) {
            return Err(ServiceError::Unsupported);
        }
        st.badges.push(label.map(str::to_owned));
        Ok(())
    }

    fn apply_extension_popup_size(&self, width: f32, height: f32) -> Result<Size2f, ServiceError> {
        let mut st = self.lock();
        if !st.caps.is_extension_mode() {
            return Err(ServiceError::Unsupported);
        }
        let clamped = clamp_extension_popup_size(width, height, None, None);
        st.popup_sizes.push(clamped);
        Ok(clamped)
    }

    fn open_secondary_window(
        &self,
        surface_id: SurfaceId,
        title: &str,
        width: f32,
        height: f32,
    ) -> Result<(), ServiceError> {
        let mut st = self.lock();
        if st.block_secondary_popups {
            return Err(ServiceError::PermissionDenied);
        }
        st.opened_secondary
            .push((surface_id, title.to_owned(), width, height));
        Ok(())
    }

    fn open_document_pip(
        &self,
        surface_id: SurfaceId,
        title: &str,
        width: f32,
        height: f32,
    ) -> Result<(), ServiceError> {
        let mut st = self.lock();
        if !st.caps.has_document_pip {
            return Err(ServiceError::Unsupported);
        }
        st.opened_pip
            .push((surface_id, title.to_owned(), width, height));
        Ok(())
    }

    fn open_dom_popover(
        &self,
        surface_id: SurfaceId,
        bounds: ScreenRect,
        transient: bool,
    ) -> Result<(), ServiceError> {
        self.lock()
            .opened_popovers
            .push((surface_id, bounds, transient));
        Ok(())
    }

    fn close_surface(&self, surface_id: SurfaceId, role: SurfaceRole) {
        self.lock().closed.push((surface_id, role));
    }

    fn focus_surface(&self, surface_id: SurfaceId, _role: SurfaceRole) -> Result<(), ServiceError> {
        self.lock().focused.push(surface_id);
        Ok(())
    }

    fn set_surface_title(
        &self,
        surface_id: SurfaceId,
        _role: SurfaceRole,
        title: &str,
    ) -> Result<(), ServiceError> {
        self.lock().titles.push((surface_id, title.to_owned()));
        Ok(())
    }

    fn set_surface_bounds(
        &self,
        surface_id: SurfaceId,
        role: SurfaceRole,
        bounds: ScreenRect,
    ) -> Result<ScreenRect, ServiceError> {
        let mut st = self.lock();
        let actual = if role == SurfaceRole::AnchoredFlyout && st.caps.is_extension_mode() {
            let c = clamp_extension_popup_size(bounds.width, bounds.height, None, None);
            st.popup_sizes.push(c);
            ScreenRect::new(0.0, 0.0, c.width, c.height)
        } else {
            bounds
        };
        st.bounds.push((surface_id, actual));
        Ok(actual)
    }

    fn list_displays(&self) -> Result<Vec<DisplayInfo>, ServiceError> {
        let st = self.lock();
        if !st.caps.is_browser {
            return Err(ServiceError::Unsupported);
        }
        Ok(st.displays.clone())
    }
}

#[test]
fn ssr_headless_reports_all_false_capabilities_and_unsupported_without_panics() {
    let scene = WebAppScene::new();
    let (caps_res, allocs) = measure_allocs(|| scene.capabilities());
    assert_eq!(allocs.allocs, 0, "capabilities() must perform 0 heap allocations");
    let caps = caps_res.expect("capabilities ok");
    assert!(!caps.supports_multi_surface);
    assert!(!caps.supports_accessory_mode);
    assert!(!caps.supports_anchored_flyout);
    assert!(!caps.supports_status_item_anchor);
    assert!(!caps.supports_global_positioning);
    assert!(!caps.supports_sheet);
    assert!(!caps.supports_pip);
    assert!(!caps.supports_backdrop_material);
    assert!(!caps.supports_app_badge);

    assert!(matches!(
        scene.set_app_presence(AppPresence::Standard),
        Err(ServiceError::Unsupported)
    ));
    assert!(matches!(
        scene.set_app_badge(Some("3".into())),
        Err(ServiceError::Unsupported)
    ));
    assert!(matches!(
        scene.request_app_quit(),
        Err(ServiceError::Unsupported)
    ));
    assert!(matches!(
        scene.open_surface(SurfaceOpenSpec::primary("main", "App", 800.0, 600.0)),
        Err(ServiceError::Unsupported)
    ));
    assert!(matches!(scene.list_displays(), Err(ServiceError::Unsupported)));
}

#[test]
fn extension_mode_caps_badge_and_800x600_intrinsic_popup_clamping() {
    let ext_caps = WebEnvironmentCaps::from_bits(
        WEB_CAP_BROWSER | WEB_CAP_EXTENSION_ACTION | WEB_CAP_EXTENSION_POPUP | WEB_CAP_BACKDROP_FILTER,
    );
    let driver = MockWebDriver::new(ext_caps);
    let scene = WebAppScene::with_driver(Arc::clone(&driver) as Arc<dyn WebSceneDriver>);

    let caps = scene.capabilities().unwrap();
    assert!(caps.supports_anchored_flyout);
    assert!(caps.supports_status_item_anchor);
    assert!(caps.supports_app_badge);
    assert!(!caps.supports_accessory_mode);
    assert!(!caps.supports_pip);

    // Badge updates route to extension action.
    scene.set_app_badge(Some("9+".into())).unwrap();
    scene.set_app_badge(None).unwrap();
    assert_eq!(
        driver.state.lock().unwrap().badges,
        vec![Some("9+".to_owned()), None]
    );

    // Opening a status-item flyout oversized beyond browser 800x600 clamps cleanly.
    let mut spec =
        SurfaceOpenSpec::status_flyout("popup", 1, None, Size2f::new(1200.0, 900.0));
    spec.min_size = Some(Size2f::new(240.0, 180.0));
    let sid = scene.open_surface(spec).unwrap();
    assert_eq!(
        scene.surface_bounds(sid),
        Some(ScreenRect::new(
            0.0,
            0.0,
            EXTENSION_POPUP_MAX_WIDTH_PX,
            EXTENSION_POPUP_MAX_HEIGHT_PX
        ))
    );

    // Intrinsic layout sizing updates popup dimensions and respects both min_size and 800x600 cap.
    let shrunk = scene
        .apply_intrinsic_popup_size(sid, Size2f::new(120.0, 80.0))
        .unwrap();
    assert_eq!(shrunk, Size2f::new(240.0, 180.0));

    let grown = scene
        .apply_intrinsic_popup_size(sid, Size2f::new(950.0, 720.0))
        .unwrap();
    assert_eq!(grown, Size2f::new(800.0, 600.0));
}

#[test]
fn document_pip_supported_vs_unsupported_fallback() {
    let with_pip = MockWebDriver::new(WebEnvironmentCaps::from_bits(
        WEB_CAP_BROWSER | WEB_CAP_DOCUMENT_PIP | WEB_CAP_POPOVER_API,
    ));
    let scene = WebAppScene::with_driver(Arc::clone(&with_pip) as Arc<dyn WebSceneDriver>);
    assert!(scene.capabilities().unwrap().supports_pip);

    let pip_spec = SurfaceOpenSpec::picture_in_picture("player", "Player", 420.0, 240.0);
    let sid = scene.open_surface(pip_spec).unwrap();
    assert_eq!(with_pip.state.lock().unwrap().opened_pip.len(), 1);
    assert_eq!(with_pip.state.lock().unwrap().opened_pip[0].0, sid);

    scene.close_surface(sid, true).unwrap();
    assert_eq!(scene.open_surface_count(), 0);

    // Without documentPictureInPicture, PiP honestly returns Unsupported.
    let no_pip = MockWebDriver::new(WebEnvironmentCaps::from_bits(
        WEB_CAP_BROWSER | WEB_CAP_POPOVER_API,
    ));
    let scene_no_pip = WebAppScene::with_driver(no_pip);
    assert!(!scene_no_pip.capabilities().unwrap().supports_pip);
    assert!(matches!(
        scene_no_pip.open_surface(SurfaceOpenSpec::picture_in_picture("p", "P", 320.0, 180.0)),
        Err(ServiceError::Unsupported)
    ));
}

#[test]
fn standard_web_pwa_capabilities_popup_blocker_popover_badge_and_displays() {
    let pwa_caps = WebEnvironmentCaps::from_bits(
        WEB_CAP_BROWSER | WEB_CAP_POPOVER_API | WEB_CAP_NAVIGATOR_BADGE,
    );
    let driver = MockWebDriver::new(pwa_caps);
    let scene = WebAppScene::with_driver(Arc::clone(&driver) as Arc<dyn WebSceneDriver>);

    let caps = scene.capabilities().unwrap();
    assert!(!caps.supports_accessory_mode);
    assert!(!caps.supports_status_item_anchor);
    assert!(caps.supports_multi_surface);
    assert!(caps.supports_anchored_flyout);
    assert!(caps.supports_app_badge);
    assert!(!caps.supports_pip);
    assert!(!caps.supports_sheet);

    // Presence: Accessory/Adaptive honestly Unsupported; Standard ok.
    assert!(scene.set_app_presence(AppPresence::Standard).is_ok());
    assert!(matches!(
        scene.set_app_presence(AppPresence::Accessory),
        Err(ServiceError::Unsupported)
    ));
    assert!(matches!(
        scene.set_app_presence(AppPresence::Adaptive),
        Err(ServiceError::Unsupported)
    ));

    // StatusItem anchor on regular Web/PWA is honestly rejected as Unsupported.
    assert!(matches!(
        scene.open_surface(SurfaceOpenSpec::status_flyout("tray", 1, None, Size2f::new(300.0, 200.0))),
        Err(ServiceError::Unsupported)
    ));

    // Primary + SurfaceRect DOM [popover] flyout works and clamps into display work area.
    let primary = scene
        .open_surface(SurfaceOpenSpec::primary("root", "PWA", 1200.0, 800.0))
        .unwrap();
    let flyout_spec = SurfaceOpenSpec::surface_flyout(
        "menu",
        primary,
        ScreenRect::new(1380.0, 20.0, 40.0, 24.0),
        Size2f::new(260.0, 180.0),
    );
    let flyout = scene.open_surface(flyout_spec).unwrap();
    assert_eq!(driver.state.lock().unwrap().opened_popovers.len(), 1);
    let (_, popover_rect, transient) = driver.state.lock().unwrap().opened_popovers[0];
    assert!(transient);
    assert!(popover_rect.x + popover_rect.width <= 1440.0);

    // Reanchor updates bounds.
    scene
        .reanchor_flyout(FlyoutReanchorSpec {
            surface_id: flyout.raw(),
            anchor_kind: FlyoutAnchorKind::ScreenRect,
            anchor_id: 0,
            anchor_rect: Some(ScreenRect::new(100.0, 100.0, 40.0, 20.0)),
            preferred_edge: FlyoutEdge::Bottom,
        })
        .unwrap();

    // Secondary window blocked by browser popup blocker rolls back WindowManager cleanly.
    driver.state.lock().unwrap().block_secondary_popups = true;
    let before_count = scene.open_surface_count();
    let blocked = scene.open_surface(SurfaceOpenSpec::secondary_singleton(
        "settings",
        "Settings",
        640.0,
        480.0,
    ));
    assert!(matches!(blocked, Err(ServiceError::PermissionDenied)));
    assert_eq!(
        scene.open_surface_count(),
        before_count,
        "popup-blocked secondary surface must not leak WindowManager entry"
    );

    // Unblocked secondary window opens and closes cleanly.
    driver.state.lock().unwrap().block_secondary_popups = false;
    let secondary = scene
        .open_surface(SurfaceOpenSpec::secondary_singleton(
            "settings",
            "Settings",
            640.0,
            480.0,
        ))
        .unwrap();
    scene.set_surface_title(secondary, "Preferences".into()).unwrap();
    scene.set_surface_state(secondary, SceneState::Hibernated).unwrap();
    scene.close_surface(secondary, true).unwrap();

    // Displays from screen + visualViewport + dpr.
    let displays = scene.list_displays().unwrap();
    assert_eq!(displays.len(), 1);
    assert_eq!(displays[0].bounds_width, 1920.0);
    assert_eq!(displays[0].work_width, 1440.0);
    assert_eq!(displays[0].scale_factor, 2.0);
    assert!(displays[0].is_primary);

    // Pure badge count helper.
    assert_eq!(parse_navigator_badge_count("42"), Some(42));
    assert_eq!(parse_navigator_badge_count(" 0 "), Some(0));
    assert_eq!(parse_navigator_badge_count("•"), None);
    assert_eq!(parse_navigator_badge_count(""), None);
}

#[test]
fn direct_ffi_host_ops_roundtrip_and_dismiss_policy() {
    let caps = WebEnvironmentCaps::from_bits(
        WEB_CAP_BROWSER | WEB_CAP_EXTENSION_ACTION | WEB_CAP_EXTENSION_POPUP | WEB_CAP_DOCUMENT_PIP,
    );
    let scene = Arc::new(WebAppScene::with_driver(MockWebDriver::new(caps)));
    let ops = Arc::clone(&scene).into_host_ops();
    let client =
        DirectAppSceneClient::from_owned_ops(&ops, SurfaceToken::NULL).expect("direct client");

    let reported = client.capabilities().expect("capabilities");
    assert!(reported.supports_status_item_anchor);
    assert!(reported.supports_pip);

    client.set_app_badge(Some("7".to_owned())).expect("set badge");
    assert_eq!(scene.badge().as_deref(), Some("7"));

    let mut spec = SurfaceOpenSpec::status_flyout("pop", 1, None, Size2f::new(360.0, 420.0));
    spec.dismiss = DismissPolicy::Transient;
    let opened = client.toggle_surface(spec.clone()).expect("toggle open");
    assert!(opened.is_some());
    let closed = client.toggle_surface(spec).expect("toggle close");
    assert!(closed.is_none());

    // Invalid empty surface key rejected at ingress with InvalidArg.
    let mut bad = SurfaceOpenSpec::primary("", "Bad", 300.0, 200.0);
    bad.surface_key.clear();
    assert_eq!(client.open_surface(bad), Err(NveModStatus::InvalidArg));
}
