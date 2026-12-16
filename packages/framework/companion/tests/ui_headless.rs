//! Headless `SurfaceRuntime` render + interactive dispatch tests for `CompanionLauncherApp`,
//! `DevSheetApp`, QR scanner panel (`CameraPreviewTable`), and `ErrorRecoveryView`.

mod common;

use std::sync::{Arc, Mutex};

use nativeview_abi::table::NvTableView;
use nativeview_abi::{EventBatchBuf, NodeId, NvSceneView, SurfaceId, TimestampUs};
use nativeview_button::{Button as NativeButtonTable, ButtonMeasureHook};
use nativeview_camera::{
    box_camera_host_ops, BarcodeDetected, BarcodeFormat, CameraPreviewTable, MemoryCameraBackend,
};
use nativeview_clipboard::{box_clipboard_host_ops, MemoryClipboard};
use nativeview_companion::{
    create_error_recovery_app, CompanionController, CompanionMode, RecoveryErrorInfo,
    FEATURED_SHOWCASE,
};
use nativeview_engine::Viewport;
use nativeview_guest_wasm::{Capability, OriginId, PermissionDecision, TrustTier};
use nativeview_store::NvTable;
use nativeview_tables::tables::{DebugId, TextContent};
use nv_runtime::{nv_runtime_direct_event_sink, SurfaceRuntime};

use common::build_test_guest_wasm;

static CLIPBOARD_TEST: Mutex<()> = Mutex::new(());

fn find_table_view(view: &NvSceneView, slot_index: u32) -> Option<&NvTableView> {
    if view.tables.is_null() || view.table_count == 0 {
        return None;
    }
    // SAFETY: `view` is borrowed under an active `SceneReadGuard`.
    let tables = unsafe { std::slice::from_raw_parts(view.tables, view.table_count as usize) };
    tables.iter().find(|t| t.slot == slot_index)
}

fn read_str_from_row<'a>(view: &'a NvSceneView, row_words: &[u32], word_idx: usize) -> Option<&'a str> {
    let off = *row_words.get(word_idx)? as usize;
    let len = *row_words.get(word_idx + 1)? as usize;
    if len == 0 || view.text_slab.is_null() {
        return None;
    }
    // SAFETY: `text_slab` has `text_slab_len` valid UTF-8 bytes under `SceneReadGuard`.
    let slab = unsafe { std::slice::from_raw_parts(view.text_slab, view.text_slab_len as usize) };
    let bytes = slab.get(off..off.checked_add(len)?)?;
    core::str::from_utf8(bytes).ok()
}

fn collect_texts(rt: &SurfaceRuntime) -> Vec<String> {
    let guard = rt.acquire_scene().expect("acquire scene");
    let view = guard.view();
    let slot = TextContent::slot();
    let Some(tv) = find_table_view(view, slot.0 as u32) else {
        return Vec::new();
    };
    if tv.row_count == 0 || tv.rows.is_null() {
        return Vec::new();
    }
    let words_per_row = tv.words as usize;
    let total = (tv.row_count as usize) * words_per_row;
    // SAFETY: `tv.rows` spans `row_count * words` u32 words under `SceneReadGuard`.
    let all_words = unsafe { std::slice::from_raw_parts(tv.rows, total) };
    let str_word = TextContent::TEXT.word() as usize;
    let mut out = Vec::new();
    for row in 0..tv.row_count as usize {
        let rw = &all_words[row * words_per_row..(row + 1) * words_per_row];
        if let Some(s) = read_str_from_row(view, rw, str_word)
            && !s.is_empty()
        {
            out.push(s.to_owned());
        }
    }
    out
}

fn find_node_by_test_id(rt: &SurfaceRuntime, target: &str) -> Option<(NodeId, f32, f32)> {
    let guard = rt.acquire_scene().expect("acquire scene");
    let view = guard.view();
    let slot = DebugId::slot();
    let tv = find_table_view(view, slot.0 as u32)?;
    if tv.row_count == 0 || tv.rows.is_null() {
        return None;
    }
    let words_per_row = tv.words as usize;
    let total = (tv.row_count as usize) * words_per_row;
    // SAFETY: `tv.rows` spans `row_count * words` words under `SceneReadGuard`.
    let all_words = unsafe { std::slice::from_raw_parts(tv.rows, total) };
    let rects = if view.rects.is_null() {
        &[]
    } else {
        // SAFETY: `view.rects` has `node_capacity` elements under `SceneReadGuard`.
        unsafe { std::slice::from_raw_parts(view.rects, view.node_capacity as usize) }
    };
    let rows_hdr = if view.rows.is_null() {
        &[]
    } else {
        // SAFETY: `view.rows` has `node_capacity` elements under `SceneReadGuard`.
        unsafe { std::slice::from_raw_parts(view.rows, view.node_capacity as usize) }
    };
    let owners = if tv.owners.is_null() {
        None
    } else {
        // SAFETY: `tv.owners` has `row_count` entries for sparse tables.
        Some(unsafe { std::slice::from_raw_parts(tv.owners, tv.row_count as usize) })
    };
    let str_word = DebugId::TEST_ID.word() as usize;
    for row in 0..tv.row_count as usize {
        let rw = &all_words[row * words_per_row..(row + 1) * words_per_row];
        if read_str_from_row(view, rw, str_word) == Some(target) {
            let nid = if let Some(own) = owners {
                own[row]
            } else {
                let generation = rows_hdr.get(row)?.generation;
                NodeId::try_new(row as u32, generation)?
            };
            let idx = nid.index() as usize;
            let r = rects.get(idx)?;
            return Some((nid, r.x + r.width * 0.5, r.y + r.height * 0.5));
        }
    }
    None
}

fn has_camera_preview_node(rt: &SurfaceRuntime) -> bool {
    let guard = rt.acquire_scene().expect("acquire scene");
    let view = guard.view();
    let slot = CameraPreviewTable::slot();
    find_table_view(view, slot.0 as u32).is_some_and(|tv| tv.row_count > 0)
}

fn click_test_id(rt: &mut SurfaceRuntime, surface_id: SurfaceId, target: &str) {
    let found = find_node_by_test_id(rt, target);
    assert!(found.is_some(), "test_id `{target}` not found in published scene");
    let (nid, x, y) = found.expect("checked Some above");
    let mut batch = EventBatchBuf::with_capacity(1, 0);
    batch.push_press(surface_id, nid, TimestampUs(1000), x, y);
    let _ = rt
        .dispatch_events(batch.as_validated())
        .expect("dispatch press");
    let _ = rt.tick_ex(1.0 / 60.0, 32).expect("tick after press");
}

#[test]
fn launcher_renders_showcase_and_toggles_qr_scanner_camera_preview() {
    let controller = CompanionController::in_memory();
    let vp = Viewport {
        width: 520.0,
        height: 1200.0,
        scale_factor: 1.0,
    };
    let sid = SurfaceId::new(1, 0);
    let mut primary = SurfaceRuntime::new(sid, vp);
    controller
        .attach_primary(primary.weak_ref())
        .expect("attach primary");
    let _ = primary.tick_ex(1.0 / 60.0, 16).expect("initial tick");

    let texts = collect_texts(&primary);
    assert!(
        texts.iter().any(|t| t.contains("Native View Companion")),
        "missing Launcher title in {texts:?}"
    );
    for item in FEATURED_SHOWCASE {
        assert!(
            texts.iter().any(|t| t == item.title),
            "missing featured showcase `{}` in {texts:?}",
            item.title
        );
    }
    assert!(!has_camera_preview_node(&primary));

    // Toggle QR Scanner panel open -> mounts CameraPreviewTable node.
    click_test_id(&mut primary, sid, "companion-qr-toggle-btn");
    assert!(
        find_node_by_test_id(&primary, "companion-qr-panel").is_some(),
        "expected QR scanner panel to mount after clicking Scan QR"
    );
    assert!(
        has_camera_preview_node(&primary),
        "expected CameraPreviewTable node inside QR scanner panel"
    );

    // Toggle QR Scanner panel closed.
    click_test_id(&mut primary, sid, "companion-qr-close-btn");
    assert!(
        find_node_by_test_id(&primary, "companion-qr-panel").is_none(),
        "expected QR scanner panel to unmount after Dismiss"
    );
}

#[test]
fn dev_sheet_renders_guest_telemetry_copies_deep_link_and_exits_to_home() {
    let _clipboard_lock = CLIPBOARD_TEST.lock().unwrap();
    let clipboard = Arc::new(MemoryClipboard::new());
    let ops = box_clipboard_host_ops(Arc::clone(&clipboard));
    assert_eq!(ops.register_global(), nativeview_abi::NvModStatus::Ok);
    let controller = CompanionController::in_memory();
    let vp = Viewport {
        width: 480.0,
        height: 900.0,
        scale_factor: 1.0,
    };
    let p_sid = SurfaceId::new(1, 0);
    let d_sid = SurfaceId::new(2, 0);
    let mut primary = SurfaceRuntime::new(p_sid, vp);
    let mut dev_sheet = SurfaceRuntime::new(d_sid, vp);

    controller
        .attach_primary(primary.weak_ref())
        .expect("attach primary");
    controller
        .attach_dev_sheet(Some(dev_sheet.weak_ref()))
        .expect("attach dev sheet");

    let wasm = build_test_guest_wasm("dev sheet visible log", false);
    controller
        .open_wasm_bytes(
            "https://nativeview.org/examples/studio",
            "Studio Workspace",
            TrustTier::VerifiedOfficial,
            &wasm,
        )
        .expect("load guest");

    let _ = primary.tick_ex(1.0 / 60.0, 16).expect("primary tick");
    let _ = dev_sheet.tick_ex(1.0 / 60.0, 16).expect("dev sheet tick");

    let texts = collect_texts(&dev_sheet);
    assert!(
        texts.iter().any(|t| t == "Studio Workspace"),
        "expected guest app name in DevSheet: {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t == "Verified Official"),
        "expected Verified Official trust badge in DevSheet: {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t.contains("dev sheet visible log")),
        "expected nv_host_log message in DevSheet: {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t.contains("Guest RAM:")),
        "expected RAM telemetry in DevSheet: {texts:?}"
    );

    // Click Copy Deep Link in DevSheet.
    click_test_id(&mut dev_sheet, d_sid, "devsheet-copy-link-btn");
    assert_eq!(
        clipboard.text().as_deref(),
        Some("nv://open?url=https%3A%2F%2Fnativeview.org%2Fexamples%2Fstudio")
    );

    // Click Exit to Companion Home -> enqueues GoHome -> poll_commands switches primary back.
    click_test_id(&mut dev_sheet, d_sid, "devsheet-exit-home-btn");
    let processed = controller.poll_commands().expect("poll commands");
    assert_eq!(processed, 1);
    assert!(!controller.is_guest_active());
    assert!(matches!(controller.mode(), CompanionMode::Launcher));
    drop(dev_sheet);
    ops.unregister_global();
}

#[test]
fn recovery_copies_exact_diagnostic_and_url_and_keeps_navigation_available() {
    let _clipboard_lock = CLIPBOARD_TEST.lock().unwrap();
    let controller = CompanionController::in_memory();
    let sid = SurfaceId::new(3, 0);
    let mut surface = SurfaceRuntime::new(
        sid,
        Viewport {
            width: 240.0,
            height: 240.0,
            scale_factor: 1.0,
        },
    );
    surface
        .register_measure_hook(NativeButtonTable::slot(), Arc::new(ButtonMeasureHook))
        .unwrap();
    controller.attach_primary(surface.weak_ref()).unwrap();

    let url = "https://example.com/wasm?first=one%20two&second=%E2%9C%93";
    assert!(
        controller
            .open_wasm_bytes(
                url,
                "Broken app",
                TrustTier::ThirdPartyHttps,
                b"invalid wasm"
            )
            .is_err()
    );
    let CompanionMode::ErrorRecovery(error) = controller.mode() else {
        panic!("invalid guest must open recovery");
    };
    assert_eq!(error.target_url.as_deref(), Some(url));
    surface.tick_ex(1.0 / 60.0, 32).unwrap();
    let texts = collect_texts(&surface);
    assert!(texts.contains(&error.title));
    assert!(texts.contains(&error.detail));
    assert!(!texts.iter().any(|text| text == "Host Recovery"));
    {
        let scene = surface.acquire_scene().expect("recovery scene");
        let buttons = find_table_view(scene.view(), NativeButtonTable::slot().0 as u32)
            .expect("recovery must mount platform button primitives");
        assert_eq!(buttons.row_count, 3);
    }
    for id in [
        "companion-error-copy-btn",
        "companion-error-reload-btn",
        "companion-error-home-btn",
    ] {
        let (_, x, y) = find_node_by_test_id(&surface, id).expect(id);
        assert!(
            x > 0.0 && x < 240.0 && y > 0.0 && y < 240.0,
            "{id} at {x},{y}"
        );
    }

    click_test_id(&mut surface, sid, "companion-error-copy-btn");
    assert!(
        collect_texts(&surface)
            .iter()
            .any(|text| text == "Couldn’t copy error to clipboard.")
    );

    let clipboard = Arc::new(MemoryClipboard::new());
    let ops = box_clipboard_host_ops(Arc::clone(&clipboard));
    assert_eq!(ops.register_global(), nativeview_abi::NvModStatus::Ok);
    click_test_id(&mut surface, sid, "companion-error-copy-btn");
    assert_eq!(
        clipboard.text().unwrap(),
        format!("{}\n\n{}\n\nURL: {url}", error.title, error.detail)
    );
    assert!(
        collect_texts(&surface)
            .iter()
            .any(|text| text == "Error copied to clipboard.")
    );

    click_test_id(&mut surface, sid, "companion-error-reload-btn");
    assert!(
        controller.poll_commands().is_err(),
        "retry must reattempt the invalid bundle"
    );
    assert!(matches!(controller.mode(), CompanionMode::ErrorRecovery(_)));
    surface.tick_ex(1.0 / 60.0, 32).unwrap();
    assert!(
        !collect_texts(&surface)
            .iter()
            .any(|text| text.contains("copied to clipboard"))
    );

    click_test_id(&mut surface, sid, "companion-error-home-btn");
    assert_eq!(controller.poll_commands().unwrap(), 1);
    assert!(matches!(controller.mode(), CompanionMode::Launcher));
    drop(surface);
    ops.unregister_global();
}

#[test]
fn recovery_without_retry_or_url_copies_multiline_diagnostic_verbatim() {
    let _clipboard_lock = CLIPBOARD_TEST.lock().unwrap();
    let clipboard = Arc::new(MemoryClipboard::new());
    let ops = box_clipboard_host_ops(Arc::clone(&clipboard));
    assert_eq!(ops.register_global(), nativeview_abi::NvModStatus::Ok);

    let controller = CompanionController::in_memory();
    let sid = SurfaceId::new(4, 0);
    let mut surface = SurfaceRuntime::new(
        sid,
        Viewport {
            width: 320.0,
            height: 220.0,
            scale_factor: 1.0,
        },
    );
    surface
        .register_measure_hook(NativeButtonTable::slot(), Arc::new(ButtonMeasureHook))
        .unwrap();
    let detail = format!("Unexpected response ☃\n  at {}\n", "x".repeat(4096));
    let app = create_error_recovery_app(
        sid,
        controller,
        RecoveryErrorInfo {
            title: "Unable to Start App".to_owned(),
            detail: detail.clone(),
            target_url: None,
            origin_id: None,
            can_reload: false,
            trap: None,
        },
    );
    surface.attach_app(Box::new(app)).unwrap();
    surface.tick_ex(1.0 / 60.0, 32).unwrap();
    assert!(find_node_by_test_id(&surface, "companion-error-reload-btn").is_none());
    assert!(find_node_by_test_id(&surface, "companion-error-url").is_none());
    click_test_id(&mut surface, sid, "companion-error-copy-btn");
    assert_eq!(
        clipboard.text().unwrap(),
        format!("Unable to Start App\n\n{detail}")
    );
    drop(surface);
    ops.unregister_global();
}

#[test]
fn permissions_inspector_switch_toggles_on_and_back_off() {
    let controller = CompanionController::in_memory();
    let vp = Viewport {
        width: 520.0,
        height: 1600.0,
        scale_factor: 1.0,
    };
    let sid = SurfaceId::new(1, 0);
    let mut primary = SurfaceRuntime::new(sid, vp);
    controller
        .attach_primary(primary.weak_ref())
        .expect("attach primary");

    // Visit one origin and return home so it appears in PermissionsInspector.
    let wasm = build_test_guest_wasm("perm toggle test", false);
    controller
        .open_wasm_bytes(
            "https://toggle.example/app",
            "Toggle App",
            TrustTier::ThirdPartyHttps,
            &wasm,
        )
        .expect("open guest");
    controller.go_home().expect("go home");
    let _ = primary.tick_ex(1.0 / 60.0, 16).expect("initial launcher tick");

    let origin = OriginId::from_canonical_origin("https://toggle.example");
    let switch_tid = format!("companion-perm-{}-camera", origin.as_hex());
    assert_eq!(
        controller
            .permission_store()
            .decision(&origin, Capability::Camera),
        PermissionDecision::Prompt
    );

    // First click flips Prompt -> Granted.
    click_test_id(&mut primary, sid, &switch_tid);
    assert_eq!(
        controller
            .permission_store()
            .decision(&origin, Capability::Camera),
        PermissionDecision::Granted
    );

    // Second click must flip Granted -> Denied (reactive `Switch(checked: move || ...)`).
    click_test_id(&mut primary, sid, &switch_tid);
    assert_eq!(
        controller
            .permission_store()
            .decision(&origin, Capability::Camera),
        PermissionDecision::Denied
    );
}

#[test]
fn qr_scanner_closes_session_on_unmount_and_enforces_oneshot_barcode() {
    let backend = Arc::new(MemoryCameraBackend::new());
    backend.set_event_sink(Some(nv_runtime_direct_event_sink()));
    let ops = box_camera_host_ops(Arc::clone(&backend));
    ops.register_global();

    let controller = CompanionController::in_memory();
    let vp = Viewport {
        width: 520.0,
        height: 1200.0,
        scale_factor: 1.0,
    };
    let sid = SurfaceId::new(99, 0);
    let mut primary = SurfaceRuntime::new(sid, vp);
    controller
        .attach_primary(primary.weak_ref())
        .expect("attach primary");
    let _ = primary.tick_ex(1.0 / 60.0, 16).expect("initial tick");

    // Open QR panel -> opens camera session.
    click_test_id(&mut primary, sid, "companion-qr-toggle-btn");
    let _ = primary.tick_ex(1.0 / 60.0, 32).expect("post-open tick");
    let live_sid = (1..=64u32)
        .find(|&id| {
            backend
                .session(id)
                .is_some_and(|s| s.owner_surface.surface_id == sid)
        })
        .expect("expected live camera session for QR surface");

    // Emit TWO valid QR barcodes back-to-back before polling commands -> one-shot guard must
    // accept only the first and close the scanner panel (releasing the camera session).
    let barcode = BarcodeDetected {
        session_id: live_sid,
        format: BarcodeFormat::Qr,
        value: "nv://home".to_owned(),
        x: 0.1,
        y: 0.1,
        width: 0.5,
        height: 0.5,
    };
    backend.emit_barcode_detected(barcode.clone()).expect("emit 1");
    backend.emit_barcode_detected(barcode).expect("emit 2");

    let _ = primary.tick_ex(1.0 / 60.0, 48).expect("deliver barcodes");
    let _ = primary.tick_ex(1.0 / 60.0, 64).expect("unmount qr panel");
    assert!(
        backend.session(live_sid).is_none(),
        "camera session must be closed when QR panel unmounts"
    );
    let processed = controller.poll_commands().expect("poll queued commands");
    assert_eq!(
        processed, 1,
        "one-shot barcode guard must enqueue at most one OpenUri command"
    );

    backend.set_event_sink(None);
    ops.unregister_global();
}
