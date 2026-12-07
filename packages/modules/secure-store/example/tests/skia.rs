//! CPU-Skia rendering & global Direct-FFI lifecycle tests for `packages/modules/secure-store/example`.

use std::sync::Mutex;

use nativeview_abi::{get_direct_host_ops, InterfaceId};
use nativeview_secure_store::{
    NvModSecureStoreHostOps, NV_MOD_SECURE_STORE_SCHEMA_HASH, NV_MOD_SECURE_STORE_SERVICE_ID,
};
use nativeview_secure_store_showcase::desktop::{
    run_secure_store_smoke, SecureStoreDesktopBridge,
};

static SKIA_OPS_LOCK: Mutex<()> = Mutex::new(());

fn lookup_global_ops() -> *const std::ffi::c_void {
    get_direct_host_ops(
        std::ptr::null_mut(),
        InterfaceId(NV_MOD_SECURE_STORE_SERVICE_ID.0),
        NV_MOD_SECURE_STORE_SCHEMA_HASH,
        std::mem::size_of::<NvModSecureStoreHostOps>(),
    )
}

#[test]
fn desktop_bridge_registers_and_unregisters_global_ops_cleanly() {
    let _guard = SKIA_OPS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    assert!(lookup_global_ops().is_null());

    {
        let bridge = SecureStoreDesktopBridge::try_new().expect("register secure-store ops");
        assert!(!lookup_global_ops().is_null());
        drop(bridge);
    }

    assert!(lookup_global_ops().is_null());
}

#[test]
fn skia_headless_smoke_renders_distinct_inspector_transitions() {
    let _guard = SKIA_OPS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let report = run_secure_store_smoke(None).expect("smoke report");
    assert!(report.rendered_non_blank);
    assert!(report.set_get_pixels_distinct);
    assert!(report.reveal_pixels_distinct);
    assert!(report.delete_pixels_distinct);
    assert!(lookup_global_ops().is_null());
}
