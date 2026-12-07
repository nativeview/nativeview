//! Headless reactive Direct-FFI verification for `packages/modules/filesystem/example`.

use std::sync::Mutex;

use nativeview_abi::{FrameId, NvModStatus, SurfaceId};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_headless::HeadlessBackend;
use nativeview_backend_skia_desktop::press_test_id;
use nativeview_filesystem_showcase::app::FilesystemShowcaseApp;
use nativeview_filesystem_showcase::desktop::FilesystemDesktopBridge;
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
fn direct_ffi_roundtrips_standard_paths_async_pick_save_and_exact_error_statuses() {
    let _guard = GLOBAL_OPS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let bridge = FilesystemDesktopBridge::try_new().expect("register filesystem ops");
    bridge.backend().set_pick_files_result(Ok(vec![
        "/mem/documents/a.png".to_owned(),
        "/mem/documents/b.png".to_owned(),
    ]));

    let mut pump = DirectHostPump::new();
    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, FilesystemShowcaseApp::new);
    app.bind_direct_host_sync(Some(pump.env()));
    let mut headless = HeadlessBackend::new();
    let mut frame = 1u64;
    let mut flush = |app: &mut ReactiveRuntimeApp, pump: &mut DirectHostPump| {
        pump.drain(app);
        app.surface_mut()
            .commit_to(FrameId(frame), &mut headless)
            .expect("commit frame");
        frame += 1;
    };
    flush(&mut app, &mut pump);

    // 1. Resolve all 6 StandardPathKinds through Direct-FFI.
    for (btn, expected) in [
        ("path-data", "/mem/data"),
        ("path-cache", "/mem/cache"),
        ("path-config", "/mem/config"),
        ("path-temp", "/mem/tmp"),
        ("path-documents", "/mem/documents"),
        ("path-downloads", "/mem/downloads"),
    ] {
        press_test_id(app.surface_mut(), btn).expect("select path kind");
        press_test_id(app.surface_mut(), "action-resolve-path").expect("resolve path");
        flush(&mut app, &mut pump);
        assert!(
            text_of(&app, "filesystem-resolved-path").contains(expected),
            "expected {expected} for {btn}"
        );
    }
    assert!(text_of(&app, "filesystem-save-summary").contains("Lookups: 6"));

    // 2. Async pick_files multi-file selection + save_file Ok(Some(...)).
    press_test_id(app.surface_mut(), "picker-images").expect("select images");
    press_test_id(app.surface_mut(), "action-pick-files").expect("pick files");
    flush(&mut app, &mut pump);
    assert!(text_of(&app, "filesystem-picked-files").contains("/mem/documents/a.png, /mem/documents/b.png"));

    press_test_id(app.surface_mut(), "action-save-file").expect("save file");
    flush(&mut app, &mut pump);
    assert!(text_of(&app, "filesystem-save-summary").contains("/mem/documents/output.bin"));
    assert!(text_of(&app, "filesystem-save-summary").contains("Dialogs: 2"));

    // 3. Exact NvModStatus error preservation (Cancelled on pick_files, PermissionDenied on save_file).
    bridge
        .backend()
        .set_pick_files_result(Err(NvModStatus::Cancelled));
    press_test_id(app.surface_mut(), "action-pick-files").expect("pick cancelled");
    flush(&mut app, &mut pump);
    assert!(text_of(&app, "filesystem-picked-files").contains("(none)"));
    assert!(text_of(&app, "filesystem-save-summary").contains("Error: Cancelled"));

    bridge
        .backend()
        .set_save_file_result(Err(NvModStatus::PermissionDenied));
    press_test_id(app.surface_mut(), "action-save-file").expect("save denied");
    flush(&mut app, &mut pump);
    assert!(text_of(&app, "filesystem-save-summary").contains("Error: PermissionDenied"));

    // 4. Dismissed save dialog (Ok(None)) clears prior error and records clean dismissal.
    bridge.backend().set_save_file_result(Ok(None));
    press_test_id(app.surface_mut(), "action-save-file").expect("save dismissed");
    flush(&mut app, &mut pump);
    assert!(text_of(&app, "filesystem-last-action").contains("dismissed"));
    assert!(text_of(&app, "filesystem-save-summary").contains("Error: none"));

    app.bind_direct_host_sync(None);
}

#[test]
fn unbound_host_surfaces_clear_error_without_mutating_counters() {
    let mut app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, FilesystemShowcaseApp::new);
    let mut headless = HeadlessBackend::new();
    app.surface_mut()
        .commit_to(FrameId(1), &mut headless)
        .expect("initial commit");

    press_test_id(app.surface_mut(), "action-resolve-path").expect("resolve unbound");
    app.surface_mut()
        .commit_to(FrameId(2), &mut headless)
        .expect("commit after unbound resolve");
    assert!(text_of(&app, "filesystem-save-summary").contains("Lookups: 0"));
    assert!(text_of(&app, "filesystem-save-summary").contains("Filesystem host not bound"));
}
