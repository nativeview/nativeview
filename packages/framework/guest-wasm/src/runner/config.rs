//! Construction configuration ([`WasmGuestConfig`]) for [`super::WasmGuestApp::load`].

use std::path::PathBuf;
use std::sync::Arc;

use nativeview_abi::{ColorScheme, SurfaceId};
use nativeview_interop::PlatformOs;
use nativeview_style::PlatformKind;

use crate::policy::{OriginPolicyConfig, PermissionStore};
use crate::sanitize::{Nv02SanitizerConfig, OTA_VERIFIED_ASSET_BASE};

use super::{GuestEngineKind, WasmGuestLimits};

/// Execution threading model for [`super::WasmGuestApp`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GuestExecutionMode {
    /// Execute guest WASM calls synchronously on the caller's thread (deterministic unit tests).
    #[default]
    Inline,
    /// Own the guest VM on a dedicated OS thread (`nv-guest-worker`) so WASM execution never
    /// blocks the UI / `SurfaceRuntime` owner thread.
    DedicatedThread,
}

/// Construction parameters for [`super::WasmGuestApp::load`].
#[derive(Clone)]
pub struct WasmGuestConfig {
    /// Surface identifier bound to the guest.
    pub surface_id: SurfaceId,
    /// Host operating system reported to `nv_guest_create`.
    pub platform_os: PlatformOs,
    /// Host platform kind reported to `nv_guest_create`.
    pub platform_kind: PlatformKind,
    /// Initial ambient OS color scheme.
    pub color_scheme: ColorScheme,
    /// Initial display scale factor (DPR).
    pub dpr: f32,
    /// Fuel & memory limits.
    pub limits: WasmGuestLimits,
    /// WebAssembly execution engine selection (default [`GuestEngineKind::Auto`]).
    pub engine: GuestEngineKind,
    /// Execution threading model (default [`GuestExecutionMode::Inline`]).
    pub execution_mode: GuestExecutionMode,
    /// `NV02` `ImageSrc` / font URI sanitizer configuration.
    pub sanitizer: Nv02SanitizerConfig,
    /// Per-origin Direct-FFI policy configuration.
    pub policy: OriginPolicyConfig,
    /// Shared per-origin [`PermissionStore`].
    pub permissions: Arc<PermissionStore>,
    /// Optional host-owned private cache directory for AOT `.cwasm` artifacts (`<cache_dir>/cwasm/`).
    pub cache_dir: Option<PathBuf>,
}

impl WasmGuestConfig {
    /// Creates a default config targeting `canonical_origin` on `surface_id`.
    #[must_use]
    pub fn new(
        surface_id: SurfaceId,
        canonical_origin: impl Into<String>,
        permissions: Arc<PermissionStore>,
    ) -> Self {
        let origin = canonical_origin.into();
        let sanitizer = Nv02SanitizerConfig {
            asset_base: Some(origin.clone()),
            ..Nv02SanitizerConfig::default()
        };
        let mut policy = OriginPolicyConfig::new(origin);
        policy.surface_id = Some(surface_id);
        policy.asset_base = sanitizer.asset_base.clone();
        Self {
            surface_id,
            platform_os: PlatformOs::current(),
            platform_kind: PlatformKind::current(),
            color_scheme: ColorScheme::Light,
            dpr: 1.0,
            limits: WasmGuestLimits::default(),
            engine: GuestEngineKind::Auto,
            execution_mode: GuestExecutionMode::Inline,
            sanitizer,
            policy,
            permissions,
            cache_dir: None,
        }
    }

    /// Creates an OTA guest configuration whose sanitizer and policy preserve verified
    /// `asset://<rel>` URIs verbatim for [`VerifiedSlotAssetSource`](crate::VerifiedSlotAssetSource)
    /// resolution without rewriting them to a synthetic HTTPS origin (`P0.7`).
    #[must_use]
    pub fn for_ota(surface_id: SurfaceId, permissions: Arc<PermissionStore>) -> Self {
        let mut cfg = Self::new(surface_id, "https://ota.nativeview.local", permissions);
        cfg.sanitizer.asset_base = Some(OTA_VERIFIED_ASSET_BASE.to_owned());
        cfg.policy.asset_base = Some(OTA_VERIFIED_ASSET_BASE.to_owned());
        cfg
    }
}
