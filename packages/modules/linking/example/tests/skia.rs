//! Real CPU-Skia verification of `packages/modules/linking/example` (`LinkingDesktopBridge` +
//! pure-spec `MemoryLinking` global Direct-FFI ops registration and non-blank interactive rendering).
#![cfg(not(target_arch = "wasm32"))]

use nativeview_abi::{get_direct_host_ops, InterfaceId};
use nativeview_linking::{
    LinkingBackend as _, NvModLinkingHostOps, NV_MOD_LINKING_SCHEMA_HASH,
    NV_MOD_LINKING_SERVICE_ID,
};
use nativeview_linking_showcase::desktop::{run_linking_smoke, LinkingDesktopBridge};
use nativeview_linking_showcase::state::DEMO_INBOX_URL;

static GLOBAL_OPS_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn skia_headless_smoke_renders_opens_blocks_and_drains() {
    let _guard = GLOBAL_OPS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let report = run_linking_smoke(None).expect("linking Skia headless smoke must pass");
    assert!(report.rendered_non_blank);
    assert!(report.opened_https_url);
    assert!(report.blocked_js_url);
    assert!(report.drained_pending_url);
    assert!(report.state_pixels_distinct);
}

#[test]
fn linking_desktop_bridge_registers_direct_ffi_ops_and_seeds_inbox() {
    let _guard = GLOBAL_OPS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let bridge = LinkingDesktopBridge::new();
    let ptr = get_direct_host_ops(
        core::ptr::null_mut(),
        InterfaceId(NV_MOD_LINKING_SERVICE_ID.0),
        NV_MOD_LINKING_SCHEMA_HASH,
        core::mem::size_of::<NvModLinkingHostOps>(),
    );
    assert!(
        !ptr.is_null(),
        "LinkingDesktopBridge must register NV_MOD_LINKING_SERVICE_ID in global Direct-FFI table"
    );
    let mem = bridge.memory().expect("default bridge uses MemoryLinking");
    assert_eq!(
        mem.take_pending_url().expect("take pending").as_deref(),
        Some(DEMO_INBOX_URL)
    );
    drop(bridge);
    let after_drop = get_direct_host_ops(
        core::ptr::null_mut(),
        InterfaceId(NV_MOD_LINKING_SERVICE_ID.0),
        NV_MOD_LINKING_SCHEMA_HASH,
        core::mem::size_of::<NvModLinkingHostOps>(),
    );
    assert!(
        after_drop.is_null(),
        "dropping LinkingDesktopBridge must unregister global Direct-FFI ops"
    );
}
