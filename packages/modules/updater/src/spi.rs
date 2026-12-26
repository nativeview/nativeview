//! Pluggable Provider / Stager / Applier SPI and [`UpdaterRouter`] / [`UpdaterBuilder`].
//!
//! Consumers get NativeView's signed manifest + OTA + desktop swapper out of the box and can
//! register custom providers (Sparkle 2, Velopack, Tauri JSON, TUF, enterprise feeds), custom
//! stagers, or custom appliers without changing app UI or Direct-FFI bindings.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use crate::error::UpdaterError;
use crate::semver::SemVer;
use crate::spec::{
    ActiveSlotInfo, ApplyMode, InstallOrigin, PayloadFormat, UpdateCheckOptions, UpdateInfo,
    UpdateKind, UpdatePhase,
};

/// Capability flags advertised by an [`UpdateProvider`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ProviderCapabilities {
    /// Whether this provider can emit `.nvdelta` or binary delta URLs.
    pub supports_deltas: bool,
    /// Whether this provider supports deterministic percentage rollouts.
    pub supports_rollout: bool,
    /// Whether this provider cryptographically verifies manifest signatures.
    pub supports_signatures: bool,
    /// Whether this provider can supply signed WASM + asset OTA bundles.
    pub supports_ota: bool,
}

/// Host ABI fingerprint used to evaluate OTA compatibility before downloading.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostAbiInfo {
    /// Core `NV_ABI_VERSION` of the running host.
    pub nv_abi_version: u32,
    /// Guest WASM ABI version supported by the host runner.
    pub guest_abi_version: u32,
    /// Compiled scene table schema hash.
    pub table_schema_hash: u64,
    /// Module namespaces linked into the native host binary (e.g. `["http", "assets", "updater"]`).
    pub installed_modules: Vec<String>,
}

impl Default for HostAbiInfo {
    fn default() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        let table_schema_hash = nativeview_tables::tables::core_tables_schema_hash();
        #[cfg(target_arch = "wasm32")]
        let table_schema_hash = 0;
        Self {
            nv_abi_version: nativeview_abi::NV_ABI_VERSION,
            guest_abi_version: nativeview_abi::NV_GUEST_ABI_VERSION,
            table_schema_hash,
            installed_modules: Vec::new(),
        }
    }
}

/// Context supplied to every [`UpdateProvider::check`] call.
#[derive(Debug, Clone)]
pub struct CheckContext {
    /// Active bundle/app semantic version (e.g. `"1.2.0"`).
    pub current_version: String,
    /// Active monotonic release sequence number.
    pub current_sequence: u64,
    /// Native host binary semantic version (used for OTA `min_native_version` / `max_native_version`).
    pub native_version: String,
    /// Target platform triple or short key (e.g. `"macos-arm64"`, `"linux-x86_64"`, `"windows-x86_64"`).
    pub target_platform: String,
    /// Effective release channel (e.g. `"stable"`, `"beta"`).
    pub channel: String,
    /// Stable anonymous per-installation identifier for deterministic rollout bucketing.
    pub install_id: String,
    /// Detected installation origin of the running host.
    pub origin: InstallOrigin,
    /// Current wall-clock Unix epoch time in seconds.
    pub now_unix_s: u64,
    /// Host ABI compatibility details.
    pub abi_info: HostAbiInfo,
    /// Caller-supplied check options.
    pub options: UpdateCheckOptions,
    /// Release IDs currently blacklisted after repeated crash rollbacks.
    pub blacklisted_ids: Vec<String>,
}

impl CheckContext {
    /// Returns `true` if `update_id` is present in the crash-rollback blacklist.
    #[must_use]
    pub fn is_blacklisted(&self, update_id: &str) -> bool {
        self.blacklisted_ids.iter().any(|id| id == update_id)
    }
}

/// Abstract feed fetcher injected into built-in HTTP/file/mock [`UpdateProvider`]s and
/// [`DefaultPayloadStager`](crate::native::stager::DefaultPayloadStager).
pub trait FeedFetcher: Send + Sync {
    /// Fetches raw manifest bytes from `url`, refusing responses larger than `max_bytes`.
    fn fetch_bytes(&self, url: &str, max_bytes: usize) -> Result<Vec<u8>, UpdaterError>;

    /// Downloads `url` to `dest`, enforcing `max_bytes`, checking `cancel`, and reporting
    /// `(bytes_downloaded, total_bytes)` progress.
    ///
    /// Returns the total number of bytes written to `dest`.
    fn download_to_file(
        &self,
        url: &str,
        dest: &Path,
        max_bytes: u64,
        cancel: &AtomicBool,
        on_progress: &dyn Fn(u64, Option<u64>),
    ) -> Result<u64, UpdaterError> {
        use std::sync::atomic::Ordering;

        crate::crypto::validate_update_url("download_url", url)?;
        if cancel.load(Ordering::Acquire) {
            return Err(UpdaterError::Cancelled);
        }
        let cap = usize::try_from(max_bytes).unwrap_or(usize::MAX);
        let bytes = self.fetch_bytes(url, cap)?;
        if cancel.load(Ordering::Acquire) {
            return Err(UpdaterError::Cancelled);
        }
        let len = bytes.len() as u64;
        if len > max_bytes {
            return Err(UpdaterError::PayloadTooLarge {
                actual: len,
                max: max_bytes,
            });
        }
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(dest, &bytes)?;
        on_progress(len, Some(len));
        Ok(len)
    }
}

/// Progress callback invoked by a [`PayloadStager`]: `(bytes_downloaded, total_bytes, is_delta)`.
pub type StageProgressFn<'a> = dyn Fn(u64, Option<u64>, bool) + Send + Sync + 'a;

/// Verified payload staged on disk and ready for an [`UpdateApplier`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StagedPayload {
    /// Update identifier matching [`UpdateInfo::update_id`].
    pub update_id: String,
    /// Update kind being applied.
    pub kind: UpdateKind,
    /// Verified payload format of the update artifact.
    pub format: PayloadFormat,
    /// Target semantic version.
    pub version: String,
    /// Monotonic sequence number.
    pub sequence: u64,
    /// Local filesystem path to the verified staged artifact or directory.
    pub staged_path: PathBuf,
    /// Verified lowercase hex SHA-256 of the staged payload.
    pub sha256_hex: String,
    /// Whether `.nvdelta` reconstruction was used.
    pub used_delta: bool,
    /// Optional provider-specific JSON metadata (e.g. OTA manifest bytes).
    pub metadata_json: Option<String>,
}

/// Outcome returned by [`UpdateApplier::apply`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplyOutcome {
    /// Resulting updater phase after apply completes.
    pub phase: UpdatePhase,
    /// Updated active slot info when available.
    pub active_slot: Option<ActiveSlotInfo>,
    /// Optional human-readable diagnostic or status message.
    pub message: Option<String>,
}

/// Pluggable update discovery and trust-verification provider.
pub trait UpdateProvider: Send + Sync {
    /// Stable provider identifier (e.g. `"nv-manifest"`, `"tauri-json"`, `"sparkle-appcast"`).
    fn id(&self) -> &str;

    /// Update kinds this provider can discover.
    fn supported_kinds(&self) -> &[UpdateKind];

    /// Capability flags for this provider.
    fn capabilities(&self) -> ProviderCapabilities;

    /// Queries the provider for an eligible update candidate, returning `Ok(None)` when up to date.
    fn check(&self, ctx: &CheckContext) -> Result<Option<UpdateInfo>, UpdaterError>;
}

/// Pluggable resumable download, `.nvdelta` reconstruction, and staging strategy.
pub trait PayloadStager: Send + Sync {
    /// Stable stager identifier.
    fn id(&self) -> &str;

    /// Downloads, verifies, and stages `info` under `staging_dir`, observing `cancel` and reporting
    /// progress to `on_progress`.
    fn stage(
        &self,
        info: &UpdateInfo,
        staging_dir: &Path,
        cancel: &AtomicBool,
        on_progress: &StageProgressFn<'_>,
    ) -> Result<StagedPayload, UpdaterError>;
}

/// Pluggable OS- or runtime-specific applier (OTA A/B slot, detached desktop swap, store sheet, Sparkle, Velopack).
pub trait UpdateApplier: Send + Sync {
    /// Stable applier identifier.
    fn id(&self) -> &str;

    /// Returns `true` when this applier handles `(kind, origin)`.
    fn can_apply(&self, kind: UpdateKind, origin: InstallOrigin) -> bool;

    /// Runs pre-apply verification (digest, code signature, compliance, or disk checks).
    fn preflight_verify(&self, staged: &StagedPayload) -> Result<(), UpdaterError>;

    /// Applies `staged` according to `mode`.
    fn apply(&self, staged: &StagedPayload, mode: ApplyMode) -> Result<ApplyOutcome, UpdaterError>;

    /// Marks the currently booted slot/install healthy and clears rollback markers.
    fn confirm_healthy(&self) -> Result<ActiveSlotInfo, UpdaterError>;

    /// Reconciles pending updates or crash-rollback state on application boot.
    fn reconcile_on_boot(&self) -> Result<Option<ActiveSlotInfo>, UpdaterError>;
}

/// Composes one or more [`UpdateProvider`]s, an optional [`PayloadStager`], and one or more
/// [`UpdateApplier`]s into a unified routing pipeline.
pub struct UpdaterRouter {
    providers: Vec<Arc<dyn UpdateProvider>>,
    stager: Option<Arc<dyn PayloadStager>>,
    appliers: Vec<Arc<dyn UpdateApplier>>,
    origin: InstallOrigin,
    abi_info: HostAbiInfo,
    default_channel: String,
    install_id: String,
    target_platform: String,
}

impl UpdaterRouter {
    /// Starts constructing an [`UpdaterRouter`] with [`UpdaterBuilder`].
    #[must_use]
    pub fn builder() -> UpdaterBuilder {
        UpdaterBuilder::new()
    }

    /// Returns the configured [`InstallOrigin`].
    #[must_use]
    pub const fn origin(&self) -> InstallOrigin {
        self.origin
    }

    /// Returns the configured [`HostAbiInfo`].
    #[must_use]
    pub fn abi_info(&self) -> &HostAbiInfo {
        &self.abi_info
    }

    /// Returns the default release channel.
    #[must_use]
    pub fn default_channel(&self) -> &str {
        &self.default_channel
    }

    /// Returns the stable per-install identifier used for rollout bucketing.
    #[must_use]
    pub fn install_id(&self) -> &str {
        &self.install_id
    }

    /// Returns the target platform key.
    #[must_use]
    pub fn target_platform(&self) -> &str {
        &self.target_platform
    }

    /// Returns the registered providers in priority order.
    #[must_use]
    pub fn providers(&self) -> &[Arc<dyn UpdateProvider>] {
        &self.providers
    }

    /// Evaluates eligible providers in order and selects the best non-blacklisted candidate.
    pub fn check(&self, ctx: &CheckContext) -> Result<Option<UpdateInfo>, UpdaterError> {
        self.check_with_native(ctx, ctx)
    }

    /// Evaluates eligible providers using independent OTA (`ota_ctx`) and native (`native_ctx`)
    /// release identity contexts so an app running OTA `2.0.0` (seq `100`) on native `1.0.0`
    /// (seq `1`) evaluates native updates and deltas against its native identity.
    ///
    /// Native and OTA candidates are ranked strictly within their own kind family (never comparing
    /// SemVer or sequence numbers across native vs OTA namespaces) and reconciled by explicit
    /// kind-aware policy (mandatory takes priority, otherwise native supersedes OTA so an
    /// imminent native upgrade does not immediately invalidate a freshly downloaded OTA slot).
    pub fn check_with_native(
        &self,
        ota_ctx: &CheckContext,
        native_ctx: &CheckContext,
    ) -> Result<Option<UpdateInfo>, UpdaterError> {
        let mut best_native: Option<UpdateInfo> = None;
        let mut best_ota: Option<UpdateInfo> = None;
        let mut last_err: Option<UpdaterError> = None;

        for provider in &self.providers {
            let is_ota_provider = provider
                .supported_kinds()
                .iter()
                .any(|k| matches!(k, UpdateKind::Ota | UpdateKind::WebServiceWorker));
            let ctx = if is_ota_provider { ota_ctx } else { native_ctx };
            if !provider_matches_options(provider.supported_kinds(), &ctx.options) {
                continue;
            }
            match provider.check(ctx) {
                Ok(Some(candidate)) => {
                    if !kind_matches_options(candidate.kind, &ctx.options) {
                        continue;
                    }
                    if ctx.is_blacklisted(&candidate.update_id) {
                        continue;
                    }
                    if is_ota_kind(candidate.kind) {
                        if is_better_same_family_candidate(&candidate, best_ota.as_ref()) {
                            best_ota = Some(candidate);
                        }
                    } else if is_better_same_family_candidate(&candidate, best_native.as_ref()) {
                        best_native = Some(candidate);
                    }
                }
                Ok(None) => {}
                Err(err) => {
                    last_err = Some(err);
                }
            }
        }

        let selected = select_across_kinds(best_native, best_ota);
        if selected.is_some() {
            Ok(selected)
        } else if let Some(err) = last_err {
            Err(err)
        } else {
            Ok(None)
        }
    }

    /// Stages `info` using the configured [`PayloadStager`].
    pub fn stage(
        &self,
        info: &UpdateInfo,
        staging_dir: &Path,
        cancel: &AtomicBool,
        on_progress: &StageProgressFn<'_>,
    ) -> Result<StagedPayload, UpdaterError> {
        let stager = self
            .stager
            .as_ref()
            .ok_or_else(|| UpdaterError::Unsupported("no PayloadStager configured".into()))?;
        stager.stage(info, staging_dir, cancel, on_progress)
    }

    /// Finds the first [`UpdateApplier`] capable of applying `(staged.kind, self.origin)`,
    /// runs `preflight_verify`, and invokes `apply`.
    pub fn apply(
        &self,
        staged: &StagedPayload,
        mode: ApplyMode,
    ) -> Result<ApplyOutcome, UpdaterError> {
        let applier = self
            .appliers
            .iter()
            .find(|a| a.can_apply(staged.kind, self.origin))
            .ok_or_else(|| {
                UpdaterError::Unsupported(format!(
                    "no UpdateApplier registered for kind={:?}, origin={:?}",
                    staged.kind, self.origin
                ))
            })?;
        applier.preflight_verify(staged)?;
        applier.apply(staged, mode)
    }

    /// Calls `reconcile_on_boot` across all registered appliers, returning the first active slot.
    pub fn reconcile_on_boot(&self) -> Result<Option<ActiveSlotInfo>, UpdaterError> {
        for applier in &self.appliers {
            if let Some(slot) = applier.reconcile_on_boot()? {
                return Ok(Some(slot));
            }
        }
        Ok(None)
    }

    /// Calls `confirm_healthy` across ALL registered appliers so OTA and native desktop swap
    /// health markers are confirmed independently (never early-returning after the first applier).
    pub fn confirm_healthy(&self) -> Result<ActiveSlotInfo, UpdaterError> {
        self.confirm_healthy_filtered(|_| true)
    }

    /// Calls `confirm_healthy` across all registered appliers matching `predicate`.
    pub fn confirm_healthy_filtered(
        &self,
        mut predicate: impl FnMut(&dyn UpdateApplier) -> bool,
    ) -> Result<ActiveSlotInfo, UpdaterError> {
        let mut confirmed: Option<ActiveSlotInfo> = None;
        let mut first_err: Option<UpdaterError> = None;
        for applier in &self.appliers {
            if !predicate(&**applier) {
                continue;
            }
            match applier.confirm_healthy() {
                Ok(slot) => {
                    if confirmed.is_none() {
                        confirmed = Some(slot);
                    }
                }
                Err(UpdaterError::Unsupported(_)) => {}
                Err(err) => {
                    if first_err.is_none() {
                        first_err = Some(err);
                    }
                }
            }
        }
        if let Some(err) = first_err {
            return Err(err);
        }
        confirmed.ok_or_else(|| {
            UpdaterError::Unsupported("no UpdateApplier handles confirm_healthy".into())
        })
    }
}

fn provider_matches_options(kinds: &[UpdateKind], opts: &UpdateCheckOptions) -> bool {
    kinds.iter().any(|&k| kind_matches_options(k, opts))
}

fn kind_matches_options(kind: UpdateKind, opts: &UpdateCheckOptions) -> bool {
    match kind {
        UpdateKind::Ota | UpdateKind::WebServiceWorker => opts.include_ota,
        UpdateKind::NativeFull
        | UpdateKind::NativeDelta
        | UpdateKind::StoreNative
        | UpdateKind::ExternalManaged => opts.include_native,
    }
}

const fn is_ota_kind(kind: UpdateKind) -> bool {
    matches!(kind, UpdateKind::Ota | UpdateKind::WebServiceWorker)
}

fn is_better_same_family_candidate(candidate: &UpdateInfo, current_best: Option<&UpdateInfo>) -> bool {
    let Some(best) = current_best else {
        return true;
    };
    if candidate.mandatory != best.mandatory {
        return candidate.mandatory;
    }
    match (
        SemVer::parse(&candidate.version),
        SemVer::parse(&best.version),
    ) {
        (Ok(cv), Ok(bv)) if cv != bv => cv > bv,
        _ => candidate.sequence > best.sequence,
    }
}

/// Kind-aware selection between the best native/store candidate and the best OTA candidate.
/// Never compares SemVer or sequence numbers across native vs OTA release namespaces.
fn select_across_kinds(
    native: Option<UpdateInfo>,
    ota: Option<UpdateInfo>,
) -> Option<UpdateInfo> {
    match (native, ota) {
        (Some(n), None) => Some(n),
        (None, Some(o)) => Some(o),
        (None, None) => None,
        (Some(n), Some(o)) => {
            if n.mandatory != o.mandatory {
                if n.mandatory { Some(n) } else { Some(o) }
            } else {
                // Both are equally mandatory/optional: native host upgrades supersede OTA slots
                // (invalidating them on launch), so apply native first.
                Some(n)
            }
        }
    }
}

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
        UpdaterRouter {
            providers: self.providers,
            stager: self.stager,
            appliers: self.appliers,
            origin: self.origin,
            abi_info: self.abi_info,
            default_channel: self.default_channel,
            install_id: self.install_id,
            target_platform: self.target_platform,
        }
    }
}

/// Returns the canonical NVE `<os>-<arch>` platform key for the compiled target.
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
