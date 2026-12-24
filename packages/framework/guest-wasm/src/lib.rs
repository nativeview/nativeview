//! Sandboxed `wasmi` 2.0.x guest runner, per-origin Direct-FFI policy proxy, `NV02` URI
//! sanitizer, and manifest loader for Native View Companion Shell.
//!
//! **Rust-only crate:** `nativeview-guest-wasm` is an internal Rust `RuntimeApp` sandbox embedded
//! inside `nativeview-companion` to run `wasm32` guest bundles; it does not ship Swift, Kotlin,
//! Dart, C++, or TypeScript client bindings. See
//! [Platform Hosts Overview](https://nativeview.org/docs/hosts/overview) and
//! [Language SDKs](https://nativeview.org/docs/sdks).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]
#![warn(missing_docs)]

/// Structured load errors, trap state, and bounded guest console log buffer.
pub mod error;
/// Origin manifest discovery, `JsonScanner` parsing, streaming bounded decompression, Ed25519
/// verification, and content-addressed `.wasm` caching.
pub mod manifest;
/// Cryptographic `OriginId`, explicit Direct-FFI policy matrix, [`policy::PermissionStore`],
/// and [`policy::OriginPolicyProxy`].
pub mod policy;
/// `wasmi` 2.0.x [`runner::WasmGuestApp`] implementing `RuntimeApp` with fuel/memory limits,
/// non-re-entrant `nv_host` imports, host motion hooks, and unconditional trap teardown.
// Without an engine no guest can start: the calls into it are typed, but unreachable.
#[cfg_attr(
    not(any(
        feature = "engine-wasmi",
        feature = "engine-wasmtime",
        all(feature = "engine-jsc", target_vendor = "apple", not(target_os = "watchos"))
    )),
    allow(unused_variables, unreachable_code, dead_code)
)]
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
    DEFAULT_MAX_INLINE_IMAGE_BYTES, MAX_SANITIZED_URI_BYTES,
};

#[cfg(doctest)]
#[doc = include_str!("../README.md")]
mod readme_doctest {}
