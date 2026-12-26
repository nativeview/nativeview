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
    derive_ed25519_public_key, parse_ed25519_public_key_input, sha256_bytes_hex,
    sign_domain_ed25519, verify_domain_ed25519, NATIVE_MANIFEST_DOMAIN,
};
use super::emitters::{
    build_sw_manifest_from_dir, normalize_msix_arch, render_appinstaller_xml,
    semver_to_msix_version, AppInstallerXmlOptions, DEFAULT_SW_STRATEGY,
};
use super::layout::{
    ReleasePublicationEntry, ReleasePublicationLayout, ReleasePublicationPlan,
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
                let d_name = d.url.rsplit('/').next().unwrap_or(&d.from_version);
                plan.upsert_entry(ReleasePublicationEntry {
                    relative_path: d_name.to_owned(),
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
        object_key: layout.plan_feed_object_key(latest_filename),
        public_url: layout.feed_url(latest_filename),
        sha256: sha256_bytes_hex(manifest_json.as_bytes()),
        size_bytes: manifest_json.len() as u64,
        immutable: false,
    })?;

    if !opts.dry_run {
        write_text_file(&opts.out, &manifest_json)?;
    }

    let sparkle_path = if let Some(sp) = &opts.sparkle {
        let items = discover::build_sparkle_items(
            &all_artifacts,
            &layout,
            &version,
            opts.sequence,
            sp.build_number.as_deref(),
            published_at,
            notes.as_deref(),
            &channel,
            sp.minimum_system_version.as_deref(),
            key_der.as_deref(),
        )?;
        for item in &items {
            if let Some(art) = all_artifacts
                .iter()
                .find(|a| layout.artifact_url(&a.filename) == item.url)
            {
                plan.upsert_entry(ReleasePublicationEntry {
                    relative_path: art.filename.clone(),
                    object_key: layout.plan_artifact_object_key(&art.filename),
                    public_url: item.url.clone(),
                    sha256: art.sha256.clone(),
                    size_bytes: art.size_bytes,
                    immutable: true,
                })?;
            }
        }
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
        let sp_name = sp.out.file_name().and_then(|n| n.to_str()).unwrap_or("appcast.xml");
        plan.upsert_entry(ReleasePublicationEntry {
            relative_path: sp_name.to_owned(),
            object_key: layout.plan_feed_object_key(sp_name),
            public_url: layout.feed_url(sp_name),
            sha256: sha256_bytes_hex(report.xml.as_bytes()),
            size_bytes: report.xml.len() as u64,
            immutable: false,
        })?;
        Some(report.path)
    } else {
        None
    };

    let appinstaller_path = if let Some(ai) = &opts.appinstaller {
        let msix_art = select_appinstaller_msix(ai, &all_artifacts)?;
        let msix_uri = ai
            .msix_uri
            .clone()
            .or_else(|| msix_art.map(|a| layout.artifact_url(&a.filename)))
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
            .unwrap_or_else(|| layout.feed_url(ai_filename));
        let persisted_id = msix_art.and_then(|a| a.msix_identity.as_ref());
        let identity_name = ai
            .identity_name
            .clone()
            .or_else(|| persisted_id.map(|id| id.name.clone()))
            .or_else(|| app_id.clone())
            .ok_or_else(|| {
                "appinstaller requires MSIX identity name (persist `msix_identity` in package-artifacts.json or pass explicit `identity_name`)"
                    .to_owned()
            })?;
        let publisher = ai
            .publisher
            .clone()
            .or_else(|| persisted_id.map(|id| id.publisher.clone()))
            .ok_or_else(|| {
                "appinstaller requires MSIX publisher DN (persist `msix_identity.publisher` in package-artifacts.json or pass explicit `publisher`; refusing to synthesize `CN=<app_name>`)"
                    .to_owned()
            })?;
        let msix_version = persisted_id
            .map(|id| id.version.clone())
            .unwrap_or_else(|| semver_to_msix_version(&version));
        let arch = ai
            .processor_architecture
            .as_deref()
            .or_else(|| persisted_id.map(|id| id.processor_arch.as_str()))
            .or_else(|| msix_art.map(|a| a.arch.as_str()))
            .ok_or_else(|| {
                "appinstaller requires MSIX processor architecture (persist `msix_identity.processor_arch` or pass `--appinstaller-arch`)"
                    .to_owned()
            })?;
        let xml = render_appinstaller_xml(&AppInstallerXmlOptions {
            appinstaller_uri: appinstaller_uri.clone(),
            msix_uri: msix_uri.clone(),
            identity_name,
            publisher,
            version: msix_version,
            processor_architecture: arch.to_owned(),
            hours_between_checks: ai.hours_between_checks,
            show_prompt: false,
            update_blocks_activation: opts.mandatory,
        })?;
        if let Some(msix) = msix_art {
            plan.upsert_entry(ReleasePublicationEntry {
                relative_path: msix.filename.clone(),
                object_key: layout.plan_artifact_object_key(&msix.filename),
                public_url: msix_uri,
                sha256: msix.sha256.clone(),
                size_bytes: msix.size_bytes,
                immutable: true,
            })?;
        }
        plan.upsert_entry(ReleasePublicationEntry {
            relative_path: ai_filename.to_owned(),
            object_key: layout.plan_feed_object_key(ai_filename),
            public_url: appinstaller_uri,
            sha256: sha256_bytes_hex(xml.as_bytes()),
            size_bytes: xml.len() as u64,
            immutable: false,
        })?;
        if !opts.dry_run {
            write_text_file(&ai.out, &xml)?;
        }
        Some(ai.out.clone())
    } else {
        None
    };

    let sw_manifest_path = if let Some(sw) = &opts.sw_manifest {
        let sw_base_owned = match sw.base_url.as_deref() {
            Some(raw) => ReleasePublicationLayout::from_base_url(raw, &channel, &version)?.base_url,
            None => layout.base_url.clone(),
        };
        let sw_doc = build_sw_manifest_from_dir(
            &sw.web_dir,
            &version,
            DEFAULT_SW_STRATEGY,
            &sw_base_owned,
            sw.cache_prefix.as_deref().unwrap_or("nv-sw"),
        )?;
        let mut json = serde_json::to_string_pretty(&sw_doc)
            .map_err(|e| format!("failed to serialize sw-manifest.json: {e}"))?;
        json.push('\n');
        let sw_name = sw
            .out
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("sw-manifest.json");
        plan.upsert_entry(ReleasePublicationEntry {
            relative_path: sw_name.to_owned(),
            object_key: layout.plan_feed_object_key(sw_name),
            public_url: layout.feed_url(sw_name),
            sha256: sha256_bytes_hex(json.as_bytes()),
            size_bytes: json.len() as u64,
            immutable: false,
        })?;
        if !opts.dry_run {
            write_text_file(&sw.out, &json)?;
        }
        Some(sw.out.clone())
    } else {
        None
    };

    if !opts.dry_run
        && let Some(out_dir) = opts.out.parent()
    {
        let plan_dir = if out_dir.as_os_str().is_empty() { Path::new(".") } else { out_dir };
        plan.upsert_and_write(plan_dir)?;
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

fn select_appinstaller_msix<'a>(
    ai: &AppInstallerEmitConfig,
    all_artifacts: &'a [ReleasePackageArtifact],
) -> Result<Option<&'a ReleasePackageArtifact>, String> {
    let candidates: Vec<&ReleasePackageArtifact> = all_artifacts
        .iter()
        .filter(|a| a.format.eq_ignore_ascii_case("msix"))
        .collect();
    if candidates.is_empty() {
        return Ok(None);
    }
    let filtered: Vec<&ReleasePackageArtifact> =
        if let Some(wanted_arch) = ai.processor_architecture.as_deref() {
            let norm_wanted = normalize_msix_arch(wanted_arch);
            candidates
                .into_iter()
                .filter(|a| {
                    let art_arch = a
                        .msix_identity
                        .as_ref()
                        .map(|id| normalize_msix_arch(&id.processor_arch))
                        .unwrap_or_else(|| normalize_msix_arch(&a.arch));
                    art_arch == norm_wanted
                })
                .collect()
        } else {
            candidates
        };

    match filtered.as_slice() {
        [] => {
            if let Some(wanted_arch) = ai.processor_architecture.as_deref() {
                Err(format!(
                    "no `.msix` artifact matched `--appinstaller-arch '{wanted_arch}'`"
                ))
            } else {
                Ok(None)
            }
        }
        [single] => Ok(Some(*single)),
        many => {
            if ai.msix_uri.is_some()
                && ai.identity_name.is_some()
                && ai.publisher.is_some()
                && ai.processor_architecture.is_some()
            {
                return Ok(None);
            }
            let listing: Vec<String> = many
                .iter()
                .map(|a| format!("{} (arch={})", a.filename, normalize_msix_arch(&a.arch)))
                .collect();
            Err(format!(
                "ambiguous multi-MSIX selection for .appinstaller (found: {}); \
                 specify `--appinstaller-arch <x64|arm64|x86|neutral>` or explicit `msix_uri`",
                listing.join(", ")
            ))
        }
    }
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
