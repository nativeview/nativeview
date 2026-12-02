//! End-to-end headless multi-surface integration tests for `examples/menubar-monitor`:
//! - `has_system_tray == true`: `Adaptive` presence, multi-DPI (`16x16 @1x` + `32x32 @2x`) template
//!   tray icon, left-click toggles `"popover"` as `AnchoredFlyout`, right-click Settings opens
//!   `"settings"` singleton, Quit calls `request_app_quit()`.
//! - `has_system_tray == false` & `TrayAvailabilityChanged(false)`: automatic `Primary` fallback.
//! - Live `SharedAtom` cross-surface sync across `"settings"`, `"popover"`, and `"controller"`.

use std::sync::{Arc, Mutex};

use nve_abi::{FrameId, NveMapEntry, NvePropsRef, NveStrSlice, NveValue, SurfaceId, SurfaceToken};
use nve_app_scene::{
    box_app_scene_backend_host_ops, AppPresence, MemoryAppScene, SurfaceRole,
};
use nve_desktop_menu::{
    box_desktop_menu_backend_host_ops, emit_desktop_menu_menu_action,
    emit_desktop_menu_tray_activated, emit_desktop_menu_tray_availability_changed, BarEdge,
    DesktopMenuCapabilities, MemoryDesktopMenu, MenuEventSource, TrayAnchorRect, TrayTrigger,
};
use nve_dioxus::DioxusMultiSurfaceNveApp;
use nve_engine::{NveApp, WakeBridge};
use nve_runtime::direct::{
    next_global_reload_gen, nve_runtime_direct_event_sink, DirectDrainScratch, DirectSurfaceBinding,
};

use nve_example_menubar_monitor::{
    MenubarMonitorApp, MonitorMetrics, MENU_ITEM_QUIT, MENU_ITEM_SETTINGS, MONITOR_STATE, TRAY_ID,
};

static TEST_LOCK: Mutex<()> = Mutex::new(());

fn set_surface_key(app: &mut DioxusMultiSurfaceNveApp<MenubarMonitorApp>, key: &str) {
    let entries = [NveMapEntry {
        key: NveStrSlice::from_str("surface_key"),
        value: NveValue::from_str(key),
    }];
    // SAFETY: `entries` is valid for the synchronous `set_props` call.
    let _ = app.set_props(unsafe { NvePropsRef::from_slice(&entries) });
}

fn drain_surface(
    app: &mut DioxusMultiSurfaceNveApp<MenubarMonitorApp>,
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
fn controller_installs_multi_dpi_tray_toggles_popover_opens_settings_and_quits() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    MONITOR_STATE.set(MonitorMetrics::default());
    let _ = emit_desktop_menu_tray_availability_changed(
        nve_runtime_direct_event_sink(),
        SurfaceToken::NULL,
        true,
    );

    let menu = Arc::new(MemoryDesktopMenu::new());
    let scene = Arc::new(MemoryAppScene::new());
    let menu_ops = box_desktop_menu_backend_host_ops(Arc::clone(&menu) as _);
    let scene_ops = box_app_scene_backend_host_ops(Arc::clone(&scene) as _);
    assert!(menu_ops.register_global().is_ok());
    assert!(scene_ops.register_global().is_ok());

    let ctrl_wake = Arc::new(WakeBridge::new());
    let (ctrl_binding, _) = DirectSurfaceBinding::new(
        SurfaceToken::new(SurfaceId::ROOT, next_global_reload_gen()),
        Arc::clone(&ctrl_wake),
    );
    let mut scratch = DirectDrainScratch::default();
    let mut ctrl = DioxusMultiSurfaceNveApp::<MenubarMonitorApp>::create(SurfaceId::ROOT);
    set_surface_key(&mut ctrl, "controller");
    ctrl.bind_direct_host(Some(ctrl_binding.env()));
    let _ = ctrl.render(FrameId(1));

    // 1. Adaptive presence (Accessory at 0 visible windows) + multi-DPI template tray icon installed.
    assert_eq!(scene.effective_presence(), AppPresence::Accessory);
    assert!(!scene.should_exit_on_last_window_closed());
    let tray = menu.tray_icon(TRAY_ID).expect("controller must install tray icon");
    assert!(tray.is_template);
    assert!(!tray.menu_on_left_click);
    assert_eq!(tray.title, "24%");
    assert_eq!(tray.icon_frames.len(), 2);
    assert_eq!(tray.icon_frames[0].width, 16);
    assert_eq!(tray.icon_frames[0].scale_x100, 100);
    assert_eq!(tray.icon_frames[1].width, 32);
    assert_eq!(tray.icon_frames[1].scale_x100, 200);
    assert!(tray.menu_items.iter().any(|i| i.id == MENU_ITEM_SETTINGS));
    assert!(tray.menu_items.iter().any(|i| i.id == MENU_ITEM_QUIT));

    // 2. Left-click tray icon -> toggles `"popover"` as AnchoredFlyout.
    let sink = nve_runtime_direct_event_sink();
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
    let surfaces = scene.open_surface_roles();
    assert!(
        surfaces
            .iter()
            .any(|(_, k, r)| k == "popover" && *r == SurfaceRole::AnchoredFlyout),
        "left-click must toggle popover as AnchoredFlyout, got {surfaces:?}"
    );

    // 3. Right-click menu Settings -> opens `"settings"` Secondary singleton.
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
            .any(|(_, k, r)| k == "settings" && *r == SurfaceRole::Secondary),
        "Settings menu item must open Secondary singleton"
    );
    assert_eq!(scene.effective_presence(), AppPresence::Standard);

    // 4. SharedAtom mutation syncs live across popover, settings, and controller tray title!
    let pop_wake = Arc::new(WakeBridge::new());
    let (pop_binding, _) = DirectSurfaceBinding::new(
        SurfaceToken::new(SurfaceId::new(2, 0), next_global_reload_gen()),
        Arc::clone(&pop_wake),
    );
    let mut popover = DioxusMultiSurfaceNveApp::<MenubarMonitorApp>::create(SurfaceId::new(2, 0));
    set_surface_key(&mut popover, "popover");
    popover.bind_direct_host(Some(pop_binding.env()));
    let _ = popover.render(FrameId(1));

    MONITOR_STATE.with_mut(|s| {
        s.cpu_pct = 88;
        s.alert_badge = true;
    });
    let _ = ctrl.render(FrameId(2));
    let _ = popover.render(FrameId(2));
    assert_eq!(menu.tray_icon(TRAY_ID).unwrap().title, "88%");
    assert_eq!(scene.badge().as_deref(), Some("88%"));

    // 5. Right-click menu Quit -> requests app quit.
    let _ = emit_desktop_menu_menu_action(
        sink,
        SurfaceToken::NULL,
        MenuEventSource::TrayMenu,
        0,
        MENU_ITEM_QUIT,
    );
    drain_surface(&mut ctrl, &ctrl_binding, &mut scratch);
    assert!(scene.quit_requests() >= 1);

    popover.bind_direct_host(None);
    ctrl.bind_direct_host(None);
    pop_binding.deactivate_and_invalidate();
    ctrl_binding.deactivate_and_invalidate();
    scene_ops.unregister_global();
    menu_ops.unregister_global();
}

#[test]
fn falls_back_to_primary_window_when_tray_unavailable_or_lost() {
    let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    MONITOR_STATE.set(MonitorMetrics::default());
    let _ = emit_desktop_menu_tray_availability_changed(
        nve_runtime_direct_event_sink(),
        SurfaceToken::NULL,
        true,
    );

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
    let mut ctrl = DioxusMultiSurfaceNveApp::<MenubarMonitorApp>::create(SurfaceId::ROOT);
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

    // Case B: live `tray_availability_changed(false)` -> opens `"popover"` as Primary.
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
    let mut ctrl2 = DioxusMultiSurfaceNveApp::<MenubarMonitorApp>::create(SurfaceId::ROOT);
    set_surface_key(&mut ctrl2, "controller");
    ctrl2.bind_direct_host(Some(binding2.env()));
    let _ = ctrl2.render(FrameId(1));
    assert!(scene2.open_surface_roles().is_empty());

    let _ = emit_desktop_menu_tray_availability_changed(
        nve_runtime_direct_event_sink(),
        SurfaceToken::NULL,
        false,
    );
    drain_surface(&mut ctrl2, &binding2, &mut scratch);
    assert!(
        scene2
            .open_surface_roles()
            .iter()
            .any(|(_, k, r)| k == "popover" && *r == SurfaceRole::Primary),
        "must fall back to Primary when tray_availability_changed(false) fires"
    );

    // Tray recovery (`available: true`) re-installs the tray icon cleanly.
    use nve_desktop_menu::DesktopMenuBackend;
    tray_menu.remove_tray_icon(TRAY_ID).ok();
    let _ = emit_desktop_menu_tray_availability_changed(
        nve_runtime_direct_event_sink(),
        SurfaceToken::NULL,
        true,
    );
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
fn host_app_scene_and_shared_atom_cross_surface_wake_integration() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use nve_app_scene::{AppSceneCommand, HostAppScene};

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
    let mut ctrl = DioxusMultiSurfaceNveApp::<MenubarMonitorApp>::create(SurfaceId::ROOT);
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
        if service_id == nve_abi::SERVICE_WINDOW && method_id == nve_abi::METHOD_WINDOW_REQUEST_FRAME {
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

    let mut popover = DioxusMultiSurfaceNveApp::<MenubarMonitorApp>::create(SurfaceId::new(2, 0));
    set_surface_key(&mut popover, "popover");
    popover.bind_host(Some(nve_abi::NveHostCallbacks {
        host_ctx: Arc::as_ptr(&pop_wakes).cast_mut().cast(),
        invoke: Some(count_frame_wake),
        channel_publish: None,
    }));
    popover.bind_direct_host(Some(pop_binding.env()));
    let _ = popover.render(FrameId(1));

    // Mutating MONITOR_STATE wakes the sibling popover surface via SERVICE_WINDOW::METHOD_WINDOW_REQUEST_FRAME!
    let before = pop_wakes.load(Ordering::Relaxed);
    MONITOR_STATE.with_mut(|s| s.cpu_pct = 91);
    assert!(
        pop_wakes.load(Ordering::Relaxed) > before,
        "SharedAtom mutation must fire sibling surface wake callback"
    );

    // Controller set Adaptive presence on real HostAppScene and queued SetPresence command.
    assert_eq!(scene.requested_presence(), AppPresence::Adaptive);
    assert!(scene
        .drain_queued_commands()
        .iter()
        .any(|c| matches!(c, AppSceneCommand::SetPresence { requested: AppPresence::Adaptive, .. })));
    assert_eq!(scene.wm_pending_events_len(), 0);

    popover.bind_host(None);
    popover.bind_direct_host(None);
    ctrl.bind_direct_host(None);
    pop_binding.deactivate_and_invalidate();
    ctrl_binding.deactivate_and_invalidate();
    scene_ops.unregister_global();
    menu_ops.unregister_global();
}
