//! Artifact loading, delta discovery, target platform normalization, and Sparkle item assembly
//! for `nv release manifest`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use nativeview_hash::{hex_lower, is_sha256_hex};

use crate::release::crypto::sha256_file_hex;
use crate::release::delta::{parse_nvdelta_header, DeltaIndex, DELTA_INDEX_FILENAME};
use crate::release::sign::{sig_path_for, sign_artifact_file_base64};
use crate::release::sparkle::{SparkleDeltaItem, SparkleReleaseItem};

use super::types::{ReleasePackageArtifact, ReleasePackageManifest};

pub(super) struct DiscoveredDelta {
    pub from_version: String,
    pub url: String,
    pub delta_sha256: String,
    pub target_sha256: String,
    pub size_bytes: u64,
    pub path: PathBuf,
}

pub(super) type LoadedArtifacts = (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Vec<ReleasePackageArtifact>,
);

/// Normalizes `(target, arch)` into `nativeview-updater`'s canonical `<os>-<arch>` platform key
/// (`macos-arm64`, `macos-x86_64`, `windows-x86_64`, `windows-arm64`, `linux-x86_64`, `linux-arm64`).
#[must_use]
pub fn canonical_target_platform(target: &str, arch: &str) -> String {
    let os = match target.trim().to_ascii_lowercase().as_str() {
        "darwin" | "osx" | "macos" => "macos",
        "win" | "win32" | "windows" => "windows",
        "linux" => "linux",
        "ios" => "ios",
        "android" => "android",
        "web" => "web",
        other => return format!("{other}-{}", normalize_arch(arch)),
    };
    format!("{os}-{}", normalize_arch(arch))
}

fn normalize_arch(arch: &str) -> String {
    match arch.trim().to_ascii_lowercase().as_str() {
        "aarch64" | "arm64" | "arm64-v8a" => "arm64".to_owned(),
        "x86_64" | "x64" | "amd64" => "x86_64".to_owned(),
        "x86" | "i686" => "x86".to_owned(),
        "universal" | "universal2" => "universal".to_owned(),
        "wasm32" | "wasm" => "wasm32".to_owned(),
        other => other.to_owned(),
    }
}

pub(super) fn is_native_updater_artifact(art: &ReleasePackageArtifact) -> bool {
    matches!(
        art.target.to_ascii_lowercase().as_str(),
        "macos" | "darwin" | "windows" | "linux"
    ) && matches!(
        art.format.to_ascii_lowercase().as_str(),
        "tar-zst"
            | "tar.zst"
            | "dmg"
            | "zip"
            | "appimage"
            | "msix"
            | "exe-installer"
            | "exe"
            | "pkg"
            | "deb"
            | "rpm"
    )
}

pub(super) fn updater_format_priority(format: &str) -> u8 {
    match format.to_ascii_lowercase().as_str() {
        "tar-zst" | "tar.zst" => 100,
        "appimage" => 95,
        "zip" => 90,
        "dmg" => 85,
        "msix" => 80,
        "exe-installer" | "exe" => 70,
        "pkg" | "deb" | "rpm" => 60,
        _ => 10,
    }
}

pub(super) fn discover_deltas(
    delta_dir: &Path,
    base_url: &str,
) -> Result<Vec<DiscoveredDelta>, String> {
    if !delta_dir.is_dir() {
        return Err(format!("delta_dir does not exist: '{}'", delta_dir.display()));
    }
    let index_path = delta_dir.join(DELTA_INDEX_FILENAME);
    if index_path.is_file() {
        let raw = fs::read_to_string(&index_path)
            .map_err(|e| format!("failed to read '{}': {e}", index_path.display()))?;
        let idx: DeltaIndex = serde_json::from_str(&raw)
            .map_err(|e| format!("invalid '{}': {e}", index_path.display()))?;
        let mut out = Vec::with_capacity(idx.deltas.len());
        for entry in idx.deltas {
            out.push(DiscoveredDelta {
                from_version: entry.from_version,
                url: format!("{base_url}/{}", entry.filename),
                delta_sha256: entry.sha256,
                target_sha256: entry.target_sha256,
                size_bytes: entry.size_bytes,
                path: delta_dir.join(&entry.filename),
            });
        }
        return Ok(out);
    }

    let mut out = Vec::new();
    let mut entries: Vec<PathBuf> = fs::read_dir(delta_dir)
        .map_err(|e| format!("failed to read '{}': {e}", delta_dir.display()))?
        .filter_map(|e| e.ok().map(|v| v.path()))
        .collect();
    entries.sort();

    for path in entries {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !name.ends_with(".nvdelta") || !path.is_file() {
            continue;
        }
        let bytes = fs::read(&path)
            .map_err(|e| format!("failed to read delta '{}': {e}", path.display()))?;
        let hdr = parse_nvdelta_header(&bytes)?;
        let (delta_sha256, size_bytes) = sha256_file_hex(&path).map_err(|e| e.to_string())?;
        let from_version = extract_from_version_from_delta_name(name).ok_or_else(|| {
            format!(
                "cannot infer `from_version` from delta filename '{name}' (expected `.from-<ver>.nvdelta` or `delta-index.json`)"
            )
        })?;
        out.push(DiscoveredDelta {
            from_version,
            url: format!("{base_url}/{name}"),
            delta_sha256,
            target_sha256: hex_lower(&hdr.target_sha256),
            size_bytes,
            path,
        });
    }
    Ok(out)
}

fn extract_from_version_from_delta_name(name: &str) -> Option<String> {
    let stem = name.strip_suffix(".nvdelta")?;
    let (_, after) = stem.rsplit_once(".from-").or_else(|| stem.rsplit_once("-from-"))?;
    if after.is_empty() { None } else { Some(after.to_owned()) }
}

pub(super) fn load_release_artifacts(
    manifest_paths: &[PathBuf],
    artifact_dirs: &[PathBuf],
) -> Result<LoadedArtifacts, String> {
    let mut app_name = None;
    let mut app_id = None;
    let mut version = None;
    let mut channel = None;
    let mut artifacts = Vec::new();

    for path in manifest_paths {
        let raw = fs::read_to_string(path)
            .map_err(|e| format!("failed to read '{}': {e}", path.display()))?;
        let pm: ReleasePackageManifest = serde_json::from_str(&raw)
            .map_err(|e| format!("invalid package-artifacts.json '{}': {e}", path.display()))?;
        if pm.schema_version != 1 {
            return Err(format!(
                "unsupported package-artifacts.json schema_version {} in '{}'",
                pm.schema_version,
                path.display()
            ));
        }
        if let Some(prev) = &version
            && prev != &pm.version
        {
            return Err(format!(
                "conflicting versions across package manifests: '{prev}' vs '{}' ('{}')",
                pm.version,
                path.display()
            ));
        }
        app_name.get_or_insert(pm.app_name);
        app_id.get_or_insert(pm.app_id);
        version.get_or_insert(pm.version);
        channel.get_or_insert(pm.channel);
        for mut art in pm.artifacts {
            let norm_sha = art.sha256.to_ascii_lowercase();
            if !is_sha256_hex(&norm_sha) {
                return Err(format!(
                    "invalid sha256 '{}' for artifact '{}' in '{}'",
                    art.sha256,
                    art.filename,
                    path.display()
                ));
            }
            art.sha256 = norm_sha;
            if art.path.as_ref().is_none_or(|p| !p.is_file())
                && let Some(dir) = path.parent()
            {
                let candidate = dir.join(&art.filename);
                if candidate.is_file() {
                    art.path = Some(candidate);
                }
            }
            artifacts.push(art);
        }
    }

    for dir in artifact_dirs {
        if !dir.is_dir() {
            return Err(format!("artifact directory not found: '{}'", dir.display()));
        }
        let manifest_in_dir = dir.join("package-artifacts.json");
        if manifest_in_dir.is_file() && !manifest_paths.iter().any(|p| p == &manifest_in_dir) {
            let (n, id, v, c, mut dir_arts) = load_release_artifacts(&[manifest_in_dir], &[])?;
            if app_name.is_none() {
                app_name = n;
            }
            if app_id.is_none() {
                app_id = id;
            }
            if version.is_none() {
                version = v;
            }
            if channel.is_none() {
                channel = c;
            }
            artifacts.append(&mut dir_arts);
            continue;
        }
        let mut entries: Vec<PathBuf> = fs::read_dir(dir)
            .map_err(|e| format!("failed to read '{}': {e}", dir.display()))?
            .filter_map(|e| e.ok().map(|v| v.path()))
            .collect();
        entries.sort();
        for path in entries {
            if !path.is_file() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|n| n.to_str()).map(str::to_owned) else {
                continue;
            };
            let Some((target, arch, format)) = infer_artifact_metadata(&name) else {
                continue;
            };
            let (sha256, size_bytes) = sha256_file_hex(&path).map_err(|e| e.to_string())?;
            artifacts.push(ReleasePackageArtifact {
                format: format.to_owned(),
                target: target.to_owned(),
                arch: arch.to_owned(),
                path: Some(path),
                filename: name,
                sha256,
                size_bytes,
                signed: false,
                signature_path: None,
                content_type: Some("application/octet-stream".to_owned()),
            });
        }
    }

    Ok((app_name, app_id, version, channel, artifacts))
}

fn infer_artifact_metadata(name: &str) -> Option<(&'static str, &'static str, &'static str)> {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".sig")
        || lower.ends_with(".nvdelta")
        || lower.ends_with(".json")
        || lower.ends_with(".xml")
        || lower.ends_with(".txt")
        || lower.ends_with(".appinstaller")
    {
        return None;
    }
    let format = if lower.ends_with(".tar.zst") {
        "tar-zst"
    } else if lower.ends_with(".dmg") {
        "dmg"
    } else if lower.ends_with(".pkg") {
        "pkg"
    } else if lower.ends_with(".msix") {
        "msix"
    } else if lower.ends_with(".appimage") {
        "appimage"
    } else if lower.ends_with(".deb") {
        "deb"
    } else if lower.ends_with(".rpm") {
        "rpm"
    } else if lower.ends_with(".zip") {
        "zip"
    } else if lower.ends_with(".exe") {
        "exe-installer"
    } else {
        return None;
    };

    let target = if lower.contains("macos")
        || lower.contains("darwin")
        || matches!(format, "dmg" | "pkg")
    {
        "macos"
    } else if lower.contains("windows")
        || lower.contains("win64")
        || matches!(format, "msix" | "exe-installer")
    {
        "windows"
    } else if lower.contains("linux") || matches!(format, "appimage" | "deb" | "rpm") {
        "linux"
    } else {
        return None;
    };

    let arch = if lower.contains("universal") {
        "universal"
    } else if lower.contains("arm64") || lower.contains("aarch64") {
        "arm64"
    } else if lower.contains("x86_64") || lower.contains("x64") || lower.contains("amd64") {
        "x86_64"
    } else {
        "x86_64"
    };
    Some((target, arch, format))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_sparkle_items(
    selected_artifacts: &BTreeMap<String, ReleasePackageArtifact>,
    discovered_deltas: &[DiscoveredDelta],
    base_url: &str,
    version: &str,
    sequence: u64,
    published_at: u64,
    notes: Option<&str>,
    channel: &str,
    min_system_version: Option<&str>,
    key_der: Option<&[u8]>,
) -> Result<Vec<SparkleReleaseItem>, String> {
    let mut items = Vec::new();
    let mut seen_urls = BTreeSet::new();
    for (platform_key, art) in selected_artifacts {
        if !platform_key.starts_with("macos-") {
            continue;
        }
        let url = format!("{base_url}/{}", art.filename);
        if !seen_urls.insert(url.clone()) {
            continue;
        }
        let ed_signature = resolve_artifact_ed_signature(art, key_der)?;
        let mut deltas = Vec::new();
        for d in discovered_deltas {
            if d.target_sha256 == art.sha256 {
                let d_sig = resolve_file_ed_signature(&d.path, key_der)?;
                deltas.push(SparkleDeltaItem {
                    from_version: d.from_version.clone(),
                    url: d.url.clone(),
                    length: d.size_bytes,
                    ed_signature: d_sig,
                });
            }
        }
        items.push(SparkleReleaseItem {
            title: format!("Version {version}"),
            version: sequence.to_string(),
            short_version: version.to_owned(),
            published_at: Some(published_at),
            release_notes: notes.map(str::to_owned),
            minimum_system_version: min_system_version.map(str::to_owned),
            channel: Some(channel.to_owned()),
            url,
            length: art.size_bytes,
            ed_signature,
            os: Some("macos".to_owned()),
            mime_type: art.content_type.clone(),
            deltas,
        });
    }
    if items.is_empty() {
        return Err(
            "Sparkle appcast requested, but no macOS release artifacts were found".to_owned(),
        );
    }
    Ok(items)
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
        return resolve_file_ed_signature(p, key_der);
    }
    Ok(None)
}

fn resolve_file_ed_signature(path: &Path, key_der: Option<&[u8]>) -> Result<Option<String>, String> {
    let sibling_sig = sig_path_for(path);
    if sibling_sig.is_file() {
        let raw = fs::read_to_string(&sibling_sig)
            .map_err(|e| format!("failed to read '{}': {e}", sibling_sig.display()))?;
        return Ok(Some(raw.trim().to_owned()));
    }
    if let Some(der) = key_der
        && path.is_file()
    {
        return Ok(Some(sign_artifact_file_base64(der, path)?));
    }
    Ok(None)
}
