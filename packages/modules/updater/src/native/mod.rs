//! Desktop native self-update engine (`applier`, `bridge`, `delta`, `identity`, `install_root`, `origin`, `stager`, `swap`, `verify`).

pub mod applier;
pub mod bridge;
#[cfg(feature = "native")]
pub mod delta;
pub mod identity;
pub mod install_root;
pub mod launch;
pub mod materialize;
pub mod origin;
pub mod stager;
pub mod state;
pub mod swap;
#[cfg(feature = "native")]
mod tar_extract;
pub mod verify;
mod zip_extract;

pub use applier::{DesktopSwapApplier, default_swap_target_kind};
pub use bridge::{
    BridgeRegistrationGuard, NV_UPDATER_PLATFORM_COMPLETION_CANCELLED,
    NV_UPDATER_PLATFORM_COMPLETION_FAILED, NV_UPDATER_PLATFORM_COMPLETION_OK,
    NvUpdatePlatformBridge, PlatformBridgeApplier, PlatformBridgeHandler,
    PlatformCompletionListenerFn, PlatformCompletionListenerGuard, PlatformCompletionRecord,
    StoreCacheInvalidateFn, has_platform_bridge, last_platform_completion,
    platform_bridge_check_store_update, platform_bridge_check_store_update_with_force,
    platform_bridge_invalidate_store_cache, platform_bridge_present_store_sheet,
    platform_bridge_verify_os_signature, platform_completion_seq, platform_completion_snapshot,
    register_owned_platform_bridge, register_platform_bridge,
    register_platform_bridge_with_destructor, register_platform_completion_listener,
    report_platform_completion, unregister_platform_bridge, unregister_platform_bridge_gen,
};
#[cfg(feature = "cabi")]
pub use bridge::{
    nv_updater_check_store_update, nv_updater_check_store_update_ex,
    nv_updater_detect_install_origin, nv_updater_invalidate_store_cache,
    nv_updater_present_store_sheet, nv_updater_register_platform_bridge,
    nv_updater_register_platform_bridge_with_destructor,
    nv_updater_register_store_cache_invalidator, nv_updater_report_platform_completion,
    nv_updater_report_platform_progress, nv_updater_unregister_platform_bridge,
    nv_updater_unregister_platform_bridge_gen, nv_updater_verify_os_signature,
};
#[cfg(feature = "native")]
pub use delta::{
    DeltaByteLen, DeltaHeader, MAX_DELTA_BASE_BYTES, MAX_DELTA_TARGET_BYTES, NVDELTA_MAGIC,
    NVDELTA_VERSION, apply_delta, apply_delta_files, apply_delta_with_fallback, create_delta,
    encode_nvdelta, generate_delta, parse_delta_header, validate_delta_sizes,
};
pub use identity::{
    ENV_REPLACED_FROM_PID, ENV_SWAP_GENERATION, ProcessBootIdentity, cached_reconcile_outcome,
    clear_all_reconcile_outcomes, clear_reconcile_outcomes_for_dir,
    compute_running_appimage_sha256, compute_staged_config_sha256, is_process_alive,
    matches_replacement_identity, process_boot_identity,
};
pub use launch::{
    build_launch_command, compute_expected_exe_sha256, compute_expected_identities,
    resolve_macos_bundle_executable, resolve_relaunch_entrypoint_after_swap,
    resolve_target_executable,
};
pub use materialize::{
    MAX_EXTRACTED_FILES, MAX_EXTRACTED_TOTAL_BYTES, MAX_SINGLE_FILE_BYTES, MaterializedPayload,
    detect_archive_magic, has_native_executable_magic, materialize_native_payload,
    validate_raw_executable_file,
};
pub use origin::{
    HostOsKind, OriginProbe, SystemOriginProbe, detect_current_origin, detect_install_origin,
    is_windows_apps_path,
};
pub use stager::DefaultPayloadStager;
pub use state::{
    DEFAULT_NATIVE_MAX_BOOT_ATTEMPTS, INSTALL_ROOT_MARKER_FILENAME, INSTALL_ROOT_SCHEMA_VERSION,
    INSTALL_ROOT_TARGET_LINUX_DIR, INSTALL_ROOT_TARGET_WINDOWS_DIR, INSTALLED_ARCHIVE_FILENAME,
    InstallRootDescriptor, InstallRootTargetKind, NATIVE_BASE_SUBDIR, NATIVE_STATE_FILENAME,
    NativeStateRecord, PENDING_ARCHIVE_FILENAME, SWAP_LOCK_FILENAME, SwapFileLock,
    active_native_swap_generation, bind_active_native_swap_generation,
    clear_active_native_swap_generation, clear_all_active_native_swap_generations,
    encode_native_archive_metadata, extract_native_archive_path, is_shared_or_system_dir,
    is_verified_app_owned_install_root, load_install_root_descriptor, load_native_state,
    next_swap_generation, persist_native_state_atomic, resolve_install_root_entrypoint,
    validate_app_owned_install_root,
};
pub use swap::{
    DesktopSwapper, MacOsPinnedVerifier, NoopSwapVerifier, OsSwapVerifier, PendingSwapRecord,
    SwapPhase, SwapPlan, SwapReconcileResult, SwapTargetKind, SwapVerifier, UpdatePlatformBridge,
    extract_required_designated_requirement, parse_codesign_designated_requirement,
    parse_codesign_team_id, verify_macos_bundle_pinned,
};
pub use verify::{is_shared_library_filename, verify_linux_executable_file, verify_linux_install_dir};
