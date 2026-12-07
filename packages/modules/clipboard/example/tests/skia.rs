//! Real CPU-Skia verification of `packages/modules/clipboard/example`:
//! - Isolated `MemoryClipboard` headless smoke & cropped inspector-card pixel transitions routed
//!   through `ClipboardDesktopBridge` (matching `run_clipboard_desktop` without touching the real
//!   OS clipboard),
//! - `ClipboardDesktopBridge` global Direct-FFI ops registration, live app execution, and
//!   post-drop unregistration verification (`NV_MOD_CLIPBOARD_SERVICE_ID`).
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
use nativeview_clipboard::{
    MemoryClipboard, NvModClipboardHostOps, NV_MOD_CLIPBOARD_SCHEMA_HASH,
    NV_MOD_CLIPBOARD_SERVICE_ID,
};
use nativeview_clipboard_showcase::create_clipboard_surface;
use nativeview_clipboard_showcase::desktop::{
    global_direct_env, run_clipboard_smoke, ClipboardDesktopBridge, WINDOW_HEIGHT, WINDOW_WIDTH,
};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::TextContent;
use nativeview_tables::TestIdExt;

static GLOBAL_CLIPBOARD_LOCK: Mutex<()> = Mutex::new(());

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
fn skia_headless_smoke_renders_and_exercises_clipboard_transitions() {
    let _guard = GLOBAL_CLIPBOARD_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let report = run_clipboard_smoke(None).expect("clipboard Skia headless smoke must pass");
    assert!(report.rendered_non_blank);
    assert!(report.text_write_distinct);
    assert!(report.rich_write_distinct);
    assert!(report.clear_distinct);
}

#[test]
fn skia_cropped_inspector_card_updates_pixels_across_write_rich_and_clear() {
    let _guard = GLOBAL_CLIPBOARD_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let memory = Arc::new(MemoryClipboard::new());
    let _bridge = ClipboardDesktopBridge::try_with_backend(Arc::clone(&memory))
        .expect("register MemoryClipboard bridge");

    let mut app = ReactiveRuntimeApp::new(create_clipboard_surface());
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
fn clipboard_desktop_bridge_registers_exercises_app_and_unregisters_direct_ffi_ops() {
    let _guard = GLOBAL_CLIPBOARD_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());

    let lookup = || {
        get_direct_host_ops(
            core::ptr::null_mut(),
            InterfaceId(NV_MOD_CLIPBOARD_SERVICE_ID.0),
            NV_MOD_CLIPBOARD_SCHEMA_HASH,
            core::mem::size_of::<NvModClipboardHostOps>(),
        )
    };
    assert!(
        lookup().is_null(),
        "global clipboard Direct-FFI slot must start empty before bridge creation"
    );

    let bridge = ClipboardDesktopBridge::try_new().expect("register ClipboardDesktopBridge");
    assert!(
        !lookup().is_null(),
        "ClipboardDesktopBridge must register NV_MOD_CLIPBOARD_SERVICE_ID in global Direct-FFI table"
    );

    // Exercise ClipboardShowcaseApp end-to-end through this registered bridge.
    let mut app = ReactiveRuntimeApp::new(create_clipboard_surface());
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
        "clipboard-showcase-root",
        0,
    )
    .expect("initial render");
    press_test_id(app.surface_mut(), "preset-hello").expect("press preset-hello");
    let _ = render_node_interior(
        app.surface_mut(),
        &mut backend,
        FrameId(2),
        WINDOW_WIDTH,
        WINDOW_HEIGHT,
        ColorRgba::rgb(11, 16, 27),
        "clipboard-showcase-root",
        0,
    )
    .expect("post-press render");
    let readout_id = app
        .surface()
        .store()
        .get_by_test_id("clipboard-plain-readout")
        .expect("clipboard-plain-readout exists");
    assert_eq!(
        collect_text(app.surface().store(), readout_id),
        "Plain: Hello, Native View! 🚀"
    );

    drop(app);
    drop(bridge);
    assert!(
        lookup().is_null(),
        "dropping ClipboardDesktopBridge must unregister NV_MOD_CLIPBOARD_SERVICE_ID from global Direct-FFI table"
    );
}
