//! Signed WASM + asset OTA manifest parser and strict ABI floor verifier.
//!
//! Parsed strictly with `nativeview_codec::json::JsonScanner` (zero `serde_json`), verified over
//! `OTA_MANIFEST_DOMAIN` via `ring` Ed25519 multi-key rotation.

use nativeview_codec::json::{JsonLimits, JsonScanner, JsonValueKind};
use nativeview_hash::is_sha256_hex;

use crate::crypto::{
    OTA_MANIFEST_DOMAIN, TrustedPublicKey, validate_update_url, verify_ed25519_domain,
};
use crate::error::UpdaterError;
use crate::policy::{MAX_MANIFEST_BYTES, MAX_OTA_ASSET_BYTES, MAX_WASM_BYTES};
use crate::providers::manifest::parse_signed_envelope;
use crate::semver::SemVer;
use crate::spi::HostAbiInfo;

/// Verified OTA manifest describing one signed WASM guest + optional static asset release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtaManifest {
    /// Semantic version of the OTA bundle.
    pub version: String,
    /// Monotonic anti-downgrade sequence number.
    pub sequence: u64,
    /// Unix epoch expiration timestamp in seconds.
    pub expires_at: u64,
    /// Optional publication timestamp in seconds.
    pub published_at: Option<u64>,
    /// Optional release channel (e.g. `"stable"`).
    pub channel: Option<String>,
    /// Optional human-readable release notes.
    pub notes: Option<String>,
    /// Whether this OTA release is mandatory.
    pub mandatory: bool,
    /// Rollout percentage in `0..=100`.
    pub rollout_percent: u8,
    /// Required core `NV_ABI_VERSION`.
    pub nv_abi_version: u32,
    /// Required guest WASM ABI version.
    pub guest_abi_version: u32,
    /// Optional compiled scene table schema hash that must match the host.
    pub table_schema_hash: Option<u64>,
    /// Minimum native host SemVer required to run this OTA bundle.
    pub min_native_version: String,
    /// Optional maximum native host SemVer supported by this OTA bundle.
    pub max_native_version: Option<String>,
    /// Native modules that must be linked into the host binary.
    pub required_modules: Vec<String>,
    /// Download URL of the signed WASM guest module.
    pub wasm_url: String,
    /// Expected lowercase hex SHA-256 of the WASM guest module.
    pub wasm_sha256: String,
    /// Byte size of the WASM guest module (`<= MAX_WASM_BYTES`).
    pub wasm_size_bytes: u64,
    /// Optional download URL of the static `NVAM0001` asset bundle.
    pub assets_url: Option<String>,
    /// Optional expected lowercase hex SHA-256 of the static asset bundle.
    pub assets_sha256: Option<String>,
    /// Byte size of the static asset bundle (`<= MAX_OTA_ASSET_BYTES`).
    pub assets_size_bytes: u64,
    /// Optional App Store / Play Store / native installer URL to fall back to on ABI mismatch.
    pub fallback_store_url: Option<String>,
}

impl OtaManifest {
    /// Verifies that the running native host satisfies every ABI floor constraint declared by
    /// this OTA manifest.
    pub fn check_abi_compatibility(
        &self,
        native_version: &str,
        host_abi: &HostAbiInfo,
    ) -> Result<(), UpdaterError> {
        if self.nv_abi_version != host_abi.nv_abi_version {
            return Err(UpdaterError::AbiIncompatible(format!(
                "nv_abi_version mismatch: manifest requires {}, host has {}",
                self.nv_abi_version, host_abi.nv_abi_version
            )));
        }
        if self.guest_abi_version != host_abi.guest_abi_version {
            return Err(UpdaterError::AbiIncompatible(format!(
                "guest_abi_version mismatch: manifest requires {}, host has {}",
                self.guest_abi_version, host_abi.guest_abi_version
            )));
        }
        if let Some(expected_hash) = self.table_schema_hash
            && expected_hash != host_abi.table_schema_hash
        {
            return Err(UpdaterError::AbiIncompatible(format!(
                "table_schema_hash mismatch: manifest requires 0x{expected_hash:016x}, host has 0x{:016x}",
                host_abi.table_schema_hash
            )));
        }
        let host_ver = SemVer::parse(native_version)?;
        let min_ver = SemVer::parse(&self.min_native_version)?;
        if host_ver < min_ver {
            return Err(UpdaterError::AbiIncompatible(format!(
                "native version {host_ver} is below min_native_version {min_ver}"
            )));
        }
        if let Some(max_str) = &self.max_native_version {
            let max_ver = SemVer::parse(max_str)?;
            if host_ver > max_ver {
                return Err(UpdaterError::AbiIncompatible(format!(
                    "native version {host_ver} exceeds max_native_version {max_ver}"
                )));
            }
        }
        for req in &self.required_modules {
            if !host_abi.installed_modules.iter().any(|m| m == req) {
                return Err(UpdaterError::AbiIncompatible(format!(
                    "host is missing required native module `{req}`"
                )));
            }
        }
        Ok(())
    }
}

/// Parses and verifies a signed `ota-manifest.json` envelope using `keys` and `now_unix_s`.
pub fn parse_signed_ota_manifest(
    raw: &[u8],
    keys: &[TrustedPublicKey],
    now_unix_s: u64,
) -> Result<OtaManifest, UpdaterError> {
    let env = parse_signed_envelope(raw)?;
    verify_ed25519_domain(
        keys,
        env.key_id.as_deref(),
        OTA_MANIFEST_DOMAIN,
        &env.payload_bytes,
        &env.signature,
    )?;
    parse_and_verify_ota_payload(&env.payload_bytes, now_unix_s)
}

/// Parses an already signature-verified OTA payload JSON document and validates bounds & freshness.
pub fn parse_and_verify_ota_payload(
    bytes: &[u8],
    now_unix_s: u64,
) -> Result<OtaManifest, UpdaterError> {
    if bytes.len() > MAX_MANIFEST_BYTES as usize {
        return Err(UpdaterError::PayloadTooLarge {
            actual: bytes.len() as u64,
            max: u64::from(MAX_MANIFEST_BYTES),
        });
    }
    let limits = JsonLimits {
        max_depth: 16,
        max_bytes: MAX_MANIFEST_BYTES as usize,
        max_members: 4096,
    };
    let mut s = JsonScanner::from_bytes(bytes, limits)?;
    s.begin_object()?;

    let mut version = None;
    let mut sequence = None;
    let mut expires_at = None;
    let mut published_at = None;
    let mut channel = None;
    let mut notes = None;
    let mut mandatory = false;
    let mut rollout_percent = 100u8;
    let mut nv_abi_version = None;
    let mut guest_abi_version = None;
    let mut table_schema_hash = None;
    let mut min_native_version = None;
    let mut max_native_version = None;
    let mut required_modules = Vec::new();
    let mut wasm_url = None;
    let mut wasm_sha256 = None;
    let mut wasm_size_bytes = 0u64;
    let mut assets_url = None;
    let mut assets_sha256 = None;
    let mut assets_size_bytes = 0u64;
    let mut fallback_store_url = None;

    while let Some(key) = s.next_key()? {
        match &*key {
            "version" => version = Some(s.parse_str()?.into_owned()),
            "sequence" => sequence = Some(s.parse_u64()?),
            "expires_at" => expires_at = Some(s.parse_u64()?),
            "published_at" => published_at = parse_opt_u64(&mut s)?,
            "channel" => channel = parse_opt_string(&mut s)?,
            "notes" => notes = parse_opt_string(&mut s)?,
            "mandatory" => mandatory = s.parse_bool()?,
            "rollout_percent" => {
                let v = s.parse_u64()?;
                if v > 100 {
                    return Err(UpdaterError::InvalidArg(format!(
                        "rollout_percent {v} exceeds 100"
                    )));
                }
                rollout_percent = v as u8;
            }
            "nv_abi_version" => {
                let v = s.parse_u64()?;
                nv_abi_version = Some(u32::try_from(v).map_err(|_| {
                    UpdaterError::InvalidArg("nv_abi_version overflows u32".into())
                })?);
            }
            "guest_abi_version" => {
                let v = s.parse_u64()?;
                guest_abi_version = Some(u32::try_from(v).map_err(|_| {
                    UpdaterError::InvalidArg("guest_abi_version overflows u32".into())
                })?);
            }
            "table_schema_hash" => {
                if s.peek_kind()? == JsonValueKind::Null {
                    s.parse_null()?;
                } else if s.peek_kind()? == JsonValueKind::String {
                    let raw_hex = s.parse_str()?;
                    let trimmed = raw_hex
                        .trim()
                        .strip_prefix("0x")
                        .or_else(|| raw_hex.trim().strip_prefix("0X"))
                        .unwrap_or(raw_hex.trim());
                    table_schema_hash = Some(u64::from_str_radix(trimmed, 16).map_err(|_| {
                        UpdaterError::InvalidArg(format!(
                            "invalid hex table_schema_hash `{raw_hex}`"
                        ))
                    })?);
                } else {
                    table_schema_hash = Some(s.parse_u64()?);
                }
            }
            "min_native_version" => min_native_version = Some(s.parse_str()?.into_owned()),
            "max_native_version" => max_native_version = parse_opt_string(&mut s)?,
            "required_modules" => {
                s.begin_array()?;
                while s.next_element()? {
                    required_modules.push(s.parse_str()?.into_owned());
                }
            }
            "wasm_url" => wasm_url = Some(s.parse_str()?.into_owned()),
            "wasm_sha256" => wasm_sha256 = Some(s.parse_str()?.into_owned()),
            "wasm_size_bytes" => wasm_size_bytes = s.parse_u64()?,
            "assets_url" => assets_url = parse_opt_string(&mut s)?,
            "assets_sha256" => assets_sha256 = parse_opt_string(&mut s)?,
            "assets_size_bytes" => assets_size_bytes = s.parse_u64()?,
            "fallback_store_url" => fallback_store_url = parse_opt_string(&mut s)?,
            _ => s.skip_value()?,
        }
    }
    s.finish()?;

    let expires_at = expires_at
        .ok_or_else(|| UpdaterError::InvalidArg("ota manifest missing `expires_at`".into()))?;
    if now_unix_s > expires_at {
        return Err(UpdaterError::ManifestExpired {
            expires_at,
            now: now_unix_s,
        });
    }
    if wasm_size_bytes > u64::from(MAX_WASM_BYTES) {
        return Err(UpdaterError::PayloadTooLarge {
            actual: wasm_size_bytes,
            max: u64::from(MAX_WASM_BYTES),
        });
    }
    if assets_size_bytes > u64::from(MAX_OTA_ASSET_BYTES) {
        return Err(UpdaterError::PayloadTooLarge {
            actual: assets_size_bytes,
            max: u64::from(MAX_OTA_ASSET_BYTES),
        });
    }

    let mut wasm_sha256 = wasm_sha256
        .ok_or_else(|| UpdaterError::InvalidArg("ota manifest missing `wasm_sha256`".into()))?;
    wasm_sha256.make_ascii_lowercase();
    if !is_sha256_hex(&wasm_sha256) {
        return Err(UpdaterError::InvalidArg(format!(
            "ota manifest invalid `wasm_sha256`: `{wasm_sha256}`"
        )));
    }
    let assets_sha256 = match assets_sha256 {
        Some(mut norm) => {
            norm.make_ascii_lowercase();
            if !is_sha256_hex(&norm) {
                return Err(UpdaterError::InvalidArg(format!(
                    "ota manifest invalid `assets_sha256`: `{norm}`"
                )));
            }
            Some(norm)
        }
        None => None,
    };

    let wasm_url = wasm_url
        .ok_or_else(|| UpdaterError::InvalidArg("ota manifest missing `wasm_url`".into()))?;
    validate_update_url("wasm_url", &wasm_url)?;
    if let Some(ref url) = assets_url {
        validate_update_url("assets_url", url)?;
    }
    if let Some(ref url) = fallback_store_url {
        validate_update_url("fallback_store_url", url)?;
    }

    Ok(OtaManifest {
        version: version
            .ok_or_else(|| UpdaterError::InvalidArg("ota manifest missing `version`".into()))?,
        sequence: sequence
            .ok_or_else(|| UpdaterError::InvalidArg("ota manifest missing `sequence`".into()))?,
        expires_at,
        published_at,
        channel,
        notes,
        mandatory,
        rollout_percent,
        nv_abi_version: nv_abi_version.ok_or_else(|| {
            UpdaterError::InvalidArg("ota manifest missing `nv_abi_version`".into())
        })?,
        guest_abi_version: guest_abi_version.ok_or_else(|| {
            UpdaterError::InvalidArg("ota manifest missing `guest_abi_version`".into())
        })?,
        table_schema_hash,
        min_native_version: min_native_version.ok_or_else(|| {
            UpdaterError::InvalidArg("ota manifest missing `min_native_version`".into())
        })?,
        max_native_version,
        required_modules,
        wasm_url,
        wasm_sha256,
        wasm_size_bytes,
        assets_url,
        assets_sha256,
        assets_size_bytes,
        fallback_store_url,
    })
}

fn parse_opt_string(s: &mut JsonScanner<'_>) -> Result<Option<String>, UpdaterError> {
    if s.peek_kind()? == JsonValueKind::Null {
        s.parse_null()?;
        Ok(None)
    } else {
        Ok(Some(s.parse_str()?.into_owned()))
    }
}

fn parse_opt_u64(s: &mut JsonScanner<'_>) -> Result<Option<u64>, UpdaterError> {
    if s.peek_kind()? == JsonValueKind::Null {
        s.parse_null()?;
        Ok(None)
    } else {
        Ok(Some(s.parse_u64()?))
    }
}
