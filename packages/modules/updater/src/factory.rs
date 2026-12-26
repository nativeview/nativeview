//! Shared production engine factory ([`build_production_engine`]) used by BOTH
//! `runtime_service.rs` and `cdylib_exports.rs`, plus persistent random UUID `install_id`
//! generation and real [`HostAbiInfo`] construction.

use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::sync::Arc;
#[cfg(feature = "ota")]
use std::sync::Mutex;

use nativeview_abi::{NV_ABI_VERSION, NV_GUEST_ABI_VERSION};
use nativeview_tables::tables::core_tables_schema_hash;
use ring::rand::{SecureRandom, SystemRandom};

use crate::config::{UPDATER_CONFIG_FILENAME, UPDATER_CONFIG_PATH_ENV, UpdaterRuntimeConfig};
use crate::direct::{DirectUpdaterEngine, NativeReleaseIdentity};
use crate::error::UpdaterError;
use crate::native::applier::{DesktopSwapApplier, default_swap_target_kind};
use crate::native::bridge::PlatformBridgeApplier;
use crate::native::origin::{SystemOriginProbe, detect_install_origin};
use crate::native::stager::DefaultPayloadStager;
use crate::native::swap::{DesktopSwapper, OsSwapVerifier};
#[cfg(feature = "ota")]
use crate::ota::applier::OtaSlotApplier;
#[cfg(feature = "ota")]
use crate::ota::slots::OtaSlotManager;
use crate::providers::{NvManifestMode, NvManifestProvider, SparkleAppcastProvider};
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
    config.validate()?;

    let data_dir = config.resolved_data_dir()?;
    fs::create_dir_all(&data_dir)?;
    let staging_dir = data_dir.join("staging");
    let swap_state_dir = data_dir.join("swap");

    let install_id = load_or_create_install_id(&data_dir)?;
    let origin = detect_install_origin(&SystemOriginProbe);
    let abi_info = production_host_abi_info(config.installed_modules.clone());
    let fingerprint = config
        .native_build_fingerprint
        .clone()
        .unwrap_or_else(default_native_build_fingerprint);

    let mut builder = UpdaterRouter::builder()
        .with_origin(origin)
        .with_abi_info(abi_info)
        .with_channel(config.channel.clone())
        .with_install_id(install_id);

    if config.enabled {
        for (idx, url) in config.ota_endpoints.iter().enumerate() {
            builder = builder.with_provider(Arc::new(NvManifestProvider::new(
                format!("nv-ota-{idx}"),
                NvManifestMode::Ota,
                url.clone(),
                config.pubkeys.clone(),
                Arc::clone(&fetcher),
            )));
        }
        for (idx, url) in config.endpoints.iter().enumerate() {
            builder = builder.with_provider(Arc::new(NvManifestProvider::new(
                format!("nv-native-{idx}"),
                NvManifestMode::Native,
                url.clone(),
                config.pubkeys.clone(),
                Arc::clone(&fetcher),
            )));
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

    let current_artifact = config
        .target_path
        .clone()
        .or_else(|| std::env::current_exe().ok());
    let stager = DefaultPayloadStager::new(Arc::clone(&fetcher), config.pubkeys.clone())
        .with_current_artifact_path(current_artifact.clone())
        .with_delta_enabled(config.delta);
    builder = builder.with_stager(Arc::new(stager));

    #[cfg(feature = "ota")]
    let shared_ota_manager = {
        let mgr = OtaSlotManager::open_scoped(
            &data_dir,
            &config.app_id,
            &config.channel,
            &config.native_version,
            config.native_sequence,
            config.native_artifact_sha256.clone(),
            &fingerprint,
        )?;
        let shared = Arc::new(Mutex::new(mgr));
        builder = builder.with_applier(Arc::new(OtaSlotApplier::new(Arc::clone(&shared))));
        shared
    };

    if let Some(target_path) = current_artifact {
        let swapper = DesktopSwapper::new(swap_state_dir, Box::new(OsSwapVerifier));
        builder = builder.with_applier(Arc::new(DesktopSwapApplier::new(
            swapper,
            target_path,
            default_swap_target_kind(),
            config.native_version.clone(),
        )));
    }
    builder = builder.with_applier(Arc::new(PlatformBridgeApplier));

    let router = Arc::new(builder.build());
    let engine = DirectUpdaterEngine::new(router, staging_dir, config.native_version.clone())
        .with_native_identity(NativeReleaseIdentity {
            app_id: config.app_id,
            channel: config.channel,
            native_version: config.native_version,
            native_sequence: config.native_sequence,
            native_artifact_sha256: config.native_artifact_sha256,
        });
    #[cfg(feature = "ota")]
    let engine = engine.with_shared_ota_slot_manager(shared_ota_manager);

    Ok(Arc::new(engine))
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
