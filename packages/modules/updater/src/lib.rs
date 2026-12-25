//! Standalone Direct-FFI self-update and signed WASM/asset OTA capability module (`impl = "rust"`).
//!
//! Provides:
//! - Single-source Direct-FFI schema ([`spec`]) and [`UPDATER_POLICY`](policy::UPDATER_POLICY).
//! - Pluggable Provider / Stager / Applier SPI ([`spi`]) with built-in NativeView signed manifests,
//!   Tauri `latest.json`, and Sparkle 2 `appcast.xml` providers ([`providers`]).
//! - Signed WASM + static asset OTA engine ([`ota`]) with Ed25519 verification, store-compliance
//!   scanning, atomic A/B crash-rollback slots, live hot-swap coordination, and C boot hooks.
//! - Desktop native update engine ([`native`]) with deterministic [`InstallOrigin`] detection,
//!   `.nvdelta` (`NVDELTA1`) zstd binary patching, and detached atomic bundle swapping.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

/// Direct-FFI specification (`UpdaterSpec`, enums, records, and events).
#[macro_use]
pub mod spec;

#[cfg(all(feature = "cdylib", nv_runtime_module))]
mod cdylib_exports;
/// Ed25519 multi-key verification, SHA-256 helpers, and deterministic `xxh64` rollout bucketing.
pub mod crypto;
/// Direct-FFI [`DirectUpdaterEngine`] and zero-allocation [`ProgressThrottle`].
pub mod direct;
/// Typed [`UpdaterError`] and [`NvModStatus`](nativeview_abi::NvModStatus) mapping.
pub mod error;
/// Desktop native origin detection, `.nvdelta` zstd reconstruction, and detached swapper.
#[cfg(not(target_arch = "wasm32"))]
pub mod native;
/// Signed WASM + asset OTA manifests, compliance verifier, atomic A/B slots, hot-swap, and C boot API.
#[cfg(all(feature = "ota", not(target_arch = "wasm32")))]
pub mod ota;
/// Single-source [`UPDATER_POLICY`](policy::UPDATER_POLICY) limits.
pub mod policy;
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

pub use crypto::{
    NATIVE_MANIFEST_DOMAIN, OTA_MANIFEST_DOMAIN, TrustedPublicKey, in_rollout, rollout_bucket,
    sha256_hex_bytes, stable_id_hex, validate_update_url, verify_ed25519_domain,
    verify_ed25519_raw, verify_sha256_bytes,
};
#[cfg(not(target_arch = "wasm32"))]
pub use crypto::{
    sha256_hex_file, sign_ed25519_domain_from_seed, sign_ed25519_raw_from_seed, verify_sha256_file,
};
pub use direct::{DirectUpdaterEngine, ProgressThrottle};
pub use error::{UpdaterError, updater_error_to_status};
#[cfg(not(target_arch = "wasm32"))]
pub use native::{
    PlatformBridgeApplier, has_platform_bridge, register_platform_bridge,
    unregister_platform_bridge,
};
pub use policy::{
    DEFAULT_HEALTH_WATCHDOG_MS, MAX_BLACKLIST_ENTRIES, MAX_BOOT_ATTEMPTS, MAX_MANIFEST_BYTES,
    MAX_OTA_ASSET_BYTES, MAX_STATE_FILE_BYTES, MAX_WASM_BYTES, MIN_CHECK_INTERVAL_MS,
    PROGRESS_MIN_BYTES_DELTA, PROGRESS_MIN_INTERVAL_MS, UPDATER_POLICY,
};
#[cfg(not(target_arch = "wasm32"))]
pub use runtime_service::{
    UpdaterRuntimeServiceHandle, UpdaterRuntimeServiceOps, register_updater_direct_service,
    unregister_updater_direct_service, updater_runtime_service_with_engine,
    wire_to_direct_updater_service,
};
pub use semver::SemVer;
pub use spec::{
    ActiveSlotInfo, ApplyMode, InstallOrigin, NV_MOD_UPDATER_EVENT_SLOT_ROLLED_BACK,
    NV_MOD_UPDATER_EVENT_UPDATE_PROGRESS, NV_MOD_UPDATER_EVENT_UPDATE_STATE_CHANGED,
    NV_MOD_UPDATER_METHOD_APPLY, NV_MOD_UPDATER_METHOD_CANCEL_DOWNLOAD,
    NV_MOD_UPDATER_METHOD_CHECK, NV_MOD_UPDATER_METHOD_CURRENT_STATE,
    NV_MOD_UPDATER_METHOD_DOWNLOAD, NV_MOD_UPDATER_METHOD_MARK_HEALTHY,
    NV_MOD_UPDATER_METHOD_ROLLBACK, NV_MOD_UPDATER_SCHEMA_HASH, NV_MOD_UPDATER_SERVICE_ID,
    UpdateCheckOptions, UpdateInfo, UpdateKind, UpdatePhase, UpdateProgress, UpdateStateEvent,
    UpdaterHybrid,
};
pub use spi::{
    ApplyOutcome, CheckContext, FeedFetcher, HostAbiInfo, PayloadStager, ProviderCapabilities,
    StageProgressFn, StagedPayload, UpdateApplier, UpdateProvider, UpdaterBuilder, UpdaterRouter,
    default_target_platform,
};
