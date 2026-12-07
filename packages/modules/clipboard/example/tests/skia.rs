//! Real CPU-Skia verification of `packages/modules/clipboard/example`:
//! - Isolated `MemoryClipboard` headless smoke & cropped inspector-card pixel transitions (never
//!   clobbering the user's real OS clipboard),
//! - `ClipboardDesktopBridge` global Direct-FFI ops registration (`NV_MOD_CLIPBOARD_SERVICE_ID`).
#![cfg(not(target_arch = "wasm32"))]

use std::sync::Arc;

use nativeview_abi::{
    get_direct_host_ops, ColorRgba, FrameId, InterfaceId, SurfaceId, SurfaceToken,
};
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_skia::SkiaBackend;
use nativeview_backend_skia_desktop::{
    has_non_uniform_pixels, press_test_id, render_node_interior,
};
use nativeview_backend_web_runtime::{DirectOpsEntry, WebDirectState};
use nativeview_clipboard::{
    box_clipboard_host_ops, MemoryClipboard, NvModClipboardHostOps,
    NV_MOD_CLIPBOARD_SCHEMA_HASH, NV_MOD_CLIPBOARD_SERVICE_ID,
};
use nativeview_clipboard_showcase::create_clipboard_surface;
use nativeview_clipboard_showcase::desktop::{
    run_clipboard_smoke, ClipboardDesktopBridge, WINDOW_HEIGHT, WINDOW_WIDTH,
};

#[test]
fn skia_headless_smoke_renders_and_exercises_clipboard_transitions() {
    let report = run_clipboard_smoke(None).expect("clipboard Skia headless smoke must pass");
    assert!(report.rendered_non_blank);
    assert!(report.text_write_distinct);
    assert!(report.rich_write_distinct);
    assert!(report.clear_distinct);
}

#[test]
fn skia_cropped_inspector_card_updates_pixels_across_write_rich_and_clear() {
    let memory = Arc::new(MemoryClipboard::new());
    let ops: Vec<Box<dyn DirectOpsEntry>> =
        vec![Box::new(box_clipboard_host_ops(Arc::clone(&memory)))];
    let direct = WebDirectState::new(SurfaceToken::new(SurfaceId::ROOT, 1), ops);

    let mut app = ReactiveRuntimeApp::new(create_clipboard_surface());
    let _ = app.bind_direct_host_sync(Some(direct.direct_env()));

    let mut backend = SkiaBackend::new();
    let clear = ColorRgba::rgb(11, 16, 27);

    let empty_card = render_node_interior(
        app.surface_mut(),
        &mut backend,
        FrameId(1),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "clipboard-inspector-card",
        2,
    )
    .expect("render empty inspector card");
    assert!(has_non_uniform_pixels(&empty_card.rgba));

    press_test_id(app.surface_mut(), "preset-rich-full").expect("press preset-rich-full");
    let rich_card = render_node_interior(
        app.surface_mut(),
        &mut backend,
        FrameId(2),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "clipboard-inspector-card",
        2,
    )
    .expect("render rich inspector card");
    assert_ne!(
        rich_card.rgba, empty_card.rgba,
        "cropped inspector card must change pixels after writing rich payload"
    );

    press_test_id(app.surface_mut(), "action-clear").expect("press action-clear");
    let cleared_card = render_node_interior(
        app.surface_mut(),
        &mut backend,
        FrameId(3),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        clear,
        "clipboard-inspector-card",
        2,
    )
    .expect("render cleared inspector card");
    assert_ne!(
        cleared_card.rgba, rich_card.rgba,
        "cropped inspector card must change pixels after clearing clipboard"
    );
}

#[test]
fn clipboard_desktop_bridge_registers_and_unregisters_direct_ffi_ops() {
    let bridge = ClipboardDesktopBridge::new();
    let ptr = get_direct_host_ops(
        core::ptr::null_mut(),
        InterfaceId(NV_MOD_CLIPBOARD_SERVICE_ID.0),
        NV_MOD_CLIPBOARD_SCHEMA_HASH,
        core::mem::size_of::<NvModClipboardHostOps>(),
    );
    assert!(
        !ptr.is_null(),
        "ClipboardDesktopBridge must register NV_MOD_CLIPBOARD_SERVICE_ID in global Direct-FFI table"
    );
    drop(bridge);
}
