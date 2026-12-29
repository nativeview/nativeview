//! `nativeview-app-scene-web` state machine over a mock browser realization (the contract
//! `web/js/host.js` implements; the real host runs in `nativeview-codegen`'s
//! `hybrid_web_host_glue`):
//! - SSR / headless zero-panic all-false capability & `Unsupported` contract
//! - Browser Extension mode (badge, status-item anchor, `800×600` intrinsic sizing)
//! - Document Picture-in-Picture supported vs unsupported
//! - Standard Web / PWA (`window.open` popup-blocker rollback, DOM `[popover]`, displays)
//! - Browser-side closes routed through `WebAppScene::browser_event_sink` (hibernate, close,
//!   child surfaces, unknown ids), drop closes every realized surface
//! - Direct-FFI `NvModAppSceneHostOps` / `DirectAppSceneClient` roundtrip + zero-alloc `capabilities()`

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use nativeview_abi::{NvModStatus, SurfaceId, SurfaceToken};
use nativeview_app_scene::spec::AppSceneBackend as Browser;
use nativeview_app_scene::{
    emit_app_scene_surface_lifecycle, AppPresence, AppSceneCapabilities,
    DirectAppSceneClient, DismissPolicy, DisplayInfo, FlyoutAnchorKind, FlyoutEdge,
    FlyoutReanchorSpec, SceneState, ScreenRect, Size2f, SurfaceLifecycleKind, SurfaceOpenSpec,
    SurfaceRole,
};
use nativeview_app_scene_web::{WebAppScene, EXTENSION_POPUP_MAX_HEIGHT_PX, EXTENSION_POPUP_MAX_WIDTH_PX};
use nativeview_host_services::ServiceError;
use nativeview_test_support::{install_counting_allocator, measure_allocs};

install_counting_allocator!();

/// Browser surface ids are unique across scenes (one JS host per wasm instance).
static NEXT_ID: AtomicU32 = AtomicU32::new(100);

#[derive(Clone, Copy, Default)]
struct Env {
    extension: bool,
    pip: bool,
    popover: bool,
    badge: bool,
}

const PWA: Env = Env { extension: false, pip: false, popover: true, badge: true };
const EXTENSION: Env = Env { extension: true, pip: false, popover: true, badge: true };

#[derive(Default)]
struct Calls {
    badges: Vec<Option<String>>,
    /// `(id, role, title, bounds, transient, initial_props)` per realization.
    opened: Vec<(u32, SurfaceRole, String, ScreenRect, bool, Vec<u8>)>,
    closed: Vec<u32>,
    states: Vec<(u32, SceneState)>,
    focused: Vec<u32>,
    titles: Vec<(u32, String)>,
    bounds: Vec<(u32, ScreenRect)>,
    block_popups: bool,
    fail_set_bounds: bool,
    returned_id: Option<u32>,
}

struct MockBrowser {
    env: Env,
    calls: Mutex<Calls>,
}

impl MockBrowser {
    fn new(env: Env) -> Arc<Self> {
        Arc::new(Self { env, calls: Mutex::new(Calls::default()) })
    }

    fn calls(&self) -> MutexGuard<'_, Calls> {
        self.calls.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn scene(self: &Arc<Self>) -> WebAppScene {
        WebAppScene::with_browser(Arc::clone(self) as Arc<dyn Browser>)
    }
}

/// The browser closes `sid` on its own (`surfaceLifecycle` from the JS host).
fn browser_closes(sid: SurfaceId, kind: SurfaceLifecycleKind) -> NvModStatus {
    let rc = emit_app_scene_surface_lifecycle(WebAppScene::browser_event_sink(), SurfaceToken::NULL, sid.raw(), kind);
    NvModStatus::try_from_i32(rc.as_i32()).expect("status")
}

impl Browser for MockBrowser {
    fn capabilities(&self) -> Result<AppSceneCapabilities, NvModStatus> {
        let e = self.env;
        Ok(AppSceneCapabilities {
            supports_multi_surface: true,
            supports_accessory_mode: false,
            supports_anchored_flyout: e.extension || e.popover,
            supports_status_item_anchor: e.extension,
            supports_global_positioning: false,
            supports_sheet: false,
            supports_pip: e.pip,
            supports_backdrop_material: false,
            supports_app_badge: e.extension || e.badge,
            reserved0: 0,
            reserved1: 0,
            reserved2: 0,
        })
    }
    fn set_app_presence(&self, presence: AppPresence) -> Result<(), NvModStatus> {
        if presence == AppPresence::Standard { Ok(()) } else { Err(NvModStatus::Unsupported) }
    }
    fn set_app_badge(&self, label: Option<String>) -> Result<(), NvModStatus> {
        self.calls().badges.push(label);
        Ok(())
    }
    fn set_app_progress(&self, _progress: nativeview_app_scene::AppProgress) -> Result<(), NvModStatus> {
        Ok(())
    }

    fn request_app_quit(&self) -> Result<(), NvModStatus> {
        Err(NvModStatus::Unsupported)
    }
    fn open_surface(&self, spec: SurfaceOpenSpec) -> Result<u32, NvModStatus> {
        let supported = match spec.role {
            SurfaceRole::PictureInPicture => self.env.pip,
            SurfaceRole::AnchoredFlyout if spec.anchor_kind == FlyoutAnchorKind::StatusItem => self.env.extension,
            SurfaceRole::AnchoredFlyout => self.env.popover,
            SurfaceRole::Sheet => false,
            _ => true,
        };
        if !supported {
            return Err(NvModStatus::Unsupported);
        }
        let mut calls = self.calls();
        if calls.block_popups && matches!(spec.role, SurfaceRole::Secondary | SurfaceRole::FloatingPanel) {
            return Err(NvModStatus::PermissionDenied);
        }
        let id = calls.returned_id.unwrap_or_else(|| NEXT_ID.fetch_add(1, Ordering::Relaxed));
        let transient = spec.dismiss == DismissPolicy::Transient;
        calls.opened.push((id, spec.role, spec.title, spec.initial_bounds, transient, spec.initial_props));
        Ok(id)
    }
    fn toggle_surface(&self, _spec: SurfaceOpenSpec) -> Result<Option<u32>, NvModStatus> {
        unreachable!("WebAppScene never forwards toggle_surface")
    }
    fn close_surface(&self, surface_id: u32, _force: bool) -> Result<(), NvModStatus> {
        self.calls().closed.push(surface_id);
        Ok(())
    }
    fn focus_surface(&self, surface_id: u32) -> Result<(), NvModStatus> {
        self.calls().focused.push(surface_id);
        Ok(())
    }
    fn set_surface_title(&self, surface_id: u32, title: &str) -> Result<(), NvModStatus> {
        self.calls().titles.push((surface_id, title.to_owned()));
        Ok(())
    }
    fn set_surface_bounds(&self, surface_id: u32, bounds: ScreenRect) -> Result<(), NvModStatus> {
        let mut calls = self.calls();
        if calls.fail_set_bounds {
            return Err(NvModStatus::Unsupported);
        }
        calls.bounds.push((surface_id, bounds));
        Ok(())
    }
    fn set_surface_state(&self, surface_id: u32, state: SceneState) -> Result<(), NvModStatus> {
        self.calls().states.push((surface_id, state));
        Ok(())
    }
    fn reanchor_flyout(&self, _spec: FlyoutReanchorSpec) -> Result<(), NvModStatus> {
        unreachable!("WebAppScene never forwards reanchor_flyout")
    }
    fn respond_close_request(&self, _surface_id: u32, _allow: bool) -> Result<(), NvModStatus> {
        unreachable!("WebAppScene never forwards respond_close_request")
    }
    fn list_displays(&self) -> Result<Vec<DisplayInfo>, NvModStatus> {
        Ok(vec![DisplayInfo {
            display_id: 1,
            bounds_x: 0.0,
            bounds_y: 0.0,
            bounds_width: 1920.0,
            bounds_height: 1080.0,
            work_x: 0.0,
            work_y: 0.0,
            work_width: 1440.0,
            work_height: 900.0,
            scale_factor: 2.0,
            is_primary: true,
            reserved0: 0,
            reserved1: 0,
            reserved2: 0,
        }])
    }
}

#[test]
fn ssr_headless_reports_all_false_capabilities_and_unsupported_without_panics() {
    let scene = WebAppScene::new();
    let (caps_res, allocs) = measure_allocs(|| scene.capabilities());
    assert_eq!(allocs.allocs, 0, "capabilities() must perform 0 heap allocations");
    let caps = caps_res.expect("capabilities ok");
    assert!(!caps.supports_multi_surface && !caps.supports_accessory_mode && !caps.supports_anchored_flyout);
    assert!(!caps.supports_status_item_anchor && !caps.supports_global_positioning && !caps.supports_sheet);
    assert!(!caps.supports_pip && !caps.supports_backdrop_material && !caps.supports_app_badge);

    assert_eq!(scene.set_app_presence(AppPresence::Standard), Err(NvModStatus::Unsupported));
    assert_eq!(scene.set_app_badge(Some("3".into())), Err(NvModStatus::Unsupported));
    scene.set_app_progress(nativeview_app_scene::AppProgress::Error(255)).unwrap();
    assert_eq!(scene.badge(), None, "a rejected badge is not recorded");
    assert_eq!(scene.request_app_quit(), Err(NvModStatus::Unsupported));
    assert_eq!(
        scene.open_surface(SurfaceOpenSpec::primary("main", "App", 800.0, 600.0)),
        Err(NvModStatus::Unsupported)
    );
    assert_eq!(
        scene.toggle_surface(SurfaceOpenSpec::status_flyout("tray", 1, None, Size2f::new(300.0, 200.0))),
        Err(NvModStatus::Unsupported)
    );
    assert_eq!(scene.open_surface_count(), 0);
    assert_eq!(scene.list_displays(), Err(NvModStatus::Unsupported));
    assert_eq!(scene.close_surface(7, true), Err(NvModStatus::InvalidArg));
}

#[test]
fn extension_mode_caps_badge_and_800x600_intrinsic_popup_clamping() {
    let browser = MockBrowser::new(EXTENSION);
    let scene = browser.scene();
    let caps = scene.capabilities().unwrap();
    assert!(caps.supports_anchored_flyout && caps.supports_status_item_anchor && caps.supports_app_badge);

    scene.set_app_badge(Some("9+".into())).unwrap();
    scene.set_app_badge(None).unwrap();
    assert_eq!(browser.calls().badges, vec![Some("9+".to_owned()), None]);
    assert_eq!(scene.badge(), None);
    assert!(scene.set_app_badge(Some("x".repeat(4096))).is_err(), "Rust validates before the browser");
    assert_eq!(browser.calls().badges.len(), 2);

    let mut spec = SurfaceOpenSpec::status_flyout("popup", 1, None, Size2f::new(1200.0, 900.0));
    spec.min_size = Some(Size2f::new(240.0, 180.0));
    let sid_raw = scene.open_surface(spec).unwrap();
    let sid = SurfaceId::from_raw(sid_raw).unwrap();
    let full = ScreenRect::new(0.0, 0.0, EXTENSION_POPUP_MAX_WIDTH_PX, EXTENSION_POPUP_MAX_HEIGHT_PX);
    assert_eq!(scene.surface_bounds(sid), Some(full));
    assert_eq!(browser.calls().opened[0].3, full, "the browser realizes the clamped popup document");

    assert_eq!(scene.apply_intrinsic_popup_size(sid, Size2f::new(120.0, 80.0)).unwrap(), Size2f::new(240.0, 180.0));
    assert_eq!(scene.apply_intrinsic_popup_size(sid, Size2f::new(950.0, 720.0)).unwrap(), Size2f::new(800.0, 600.0));
    assert_eq!(browser.calls().bounds.last().unwrap(), &(sid_raw, full));
    scene.set_surface_bounds(sid_raw, ScreenRect::new(40.0, 40.0, 100.0, 100.0)).unwrap();
    assert_eq!(scene.surface_bounds(sid), Some(ScreenRect::new(0.0, 0.0, 240.0, 180.0)));

    // Reanchoring the popup document itself never moves it (the browser places it at its action).
    let before = browser.calls().bounds.len();
    scene
        .reanchor_flyout(FlyoutReanchorSpec {
            surface_id: sid_raw,
            anchor_kind: FlyoutAnchorKind::StatusItem,
            anchor_id: 1,
            anchor_rect: Some(ScreenRect::new(10.0, 0.0, 20.0, 20.0)),
            preferred_edge: FlyoutEdge::Bottom,
        })
        .unwrap();
    assert_eq!(browser.calls().bounds.len(), before);
}

#[test]
fn document_pip_supported_vs_unsupported_and_initial_props_reach_the_browser() {
    let with_pip = MockBrowser::new(Env { pip: true, ..PWA });
    let scene = with_pip.scene();
    assert!(scene.capabilities().unwrap().supports_pip);
    let spec = SurfaceOpenSpec::picture_in_picture("player", "Player", 420.0, 240.0).with_initial_props(vec![1, 2, 3]);
    let sid = scene.open_surface(spec).unwrap();
    {
        let calls = with_pip.calls();
        let (id, role, title, _, _, props) = &calls.opened[0];
        assert_eq!((*id, *role, title.as_str(), props.as_slice()), (sid, SurfaceRole::PictureInPicture, "Player", &[1u8, 2, 3][..]));
    }
    scene.close_surface(sid, true).unwrap();
    assert_eq!(scene.open_surface_count(), 0);
    assert_eq!(with_pip.calls().closed, vec![sid]);

    let no_pip = MockBrowser::new(PWA);
    let scene = no_pip.scene();
    assert!(!scene.capabilities().unwrap().supports_pip);
    assert_eq!(
        scene.open_surface(SurfaceOpenSpec::picture_in_picture("p", "P", 320.0, 180.0)),
        Err(NvModStatus::Unsupported)
    );
    assert_eq!(scene.open_surface_count(), 0, "an unsupported surface never enters the window manager");
}

#[test]
fn standard_web_popup_blocker_popover_placement_titles_and_displays() {
    let browser = MockBrowser::new(PWA);
    let scene = browser.scene();
    assert!(scene.set_app_presence(AppPresence::Standard).is_ok());
    assert_eq!(scene.set_app_presence(AppPresence::Accessory), Err(NvModStatus::Unsupported));
    assert_eq!(
        scene.open_surface(SurfaceOpenSpec::status_flyout("tray", 1, None, Size2f::new(300.0, 200.0))),
        Err(NvModStatus::Unsupported)
    );
    let primary_raw = scene.open_surface(SurfaceOpenSpec::primary("root", "PWA", 1200.0, 800.0)).unwrap();
    let primary = SurfaceId::from_raw(primary_raw).unwrap();
    assert_eq!(
        scene.open_surface(SurfaceOpenSpec::sheet("s", primary, "S", Size2f::new(200.0, 100.0))),
        Err(NvModStatus::Unsupported)
    );
    let flyout_spec = SurfaceOpenSpec::surface_flyout(
        "menu",
        primary,
        ScreenRect::new(1380.0, 20.0, 40.0, 24.0),
        Size2f::new(260.0, 180.0),
    );
    let flyout_raw = scene.open_surface(flyout_spec).unwrap();
    let flyout = SurfaceId::from_raw(flyout_raw).unwrap();
    let (_, role, _, rect, transient, _) = browser.calls().opened[1].clone();
    assert_eq!(role, SurfaceRole::AnchoredFlyout);
    assert!(transient);
    assert!(rect.x + rect.width <= 1440.0, "placed inside the work area: {rect:?}");

    scene
        .reanchor_flyout(FlyoutReanchorSpec {
            surface_id: flyout_raw,
            anchor_kind: FlyoutAnchorKind::ScreenRect,
            anchor_id: 0,
            anchor_rect: Some(ScreenRect::new(100.0, 100.0, 40.0, 20.0)),
            preferred_edge: FlyoutEdge::Bottom,
        })
        .unwrap();
    assert_eq!(browser.calls().bounds.last().unwrap().1, scene.surface_bounds(flyout).unwrap());
    assert_eq!(
        scene.reanchor_flyout(FlyoutReanchorSpec {
            surface_id: flyout_raw,
            anchor_kind: FlyoutAnchorKind::StatusItem,
            anchor_id: 1,
            anchor_rect: None,
            preferred_edge: FlyoutEdge::Bottom,
        }),
        Err(NvModStatus::Unsupported)
    );

    browser.calls().block_popups = true;
    let before = scene.open_surface_count();
    let blocked = scene.open_surface(SurfaceOpenSpec::secondary_singleton("settings", "Settings", 640.0, 480.0));
    assert_eq!(blocked, Err(NvModStatus::PermissionDenied));
    assert_eq!(scene.open_surface_count(), before, "a blocked popup leaves no window-manager entry");

    browser.calls().block_popups = false;
    let settings = SurfaceOpenSpec::secondary_singleton("settings", "Settings", 640.0, 480.0);
    let secondary = scene.open_surface(settings.clone()).unwrap();
    assert_eq!(scene.open_surface(settings).unwrap(), secondary, "singleton reuse");
    assert_eq!(browser.calls().focused, vec![secondary]);
    scene.set_surface_title(secondary, "Preferences").unwrap();
    assert_eq!(browser.calls().titles, vec![(secondary, "Preferences".to_owned())]);
    assert!(scene.set_surface_title(secondary, "a\0b").is_err(), "validated in Rust");
    scene.set_surface_state(secondary, SceneState::Minimized).unwrap();
    assert!(browser.calls().states.is_empty(), "the browser only sees hibernation changes");
    scene.set_surface_state(secondary, SceneState::Hibernated).unwrap();
    scene.set_surface_state(secondary, SceneState::Normal).unwrap();
    assert_eq!(
        browser.calls().states,
        vec![(secondary, SceneState::Hibernated), (secondary, SceneState::Normal)]
    );
    scene.close_surface(secondary, true).unwrap();
    assert_eq!(browser.calls().closed, vec![secondary]);

    let displays = scene.list_displays().unwrap();
    assert_eq!((displays[0].work_width, displays[0].scale_factor), (1440.0, 2.0));
}

#[test]
fn browser_closes_route_to_the_owning_scene_hibernate_close_children_and_drop() {
    let d1 = MockBrowser::new(PWA);
    let d2 = MockBrowser::new(PWA);
    let s1 = d1.scene();
    let s2 = d2.scene();

    let mut primary_spec = SurfaceOpenSpec::primary("main", "Main", 600.0, 400.0);
    primary_spec.initial_bounds.x = 100.0;
    primary_spec.initial_bounds.y = 50.0;
    let primary_raw = s1.open_surface(primary_spec).unwrap();
    let primary = SurfaceId::from_raw(primary_raw).unwrap();
    let other_raw = s2.open_surface(SurfaceOpenSpec::primary("main", "Other", 600.0, 400.0)).unwrap();
    let other = SurfaceId::from_raw(other_raw).unwrap();

    let mut menu = SurfaceOpenSpec::surface_flyout(
        "menu",
        primary,
        ScreenRect::new(10.0, 20.0, 80.0, 24.0),
        Size2f::new(220.0, 160.0),
    );
    menu.singleton = true;
    menu.hibernate_on_dismiss = true;
    let flyout_raw = s1.open_surface(menu.clone()).unwrap();
    let flyout = SurfaceId::from_raw(flyout_raw).unwrap();
    assert!(matches!(s1.apply_intrinsic_popup_size(flyout, Size2f::new(300.0, 200.0)), Err(ServiceError::Unsupported)));

    let reanchor = FlyoutReanchorSpec {
        surface_id: flyout_raw,
        anchor_kind: FlyoutAnchorKind::SurfaceRect,
        anchor_id: primary_raw,
        anchor_rect: Some(ScreenRect::new(20.0, 30.0, 40.0, 20.0)),
        preferred_edge: FlyoutEdge::Bottom,
    };
    s1.reanchor_flyout(reanchor.clone()).unwrap();
    // Parent (100,50) + anchor (20,30,40,20): center x = 140 -> 140 - 110 = 30, y = 80 + 20 + 6 = 106.
    let placed = s1.surface_bounds(flyout).unwrap();
    assert_eq!((placed.x, placed.y), (30.0, 106.0));
    d1.calls().fail_set_bounds = true;
    assert!(s1.reanchor_flyout(reanchor).is_err(), "browser errors propagate");
    d1.calls().fail_set_bounds = false;

    // Light dismiss of a hibernate-on-dismiss flyout hibernates it; reopening wakes the same surface.
    assert_eq!(browser_closes(flyout, SurfaceLifecycleKind::DismissedOutside), NvModStatus::Ok);
    assert_eq!(s1.open_surface_count(), 2);
    assert!(d1.calls().closed.is_empty(), "the host already tore the popover down");
    assert_eq!(s1.open_surface(menu).unwrap(), flyout_raw);
    assert_eq!(d1.calls().states, vec![(flyout_raw, SceneState::Normal)]);
    s1.close_surface(flyout_raw, false).unwrap();
    assert_eq!(d1.calls().states.last().unwrap(), &(flyout_raw, SceneState::Hibernated));

    // min/max clamping happens before the browser sees the bounds.
    let mut bounded = SurfaceOpenSpec::secondary_singleton("bounded", "Bounded", 300.0, 200.0);
    bounded.min_size = Some(Size2f::new(200.0, 150.0));
    bounded.max_size = Some(Size2f::new(400.0, 300.0));
    let bsid_raw = s1.open_surface(bounded).unwrap();
    let bsid = SurfaceId::from_raw(bsid_raw).unwrap();
    s1.set_surface_bounds(bsid_raw, ScreenRect::new(0.0, 0.0, 900.0, 50.0)).unwrap();
    let sent = d1.calls().bounds.last().copied().unwrap().1;
    assert_eq!((sent.width, sent.height), (400.0, 150.0));

    // A browser-closed window closes the browser side of the flyout anchored in it too.
    let child = SurfaceOpenSpec::surface_flyout("child", bsid, ScreenRect::new(5.0, 5.0, 10.0, 10.0), Size2f::new(50.0, 40.0));
    let csid_raw = s1.open_surface(child).unwrap();
    let csid = SurfaceId::from_raw(csid_raw).unwrap();
    assert_eq!(browser_closes(bsid, SurfaceLifecycleKind::Closed), NvModStatus::Ok);
    assert!(s1.surface_bounds(bsid).is_none() && s1.surface_bounds(csid).is_none());
    let closed = d1.calls().closed.clone();
    assert!(closed.contains(&bsid_raw) && closed.contains(&csid_raw), "{closed:?}");

    // Unknown ids and non-close lifecycle kinds are rejected, the other scene is untouched.
    assert_eq!(browser_closes(bsid, SurfaceLifecycleKind::Closed), NvModStatus::NotFound);
    assert_eq!(browser_closes(other, SurfaceLifecycleKind::Focused), NvModStatus::InvalidArg);
    assert_eq!(s2.open_surface_count(), 1);

    // Dropping a scene closes every surface it realized, and only those.
    let open = [primary_raw, flyout_raw];
    drop(s1);
    let closed = d1.calls().closed.clone();
    assert!(open.iter().all(|id| closed.contains(id)), "{closed:?}");
    assert!(d2.calls().closed.is_empty());
    assert_eq!(browser_closes(primary, SurfaceLifecycleKind::Closed), NvModStatus::NotFound);
}

#[test]
fn browser_ids_that_cannot_be_tracked_are_internal_errors() {
    let browser = MockBrowser::new(PWA);
    let scene = browser.scene();
    browser.calls().returned_id = Some(0);
    assert_eq!(
        scene.open_surface(SurfaceOpenSpec::primary("a", "A", 10.0, 10.0)),
        Err(NvModStatus::InternalError)
    );
    browser.calls().returned_id = Some(NEXT_ID.fetch_add(1, Ordering::Relaxed));
    let sid_raw = scene.open_surface(SurfaceOpenSpec::primary("a", "A", 10.0, 10.0)).unwrap();
    let sid = SurfaceId::from_raw(sid_raw).unwrap();
    assert_eq!(
        scene.open_surface(SurfaceOpenSpec::primary("b", "B", 10.0, 10.0)),
        Err(NvModStatus::InternalError)
    );
    assert_eq!(scene.open_surface_count(), 1);
    assert!(browser.calls().closed.is_empty(), "a reused id never closes the surface that owns it");
    assert!(scene.surface_bounds(sid).is_some());
}

#[test]
fn direct_ffi_host_ops_roundtrip_and_dismiss_policy() {
    let scene = Arc::new(MockBrowser::new(Env { pip: true, ..EXTENSION }).scene());
    let ops = Arc::clone(&scene).into_host_ops();
    let client = DirectAppSceneClient::from_owned_ops(&ops, SurfaceToken::NULL).expect("direct client");

    let reported = client.capabilities().expect("capabilities");
    assert!(reported.supports_status_item_anchor && reported.supports_pip);
    client.set_app_badge(Some("7".to_owned())).expect("set badge");
    assert_eq!(scene.badge().as_deref(), Some("7"));

    let mut spec = SurfaceOpenSpec::status_flyout("pop", 1, None, Size2f::new(360.0, 420.0));
    spec.dismiss = DismissPolicy::Transient;
    assert!(client.toggle_surface(spec.clone()).expect("toggle open").is_some());
    assert!(client.toggle_surface(spec).expect("toggle close").is_none());

    let mut bad = SurfaceOpenSpec::primary("", "Bad", 300.0, 200.0);
    bad.surface_key.clear();
    assert_eq!(client.open_surface(bad), Err(NvModStatus::InvalidArg));
}

#[test]
fn web_app_scene_resolves_screen_anchor_and_applies_morph_frame() {
    let browser = MockBrowser::new(Env { pip: false, ..EXTENSION });
    let scene = browser.scene();
    let spec = SurfaceOpenSpec::status_flyout("morph-pop", 1, None, Size2f::new(320.0, 180.0));
    let raw_id = scene.open_surface(spec).expect("open popover");
    let sid = SurfaceId::from_raw(raw_id).expect("valid surface id");

    let anchor = scene.resolve_screen_anchor(
        ScreenRect::new(1120.0, 4.0, 28.0, 24.0),
        nativeview_interop::BarEdge::Top,
        false,
    );
    assert!(anchor.work_area.width > 0.0 && anchor.work_area.height > 0.0);
    assert_eq!(anchor.bar_edge, nativeview_interop::BarEdge::Top);

    let mut engine = nativeview_app_scene::DetentMorphEngine::menu_bar_defaults(
        anchor,
        nativeview_app_scene::DetentMorphConfig::default(),
    );
    engine.select_detent(1);
    let frame = engine.tick(1.0 / 60.0, true);
    scene.apply_morph_frame(sid, frame).expect("apply morph frame");
    let stored = scene.surface_morph(sid).expect("stored morph frame");
    assert_eq!(stored.corner_radius, frame.corner_radius);
    assert_eq!(stored.bounds, frame.bounds);
    assert_eq!(scene.surface_bounds(sid), Some(frame.bounds));
}
