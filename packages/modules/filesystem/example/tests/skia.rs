//! CPU-Skia rendering & global Direct-FFI lifecycle tests for `packages/modules/filesystem/example`.

use std::sync::Mutex;

use nativeview_abi::{get_direct_host_ops, InterfaceId};
use nativeview_filesystem::{
    NvModFilesystemHostOps, NV_MOD_FILESYSTEM_SCHEMA_HASH, NV_MOD_FILESYSTEM_SERVICE_ID,
};
use nativeview_filesystem_showcase::desktop::{run_filesystem_smoke, FilesystemDesktopBridge};

static SKIA_OPS_LOCK: Mutex<()> = Mutex::new(());

fn lookup_global_ops() -> *const std::ffi::c_void {
    get_direct_host_ops(
        std::ptr::null_mut(),
        InterfaceId(NV_MOD_FILESYSTEM_SERVICE_ID.0),
        NV_MOD_FILESYSTEM_SCHEMA_HASH,
        std::mem::size_of::<NvModFilesystemHostOps>(),
    )
}

#[test]
fn desktop_bridge_registers_and_unregisters_global_ops_cleanly() {
    let _guard = SKIA_OPS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    assert!(lookup_global_ops().is_null());

    {
        let bridge = FilesystemDesktopBridge::try_new().expect("register filesystem ops");
        assert!(!lookup_global_ops().is_null());
        drop(bridge);
    }

    assert!(lookup_global_ops().is_null());
}

#[test]
fn skia_headless_smoke_renders_distinct_inspector_transitions() {
    let _guard = SKIA_OPS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let report = run_filesystem_smoke(None).expect("smoke report");
    assert!(report.rendered_non_blank);
    assert!(report.path_pixels_distinct);
    assert!(report.pick_pixels_distinct);
    assert!(report.save_pixels_distinct);
    assert!(lookup_global_ops().is_null());
}
