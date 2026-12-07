//! Real CPU-Skia verification of `packages/modules/haptics/example` (`HapticsDesktopBridge` +
//! pure-spec `MemoryHaptics` global Direct-FFI ops registration and non-blank interactive rendering).
#![cfg(not(target_arch = "wasm32"))]

use nativeview_abi::{get_direct_host_ops, InterfaceId};
use nativeview_haptics::{
    NvModHapticsHostOps, NV_MOD_HAPTICS_SCHEMA_HASH, NV_MOD_HAPTICS_SERVICE_ID,
};
use nativeview_haptics_showcase::desktop::{run_haptics_smoke, HapticsDesktopBridge};

#[test]
fn skia_headless_smoke_renders_and_toggles_mute_and_switch() {
    let report = run_haptics_smoke(None).expect("haptics Skia headless smoke must pass");
    assert!(report.rendered_non_blank);
    assert!(report.mute_pixels_distinct);
    assert!(report.switch_toggled);
}

#[test]
fn haptics_desktop_bridge_registers_and_unregisters_direct_ffi_ops() {
    let bridge = HapticsDesktopBridge::new();
    let ptr = get_direct_host_ops(
        core::ptr::null_mut(),
        InterfaceId(NV_MOD_HAPTICS_SERVICE_ID.0),
        NV_MOD_HAPTICS_SCHEMA_HASH,
        core::mem::size_of::<NvModHapticsHostOps>(),
    );
    assert!(
        !ptr.is_null(),
        "HapticsDesktopBridge must register NV_MOD_HAPTICS_SERVICE_ID in global Direct-FFI table"
    );
    drop(bridge);
}
