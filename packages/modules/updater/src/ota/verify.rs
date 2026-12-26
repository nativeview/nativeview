//! OTA slot integrity verification and `NVAM0001` (`nativeview_assets::AssetManifest`)
//! asset validation helpers.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

use nativeview_assets::{ASSET_FLAG_BUNDLED, AssetManifest, AssetManifestEntry};
use nativeview_hash::sha256_bytes;

use crate::crypto::{sha256_hex_bytes, verify_sha256_bytes};
use crate::error::UpdaterError;
use crate::ota::compliance::{validate_ota_asset, validate_ota_rel_path, validate_ota_wasm};
use crate::ota::state::{SlotId, SlotMetadata};
use crate::policy::MAX_OTA_ASSET_BYTES;

pub(super) const COMPLETE_SENTINEL: &str = ".complete";
pub(super) const WASM_FILENAME: &str = "app.wasm";
pub(super) const ASSETS_MANIFEST_FILENAME: &str = "assets.nvmanifest";
pub(super) const ASSETS_SUBDIR: &str = "assets";

/// Verifies `.complete`, `app.wasm` compliance + SHA-256, and (when present) authenticates
/// `slots/{a,b}/assets.nvmanifest` (`NVAM0001`), aggregate size `<= MAX_OTA_ASSET_BYTES`,
/// and every declared asset file on disk against its manifest digest and size.
pub(super) fn verify_slot_dir_integrity(
    slot: SlotId,
    dir: &Path,
    meta: Option<&SlotMetadata>,
) -> Result<(), UpdaterError> {
    if !dir.join(COMPLETE_SENTINEL).is_file() {
        return Err(UpdaterError::StateError(format!(
            "slot `{}` missing .complete sentinel",
            slot.as_str()
        )));
    }
    let meta = meta.ok_or_else(|| {
        UpdaterError::StateError(format!("slot `{}` missing metadata", slot.as_str()))
    })?;
    let wasm_bytes = fs::read(dir.join(WASM_FILENAME))?;
    validate_ota_wasm(&wasm_bytes)?;
    verify_sha256_bytes(&wasm_bytes, &meta.wasm_sha256)?;

    let assets_root = dir.join(ASSETS_SUBDIR);
    if let Some(ref expected_manifest_sha) = meta.assets_manifest_sha256 {
        let manifest_bytes = fs::read(dir.join(ASSETS_MANIFEST_FILENAME))?;
        verify_sha256_bytes(&manifest_bytes, expected_manifest_sha)?;
        let manifest = AssetManifest::decode(&manifest_bytes).map_err(|e| {
            UpdaterError::StateError(format!(
                "slot `{}` has invalid NVAM0001 assets.nvmanifest: {e}",
                slot.as_str()
            ))
        })?;
        let mut declared: HashSet<&str> = HashSet::with_capacity(manifest.entries().len());
        let mut total_bytes = 0u64;
        for entry in manifest.entries() {
            validate_ota_rel_path(&entry.path)?;
            declared.insert(entry.path.as_str());
            total_bytes = total_bytes
                .checked_add(entry.size)
                .ok_or_else(|| UpdaterError::PayloadTooLarge {
                    actual: u64::MAX,
                    max: u64::from(MAX_OTA_ASSET_BYTES),
                })?;
            if total_bytes > u64::from(MAX_OTA_ASSET_BYTES) {
                return Err(UpdaterError::PayloadTooLarge {
                    actual: total_bytes,
                    max: u64::from(MAX_OTA_ASSET_BYTES),
                });
            }
            let bytes = fs::read(assets_root.join(&entry.path))?;
            if bytes.len() as u64 != entry.size {
                return Err(UpdaterError::StateError(format!(
                    "slot `{}` asset `{}` size mismatch: expected {}, got {}",
                    slot.as_str(),
                    entry.path,
                    entry.size,
                    bytes.len()
                )));
            }
            validate_ota_asset(&entry.path, &bytes)?;
            verify_sha256_bytes(&bytes, &entry.sha256_hex())?;
        }
        if assets_root.is_dir() {
            reject_undeclared_files_on_disk(&assets_root, &assets_root, &declared, slot)?;
        }
    } else if assets_root.is_dir() {
        let empty = HashSet::new();
        reject_undeclared_files_on_disk(&assets_root, &assets_root, &empty, slot)?;
    }
    Ok(())
}

fn reject_undeclared_files_on_disk(
    root: &Path,
    dir: &Path,
    declared: &HashSet<&str>,
    slot: SlotId,
) -> Result<(), UpdaterError> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            reject_undeclared_files_on_disk(root, &path, declared, slot)?;
        } else {
            let rel = path
                .strip_prefix(root)
                .map_err(|e| UpdaterError::StateError(format!("strip_prefix failed: {e}")))?;
            let rel_str = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            if !declared.contains(rel_str.as_str()) {
                return Err(UpdaterError::StateError(format!(
                    "slot `{}` contains unauthenticated asset file `{rel_str}` not declared in assets.nvmanifest",
                    slot.as_str()
                )));
            }
        }
    }
    Ok(())
}

/// Validates staged OTA assets against an explicit `NVAM0001` manifest (or synthesizes one when
/// assets are provided directly), enforcing `MAX_OTA_ASSET_BYTES`, compliance, exact sizes, and
/// SHA-256 digests.
pub(super) fn validate_and_prepare_assets(
    assets_manifest_bytes: Option<&[u8]>,
    expected_assets_manifest_sha256: Option<&str>,
    assets: &[(&str, &[u8])],
) -> Result<(Option<Vec<u8>>, Option<String>), UpdaterError> {
    if let Some(manifest_raw) = assets_manifest_bytes {
        if let Some(expected) = expected_assets_manifest_sha256 {
            verify_sha256_bytes(manifest_raw, expected)?;
        }
        let manifest = AssetManifest::decode(manifest_raw).map_err(|e| {
            UpdaterError::InvalidArg(format!("invalid NVAM0001 assets.nvmanifest: {e}"))
        })?;

        let mut provided: HashMap<&str, &[u8]> = HashMap::with_capacity(assets.len());
        for &(rel, bytes) in assets {
            validate_ota_rel_path(rel)?;
            if provided.insert(rel, bytes).is_some() {
                return Err(UpdaterError::InvalidArg(format!(
                    "duplicate OTA asset path `{rel}`"
                )));
            }
        }

        let mut total_bytes = 0u64;
        for entry in manifest.entries() {
            validate_ota_rel_path(&entry.path)?;
            let content = provided.remove(entry.path.as_str()).ok_or_else(|| {
                UpdaterError::NotFound(format!(
                    "missing required OTA asset `{}` declared in assets.nvmanifest",
                    entry.path
                ))
            })?;
            if content.len() as u64 != entry.size {
                return Err(UpdaterError::InvalidArg(format!(
                    "OTA asset `{}` size mismatch: manifest declares {}, got {}",
                    entry.path,
                    entry.size,
                    content.len()
                )));
            }
            total_bytes = total_bytes
                .checked_add(entry.size)
                .ok_or_else(|| UpdaterError::PayloadTooLarge {
                    actual: u64::MAX,
                    max: u64::from(MAX_OTA_ASSET_BYTES),
                })?;
            if total_bytes > u64::from(MAX_OTA_ASSET_BYTES) {
                return Err(UpdaterError::PayloadTooLarge {
                    actual: total_bytes,
                    max: u64::from(MAX_OTA_ASSET_BYTES),
                });
            }
            validate_ota_asset(&entry.path, content)?;
            verify_sha256_bytes(content, &entry.sha256_hex())?;
        }
        if let Some((extra_path, _)) = provided.into_iter().next() {
            return Err(UpdaterError::InvalidArg(format!(
                "undeclared OTA asset `{extra_path}` not present in assets.nvmanifest"
            )));
        }

        let sha = sha256_hex_bytes(manifest_raw);
        return Ok((Some(manifest_raw.to_vec()), Some(sha)));
    }

    if expected_assets_manifest_sha256.is_some() {
        return Err(UpdaterError::InvalidArg(
            "expected_assets_manifest_sha256 provided without assets.nvmanifest bytes".into(),
        ));
    }

    if assets.is_empty() {
        return Ok((None, None));
    }

    let mut entries = Vec::with_capacity(assets.len());
    let mut total_bytes = 0u64;
    for &(rel_path, content) in assets {
        validate_ota_asset(rel_path, content)?;
        let len = content.len() as u64;
        total_bytes = total_bytes
            .checked_add(len)
            .ok_or_else(|| UpdaterError::PayloadTooLarge {
                actual: u64::MAX,
                max: u64::from(MAX_OTA_ASSET_BYTES),
            })?;
        if total_bytes > u64::from(MAX_OTA_ASSET_BYTES) {
            return Err(UpdaterError::PayloadTooLarge {
                actual: total_bytes,
                max: u64::from(MAX_OTA_ASSET_BYTES),
            });
        }
        let entry = AssetManifestEntry::new(
            rel_path,
            sha256_bytes(content),
            len,
            ASSET_FLAG_BUNDLED,
        )
        .map_err(|e| UpdaterError::InvalidArg(format!("invalid OTA asset `{rel_path}`: {e}")))?;
        entries.push(entry);
    }
    let manifest = AssetManifest::new("", entries)
        .map_err(|e| UpdaterError::InvalidArg(format!("failed building NVAM0001 manifest: {e}")))?;
    let encoded = manifest
        .encode()
        .map_err(|e| UpdaterError::StateError(format!("failed encoding NVAM0001 manifest: {e}")))?;
    let sha = sha256_hex_bytes(&encoded);
    Ok((Some(encoded), Some(sha)))
}

pub(super) fn ensure_layout(root: &Path) -> Result<(), UpdaterError> {
    for sub in ["slots/a", "slots/b", "staging", "cwasm"] {
        fs::create_dir_all(root.join(sub))?;
    }
    Ok(())
}

pub(super) fn clear_dir_contents(dir: &Path) -> Result<(), UpdaterError> {
    if !dir.exists() {
        return Ok(());
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            fs::remove_dir_all(path)?;
        } else {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}
