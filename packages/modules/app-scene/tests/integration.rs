//! Integration tests for `nativeview-app-scene`: `MemoryAppScene`, `ServiceSlots` (`SLOT_APP_SCENE`),
//! Direct-FFI ops/client round-trip, event decoding, ingress validation, and debounce suppression.

nativeview_test_support::install_counting_allocator!();

use std::sync::Arc;

use std::sync::Mutex;

use nativeview_abi::{NvDirectEventSink, SurfaceId, SurfaceToken};
use nativeview_app_scene::{
    box_app_scene_host_ops, decode_app_scene_presence_changed,
    decode_app_scene_surface_lifecycle, validate_badge, validate_flyout_reanchor_spec,
    validate_surface_key, validate_surface_open_spec, validate_title, AppPresence, AppSceneBackend,
    AppSceneCommand, AppSceneEvent, AppSceneService, DirectAppSceneClient, FlyoutAnchorKind,
    FlyoutEdge, FlyoutReanchorSpec, HostAppScene, MemoryAppScene, NativeAppScenePlatform,
    OsCloseAction, SceneState, ScreenRect, Size2f, SurfaceLifecycleKind, SurfaceOpenSpec,
    EVENT_PRESENCE_CHANGED, EVENT_SURFACE_LIFECYCLE, MAX_SURFACE_KEY_BYTES,
    MAX_WINDOW_TITLE_BYTES,
};
use nativeview_interop::SurfacePresentation;
use nativeview_codec::{ByteWriter, NvEncode};
use nativeview_host_services::{ServiceSlotsBuilder, SLOT_APP_SCENE};

#[test]
fn service_slots_and_direct_client_roundtrip() {
    let backend = Arc::new(MemoryAppScene::new());
    let slots = ServiceSlotsBuilder::new()
        .set_value(AppSceneService::new(backend.clone()))
        .build();
    let svc = slots
        .get::<AppSceneService>()
        .expect("SLOT_APP_SCENE registered");
    assert_eq!(SLOT_APP_SCENE.raw(), 9);

    let caps = svc.capabilities().expect("capabilities");
    assert!(caps.supports_multi_surface);
    assert!(caps.supports_accessory_mode);
    assert!(caps.supports_anchored_flyout);

    // Direct-FFI client round-trip against the same backend.
    let owned_ops = box_app_scene_host_ops(backend.clone());
    let direct =
        DirectAppSceneClient::from_owned_ops(&owned_ops, SurfaceToken::NULL).expect("valid ops");

    direct
        .set_app_presence(AppPresence::Adaptive)
        .expect("set presence");
    assert_eq!(backend.effective_presence(), AppPresence::Accessory);
    assert!(!backend.should_exit_on_last_window_closed());

    direct
        .set_app_badge(Some("3".to_owned()))
        .expect("set badge");
    assert_eq!(backend.badge().as_deref(), Some("3"));

    // Open a singleton settings window -> Adaptive promotes to Standard.
    let settings_raw = direct
        .open_surface(SurfaceOpenSpec::secondary_singleton(
            "settings", "Settings", 680.0, 480.0,
        ))
        .expect("open settings");
    assert_ne!(settings_raw, 0);
    assert_eq!(backend.effective_presence(), AppPresence::Standard);

    // Re-opening singleton returns the same surface_id instead of duplicating.
    let reused_raw = direct
        .open_surface(SurfaceOpenSpec::secondary_singleton(
            "settings", "Settings", 680.0, 480.0,
        ))
        .expect("reuse settings");
    assert_eq!(reused_raw, settings_raw);
    assert_eq!(backend.open_surface_count(), 1);

    // Close settings -> Adaptive returns to Accessory.
    direct
        .close_surface(settings_raw, true)
        .expect("close settings");
    assert_eq!(backend.effective_presence(), AppPresence::Accessory);
    assert_eq!(backend.open_surface_count(), 0);

    let displays = direct.list_displays().expect("list displays");
    assert_eq!(displays.len(), 1);
    assert!(displays[0].is_primary);
}

#[test]
fn status_flyout_toggle_hibernation_and_debounce() {
    let backend = MemoryAppScene::new();
    let spec = SurfaceOpenSpec::status_flyout(
        "popover",
        1,
        Some(ScreenRect::new(1380.0, 0.0, 28.0, 25.0)),
        Size2f::new(340.0, 480.0),
    );

    // First toggle opens the flyout.
    let sid = backend
        .toggle_surface(spec.clone())
        .expect("toggle open")
        .expect("opened surface id");
    assert_eq!(backend.visible_surface_count(), 1);

    // Second toggle hibernates it (hibernate_on_dismiss == true) and returns None.
    assert_eq!(
        backend.toggle_surface(spec.clone()).expect("toggle close"),
        None
    );
    assert_eq!(backend.open_surface_count(), 1);
    assert_eq!(backend.visible_surface_count(), 0);

    // Simulate outside-click dismissal + immediate status-item click within 200 ms debounce window.
    backend.set_clock_ns(1_000_000_000);
    backend.record_flyout_dismissal(spec.anchor_rect);
    backend.set_clock_ns(1_050_000_000);
    assert_eq!(
        backend
            .toggle_surface(spec.clone())
            .expect("debounced toggle"),
        None,
        "status-item toggle within debounce window must be suppressed"
    );

    // Next click outside debounce window resumes the hibernated singleton surface with the same ID.
    backend.set_clock_ns(1_300_000_000);
    let resumed = backend
        .toggle_surface(spec)
        .expect("toggle resume")
        .expect("resumed surface id");
    assert_eq!(resumed, sid);
    assert_eq!(backend.visible_surface_count(), 1);

    backend
        .set_surface_state(sid, SceneState::Normal)
        .expect("set state");
}

#[test]
fn ingress_validation_rejects_malformed_requests() {
    assert!(validate_surface_key("").is_err());
    assert!(validate_surface_key("bad\nkey").is_err());
    assert!(validate_surface_key(&"a".repeat(MAX_SURFACE_KEY_BYTES + 1)).is_err());
    assert!(validate_title("bad\0title").is_err());
    assert!(validate_title(&"t".repeat(MAX_WINDOW_TITLE_BYTES + 1)).is_err());
    assert!(validate_badge(Some(&"b".repeat(65))).is_err());

    let mut bad_nan = SurfaceOpenSpec::primary("main", "App", f32::NAN, 400.0);
    assert!(validate_surface_open_spec(&bad_nan).is_err());
    bad_nan.initial_bounds.width = 400.0;
    bad_nan.min_size = Some(Size2f::new(500.0, 200.0));
    bad_nan.max_size = Some(Size2f::new(300.0, 200.0));
    assert!(validate_surface_open_spec(&bad_nan).is_err());

    let mut bad_sheet = SurfaceOpenSpec::sheet(
        "s",
        SurfaceId::new(1, 0),
        "Sheet",
        Size2f::new(300.0, 200.0),
    );
    bad_sheet.parent_surface_id = 0;
    assert!(validate_surface_open_spec(&bad_sheet).is_err());

    let mut bad_flyout = SurfaceOpenSpec::status_flyout("pop", 0, None, Size2f::new(300.0, 200.0));
    assert!(validate_surface_open_spec(&bad_flyout).is_err());
    bad_flyout.anchor_id = 1;
    assert!(validate_surface_open_spec(&bad_flyout).is_ok());

    let bad_reanchor = FlyoutReanchorSpec {
        surface_id: 0,
        anchor_kind: FlyoutAnchorKind::StatusItem,
        anchor_id: 1,
        anchor_rect: None,
        preferred_edge: FlyoutEdge::Auto,
    };
    assert!(validate_flyout_reanchor_spec(&bad_reanchor).is_err());

    // Unknown window flags bits must be rejected.
    let mut bad_flags = SurfaceOpenSpec::primary("main", "App", 800.0, 600.0);
    bad_flags.flags = 1u32 << 31;
    assert!(validate_surface_open_spec(&bad_flags).is_err());

    // Sub-epsilon initial_bounds must be rejected (matches `WindowRect::validate(false)`).
    let bad_tiny = SurfaceOpenSpec::primary("main", "App", f32::EPSILON * 0.5, 400.0);
    assert!(validate_surface_open_spec(&bad_tiny).is_err());

    // `SurfaceRect` reanchor requires a non-zero `anchor_id` (target surface_id).
    let bad_surface_reanchor = FlyoutReanchorSpec {
        surface_id: 2,
        anchor_kind: FlyoutAnchorKind::SurfaceRect,
        anchor_id: 0,
        anchor_rect: Some(ScreenRect::new(10.0, 10.0, 40.0, 20.0)),
        preferred_edge: FlyoutEdge::Bottom,
    };
    assert!(validate_flyout_reanchor_spec(&bad_surface_reanchor).is_err());
}

#[test]
fn memory_app_scene_reanchor_close_request_clamped_bounds_and_debounce_points() {
    let backend = MemoryAppScene::new();

    // Non-hibernating window: `close_surface(sid, false)` routes through `request_close`, not force-close!
    let mut settings = SurfaceOpenSpec::secondary_singleton("settings", "Settings", 400.0, 300.0);
    settings.min_size = Some(Size2f::new(300.0, 200.0));
    settings.max_size = Some(Size2f::new(800.0, 600.0));
    let sid_raw = backend.open_surface(settings).expect("open settings");
    let sid = SurfaceId::from_raw(sid_raw).unwrap();
    let _ = backend.take_events();

    // `set_surface_bounds` clamps against `min_size` and emits clamped bounds.
    backend
        .set_surface_bounds(sid_raw, ScreenRect::new(50.0, 60.0, 100.0, 80.0))
        .expect("set bounds");
    let bounds_events = backend.take_events();
    assert!(bounds_events.iter().any(|ev| matches!(
        ev,
        AppSceneEvent::SurfaceBoundsChanged { update }
            if update.surface_id == sid_raw && update.width == 300.0 && update.height == 200.0
    )));

    backend.close_surface(sid_raw, false).expect("request close");
    assert_eq!(backend.open_surface_count(), 1, "soft close must await respond_close_request");
    assert!(backend.take_events().iter().any(|ev| matches!(
        ev,
        AppSceneEvent::SurfaceLifecycle { surface_id, kind: SurfaceLifecycleKind::CloseRequested }
            if *surface_id == sid
    )));
    backend
        .respond_close_request(sid_raw, true)
        .expect("confirm close");
    assert_eq!(backend.open_surface_count(), 0);

    // Real `reanchor_flyout` updates stored bounds & emits `SurfaceBoundsChanged`.
    let flyout_spec = SurfaceOpenSpec::status_flyout(
        "pop",
        1,
        Some(ScreenRect::new(1380.0, 0.0, 28.0, 25.0)),
        Size2f::new(300.0, 200.0),
    );
    let fid_raw = backend.open_surface(flyout_spec.clone()).expect("open flyout");
    let fid = SurfaceId::from_raw(fid_raw).unwrap();
    let _ = backend.take_events();

    backend
        .reanchor_flyout(FlyoutReanchorSpec {
            surface_id: fid_raw,
            anchor_kind: FlyoutAnchorKind::ScreenRect,
            anchor_id: 0,
            anchor_rect: Some(ScreenRect::new(200.0, 100.0, 40.0, 20.0)),
            preferred_edge: FlyoutEdge::Bottom,
        })
        .expect("reanchor flyout");
    let new_bounds = backend.surface_bounds(fid).expect("flyout bounds");
    assert!((new_bounds.y - 126.0).abs() < 1e-2, "expected y=126, got {new_bounds:?}");
    assert!(backend.take_events().iter().any(|ev| matches!(
        ev,
        AppSceneEvent::SurfaceBoundsChanged { update } if update.surface_id == fid_raw
    )));

    // Duplicate hibernate suppresses duplicate events.
    backend.close_surface(fid_raw, false).expect("hibernate 1");
    let hib1 = backend.take_events();
    assert_eq!(hib1.len(), 2);
    backend.close_surface(fid_raw, false).expect("hibernate 2");
    assert!(backend.take_events().is_empty(), "duplicate hibernate must emit zero events");

    // Multi-status-item debounce: dismissing item A at x=1380 must NOT suppress toggling item B at x=500!
    backend.set_clock_ns(2_000_000_000);
    backend.record_flyout_dismissal(Some(ScreenRect::new(1380.0, 0.0, 28.0, 25.0)));
    backend.set_clock_ns(2_050_000_000);
    let item_b = SurfaceOpenSpec::status_flyout(
        "pop_b",
        2,
        Some(ScreenRect::new(500.0, 0.0, 28.0, 25.0)),
        Size2f::new(260.0, 180.0),
    );
    assert!(
        backend.toggle_surface(item_b).expect("toggle B").is_some(),
        "different status item outside recorded anchor rect must open immediately"
    );
}

#[test]
fn direct_event_decode_roundtrip() {
    let mut w = ByteWriter::new();
    7u32.encode(&mut w).expect("encode surface_id");
    (SurfaceLifecycleKind::Opened as u8)
        .encode(&mut w)
        .expect("encode lifecycle kind");
    let raw = w.as_slice();
    let decoded = decode_app_scene_surface_lifecycle(raw).expect("decode lifecycle");
    assert_eq!(decoded.surface_id, 7);
    assert_eq!(decoded.kind, SurfaceLifecycleKind::Opened);
    assert_eq!(
        AppSceneEvent::read_direct(EVENT_SURFACE_LIFECYCLE, raw),
        Some(AppSceneEvent::SurfaceLifecycle {
            surface_id: SurfaceId::new(7, 0),
            kind: SurfaceLifecycleKind::Opened,
        })
    );

    let mut pw = ByteWriter::new();
    (AppPresence::Adaptive as u8)
        .encode(&mut pw)
        .expect("encode presence");
    let praw = pw.as_slice();
    let pdec = decode_app_scene_presence_changed(praw).expect("decode presence");
    assert_eq!(pdec.presence, AppPresence::Adaptive);
    assert_eq!(
        AppSceneEvent::read_direct(EVENT_PRESENCE_CHANGED, praw),
        Some(AppSceneEvent::PresenceChanged {
            presence: AppPresence::Adaptive,
        })
    );
}

#[test]
fn host_app_scene_lifecycle_debounce_reanchor_modal_and_zero_wm_leak() {
    let sink = NvDirectEventSink {
        sink_ctx: core::ptr::null_mut(),
        emit_fn: None,
    };
    let platform = Arc::new(NativeAppScenePlatform::new(sink));
    let scene = HostAppScene::with_platform(platform, sink);
    let cmds = Arc::new(Mutex::new(Vec::<AppSceneCommand>::new()));
    let cmds_cb = Arc::clone(&cmds);
    scene.set_command_sink(Arc::new(move |cmd| {
        cmds_cb.lock().unwrap().push(cmd);
    }));

    // App sets Adaptive BEFORE boot registers initial headless controller (M5 safety).
    let _ = scene.set_app_presence(AppPresence::Adaptive);
    scene
        .register_initial_surface(
            SurfaceId::ROOT,
            "controller",
            SurfacePresentation::Headless,
            AppPresence::Standard,
        )
        .expect("register headless controller");
    assert_eq!(scene.requested_presence(), AppPresence::Adaptive);
    assert_eq!(scene.effective_presence(), AppPresence::Accessory);
    assert_eq!(scene.wm_pending_events_len(), 0);

    // Transparent flag is set on vibrancy flyouts (B8).
    let anchor = ScreenRect::new(1380.0, 0.0, 28.0, 25.0);
    let flyout_spec = SurfaceOpenSpec::status_flyout(
        "popover",
        1,
        Some(anchor),
        Size2f::new(320.0, 220.0),
    );
    assert_ne!(
        flyout_spec.flags & nativeview_interop::WindowFlags::TRANSPARENT.bits(),
        0
    );

    let fid_raw = scene
        .toggle_surface(flyout_spec.clone())
        .expect("toggle open")
        .expect("flyout id");
    let fid = SurfaceId::from_raw(fid_raw).unwrap();
    assert_eq!(scene.wm_pending_events_len(), 0);

    // Intrinsic flyout bounds calculation clamps against min/max.
    let measured = scene
        .compute_flyout_bounds_for_size(fid, 280.0, 190.0)
        .expect("computed flyout bounds");
    assert!((measured.width - 280.0).abs() < 1.5);
    assert!((measured.height - 190.0).abs() < 1.5);

    // Visible singleton reuse with changed bounds dispatches SetBounds before FocusSurface (M6).
    cmds.lock().unwrap().clear();
    let mut resized_spec = flyout_spec.clone();
    resized_spec.initial_bounds.width = 360.0;
    let reused = scene.open_surface(resized_spec).expect("reuse flyout");
    assert_eq!(reused, fid_raw);
    {
        let log = cmds.lock().unwrap();
        assert!(
            matches!(log.first(), Some(AppSceneCommand::SetBounds { surface_id, .. }) if *surface_id == fid),
            "expected SetBounds first, got {log:?}"
        );
        assert!(
            matches!(log.get(1), Some(AppSceneCommand::FocusSurface { surface_id }) if *surface_id == fid),
            "expected FocusSurface second, got {log:?}"
        );
    }

    // Reanchor flyout updates bounds cleanly.
    scene
        .reanchor_flyout(FlyoutReanchorSpec {
            surface_id: fid_raw,
            anchor_kind: FlyoutAnchorKind::ScreenRect,
            anchor_id: 0,
            anchor_rect: Some(ScreenRect::new(200.0, 100.0, 40.0, 20.0)),
            preferred_edge: FlyoutEdge::Bottom,
        })
        .expect("reanchor flyout");
    assert_eq!(scene.wm_pending_events_len(), 0);

    // M2: Outside click at unrelated point (10, 500) dismisses WITHOUT arming debounce!
    scene.set_synthetic_clock_ns(Some(1_000_000_000));
    let dismiss_cmd = scene
        .handle_transient_dismiss(fid, false, Some((10.0, 500.0)))
        .expect("dismiss outside");
    assert!(matches!(
        dismiss_cmd,
        AppSceneCommand::HibernateSurface { surface_id } if surface_id == fid
    ));
    scene.set_synthetic_clock_ns(Some(1_050_000_000));
    let reopened = scene
        .toggle_surface(flyout_spec.clone())
        .expect("toggle after unrelated outside click");
    assert_eq!(
        reopened,
        Some(fid_raw),
        "unrelated outside click at (10, 500) must NOT suppress reopen"
    );

    // M2: Outside click INSIDE anchor rect arms debounce and suppresses reopen within 200ms!
    scene.set_synthetic_clock_ns(Some(2_000_000_000));
    let _ = scene
        .handle_transient_dismiss(fid, false, Some((1390.0, 10.0)))
        .expect("dismiss inside anchor");
    scene.set_synthetic_clock_ns(Some(2_050_000_000));
    assert_eq!(
        scene
            .toggle_surface(flyout_spec.clone())
            .expect("debounced toggle"),
        None,
        "click inside anchor rect within 200ms must suppress reopen"
    );

    // Escape dismissal does NOT arm debounce.
    scene.set_synthetic_clock_ns(Some(3_000_000_000));
    assert_eq!(
        scene.toggle_surface(flyout_spec.clone()).expect("reopen"),
        Some(fid_raw)
    );
    let esc_cmd = scene
        .handle_transient_dismiss(fid, true, None)
        .expect("escape dismiss");
    assert!(matches!(
        esc_cmd,
        AppSceneCommand::HibernateSurface { surface_id } if surface_id == fid
    ));
    scene.set_synthetic_clock_ns(Some(3_020_000_000));
    assert_eq!(
        scene.toggle_surface(flyout_spec).expect("reopen after escape"),
        Some(fid_raw)
    );

    // Secondary window + modal sheet: modal blocking + close-veto + cascade close!
    let sec_raw = scene
        .open_surface(SurfaceOpenSpec::secondary_singleton(
            "settings", "Settings", 400.0, 300.0,
        ))
        .expect("open settings");
    let sec = SurfaceId::from_raw(sec_raw).unwrap();
    assert_eq!(scene.effective_presence(), AppPresence::Standard);
    let sheet_raw = scene
        .open_surface(SurfaceOpenSpec::sheet(
            "confirm",
            sec,
            "Confirm",
            Size2f::new(280.0, 160.0),
        ))
        .expect("open sheet");
    let sheet = SurfaceId::from_raw(sheet_raw).unwrap();
    assert_eq!(scene.active_modal_blocker(sec), Some(sheet));
    assert_eq!(scene.on_os_surface_focused(sec, true), Err(sheet));
    assert_eq!(scene.request_os_close(sec), OsCloseAction::BlockedByModal(sheet));

    // Close sheet via OS close-request veto then allow.
    assert_eq!(scene.request_os_close(sheet), OsCloseAction::CloseRequested);
    assert!(scene.is_close_pending(sheet));
    scene
        .respond_close_request(sheet_raw, false)
        .expect("veto sheet close");
    assert!(!scene.is_close_pending(sheet));
    assert!(scene.is_surface_open(sheet));

    assert_eq!(scene.request_os_close(sheet), OsCloseAction::CloseRequested);
    scene
        .respond_close_request(sheet_raw, true)
        .expect("allow sheet close");
    assert!(!scene.is_surface_open(sheet));
    assert_eq!(scene.active_modal_blocker(sec), None);

    // External OS close of settings returns Adaptive to Accessory.
    let closed = scene.on_os_surface_closed(sec);
    assert_eq!(closed, vec![sec]);
    assert_eq!(scene.effective_presence(), AppPresence::Accessory);

    // Displays query succeeds without panic.
    let displays = scene.list_displays().expect("list_displays");
    for d in &displays {
        assert!(d.scale_factor > 0.0);
    }

    // B9: WindowManager event queue stayed completely drained throughout.
    assert_eq!(scene.wm_pending_events_len(), 0);
}

#[test]
fn win32_input_pane_occluded_rect_maps_docked_keyboard_and_ignores_floating() {
    use nativeview_abi::{KeyboardInsetFlags, KeyboardInsets};
    use nativeview_app_scene::input_pane_occluded_to_insets;

    // Bottom-docked full-width touch keyboard covering bottom 280 DIPs of 1280x800 client area.
    let docked = input_pane_occluded_to_insets(0.0, 520.0, 1280.0, 280.0, 1280.0, 800.0);
    assert!(docked.visible());
    assert!(!docked.os_adjusts_resize(), "Win32 InputPane never resizes HWND");
    assert_eq!(docked.flags, KeyboardInsetFlags::VISIBLE);
    assert!((docked.height - 280.0).abs() < 1e-3);
    assert_eq!(KeyboardInsets::from_le_bytes(docked.to_le_bytes()), docked);

    // Floating / split touch keyboard (< 90% width) must not report full-width bottom occlusion.
    assert_eq!(
        input_pane_occluded_to_insets(200.0, 520.0, 800.0, 280.0, 1280.0, 800.0),
        KeyboardInsets::HIDDEN
    );
    // Undocked keyboard hovering in upper half of client area must not report bottom occlusion.
    assert_eq!(
        input_pane_occluded_to_insets(0.0, 100.0, 1280.0, 260.0, 1280.0, 800.0),
        KeyboardInsets::HIDDEN
    );
    // Empty / non-finite rects return HIDDEN.
    assert_eq!(
        input_pane_occluded_to_insets(0.0, 0.0, 0.0, 0.0, 1280.0, 800.0),
        KeyboardInsets::HIDDEN
    );
    assert_eq!(
        input_pane_occluded_to_insets(0.0, f32::NAN, 1280.0, 280.0, 1280.0, 800.0),
        KeyboardInsets::HIDDEN
    );

    // Null HWND returns None cleanly on all targets without UB or leaks.
    // SAFETY: Passing a null HWND is explicitly guarded and returns None on all targets.
    let obs = unsafe {
        nativeview_app_scene::WinInputPaneObserver::attach(core::ptr::null_mut(), |_| {})
    };
    assert!(obs.is_none());
}

#[test]
fn progress_roundtrips_and_clears_on_last_close() {
    use nativeview_app_scene::AppProgress::*;
    let scene = Arc::new(MemoryAppScene::new());
    let ops = box_app_scene_host_ops(scene.clone());
    let client = DirectAppSceneClient::from_owned_ops(&ops, SurfaceToken::NULL).unwrap();
    assert_eq!(scene.progress(), Clear);
    for (input, expected) in [
        (Normal(0), Normal(0)),
        (Error(100), Error(100)),
        (Warning(101), Warning(100)),
        (Error(255), Error(100)),
        (Indeterminate, Indeterminate),
        (Clear, Clear),
        (Normal(255), Normal(100)),
    ] {
        let (result, allocs) =
            nativeview_test_support::measure_allocs(|| client.set_app_progress(input));
        result.unwrap();
        assert_eq!(allocs.allocs, 0);
        assert_eq!(scene.progress(), expected);
    }
    let one = client.open_surface(SurfaceOpenSpec::primary("one", "One", 320., 200.)).unwrap();
    let two = client.open_surface(SurfaceOpenSpec::secondary_singleton("two", "Two", 320., 200.)).unwrap();
    client.close_surface(two, true).unwrap();
    assert_eq!(scene.progress(), Normal(100));
    client.close_surface(one, false).unwrap();
    client.respond_close_request(one, false).unwrap();
    assert_eq!(scene.progress(), Normal(100));
    client.close_surface(one, false).unwrap();
    client.respond_close_request(one, true).unwrap();
    assert_eq!(scene.progress(), Clear);
}
