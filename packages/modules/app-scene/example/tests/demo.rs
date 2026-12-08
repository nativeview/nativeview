//! Comprehensive multi-surface integration tests for `nativeview-example-app-scene-demo`:
//! - `MemoryAppScene` + `MemoryDesktopMenu`: multi-DPI tray icon, left-click flyout toggle,
//!   right-click native menu (`MENU_ITEM_OPEN_FLYOUT` opens without toggling closed, Settings…,
//!   Cycle Presence, Quit), `DisplaysChanged` & `PresenceChanged` live updates, badge/sheet/PiP.
//! - Mobile/tray-less boot: `default_surface_key() == "popover"` and `DemoController` fallback
//!   rendering cleanly when `desktop-menu` is absent.
//! - `HostAppScene` + `SharedAtom` cross-surface wake via `WakeBridge` / `METHOD_WINDOW_REQUEST_FRAME`.
//! - Close-veto (`CloseRequested` + `respond_close_request`) plus sibling-window closability while
//!   `"settings"` is mounted.
//! - Tray-unavailable fallback (`!has_system_tray` and `TrayAvailabilityChanged(false)`) + recovery.

#![cfg(not(target_arch = "wasm32"))]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    FrameId, NvMapEntry, NvPropsRef, NvStrSlice, NvValue, SurfaceId, SurfaceToken,
};
use nativeview_app::{ReactiveMultiSurfaceApp, ReactiveMultiSurfaceNvApp};
use nativeview_app_scene::{
    AppPresence, AppSceneBackend, AppSceneCapabilities, AppSceneCommand, DisplayInfo, FlyoutChrome,
    HostAppScene, MemoryAppScene, SurfaceLifecycleKind, SurfaceRole,
    box_app_scene_host_ops, emit_app_scene_displays_changed,
    emit_app_scene_presence_changed, emit_app_scene_surface_lifecycle,
};
use nativeview_desktop_menu::{
    BarEdge, DesktopMenuBackend, DesktopMenuCapabilities, MemoryDesktopMenu, MenuEventSource,
    TrayAnchorRect, TrayTrigger, box_desktop_menu_host_ops, emit_desktop_menu_menu_action,
    emit_desktop_menu_tray_activated, emit_desktop_menu_tray_availability_changed,
};
use nativeview_engine::{NvApp, WakeBridge};
use nv_runtime::direct::{
    DirectDrainScratch, DirectSurfaceBinding, next_global_reload_gen, nv_runtime_direct_event_sink,
};

use nativeview_app_scene_demo::{
    AppSceneDemoApp, MENU_ITEM_CYCLE_PRESENCE, MENU_ITEM_OPEN_FLYOUT, MENU_ITEM_QUIT,
    MENU_ITEM_SETTINGS, MONITOR_STATE, MonitorMetrics, TRAY_ID, pip_window_spec, sheet_modal_spec,
};

static TEST_LOCK: Mutex<()> = Mutex::new(());

fn set_surface_key(app: &mut ReactiveMultiSurfaceNvApp<AppSceneDemoApp>, key: &str) {
    let entries = [NvMapEntry {
        key: NvStrSlice::from_str("surface_key"),
        value: NvValue::from_str(key),
    }];
    // SAFETY: `entries` is valid for the synchronous `set_props` call.
    let _ = app.set_props(unsafe { NvPropsRef::from_slice(&entries) });
}

fn drain_surface(
    app: &mut ReactiveMultiSurfaceNvApp<AppSceneDemoApp>,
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
    let scene_ops = box_app_scene_host_ops(Arc::clone(&scene));
    assert!(scene_ops.register_global().is_ok());

    let (binding, _) = DirectSurfaceBinding::new(
        SurfaceToken::new(SurfaceId::ROOT, next_global_reload_gen()),
        Arc::new(WakeBridge::new()),
    );
    let mut ctrl = ReactiveMultiSurfaceNvApp::<AppSceneDemoApp>::create(SurfaceId::ROOT);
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
    let sink = nv_runtime_direct_event_sink();
    let _ = emit_desktop_menu_tray_availability_changed(sink, SurfaceToken::NULL, true);

    let menu = Arc::new(MemoryDesktopMenu::new());
    let scene = Arc::new(MemoryAppScene::new());
    let menu_ops = box_desktop_menu_host_ops(Arc::clone(&menu));
    let scene_ops = box_app_scene_host_ops(Arc::clone(&scene));
    assert!(menu_ops.register_global().is_ok());
    assert!(scene_ops.register_global().is_ok());

    let (ctrl_binding, _) = DirectSurfaceBinding::new(
        SurfaceToken::new(SurfaceId::ROOT, next_global_reload_gen()),
        Arc::new(WakeBridge::new()),
    );
    let mut scratch = DirectDrainScratch::default();
    let mut ctrl = ReactiveMultiSurfaceNvApp::<AppSceneDemoApp>::create(SurfaceId::ROOT);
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
    assert!(
        tray.menu_items
            .iter()
            .any(|i| i.id == MENU_ITEM_OPEN_FLYOUT)
    );
    assert!(tray.menu_items.iter().any(|i| i.id == MENU_ITEM_SETTINGS));
    assert!(
        tray.menu_items
            .iter()
            .any(|i| i.id == MENU_ITEM_CYCLE_PRESENCE)
    );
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
    let external_displays = vec![DisplayInfo {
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
    }];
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
    let sheet_id = SurfaceId::from_raw_or_null(
        scene
            .open_surface(sheet_modal_spec(popover_id))
            .expect("sheet opens"),
    );
    let pip_id = SurfaceId::from_raw_or_null(scene.open_surface(pip_window_spec()).expect("pip opens"));
    let mut sheet_app = ReactiveMultiSurfaceNvApp::<AppSceneDemoApp>::create(sheet_id);
    set_surface_key(&mut sheet_app, "sheet");
    assert!(!sheet_app.render(FrameId(1)).is_empty());
    let mut pip_app = ReactiveMultiSurfaceNvApp::<AppSceneDemoApp>::create(pip_id);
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

    let sink = nv_runtime_direct_event_sink();
    let menu = Arc::new(MemoryDesktopMenu::new());
    let scene = Arc::new(MemoryAppScene::new());
    let menu_ops = box_desktop_menu_host_ops(Arc::clone(&menu));
    let scene_ops = box_app_scene_host_ops(Arc::clone(&scene));
    assert!(menu_ops.register_global().is_ok());
    assert!(scene_ops.register_global().is_ok());

    let (ctrl_binding, _) = DirectSurfaceBinding::new(
        SurfaceToken::new(SurfaceId::ROOT, next_global_reload_gen()),
        Arc::new(WakeBridge::new()),
    );
    let mut ctrl_scratch = DirectDrainScratch::default();
    let mut ctrl = ReactiveMultiSurfaceNvApp::<AppSceneDemoApp>::create(SurfaceId::ROOT);
    set_surface_key(&mut ctrl, "controller");
    ctrl.bind_direct_host(Some(ctrl_binding.env()));
    let _ = ctrl.render(FrameId(1));

    let settings_sid = SurfaceId::from_raw_or_null(
        scene
            .open_surface(nativeview_app_scene_demo::settings_window_spec())
            .expect("settings opens"),
    );
    let pip_sid = SurfaceId::from_raw_or_null(scene.open_surface(pip_window_spec()).expect("pip opens"));

    let (settings_binding, _) = DirectSurfaceBinding::new(
        SurfaceToken::new(settings_sid, next_global_reload_gen()),
        Arc::new(WakeBridge::new()),
    );
    let mut settings_scratch = DirectDrainScratch::default();
    let mut settings_app = ReactiveMultiSurfaceNvApp::<AppSceneDemoApp>::create(settings_sid);
    set_surface_key(&mut settings_app, "settings");
    settings_app.bind_direct_host(Some(settings_binding.env()));
    let _ = settings_app.render(FrameId(1));

    // Sibling `"pip"` window MUST remain closable while `"settings"` is mounted with veto enabled.
    scene
        .close_surface(pip_sid.raw(), false)
        .expect("pip close queued");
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
        .close_surface(settings_sid.raw(), false)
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
        .close_surface(settings_sid.raw(), false)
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
fn tray_unavailable_fallback_and_recovery() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    MONITOR_STATE.set(MonitorMetrics::default());
    let sink = nv_runtime_direct_event_sink();
    let _ = emit_desktop_menu_tray_availability_changed(sink, SurfaceToken::NULL, true);

    // Case A: `!has_system_tray` at boot -> opens `"popover"` as Primary immediately.
    let no_tray_menu = Arc::new(MemoryDesktopMenu::with_capabilities(
        DesktopMenuCapabilities {
            has_system_tray: false,
            ..DesktopMenuCapabilities::default()
        },
    ));
    let scene = Arc::new(MemoryAppScene::new());
    let menu_ops = box_desktop_menu_host_ops(Arc::clone(&no_tray_menu));
    let scene_ops = box_app_scene_host_ops(Arc::clone(&scene));
    assert!(menu_ops.register_global().is_ok());
    assert!(scene_ops.register_global().is_ok());

    let (binding, _) = DirectSurfaceBinding::new(
        SurfaceToken::new(SurfaceId::ROOT, next_global_reload_gen()),
        Arc::new(WakeBridge::new()),
    );
    let mut ctrl = ReactiveMultiSurfaceNvApp::<AppSceneDemoApp>::create(SurfaceId::ROOT);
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
    let menu_ops2 = box_desktop_menu_host_ops(Arc::clone(&tray_menu));
    let scene_ops2 = box_app_scene_host_ops(Arc::clone(&scene2));
    assert!(menu_ops2.register_global().is_ok());
    assert!(scene_ops2.register_global().is_ok());

    let (binding2, _) = DirectSurfaceBinding::new(
        SurfaceToken::new(SurfaceId::ROOT, next_global_reload_gen()),
        Arc::new(WakeBridge::new()),
    );
    let mut scratch = DirectDrainScratch::default();
    let mut ctrl2 = ReactiveMultiSurfaceNvApp::<AppSceneDemoApp>::create(SurfaceId::ROOT);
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

    let sink = nv_runtime_direct_event_sink();
    let menu = Arc::new(MemoryDesktopMenu::new());
    let scene = HostAppScene::new(sink);
    let menu_ops = box_desktop_menu_host_ops(Arc::clone(&menu));
    let scene_ops = box_app_scene_host_ops(Arc::clone(&scene));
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

    let mut ctrl = ReactiveMultiSurfaceNvApp::<AppSceneDemoApp>::create(SurfaceId::ROOT);
    set_surface_key(&mut ctrl, "controller");
    ctrl.bind_direct_host(Some(ctrl_binding.env()));
    let _ = ctrl.render(FrameId(1));

    unsafe extern "C" fn count_frame_wake(
        host_ctx: *mut core::ffi::c_void,
        service_id: u32,
        method_id: u32,
        _req_id: u64,
        _payload: nativeview_abi::NvBufferSlice,
        _out_buf: *mut u8,
        _out_cap: usize,
        out_len: *mut usize,
    ) -> i32 {
        if service_id == nativeview_abi::SERVICE_WINDOW
            && method_id == nativeview_abi::METHOD_WINDOW_REQUEST_FRAME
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

    let mut popover = ReactiveMultiSurfaceNvApp::<AppSceneDemoApp>::create(SurfaceId::new(2, 0));
    set_surface_key(&mut popover, "popover");
    popover.bind_host(Some(nativeview_abi::NvHostCallbacks {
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
