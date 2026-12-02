//! Integration tests for `nve-app-scene`: `MemoryAppScene`, `ServiceSlots` (`SLOT_APP_SCENE`),
//! Direct-FFI ops/client round-trip, event decoding, ingress validation, and debounce suppression.

use std::sync::Arc;

use nve_abi::{SurfaceId, SurfaceToken};
use nve_app_scene::generated::AppSceneBackend as GeneratedAppSceneBackend;
use nve_app_scene::{
    box_app_scene_backend_host_ops, decode_app_scene_presence_changed,
    decode_app_scene_surface_lifecycle, validate_badge, validate_flyout_reanchor_spec,
    validate_surface_key, validate_surface_open_spec, validate_title, AppPresence, AppSceneBackend,
    AppSceneEvent, DirectAppSceneClient, FlyoutAnchorKind, FlyoutEdge, FlyoutReanchorSpec,
    MemoryAppScene, SceneState, ScreenRect, Size2f, SurfaceLifecycleKind, SurfaceOpenSpec,
    EVENT_PRESENCE_CHANGED, EVENT_SURFACE_LIFECYCLE, MAX_SURFACE_KEY_BYTES, MAX_WINDOW_TITLE_BYTES,
};
use nve_codec::{ByteWriter, NveEncode};
use nve_host_services::{ServiceSlotsBuilder, SLOT_APP_SCENE};

#[test]
fn service_slots_and_direct_client_roundtrip() {
    let backend = Arc::new(MemoryAppScene::new());
    let slots = ServiceSlotsBuilder::new()
        .set::<dyn AppSceneBackend>(backend.clone())
        .build();
    let svc = slots
        .get::<dyn AppSceneBackend>()
        .expect("SLOT_APP_SCENE registered");
    assert_eq!(SLOT_APP_SCENE.raw(), 9);

    let caps = svc.capabilities().expect("capabilities");
    assert!(caps.supports_multi_surface);
    assert!(caps.supports_accessory_mode);
    assert!(caps.supports_anchored_flyout);

    // Direct-FFI client round-trip against the same backend.
    let owned_ops = box_app_scene_backend_host_ops(backend.clone());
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
