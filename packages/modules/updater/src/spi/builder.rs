//! Fluent [`UpdaterBuilder`] and canonical [`default_target_platform`] helper.

use std::sync::Arc;

use crate::spec::InstallOrigin;

use super::{HostAbiInfo, PayloadStager, UpdateApplier, UpdateProvider, UpdaterRouter};

/// Fluent builder for assembling an [`UpdaterRouter`].
pub struct UpdaterBuilder {
    providers: Vec<Arc<dyn UpdateProvider>>,
    stager: Option<Arc<dyn PayloadStager>>,
    appliers: Vec<Arc<dyn UpdateApplier>>,
    origin: InstallOrigin,
    abi_info: HostAbiInfo,
    default_channel: String,
    install_id: String,
    target_platform: String,
}

impl Default for UpdaterBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl UpdaterBuilder {
    /// Creates an empty [`UpdaterBuilder`] using default host platform and ABI info.
    #[must_use]
    pub fn new() -> Self {
        Self {
            providers: Vec::new(),
            stager: None,
            appliers: Vec::new(),
            origin: InstallOrigin::Standalone,
            abi_info: HostAbiInfo::default(),
            default_channel: "stable".to_owned(),
            install_id: "default-install".to_owned(),
            target_platform: default_target_platform().to_owned(),
        }
    }

    /// Registers an [`UpdateProvider`] (evaluated in registration order).
    #[must_use]
    pub fn with_provider(mut self, provider: Arc<dyn UpdateProvider>) -> Self {
        self.providers.push(provider);
        self
    }

    /// Sets the [`PayloadStager`] used for downloads and delta reconstruction.
    #[must_use]
    pub fn with_stager(mut self, stager: Arc<dyn PayloadStager>) -> Self {
        self.stager = Some(stager);
        self
    }

    /// Registers an [`UpdateApplier`].
    #[must_use]
    pub fn with_applier(mut self, applier: Arc<dyn UpdateApplier>) -> Self {
        self.appliers.push(applier);
        self
    }

    /// Overrides the detected [`InstallOrigin`].
    #[must_use]
    pub fn with_origin(mut self, origin: InstallOrigin) -> Self {
        self.origin = origin;
        self
    }

    /// Overrides the [`HostAbiInfo`] used for OTA compatibility checks.
    #[must_use]
    pub fn with_abi_info(mut self, abi_info: HostAbiInfo) -> Self {
        self.abi_info = abi_info;
        self
    }

    /// Sets the default release channel (e.g. `"stable"`, `"beta"`).
    #[must_use]
    pub fn with_channel(mut self, channel: impl Into<String>) -> Self {
        self.default_channel = channel.into();
        self
    }

    /// Sets the stable anonymous per-install identifier for rollout bucketing.
    #[must_use]
    pub fn with_install_id(mut self, install_id: impl Into<String>) -> Self {
        self.install_id = install_id.into();
        self
    }

    /// Overrides the target platform key (e.g. `"macos-arm64"`, `"linux-x86_64"`).
    #[must_use]
    pub fn with_target_platform(mut self, target_platform: impl Into<String>) -> Self {
        self.target_platform = target_platform.into();
        self
    }

    /// Finalizes the [`UpdaterRouter`].
    #[must_use]
    pub fn build(self) -> UpdaterRouter {
        UpdaterRouter::from_parts(
            self.providers,
            self.stager,
            self.appliers,
            self.origin,
            self.abi_info,
            self.default_channel,
            self.install_id,
            self.target_platform,
        )
    }
}

/// Returns the canonical NativeView `<os>-<arch>` platform key for the compiled target.
#[must_use]
pub const fn default_target_platform() -> &'static str {
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        "macos-arm64"
    }
    #[cfg(all(target_os = "macos", target_arch = "x86_64"))]
    {
        "macos-x86_64"
    }
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        "windows-x86_64"
    }
    #[cfg(all(target_os = "windows", target_arch = "aarch64"))]
    {
        "windows-arm64"
    }
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        "linux-x86_64"
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    {
        "linux-arm64"
    }
    #[cfg(target_os = "ios")]
    {
        "ios-arm64"
    }
    #[cfg(target_os = "android")]
    {
        "android-arm64"
    }
    #[cfg(target_arch = "wasm32")]
    {
        "web-wasm32"
    }
    #[cfg(not(any(
        all(target_os = "macos", target_arch = "aarch64"),
        all(target_os = "macos", target_arch = "x86_64"),
        all(target_os = "windows", target_arch = "x86_64"),
        all(target_os = "windows", target_arch = "aarch64"),
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "linux", target_arch = "aarch64"),
        target_os = "ios",
        target_os = "android",
        target_arch = "wasm32",
    )))]
    {
        "unknown"
    }
}
