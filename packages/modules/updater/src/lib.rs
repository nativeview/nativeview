//! Standalone Direct-FFI self-update and signed WASM/asset OTA capability module (`impl = "rust"`).
//!
//! Provides:
//! - Single-source Direct-FFI schema ([`spec`]) and [`UPDATER_POLICY`](policy::UPDATER_POLICY).
//! - Embedded production configuration ([`config`]), HTTP/HTTPS transport ([`transport`]), and
//!   shared [`build_production_engine`] factory.
//! - Pluggable Provider / Stager / Applier SPI ([`spi`]) with built-in NativeView signed manifests,
//!   Tauri `latest.json` (raw Ed25519 + Minisign `Ed`/`ED`), and Sparkle 2 `appcast.xml` providers
//!   ([`providers`]).
//! - Signed WASM + static `NVAM0001` asset OTA engine ([`ota`]) with Ed25519 verification,
//!   store-compliance scanning, atomic A/B crash-rollback slots with `BootToken` and `state.lock`,
//!   transactional live hot-swap coordination, and C boot hooks.
//! - Desktop native update engine ([`native`]) with deterministic [`InstallOrigin`] detection,
//!   `.nvdelta` (`NVDELTA1`) zstd binary patching, streaming [`DefaultPayloadStager`], and durable
//!   phase-aware desktop bundle swapping.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

/// Direct-FFI specification (`UpdaterSpec`, enums, records, and events).
#[macro_use]
pub mod spec;

/// Compact zero-dependency RFC 7693 BLAKE2b-512 hasher (used by Minisign `ED` verification).
#[cfg(not(target_arch = "wasm32"))]
pub mod blake2b;
#[cfg(all(feature = "cdylib", nv_runtime_module))]
mod cdylib_exports;
/// Embedded `nv_updater_config.json` parser and OS data dir resolution.
#[cfg(not(target_arch = "wasm32"))]
pub mod config;
/// Shared production engine factory (`build_production_engine`) and install UUID persistence.
#[cfg(not(target_arch = "wasm32"))]
pub mod factory;
/// Ed25519 multi-key verification, SHA-256 helpers, and deterministic `xxh64` rollout bucketing.
pub mod crypto;
/// Direct-FFI [`DirectUpdaterEngine`] and zero-allocation [`ProgressThrottle`].
pub mod direct;
/// Typed [`UpdaterError`] and [`NvModStatus`](nativeview_abi::NvModStatus) mapping.
pub mod error;
/// Desktop native origin detection, `.nvdelta` zstd reconstruction, stager, bridge, and swapper.
#[cfg(not(target_arch = "wasm32"))]
pub mod native;
/// Signed WASM + asset OTA manifests, compliance verifier, atomic A/B slots, hot-swap, and C boot API.
#[cfg(all(feature = "ota", not(target_arch = "wasm32")))]
pub mod ota;
/// Single-source [`UPDATER_POLICY`](policy::UPDATER_POLICY) limits.
pub mod policy;
mod payload_format;
/// Built-in [`UpdateProvider`](spi::UpdateProvider) feed adapters.
#[cfg(not(target_arch = "wasm32"))]
pub mod providers;
/// Runtime-router Direct-FFI wire bridge registration.
#[cfg(not(target_arch = "wasm32"))]
pub mod runtime_service;
/// Zero-dependency SemVer 2.0.0 parser and comparator.
pub mod semver;
/// Pluggable Provider / Stager / Applier SPI and [`UpdaterRouter`] / [`UpdaterBuilder`].
pub mod spi;
/// Production HTTP/HTTPS [`HttpFeedFetcher`] backed by `nativeview_http::HttpClient`.
#[cfg(not(target_arch = "wasm32"))]
pub mod transport;

#[cfg(not(target_arch = "wasm32"))]
pub use config::{
    CanonicalOtaScope, NativeBootRecovery, SparkleRuntimeConfig, UPDATER_CONFIG_FILENAME,
    UPDATER_CONFIG_PATH_ENV, UpdaterRuntimeConfig, build_production_engine,
    build_production_engine_from_config, build_production_engine_from_config_with_fetcher,
    build_production_engine_or_failed, default_data_dir_override, default_native_build_fingerprint,
    default_os_data_dir, generate_random_uuid_v4, load_or_create_install_id,
    native_build_fingerprint_for, production_host_abi_info, publish_runtime_store_hints,
    reconcile_native_boot_before_ota, resolve_canonical_ota_scope, resolve_installed_target,
    runtime_app_store_id, runtime_msix_appinstaller_uri, set_default_data_dir,
    set_embedded_config_json,
};
#[cfg(all(feature = "cabi", not(target_arch = "wasm32")))]
pub use config::{
    nv_updater_get_app_store_id, nv_updater_get_msix_appinstaller_uri,
    nv_updater_set_default_data_dir, nv_updater_set_embedded_config_json,
};
pub use crypto::{
    Ed25519PublicKeyBytes, NATIVE_MANIFEST_DOMAIN, OTA_MANIFEST_DOMAIN, TrustedPublicKey,
    in_rollout, rollout_bucket, sha256_hex_bytes, stable_id_hex, validate_update_url,
    verify_ed25519_domain, verify_ed25519_raw, verify_sha256_bytes,
};
#[cfg(not(target_arch = "wasm32"))]
pub use crypto::{
    sha256_hex_file, sign_ed25519_domain_from_seed, sign_ed25519_raw_from_seed, verify_sha256_file,
};
pub use direct::{DirectUpdaterEngine, NativeReleaseIdentity, ProgressThrottle};
pub use error::{UpdaterError, updater_error_to_status};
#[cfg(not(target_arch = "wasm32"))]
pub use native::{
    BridgeRegistrationGuard, DefaultPayloadStager, DesktopSwapApplier,
    INSTALL_ROOT_MARKER_FILENAME, INSTALL_ROOT_SCHEMA_VERSION, INSTALL_ROOT_TARGET_LINUX_DIR,
    INSTALL_ROOT_TARGET_WINDOWS_DIR, InstallRootDescriptor, InstallRootTargetKind,
    NvUpdatePlatformBridge, PlatformBridgeApplier, PlatformBridgeHandler, has_platform_bridge,
    register_owned_platform_bridge, register_platform_bridge,
    register_platform_bridge_with_destructor, unregister_platform_bridge,
    unregister_platform_bridge_gen,
};
#[cfg(all(feature = "native", not(target_arch = "wasm32")))]
pub use native::{MAX_DELTA_TARGET_BYTES, encode_nvdelta};
#[cfg(all(feature = "ota", not(target_arch = "wasm32")))]
pub use ota::{
    BootToken, OtaSlotApplier, VerifiedSlotAssetSource, active_process_boot_token,
    clear_process_boot_tokens, resolve_ota_asset_url,
};
#[cfg(not(target_arch = "wasm32"))]
pub use providers::PlatformStoreProvider;
pub use policy::{
    DEFAULT_HEALTH_WATCHDOG_MS, MAX_BLACKLIST_ENTRIES, MAX_BOOT_ATTEMPTS, MAX_MANIFEST_BYTES,
    MAX_OTA_ASSET_BYTES, MAX_STATE_FILE_BYTES, MAX_WASM_BYTES, MIN_CHECK_INTERVAL_MS,
    PROGRESS_MIN_BYTES_DELTA, PROGRESS_MIN_INTERVAL_MS, UPDATER_POLICY,
};
#[cfg(not(target_arch = "wasm32"))]
pub use runtime_service::{
    UpdaterRuntimeServiceHandle, UpdaterRuntimeServiceOps,
    register_production_updater_direct_service, register_updater_direct_service,
    unregister_updater_direct_service, updater_runtime_service,
    updater_runtime_service_with_engine, wire_to_direct_updater_service,
};
pub use semver::SemVer;
pub use spec::{
    ActiveSlotInfo, ApplyMode, InstallOrigin, NV_MOD_UPDATER_EVENT_SLOT_ROLLED_BACK,
    NV_MOD_UPDATER_EVENT_UPDATE_PROGRESS, NV_MOD_UPDATER_EVENT_UPDATE_STATE_CHANGED,
    NV_MOD_UPDATER_METHOD_APPLY, NV_MOD_UPDATER_METHOD_CANCEL_DOWNLOAD,
    NV_MOD_UPDATER_METHOD_CHECK, NV_MOD_UPDATER_METHOD_CURRENT_STATE,
    NV_MOD_UPDATER_METHOD_DOWNLOAD, NV_MOD_UPDATER_METHOD_MARK_HEALTHY,
    NV_MOD_UPDATER_METHOD_ROLLBACK, NV_MOD_UPDATER_SCHEMA_HASH, NV_MOD_UPDATER_SERVICE_ID,
    PayloadFormat, UpdateCheckOptions, UpdateInfo, UpdateKind, UpdatePhase, UpdateProgress,
    UpdateStateEvent, UpdaterHybrid,
};
pub use spi::{
    ApplyOutcome, CheckContext, FeedFetcher, HostAbiInfo, PayloadStager, ProviderCapabilities,
    StageProgressFn, StagedPayload, UpdateApplier, UpdateProvider, UpdaterBuilder, UpdaterRouter,
    default_target_platform,
};
#[cfg(not(target_arch = "wasm32"))]
pub use transport::HttpFeedFetcher;

/// Acquires an exclusive cross-process advisory lock on `<dir>/<filename>`.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn open_exclusive_dir_lock(
    dir: &std::path::Path,
    filename: &str,
) -> Result<std::fs::File, UpdaterError> {
    std::fs::create_dir_all(dir)?;
    let lock_path = dir.join(filename);
    #[cfg(windows)]
    let file = {
        let mut attempt = 0u32;
        loop {
            match std::fs::OpenOptions::new()
                .create(true)
                .read(true)
                .write(true)
                .truncate(false)
                .open(&lock_path)
            {
                Ok(f) => break f,
                Err(err)
                    if attempt < 400
                        && (err.raw_os_error() == Some(32)
                            || err.kind() == std::io::ErrorKind::WouldBlock) =>
                {
                    attempt += 1;
                    std::thread::sleep(std::time::Duration::from_millis(25));
                }
                Err(err) => return Err(err.into()),
            }
        }
    };
    #[cfg(not(windows))]
    let file = std::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(&lock_path)?;
    file.lock()?;
    Ok(file)
}
