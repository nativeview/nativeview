//! Headless `SurfaceRuntime` render + interactive dispatch tests for `CompanionLauncherApp`,
//! `DevSheetApp`, QR scanner panel (`CameraPreviewTable`), and `ErrorRecoveryView`.

mod common;

use nativeview_abi::table::NvTableView;
use nativeview_abi::{EventBatchBuf, NodeId, NvSceneView, SurfaceId, TimestampUs};
use nativeview_camera::CameraPreviewTable;
use nativeview_companion::{CompanionController, CompanionMode, FEATURED_SHOWCASE};
use nativeview_engine::Viewport;
use nativeview_guest_wasm::TrustTier;
use nativeview_store::NvTable;
use nativeview_tables::tables::{DebugId, TextContent};
use nv_runtime::SurfaceRuntime;

use common::build_test_guest_wasm;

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
        controller.last_copied_link().as_deref(),
        Some("nv://open?url=https%3A%2F%2Fnativeview.org%2Fexamples%2Fstudio")
    );

    // Click Exit to Companion Home -> enqueues GoHome -> poll_commands switches primary back.
    click_test_id(&mut dev_sheet, d_sid, "devsheet-exit-home-btn");
    let processed = controller.poll_commands().expect("poll commands");
    assert_eq!(processed, 1);
    assert!(!controller.is_guest_active());
    assert!(matches!(controller.mode(), CompanionMode::Launcher));
}
