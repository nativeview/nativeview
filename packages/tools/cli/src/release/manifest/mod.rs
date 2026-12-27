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
    derive_ed25519_public_key, parse_ed25519_public_key_input, sha256_bytes_hex, sha256_file_hex,
    sign_domain_ed25519, verify_domain_ed25519, NATIVE_MANIFEST_DOMAIN,
};
use super::layout::{
    ReleaseArtifactRole, ReleasePublicationEntry, ReleasePublicationLayout, ReleasePublicationPlan,
};
use super::sign::{resolve_private_key_der, sig_path_for, SHA256SUMS_FILENAME};
use super::staging::{
    publish_staged_generation, PublishTier, StagedFileSource, StagedGeneration,
    StagedPublicationFile,
};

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

    let (app_name, inferred_app_id, inferred_ver, inferred_channel, all_artifacts) =
        discover::load_release_artifacts(&opts.package_manifests, &opts.artifact_dirs)?;

    let resolved_app_id = match (
        opts.app_id.as_deref().map(str::trim).filter(|s| !s.is_empty()),
        inferred_app_id.as_deref().map(str::trim).filter(|s| !s.is_empty()),
    ) {
        (Some(explicit), Some(inferred)) if explicit != inferred => {
            return Err(format!(
                "app_id mismatch: explicit --app-id '{explicit}' contradicts package-artifacts.json app_id '{inferred}'"
            ));
        }
        (Some(explicit), _) => explicit.to_owned(),
        (None, Some(inferred)) => inferred.to_owned(),
        (None, None) => {
            return Err(
                "release manifest requires a non-empty `app_id` (via package-artifacts.json, `[app].id` in nativeview.toml, or `--app-id`)"
                    .to_owned(),
            );
        }
    };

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

    let plan_dir = opts
        .out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    if !opts.dry_run {
        // Validate BEFORE writing ANY feed or output file so a conflicting release directory
        // fails cleanly without corrupting existing files on disk.
        ReleasePublicationPlan::validate_dir_compatible(plan_dir, &resolved_app_id, &channel, &version)?;
    }

    let selected_artifacts = discover::select_native_platform_artifacts(&all_artifacts);
    let needs_absolute_base_url = !selected_artifacts.is_empty()
        || opts.sparkle.is_some()
        || opts.appinstaller.is_some()
        || opts.delta_dir.is_some();
    let layout = if opts.base_url.trim().is_empty() {
        if needs_absolute_base_url {
            return Err(
                "`nv release manifest` requires `--base-url <HTTPS_URL>` (or `[updater].endpoints` in nativeview.toml) when emitting desktop updater feeds (`latest.json`, `appcast.xml`, `.appinstaller`, or deltas)"
                    .to_owned(),
            );
        }
        ReleasePublicationLayout::for_s3(None, &channel, &version, false)?
    } else {
        ReleasePublicationLayout::from_base_url(&opts.base_url, &channel, &version)?
    };
    let mut plan = ReleasePublicationPlan::new(&resolved_app_id, &channel, &version, &layout);

    let discovered_deltas = match &opts.delta_dir {
        Some(dir) => discover::discover_deltas(dir, &layout)?,
        None => Vec::new(),
    };

    // Register ALL packaged file deliverables from `all_artifacts` (including mobile store
    // packages `.ipa`/`.aab`/`.apk`, desktop installers `.dmg`/`.pkg`/`.msix`/`.exe`/`.deb`/`.rpm`/
    // `.AppImage`, web archives, detached `.sig` sidecars, and `SHA256SUMS.txt`) so the closed
    // `release-plan.json` carries the COMPLETE multi-provider inventory while `latest.json` only
    // advertises updater-eligible payloads.
    register_all_packaged_artifacts_and_sidecars(
        opts,
        plan_dir,
        &version,
        &all_artifacts,
        &layout,
        &mut plan,
    )?;

    let mut platforms: BTreeMap<String, NativePlatformEntry> = BTreeMap::new();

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
                    target: Some(art.target.clone()),
                    arch: Some(art.arch.clone()),
                    role: ReleaseArtifactRole::ReleaseAsset,
                })?;
                register_sibling_sig_if_present(
                    plan_dir,
                    &version,
                    d_name,
                    opts.delta_dir.as_deref().map(|dd| dd.join(format!("{d_name}.sig"))).as_deref(),
                    &layout,
                    &mut plan,
                    Some(art.target.clone()),
                    Some(art.arch.clone()),
                    ReleaseArtifactRole::ReleaseAsset,
                )?;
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
            target: Some(art.target.clone()),
            arch: Some(art.arch.clone()),
            role: ReleaseArtifactRole::ReleaseAsset,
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

    let has_native_platforms = !platforms.is_empty();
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

    let mut staged: Vec<StagedPublicationFile> = Vec::new();
    let (manifest_json, signed, key_id) = if has_native_platforms {
        let payload_compact = serde_json::to_string(&payload)
            .map_err(|e| format!("failed to serialize native manifest payload: {e}"))?;
        let (json, is_signed, kid) = if let Some(ref der) = key_der {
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
        let latest_sha = sha256_bytes_hex(json.as_bytes());
        let latest_size = json.len() as u64;
        plan.upsert_entry(ReleasePublicationEntry {
            relative_path: latest_filename.to_owned(),
            local_path: Some(latest_filename.to_owned()),
            object_key: layout.plan_feed_object_key(latest_filename),
            public_url: layout.feed_url(latest_filename),
            sha256: latest_sha.clone(),
            size_bytes: latest_size,
            immutable: false,
            target: None,
            arch: None,
            role: ReleaseArtifactRole::ReleaseAsset,
        })?;
        staged.push(StagedPublicationFile {
            dest_path: opts.out.clone(),
            source: StagedFileSource::Bytes(json.as_bytes().to_vec()),
            expected_sha: latest_sha,
            expected_size: latest_size,
            tier: PublishTier::FinalFeed,
        });
        (json, is_signed, kid)
    } else {
        (String::new(), false, None)
    };

    let sparkle_path = feeds::emit_sparkle_feed(
        opts,
        &all_artifacts,
        &layout,
        &mut plan,
        &mut staged,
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
        &mut staged,
        Some(resolved_app_id.as_str()),
        &version,
    )?;

    let sw_manifest_path = match &opts.sw_manifest {
        Some(sw) => Some(feeds::emit_sw_manifest_feed(
            opts,
            sw,
            &layout,
            &mut plan,
            &mut staged,
            &resolved_app_id,
            &channel,
            &version,
        )?),
        None => None,
    };

    if !has_native_platforms && plan.files.is_empty() && sw_manifest_path.is_none() {
        return Err("no native update artifacts or publication deliverables found to publish".to_owned());
    }

    if !opts.dry_run {
        publish_staged_generation(StagedGeneration {
            plan_dir,
            candidate_plan: &plan,
            files: staged,
            verify_all_candidate_entries_staged: false,
        })?;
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

fn register_all_packaged_artifacts_and_sidecars(
    opts: &ManifestOptions,
    plan_dir: &Path,
    version: &str,
    all_artifacts: &[ReleasePackageArtifact],
    layout: &ReleasePublicationLayout,
    plan: &mut ReleasePublicationPlan,
) -> Result<(), String> {
    for art in all_artifacts {
        let is_dir_fmt = art.format.eq_ignore_ascii_case("app")
            || art.format.eq_ignore_ascii_case("xcarchive")
            || art.format.eq_ignore_ascii_case("pwa")
            || art.format.eq_ignore_ascii_case("extension");
        if is_dir_fmt {
            continue;
        }
        if opts.appinstaller.is_some() && art.format.eq_ignore_ascii_case("appinstaller") {
            continue;
        }
        if opts.sw_manifest.is_some() && art.format.eq_ignore_ascii_case("sw-manifest") {
            continue;
        }
        let is_store_pkg = art.format.eq_ignore_ascii_case("ipa")
            || art.format.eq_ignore_ascii_case("aab")
            || art.format.eq_ignore_ascii_case("apk");
        let role = if is_store_pkg {
            ReleaseArtifactRole::StorePackage
        } else {
            ReleaseArtifactRole::ReleaseAsset
        };
        let is_feed = art.format.eq_ignore_ascii_case("appinstaller")
            || art.format.eq_ignore_ascii_case("sw-manifest");
        let object_key = if is_feed {
            layout.plan_feed_object_key(&art.filename)
        } else {
            layout.plan_artifact_object_key(&art.filename)
        };
        let public_url = if is_feed {
            layout.feed_url(&art.filename)
        } else {
            layout.artifact_url(&art.filename)
        };
        plan.upsert_entry(ReleasePublicationEntry {
            relative_path: art.filename.clone(),
            local_path: Some(art.filename.clone()),
            object_key,
            public_url,
            sha256: art.sha256.clone(),
            size_bytes: art.size_bytes,
            immutable: !is_feed,
            target: Some(art.target.clone()),
            arch: Some(art.arch.clone()),
            role,
        })?;
        let hint_sig = art
            .signature_path
            .clone()
            .or_else(|| art.path.as_deref().map(sig_path_for));
        register_sibling_sig_if_present(
            plan_dir,
            version,
            &art.filename,
            hint_sig.as_deref(),
            layout,
            plan,
            Some(art.target.clone()),
            Some(art.arch.clone()),
            role,
        )?;
    }

    // Register `SHA256SUMS.txt` and `SHA256SUMS.txt.sig` when already staged in `plan_dir` or
    // `<plan_dir>/<version>` (e.g. `nv release sign --dir dist/publish` before `nv release manifest`).
    for name in [SHA256SUMS_FILENAME, "SHA256SUMS.txt.sig"] {
        if let Some((path, local_rel)) = locate_plan_dir_sidecar(plan_dir, version, name) {
            let (sha256, size_bytes) = sha256_file_hex(&path).map_err(|e| e.to_string())?;
            plan.upsert_entry(ReleasePublicationEntry {
                relative_path: name.to_owned(),
                local_path: Some(local_rel),
                object_key: layout.plan_artifact_object_key(name),
                public_url: layout.artifact_url(name),
                sha256,
                size_bytes,
                immutable: true,
                target: None,
                arch: None,
                role: ReleaseArtifactRole::ReleaseAsset,
            })?;
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn register_sibling_sig_if_present(
    plan_dir: &Path,
    version: &str,
    artifact_filename: &str,
    hint_sig: Option<&Path>,
    layout: &ReleasePublicationLayout,
    plan: &mut ReleasePublicationPlan,
    target: Option<String>,
    arch: Option<String>,
    role: ReleaseArtifactRole,
) -> Result<(), String> {
    let sig_name = format!("{artifact_filename}.sig");
    let located = locate_plan_dir_sidecar(plan_dir, version, &sig_name)
        .or_else(|| hint_sig.filter(|p| p.is_file()).map(|p| (p.to_path_buf(), sig_name.clone())));
    let Some((sig_path, local_rel)) = located else {
        return Ok(());
    };
    let (sha256, size_bytes) = sha256_file_hex(&sig_path).map_err(|e| e.to_string())?;
    plan.upsert_entry(ReleasePublicationEntry {
        relative_path: sig_name.clone(),
        local_path: Some(local_rel),
        object_key: layout.plan_artifact_object_key(&sig_name),
        public_url: layout.artifact_url(&sig_name),
        sha256,
        size_bytes,
        immutable: true,
        target,
        arch,
        role,
    })
}

fn locate_plan_dir_sidecar(
    plan_dir: &Path,
    version: &str,
    filename: &str,
) -> Option<(std::path::PathBuf, String)> {
    let versioned = plan_dir.join(version).join(filename);
    if versioned.is_file() {
        return Some((versioned, format!("{version}/{filename}")));
    }
    let direct = plan_dir.join(filename);
    if direct.is_file() {
        return Some((direct, filename.to_owned()));
    }
    None
}

fn current_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
