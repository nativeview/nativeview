//! `nv release manifest` — Ed25519-signed multi-target `latest.json` emitter plus optional
//! Sparkle 2 `appcast.xml`, Windows `.appinstaller` XML, and Web `sw-manifest.json`.
//!
//! Wire format and signing domain (`NATIVE_MANIFEST_DOMAIN = b"nativeview-release-manifest-v1\0"`)
//! match `nativeview_updater::providers::manifest` byte-for-byte.

mod discover;
mod feeds;
mod types;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use semver::Version;

use crate::net::EnvLookup;

use super::crypto::{
    derive_ed25519_public_key, parse_ed25519_public_key_input, sha256_bytes_hex,
    sign_domain_ed25519, verify_domain_ed25519, NATIVE_MANIFEST_DOMAIN,
};
use super::layout::{
    ReleasePublicationEntry, ReleasePublicationLayout, ReleasePublicationPlan,
};
use super::sign::resolve_private_key_der;

pub use discover::canonical_target_platform;
pub use types::{
    AppInstallerEmitConfig, ManifestOptions, ManifestReport, NativeDeltaEntry,
    NativeManifestPayload, NativePlatformEntry, ReleasePackageArtifact, ReleasePackageManifest,
    SignedManifestEnvelope, SparkleEmitConfig, SwManifestEmitConfig, DEFAULT_EXPIRES_HOURS,
    MAX_MANIFEST_BYTES,
};

/// Loads release notes from an inline string or `@<filepath>` reference.
pub fn resolve_notes_input(raw: Option<&str>) -> Result<Option<String>, String> {
    let Some(text) = raw else {
        return Ok(None);
    };
    if let Some(path_str) = text.strip_prefix('@') {
        let trimmed = path_str.trim();
        if trimmed.is_empty() {
            return Err("notes file path after '@' must not be empty".to_owned());
        }
        let content = fs::read_to_string(trimmed)
            .map_err(|e| format!("failed to read release notes file '{trimmed}': {e}"))?;
        Ok(Some(content.trim_end().to_owned()))
    } else {
        Ok(Some(text.to_owned()))
    }
}

/// Validates an HTTP(S) base URL and trims trailing `/`.
pub fn normalize_base_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if !trimmed.starts_with("https://") && !trimmed.starts_with("http://") {
        return Err(format!("base_url must start with https:// or http:// (got '{raw}')"));
    }
    Ok(trimmed.to_owned())
}

/// Signs an inner payload JSON string with `domain` into a [`SignedManifestEnvelope`], validating
/// that the resulting JSON stays within [`MAX_MANIFEST_BYTES`].
pub fn build_signed_envelope_json(
    domain: &[u8],
    payload_json: &str,
    private_key_der: &[u8],
    key_id_override: Option<&str>,
) -> Result<(String, String), String> {
    let (_, _, derived_key_id) =
        derive_ed25519_public_key(private_key_der).map_err(|e| e.to_string())?;
    let key_id = key_id_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or(derived_key_id);
    let sig = sign_domain_ed25519(private_key_der, domain, payload_json.as_bytes())
        .map_err(|e| e.to_string())?;
    let envelope = SignedManifestEnvelope {
        key_id: Some(key_id.clone()),
        signature: STANDARD.encode(sig),
        payload: payload_json.to_owned(),
    };
    let mut json = serde_json::to_string_pretty(&envelope)
        .map_err(|e| format!("failed to serialize signed manifest envelope: {e}"))?;
    json.push('\n');
    if json.len() > MAX_MANIFEST_BYTES {
        return Err(format!(
            "signed manifest ({} bytes) exceeds MAX_MANIFEST_BYTES ({MAX_MANIFEST_BYTES} bytes)",
            json.len()
        ));
    }
    Ok((json, key_id))
}

/// Verifies a signed `latest.json` envelope against trusted `(key_id, pubkey_b64)` pairs and
/// checks expiration against `now_unix_s`.
pub fn verify_native_manifest_bytes(
    raw: &[u8],
    trusted_keys: &[(String, String)],
    now_unix_s: u64,
) -> Result<NativeManifestPayload, String> {
    let payload_bytes = verify_signed_envelope_bytes(raw, NATIVE_MANIFEST_DOMAIN, trusted_keys)?;
    let payload: NativeManifestPayload = serde_json::from_slice(&payload_bytes)
        .map_err(|e| format!("invalid native manifest payload JSON: {e}"))?;
    if now_unix_s > payload.expires_at {
        return Err(format!(
            "native manifest expired at {} (now {})",
            payload.expires_at, now_unix_s
        ));
    }
    Ok(payload)
}

/// Verifies the outer [`SignedManifestEnvelope`] and domain-separated Ed25519 signature, returning
/// the raw verified payload bytes.
pub fn verify_signed_envelope_bytes(
    raw: &[u8],
    domain: &[u8],
    trusted_keys: &[(String, String)],
) -> Result<Vec<u8>, String> {
    if raw.len() > MAX_MANIFEST_BYTES {
        return Err(format!(
            "manifest ({} bytes) exceeds MAX_MANIFEST_BYTES ({MAX_MANIFEST_BYTES} bytes)",
            raw.len()
        ));
    }
    if trusted_keys.is_empty() {
        return Err("no trusted Ed25519 public keys provided".to_owned());
    }
    let env: SignedManifestEnvelope = serde_json::from_slice(raw)
        .map_err(|e| format!("invalid signed manifest envelope: {e}"))?;
    let sig_bytes = STANDARD
        .decode(env.signature.trim())
        .map_err(|e| format!("invalid base64 signature in manifest envelope: {e}"))?;

    let mut matched_key_id = false;
    for (kid, pub_raw) in trusted_keys {
        if let Some(wanted) = env.key_id.as_deref()
            && kid != wanted
        {
            continue;
        }
        matched_key_id = true;
        let pub_b64 = parse_ed25519_public_key_input(pub_raw).map_err(|e| e.to_string())?;
        if verify_domain_ed25519(&pub_b64, domain, env.payload.as_bytes(), &sig_bytes).is_ok() {
            return Ok(env.payload.into_bytes());
        }
    }
    if let Some(wanted) = env.key_id.as_deref()
        && !matched_key_id
    {
        return Err(format!("unknown manifest key_id `{wanted}`"));
    }
    Err("Ed25519 manifest signature verification failed".to_owned())
}

/// Builds `latest.json` (plus optional Sparkle `appcast.xml`, Windows `.appinstaller` XML, and
/// Web `sw-manifest.json`).
pub fn run_manifest(opts: &ManifestOptions, env: &dyn EnvLookup) -> Result<ManifestReport, String> {
    if opts.sequence == 0 {
        return Err("release manifest `sequence` must be >= 1".to_owned());
    }
    if opts.rollout_percent > 100 {
        return Err(format!(
            "rollout_percent {} must be in range 0..=100",
            opts.rollout_percent
        ));
    }
    if opts.expires_hours == 0 {
        return Err("expires_hours must be >= 1".to_owned());
    }
    let notes = resolve_notes_input(opts.notes.as_deref())?;
    let published_at = opts.published_at.unwrap_or_else(current_unix_secs);
    let expires_at = published_at.saturating_add(opts.expires_hours.saturating_mul(3_600));

    let key_der = match &opts.private_key {
        Some(src) => Some(resolve_private_key_der(src, env)?),
        None => None,
    };

    let (app_name, app_id, inferred_ver, inferred_channel, all_artifacts) =
        discover::load_release_artifacts(&opts.package_manifests, &opts.artifact_dirs)?;

    let version = match (&opts.version, &inferred_ver) {
        (Some(explicit), Some(inferred)) if explicit.trim() != inferred.trim() => {
            return Err(format!(
                "version mismatch: explicit --version '{explicit}' contradicts package-artifacts.json version '{inferred}'"
            ));
        }
        (Some(explicit), _) => explicit.clone(),
        (None, Some(inferred)) => inferred.clone(),
        (None, None) => {
            return Err(
                "release version must be provided via --version or package-artifacts.json"
                    .to_owned(),
            );
        }
    };
    Version::parse(&version)
        .map_err(|e| format!("invalid SemVer version '{version}': {e}"))?;
    let channel = match (&opts.channel, &inferred_channel) {
        (Some(explicit), Some(inferred)) if !explicit.eq_ignore_ascii_case(inferred) => {
            return Err(format!(
                "channel mismatch: explicit --channel '{explicit}' contradicts package-artifacts.json channel '{inferred}'"
            ));
        }
        (Some(explicit), _) => explicit.clone(),
        (None, Some(inferred)) => inferred.clone(),
        (None, None) => "stable".to_owned(),
    };

    let layout = ReleasePublicationLayout::from_base_url(&opts.base_url, &channel, &version)?;
    let mut plan = ReleasePublicationPlan::new(
        app_id.as_deref().unwrap_or_default(),
        &channel,
        &version,
        &layout,
    );

    let discovered_deltas = match &opts.delta_dir {
        Some(dir) => discover::discover_deltas(dir, &layout)?,
        None => Vec::new(),
    };

    let mut platforms: BTreeMap<String, NativePlatformEntry> = BTreeMap::new();
    let selected_artifacts = discover::select_native_platform_artifacts(&all_artifacts);

    for (platform_key, art) in &selected_artifacts {
        let mut deltas = BTreeMap::new();
        for d in &discovered_deltas {
            if d.target_sha256 == art.sha256 {
                let d_name = d.url.rsplit('/').next().unwrap_or(&d.from_version);
                plan.upsert_entry(ReleasePublicationEntry {
                    relative_path: d_name.to_owned(),
                    local_path: Some(d_name.to_owned()),
                    object_key: layout.plan_artifact_object_key(d_name),
                    public_url: d.url.clone(),
                    sha256: d.delta_sha256.clone(),
                    size_bytes: d.size_bytes,
                    immutable: true,
                })?;
                deltas.insert(
                    d.from_version.clone(),
                    NativeDeltaEntry {
                        url: d.url.clone(),
                        sha256: d.delta_sha256.clone(),
                        size_bytes: d.size_bytes,
                    },
                );
            }
        }
        let art_url = layout.artifact_url(&art.filename);
        plan.upsert_entry(ReleasePublicationEntry {
            relative_path: art.filename.clone(),
            local_path: Some(art.filename.clone()),
            object_key: layout.plan_artifact_object_key(&art.filename),
            public_url: art_url.clone(),
            sha256: art.sha256.clone(),
            size_bytes: art.size_bytes,
            immutable: true,
        })?;
        platforms.insert(
            platform_key.clone(),
            NativePlatformEntry {
                url: art_url,
                sha256: art.sha256.clone(),
                size_bytes: art.size_bytes,
                format: Some(discover::canonical_manifest_format(&art.format)),
                deltas,
            },
        );
    }

    if platforms.is_empty() {
        return Err("no native update artifacts found to include in latest.json".to_owned());
    }

    let payload = NativeManifestPayload {
        version: version.clone(),
        sequence: opts.sequence,
        expires_at,
        published_at: Some(published_at),
        channel: Some(channel.clone()),
        notes: notes.clone(),
        mandatory: opts.mandatory,
        rollout_percent: opts.rollout_percent,
        platforms,
    };

    let payload_compact = serde_json::to_string(&payload)
        .map_err(|e| format!("failed to serialize native manifest payload: {e}"))?;
    let (manifest_json, signed, key_id) = if let Some(ref der) = key_der {
        let (env_json, kid) = build_signed_envelope_json(
            NATIVE_MANIFEST_DOMAIN,
            &payload_compact,
            der,
            opts.key_id.as_deref(),
        )?;
        (env_json, true, Some(kid))
    } else {
        let mut pretty = serde_json::to_string_pretty(&payload)
            .map_err(|e| format!("failed to serialize native manifest: {e}"))?;
        pretty.push('\n');
        if pretty.len() > MAX_MANIFEST_BYTES {
            return Err(format!(
                "manifest ({} bytes) exceeds MAX_MANIFEST_BYTES ({MAX_MANIFEST_BYTES} bytes)",
                pretty.len()
            ));
        }
        (pretty, false, None)
    };

    let latest_filename = opts
        .out
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("latest.json");
    plan.upsert_entry(ReleasePublicationEntry {
        relative_path: latest_filename.to_owned(),
        local_path: Some(latest_filename.to_owned()),
        object_key: layout.plan_feed_object_key(latest_filename),
        public_url: layout.feed_url(latest_filename),
        sha256: sha256_bytes_hex(manifest_json.as_bytes()),
        size_bytes: manifest_json.len() as u64,
        immutable: false,
    })?;

    let sparkle_path = feeds::emit_sparkle_feed(
        opts,
        &all_artifacts,
        &layout,
        &mut plan,
        app_name.as_deref(),
        &version,
        published_at,
        notes.as_deref(),
        &channel,
        key_der.as_deref(),
    )?;

    let appinstaller_path = feeds::emit_appinstaller_feed(
        opts,
        &all_artifacts,
        &layout,
        &mut plan,
        app_id.as_deref(),
        &version,
    )?;

    let sw_manifest_path = match &opts.sw_manifest {
        Some(sw) => Some(feeds::emit_sw_manifest_feed(
            opts, sw, &layout, &mut plan, &channel, &version,
        )?),
        None => None,
    };

    if !opts.dry_run {
        if let Some(out_dir) = opts.out.parent() {
            let plan_dir = if out_dir.as_os_str().is_empty() { Path::new(".") } else { out_dir };
            plan.upsert_and_write(plan_dir)?;
        }
        feeds::write_text_file(&opts.out, &manifest_json)?;
    }

    Ok(ManifestReport {
        manifest_path: opts.out.clone(),
        manifest_json,
        payload,
        signed,
        key_id,
        sparkle_path,
        appinstaller_path,
        sw_manifest_path,
        dry_run: opts.dry_run,
    })
}

fn current_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
