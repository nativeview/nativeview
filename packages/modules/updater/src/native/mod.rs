//! Desktop native self-update engine (`bridge`, `origin`, `delta`, `swap`, `verify`).

pub mod bridge;
#[cfg(feature = "native")]
pub mod delta;
pub mod origin;
pub mod swap;
pub mod verify;

pub use bridge::{
    PlatformBridgeApplier, has_platform_bridge, nv_updater_check_store_update,
    nv_updater_detect_install_origin, nv_updater_present_store_sheet,
    nv_updater_register_platform_bridge, nv_updater_report_platform_progress,
    nv_updater_unregister_platform_bridge, nv_updater_verify_os_signature,
    platform_bridge_check_store_update, platform_bridge_present_store_sheet,
    platform_bridge_verify_os_signature, register_platform_bridge, unregister_platform_bridge,
};
#[cfg(feature = "native")]
pub use delta::{
    NVDELTA_MAGIC, NVDELTA_VERSION, DeltaHeader, apply_delta, apply_delta_files,
    apply_delta_with_fallback, generate_delta, parse_delta_header,
};
pub use origin::{
    HostOsKind, OriginProbe, SystemOriginProbe, detect_current_origin, detect_install_origin,
    is_windows_apps_path,
};
pub use swap::{
    DesktopSwapper, MacOsPinnedVerifier, NoopSwapVerifier, OsSwapVerifier, PendingSwapRecord,
    SwapPlan, SwapReconcileResult, SwapTargetKind, SwapVerifier, UpdatePlatformBridge,
    parse_codesign_designated_requirement, parse_codesign_team_id, verify_macos_bundle_pinned,
};
