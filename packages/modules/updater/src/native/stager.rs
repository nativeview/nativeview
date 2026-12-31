//! Production [`PayloadStager`] supporting streaming HTTP downloads, cooperative cancellation,
//! SHA-256 + Ed25519/Minisign (`Ed`/`ED`) verification, `.nvdelta` reconstruction with automatic
//! fallback to full payload download, and signed OTA `NVAM0001` asset manifest staging.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(feature = "ota")]
use crate::crypto::verify_sha256_bytes;
use crate::crypto::{
    TrustedPublicKey, normalize_hex_lower, sha256_hex_file, stable_id_hex, validate_update_url,
    verify_sha256_file,
};
use crate::error::UpdaterError;
#[cfg(feature = "native")]
use crate::native::delta::{MAX_DELTA_TARGET_BYTES, apply_delta_files};
use crate::native::materialize::materialize_native_payload;
use crate::native::state::encode_native_archive_metadata;
#[cfg(feature = "native")]
use crate::native::state::{INSTALLED_ARCHIVE_FILENAME, NATIVE_BASE_SUBDIR, load_native_state};
use crate::native::swap::SwapTargetKind;
#[cfg(feature = "ota")]
use crate::ota::compliance::{validate_ota_asset, validate_ota_rel_path, validate_ota_wasm};
#[cfg(feature = "ota")]
use crate::ota::resolve_ota_asset_url;
#[cfg(feature = "ota")]
use crate::policy::{MAX_OTA_ASSET_BYTES, MAX_WASM_BYTES};
use crate::providers::tauri::verify_tauri_or_minisign_signature;
use crate::spec::{PayloadFormat, UpdateInfo, UpdateKind};
use crate::spi::{FeedFetcher, PayloadStager, StageProgressFn, StagedPayload};

#[cfg(not(feature = "native"))]
const MAX_NATIVE_STAGE_BYTES: u64 = 512 * 1024 * 1024;
#[cfg(feature = "native")]
const MAX_NATIVE_STAGE_BYTES: u64 = MAX_DELTA_TARGET_BYTES;

/// Production [`PayloadStager`] wired into [`build_production_engine`](crate::config::build_production_engine).
pub struct DefaultPayloadStager {
    fetcher: Arc<dyn FeedFetcher>,
    trusted_keys: Vec<TrustedPublicKey>,
    data_dir: Option<PathBuf>,
    current_artifact_path: Option<PathBuf>,
    preferred_target_kind: Option<SwapTargetKind>,
    enable_delta: bool,
    max_native_bytes: u64,
}

impl DefaultPayloadStager {
    /// Creates a [`DefaultPayloadStager`] backed by `fetcher` and `trusted_keys`.
    #[must_use]
    pub fn new(fetcher: Arc<dyn FeedFetcher>, trusted_keys: Vec<TrustedPublicKey>) -> Self {
        Self {
            fetcher,
            trusted_keys,
            data_dir: None,
            current_artifact_path: None,
            preferred_target_kind: None,
            enable_delta: true,
            max_native_bytes: MAX_NATIVE_STAGE_BYTES,
        }
    }

    /// Configures `<data_dir>` so `<data_dir>/native_base/installed.archive` is resolved
    /// dynamically at `stage()` time (verified against `native_state.json`) even after in-process
    /// confirmation promotes a new release archive.
    #[must_use]
    pub fn with_data_dir(mut self, data_dir: impl Into<PathBuf>) -> Self {
        self.data_dir = Some(data_dir.into());
        self
    }

    /// Sets the local base artifact path used as the reference prefix for `.nvdelta` patches.
    #[must_use]
    pub fn with_current_artifact_path(mut self, path: Option<PathBuf>) -> Self {
        self.current_artifact_path = path;
        self
    }

    /// Alias for [`Self::with_current_artifact_path`] naming the `.nvdelta` base file explicitly.
    #[must_use]
    pub fn with_delta_base_path(self, path: Option<PathBuf>) -> Self {
        self.with_current_artifact_path(path)
    }

    /// Sets the expected desktop swap layout used when materializing archives.
    #[must_use]
    pub fn with_target_kind(mut self, kind: Option<SwapTargetKind>) -> Self {
        self.preferred_target_kind = kind;
        self
    }

    /// Enables or disables `.nvdelta` patch downloads (default `true`).
    #[must_use]
    pub fn with_delta_enabled(mut self, enabled: bool) -> Self {
        self.enable_delta = enabled;
        self
    }

    /// Overrides the maximum native payload size ceiling in bytes.
    #[must_use]
    pub fn with_max_native_bytes(mut self, max_bytes: u64) -> Self {
        self.max_native_bytes = max_bytes;
        self
    }

    #[cfg(feature = "ota")]
    fn stage_ota(
        &self,
        info: &UpdateInfo,
        staging_dir: &Path,
        cancel: &AtomicBool,
        on_progress: &StageProgressFn<'_>,
    ) -> Result<StagedPayload, UpdaterError> {
        validate_update_url("wasm_url", &info.download_url)?;
        let bundle_dir = staging_dir.join(format!("ota_{}", stable_id_hex(&info.update_id)));
        if bundle_dir.exists() {
            fs::remove_dir_all(&bundle_dir)?;
        }
        fs::create_dir_all(bundle_dir.join("assets"))?;

        let wasm_path = bundle_dir.join("app.wasm");
        self.fetcher.download_to_file(
            &info.download_url,
            &wasm_path,
            u64::from(MAX_WASM_BYTES),
            cancel,
            &|dl, total| on_progress(dl, total.or(Some(info.download_size_bytes)), false),
        )?;

        let wasm_bytes = fs::read(&wasm_path)?;
        validate_ota_wasm(&wasm_bytes)?;
        verify_sha256_bytes(&wasm_bytes, &info.sha256_hex)?;

        if let Some(ref assets_url) = info.assets_url {
            validate_update_url("assets_url", assets_url)?;
            let expected_manifest_sha = info.assets_sha256_hex.as_deref().ok_or_else(|| {
                UpdaterError::InvalidArg(
                    "OTA update with `assets_url` requires `assets_sha256_hex`".into(),
                )
            })?;
            let manifest_path = bundle_dir.join("assets.nvmanifest");
            self.fetcher.download_to_file(
                assets_url,
                &manifest_path,
                u64::from(MAX_OTA_ASSET_BYTES),
                cancel,
                &|_, _| {},
            )?;
            let manifest_bytes = fs::read(&manifest_path)?;
            verify_sha256_bytes(&manifest_bytes, expected_manifest_sha)?;

            let manifest = nativeview_assets::AssetManifest::decode(&manifest_bytes).map_err(
                |e| UpdaterError::InvalidArg(format!("invalid NVAM0001 assets.nvmanifest: {e}")),
            )?;
            let mut total_asset_bytes = 0u64;
            for entry in manifest.entries() {
                validate_ota_rel_path(&entry.path)?;
                total_asset_bytes = total_asset_bytes
                    .checked_add(entry.size)
                    .ok_or_else(|| UpdaterError::PayloadTooLarge {
                        actual: u64::MAX,
                        max: u64::from(MAX_OTA_ASSET_BYTES),
                    })?;
                if total_asset_bytes > u64::from(MAX_OTA_ASSET_BYTES) {
                    return Err(UpdaterError::PayloadTooLarge {
                        actual: total_asset_bytes,
                        max: u64::from(MAX_OTA_ASSET_BYTES),
                    });
                }

                let asset_url = resolve_ota_asset_url(
                    assets_url,
                    manifest.base_url(),
                    &entry.path,
                    &entry.sha256_hex(),
                )?;
                let dest = bundle_dir.join("assets").join(&entry.path);
                self.fetcher.download_to_file(
                    &asset_url,
                    &dest,
                    entry.size,
                    cancel,
                    &|_, _| {},
                )?;
                let bytes = fs::read(&dest)?;
                if bytes.len() as u64 != entry.size {
                    return Err(UpdaterError::InvalidArg(format!(
                        "OTA asset `{}` size mismatch: expected {}, got {}",
                        entry.path,
                        entry.size,
                        bytes.len()
                    )));
                }
                validate_ota_asset(&entry.path, &bytes)?;
                verify_sha256_bytes(&bytes, &entry.sha256_hex())?;
            }
        }

        let metadata_json = info.assets_sha256_hex.as_ref().map(|sha| {
            format!("{{\"assets_manifest_sha256\":\"{}\"}}", normalize_hex_lower(sha))
        });

        Ok(StagedPayload {
            update_id: info.update_id.clone(),
            kind: UpdateKind::Ota,
            format: PayloadFormat::RawBinary,
            version: info.version.clone(),
            sequence: info.sequence,
            staged_path: bundle_dir,
            sha256_hex: normalize_hex_lower(&info.sha256_hex),
            used_delta: false,
            metadata_json,
        })
    }

    #[cfg(feature = "native")]
    fn resolve_delta_base_for_stage(&self) -> Option<PathBuf> {
        let mut rejected_archive: Option<PathBuf> = None;
        if let Some(ref data_dir) = self.data_dir {
            let archive = data_dir
                .join(NATIVE_BASE_SUBDIR)
                .join(INSTALLED_ARCHIVE_FILENAME);
            if archive.is_file() {
                match load_native_state(data_dir) {
                    Ok(Some(state)) => match state.native_artifact_sha256 {
                        Some(ref expected_sha)
                            if verify_sha256_file(&archive, expected_sha).is_ok() =>
                        {
                            return Some(archive);
                        }
                        None => return Some(archive),
                        Some(_) => {
                            rejected_archive = Some(archive);
                        }
                    },
                    Ok(None) => return Some(archive),
                    Err(_) => {
                        rejected_archive = Some(archive);
                    }
                }
            }
        }
        let fallback = self.current_artifact_path.as_ref().filter(|p| p.is_file())?;
        // Never fall back to `installed.archive` (especially one just rejected above!).
        if fallback
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n == INSTALLED_ARCHIVE_FILENAME)
        {
            return None;
        }
        if let Some(ref rejected) = rejected_archive {
            let canon_fb = fs::canonicalize(fallback).unwrap_or_else(|_| fallback.clone());
            let canon_rej = fs::canonicalize(rejected).unwrap_or_else(|_| rejected.clone());
            if canon_fb == canon_rej {
                return None;
            }
        }
        Some(fallback.clone())
    }

    fn stage_native(
        &self,
        info: &UpdateInfo,
        staging_dir: &Path,
        cancel: &AtomicBool,
        on_progress: &StageProgressFn<'_>,
    ) -> Result<StagedPayload, UpdaterError> {
        validate_update_url("download_url", &info.download_url)?;
        if info.format.is_installer_only() {
            return Err(UpdaterError::Unsupported(format!(
                "native update `{}` uses installer-only format `{:?}` which cannot be staged for raw desktop swap",
                info.update_id, info.format
            )));
        }
        fs::create_dir_all(staging_dir)?;

        let id_hex = stable_id_hex(&info.update_id);
        let work_dir = staging_dir.join(format!("native_{id_hex}"));
        let dest_path = staging_dir.join(format!("native_{id_hex}.bin"));

        // 1. Attempt `.nvdelta` reconstruction when enabled, advertised, and a verified base exists.
        #[cfg(feature = "native")]
        if self.enable_delta
            && let Some(ref delta_url) = info.delta_url
            && let Some(base_path) = self.resolve_delta_base_for_stage()
        {
            match self.try_stage_delta(
                info,
                delta_url,
                &base_path,
                &dest_path,
                &work_dir,
                staging_dir,
                cancel,
                on_progress,
            ) {
                Ok(staged) => return Ok(staged),
                Err(UpdaterError::Cancelled) => return Err(UpdaterError::Cancelled),
                Err(_) => {
                    // Clean fallback to full payload download.
                    let _ = fs::remove_file(&dest_path);
                    let _ = fs::remove_dir_all(&work_dir);
                }
            }
        }

        if cancel.load(Ordering::Acquire) {
            return Err(UpdaterError::Cancelled);
        }

        // 2. Full native download + verification.
        let total_hint = (info.download_size_bytes > 0).then_some(info.download_size_bytes);
        self.fetcher.download_to_file(
            &info.download_url,
            &dest_path,
            self.max_native_bytes,
            cancel,
            &|dl, total| on_progress(dl, total.or(total_hint), false),
        )?;

        let actual_sha = if !info.sha256_hex.trim().is_empty() {
            verify_sha256_file(&dest_path, &info.sha256_hex)?;
            normalize_hex_lower(&info.sha256_hex)
        } else {
            sha256_hex_file(&dest_path)?
        };

        if let Some(ref sig) = info.signature
            && !self.trusted_keys.is_empty()
        {
            let bytes = fs::read(&dest_path)?;
            verify_tauri_or_minisign_signature(&self.trusted_keys, &bytes, sig)?;
        }

        let effective_format = if info.format == PayloadFormat::Unknown {
            PayloadFormat::infer_from_url(&info.download_url)
        } else {
            info.format
        };
        let materialized = materialize_native_payload(
            &dest_path,
            effective_format,
            &work_dir,
            self.preferred_target_kind,
        )?;
        let staged_sha = if materialized.path != dest_path && materialized.path.is_file() {
            sha256_hex_file(&materialized.path)?
        } else {
            actual_sha
        };

        let archive_metadata = Some(encode_native_archive_metadata(&dest_path));

        Ok(StagedPayload {
            update_id: info.update_id.clone(),
            kind: info.kind,
            format: effective_format,
            version: info.version.clone(),
            sequence: info.sequence,
            staged_path: materialized.path,
            sha256_hex: staged_sha,
            used_delta: false,
            metadata_json: archive_metadata,
        })
    }

    #[cfg(feature = "native")]
    #[allow(clippy::too_many_arguments)]
    fn try_stage_delta(
        &self,
        info: &UpdateInfo,
        delta_url: &str,
        base_path: &Path,
        dest_path: &Path,
        work_dir: &Path,
        staging_dir: &Path,
        cancel: &AtomicBool,
        on_progress: &StageProgressFn<'_>,
    ) -> Result<StagedPayload, UpdaterError> {
        validate_update_url("delta_url", delta_url)?;
        let delta_path =
            staging_dir.join(format!("delta_{}.nvdelta", stable_id_hex(&info.update_id)));

        let result = (|| -> Result<StagedPayload, UpdaterError> {
            self.fetcher.download_to_file(
                delta_url,
                &delta_path,
                self.max_native_bytes,
                cancel,
                &|dl, total| on_progress(dl, total.or(info.delta_size_bytes), true),
            )?;

            if let Some(ref expected_delta_sha) = info.delta_sha256_hex {
                verify_sha256_file(&delta_path, expected_delta_sha)?;
            }
            if let Some(ref delta_sig) = info.delta_signature
                && !self.trusted_keys.is_empty()
            {
                let delta_bytes = fs::read(&delta_path)?;
                verify_tauri_or_minisign_signature(&self.trusted_keys, &delta_bytes, delta_sig)?;
            }
            if cancel.load(Ordering::Acquire) {
                return Err(UpdaterError::Cancelled);
            }

            apply_delta_files(base_path, &delta_path, dest_path)?;

            let actual_sha = if !info.sha256_hex.trim().is_empty() {
                verify_sha256_file(dest_path, &info.sha256_hex)?;
                normalize_hex_lower(&info.sha256_hex)
            } else {
                sha256_hex_file(dest_path)?
            };

            if let Some(ref sig) = info.signature
                && !self.trusted_keys.is_empty()
            {
                let bytes = fs::read(dest_path)?;
                verify_tauri_or_minisign_signature(&self.trusted_keys, &bytes, sig)?;
            }

            let effective_format = if info.format == PayloadFormat::Unknown {
                PayloadFormat::infer_from_url(&info.download_url)
            } else {
                info.format
            };
            let materialized = materialize_native_payload(
                dest_path,
                effective_format,
                work_dir,
                self.preferred_target_kind,
            )?;
            let staged_sha = if materialized.path != dest_path && materialized.path.is_file() {
                sha256_hex_file(&materialized.path)?
            } else {
                actual_sha
            };

            let archive_metadata = Some(encode_native_archive_metadata(dest_path));

            Ok(StagedPayload {
                update_id: info.update_id.clone(),
                kind: info.kind,
                format: effective_format,
                version: info.version.clone(),
                sequence: info.sequence,
                staged_path: materialized.path,
                sha256_hex: staged_sha,
                used_delta: true,
                metadata_json: archive_metadata,
            })
        })();

        let _ = fs::remove_file(&delta_path);
        result
    }
}

impl PayloadStager for DefaultPayloadStager {
    fn id(&self) -> &str {
        "default-payload-stager"
    }

    fn stage(
        &self,
        info: &UpdateInfo,
        staging_dir: &Path,
        cancel: &AtomicBool,
        on_progress: &StageProgressFn<'_>,
    ) -> Result<StagedPayload, UpdaterError> {
        if cancel.load(Ordering::Acquire) {
            return Err(UpdaterError::Cancelled);
        }
        match info.kind {
            UpdateKind::StoreNative | UpdateKind::ExternalManaged | UpdateKind::WebServiceWorker => {
                Ok(StagedPayload {
                    update_id: info.update_id.clone(),
                    kind: info.kind,
                    format: info.format,
                    version: info.version.clone(),
                    sequence: info.sequence,
                    staged_path: PathBuf::from(&info.download_url),
                    sha256_hex: info.sha256_hex.clone(),
                    used_delta: false,
                    metadata_json: None,
                })
            }
            #[cfg(feature = "ota")]
            UpdateKind::Ota => self.stage_ota(info, staging_dir, cancel, on_progress),
            #[cfg(not(feature = "ota"))]
            UpdateKind::Ota => Err(UpdaterError::Unsupported(
                "OTA support disabled (enable the `ota` feature)".into(),
            )),
            UpdateKind::NativeFull | UpdateKind::NativeDelta => {
                self.stage_native(info, staging_dir, cancel, on_progress)
            }
        }
    }
}
