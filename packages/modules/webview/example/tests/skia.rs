//! Real CPU-Skia verification of `packages/modules/webview/example`:
//! - Non-blank paint, cropped inspector-card pixel diff, session lifecycle, blocked URL rejection,
//!   and async `evaluate_script` via `run_webview_smoke`.
//! - Serialized global Direct-FFI ops registration (`try_new`) and post-drop null unregistration.
#![cfg(not(target_arch = "wasm32"))]

use std::sync::Mutex;

use nativeview_abi::{get_direct_host_ops, InterfaceId};
use nativeview_webview::{
    NvModWebViewHostOps, NV_MOD_WEB_VIEW_SCHEMA_HASH, NV_MOD_WEB_VIEW_SERVICE_ID,
};
use nativeview_webview_showcase::desktop::{run_webview_smoke, WebViewDesktopBridge};

static WEBVIEW_BRIDGE_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn skia_headless_smoke_renders_and_diffs_inspector_card() {
    let _guard = WEBVIEW_BRIDGE_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let report = run_webview_smoke(None).expect("webview Skia headless smoke must pass");
    assert!(report.rendered_non_blank);
    assert!(report.inspector_pixels_distinct);
    assert!(report.session_lifecycle_ok);
    assert!(report.blocked_urls_rejected);
    assert!(report.eval_script_ok);
    assert!(report.push_events_delivered);
}

#[test]
fn webview_desktop_bridge_registers_and_unregisters_direct_ffi_ops() {
    let _guard = WEBVIEW_BRIDGE_LOCK
        .lock()
        .unwrap_or_else(|e| e.into_inner());

    let before = get_direct_host_ops(
        core::ptr::null_mut(),
        InterfaceId(NV_MOD_WEB_VIEW_SERVICE_ID.0),
        NV_MOD_WEB_VIEW_SCHEMA_HASH,
        core::mem::size_of::<NvModWebViewHostOps>(),
    );
    assert!(
        before.is_null(),
        "global Direct-FFI table must start unregistered before WebViewDesktopBridge::try_new"
    );

    let bridge = WebViewDesktopBridge::try_new()
        .expect("WebViewDesktopBridge::try_new must register global Direct-FFI ops");
    let during = get_direct_host_ops(
        core::ptr::null_mut(),
        InterfaceId(NV_MOD_WEB_VIEW_SERVICE_ID.0),
        NV_MOD_WEB_VIEW_SCHEMA_HASH,
        core::mem::size_of::<NvModWebViewHostOps>(),
    );
    assert!(
        !during.is_null(),
        "WebViewDesktopBridge must register NV_MOD_WEB_VIEW_SERVICE_ID in global Direct-FFI table"
    );

    drop(bridge);
    let after = get_direct_host_ops(
        core::ptr::null_mut(),
        InterfaceId(NV_MOD_WEB_VIEW_SERVICE_ID.0),
        NV_MOD_WEB_VIEW_SCHEMA_HASH,
        core::mem::size_of::<NvModWebViewHostOps>(),
    );
    assert!(
        after.is_null(),
        "dropping WebViewDesktopBridge must unregister NV_MOD_WEB_VIEW_SERVICE_ID cleanly"
    );
}
