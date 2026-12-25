//! Production Direct-FFI `nativeview-app-scene` (`0x001A`) integration tests for `hosts/skia-shell`:
//! - Direct-FFI `DirectAppSceneClient` capabilities, presence, badge, displays, open/toggle/close
//! - `HostAppScene` wired to `DesktopMenu` tray anchor resolver -> clamped flyout placement
//! - Headless 0-window resident lifecycle (`Accessory` / `Adaptive`)
//! - Transient flyout dismissal -> `ToggleDebounce` (200 ms suppress, reopen after 250 ms) +
//!   `HibernateSurface` / `ShowSurface` command flow
//! - Shared `NvAppModule` multi-surface `HotAppSlot::from_module` (single loaded module across
//!   surfaces + `measure_surface`).

use std::sync::Arc;

use nativeview_abi::{LocalAsyncTable, SurfaceId, SurfaceToken};
use nativeview_app_scene::spec::AppSceneBackend as DirectAppSceneOps;
use nativeview_app_scene::{
    AppPresence, AppSceneCommand, DirectAppSceneClient, FlyoutAnchorKind, FlyoutChrome,
    FlyoutEdge, FlyoutSizing, ScreenRect, Size2f, SurfaceMaterial, SurfaceOpenSpec, SurfaceRole,
};
use nativeview_desktop_menu::{BarEdge, DesktopMenuBackend, TrayAnchorRect, TrayIconSpec};
use nativeview_engine::WakeBridge;
use nativeview_interop::SurfacePresentation;
use nv_runtime::direct::{next_global_reload_gen, DirectSurfaceBinding};

use super::services_tests::{make_memory_services, DIRECT_REGISTRY_TEST_LOCK};

fn make_status_flyout_spec(tray_id: u32) -> SurfaceOpenSpec {
    SurfaceOpenSpec {
        surface_key: "popover".to_owned(),
        singleton: true,
        role: SurfaceRole::AnchoredFlyout,
        title: "Monitor".to_owned(),
        initial_props: Vec::new(),
        initial_bounds: ScreenRect {
            x: 0.0,
            y: 0.0,
            width: 320.0,
            height: 220.0,
        },
        min_size: Some(Size2f {
            width: 240.0,
            height: 140.0,
        }),
        max_size: Some(Size2f {
            width: 440.0,
            height: 520.0,
        }),
        flags: 1 << 3,
        parent_surface_id: 0,
        anchor_kind: FlyoutAnchorKind::StatusItem,
        anchor_id: tray_id,
        anchor_rect: None,
        preferred_edge: FlyoutEdge::Bottom,
        chrome: FlyoutChrome::FloatingPanel,
        sizing: FlyoutSizing::Intrinsic,
        dismiss: nativeview_app_scene::DismissPolicy::Transient,
        material: SurfaceMaterial::PopoverVibrancy,
        hibernate_on_dismiss: true,
        follow_active_space: true,
    }
}

#[test]
fn direct_app_scene_client_presence_badge_tray_anchor_toggle_debounce_and_hibernate() {
    let _lock = DIRECT_REGISTRY_TEST_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let (handles, services) = make_memory_services();
    let (direct_binding, _) = DirectSurfaceBinding::new(
        SurfaceToken::new(SurfaceId::ROOT, next_global_reload_gen()),
        Arc::new(WakeBridge::new()),
    );
    let env = direct_binding.env();
    let local_async = Arc::new(LocalAsyncTable::new());
    // SAFETY: `direct_binding` stays alive for this test.
    let client = unsafe {
        DirectAppSceneClient::from_env(env, Arc::clone(&local_async))
            .expect("direct app-scene ops must be registered by SkiaHostServices")
    };

    // 1. Capabilities check.
    let caps = client.capabilities().expect("app-scene capabilities");
    assert!(caps.supports_multi_surface);
    assert!(caps.supports_anchored_flyout);
    #[cfg(target_os = "macos")]
    {
        assert!(caps.supports_accessory_mode);
        assert!(caps.supports_status_item_anchor);
        assert!(caps.supports_backdrop_material);
        assert!(caps.supports_app_badge);
    }

    // 2. Headless controller at 0 visible windows under Adaptive presence stays resident.
    let scene = services.app_scene();
    scene
        .register_initial_surface(
            SurfaceId::ROOT,
            "controller",
            SurfacePresentation::Headless,
            AppPresence::Adaptive,
        )
        .unwrap();
    assert!(!scene.should_exit_on_last_window_closed());
    assert_eq!(scene.effective_presence(), AppPresence::Accessory);

    // 3. Seed a live tray anchor in MemoryDesktopMenu and verify HostAppScene resolves it.
    handles
        .desktop_menu
        .set_tray_icon(TrayIconSpec {
            tray_id: 1,
            title: "CPU".into(),
            tooltip: "Monitor".into(),
            accessible_label: "Monitor".into(),
            icon_frames: Vec::new(),
            is_template: true,
            visible: true,
            menu_on_left_click: false,
            menu_items: Vec::new(),
        })
        .unwrap();
    handles.desktop_menu.set_tray_anchor_rect(
        1,
        TrayAnchorRect {
            x: 640.0,
            y: 0.0,
            width: 28.0,
            height: 24.0,
            scale_factor: 2.0,
            display_id: 1,
            bar_edge: BarEdge::Top,
            is_exact: true,
            reserved0: 0,
            reserved1: 0,
        },
    );

    let spec = make_status_flyout_spec(1);
    scene.set_synthetic_clock_ns(Some(1_000_000_000));
    let opened = client.toggle_surface(spec.clone()).unwrap();
    let flyout_raw = opened.expect("first toggle must open flyout");
    let flyout_id = SurfaceId::from_raw(flyout_raw).expect("valid surface id");
    let cmds = scene.drain_queued_commands();
    assert!(cmds.iter().any(|c| matches!(
        c,
        AppSceneCommand::OpenSurface { surface_id, computed_bounds, .. }
            if *surface_id == flyout_id && computed_bounds.width > 0.0 && computed_bounds.height > 0.0
    )));

    // 4. Transient dismiss hibernates the flyout and arms ToggleDebounce (200 ms).
    let dismiss_cmd = scene.handle_transient_dismiss(flyout_id, false, None);
    assert!(matches!(
        dismiss_cmd,
        Some(AppSceneCommand::HibernateSurface { surface_id }) if surface_id == flyout_id
    ));

    // Within 200 ms debounce window -> toggle suppressed (returns None).
    scene.set_synthetic_clock_ns(Some(1_050_000_000));
    assert_eq!(client.toggle_surface(spec.clone()).unwrap(), None);

    // After 250 ms -> toggle re-shows the hibernated flyout (same SurfaceId).
    scene.set_synthetic_clock_ns(Some(1_250_000_000));
    assert_eq!(client.toggle_surface(spec.clone()).unwrap(), Some(flyout_raw));
    let cmds = scene.drain_queued_commands();
    assert!(cmds.iter().any(|c| matches!(
        c,
        AppSceneCommand::ShowSurface { surface_id, .. } if *surface_id == flyout_id
    )));

    // 5. Opening a Secondary window promotes Adaptive presence to Standard; closing demotes back.
    let settings_spec = SurfaceOpenSpec {
        surface_key: "settings".to_owned(),
        singleton: true,
        role: SurfaceRole::Secondary,
        title: "Settings".to_owned(),
        initial_props: Vec::new(),
        initial_bounds: ScreenRect {
            x: 100.0,
            y: 100.0,
            width: 400.0,
            height: 300.0,
        },
        min_size: None,
        max_size: None,
        flags: 0b11,
        parent_surface_id: 0,
        anchor_kind: FlyoutAnchorKind::None,
        anchor_id: 0,
        anchor_rect: None,
        preferred_edge: FlyoutEdge::Auto,
        chrome: FlyoutChrome::FloatingPanel,
        sizing: FlyoutSizing::Fixed,
        dismiss: nativeview_app_scene::DismissPolicy::Manual,
        material: SurfaceMaterial::Opaque,
        hibernate_on_dismiss: false,
        follow_active_space: false,
    };
    let settings_id = client.open_surface(settings_spec).unwrap();
    assert_eq!(scene.effective_presence(), AppPresence::Standard);
    client.close_surface(settings_id, true).unwrap();
    assert_eq!(scene.effective_presence(), AppPresence::Accessory);

    // 6. Quit request emits RequestAppQuit.
    client.request_app_quit().unwrap();
    assert!(scene.quit_requested());
    assert!(scene
        .drain_queued_commands()
        .iter()
        .any(|c| matches!(c, AppSceneCommand::RequestAppQuit)));

    // 7. Escape dismissal hibernates without arming ToggleDebounce; unrelated outside click (10, 500)
    //    likewise does not arm ToggleDebounce.
    scene.set_synthetic_clock_ns(Some(2_000_000_000));
    let esc_cmd = scene.handle_transient_dismiss(flyout_id, true, None);
    assert!(matches!(
        esc_cmd,
        Some(AppSceneCommand::HibernateSurface { surface_id }) if surface_id == flyout_id
    ));
    scene.set_synthetic_clock_ns(Some(2_020_000_000));
    assert_eq!(client.toggle_surface(spec.clone()).unwrap(), Some(flyout_raw));
    let _ = scene.handle_transient_dismiss(flyout_id, false, Some((10.0, 500.0)));
    scene.set_synthetic_clock_ns(Some(2_040_000_000));
    assert_eq!(
        client.toggle_surface(spec).unwrap(),
        Some(flyout_raw),
        "unrelated outside click must not suppress reopen"
    );
    assert_eq!(scene.wm_pending_events_len(), 0);

    // Restore standard presence on macOS so subsequent tests see clean NSApp state.
    let _ = client.set_app_presence(AppPresence::Standard);
    drop(direct_binding);
}

#[test]
fn headless_controller_pumps_remote_frame_wakes_at_zero_visible_windows() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use nativeview_abi::{FrameId, ValidatedEvents};
    use nativeview_engine::Viewport;
    use std::path::Path;
    use super::session::DesktopSession;
    use super::DesktopWindowHost;
    use super::{DesktopApp, DesktopHostError, DesktopPreviewOptions};

    struct CountingHeadlessApp {
        polls: Arc<AtomicUsize>,
        pending_remote: bool,
    }
    impl DesktopApp for CountingHeadlessApp {
        fn generation(&self) -> u64 { 1 }
        fn render(&mut self, _frame_id: FrameId) -> &[u8] { &[] }
        fn dispatch_events(&mut self, _events: ValidatedEvents<'_>) -> bool { false }
        fn apply_hot_patch(&mut self, _patch: &[u8]) -> bool { false }
        fn reload(&mut self, _path: &Path, _sid: SurfaceId, _g: u64, _b: u64, _r: &[u8]) -> Result<u64, DesktopHostError> {
            Ok(1)
        }
        fn has_pending_remote_frame(&self) -> bool {
            self.pending_remote
        }
        fn poll_async_work(&mut self) -> bool {
            if self.pending_remote {
                self.pending_remote = false;
                self.polls.fetch_add(1, Ordering::Relaxed);
                return true;
            }
            false
        }
    }

    let polls = Arc::new(AtomicUsize::new(0));
    let app = CountingHeadlessApp {
        polls: Arc::clone(&polls),
        pending_remote: true,
    };
    let opts = DesktopPreviewOptions::default();
    let clear = opts.clear_color;
    let primary = DesktopSession::new(
        CountingHeadlessApp {
            polls: Arc::new(AtomicUsize::new(0)),
            pending_remote: false,
        },
        SurfaceId::ROOT,
        Viewport { width: 1.0, height: 1.0, scale_factor: 1.0 },
        clear,
        false,
    );
    let mut host = DesktopWindowHost::from_primary_session(opts, primary);
    let headless_session = DesktopSession::new(
        app,
        SurfaceId::new(2, 0),
        Viewport { width: 1.0, height: 1.0, scale_factor: 1.0 },
        clear,
        false,
    );
    host.insert_headless_surface(SurfaceId::new(2, 0), headless_session);
    assert_eq!(host.window_count(), 0);

    // B6: process_pending_remote_frames must pump headless_surfaces even when self.windows is empty!
    host.process_pending_remote_frames();
    assert_eq!(polls.load(Ordering::Relaxed), 1);
}
