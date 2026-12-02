//! Comprehensive multi-surface integration tests for `nve-example-app-scene-demo`:
//! - `MemoryAppScene` + `MemoryDesktopMenu`: multi-DPI tray icon, left-click flyout toggle,
//!   right-click native menu (`MENU_ITEM_OPEN_FLYOUT` opens without toggling closed, Settings…,
//!   Cycle Presence, Quit), `DisplaysChanged` & `PresenceChanged` live updates, badge/sheet/PiP.
//! - Mobile/tray-less boot: `default_surface_key() == "popover"` and `DemoController` fallback
//!   rendering cleanly when `desktop-menu` is absent.
//! - `HostAppScene` + `SharedAtom` cross-surface wake via `WakeBridge` / `METHOD_WINDOW_REQUEST_FRAME`.
//! - Close-veto (`CloseRequested` + `respond_close_request`) plus sibling-window closability while
//!   `"settings"` is mounted.
//! - `MonitorMetrics::reset_user_settings` preserving runtime metadata.
//! - Tray-unavailable fallback (`!has_system_tray` and `TrayAvailabilityChanged(false)`) + recovery.
//! - `nve.toml` parity against real platform manifests (`ios/Info.plist`, `AndroidManifest.xml`,
//!   `macos/build-macos.sh`, `web/build-web.sh`, `web/popup.html` MV3 CSP compliance).

#![cfg(not(target_arch = "wasm32"))]

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use nve_abi::{FrameId, NveMapEntry, NvePropsRef, NveStrSlice, NveValue, SurfaceId, SurfaceToken};
use nve_app_scene::{
    box_app_scene_backend_host_ops, emit_app_scene_displays_changed,
    emit_app_scene_presence_changed, emit_app_scene_surface_lifecycle, AppPresence,
    AppSceneBackend, AppSceneCapabilities, AppSceneCommand, DisplayInfo, FlyoutChrome,
    HostAppScene, MemoryAppScene, SurfaceLifecycleKind, SurfaceRole,
};
use nve_desktop_menu::{
    box_desktop_menu_backend_host_ops, emit_desktop_menu_menu_action,
    emit_desktop_menu_tray_activated, emit_desktop_menu_tray_availability_changed, BarEdge,
    DesktopMenuBackend, DesktopMenuCapabilities, MemoryDesktopMenu, MenuEventSource,
    TrayAnchorRect, TrayTrigger,
};
use nve_dioxus::{DioxusMultiSurfaceApp, DioxusMultiSurfaceNveApp};
use nve_engine::{NveApp, WakeBridge};
use nve_runtime::direct::{
    next_global_reload_gen, nve_runtime_direct_event_sink, DirectDrainScratch, DirectSurfaceBinding,
};

use nve_app_scene_demo::{
    pip_window_spec, sheet_modal_spec, AppSceneDemoApp, MonitorMetrics, MENU_ITEM_CYCLE_PRESENCE,
    MENU_ITEM_OPEN_FLYOUT, MENU_ITEM_QUIT, MENU_ITEM_SETTINGS, MONITOR_STATE, TRAY_ID,
};

static TEST_LOCK: Mutex<()> = Mutex::new(());

fn set_surface_key(app: &mut DioxusMultiSurfaceNveApp<AppSceneDemoApp>, key: &str) {
    let entries = [NveMapEntry {
        key: NveStrSlice::from_str("surface_key"),
        value: NveValue::from_str(key),
    }];
    // SAFETY: `entries` is valid for the synchronous `set_props` call.
    let _ = app.set_props(unsafe { NvePropsRef::from_slice(&entries) });
}

fn drain_surface(
    app: &mut DioxusMultiSurfaceNveApp<AppSceneDemoApp>,
    binding: &DirectSurfaceBinding,
    scratch: &mut DirectDrainScratch,
) {
    let _ = binding.queue().drain_with(
        scratch,
        app,
        |a, req_id, status, payload| a.dispatch_direct_completion(req_id, status, payload),
        |a, svc_id, ev_id, flags, payload| a.dispatch_direct_event(svc_id, ev_id, flags, payload),
    );
    let _ = app.render(FrameId(1));
}

#[test]
fn default_surface_key_is_popover_and_controller_falls_back_without_desktop_menu() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    MONITOR_STATE.set(MonitorMetrics::default());

    assert_eq!(
        AppSceneDemoApp::default_surface_key(SurfaceId::ROOT),
        "popover",
        "mobile/single-surface hosts without surface_key must mount interactive popover directly"
    );

    // Register ONLY `app-scene` (no `desktop-menu`, matching iOS/Android hosts).
    let scene = Arc::new(MemoryAppScene::new());
    scene.set_capabilities(AppSceneCapabilities {
        supports_multi_surface: true,
        supports_accessory_mode: false,
        supports_anchored_flyout: false,
        supports_status_item_anchor: false,
        supports_global_positioning: false,
        supports_sheet: true,
        supports_pip: true,
        supports_backdrop_material: false,
        supports_app_badge: true,
        reserved0: 0,
        reserved1: 0,
        reserved2: 0,
    });
    let scene_ops = box_app_scene_backend_host_ops(Arc::clone(&scene) as _);
    assert!(scene_ops.register_global().is_ok());

    let (binding, _) = DirectSurfaceBinding::new(
        SurfaceToken::new(SurfaceId::ROOT, next_global_reload_gen()),
        Arc::new(WakeBridge::new()),
    );
    let mut ctrl = DioxusMultiSurfaceNveApp::<AppSceneDemoApp>::create(SurfaceId::ROOT);
    set_surface_key(&mut ctrl, "controller");
    ctrl.bind_direct_host(Some(binding.env()));
    let frame = ctrl.render(FrameId(1));
    assert!(
        !frame.is_empty(),
        "DemoController must fall back to DemoPopover cleanly when desktop-menu is absent"
    );
    // DemoPopover hydrates capabilities on Frame 1 and normalizes presence to Standard when
    // `!supports_accessory_mode`.
    let st = MONITOR_STATE.get();
    assert!(st.capabilities.is_some());
    assert_eq!(st.presence, AppPresence::Standard);
    assert!(!st.displays.is_empty());

    ctrl.bind_direct_host(None);
    binding.deactivate_and_invalidate();
    scene_ops.unregister_global();
}

#[test]
fn memory_app_scene_and_desktop_menu_full_lifecycle() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    MONITOR_STATE.set(MonitorMetrics::default());
    let sink = nve_runtime_direct_event_sink();
    let _ = emit_desktop_menu_tray_availability_changed(sink, SurfaceToken::NULL, true);

    let menu = Arc::new(MemoryDesktopMenu::new());
    let scene = Arc::new(MemoryAppScene::new());
    let menu_ops = box_desktop_menu_backend_host_ops(Arc::clone(&menu) as _);
    let scene_ops = box_app_scene_backend_host_ops(Arc::clone(&scene) as _);
    assert!(menu_ops.register_global().is_ok());
    assert!(scene_ops.register_global().is_ok());

    let (ctrl_binding, _) = DirectSurfaceBinding::new(
        SurfaceToken::new(SurfaceId::ROOT, next_global_reload_gen()),
        Arc::new(WakeBridge::new()),
    );
    let mut scratch = DirectDrainScratch::default();
    let mut ctrl = DioxusMultiSurfaceNveApp::<AppSceneDemoApp>::create(SurfaceId::ROOT);
    set_surface_key(&mut ctrl, "controller");
    ctrl.bind_direct_host(Some(ctrl_binding.env()));
    let _ = ctrl.render(FrameId(1));

    // 1. Adaptive presence (Accessory at 0 visible windows) + multi-DPI template tray icon + menu.
    assert_eq!(scene.effective_presence(), AppPresence::Accessory);
    assert!(!scene.should_exit_on_last_window_closed());
    let tray = menu
        .tray_icon(TRAY_ID)
        .expect("controller must install tray icon");
    assert!(tray.is_template);
    assert!(!tray.menu_on_left_click);
    assert_eq!(tray.title, "24%");
    assert_eq!(tray.icon_frames.len(), 2);
    assert_eq!(tray.icon_frames[0].width, 16);
    assert_eq!(tray.icon_frames[0].scale_x100, 100);
    assert_eq!(tray.icon_frames[1].width, 32);
    assert_eq!(tray.icon_frames[1].scale_x100, 200);
    assert!(tray.menu_items.iter().any(|i| i.id == MENU_ITEM_OPEN_FLYOUT));
    assert!(tray.menu_items.iter().any(|i| i.id == MENU_ITEM_SETTINGS));
    assert!(tray
        .menu_items
        .iter()
        .any(|i| i.id == MENU_ITEM_CYCLE_PRESENCE));
    assert!(tray.menu_items.iter().any(|i| i.id == MENU_ITEM_QUIT));

    // 2. Right-click MENU_ITEM_OPEN_FLYOUT opens popover and calling it again keeps it open (never toggles closed).
    for _ in 0..2 {
        let _ = emit_desktop_menu_menu_action(
            sink,
            SurfaceToken::NULL,
            MenuEventSource::TrayMenu,
            0,
            MENU_ITEM_OPEN_FLYOUT,
        );
        drain_surface(&mut ctrl, &ctrl_binding, &mut scratch);
        assert!(
            scene
                .open_surface_roles()
                .iter()
                .any(|(_, k, r)| k == "popover" && *r == SurfaceRole::AnchoredFlyout),
            "MENU_ITEM_OPEN_FLYOUT must open/focus popover without toggling it closed"
        );
        assert_eq!(scene.visible_surface_count(), 1);
    }

    // 3. Left-click tray icon toggles the visible popover closed (hibernated), then open again.
    let anchor = TrayAnchorRect {
        x: 720.0,
        y: 0.0,
        width: 28.0,
        height: 22.0,
        scale_factor: 2.0,
        display_id: 1,
        bar_edge: BarEdge::Top,
        is_exact: true,
        reserved0: 0,
        reserved1: 0,
    };
    let _ = emit_desktop_menu_tray_activated(
        sink,
        SurfaceToken::NULL,
        TRAY_ID,
        TrayTrigger::LeftClick,
        anchor,
    );
    drain_surface(&mut ctrl, &ctrl_binding, &mut scratch);
    assert_eq!(scene.visible_surface_count(), 0);

    // Advance clock past toggle debounce and click again to re-show popover.
    scene.set_clock_ns(1_000_000_000);
    let _ = emit_desktop_menu_tray_activated(
        sink,
        SurfaceToken::NULL,
        TRAY_ID,
        TrayTrigger::LeftClick,
        anchor,
    );
    drain_surface(&mut ctrl, &ctrl_binding, &mut scratch);
    assert_eq!(scene.visible_surface_count(), 1);

    // 4. DisplaysChanged & PresenceChanged events update MONITOR_STATE live.
    let external_displays = vec![
        DisplayInfo {
            display_id: 2,
            bounds_x: 0.0,
            bounds_y: 0.0,
            bounds_width: 2560.0,
            bounds_height: 1440.0,
            work_x: 0.0,
            work_y: 32.0,
            work_width: 2560.0,
            work_height: 1408.0,
            scale_factor: 2.0,
            is_primary: true,
            reserved0: 0,
            reserved1: 0,
            reserved2: 0,
        },
    ];
    let _ = emit_app_scene_displays_changed(sink, SurfaceToken::NULL, external_displays.clone());
    let _ = emit_app_scene_presence_changed(sink, SurfaceToken::NULL, AppPresence::Standard);
    drain_surface(&mut ctrl, &ctrl_binding, &mut scratch);
    assert_eq!(MONITOR_STATE.get().displays, external_displays);
    assert_eq!(MONITOR_STATE.get().presence, AppPresence::Standard);

    // 5. Right-click menu Cycle Presence transitions Standard -> Adaptive -> Accessory.
    let _ = emit_desktop_menu_menu_action(
        sink,
        SurfaceToken::NULL,
        MenuEventSource::TrayMenu,
        0,
        MENU_ITEM_CYCLE_PRESENCE,
    );
    drain_surface(&mut ctrl, &ctrl_binding, &mut scratch);
    assert_eq!(MONITOR_STATE.get().presence, AppPresence::Adaptive);

    // 6. Right-click menu Settings opens `"settings"` Secondary singleton; Sheet & PiP open cleanly.
    let _ = emit_desktop_menu_menu_action(
        sink,
        SurfaceToken::NULL,
        MenuEventSource::TrayMenu,
        0,
        MENU_ITEM_SETTINGS,
    );
    drain_surface(&mut ctrl, &ctrl_binding, &mut scratch);
    assert!(
        scene
            .open_surface_roles()
            .iter()
            .any(|(_, k, r)| k == "settings" && *r == SurfaceRole::Secondary)
    );

    let popover_id = scene
        .open_surface_roles()
        .into_iter()
        .find_map(|(sid, k, _)| (k == "popover").then_some(sid))
        .expect("popover surface id");
    let sheet_id = scene
        .open_surface(sheet_modal_spec(popover_id))
        .expect("sheet opens");
    let pip_id = scene
        .open_surface(pip_window_spec())
        .expect("pip opens");
    let mut sheet_app = DioxusMultiSurfaceNveApp::<AppSceneDemoApp>::create(sheet_id);
    set_surface_key(&mut sheet_app, "sheet");
    assert!(!sheet_app.render(FrameId(1)).is_empty());
    let mut pip_app = DioxusMultiSurfaceNveApp::<AppSceneDemoApp>::create(pip_id);
    set_surface_key(&mut pip_app, "pip");
    assert!(!pip_app.render(FrameId(1)).is_empty());

    // 7. SharedAtom mutation updates tray title & app badge live.
    MONITOR_STATE.with_mut(|s| {
        s.cpu_pct = 88;
        s.alert_badge = true;
        s.flyout_chrome = FlyoutChrome::AttachedPopover;
    });
    let _ = ctrl.render(FrameId(2));
    assert_eq!(menu.tray_icon(TRAY_ID).expect("tray icon").title, "88%");
    assert_eq!(scene.badge().as_deref(), Some("88%"));

    // 8. Right-click menu Quit -> requests app quit.
    let _ = emit_desktop_menu_menu_action(
        sink,
        SurfaceToken::NULL,
        MenuEventSource::TrayMenu,
        0,
        MENU_ITEM_QUIT,
    );
    drain_surface(&mut ctrl, &ctrl_binding, &mut scratch);
    assert!(scene.quit_requests() >= 1);

    ctrl.bind_direct_host(None);
    ctrl_binding.deactivate_and_invalidate();
    scene_ops.unregister_global();
    menu_ops.unregister_global();
}

#[test]
fn close_veto_blocks_settings_while_sibling_windows_remain_closable() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    MONITOR_STATE.set(MonitorMetrics {
        veto_settings_close: true,
        ..MonitorMetrics::default()
    });

    let sink = nve_runtime_direct_event_sink();
    let menu = Arc::new(MemoryDesktopMenu::new());
    let scene = Arc::new(MemoryAppScene::new());
    let menu_ops = box_desktop_menu_backend_host_ops(Arc::clone(&menu) as _);
    let scene_ops = box_app_scene_backend_host_ops(Arc::clone(&scene) as _);
    assert!(menu_ops.register_global().is_ok());
    assert!(scene_ops.register_global().is_ok());

    let (ctrl_binding, _) = DirectSurfaceBinding::new(
        SurfaceToken::new(SurfaceId::ROOT, next_global_reload_gen()),
        Arc::new(WakeBridge::new()),
    );
    let mut ctrl_scratch = DirectDrainScratch::default();
    let mut ctrl = DioxusMultiSurfaceNveApp::<AppSceneDemoApp>::create(SurfaceId::ROOT);
    set_surface_key(&mut ctrl, "controller");
    ctrl.bind_direct_host(Some(ctrl_binding.env()));
    let _ = ctrl.render(FrameId(1));

    let settings_sid = scene
        .open_surface(nve_app_scene_demo::settings_window_spec())
        .expect("settings opens");
    let pip_sid = scene.open_surface(pip_window_spec()).expect("pip opens");

    let (settings_binding, _) = DirectSurfaceBinding::new(
        SurfaceToken::new(settings_sid, next_global_reload_gen()),
        Arc::new(WakeBridge::new()),
    );
    let mut settings_scratch = DirectDrainScratch::default();
    let mut settings_app = DioxusMultiSurfaceNveApp::<AppSceneDemoApp>::create(settings_sid);
    set_surface_key(&mut settings_app, "settings");
    settings_app.bind_direct_host(Some(settings_binding.env()));
    let _ = settings_app.render(FrameId(1));

    // Sibling `"pip"` window MUST remain closable while `"settings"` is mounted with veto enabled.
    scene.close_surface(pip_sid, false).expect("pip close queued");
    let _ = emit_app_scene_surface_lifecycle(
        sink,
        SurfaceToken::NULL,
        pip_sid.raw(),
        SurfaceLifecycleKind::CloseRequested,
    );
    drain_surface(&mut ctrl, &ctrl_binding, &mut ctrl_scratch);
    drain_surface(&mut settings_app, &settings_binding, &mut settings_scratch);
    assert!(
        !scene
            .open_surface_roles()
            .iter()
            .any(|(id, _, _)| *id == pip_sid),
        "sibling pip window must close immediately even while settings is mounted with veto enabled"
    );

    // Settings close request is vetoed while veto_settings_close == true.
    scene
        .close_surface(settings_sid, false)
        .expect("settings close queued");
    let _ = emit_app_scene_surface_lifecycle(
        sink,
        SurfaceToken::NULL,
        settings_sid.raw(),
        SurfaceLifecycleKind::CloseRequested,
    );
    drain_surface(&mut ctrl, &ctrl_binding, &mut ctrl_scratch);
    drain_surface(&mut settings_app, &settings_binding, &mut settings_scratch);
    assert!(
        scene
            .open_surface_roles()
            .iter()
            .any(|(id, _, _)| *id == settings_sid),
        "vetoed close request must keep settings surface open"
    );
    assert_eq!(MONITOR_STATE.get().vetoed_close_count, 1);

    // Disable close-veto -> next settings close request succeeds.
    MONITOR_STATE.with_mut(|s| s.veto_settings_close = false);
    scene
        .close_surface(settings_sid, false)
        .expect("second settings close queued");
    let _ = emit_app_scene_surface_lifecycle(
        sink,
        SurfaceToken::NULL,
        settings_sid.raw(),
        SurfaceLifecycleKind::CloseRequested,
    );
    drain_surface(&mut ctrl, &ctrl_binding, &mut ctrl_scratch);
    drain_surface(&mut settings_app, &settings_binding, &mut settings_scratch);
    assert!(
        !scene
            .open_surface_roles()
            .iter()
            .any(|(id, _, _)| *id == settings_sid),
        "allowed close request must close settings surface"
    );

    settings_app.bind_direct_host(None);
    ctrl.bind_direct_host(None);
    settings_binding.deactivate_and_invalidate();
    ctrl_binding.deactivate_and_invalidate();
    scene_ops.unregister_global();
    menu_ops.unregister_global();
}

#[test]
fn reset_user_settings_preserves_runtime_metadata() {
    let caps = AppSceneCapabilities {
        supports_multi_surface: true,
        supports_accessory_mode: true,
        supports_anchored_flyout: true,
        supports_status_item_anchor: true,
        supports_global_positioning: true,
        supports_sheet: true,
        supports_pip: true,
        supports_backdrop_material: true,
        supports_app_badge: true,
        reserved0: 0,
        reserved1: 0,
        reserved2: 0,
    };
    let display = DisplayInfo {
        display_id: 1,
        bounds_x: 0.0,
        bounds_y: 0.0,
        bounds_width: 1440.0,
        bounds_height: 900.0,
        work_x: 0.0,
        work_y: 25.0,
        work_width: 1440.0,
        work_height: 875.0,
        scale_factor: 2.0,
        is_primary: true,
        reserved0: 0,
        reserved1: 0,
        reserved2: 0,
    };
    let mut st = MonitorMetrics {
        cpu_pct: 95,
        memory_mb: 2048,
        paused: true,
        show_cpu_in_menubar: false,
        alert_badge: true,
        presence: AppPresence::Accessory,
        flyout_chrome: FlyoutChrome::AttachedPopover,
        veto_settings_close: true,
        vetoed_close_count: 3,
        controller_mounted: true,
        tray_installed: true,
        tray_available: true,
        settings_surface_id: Some(7),
        settings_surface_mounted: true,
        capabilities: Some(caps),
        displays: vec![display],
    };

    st.reset_user_settings();

    // User preferences reset to defaults.
    assert_eq!(st.cpu_pct, 24);
    assert_eq!(st.memory_mb, 512);
    assert!(!st.paused);
    assert!(st.show_cpu_in_menubar);
    assert!(!st.alert_badge);
    assert_eq!(st.presence, AppPresence::Adaptive);
    assert_eq!(st.flyout_chrome, FlyoutChrome::FloatingPanel);
    assert!(!st.veto_settings_close);
    assert_eq!(st.vetoed_close_count, 0);

    // Live runtime metadata is preserved intact.
    assert!(st.controller_mounted);
    assert!(st.tray_installed);
    assert!(st.tray_available);
    assert_eq!(st.settings_surface_id, Some(7));
    assert!(st.settings_surface_mounted);
    assert_eq!(st.capabilities, Some(caps));
    assert_eq!(st.displays, vec![display]);
}

#[test]
fn tray_unavailable_fallback_and_recovery() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    MONITOR_STATE.set(MonitorMetrics::default());
    let sink = nve_runtime_direct_event_sink();
    let _ = emit_desktop_menu_tray_availability_changed(sink, SurfaceToken::NULL, true);

    // Case A: `!has_system_tray` at boot -> opens `"popover"` as Primary immediately.
    let no_tray_menu = Arc::new(MemoryDesktopMenu::with_capabilities(DesktopMenuCapabilities {
        has_system_tray: false,
        ..DesktopMenuCapabilities::default()
    }));
    let scene = Arc::new(MemoryAppScene::new());
    let menu_ops = box_desktop_menu_backend_host_ops(Arc::clone(&no_tray_menu) as _);
    let scene_ops = box_app_scene_backend_host_ops(Arc::clone(&scene) as _);
    assert!(menu_ops.register_global().is_ok());
    assert!(scene_ops.register_global().is_ok());

    let (binding, _) = DirectSurfaceBinding::new(
        SurfaceToken::new(SurfaceId::ROOT, next_global_reload_gen()),
        Arc::new(WakeBridge::new()),
    );
    let mut ctrl = DioxusMultiSurfaceNveApp::<AppSceneDemoApp>::create(SurfaceId::ROOT);
    set_surface_key(&mut ctrl, "controller");
    ctrl.bind_direct_host(Some(binding.env()));
    let _ = ctrl.render(FrameId(1));

    assert!(
        scene
            .open_surface_roles()
            .iter()
            .any(|(_, k, r)| k == "popover" && *r == SurfaceRole::Primary),
        "must open popover as Primary when !has_system_tray"
    );
    ctrl.bind_direct_host(None);
    binding.deactivate_and_invalidate();
    scene_ops.unregister_global();
    menu_ops.unregister_global();

    // Case B: live `TrayAvailabilityChanged(false)` -> Primary fallback, then `true` -> recovery.
    let tray_menu = Arc::new(MemoryDesktopMenu::new());
    let scene2 = Arc::new(MemoryAppScene::new());
    let menu_ops2 = box_desktop_menu_backend_host_ops(Arc::clone(&tray_menu) as _);
    let scene_ops2 = box_app_scene_backend_host_ops(Arc::clone(&scene2) as _);
    assert!(menu_ops2.register_global().is_ok());
    assert!(scene_ops2.register_global().is_ok());

    let (binding2, _) = DirectSurfaceBinding::new(
        SurfaceToken::new(SurfaceId::ROOT, next_global_reload_gen()),
        Arc::new(WakeBridge::new()),
    );
    let mut scratch = DirectDrainScratch::default();
    let mut ctrl2 = DioxusMultiSurfaceNveApp::<AppSceneDemoApp>::create(SurfaceId::ROOT);
    set_surface_key(&mut ctrl2, "controller");
    ctrl2.bind_direct_host(Some(binding2.env()));
    let _ = ctrl2.render(FrameId(1));
    assert!(scene2.open_surface_roles().is_empty());

    let _ = emit_desktop_menu_tray_availability_changed(sink, SurfaceToken::NULL, false);
    drain_surface(&mut ctrl2, &binding2, &mut scratch);
    assert!(
        scene2
            .open_surface_roles()
            .iter()
            .any(|(_, k, r)| k == "popover" && *r == SurfaceRole::Primary),
        "must fall back to Primary when tray_availability_changed(false) fires"
    );

    tray_menu.remove_tray_icon(TRAY_ID).ok();
    let _ = emit_desktop_menu_tray_availability_changed(sink, SurfaceToken::NULL, true);
    drain_surface(&mut ctrl2, &binding2, &mut scratch);
    assert!(
        tray_menu.tray_icon(TRAY_ID).is_some(),
        "tray_availability_changed(true) must re-install tray icon"
    );

    ctrl2.bind_direct_host(None);
    binding2.deactivate_and_invalidate();
    scene_ops2.unregister_global();
    menu_ops2.unregister_global();
}

#[test]
fn host_app_scene_and_shared_atom_cross_surface_wake() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    MONITOR_STATE.set(MonitorMetrics::default());

    let sink = nve_runtime_direct_event_sink();
    let menu = Arc::new(MemoryDesktopMenu::new());
    let scene = HostAppScene::new(sink);
    let menu_ops = box_desktop_menu_backend_host_ops(Arc::clone(&menu) as _);
    let scene_ops = box_app_scene_backend_host_ops(Arc::clone(&scene) as _);
    assert!(menu_ops.register_global().is_ok());
    assert!(scene_ops.register_global().is_ok());

    let pop_wakes = Arc::new(AtomicUsize::new(0));
    let pop_wakes_cb = Arc::clone(&pop_wakes);
    let pop_wake = Arc::new(WakeBridge::new());
    pop_wake.set_sink(Arc::new(move || {
        pop_wakes_cb.fetch_add(1, Ordering::Relaxed);
    }));
    let (ctrl_binding, _) = DirectSurfaceBinding::new(
        SurfaceToken::new(SurfaceId::ROOT, next_global_reload_gen()),
        Arc::new(WakeBridge::new()),
    );
    let (pop_binding, _) = DirectSurfaceBinding::new(
        SurfaceToken::new(SurfaceId::new(2, 0), next_global_reload_gen()),
        Arc::clone(&pop_wake),
    );

    let mut ctrl = DioxusMultiSurfaceNveApp::<AppSceneDemoApp>::create(SurfaceId::ROOT);
    set_surface_key(&mut ctrl, "controller");
    ctrl.bind_direct_host(Some(ctrl_binding.env()));
    let _ = ctrl.render(FrameId(1));

    unsafe extern "C" fn count_frame_wake(
        host_ctx: *mut core::ffi::c_void,
        service_id: u32,
        method_id: u32,
        _req_id: u64,
        _payload: nve_abi::NveBufferSlice,
        _out_buf: *mut u8,
        _out_cap: usize,
        out_len: *mut usize,
    ) -> i32 {
        if service_id == nve_abi::SERVICE_WINDOW
            && method_id == nve_abi::METHOD_WINDOW_REQUEST_FRAME
        {
            // SAFETY: `host_ctx` points to `Arc<AtomicUsize>` kept alive until `bind_host(None)`.
            let counter = unsafe { &*(host_ctx as *const AtomicUsize) };
            counter.fetch_add(1, Ordering::Relaxed);
            if !out_len.is_null() {
                // SAFETY: Caller provides a valid writable pointer when non-null.
                unsafe { *out_len = 0 };
            }
            return 0;
        }
        -2
    }

    let mut popover = DioxusMultiSurfaceNveApp::<AppSceneDemoApp>::create(SurfaceId::new(2, 0));
    set_surface_key(&mut popover, "popover");
    popover.bind_host(Some(nve_abi::NveHostCallbacks {
        host_ctx: Arc::as_ptr(&pop_wakes).cast_mut().cast(),
        invoke: Some(count_frame_wake),
        channel_publish: None,
    }));
    popover.bind_direct_host(Some(pop_binding.env()));
    let _ = popover.render(FrameId(1));

    let before = pop_wakes.load(Ordering::Relaxed);
    MONITOR_STATE.with_mut(|s| s.cpu_pct = 91);
    assert!(
        pop_wakes.load(Ordering::Relaxed) > before,
        "SharedAtom mutation must fire sibling surface wake callback"
    );

    assert_eq!(scene.requested_presence(), AppPresence::Adaptive);
    assert!(scene.drain_queued_commands().iter().any(|c| matches!(
        c,
        AppSceneCommand::SetPresence {
            requested: AppPresence::Adaptive,
            ..
        }
    )));
    assert_eq!(scene.wm_pending_events_len(), 0);

    popover.bind_host(None);
    popover.bind_direct_host(None);
    ctrl.bind_direct_host(None);
    pop_binding.deactivate_and_invalidate();
    ctrl_binding.deactivate_and_invalidate();
    scene_ops.unregister_global();
    menu_ops.unregister_global();
}

#[test]
fn nve_toml_matches_real_platform_manifests_and_mv3_csp() {
    let example_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let raw = std::fs::read_to_string(example_dir.join("nve.toml"))
        .expect("demo nve.toml must exist");
    let doc: toml::Value = toml::from_str(&raw).expect("demo nve.toml must parse as TOML");
    let section = doc
        .get("app_scene")
        .and_then(toml::Value::as_table)
        .expect("demo nve.toml must define [app_scene]");

    assert_eq!(
        section.get("presence").and_then(toml::Value::as_str),
        Some("adaptive")
    );
    assert_eq!(
        section
            .get("supports_multi_scene")
            .and_then(toml::Value::as_bool),
        Some(true)
    );
    assert_eq!(
        section.get("supports_pip").and_then(toml::Value::as_bool),
        Some(true)
    );
    assert_eq!(
        section.get("extension_name").and_then(toml::Value::as_str),
        Some("NVE App Scene Demo")
    );
    assert_eq!(
        section
            .get("extension_version")
            .and_then(toml::Value::as_str),
        Some("0.1.0")
    );
    assert_eq!(
        section.get("extension_popup").and_then(toml::Value::as_str),
        Some("popup.html")
    );
    assert_eq!(
        section
            .get("extension_service_worker")
            .and_then(toml::Value::as_str),
        Some("background.js")
    );

    // macOS build script emits LSUIElement=true and NSSupportsAutomaticTermination=false for adaptive.
    let macos_script = std::fs::read_to_string(example_dir.join("macos/build-macos.sh"))
        .expect("macos/build-macos.sh must exist")
        .replace("\r\n", "\n");
    assert!(macos_script.contains("<key>LSUIElement</key>\n  <true/>"));
    assert!(macos_script.contains("<key>NSSupportsAutomaticTermination</key>\n  <false/>"));

    // iOS Info.plist enables multi-scene matching supports_multi_scene = true.
    let ios_plist = std::fs::read_to_string(example_dir.join("ios/Info.plist"))
        .expect("ios/Info.plist must exist")
        .replace("\r\n", "\n");
    assert!(ios_plist.contains("<key>UIApplicationSupportsMultipleScenes</key>\n    <true/>"));
    assert!(ios_plist.contains("<key>UISceneConfigurations</key>"));

    // Android manifest enables PiP & resizeableActivity matching supports_pip = true.
    let android_manifest =
        std::fs::read_to_string(example_dir.join("android/src/main/AndroidManifest.xml"))
            .expect("AndroidManifest.xml must exist");
    assert!(android_manifest.contains("android:resizeableActivity=\"true\""));
    assert!(android_manifest.contains("android:supportsPictureInPicture=\"true\""));

    // Web MV3 extension files: popup.html must have zero inline script body (external popup.js)
    // and build-web.sh must emit MV3 wasm-unsafe-eval CSP.
    let popup_html = std::fs::read_to_string(example_dir.join("web/popup.html"))
        .expect("web/popup.html must exist");
    assert!(popup_html.contains("src=\"./popup.js\""));
    assert!(
        !popup_html.contains("import init"),
        "MV3 popup.html must not contain inline module JS"
    );
    assert!(example_dir.join("web/popup.js").is_file());
    assert!(example_dir.join("web/background.js").is_file());

    let web_script = std::fs::read_to_string(example_dir.join("web/build-web.sh"))
        .expect("web/build-web.sh must exist");
    assert!(web_script.contains("wasm-unsafe-eval"));
    assert!(web_script.contains("content_security_policy"));
}
