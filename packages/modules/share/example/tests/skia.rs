//! Real CPU-Skia verification of `packages/modules/share/example`.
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
use nativeview_backend_web_runtime::{DirectOpsEntry, WebDirectState};
use nativeview_engine::RuntimeApp as _;
use nativeview_share::{
    box_share_host_ops, MemoryShare, NvModShareHostOps, NV_MOD_SHARE_SCHEMA_HASH,
    NV_MOD_SHARE_SERVICE_ID,
};
use nativeview_share_showcase::create_share_surface;
use nativeview_share_showcase::desktop::{
    pump_direct_state, run_share_smoke, ShareDesktopBridge, WINDOW_HEIGHT, WINDOW_WIDTH,
};

static GLOBAL_SHARE_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn skia_headless_smoke_renders_and_exercises_share_transitions() {
    let _guard = GLOBAL_SHARE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let report = run_share_smoke(None).expect("share Skia headless smoke must pass");
    assert!(report.rendered_non_blank);
    assert!(report.share_pixels_distinct);
    assert!(report.validation_pixels_distinct);
    assert!(report.dismissed_pixels_distinct);
}

#[test]
fn share_desktop_bridge_registers_and_unregisters_direct_ffi_ops() {
    let _guard = GLOBAL_SHARE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let lookup = || {
        get_direct_host_ops(
            core::ptr::null_mut(),
            InterfaceId(NV_MOD_SHARE_SERVICE_ID.0),
            NV_MOD_SHARE_SCHEMA_HASH,
            core::mem::size_of::<NvModShareHostOps>(),
        )
    };
    assert!(lookup().is_null());

    let bridge =
        ShareDesktopBridge::try_with_backend(Arc::new(MemoryShare::new())).expect("bridge");
    assert!(!lookup().is_null());

    let mem = Arc::new(MemoryShare::new());
    let ops: Vec<Box<dyn DirectOpsEntry>> = vec![Box::new(box_share_host_ops(Arc::clone(&mem)))];
    let direct = WebDirectState::new(SurfaceToken::new(SurfaceId::ROOT, 2), ops);

    let mut app = ReactiveRuntimeApp::new(create_share_surface());
    app.bind_direct_host(Some(direct.direct_env()));
    let mut backend = SkiaBackend::new();
    let card = render_node_interior(
        app.surface_mut(),
        &mut backend,
        FrameId(1),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        ColorRgba::rgb(11, 16, 27),
        "share-inspector-card",
        2,
    )
    .expect("initial inspector card");
    assert!(has_non_uniform_pixels(&card.rgba));

    press_test_id(app.surface_mut(), "action-share").expect("press share");
    pump_direct_state(&mut app, &direct);
    let updated = render_node_interior(
        app.surface_mut(),
        &mut backend,
        FrameId(2),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        ColorRgba::rgb(11, 16, 27),
        "share-inspector-card",
        2,
    )
    .expect("updated inspector card");
    assert_ne!(updated.rgba, card.rgba);

    drop(app);
    drop(bridge);
    assert!(lookup().is_null());
}
