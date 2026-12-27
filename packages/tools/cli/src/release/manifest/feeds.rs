//! Optional companion feed emitters (Sparkle 2 `appcast.xml`, Windows `.appinstaller` XML,
//! and Web `sw-manifest.json` + PWA tree staging) for `nv release manifest`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::release::crypto::{sha256_bytes_hex, sha256_file_hex};
use crate::release::emitters::{
    build_sw_manifest_from_dir, is_immutable_pwa_asset, normalize_msix_arch,
    render_appinstaller_xml, resolve_sw_cache_prefix, semver_to_msix_version,
    AppInstallerXmlOptions, SwManifest, DEFAULT_SW_STRATEGY, SW_MANIFEST_FILENAME,
    SW_SCRIPT_FILENAME,
};
use crate::release::layout::{
    ReleaseArtifactRole, ReleasePublicationEntry, ReleasePublicationLayout, ReleasePublicationPlan,
};
use crate::release::sign::{sig_path_for, sign_artifact_file_base64};
use crate::release::sparkle::{render_appcast_xml, SparkleAppcastOptions, SparkleReleaseItem};
use crate::release::staging::{PublishTier, StagedFileSource, StagedPublicationFile};

use super::discover::{canonical_target_platform, sparkle_format_priority};
use super::types::{
    AppInstallerEmitConfig, ManifestOptions, ReleasePackageArtifact, SwManifestEmitConfig,
};

fn resolve_sparkle_build_version(
    build_number: Option<&str>,
    sequence: u64,
) -> Result<String, String> {
    if let Some(raw) = build_number.map(str::trim).filter(|s| !s.is_empty()) {
        if !raw.bytes().all(|b| b.is_ascii_digit() || b == b'.')
            || raw.starts_with('.')
            || raw.ends_with('.')
            || raw.contains("..")
        {
            return Err(format!(
                "invalid Sparkle --build-number '{raw}' (expected CFBundleVersion matching [0-9.]+)"
            ));
        }
        return Ok(raw.to_owned());
    }
    Ok(sequence.to_string())
}

fn resolve_artifact_ed_signature(
    art: &ReleasePackageArtifact,
    key_der: Option<&[u8]>,
) -> Result<Option<String>, String> {
    if let Some(sig_path) = &art.signature_path
        && sig_path.is_file()
    {
        let raw = fs::read_to_string(sig_path)
            .map_err(|e| format!("failed to read '{}': {e}", sig_path.display()))?;
        return Ok(Some(raw.trim().to_owned()));
    }
    if let Some(p) = &art.path {
        let sibling_sig = sig_path_for(p);
        if sibling_sig.is_file() {
            let raw = fs::read_to_string(&sibling_sig)
                .map_err(|e| format!("failed to read '{}': {e}", sibling_sig.display()))?;
            return Ok(Some(raw.trim().to_owned()));
        }
        if let Some(der) = key_der
            && p.is_file()
        {
            return Ok(Some(sign_artifact_file_base64(der, p)?));
        }
    }
    Ok(None)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn emit_sparkle_feed(
    opts: &ManifestOptions,
    all_artifacts: &[ReleasePackageArtifact],
    layout: &ReleasePublicationLayout,
    plan: &mut ReleasePublicationPlan,
    staged: &mut Vec<StagedPublicationFile>,
    app_name: Option<&str>,
    version: &str,
    published_at: u64,
    notes: Option<&str>,
    channel: &str,
    key_der: Option<&[u8]>,
) -> Result<Option<PathBuf>, String> {
    let Some(sp) = &opts.sparkle else {
        return Ok(None);
    };
    let sparkle_version = resolve_sparkle_build_version(sp.build_number.as_deref(), opts.sequence)?;

    // Select the best Sparkle-compatible macOS archive per canonical macOS platform key
    // (.dmg, .zip, .tar.xz, .pkg, .tar.gz); `.tar.zst` is excluded outright.
    let mut sparkle_selected: BTreeMap<String, &ReleasePackageArtifact> = BTreeMap::new();
    for art in all_artifacts {
        let target_key = canonical_target_platform(&art.target, &art.arch);
        if !target_key.starts_with("macos-") {
            continue;
        }
        let Some(prio) = sparkle_format_priority(&art.format) else {
            continue;
        };
        let replace = match sparkle_selected.get(&target_key) {
            None => true,
            Some(prev) => sparkle_format_priority(&prev.format).is_none_or(|p| prio > p),
        };
        if replace {
            sparkle_selected.insert(target_key, art);
        }
    }

    let mut items = Vec::new();
    let mut seen_urls = BTreeSet::new();
    for art in sparkle_selected.values() {
        let url = layout.artifact_url(&art.filename);
        if !seen_urls.insert(url.clone()) {
            continue;
        }
        let ed_signature = resolve_artifact_ed_signature(art, key_der)?;
        // Never advertise NVDELTA1 (.nvdelta) patches under <sparkle:deltas>: Sparkle 2 only
        // understands its own BinaryDelta format.
        items.push(SparkleReleaseItem {
            title: format!("Version {version}"),
            version: sparkle_version.clone(),
            short_version: version.to_owned(),
            published_at: Some(published_at),
            release_notes: notes.map(str::to_owned),
            minimum_system_version: sp.minimum_system_version.clone(),
            channel: Some(channel.to_owned()),
            url: url.clone(),
            length: art.size_bytes,
            ed_signature,
            os: Some("macos".to_owned()),
            mime_type: art.content_type.clone(),
            deltas: Vec::new(),
        });
        plan.upsert_entry(ReleasePublicationEntry {
            relative_path: art.filename.clone(),
            local_path: Some(art.filename.clone()),
            object_key: layout.plan_artifact_object_key(&art.filename),
            public_url: url,
            sha256: art.sha256.clone(),
            size_bytes: art.size_bytes,
            immutable: true,
            target: Some(art.target.clone()),
            arch: Some(art.arch.clone()),
            role: ReleaseArtifactRole::ReleaseAsset,
        })?;
    }
    if items.is_empty() {
        return Err(
            "Sparkle appcast requested, but no Sparkle-compatible macOS archive (.dmg, .zip, .pkg, .tar.xz, .tar.gz) was found (.tar.zst is not supported by Sparkle)"
                .to_owned(),
        );
    }

    let title = sp
        .title
        .clone()
        .unwrap_or_else(|| format!("{} Releases", app_name.unwrap_or("NativeView App")));
    let xml = render_appcast_xml(&SparkleAppcastOptions {
        title,
        link: sp.link.clone(),
        description: None,
        language: Some("en".to_owned()),
        items,
    })?;
    let sp_name = sp.out.file_name().and_then(|n| n.to_str()).unwrap_or("appcast.xml");
    let xml_sha = sha256_bytes_hex(xml.as_bytes());
    let xml_size = xml.len() as u64;
    plan.upsert_entry(ReleasePublicationEntry {
        relative_path: sp_name.to_owned(),
        local_path: Some(sp_name.to_owned()),
        object_key: layout.plan_feed_object_key(sp_name),
        public_url: layout.feed_url(sp_name),
        sha256: xml_sha.clone(),
        size_bytes: xml_size,
        immutable: false,
        target: Some("macos".to_owned()),
        arch: None,
        role: ReleaseArtifactRole::ReleaseAsset,
    })?;
    staged.push(StagedPublicationFile {
        dest_path: sp.out.clone(),
        source: StagedFileSource::Bytes(xml.into_bytes()),
        expected_sha: xml_sha,
        expected_size: xml_size,
        tier: PublishTier::Feed,
    });
    Ok(Some(sp.out.clone()))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn emit_appinstaller_feed(
    opts: &ManifestOptions,
    all_artifacts: &[ReleasePackageArtifact],
    layout: &ReleasePublicationLayout,
    plan: &mut ReleasePublicationPlan,
    staged: &mut Vec<StagedPublicationFile>,
    app_id: Option<&str>,
    version: &str,
) -> Result<Option<PathBuf>, String> {
    let Some(ai) = &opts.appinstaller else {
        return Ok(None);
    };
    let msix_art = select_appinstaller_msix(ai, all_artifacts)?;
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
        .or_else(|| app_id.map(str::to_owned))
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
        .unwrap_or_else(|| semver_to_msix_version(version));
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
            local_path: Some(msix.filename.clone()),
            object_key: layout.plan_artifact_object_key(&msix.filename),
            public_url: msix_uri,
            sha256: msix.sha256.clone(),
            size_bytes: msix.size_bytes,
            immutable: true,
            target: Some(msix.target.clone()),
            arch: Some(msix.arch.clone()),
            role: ReleaseArtifactRole::ReleaseAsset,
        })?;
    }
    let xml_sha = sha256_bytes_hex(xml.as_bytes());
    let xml_size = xml.len() as u64;
    plan.upsert_entry(ReleasePublicationEntry {
        relative_path: ai_filename.to_owned(),
        local_path: Some(ai_filename.to_owned()),
        object_key: layout.plan_feed_object_key(ai_filename),
        public_url: appinstaller_uri,
        sha256: xml_sha.clone(),
        size_bytes: xml_size,
        immutable: false,
        target: Some("windows".to_owned()),
        arch: None,
        role: ReleaseArtifactRole::ReleaseAsset,
    })?;
    staged.push(StagedPublicationFile {
        dest_path: ai.out.clone(),
        source: StagedFileSource::Bytes(xml.into_bytes()),
        expected_sha: xml_sha,
        expected_size: xml_size,
        tier: PublishTier::Feed,
    });
    Ok(Some(ai.out.clone()))
}

fn extract_js_const_string(js: &str, const_name: &str) -> Option<String> {
    let needle = format!("const {const_name}");
    for line in js.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix(&needle) else {
            continue;
        };
        let Some((_, rhs)) = rest.split_once('=') else {
            continue;
        };
        let literal = rhs.trim().trim_end_matches(';').trim();
        if let Ok(parsed) = serde_json::from_str::<String>(literal)
            && !parsed.trim().is_empty()
        {
            return Some(parsed);
        }
    }
    None
}

fn resolve_aligned_sw_metadata(
    sw: &SwManifestEmitConfig,
    app_id: &str,
) -> Result<(String, String), String> {
    let sw_js_path = sw.web_dir.join(SW_SCRIPT_FILENAME);
    let (embedded_prefix, embedded_strategy) = if sw_js_path.is_file() {
        let js = fs::read_to_string(&sw_js_path)
            .map_err(|e| format!("failed to read '{}': {e}", sw_js_path.display()))?;
        (
            extract_js_const_string(&js, "NV_CACHE_PREFIX"),
            extract_js_const_string(&js, "NV_SW_STRATEGY"),
        )
    } else {
        (None, None)
    };

    let existing_manifest_path = sw.web_dir.join(SW_MANIFEST_FILENAME);
    let existing_doc = if existing_manifest_path.is_file() {
        fs::read_to_string(&existing_manifest_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<SwManifest>(&raw).ok())
    } else {
        None
    };

    let cache_prefix = if let Some(explicit) =
        sw.cache_prefix.as_deref().map(str::trim).filter(|s| !s.is_empty())
    {
        if let Some(ref emb) = embedded_prefix
            && emb != explicit
        {
            return Err(format!(
                "Service Worker cache prefix mismatch: configured '{explicit}' contradicts NV_CACHE_PREFIX='{emb}' embedded in '{}'",
                sw_js_path.display()
            ));
        }
        explicit.to_owned()
    } else if let Some(emb) = embedded_prefix {
        emb
    } else if let Some(ref doc) = existing_doc {
        doc.cache_prefix().to_owned()
    } else {
        resolve_sw_cache_prefix(None, Some(app_id))
    };

    let strategy = embedded_strategy
        .or_else(|| existing_doc.map(|d| d.strategy))
        .unwrap_or_else(|| DEFAULT_SW_STRATEGY.to_owned());

    Ok((cache_prefix, strategy))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn emit_sw_manifest_feed(
    opts: &ManifestOptions,
    sw: &SwManifestEmitConfig,
    layout: &ReleasePublicationLayout,
    plan: &mut ReleasePublicationPlan,
    staged: &mut Vec<StagedPublicationFile>,
    app_id: &str,
    channel: &str,
    version: &str,
) -> Result<PathBuf, String> {
    let mut pwa_files = Vec::new();
    collect_pwa_files_recursive(&sw.web_dir, &sw.web_dir, &mut pwa_files)?;
    let has_pwa_files = !pwa_files.is_empty();

    let sw_base_owned = match sw.base_url.as_deref() {
        Some(raw) => {
            let custom = ReleasePublicationLayout::from_base_url(raw, channel, version)?;
            if custom.include_channel_segment {
                format!("{}/{}", custom.base_url, custom.channel)
            } else {
                custom.base_url
            }
        }
        None if has_pwa_files => layout.feed_url("pwa"),
        None => layout.base_url.clone(),
    };
    let (cache_prefix, strategy) = resolve_aligned_sw_metadata(sw, app_id)?;
    let sw_doc = build_sw_manifest_from_dir(
        &sw.web_dir,
        version,
        &strategy,
        &sw_base_owned,
        &cache_prefix,
    )?;
    let mut json = serde_json::to_string_pretty(&sw_doc)
        .map_err(|e| format!("failed to serialize sw-manifest.json: {e}"))?;
    json.push('\n');
    let sw_name = sw
        .out
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(SW_MANIFEST_FILENAME);

    let plan_dir = opts
        .out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    for (rel, src_path) in pwa_files {
        if rel == sw_name {
            continue;
        }
        let (sha, size) = sha256_file_hex(&src_path).map_err(|e| e.to_string())?;
        let local_rel = format!("pwa/{rel}");
        let immutable = is_immutable_pwa_asset(&rel);
        plan.upsert_entry(ReleasePublicationEntry {
            relative_path: local_rel.clone(),
            local_path: Some(local_rel.clone()),
            object_key: layout.plan_feed_object_key(&local_rel),
            public_url: layout.feed_url(&local_rel),
            sha256: sha.clone(),
            size_bytes: size,
            immutable,
            target: Some("web".to_owned()),
            arch: Some("wasm32".to_owned()),
            role: ReleaseArtifactRole::PwaAsset,
        })?;
        let tier = if immutable {
            PublishTier::Immutable
        } else if rel.eq_ignore_ascii_case(SW_SCRIPT_FILENAME)
            || rel.rsplit('/').next().is_some_and(|n| n.eq_ignore_ascii_case(SW_SCRIPT_FILENAME))
        {
            PublishTier::ServiceWorker
        } else {
            PublishTier::MutableAsset
        };
        staged.push(StagedPublicationFile {
            dest_path: plan_dir.join(&local_rel),
            source: StagedFileSource::CopyFrom(src_path),
            expected_sha: sha,
            expected_size: size,
            tier,
        });
    }
    let sw_json_sha = sha256_bytes_hex(json.as_bytes());
    let sw_json_size = json.len() as u64;
    if has_pwa_files {
        let pwa_sw_rel = format!("pwa/{sw_name}");
        plan.upsert_entry(ReleasePublicationEntry {
            relative_path: pwa_sw_rel.clone(),
            local_path: Some(pwa_sw_rel.clone()),
            object_key: layout.plan_feed_object_key(&pwa_sw_rel),
            public_url: layout.feed_url(&pwa_sw_rel),
            sha256: sw_json_sha.clone(),
            size_bytes: sw_json_size,
            immutable: false,
            target: Some("web".to_owned()),
            arch: Some("wasm32".to_owned()),
            role: ReleaseArtifactRole::PwaAsset,
        })?;
        staged.push(StagedPublicationFile {
            dest_path: plan_dir.join(&pwa_sw_rel),
            source: StagedFileSource::Bytes(json.as_bytes().to_vec()),
            expected_sha: sw_json_sha.clone(),
            expected_size: sw_json_size,
            tier: PublishTier::Feed,
        });
    } else {
        plan.upsert_entry(ReleasePublicationEntry {
            relative_path: sw_name.to_owned(),
            local_path: Some(sw_name.to_owned()),
            object_key: layout.plan_feed_object_key(sw_name),
            public_url: layout.feed_url(sw_name),
            sha256: sw_json_sha.clone(),
            size_bytes: sw_json_size,
            immutable: false,
            target: Some("web".to_owned()),
            arch: Some("wasm32".to_owned()),
            role: ReleaseArtifactRole::ReleaseAsset,
        })?;
    }

    staged.push(StagedPublicationFile {
        dest_path: sw.out.clone(),
        source: StagedFileSource::Bytes(json.into_bytes()),
        expected_sha: sw_json_sha,
        expected_size: sw_json_size,
        tier: PublishTier::Feed,
    });
    Ok(sw.out.clone())
}

fn collect_pwa_files_recursive(
    root: &Path,
    current: &Path,
    out: &mut Vec<(String, PathBuf)>,
) -> Result<(), String> {
    if !current.is_dir() {
        return Ok(());
    }
    let mut entries: Vec<PathBuf> = fs::read_dir(current)
        .map_err(|e| format!("failed to read '{}': {e}", current.display()))?
        .flatten()
        .map(|e| e.path())
        .collect();
    entries.sort();
    for path in entries {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            collect_pwa_files_recursive(root, &path, out)?;
        } else if path.is_file() {
            let rel = path
                .strip_prefix(root)
                .map_err(|e| format!("failed to relativize '{}': {e}", path.display()))?
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            out.push((rel, path));
        }
    }
    Ok(())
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
