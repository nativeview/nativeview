//! Headless reactive Direct-FFI verification for `packages/modules/secure-store/example`.

use std::sync::Mutex;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_skia_desktop::press_test_id;
use nativeview_secure_store::SecureStoreBackend as _;
use nativeview_secure_store_showcase::app::SecureStoreShowcaseApp;
use nativeview_secure_store_showcase::desktop::SecureStoreDesktopBridge;
use nativeview_tables::tables::TextContent;
use nativeview_tables::TestIdExt;
use nv_runtime::direct::DirectHostPump;

static GLOBAL_OPS_LOCK: Mutex<()> = Mutex::new(());

fn text_of(app: &ReactiveRuntimeApp, test_id: &str) -> String {
    let id = app
        .surface()
        .store()
        .get_by_test_id(test_id)
        .expect("node with test_id must exist");
    app.surface()
        .store()
        .try_row::<TextContent>(id)
        .map(|r| r.text().to_owned())
        .unwrap_or_default()
}

#[test]
fn direct_ffi_roundtrips_utf8_binary_reveal_delete_and_validation_errors() {
    let _guard = GLOBAL_OPS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let bridge = SecureStoreDesktopBridge::try_new().expect("register secure-store ops");

    let pump = DirectHostPump::new();
    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, SecureStoreShowcaseApp::new);
    app.bind_direct_host_sync(Some(pump.env()));
    let mut headless = HeadlessBackend::new();
    let mut frame = 1u64;
    let mut flush = |app: &mut ReactiveRuntimeApp| {
        app.surface_mut()
            .commit_to(FrameId(frame), &mut headless)
            .expect("commit frame");
        frame += 1;
    };
    flush(&mut app);

    // 1. Store UTF-8 token and verify masked read, then reveal.
    press_test_id(app.surface_mut(), "action-set").expect("set");
    press_test_id(app.surface_mut(), "action-get").expect("get");
    flush(&mut app);
    assert_eq!(
        bridge
            .backend()
            .get("auth.nativeview.dev", "session_token")
            .expect("backend get"),
        Some(b"nv_tok_live_9f8a7c".to_vec())
    );
    assert!(text_of(&app, "secure-store-value-readout").contains("masked"));
    assert!(text_of(&app, "secure-store-counters").contains("Writes: 1"));

    press_test_id(app.surface_mut(), "action-toggle-reveal").expect("reveal");
    flush(&mut app);
    assert!(text_of(&app, "secure-store-value-readout").contains("nv_tok_live_9f8a7c"));

    // 2. Store binary 8-byte key under Sync Key preset and verify hex formatting.
    press_test_id(app.surface_mut(), "preset-enc-key").expect("select enc key");
    press_test_id(app.surface_mut(), "payload-binary").expect("select binary payload");
    press_test_id(app.surface_mut(), "action-set").expect("set binary");
    press_test_id(app.surface_mut(), "action-get").expect("get binary");
    flush(&mut app);
    assert!(text_of(&app, "secure-store-value-readout").contains("0xDEADBEEF01020304"));
    assert!(text_of(&app, "secure-store-counters").contains("Writes: 2"));

    // 3. Delete existing entry (deletes_count -> 1), then delete absent entry (no-op).
    press_test_id(app.surface_mut(), "action-delete").expect("delete 1");
    flush(&mut app);
    assert!(text_of(&app, "secure-store-value-readout").contains("(absent)"));
    assert!(text_of(&app, "secure-store-counters").contains("Deletes: 1"));

    press_test_id(app.surface_mut(), "action-delete").expect("delete 2");
    flush(&mut app);
    assert!(text_of(&app, "secure-store-last-action").contains("no-op"));
    assert!(text_of(&app, "secure-store-counters").contains("Deletes: 1"));

    // 4. Empty account exercises SecureStoreRules -> InvalidArg error readout.
    press_test_id(app.surface_mut(), "preset-invalid-empty").expect("select invalid");
    press_test_id(app.surface_mut(), "action-set").expect("set invalid");
    flush(&mut app);
    assert!(text_of(&app, "secure-store-counters").contains("InvalidArg"));
    assert!(text_of(&app, "secure-store-last-action").contains("InvalidArg"));

    app.bind_direct_host_sync(None);
}

#[test]
fn unbound_host_surfaces_clear_error_without_mutating_counters() {
    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, SecureStoreShowcaseApp::new);
    let mut headless = HeadlessBackend::new();
    app.surface_mut()
        .commit_to(FrameId(1), &mut headless)
        .expect("initial commit");

    press_test_id(app.surface_mut(), "action-set").expect("set unbound");
    app.surface_mut()
        .commit_to(FrameId(2), &mut headless)
        .expect("commit after unbound set");
    assert!(text_of(&app, "secure-store-counters").contains("Writes: 0"));
    assert!(text_of(&app, "secure-store-counters").contains("SecureStore host not bound"));
}
