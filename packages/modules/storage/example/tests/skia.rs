//! Real CPU-Skia verification of `packages/modules/storage/example` (`NativeStorage` WAL
//! persistence across reopen, cropped inspector card pixel checks across seed -> delete -> clear,
//! and headless smoke).
#![cfg(not(target_arch = "wasm32"))]

use std::sync::Arc;

use nativeview_abi::{ColorRgba, FrameId};
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_skia_desktop::{
    has_non_uniform_pixels, press_test_id, render_node_interior,
};
use nativeview_storage::{MemoryStorage, StorageBackend};
use nativeview_storage_showcase::create_storage_surface_with_backend;
use nativeview_storage_showcase::desktop::{run_storage_smoke, WINDOW_HEIGHT, WINDOW_WIDTH};

#[test]
fn skia_headless_smoke_renders_persists_wal_across_reopen_and_clears() {
    let report = run_storage_smoke(None).expect("storage Skia headless smoke must pass");
    assert!(report.rendered_non_blank);
    assert!(report.write_pixels_distinct);
    assert!(report.persisted_across_reopen);
    assert!(report.clear_pixels_distinct);
}

#[test]
fn skia_cropped_inspector_card_changes_pixels_across_batch_seed_delete_and_clear() {
    let storage: Arc<dyn StorageBackend> = Arc::new(MemoryStorage::new());
    let mut surface = create_storage_surface_with_backend(storage);
    let mut backend = SkiaBackend::new();
    let clear = ColorRgba::rgb(11, 16, 27);

    let empty_card = render_node_interior(
        &mut surface,
        &mut backend,
        FrameId(1),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "storage-inspector-card",
        2,
    )
    .expect("render empty inspector card");
    assert!(has_non_uniform_pixels(&empty_card.rgba));

    press_test_id(&mut surface, "action-batch-seed").expect("press action-batch-seed");
    let seeded_card = render_node_interior(
        &mut surface,
        &mut backend,
        FrameId(2),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "storage-inspector-card",
        2,
    )
    .expect("render seeded inspector card");
    assert_ne!(
        seeded_card.rgba, empty_card.rgba,
        "cropped storage inspector card must change pixels after batch seed"
    );

    press_test_id(&mut surface, "inspect-draft-note").expect("press inspect-draft-note");
    press_test_id(&mut surface, "action-delete-selected").expect("press action-delete-selected");
    let deleted_card = render_node_interior(
        &mut surface,
        &mut backend,
        FrameId(3),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "storage-inspector-card",
        2,
    )
    .expect("render post-delete inspector card");
    assert_ne!(
        deleted_card.rgba, seeded_card.rgba,
        "cropped storage inspector card must change pixels after deleting draft_note"
    );

    press_test_id(&mut surface, "action-clear-all").expect("press action-clear-all");
    let cleared_card = render_node_interior(
        &mut surface,
        &mut backend,
        FrameId(4),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "storage-inspector-card",
        2,
    )
    .expect("render cleared inspector card");
    assert_ne!(
        cleared_card.rgba, deleted_card.rgba,
        "cropped storage inspector card must change pixels after clearing namespace"
    );
}
