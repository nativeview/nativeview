//! Optional companion feed emitters (Sparkle 2 `appcast.xml`, Windows `.appinstaller` XML,
//! and Web `sw-manifest.json` + PWA tree staging) for `nv release manifest`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::release::crypto::{sha256_bytes_hex, sha256_file_hex};
use crate::release::emitters::{
    build_sw_manifest_from_dir, is_immutable_pwa_asset, normalize_msix_arch,
    render_appinstaller_xml, semver_to_msix_version, AppInstallerXmlOptions, DEFAULT_SW_STRATEGY,
};
use crate::release::layout::{
    ReleaseArtifactRole, ReleasePublicationEntry, ReleasePublicationLayout, ReleasePublicationPlan,
};
use crate::release::sign::{sig_path_for, sign_artifact_file_base64};
use crate::release::sparkle::{write_appcast_xml, SparkleAppcastOptions, SparkleReleaseItem};

use super::discover::{canonical_target_platform, sparkle_format_priority};
use super::types::{
    AppInstallerEmitConfig, ManifestOptions, ReleasePackageArtifact, SwManifestEmitConfig,
};

pub(super) fn write_text_file(path: &Path, content: &str) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
    }
    fs::write(path, content.as_bytes())
        .map_err(|e| format!("failed to write '{}': {e}", path.display()))
}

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
        local_path: Some(sp_name.to_owned()),
        object_key: layout.plan_feed_object_key(sp_name),
        public_url: layout.feed_url(sp_name),
        sha256: sha256_bytes_hex(report.xml.as_bytes()),
        size_bytes: report.xml.len() as u64,
        immutable: false,
        target: Some("macos".to_owned()),
        arch: None,
        role: ReleaseArtifactRole::ReleaseAsset,
    })?;
    Ok(Some(report.path))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn emit_appinstaller_feed(
    opts: &ManifestOptions,
    all_artifacts: &[ReleasePackageArtifact],
    layout: &ReleasePublicationLayout,
    plan: &mut ReleasePublicationPlan,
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
    plan.upsert_entry(ReleasePublicationEntry {
        relative_path: ai_filename.to_owned(),
        local_path: Some(ai_filename.to_owned()),
        object_key: layout.plan_feed_object_key(ai_filename),
        public_url: appinstaller_uri,
        sha256: sha256_bytes_hex(xml.as_bytes()),
        size_bytes: xml.len() as u64,
        immutable: false,
        target: Some("windows".to_owned()),
        arch: None,
        role: ReleaseArtifactRole::ReleaseAsset,
    })?;
    if !opts.dry_run {
        write_text_file(&ai.out, &xml)?;
    }
    Ok(Some(ai.out.clone()))
}

pub(super) fn emit_sw_manifest_feed(
    opts: &ManifestOptions,
    sw: &SwManifestEmitConfig,
    layout: &ReleasePublicationLayout,
    plan: &mut ReleasePublicationPlan,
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
    let sw_doc = build_sw_manifest_from_dir(
        &sw.web_dir,
        version,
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

    // Register every operational PWA asset from `sw.web_dir` (content-addressed/hashed files
    // immutable; mutable web entrypoints like `index.html`, unhashed `*.js`/`*.wasm`, `sw.js`,
    // and `sw-manifest.json` strictly `immutable = false`) so closed `release-plan.json` S3
    // deploys match `sw-manifest.json` precache URLs 1:1 without duplicate `sw-manifest.json`
    // collisions in GitHub's flat namespace.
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
        plan.upsert_entry(ReleasePublicationEntry {
            relative_path: local_rel.clone(),
            local_path: Some(local_rel.clone()),
            object_key: layout.plan_feed_object_key(&local_rel),
            public_url: layout.feed_url(&local_rel),
            sha256: sha,
            size_bytes: size,
            immutable: is_immutable_pwa_asset(&rel),
            target: Some("web".to_owned()),
            arch: Some("wasm32".to_owned()),
            role: ReleaseArtifactRole::PwaAsset,
        })?;
        if !opts.dry_run {
            let dst = plan_dir.join(&local_rel);
            let same = matches!(
                (fs::canonicalize(&src_path), fs::canonicalize(&dst)),
                (Ok(a), Ok(b)) if a == b
            );
            if !same {
                if let Some(parent) = dst.parent() {
                    fs::create_dir_all(parent)
                        .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
                }
                fs::copy(&src_path, &dst).map_err(|e| {
                    format!(
                        "failed staging PWA asset '{}' -> '{}': {e}",
                        src_path.display(),
                        dst.display()
                    )
                })?;
            }
        }
    }
    if has_pwa_files {
        let pwa_sw_rel = format!("pwa/{sw_name}");
        plan.upsert_entry(ReleasePublicationEntry {
            relative_path: pwa_sw_rel.clone(),
            local_path: Some(pwa_sw_rel.clone()),
            object_key: layout.plan_feed_object_key(&pwa_sw_rel),
            public_url: layout.feed_url(&pwa_sw_rel),
            sha256: sha256_bytes_hex(json.as_bytes()),
            size_bytes: json.len() as u64,
            immutable: false,
            target: Some("web".to_owned()),
            arch: Some("wasm32".to_owned()),
            role: ReleaseArtifactRole::PwaAsset,
        })?;
        if !opts.dry_run {
            write_text_file(&plan_dir.join(&pwa_sw_rel), &json)?;
        }
    } else {
        plan.upsert_entry(ReleasePublicationEntry {
            relative_path: sw_name.to_owned(),
            local_path: Some(sw_name.to_owned()),
            object_key: layout.plan_feed_object_key(sw_name),
            public_url: layout.feed_url(sw_name),
            sha256: sha256_bytes_hex(json.as_bytes()),
            size_bytes: json.len() as u64,
            immutable: false,
            target: Some("web".to_owned()),
            arch: Some("wasm32".to_owned()),
            role: ReleaseArtifactRole::ReleaseAsset,
        })?;
    }

    if !opts.dry_run {
        write_text_file(&sw.out, &json)?;
    }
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
