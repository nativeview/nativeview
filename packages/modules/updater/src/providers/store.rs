//! Platform store update discovery provider (`IosAppStore`, `MacAppStore`, `GooglePlay`,
//! `MicrosoftStore`, `MsixSideload`) backed by the registered OS [`UpdatePlatformBridge`].

use std::sync::Arc;

use crate::error::UpdaterError;
use crate::native::bridge::platform_bridge_check_store_update_with_force;
use crate::spec::{InstallOrigin, PayloadFormat, UpdateInfo, UpdateKind};
use crate::spi::{CheckContext, ProviderCapabilities, UpdateProvider};

/// Injectable store probe callback (`Ok(true)` = store update available).
pub type StoreProbeFn = Arc<dyn Fn() -> Result<bool, UpdaterError> + Send + Sync>;

/// Injectable store probe callback receiving `force_refresh` (`ctx.options.force`).
pub type ForceStoreProbeFn = Arc<dyn Fn(bool) -> Result<bool, UpdaterError> + Send + Sync>;

/// [`UpdateProvider`] querying the native platform store bridge for store-managed installs.
pub struct PlatformStoreProvider {
    id: String,
    app_store_id: Option<String>,
    msix_appinstaller_uri: Option<String>,
    probe: ForceStoreProbeFn,
}

impl PlatformStoreProvider {
    /// Creates a [`PlatformStoreProvider`] backed by [`platform_bridge_check_store_update_with_force`].
    #[must_use]
    pub fn new(app_store_id: Option<String>, msix_appinstaller_uri: Option<String>) -> Self {
        Self {
            id: "platform-store".to_owned(),
            app_store_id,
            msix_appinstaller_uri,
            probe: Arc::new(platform_bridge_check_store_update_with_force),
        }
    }

    /// Overrides the store probe function (useful for deterministic tests).
    #[must_use]
    pub fn with_probe(mut self, probe: StoreProbeFn) -> Self {
        self.probe = Arc::new(move |_force| probe());
        self
    }

    /// Overrides the store probe function with explicit `force_refresh` visibility.
    #[must_use]
    pub fn with_force_probe(mut self, probe: ForceStoreProbeFn) -> Self {
        self.probe = probe;
        self
    }

    fn store_uri(&self, origin: InstallOrigin) -> String {
        match origin {
            InstallOrigin::IosAppStore => self
                .app_store_id
                .as_deref()
                .map(|id| format!("itms-apps://itunes.apple.com/app/id{id}"))
                .unwrap_or_else(|| "itms-apps://itunes.apple.com".to_owned()),
            InstallOrigin::MacAppStore => self
                .app_store_id
                .as_deref()
                .map(|id| format!("macappstore://itunes.apple.com/app/id{id}"))
                .unwrap_or_else(|| "macappstore://itunes.apple.com".to_owned()),
            InstallOrigin::GooglePlay => "market://details".to_owned(),
            InstallOrigin::MicrosoftStore => "ms-windows-store://pdp".to_owned(),
            InstallOrigin::MsixSideload => self
                .msix_appinstaller_uri
                .clone()
                .unwrap_or_else(|| "ms-appinstaller://".to_owned()),
            _ => String::new(),
        }
    }
}

/// Returns `true` when `origin` delegates native binary updates to an OS store / MSIX host.
#[must_use]
pub const fn is_store_origin(origin: InstallOrigin) -> bool {
    matches!(
        origin,
        InstallOrigin::IosAppStore
            | InstallOrigin::MacAppStore
            | InstallOrigin::GooglePlay
            | InstallOrigin::MicrosoftStore
            | InstallOrigin::MsixSideload
    )
}

impl UpdateProvider for PlatformStoreProvider {
    fn id(&self) -> &str {
        &self.id
    }

    fn supported_kinds(&self) -> &[UpdateKind] {
        &[UpdateKind::StoreNative]
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            supports_deltas: false,
            supports_rollout: false,
            supports_signatures: true,
            supports_ota: false,
        }
    }

    fn check(&self, ctx: &CheckContext) -> Result<Option<UpdateInfo>, UpdaterError> {
        if !is_store_origin(ctx.origin) {
            return Ok(None);
        }
        match (self.probe)(ctx.options.force) {
            Ok(false) | Err(UpdaterError::Unsupported(_)) => Ok(None),
            Ok(true) => Ok(Some(UpdateInfo {
                update_id: format!("store-{:?}-{}", ctx.origin, ctx.current_sequence.saturating_add(1)),
                kind: UpdateKind::StoreNative,
                version: ctx.native_version.clone(),
                sequence: ctx.current_sequence.saturating_add(1),
                release_notes: None,
                published_at_unix_s: None,
                download_size_bytes: 0,
                delta_size_bytes: None,
                mandatory: false,
                sha256_hex: String::new(),
                download_url: self.store_uri(ctx.origin),
                delta_url: None,
                delta_sha256_hex: None,
                signature: None,
                delta_signature: None,
                assets_url: None,
                assets_sha256_hex: None,
                provider_id: self.id.clone(),
                format: if ctx.origin == InstallOrigin::MsixSideload {
                    PayloadFormat::Msix
                } else {
                    PayloadFormat::Unknown
                },
            })),
            Err(err) => Err(err),
        }
    }
}
