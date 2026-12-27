//! Sandboxed `wasmi` 2.0.x guest runner, per-origin Direct-FFI policy proxy, `NV02` URI
//! sanitizer, and manifest loader for Native View Companion Shell.
//!
//! **Rust-only crate:** `nativeview-guest-wasm` is an internal Rust `RuntimeApp` sandbox embedded
//! inside `nativeview-companion` to run `wasm32` guest bundles; it does not ship Swift, Kotlin,
//! Dart, C++, or TypeScript client bindings. See
//! [Platform Hosts Overview](https://nativeview.org/docs/hosts/overview) and
//! [Language SDKs](https://nativeview.org/docs/sdks).

#![warn(missing_docs)]

/// Structured load errors, trap state, and bounded guest console log buffer.
pub mod error;
/// Origin manifest discovery, `JsonScanner` parsing, streaming bounded decompression, Ed25519
/// verification, and content-addressed `.wasm` caching.
pub mod manifest;
/// Digest-revalidated native host shell bridge (`nv_ota_guest_open_interface`).
#[cfg(not(target_arch = "wasm32"))]
pub mod ota_bridge;
/// Real OTA WASM guest boot session, authenticated [`ota_host::VerifiedSlotAssetSource`], and
/// transactional [`ota_host::WasmGuestHotSwapHooks`].
#[cfg(not(target_arch = "wasm32"))]
pub mod ota_host;
/// Cryptographic `OriginId`, explicit Direct-FFI policy matrix, [`policy::PermissionStore`],
/// and [`policy::OriginPolicyProxy`].
pub mod policy;
/// `wasmi` 2.0.x [`runner::WasmGuestApp`] implementing `RuntimeApp` with fuel/memory limits,
/// non-re-entrant `nv_host` imports, host motion hooks, and unconditional trap teardown.
pub mod runner;
/// `NV02` `nv.res.image_src` and font URI sanitizer.
pub mod sanitize;

pub use error::{
    GuestLoadError, GuestLogBuffer, GuestLogLevel, GuestLogRecord, GuestTrapKind, GuestTrapState,
    SanitizeError, MAX_LOG_MESSAGE_BYTES, MAX_LOG_RECORDS,
};
pub use manifest::{
    LoadedGuestBundle, Manifest, ManifestError, ManifestLoader, ManifestLoaderConfig,
    ManifestPermissions, NormalizedTargetUrl, OriginCacheEviction, RouteEntry, TrustTier,
    WasmAssetSpec, WasmCache,
};
#[cfg(not(target_arch = "wasm32"))]
pub use ota_host::{
    NvOtaGetInterfaceFn, OtaAppInterfaceBridge, OtaBootSession, VerifiedSlotAssetSource,
    WasmGuestHotSwapHooks, nv_ota_guest_open_interface,
};
pub use policy::{
    lookup_module_policy, Capability, ClearOriginReport, ModulePolicyEntry, OriginId,
    OriginPolicyConfig, OriginPolicyProxy, PermissionDecision, PermissionStore, PolicyTier,
    DEFAULT_ORIGIN_STORAGE_QUOTA_BYTES, ORIGIN_POLICY_TABLE,
};
pub use runner::{
    validate_guest_artifact, GuestEngineKind, GuestExecutionMode, WasmGuestApp, WasmGuestConfig,
    WasmGuestLimits, WasmGuestTelemetry, DEFAULT_CALL_FUEL, DEFAULT_CREATE_FUEL,
    DEFAULT_MAX_MEMORY_BYTES, DEFAULT_MAX_TABLE_ELEMENTS, MAX_CONFIGURABLE_MEMORY_BYTES,
};
pub use sanitize::{
    Nv02Sanitizer, Nv02SanitizerConfig, DEFAULT_MAX_DATA_URI_BYTES,
    DEFAULT_MAX_INLINE_IMAGE_BYTES, MAX_SANITIZED_URI_BYTES, OTA_VERIFIED_ASSET_BASE,
};
