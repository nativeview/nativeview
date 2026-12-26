//! `nv release ota-manifest` — signed WASM + static `NVAM0001` asset OTA manifest emitter with
//! strict App Store / Google Play store-compliance validation.
//!
//! Wire format, limits, store-compliance checks, and signing domain
//! (`OTA_MANIFEST_DOMAIN = b"nativeview-ota-manifest-v1\0"`) match
//! `nativeview_updater::ota::{manifest, compliance}` byte-for-byte.

mod compliance;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use nativeview_abi::{NV_ABI_VERSION, NV_GUEST_ABI_VERSION};
use nativeview_assets::AssetManifest;
use nativeview_hash::{hex_lower, is_sha256_hex};
use semver::Version;
use serde::{Deserialize, Serialize};

use crate::net::EnvLookup;

use super::crypto::{sha256_bytes_hex, sha256_file_hex, OTA_MANIFEST_DOMAIN};
use super::layout::{ReleasePublicationEntry, ReleasePublicationLayout, ReleasePublicationPlan};
use super::manifest::{
    build_signed_envelope_json, normalize_base_url, resolve_notes_input,
    verify_signed_envelope_bytes, DEFAULT_EXPIRES_HOURS, MAX_MANIFEST_BYTES,
};
use super::sign::{resolve_private_key_der, PrivateKeySource};

pub use compliance::{
    detect_native_binary_magic, validate_ota_asset, validate_ota_rel_path, validate_ota_wasm,
    BANNED_NATIVE_EXTENSIONS, MAX_OTA_ASSET_BYTES, MAX_WASM_BYTES,
};

/// Subset of `wasm-guest-meta.json` emitted by `nv build -t wasm-guest`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WasmGuestMeta {
    /// Schema version (`1`).
    pub schema_version: u32,
    /// Required guest WASM ABI version.
    pub guest_abi_version: u32,
    /// Compiled scene table schema hash (hex string `"0x..."`).
    pub table_schema_hash: String,
    /// Relative filename of the compiled `.wasm` guest module.
    pub wasm: String,
    /// Lowercase 64-char SHA-256 hex digest of the `.wasm` file.
    pub sha256: String,
    /// Exact byte size of the `.wasm` file.
    pub size_bytes: u64,
    /// Optional precompressed `.wasm.br` sibling filename.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wasm_br: Option<String>,
    /// Optional byte size of `.wasm.br`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brotli_size_bytes: Option<u64>,
    /// Native host modules required by the guest.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required_modules: Vec<String>,
}

/// Inner JSON payload of `ota-manifest.json` matching `nativeview_updater::ota::manifest::OtaManifest`
/// field-for-field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OtaManifestPayload {
    /// Semantic version of the OTA bundle.
    pub version: String,
    /// Monotonic anti-downgrade sequence number.
    pub sequence: u64,
    /// Unix epoch expiration timestamp in seconds.
    pub expires_at: u64,
    /// Optional publication timestamp in Unix seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published_at: Option<u64>,
    /// Optional release channel (e.g. `"stable"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    /// Optional human-readable release notes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    /// Whether this OTA release is mandatory.
    pub mandatory: bool,
    /// Staged rollout percentage (`0..=100`).
    pub rollout_percent: u8,
    /// Required core `NV_ABI_VERSION`.
    pub nv_abi_version: u32,
    /// Required guest WASM ABI version.
    pub guest_abi_version: u32,
    /// Optional compiled scene table schema hash (`"0x..."` hex string).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table_schema_hash: Option<String>,
    /// Minimum native host SemVer required to execute this OTA bundle.
    pub min_native_version: String,
    /// Optional maximum native host SemVer supported by this OTA bundle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_native_version: Option<String>,
    /// Native modules that must be linked into the host binary.
    pub required_modules: Vec<String>,
    /// Download URL of the signed WASM guest module.
    pub wasm_url: String,
    /// Expected lowercase 64-char SHA-256 hex digest of the WASM guest module.
    pub wasm_sha256: String,
    /// Byte size of the WASM guest module (`<= MAX_WASM_BYTES`).
    pub wasm_size_bytes: u64,
    /// Optional download URL of the static `NVAM0001` asset manifest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assets_url: Option<String>,
    /// Optional expected lowercase 64-char SHA-256 hex digest of `assets.nvmanifest`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assets_sha256: Option<String>,
    /// Byte size of the static asset bundle (`<= MAX_OTA_ASSET_BYTES`, `0` when omitted).
    pub assets_size_bytes: u64,
    /// Optional App Store / Play Store fallback URL on ABI mismatch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_store_url: Option<String>,
}

/// Options for [`run_ota_manifest`].
#[derive(Debug, Clone)]
pub struct OtaManifestOptions {
    /// Path to `wasm-guest-meta.json` produced by `nv build -t wasm-guest`.
    pub guest_meta_path: PathBuf,
    /// Optional explicit path to `.wasm` (defaults to sibling `<meta.wasm>`).
    pub wasm_path: Option<PathBuf>,
    /// Optional path to binary `assets.nvmanifest` (`NVAM0001`).
    pub assets_manifest_path: Option<PathBuf>,
    /// Optional directory containing static OTA assets to audit for store compliance.
    pub assets_dir: Option<PathBuf>,
    /// OTA SemVer version string.
    pub version: String,
    /// Monotonic anti-downgrade sequence number (`> 0`).
    pub sequence: u64,
    /// Release channel (defaults to `"stable"`).
    pub channel: Option<String>,
    /// Public HTTPS base URL where `.wasm` and `assets.nvmanifest` are hosted.
    pub base_url: String,
    /// Minimum native host SemVer required by this OTA bundle.
    pub min_native_version: String,
    /// Optional maximum native host SemVer supported by this OTA bundle.
    pub max_native_version: Option<String>,
    /// Optional core `NV_ABI_VERSION` override (defaults to `nativeview_abi::NV_ABI_VERSION`).
    pub nv_abi_version: Option<u32>,
    /// Optional guest ABI version override (defaults to `wasm-guest-meta.json` or `NV_GUEST_ABI_VERSION`).
    pub guest_abi_version: Option<u32>,
    /// Extra required native modules merged with `wasm-guest-meta.json`.
    pub extra_required_modules: Vec<String>,
    /// Inline release notes or `@<path>` file reference.
    pub notes: Option<String>,
    /// Whether this OTA update is mandatory.
    pub mandatory: bool,
    /// Staged rollout percentage (`0..=100`, default `100`).
    pub rollout_percent: u8,
    /// Expiration horizon in hours from `published_at` (default `168`).
    pub expires_hours: u64,
    /// Optional explicit publication Unix timestamp in seconds (defaults to now).
    pub published_at: Option<u64>,
    /// Optional App Store / Play Store URL for automatic ABI-mismatch fallback.
    pub fallback_store_url: Option<String>,
    /// Optional explicit `key_id` for multi-key rotation.
    pub key_id: Option<String>,
    /// Ed25519 private signing key (required for signed `ota-manifest.json`; optional for unsigned preview).
    pub private_key: Option<PrivateKeySource>,
    /// Destination path for `ota-manifest.json`.
    pub out: PathBuf,
    /// Preview manifest generation and compliance checks without writing to disk.
    pub dry_run: bool,
}

/// Structured summary returned by [`run_ota_manifest`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtaManifestReport {
    /// Destination path for `ota-manifest.json`.
    pub manifest_path: PathBuf,
    /// Exact UTF-8 JSON content emitted (or planned under `dry_run`).
    pub manifest_json: String,
    /// Inner OTA manifest payload.
    pub payload: OtaManifestPayload,
    /// Whether `ota-manifest.json` was cryptographically signed over `OTA_MANIFEST_DOMAIN`.
    pub signed: bool,
    /// Key identifier recorded in the envelope when signed.
    pub key_id: Option<String>,
    /// Number of asset entries validated for store compliance.
    pub audited_asset_count: usize,
    /// Whether `.wasm.br` precompressed sidecar was detected alongside `.wasm`.
    pub has_brotli_sidecar: bool,
    /// Whether `dry_run` suppressed filesystem writes.
    pub dry_run: bool,
}

/// Verifies a signed `ota-manifest.json` envelope over [`OTA_MANIFEST_DOMAIN`] and checks expiry.
pub fn verify_ota_manifest_bytes(
    raw: &[u8],
    trusted_keys: &[(String, String)],
    now_unix_s: u64,
) -> Result<OtaManifestPayload, String> {
    let payload_bytes = verify_signed_envelope_bytes(raw, OTA_MANIFEST_DOMAIN, trusted_keys)?;
    let payload: OtaManifestPayload = serde_json::from_slice(&payload_bytes)
        .map_err(|e| format!("invalid OTA manifest payload JSON: {e}"))?;
    if now_unix_s > payload.expires_at {
        return Err(format!(
            "OTA manifest expired at {} (now {})",
            payload.expires_at, now_unix_s
        ));
    }
    if payload.wasm_size_bytes > MAX_WASM_BYTES {
        return Err(format!(
            "OTA manifest wasm_size_bytes {} exceeds limit {MAX_WASM_BYTES}",
            payload.wasm_size_bytes
        ));
    }
    if payload.assets_size_bytes > MAX_OTA_ASSET_BYTES {
        return Err(format!(
            "OTA manifest assets_size_bytes {} exceeds limit {MAX_OTA_ASSET_BYTES}",
            payload.assets_size_bytes
        ));
    }
    Ok(payload)
}

/// Validates `wasm-guest-meta.json`, `.wasm`, optional `assets.nvmanifest` / `assets_dir`, and
/// emits a signed `ota-manifest.json`.
pub fn run_ota_manifest(
    opts: &OtaManifestOptions,
    env: &dyn EnvLookup,
) -> Result<OtaManifestReport, String> {
    if opts.sequence == 0 {
        return Err("OTA manifest `sequence` must be >= 1".to_owned());
    }
    if opts.rollout_percent > 100 {
        return Err(format!(
            "rollout_percent {} must be in range 0..=100",
            opts.rollout_percent
        ));
    }
    let expires_hours =
        if opts.expires_hours == 0 { DEFAULT_EXPIRES_HOURS } else { opts.expires_hours };
    let channel = opts.channel.clone().unwrap_or_else(|| "stable".to_owned());
    let layout = ReleasePublicationLayout::from_base_url(&opts.base_url, &channel, &opts.version)?;
    Version::parse(&opts.version)
        .map_err(|e| format!("invalid OTA SemVer version '{}': {e}", opts.version))?;
    let min_ver = Version::parse(&opts.min_native_version)
        .map_err(|e| format!("invalid min_native_version '{}': {e}", opts.min_native_version))?;
    if let Some(max_raw) = &opts.max_native_version {
        let max_ver = Version::parse(max_raw)
            .map_err(|e| format!("invalid max_native_version '{max_raw}': {e}"))?;
        if max_ver < min_ver {
            return Err(format!(
                "max_native_version '{max_raw}' is lower than min_native_version '{}'",
                opts.min_native_version
            ));
        }
    }
    if let Some(store_url) = &opts.fallback_store_url {
        let _ = normalize_base_url(store_url)
            .map_err(|_| format!("fallback_store_url must be http(s):// (got '{store_url}')"))?;
    }

    let meta_raw = fs::read_to_string(&opts.guest_meta_path)
        .map_err(|e| format!("failed to read '{}': {e}", opts.guest_meta_path.display()))?;
    let meta: WasmGuestMeta = serde_json::from_str(&meta_raw)
        .map_err(|e| format!("invalid wasm-guest-meta.json '{}': {e}", opts.guest_meta_path.display()))?;
    if meta.schema_version != 1 {
        return Err(format!(
            "unsupported wasm-guest-meta schema_version {} (expected 1)",
            meta.schema_version
        ));
    }
    let meta_dir = opts.guest_meta_path.parent().unwrap_or_else(|| Path::new("."));
    let wasm_path = opts.wasm_path.clone().unwrap_or_else(|| meta_dir.join(&meta.wasm));
    if !wasm_path.is_file() {
        return Err(format!("OTA WASM binary not found: '{}'", wasm_path.display()));
    }
    let wasm_filename = wasm_path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| format!("non-UTF-8 WASM filename '{}'", wasm_path.display()))?;
    validate_ota_rel_path(wasm_filename)?;

    let wasm_bytes = fs::read(&wasm_path)
        .map_err(|e| format!("failed to read WASM '{}': {e}", wasm_path.display()))?;
    validate_ota_wasm(&wasm_bytes)?;
    let (actual_wasm_sha, actual_wasm_size) =
        sha256_file_hex(&wasm_path).map_err(|e| e.to_string())?;
    let meta_sha: String = meta.sha256.chars().map(|c| c.to_ascii_lowercase()).collect();
    if !is_sha256_hex(&meta_sha)
        || actual_wasm_sha != meta_sha
        || actual_wasm_size != meta.size_bytes
    {
        return Err(format!(
            "wasm-guest-meta.json is stale for '{}': meta says sha256={meta_sha} size={}, disk has sha256={actual_wasm_sha} size={actual_wasm_size}",
            wasm_path.display(),
            meta.size_bytes
        ));
    }

    let has_brotli_sidecar = meta
        .wasm_br
        .as_deref()
        .map(|br| meta_dir.join(br).is_file())
        .unwrap_or_else(|| {
            let mut os = wasm_path.as_os_str().to_os_string();
            os.push(".br");
            PathBuf::from(os).is_file()
        });

    let mut audited_asset_count = 0usize;
    let mut staged_asset_copies: Vec<(PathBuf, String, String, u64)> = Vec::new();
    let mut plan = ReleasePublicationPlan::new("", &channel, &opts.version, &layout);
    let wasm_url = layout.artifact_url(wasm_filename);
    plan.upsert_entry(ReleasePublicationEntry {
        relative_path: wasm_filename.to_owned(),
        local_path: Some(wasm_filename.to_owned()),
        object_key: layout.plan_artifact_object_key(wasm_filename),
        public_url: wasm_url.clone(),
        sha256: actual_wasm_sha.clone(),
        size_bytes: actual_wasm_size,
        immutable: true,
    })?;

    let (assets_url, assets_sha256, assets_size_bytes) =
        if let Some(assets_manifest_path) = &opts.assets_manifest_path {
            if !assets_manifest_path.is_file() {
                return Err(format!(
                    "assets.nvmanifest not found: '{}'",
                    assets_manifest_path.display()
                ));
            }
            let manifest_bytes = fs::read(assets_manifest_path).map_err(|e| {
                format!("failed to read '{}': {e}", assets_manifest_path.display())
            })?;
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
            if let Some(assets_dir) = &opts.assets_dir {
                let audited =
                    compliance::audit_ota_assets_dir_against_manifest(assets_dir, &decoded)?;
                audited_asset_count = audited.len();
                for asset in audited {
                    let asset_subpath = format!("assets/{}/{}", asset.sha256, asset.rel_path);
                    let local_rel = format!("{}/{asset_subpath}", opts.version);
                    let object_key = layout.plan_artifact_object_key(&asset_subpath);
                    let public_url = layout.artifact_url(&asset_subpath);
                    plan.upsert_entry(ReleasePublicationEntry {
                        relative_path: asset_subpath.clone(),
                        local_path: Some(local_rel.clone()),
                        object_key,
                        public_url,
                        sha256: asset.sha256.clone(),
                        size_bytes: asset.size_bytes,
                        immutable: true,
                    })?;
                    staged_asset_copies.push((
                        asset.source_path,
                        local_rel,
                        asset.sha256,
                        asset.size_bytes,
                    ));
                }
                // Verify 100% of `assets.nvmanifest` entries are accounted for in `plan` BEFORE
                // emitting mutable `ota-manifest.json`.
                for entry in decoded.entries() {
                    let expected_sha = hex_lower(&entry.sha256);
                    let expected_rel =
                        format!("{}/assets/{expected_sha}/{}", opts.version, entry.path);
                    let accounted = plan.files.iter().any(|p| {
                        p.resolved_local_path() == expected_rel
                            && p.sha256 == expected_sha
                            && p.size_bytes == entry.size
                            && p.immutable
                    });
                    if !accounted {
                        return Err(format!(
                            "OTA asset '{}' ({expected_rel}) from assets.nvmanifest is missing from release publication plan",
                            entry.path
                        ));
                    }
                }
            } else {
                audited_asset_count = decoded.entries().len();
            }
            let (sha, manifest_file_size) =
                sha256_file_hex(assets_manifest_path).map_err(|e| e.to_string())?;
            let fname = assets_manifest_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("assets.nvmanifest");
            let a_url = layout.artifact_url(fname);
            plan.upsert_entry(ReleasePublicationEntry {
                relative_path: fname.to_owned(),
                local_path: None,
                object_key: layout.plan_artifact_object_key(fname),
                public_url: a_url.clone(),
                sha256: sha.clone(),
                size_bytes: manifest_file_size,
                immutable: true,
            })?;
            (Some(a_url), Some(sha), total_asset_bytes)
        } else {
            if let Some(assets_dir) = &opts.assets_dir {
                audited_asset_count = compliance::audit_ota_assets_dir(assets_dir)?;
            }
            (None, None, 0)
        };

    let mut modules: BTreeSet<String> = meta.required_modules.into_iter().collect();
    for m in &opts.extra_required_modules {
        let trimmed = m.trim();
        if !trimmed.is_empty() {
            modules.insert(trimmed.to_owned());
        }
    }

    let table_schema_hash = normalize_table_schema_hash(&meta.table_schema_hash)?;
    let notes = resolve_notes_input(opts.notes.as_deref())?;
    let published_at = opts.published_at.unwrap_or_else(current_unix_secs);
    let expires_at = published_at.saturating_add(expires_hours.saturating_mul(3_600));

    let payload = OtaManifestPayload {
        version: opts.version.clone(),
        sequence: opts.sequence,
        expires_at,
        published_at: Some(published_at),
        channel: Some(channel),
        notes,
        mandatory: opts.mandatory,
        rollout_percent: opts.rollout_percent,
        nv_abi_version: opts.nv_abi_version.unwrap_or(NV_ABI_VERSION),
        guest_abi_version: opts.guest_abi_version.unwrap_or(if meta.guest_abi_version == 0 {
            NV_GUEST_ABI_VERSION
        } else {
            meta.guest_abi_version
        }),
        table_schema_hash,
        min_native_version: opts.min_native_version.clone(),
        max_native_version: opts.max_native_version.clone(),
        required_modules: modules.into_iter().collect(),
        wasm_url,
        wasm_sha256: actual_wasm_sha,
        wasm_size_bytes: actual_wasm_size,
        assets_url,
        assets_sha256,
        assets_size_bytes,
        fallback_store_url: opts.fallback_store_url.clone(),
    };

    let key_der = match &opts.private_key {
        Some(src) => Some(resolve_private_key_der(src, env)?),
        None => None,
    };

    let payload_compact = serde_json::to_string(&payload)
        .map_err(|e| format!("failed to serialize OTA manifest payload: {e}"))?;
    let (manifest_json, signed, key_id) = if let Some(ref der) = key_der {
        let (env_json, kid) = build_signed_envelope_json(
            OTA_MANIFEST_DOMAIN,
            &payload_compact,
            der,
            opts.key_id.as_deref(),
        )?;
        (env_json, true, Some(kid))
    } else {
        let mut pretty = serde_json::to_string_pretty(&payload)
            .map_err(|e| format!("failed to serialize OTA manifest: {e}"))?;
        pretty.push('\n');
        if pretty.len() > MAX_MANIFEST_BYTES {
            return Err(format!(
                "OTA manifest ({} bytes) exceeds MAX_MANIFEST_BYTES ({MAX_MANIFEST_BYTES} bytes)",
                pretty.len()
            ));
        }
        (pretty, false, None)
    };

    let ota_fname = opts
        .out
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("ota-manifest.json");
    plan.upsert_entry(ReleasePublicationEntry {
        relative_path: ota_fname.to_owned(),
        local_path: Some(ota_fname.to_owned()),
        object_key: layout.plan_feed_object_key(ota_fname),
        public_url: layout.feed_url(ota_fname),
        sha256: sha256_bytes_hex(manifest_json.as_bytes()),
        size_bytes: manifest_json.len() as u64,
        immutable: false,
    })?;

    if !opts.dry_run {
        let plan_dir = opts
            .out
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(plan_dir)
            .map_err(|e| format!("failed to create '{}': {e}", plan_dir.display()))?;
        // Stage ALL immutable OTA asset blobs into `<plan_dir>/<version>/assets/<sha256>/<rel_path>`
        // and verify them BEFORE writing mutable `ota-manifest.json`.
        for (src_path, local_rel, expected_sha, expected_size) in &staged_asset_copies {
            let dst_path = plan_dir.join(local_rel);
            if let Some(parent) = dst_path.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
            }
            let same_file = matches!(
                (fs::canonicalize(src_path), fs::canonicalize(&dst_path)),
                (Ok(a), Ok(b)) if a == b
            );
            if !same_file {
                fs::copy(src_path, &dst_path).map_err(|e| {
                    format!(
                        "failed to stage OTA asset '{}' -> '{}': {e}",
                        src_path.display(),
                        dst_path.display()
                    )
                })?;
            }
            let (actual_sha, actual_size) = sha256_file_hex(&dst_path).map_err(|e| {
                format!("failed verifying staged OTA asset '{}': {e}", dst_path.display())
            })?;
            if &actual_sha != expected_sha || actual_size != *expected_size {
                return Err(format!(
                    "staged OTA asset '{}' verification failed (expected size={expected_size} sha256={expected_sha}, actual size={actual_size} sha256={actual_sha})",
                    dst_path.display()
                ));
            }
        }
        plan.upsert_and_write(plan_dir)?;
        fs::write(&opts.out, manifest_json.as_bytes())
            .map_err(|e| format!("failed to write '{}': {e}", opts.out.display()))?;
    }

    Ok(OtaManifestReport {
        manifest_path: opts.out.clone(),
        manifest_json,
        payload,
        signed,
        key_id,
        audited_asset_count,
        has_brotli_sidecar,
        dry_run: opts.dry_run,
    })
}

fn normalize_table_schema_hash(raw: &str) -> Result<Option<String>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let hex = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    let parsed = u64::from_str_radix(hex, 16)
        .map_err(|_| format!("invalid hex table_schema_hash '{raw}' in wasm-guest-meta.json"))?;
    Ok(Some(format!("0x{parsed:016x}")))
}

fn current_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
