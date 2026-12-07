//! Real CPU-Skia verification of `packages/modules/notifications/example`:
//! - Isolated `MemoryNotifications` headless smoke & cropped inspector-card pixel transitions,
//! - `NotificationsDesktopBridge` global Direct-FFI ops registration, live app execution, and
//!   post-drop unregistration verification (`NV_MOD_NOTIFICATIONS_SERVICE_ID`).
#![cfg(not(target_arch = "wasm32"))]

use std::sync::{Arc, Mutex};

use nativeview_abi::{
    get_direct_host_ops, ColorRgba, FrameId, InterfaceId, SurfaceId, SurfaceToken,
};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_skia_desktop::{
    has_non_uniform_pixels, press_test_id, render_node_interior,
};
use nativeview_notifications::{
    MemoryNotifications, NotificationPermission, NvModNotificationsHostOps,
    NV_MOD_NOTIFICATIONS_SCHEMA_HASH, NV_MOD_NOTIFICATIONS_SERVICE_ID,
};
use nativeview_notifications_showcase::create_notifications_surface;
use nativeview_notifications_showcase::desktop::{
    global_direct_env, run_notifications_smoke, NotificationsDesktopBridge, WINDOW_HEIGHT,
    WINDOW_WIDTH,
};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::TextContent;
use nativeview_tables::TestIdExt;

static GLOBAL_NOTIFICATIONS_LOCK: Mutex<()> = Mutex::new(());

fn collect_text(store: &NodeStore, id: NodeId) -> String {
    let mut out = String::new();
    if let Some(tc) = store.try_row::<TextContent>(id) {
        out.push_str(tc.text());
    }
    for &child in store.children(id) {
        out.push_str(&collect_text(store, child));
    }
    out
}

#[test]
fn skia_headless_smoke_renders_and_exercises_notification_transitions() {
    let _guard = GLOBAL_NOTIFICATIONS_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let report =
        run_notifications_smoke(None).expect("notifications Skia headless smoke must pass");
    assert!(report.rendered_non_blank);
    assert!(report.post_pixels_distinct);
    assert!(report.poll_pixels_distinct);
    assert!(report.clear_pixels_distinct);
}

#[test]
fn skia_cropped_inspector_card_updates_pixels_across_post_poll_and_cancel() {
    let _guard = GLOBAL_NOTIFICATIONS_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let memory = Arc::new(MemoryNotifications::with_permission(
        NotificationPermission::Granted,
    ));
    let _bridge = NotificationsDesktopBridge::try_with_backend(Arc::clone(&memory))
        .expect("register MemoryNotifications bridge");

    let mut app = ReactiveRuntimeApp::new(create_notifications_surface());
    let _ = app.bind_direct_host_sync(Some(global_direct_env(SurfaceToken::new(
        SurfaceId::ROOT,
        1,
    ))));

    let mut backend = SkiaBackend::new();
    let clear = ColorRgba::rgb(11, 16, 27);

    let empty_card = render_node_interior(
        app.surface_mut(),
        &mut backend,
        FrameId(1),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "notifications-inspector-card",
        2,
    )
    .expect("render empty inspector card");
    assert!(has_non_uniform_pixels(&empty_card.rgba));

    press_test_id(app.surface_mut(), "preset-actions").expect("press preset-actions");
    let posted_card = render_node_interior(
        app.surface_mut(),
        &mut backend,
        FrameId(2),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "notifications-inspector-card",
        2,
    )
    .expect("render posted inspector card");
    assert_ne!(
        posted_card.rgba, empty_card.rgba,
        "cropped inspector card must change pixels after posting notification"
    );

    press_test_id(app.surface_mut(), "action-cancel-all").expect("press action-cancel-all");
    let cleared_card = render_node_interior(
        app.surface_mut(),
        &mut backend,
        FrameId(3),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "notifications-inspector-card",
        2,
    )
    .expect("render cleared inspector card");
    assert_ne!(
        cleared_card.rgba, posted_card.rgba,
        "cropped inspector card must change pixels after cancelling notifications"
    );
}

#[test]
fn notifications_desktop_bridge_registers_exercises_app_and_unregisters_direct_ffi_ops() {
    let _guard = GLOBAL_NOTIFICATIONS_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());

    let lookup = || {
        get_direct_host_ops(
            core::ptr::null_mut(),
            InterfaceId(NV_MOD_NOTIFICATIONS_SERVICE_ID.0),
            NV_MOD_NOTIFICATIONS_SCHEMA_HASH,
            core::mem::size_of::<NvModNotificationsHostOps>(),
        )
    };
    assert!(
        lookup().is_null(),
        "global notifications Direct-FFI slot must start empty before bridge creation"
    );

    let bridge = NotificationsDesktopBridge::try_new().expect("register NotificationsDesktopBridge");
    assert!(
        !lookup().is_null(),
        "NotificationsDesktopBridge must register NV_MOD_NOTIFICATIONS_SERVICE_ID in global Direct-FFI table"
    );

    let mut app = ReactiveRuntimeApp::new(create_notifications_surface());
    let _ = app.bind_direct_host_sync(Some(global_direct_env(SurfaceToken::new(
        SurfaceId::ROOT,
        2,
    ))));
    let mut backend = SkiaBackend::new();
    let _ = render_node_interior(
        app.surface_mut(),
        &mut backend,
        FrameId(1),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        ColorRgba::rgb(11, 16, 27),
        "notifications-showcase-root",
        0,
    )
    .expect("initial render");
    press_test_id(app.surface_mut(), "preset-normal").expect("press preset-normal");
    let _ = render_node_interior(
        app.surface_mut(),
        &mut backend,
        FrameId(2),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        ColorRgba::rgb(11, 16, 27),
        "notifications-showcase-root",
        0,
    )
    .expect("post-press render");
    let readout_id = app
        .surface()
        .store()
        .get_by_test_id("notifications-active-readout")
        .expect("notifications-active-readout exists");
    assert_eq!(
        collect_text(app.surface().store(), readout_id),
        "Active IDs: notif-normal"
    );

    drop(app);
    drop(bridge);
    assert!(
        lookup().is_null(),
        "dropping NotificationsDesktopBridge must unregister NV_MOD_NOTIFICATIONS_SERVICE_ID"
    );
}
