//! `nv release manifest` — Ed25519-signed multi-target `latest.json` emitter plus optional
//! Sparkle 2 `appcast.xml`, Windows `.appinstaller` XML, and Web `sw-manifest.json`.
//!
//! Wire format and signing domain (`NATIVE_MANIFEST_DOMAIN = b"nativeview-release-manifest-v1\0"`)
//! match `nativeview_updater::providers::manifest` byte-for-byte.

mod discover;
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
    derive_ed25519_public_key, parse_ed25519_public_key_input, sign_domain_ed25519,
    verify_domain_ed25519, NATIVE_MANIFEST_DOMAIN,
};
use super::emitters::{
    build_sw_manifest_from_dir, render_appinstaller_xml, semver_to_msix_version,
    AppInstallerXmlOptions, DEFAULT_SW_STRATEGY,
};
use super::sign::resolve_private_key_der;
use super::sparkle::{write_appcast_xml, SparkleAppcastOptions};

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
    let base_url = normalize_base_url(&opts.base_url)?;
    let notes = resolve_notes_input(opts.notes.as_deref())?;
    let published_at = opts.published_at.unwrap_or_else(current_unix_secs);
    let expires_at = published_at.saturating_add(opts.expires_hours.saturating_mul(3_600));

    let key_der = match &opts.private_key {
        Some(src) => Some(resolve_private_key_der(src, env)?),
        None => None,
    };

    let (app_name, app_id, inferred_ver, inferred_channel, all_artifacts) =
        discover::load_release_artifacts(&opts.package_manifests, &opts.artifact_dirs)?;

    let version = opts
        .version
        .clone()
        .or(inferred_ver)
        .ok_or_else(|| {
            "release version must be provided via --version or package-artifacts.json".to_owned()
        })?;
    Version::parse(&version)
        .map_err(|e| format!("invalid SemVer version '{version}': {e}"))?;
    let channel = opts
        .channel
        .clone()
        .or(inferred_channel)
        .unwrap_or_else(|| "stable".to_owned());

    let discovered_deltas = match &opts.delta_dir {
        Some(dir) => discover::discover_deltas(dir, &base_url)?,
        None => Vec::new(),
    };

    let mut platforms: BTreeMap<String, NativePlatformEntry> = BTreeMap::new();
    let mut selected_artifacts: BTreeMap<String, ReleasePackageArtifact> = BTreeMap::new();

    for art in &all_artifacts {
        if !discover::is_native_updater_artifact(art) {
            continue;
        }
        let target_key = canonical_target_platform(&art.target, &art.arch);
        let replace = match selected_artifacts.get(&target_key) {
            None => true,
            Some(prev) => {
                discover::updater_format_priority(&art.format)
                    > discover::updater_format_priority(&prev.format)
            }
        };
        if replace {
            selected_artifacts.insert(target_key, art.clone());
        }
    }

    if let Some(univ) = selected_artifacts.get("macos-universal").cloned() {
        for alias in ["macos-arm64", "macos-x86_64"] {
            selected_artifacts.entry(alias.to_owned()).or_insert_with(|| univ.clone());
        }
    }

    for (platform_key, art) in &selected_artifacts {
        let mut deltas = BTreeMap::new();
        for d in &discovered_deltas {
            if d.target_sha256 == art.sha256 {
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
        platforms.insert(
            platform_key.clone(),
            NativePlatformEntry {
                url: format!("{base_url}/{}", art.filename),
                sha256: art.sha256.clone(),
                size_bytes: art.size_bytes,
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

    if !opts.dry_run {
        write_text_file(&opts.out, &manifest_json)?;
    }

    let sparkle_path = if let Some(sp) = &opts.sparkle {
        let items = discover::build_sparkle_items(
            &selected_artifacts,
            &discovered_deltas,
            &base_url,
            &version,
            opts.sequence,
            published_at,
            notes.as_deref(),
            &channel,
            sp.minimum_system_version.as_deref(),
            key_der.as_deref(),
        )?;
        let title = sp.title.clone().unwrap_or_else(|| {
            format!("{} Releases", app_name.as_deref().unwrap_or("NativeView App"))
        });
        let report = write_appcast_xml(
            &SparkleAppcastOptions {
                title,
                link: sp.link.clone(),
                description: None,
                language: Some("en".to_owned()),
                items,
            },
            &sp.out,
            opts.dry_run,
        )?;
        Some(report.path)
    } else {
        None
    };

    let appinstaller_path = if let Some(ai) = &opts.appinstaller {
        let msix_art = all_artifacts.iter().find(|a| a.format.eq_ignore_ascii_case("msix"));
        let msix_uri = ai
            .msix_uri
            .clone()
            .or_else(|| msix_art.map(|a| format!("{base_url}/{}", a.filename)))
            .ok_or_else(|| {
                "appinstaller enabled but no `.msix` artifact found and no `msix_uri` provided"
                    .to_owned()
            })?;
        let ai_filename = ai
            .out
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("app.appinstaller");
        let appinstaller_uri = ai
            .appinstaller_uri
            .clone()
            .unwrap_or_else(|| format!("{base_url}/{ai_filename}"));
        let identity_name = ai
            .identity_name
            .clone()
            .or_else(|| app_id.clone())
            .unwrap_or_else(|| "NativeView.App".to_owned());
        let publisher = ai.publisher.clone().unwrap_or_else(|| {
            format!("CN={}", app_name.as_deref().unwrap_or("NativeView"))
        });
        let arch = msix_art.map(|a| a.arch.as_str()).unwrap_or("x86_64");
        let xml = render_appinstaller_xml(&AppInstallerXmlOptions {
            appinstaller_uri,
            msix_uri,
            identity_name,
            publisher,
            version: semver_to_msix_version(&version),
            processor_architecture: arch.to_owned(),
            hours_between_checks: ai.hours_between_checks,
            show_prompt: false,
            update_blocks_activation: opts.mandatory,
        })?;
        if !opts.dry_run {
            write_text_file(&ai.out, &xml)?;
        }
        Some(ai.out.clone())
    } else {
        None
    };

    let sw_manifest_path = if let Some(sw) = &opts.sw_manifest {
        let sw_base = sw.base_url.as_deref().unwrap_or(&base_url);
        let sw_doc = build_sw_manifest_from_dir(
            &sw.web_dir,
            &version,
            DEFAULT_SW_STRATEGY,
            sw_base,
            sw.cache_prefix.as_deref().unwrap_or("nv-sw"),
        )?;
        let mut json = serde_json::to_string_pretty(&sw_doc)
            .map_err(|e| format!("failed to serialize sw-manifest.json: {e}"))?;
        json.push('\n');
        if !opts.dry_run {
            write_text_file(&sw.out, &json)?;
        }
        Some(sw.out.clone())
    } else {
        None
    };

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

fn write_text_file(path: &Path, content: &str) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
    }
    fs::write(path, content.as_bytes())
        .map_err(|e| format!("failed to write '{}': {e}", path.display()))
}
