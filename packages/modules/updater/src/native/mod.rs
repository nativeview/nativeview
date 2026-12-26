//! Desktop native self-update engine (`applier`, `bridge`, `delta`, `origin`, `stager`, `swap`, `verify`).

pub mod applier;
pub mod bridge;
#[cfg(feature = "native")]
pub mod delta;
pub mod origin;
pub mod stager;
pub mod swap;
pub mod verify;

pub use applier::{DesktopSwapApplier, default_swap_target_kind};
pub use bridge::{
    BridgeRegistrationGuard, NvUpdatePlatformBridge, PlatformBridgeApplier, PlatformBridgeHandler,
    has_platform_bridge, nv_updater_check_store_update, nv_updater_detect_install_origin,
    nv_updater_present_store_sheet, nv_updater_register_platform_bridge,
    nv_updater_register_platform_bridge_with_destructor, nv_updater_report_platform_progress,
    nv_updater_unregister_platform_bridge, nv_updater_unregister_platform_bridge_gen,
    nv_updater_verify_os_signature, platform_bridge_check_store_update,
    platform_bridge_present_store_sheet, platform_bridge_verify_os_signature,
    register_owned_platform_bridge, register_platform_bridge,
    register_platform_bridge_with_destructor, unregister_platform_bridge,
    unregister_platform_bridge_gen,
};
#[cfg(feature = "native")]
pub use delta::{
    DeltaHeader, MAX_DELTA_BASE_BYTES, MAX_DELTA_TARGET_BYTES, NVDELTA_MAGIC, NVDELTA_VERSION,
    apply_delta, apply_delta_files, apply_delta_with_fallback, create_delta, generate_delta,
    parse_delta_header, validate_delta_sizes,
};
pub use origin::{
    HostOsKind, OriginProbe, SystemOriginProbe, detect_current_origin, detect_install_origin,
    is_windows_apps_path,
};
pub use stager::DefaultPayloadStager;
pub use swap::{
    DesktopSwapper, MacOsPinnedVerifier, NoopSwapVerifier, OsSwapVerifier, PendingSwapRecord,
    SwapPhase, SwapPlan, SwapReconcileResult, SwapTargetKind, SwapVerifier, UpdatePlatformBridge,
    extract_required_designated_requirement, parse_codesign_designated_requirement,
    parse_codesign_team_id, verify_macos_bundle_pinned,
};
