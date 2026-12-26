//! Shared production engine factory ([`build_production_engine`]) used by BOTH
//! `runtime_service.rs` and `cdylib_exports.rs`, plus persistent random UUID `install_id`
//! generation, canonical desktop target resolution, native delta-base & sequence state wiring,
//! and real [`HostAbiInfo`] construction.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
#[cfg(feature = "ota")]
use std::sync::Mutex;

use nativeview_abi::{NV_ABI_VERSION, NV_GUEST_ABI_VERSION};
use nativeview_tables::tables::core_tables_schema_hash;
use ring::rand::{SecureRandom, SystemRandom};

use crate::config::{
    UPDATER_CONFIG_FILENAME, UPDATER_CONFIG_PATH_ENV, UpdaterRuntimeConfig,
    publish_runtime_store_hints, resolve_canonical_ota_scope,
};
use crate::direct::{DirectUpdaterEngine, NativeReleaseIdentity};
use crate::error::UpdaterError;
use crate::native::applier::DesktopSwapApplier;
use crate::native::bridge::PlatformBridgeApplier;
use crate::native::origin::{SystemOriginProbe, detect_install_origin};
use crate::native::stager::DefaultPayloadStager;
use crate::native::state::{
    INSTALLED_ARCHIVE_FILENAME, NATIVE_BASE_SUBDIR, is_verified_app_owned_install_root,
    load_native_state,
};
use crate::native::swap::{DesktopSwapper, OsSwapVerifier, SwapReconcileResult, SwapTargetKind};
#[cfg(feature = "ota")]
use crate::ota::applier::OtaSlotApplier;
#[cfg(feature = "ota")]
use crate::ota::slots::OtaSlotManager;
use crate::providers::{
    NvManifestMode, NvManifestProvider, PlatformStoreProvider, SparkleAppcastProvider,
    is_store_origin,
};
use crate::spec::{InstallOrigin, PayloadFormat};
use crate::spi::{FeedFetcher, HostAbiInfo, UpdaterRouter};
use crate::transport::HttpFeedFetcher;

const INSTALL_ID_FILENAME: &str = "install_id";

/// Loads or creates a cryptographically random UUID v4 persisted at `<data_dir>/install_id`.
///
/// Never falls back to a hardcoded literal like `"default-install"`.
pub fn load_or_create_install_id(data_dir: &Path) -> Result<String, UpdaterError> {
    fs::create_dir_all(data_dir)?;
    let path = data_dir.join(INSTALL_ID_FILENAME);
    if let Ok(existing) = fs::read_to_string(&path) {
        let trimmed = existing.trim();
        if trimmed.len() >= 16 && trimmed != "default-install" {
            return Ok(trimmed.to_owned());
        }
    }

    let uuid = generate_random_uuid_v4()?;
    let tmp = data_dir.join(format!("{INSTALL_ID_FILENAME}.tmp"));
    let mut f = File::create(&tmp)?;
    f.write_all(uuid.as_bytes())?;
    f.write_all(b"\n")?;
    f.sync_all()?;
    fs::rename(&tmp, &path)?;
    Ok(uuid)
}

/// Generates an RFC 4122 version 4 UUID using `ring::rand::SystemRandom`.
pub fn generate_random_uuid_v4() -> Result<String, UpdaterError> {
    let rng = SystemRandom::new();
    let mut bytes = [0u8; 16];
    rng.fill(&mut bytes).map_err(|_| {
        UpdaterError::StateError("OS CSPRNG failed while generating updater install_id".into())
    })?;
    bytes[6] = (bytes[6] & 0x0F) | 0x40;
    bytes[8] = (bytes[8] & 0x3F) | 0x80;
    Ok(format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0], bytes[1], bytes[2], bytes[3],
        bytes[4], bytes[5],
        bytes[6], bytes[7],
        bytes[8], bytes[9],
        bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15]
    ))
}

/// Populates a real [`HostAbiInfo`] using `NV_ABI_VERSION`, `NV_GUEST_ABI_VERSION`,
/// `core_tables_schema_hash()`, and `installed_modules`.
#[must_use]
pub fn production_host_abi_info(installed_modules: Vec<String>) -> HostAbiInfo {
    HostAbiInfo {
        nv_abi_version: NV_ABI_VERSION,
        guest_abi_version: NV_GUEST_ABI_VERSION,
        table_schema_hash: core_tables_schema_hash(),
        installed_modules,
    }
}

/// Computes a fingerprint string for the running executable (`path:size:mtime_s.mtime_ns`).
#[must_use]
pub fn default_native_build_fingerprint() -> String {
    let Ok(exe) = std::env::current_exe() else {
        return "unknown-exe".to_owned();
    };
    let meta = fs::metadata(&exe).ok();
    let size = meta.as_ref().map_or(0, fs::Metadata::len);
    let mtime = meta
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or((0, 0), |d| (d.as_secs(), d.subsec_nanos()));
    format!("{}:{size}:{}.{:09}", exe.display(), mtime.0, mtime.1)
}

/// Resolves the live installed desktop target path and [`SwapTargetKind`] from `explicit_target`
/// or `std::env::current_exe()`:
/// - `$APPIMAGE` env var (on Linux) -> [`SwapTargetKind::LinuxAppImage`]
/// - Enclosing macOS `*.app` bundle -> [`SwapTargetKind::MacOsAppBundle`]
/// - App-owned directory containing a valid `.nv-install-root` [`InstallRootDescriptor`](crate::native::InstallRootDescriptor)
///   (and NOT a shared/system directory) -> [`SwapTargetKind::LinuxInstallDir`] (Unix) /
///   [`SwapTargetKind::WindowsStagedDir`] (Windows)
/// - Standalone executable file -> [`SwapTargetKind::SingleBinary`]
#[must_use]
pub fn resolve_installed_target(explicit_target: Option<&Path>) -> Option<(PathBuf, SwapTargetKind)> {
    resolve_installed_target_for_app(explicit_target, None)
}

/// Like [`resolve_installed_target`], verifying `.nv-install-root`'s `app_id` against
/// `expected_app_id` when resolving whole-directory install roots.
#[must_use]
pub fn resolve_installed_target_for_app(
    explicit_target: Option<&Path>,
    expected_app_id: Option<&str>,
) -> Option<(PathBuf, SwapTargetKind)> {
    #[cfg(target_os = "linux")]
    let appimage_env = std::env::var("APPIMAGE").ok();
    #[cfg(not(target_os = "linux"))]
    let appimage_env: Option<String> = None;

    resolve_installed_target_for_os_and_app(
        explicit_target,
        std::env::current_exe().ok().as_deref(),
        appimage_env.as_deref(),
        cfg!(target_os = "windows"),
        expected_app_id,
    )
}

/// Pure testable target resolver behind [`resolve_installed_target`].
#[must_use]
pub fn resolve_installed_target_with(
    explicit_target: Option<&Path>,
    current_exe: Option<&Path>,
    appimage_env: Option<&str>,
) -> Option<(PathBuf, SwapTargetKind)> {
    resolve_installed_target_for_os(
        explicit_target,
        current_exe,
        appimage_env,
        cfg!(target_os = "windows"),
    )
}

/// Pure OS-parameterized target resolver enabling deterministic cross-platform tests for
/// Windows, Linux, and macOS install layouts.
#[must_use]
pub fn resolve_installed_target_for_os(
    explicit_target: Option<&Path>,
    current_exe: Option<&Path>,
    appimage_env: Option<&str>,
    is_windows: bool,
) -> Option<(PathBuf, SwapTargetKind)> {
    resolve_installed_target_for_os_and_app(
        explicit_target,
        current_exe,
        appimage_env,
        is_windows,
        None,
    )
}

/// Pure OS + `expected_app_id` target resolver.
#[must_use]
pub fn resolve_installed_target_for_os_and_app(
    explicit_target: Option<&Path>,
    current_exe: Option<&Path>,
    appimage_env: Option<&str>,
    is_windows: bool,
    expected_app_id: Option<&str>,
) -> Option<(PathBuf, SwapTargetKind)> {
    let dir_kind = if is_windows {
        SwapTargetKind::WindowsStagedDir
    } else {
        SwapTargetKind::LinuxInstallDir
    };

    if let Some(explicit) = explicit_target {
        if let Some(app_bundle) = find_enclosing_macos_app_bundle(explicit) {
            return Some((app_bundle, SwapTargetKind::MacOsAppBundle));
        }
        if explicit
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("appimage"))
        {
            return Some((explicit.to_path_buf(), SwapTargetKind::LinuxAppImage));
        }
        if explicit.is_dir() {
            return Some((explicit.to_path_buf(), dir_kind));
        }
        return Some((explicit.to_path_buf(), SwapTargetKind::SingleBinary));
    }

    if let Some(ai) = appimage_env.map(str::trim).filter(|s| !s.is_empty()) {
        return Some((PathBuf::from(ai), SwapTargetKind::LinuxAppImage));
    }

    let exe = current_exe?;
    if let Some(app_bundle) = find_enclosing_macos_app_bundle(exe) {
        return Some((app_bundle, SwapTargetKind::MacOsAppBundle));
    }
    if exe
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("appimage"))
    {
        return Some((exe.to_path_buf(), SwapTargetKind::LinuxAppImage));
    }
    if let Some(parent) = exe.parent()
        && is_verified_app_owned_install_root(parent, expected_app_id)
    {
        let inferred_windows = is_windows
            || exe
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"));
        return Some((
            parent.to_path_buf(),
            if inferred_windows {
                SwapTargetKind::WindowsStagedDir
            } else {
                SwapTargetKind::LinuxInstallDir
            },
        ));
    }
    Some((exe.to_path_buf(), SwapTargetKind::SingleBinary))
}

fn find_enclosing_macos_app_bundle(path: &Path) -> Option<PathBuf> {
    if path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
    {
        return Some(path.to_path_buf());
    }
    let mut cur = path.parent();
    while let Some(dir) = cur {
        if dir
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
        {
            return Some(dir.to_path_buf());
        }
        cur = dir.parent();
    }
    None
}

/// Resolves the `.nvdelta` base file path for [`DefaultPayloadStager`]:
/// 1. `<data_dir>/native_base/installed.archive` when present (matches archived `.tar.zst` / `.zip`
///    releases across `.app`, `LinuxInstallDir`, and `WindowsStagedDir`).
/// 2. Live target file (or `current_exe()`) ONLY for single-file layouts (`SingleBinary`,
///    `LinuxAppImage`, `LinuxAppImageOrBinary`).
/// 3. `None` for directory/bundle layouts lacking an `installed.archive` yet.
#[must_use]
pub fn resolve_delta_base_path(
    data_dir: &Path,
    resolved_target: Option<&(PathBuf, SwapTargetKind)>,
) -> Option<PathBuf> {
    let installed_archive = data_dir
        .join(NATIVE_BASE_SUBDIR)
        .join(INSTALLED_ARCHIVE_FILENAME);
    if installed_archive.is_file() {
        return Some(installed_archive);
    }
    match resolved_target {
        Some((
            path,
            SwapTargetKind::SingleBinary
            | SwapTargetKind::LinuxAppImage
            | SwapTargetKind::LinuxAppImageOrBinary,
        )) => Some(path.clone()),
        Some(_) => None,
        None => std::env::current_exe().ok().filter(|p| p.is_file()),
    }
}

/// Shared production factory used by BOTH `runtime_service.rs` and `cdylib_exports.rs`.
pub fn build_production_engine() -> Result<Arc<DirectUpdaterEngine>, UpdaterError> {
    let config = UpdaterRuntimeConfig::discover()?.ok_or_else(|| {
        UpdaterError::InvalidConfig(format!(
            "no `{UPDATER_CONFIG_FILENAME}` found (set `{UPDATER_CONFIG_PATH_ENV}` or bundle next to executable)"
        ))
    })?;
    build_production_engine_from_config(config)
}

/// Builds a production [`DirectUpdaterEngine`] from an explicit [`UpdaterRuntimeConfig`] using
/// [`HttpFeedFetcher`].
pub fn build_production_engine_from_config(
    config: UpdaterRuntimeConfig,
) -> Result<Arc<DirectUpdaterEngine>, UpdaterError> {
    let fetcher: Arc<dyn FeedFetcher> = Arc::new(HttpFeedFetcher::new());
    build_production_engine_from_config_with_fetcher(config, fetcher)
}

/// Builds a production [`DirectUpdaterEngine`] from an explicit [`UpdaterRuntimeConfig`] and
/// injected [`FeedFetcher`].
pub fn build_production_engine_from_config_with_fetcher(
    config: UpdaterRuntimeConfig,
    fetcher: Arc<dyn FeedFetcher>,
) -> Result<Arc<DirectUpdaterEngine>, UpdaterError> {
    let origin = detect_install_origin(&SystemOriginProbe);
    build_production_engine_for_origin(config, fetcher, origin)
}

/// Builds a production [`DirectUpdaterEngine`] with an explicit [`InstallOrigin`] (enabling
/// deterministic tests of store-managed vs standalone provider registration).
pub fn build_production_engine_for_origin(
    config: UpdaterRuntimeConfig,
    fetcher: Arc<dyn FeedFetcher>,
    origin: InstallOrigin,
) -> Result<Arc<DirectUpdaterEngine>, UpdaterError> {
    config.validate_for_origin(origin)?;
    publish_runtime_store_hints(
        config.app_store_id.as_deref(),
        config.msix_appinstaller_uri.as_deref(),
    );

    let scope = resolve_canonical_ota_scope(&config)?;
    fs::create_dir_all(&scope.data_dir)?;
    let staging_dir = scope.data_dir.join("staging");
    let swap_state_dir = scope.data_dir.join("swap");

    let mut effective_native_version = config.native_version.clone();
    let mut effective_native_sequence = config.native_sequence;
    let mut effective_native_sha = config.native_artifact_sha256.clone();

    let resolved_target =
        resolve_installed_target_for_app(config.target_path.as_deref(), Some(&config.app_id));

    let mut desktop_applier_opt = None;
    if let Some((ref target_path, target_kind)) = resolved_target {
        let swapper = DesktopSwapper::new(&swap_state_dir, Box::new(OsSwapVerifier));
        let desktop_applier = DesktopSwapApplier::new(
            swapper,
            target_path,
            target_kind,
            effective_native_version.clone(),
        )
        .with_data_dir(&scope.data_dir)
        .with_expected_app_id(&config.app_id);

        // Reconcile any pending native swap journal BEFORE initializing OTA slots or engine
        // identity, and reload config from the restored installation on rollback!
        match desktop_applier.reconcile_startup()? {
            SwapReconcileResult::RolledBack {
                restored_version, ..
            } => {
                if let Some(restored_cfg) =
                    load_restored_install_config(target_path, target_kind)
                {
                    effective_native_version = restored_cfg.native_version;
                    effective_native_sequence = restored_cfg.native_sequence;
                    effective_native_sha = restored_cfg.native_artifact_sha256;
                } else {
                    effective_native_version = restored_version;
                    effective_native_sequence = 0;
                    effective_native_sha = None;
                }
                desktop_applier.set_current_version(&effective_native_version);
            }
            SwapReconcileResult::ConfirmedHealthy { version } => {
                effective_native_version = version;
                desktop_applier.set_current_version(&effective_native_version);
            }
            SwapReconcileResult::Clean
            | SwapReconcileResult::NotReplacementProcess
            | SwapReconcileResult::AwaitingHealth { .. } => {}
        }
        desktop_applier_opt = Some(Arc::new(desktop_applier));
    }

    if let Some(saved) = load_native_state(&scope.data_dir)?
        && saved.native_version == effective_native_version
    {
        if saved.native_sequence > effective_native_sequence {
            effective_native_sequence = saved.native_sequence;
        }
        if effective_native_sha.is_none() {
            effective_native_sha = saved.native_artifact_sha256;
        }
    }

    let install_id = load_or_create_install_id(&scope.data_dir)?;
    let abi_info = production_host_abi_info(config.effective_host_modules());
    let preferred_native_format = resolved_target.as_ref().and_then(|(_, kind)| {
        matches!(
            kind,
            SwapTargetKind::LinuxAppImage | SwapTargetKind::LinuxAppImageOrBinary
        )
        .then_some(PayloadFormat::AppImage)
    });

    let mut builder = UpdaterRouter::builder()
        .with_origin(origin)
        .with_abi_info(abi_info)
        .with_channel(config.channel.clone())
        .with_install_id(install_id);

    if config.enabled {
        let store_managed = is_store_origin(origin);
        if store_managed {
            builder = builder.with_provider(Arc::new(PlatformStoreProvider::new(
                config.app_store_id.clone(),
                config.msix_appinstaller_uri.clone(),
            )));
        }
        for (idx, url) in config.ota_endpoints.iter().enumerate() {
            builder = builder.with_provider(Arc::new(NvManifestProvider::new(
                format!("nv-ota-{idx}"),
                NvManifestMode::Ota,
                url.clone(),
                config.pubkeys.clone(),
                Arc::clone(&fetcher),
            )));
        }
        // Never register standalone native binary / Sparkle feed providers on store-managed installs.
        if !store_managed {
            for (idx, url) in config.endpoints.iter().enumerate() {
                builder = builder.with_provider(Arc::new(
                    NvManifestProvider::new(
                        format!("nv-native-{idx}"),
                        NvManifestMode::Native,
                        url.clone(),
                        config.pubkeys.clone(),
                        Arc::clone(&fetcher),
                    )
                    .with_preferred_format(preferred_native_format),
                ));
            }
            if config.sparkle.enabled
                && let Some(ref appcast_url) = config.sparkle.appcast_url
            {
                builder = builder.with_provider(Arc::new(
                    SparkleAppcastProvider::new(
                        "sparkle-appcast",
                        appcast_url.clone(),
                        Arc::clone(&fetcher),
                    )
                    .with_trusted_keys(config.pubkeys.clone()),
                ));
            }
        }
    }

    let delta_base_path = resolve_delta_base_path(&scope.data_dir, resolved_target.as_ref());
    let stager = DefaultPayloadStager::new(Arc::clone(&fetcher), config.pubkeys.clone())
        .with_data_dir(&scope.data_dir)
        .with_delta_base_path(delta_base_path)
        .with_target_kind(resolved_target.as_ref().map(|(_, k)| *k))
        .with_delta_enabled(config.delta);
    builder = builder.with_stager(Arc::new(stager));

    #[cfg(feature = "ota")]
    let shared_ota_manager = {
        let mgr = OtaSlotManager::open_scoped(
            &scope.data_dir,
            &scope.app_id,
            &scope.ota_channel,
            &effective_native_version,
            effective_native_sequence,
            effective_native_sha.clone(),
            &scope.native_fingerprint,
        )?;
        let shared = Arc::new(Mutex::new(mgr));
        builder = builder.with_applier(Arc::new(OtaSlotApplier::new(Arc::clone(&shared))));
        shared
    };

    if let Some(desktop_applier) = desktop_applier_opt {
        builder = builder.with_applier(desktop_applier);
    }
    builder = builder.with_applier(Arc::new(PlatformBridgeApplier));

    let router = Arc::new(builder.build());
    let engine = DirectUpdaterEngine::new(router, staging_dir, effective_native_version.clone())
        .with_data_dir(&scope.data_dir)
        .with_native_identity(NativeReleaseIdentity {
            app_id: config.app_id,
            channel: config.channel,
            ota_channel: Some(scope.ota_channel),
            native_version: effective_native_version,
            native_sequence: effective_native_sequence,
            native_artifact_sha256: effective_native_sha,
        });
    #[cfg(feature = "ota")]
    let engine = engine.with_shared_ota_slot_manager(shared_ota_manager);

    Ok(Arc::new(engine))
}

fn load_restored_install_config(
    target_path: &Path,
    target_kind: SwapTargetKind,
) -> Option<UpdaterRuntimeConfig> {
    let candidates: Vec<PathBuf> = match target_kind {
        SwapTargetKind::MacOsAppBundle => vec![
            target_path
                .join("Contents")
                .join("Resources")
                .join(UPDATER_CONFIG_FILENAME),
            target_path.join(UPDATER_CONFIG_FILENAME),
        ],
        SwapTargetKind::LinuxInstallDir | SwapTargetKind::WindowsStagedDir => {
            vec![target_path.join(UPDATER_CONFIG_FILENAME)]
        }
        SwapTargetKind::LinuxAppImage
        | SwapTargetKind::LinuxAppImageOrBinary
        | SwapTargetKind::SingleBinary => target_path
            .parent()
            .map(|p| vec![p.join(UPDATER_CONFIG_FILENAME)])
            .unwrap_or_default(),
    };
    for candidate in candidates {
        if candidate.is_file()
            && let Ok(cfg) = UpdaterRuntimeConfig::from_file(&candidate)
        {
            return Some(cfg);
        }
    }
    None
}

/// Infallible wrapper around [`build_production_engine`] for C-ABI/runtime registration entry
/// points: returns a live production engine when config is valid, or an engine in `Failed` state
/// that explicitly surfaces the [`UpdaterError::InvalidConfig`] on `check` (never silently
/// reporting `UpToDate`).
#[must_use]
pub fn build_production_engine_or_failed() -> Arc<DirectUpdaterEngine> {
    match build_production_engine() {
        Ok(engine) => engine,
        Err(err) => {
            let router = Arc::new(
                UpdaterRouter::builder()
                    .with_origin(detect_install_origin(&SystemOriginProbe))
                    .with_abi_info(production_host_abi_info(vec!["updater".to_owned()]))
                    .build(),
            );
            Arc::new(DirectUpdaterEngine::from_config_error(router, err))
        }
    }
}
