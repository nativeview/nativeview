//! OTA `NVAM0001` asset manifest URL derivation, coverage validation, and staging helpers for
//! `nv release ota`.

use std::fs;
use std::path::Path;

use nativeview_assets::AssetManifest;
use nativeview_hash::hex_lower;

use crate::release::crypto::sha256_file_hex;
use crate::release::layout::{
    ReleaseArtifactRole, ReleasePublicationEntry, ReleasePublicationLayout, ReleasePublicationPlan,
};
use crate::release::sign::sig_path_for;
use crate::release::staging::{
    resolve_staged_local_rel, PublishTier, StagedFileSource, StagedPublicationFile,
};

use super::compliance::{self, validate_ota_rel_path, MAX_OTA_ASSET_BYTES};
use super::OtaManifestOptions;

pub(super) struct PlannedOtaAssets {
    pub assets_url: Option<String>,
    pub assets_sha256: Option<String>,
    pub assets_size_bytes: u64,
    pub audited_asset_count: usize,
    pub staged_files: Vec<StagedPublicationFile>,
}

struct PlannedOtaAssetDest {
    relative_path: String,
    local_rel: String,
    object_key: String,
    public_url: String,
}

fn resolve_ota_asset_destination(
    layout: &ReleasePublicationLayout,
    assets_manifest_url: &str,
    manifest_base_url: &str,
    version: &str,
    sha256: &str,
    rel_path: &str,
    external_assets: bool,
) -> Result<Option<PlannedOtaAssetDest>, String> {
    let trimmed_base = manifest_base_url.trim().trim_end_matches('/');
    let asset_subpath = format!("assets/{sha256}/{rel_path}");
    let expected_url = nativeview_updater::ota::resolve_ota_asset_url(
        assets_manifest_url,
        manifest_base_url,
        rel_path,
        sha256,
    )
    .map_err(|e| format!("failed to derive OTA asset URL for '{rel_path}': {e}"))?;
    if trimmed_base.is_empty() {
        let public_url = layout.artifact_url(&asset_subpath);
        if public_url != expected_url {
            return Err(format!(
                "internal OTA asset URL mismatch for '{rel_path}': planned '{public_url}' != expected '{expected_url}'"
            ));
        }
        let local_rel = if layout.versioned_artifact_dir {
            format!("{version}/{asset_subpath}")
        } else {
            asset_subpath.clone()
        };
        return Ok(Some(PlannedOtaAssetDest {
            relative_path: asset_subpath.clone(),
            local_rel,
            object_key: layout.plan_artifact_object_key(&asset_subpath),
            public_url,
        }));
    }

    let base_prefix = format!("{}/", layout.base_url);
    let Some(rel_under_base) = expected_url.strip_prefix(&base_prefix) else {
        if external_assets {
            return Ok(None);
        }
        return Err(format!(
            "assets.nvmanifest base_url '{trimmed_base}' resolves '{rel_path}' to '{expected_url}', \
             which is outside release base_url '{}' (align AssetManifest::base_url with the release \
             layout, leave it empty, or pass --external-assets)",
            layout.base_url
        ));
    };

    let object_key = if layout.base_url_has_channel_segment && !layout.channel.is_empty() {
        format!("{}/{rel_under_base}", layout.channel)
    } else {
        rel_under_base.to_owned()
    };
    let local_rel = if !layout.base_url_has_channel_segment && layout.include_channel_segment {
        rel_under_base
            .strip_prefix(&layout.channel)
            .and_then(|rest| rest.strip_prefix('/'))
            .unwrap_or(rel_under_base)
            .to_owned()
    } else {
        rel_under_base.to_owned()
    };
    Ok(Some(PlannedOtaAssetDest {
        relative_path: asset_subpath,
        local_rel,
        object_key,
        public_url: expected_url,
    }))
}

pub(super) fn plan_ota_assets(
    opts: &OtaManifestOptions,
    plan_dir: &Path,
    layout: &ReleasePublicationLayout,
    plan: &mut ReleasePublicationPlan,
) -> Result<PlannedOtaAssets, String> {
    let Some(assets_manifest_path) = &opts.assets_manifest_path else {
        let audited_asset_count = match &opts.assets_dir {
            Some(dir) => compliance::audit_ota_assets_dir(dir)?,
            None => 0,
        };
        return Ok(PlannedOtaAssets {
            assets_url: None,
            assets_sha256: None,
            assets_size_bytes: 0,
            audited_asset_count,
            staged_files: Vec::new(),
        });
    };

    if !assets_manifest_path.is_file() {
        return Err(format!(
            "assets.nvmanifest not found: '{}'",
            assets_manifest_path.display()
        ));
    }
    let manifest_bytes = fs::read(assets_manifest_path)
        .map_err(|e| format!("failed to read '{}': {e}", assets_manifest_path.display()))?;
    if manifest_bytes.len() as u64 > MAX_OTA_ASSET_BYTES {
        return Err(format!(
            "assets.nvmanifest ({} bytes) exceeds MAX_OTA_ASSET_BYTES ({MAX_OTA_ASSET_BYTES} bytes)",
            manifest_bytes.len()
        ));
    }
    let decoded = AssetManifest::decode(&manifest_bytes).map_err(|e| {
        format!(
            "invalid NVAM0001 assets.nvmanifest '{}': {e}",
            assets_manifest_path.display()
        )
    })?;
    let mut total_asset_bytes = manifest_bytes.len() as u64;
    for entry in decoded.entries() {
        validate_ota_rel_path(&entry.path)?;
        total_asset_bytes = total_asset_bytes.saturating_add(entry.size);
    }
    if total_asset_bytes > MAX_OTA_ASSET_BYTES {
        return Err(format!(
            "OTA asset pack total size ({total_asset_bytes} bytes) exceeds MAX_OTA_ASSET_BYTES ({MAX_OTA_ASSET_BYTES} bytes)"
        ));
    }
    if !decoded.entries().is_empty() && opts.assets_dir.is_none() && !opts.external_assets {
        return Err(format!(
            "assets.nvmanifest declares {} asset(s), but `--assets-dir` was omitted; \
             pass `--assets-dir <DIR>` to audit and stage OTA asset blobs or pass `--external-assets` \
             if those blobs are hosted externally",
            decoded.entries().len()
        ));
    }

    let (sha, manifest_file_size) =
        sha256_file_hex(assets_manifest_path).map_err(|e| e.to_string())?;
    let fname = assets_manifest_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("assets.nvmanifest");
    let a_url = layout.artifact_url(fname);

    let mut staged_files = Vec::new();
    let audited_asset_count = if let Some(assets_dir) = &opts.assets_dir {
        let audited = compliance::audit_ota_assets_dir_against_manifest(assets_dir, &decoded)?;
        let count = audited.len();
        for asset in audited {
            if let Some(dest) = resolve_ota_asset_destination(
                layout,
                &a_url,
                decoded.base_url(),
                &opts.version,
                &asset.sha256,
                &asset.rel_path,
                opts.external_assets,
            )? {
                plan.upsert_entry(ReleasePublicationEntry {
                    relative_path: dest.relative_path,
                    local_path: Some(dest.local_rel.clone()),
                    object_key: dest.object_key,
                    public_url: dest.public_url,
                    sha256: asset.sha256.clone(),
                    size_bytes: asset.size_bytes,
                    immutable: true,
                    target: None,
                    arch: None,
                    role: ReleaseArtifactRole::ReleaseAsset,
                })?;
                staged_files.push(StagedPublicationFile {
                    dest_path: plan_dir.join(&dest.local_rel),
                    source: StagedFileSource::CopyFrom(asset.source_path),
                    expected_sha: asset.sha256,
                    expected_size: asset.size_bytes,
                    tier: PublishTier::Immutable,
                });
            }
        }
        // Verify 100% of managed `assets.nvmanifest` entries resolve to their exact planned
        // destination BEFORE emitting mutable `ota-manifest.json`.
        for entry in decoded.entries() {
            let expected_sha = hex_lower(&entry.sha256);
            let Some(expected) = resolve_ota_asset_destination(
                layout,
                &a_url,
                decoded.base_url(),
                &opts.version,
                &expected_sha,
                &entry.path,
                opts.external_assets,
            )?
            else {
                continue;
            };
            let accounted = plan.files.iter().any(|p| {
                p.resolved_local_path() == expected.local_rel
                    && p.object_key == expected.object_key
                    && p.public_url == expected.public_url
                    && p.sha256 == expected_sha
                    && p.size_bytes == entry.size
                    && p.immutable
            });
            if !accounted {
                return Err(format!(
                    "OTA asset '{}' ({}) from assets.nvmanifest is missing from release publication plan",
                    entry.path, expected.public_url
                ));
            }
        }
        count
    } else {
        decoded.entries().len()
    };

    let default_manifest_rel = if layout.versioned_artifact_dir {
        format!("{}/{fname}", opts.version)
    } else {
        fname.to_owned()
    };
    let manifest_local_rel =
        resolve_staged_local_rel(plan_dir, assets_manifest_path, &default_manifest_rel);
    plan.upsert_entry(ReleasePublicationEntry {
        relative_path: fname.to_owned(),
        local_path: Some(manifest_local_rel.clone()),
        object_key: layout.plan_artifact_object_key(fname),
        public_url: a_url.clone(),
        sha256: sha.clone(),
        size_bytes: manifest_file_size,
        immutable: true,
        target: None,
        arch: None,
        role: ReleaseArtifactRole::ReleaseAsset,
    })?;
    staged_files.push(StagedPublicationFile {
        dest_path: plan_dir.join(&manifest_local_rel),
        source: StagedFileSource::CopyFrom(assets_manifest_path.clone()),
        expected_sha: sha.clone(),
        expected_size: manifest_file_size,
        tier: PublishTier::Immutable,
    });

    let manifest_sig = sig_path_for(assets_manifest_path);
    if manifest_sig.is_file() {
        let sig_name = format!("{fname}.sig");
        let default_sig_rel = if layout.versioned_artifact_dir {
            format!("{}/{sig_name}", opts.version)
        } else {
            sig_name.clone()
        };
        let sig_local_rel = resolve_staged_local_rel(plan_dir, &manifest_sig, &default_sig_rel);
        let (sig_sha, sig_size) = sha256_file_hex(&manifest_sig).map_err(|e| e.to_string())?;
        plan.upsert_entry(ReleasePublicationEntry {
            relative_path: sig_name.clone(),
            local_path: Some(sig_local_rel.clone()),
            object_key: layout.plan_artifact_object_key(&sig_name),
            public_url: layout.artifact_url(&sig_name),
            sha256: sig_sha.clone(),
            size_bytes: sig_size,
            immutable: true,
            target: None,
            arch: None,
            role: ReleaseArtifactRole::ReleaseAsset,
        })?;
        staged_files.push(StagedPublicationFile {
            dest_path: plan_dir.join(&sig_local_rel),
            source: StagedFileSource::CopyFrom(manifest_sig),
            expected_sha: sig_sha,
            expected_size: sig_size,
            tier: PublishTier::Immutable,
        });
    }

    Ok(PlannedOtaAssets {
        assets_url: Some(a_url),
        assets_sha256: Some(sha),
        assets_size_bytes: total_asset_bytes,
        audited_asset_count,
        staged_files,
    })
}
