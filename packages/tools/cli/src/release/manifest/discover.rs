//! Artifact loading, delta discovery, and target platform normalization for
//! `nv release manifest`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use nativeview_hash::{hex_lower, is_sha256_hex};

use crate::release::crypto::sha256_file_hex;
use crate::release::delta::{parse_nvdelta_header, DeltaIndex, DELTA_INDEX_FILENAME};
use crate::release::layout::ReleasePublicationLayout;

use super::types::{ReleasePackageArtifact, ReleasePackageManifest};

pub(super) struct DiscoveredDelta {
    pub from_version: String,
    pub url: String,
    pub delta_sha256: String,
    pub target_sha256: String,
    pub size_bytes: u64,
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
    let t = target.trim();
    let os = if t.eq_ignore_ascii_case("darwin")
        || t.eq_ignore_ascii_case("osx")
        || t.eq_ignore_ascii_case("macos")
    {
        "macos"
    } else if t.eq_ignore_ascii_case("win")
        || t.eq_ignore_ascii_case("win32")
        || t.eq_ignore_ascii_case("windows")
    {
        "windows"
    } else if t.eq_ignore_ascii_case("linux") {
        "linux"
    } else if t.eq_ignore_ascii_case("ios") {
        "ios"
    } else if t.eq_ignore_ascii_case("android") {
        "android"
    } else if t.eq_ignore_ascii_case("web") {
        "web"
    } else {
        let lower_other: String = t.chars().map(|c| c.to_ascii_lowercase()).collect();
        return format!("{lower_other}-{}", normalize_arch(arch));
    };
    format!("{os}-{}", normalize_arch(arch))
}

fn normalize_arch(arch: &str) -> String {
    let a = arch.trim();
    if a.eq_ignore_ascii_case("aarch64")
        || a.eq_ignore_ascii_case("arm64")
        || a.eq_ignore_ascii_case("arm64-v8a")
    {
        "arm64".to_owned()
    } else if a.eq_ignore_ascii_case("x86_64")
        || a.eq_ignore_ascii_case("x64")
        || a.eq_ignore_ascii_case("amd64")
    {
        "x86_64".to_owned()
    } else if a.eq_ignore_ascii_case("x86") || a.eq_ignore_ascii_case("i686") {
        "x86".to_owned()
    } else if a.eq_ignore_ascii_case("universal") || a.eq_ignore_ascii_case("universal2") {
        "universal".to_owned()
    } else if a.eq_ignore_ascii_case("wasm32") || a.eq_ignore_ascii_case("wasm") {
        "wasm32".to_owned()
    } else {
        a.chars().map(|c| c.to_ascii_lowercase()).collect()
    }
}

fn eq_any_ci(s: &str, candidates: &[&str]) -> bool {
    candidates.iter().any(|c| s.eq_ignore_ascii_case(c))
}

fn ends_with_ci(s: &str, suffix: &str) -> bool {
    let Some(start) = s.len().checked_sub(suffix.len()) else {
        return false;
    };
    s.is_char_boundary(start) && s[start..].eq_ignore_ascii_case(suffix)
}

fn contains_ci(haystack: &str, needle: &str) -> bool {
    let hb = haystack.as_bytes();
    let nb = needle.as_bytes();
    !nb.is_empty() && hb.len() >= nb.len() && hb.windows(nb.len()).any(|w| w.eq_ignore_ascii_case(nb))
}

pub(super) fn is_native_updater_artifact(art: &ReleasePackageArtifact) -> bool {
    eq_any_ci(&art.target, &["macos", "darwin", "windows", "linux"])
        && eq_any_ci(
            &art.format,
            &[
                "tar-zst",
                "tar.zst",
                "tar-xz",
                "tar.xz",
                "tar-gz",
                "tar.gz",
                "dmg",
                "zip",
                "appimage",
                "msix",
                "exe-installer",
                "exe",
                "pkg",
                "deb",
                "rpm",
            ],
        )
}

pub(super) fn updater_format_priority(format: &str) -> u8 {
    if eq_any_ci(format, &["tar-zst", "tar.zst"]) {
        100
    } else if format.eq_ignore_ascii_case("appimage") {
        95
    } else if format.eq_ignore_ascii_case("zip") {
        90
    } else if format.eq_ignore_ascii_case("dmg") {
        85
    } else if eq_any_ci(format, &["tar-xz", "tar.xz"]) {
        82
    } else if format.eq_ignore_ascii_case("msix") {
        80
    } else if eq_any_ci(format, &["tar-gz", "tar.gz"]) {
        75
    } else if eq_any_ci(format, &["exe-installer", "exe"]) {
        70
    } else if eq_any_ci(format, &["pkg", "deb", "rpm"]) {
        60
    } else {
        10
    }
}

/// Normalizes a package format token into the canonical manifest `format` string understood by
/// `nativeview_updater::spec::PayloadFormat::parse_manifest_format`.
pub(super) fn canonical_manifest_format(format: &str) -> String {
    let f = format.trim();
    if eq_any_ci(f, &["tar-zst", "tar.zst", "tar_zst", "tzst"]) {
        "tar.zst".to_owned()
    } else if eq_any_ci(f, &["tar-xz", "tar.xz"]) {
        "tar.xz".to_owned()
    } else if eq_any_ci(f, &["tar-gz", "tar.gz", "tgz"]) {
        "tar.gz".to_owned()
    } else if f.eq_ignore_ascii_case("appimage") {
        "appimage".to_owned()
    } else if f.eq_ignore_ascii_case("zip") {
        "zip".to_owned()
    } else if f.eq_ignore_ascii_case("dmg") {
        "dmg".to_owned()
    } else if f.eq_ignore_ascii_case("pkg") {
        "pkg".to_owned()
    } else if f.eq_ignore_ascii_case("msix") {
        "msix".to_owned()
    } else if f.eq_ignore_ascii_case("deb") {
        "deb".to_owned()
    } else if f.eq_ignore_ascii_case("rpm") {
        "rpm".to_owned()
    } else if eq_any_ci(f, &["exe-installer", "exe"]) {
        "exe-installer".to_owned()
    } else {
        f.chars().map(|c| c.to_ascii_lowercase()).collect()
    }
}

/// Selects the primary platform artifact per canonical `<os>-<arch>` key, while allowing Linux
/// manifests to carry BOTH `.tar.zst` (`linux-<arch>`) and `.AppImage` (`linux-<arch>-appimage`)
/// when both formats are packaged (and placing `.AppImage` directly on `linux-<arch>` when it is
/// the sole/selected format).
pub(super) fn select_native_platform_artifacts(
    all_artifacts: &[ReleasePackageArtifact],
) -> BTreeMap<String, ReleasePackageArtifact> {
    let mut selected: BTreeMap<String, ReleasePackageArtifact> = BTreeMap::new();
    let mut linux_appimages: BTreeMap<String, ReleasePackageArtifact> = BTreeMap::new();

    for art in all_artifacts {
        if !is_native_updater_artifact(art) {
            continue;
        }
        let target_key = canonical_target_platform(&art.target, &art.arch);
        if target_key.starts_with("linux-") && art.format.eq_ignore_ascii_case("appimage") {
            linux_appimages.insert(target_key.clone(), art.clone());
        }
        let replace = match selected.get(&target_key) {
            None => true,
            Some(prev) => updater_format_priority(&art.format) > updater_format_priority(&prev.format),
        };
        if replace {
            selected.insert(target_key, art.clone());
        }
    }

    // When Linux has BOTH `.tar.zst` (primary `linux-<arch>`) and `.AppImage`, expose the
    // AppImage cleanly under `linux-<arch>-appimage` so AppImage installs and tar.zst installs
    // are both served from a single manifest without format collision.
    for (target_key, appimage_art) in linux_appimages {
        let primary_is_appimage = selected
            .get(&target_key)
            .is_some_and(|p| p.format.eq_ignore_ascii_case("appimage"));
        if !primary_is_appimage {
            selected.insert(format!("{target_key}-appimage"), appimage_art);
        }
    }

    if let Some(univ) = selected.get("macos-universal").cloned() {
        for alias in ["macos-arm64", "macos-x86_64"] {
            selected.entry(alias.to_owned()).or_insert_with(|| univ.clone());
        }
    }
    selected
}

/// Format preference for Sparkle 2 macOS enclosures: Sparkle natively supports `.dmg`, `.zip`,
/// `.tar.xz`, `.pkg`, and `.tar.gz`. `.tar.zst` is explicitly excluded (`None`).
pub(super) fn sparkle_format_priority(format: &str) -> Option<u8> {
    if format.eq_ignore_ascii_case("dmg") {
        Some(100)
    } else if format.eq_ignore_ascii_case("zip") {
        Some(95)
    } else if eq_any_ci(format, &["tar-xz", "tar.xz"]) {
        Some(90)
    } else if format.eq_ignore_ascii_case("pkg") {
        Some(85)
    } else if eq_any_ci(format, &["tar-gz", "tar.gz"]) {
        Some(80)
    } else {
        None
    }
}

pub(super) fn discover_deltas(
    delta_dir: &Path,
    layout: &ReleasePublicationLayout,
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
                url: layout.artifact_url(&entry.filename),
                delta_sha256: entry.sha256,
                target_sha256: entry.target_sha256,
                size_bytes: entry.size_bytes,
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
            url: layout.artifact_url(name),
            delta_sha256,
            target_sha256: hex_lower(&hdr.target_sha256),
            size_bytes,
        });
    }
    Ok(out)
}

fn extract_from_version_from_delta_name(name: &str) -> Option<String> {
    let stem = name.strip_suffix(".nvdelta")?;
    let (_, after) = stem.rsplit_once(".from-").or_else(|| stem.rsplit_once("-from-"))?;
    if after.is_empty() { None } else { Some(after.to_owned()) }
}

fn same_path(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => false,
    }
}

fn find_relocated_artifact(
    manifest_dir: &Path,
    stored_path: Option<&Path>,
    filename: &str,
    expect_dir: bool,
) -> Result<Option<PathBuf>, String> {
    let matches_kind = |p: &Path| if expect_dir { p.is_dir() } else { p.is_file() };
    if let Some(p) = stored_path {
        if matches_kind(p) {
            return Ok(Some(p.to_path_buf()));
        }
        if !p.is_absolute() {
            let rel = manifest_dir.join(p);
            if matches_kind(&rel) {
                return Ok(Some(rel));
            }
        }
    }
    let direct = manifest_dir.join(filename);
    if matches_kind(&direct) {
        return Ok(Some(direct));
    }
    if !manifest_dir.is_dir() {
        return Ok(None);
    }
    let mut hits = Vec::new();
    let mut stack = vec![manifest_dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let p = entry.path();
            let Some(name) = p.file_name().and_then(|n| n.to_str()) else { continue };
            if name == filename && matches_kind(&p) {
                hits.push(p);
                continue;
            }
            if p.is_dir() && !ends_with_ci(name, ".app") && !ends_with_ci(name, ".xcarchive") {
                stack.push(p);
            }
        }
    }
    hits.sort();
    match hits.len() {
        0 => Ok(None),
        1 => Ok(Some(hits.remove(0))),
        _ => Err(format!(
            "ambiguous relocated artifact '{filename}' under '{}': found {}",
            manifest_dir.display(),
            hits.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", ")
        )),
    }
}

fn verify_and_merge_package_manifest(
    path: &Path,
    app_name: &mut Option<String>,
    app_id: &mut Option<String>,
    version: &mut Option<String>,
    channel: &mut Option<String>,
    artifacts: &mut Vec<ReleasePackageArtifact>,
) -> Result<(), String> {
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
    if let Some(prev) = app_id.as_deref()
        && prev != pm.app_id
    {
        return Err(format!(
            "conflicting app_id across package manifests: '{prev}' vs '{}' ('{}')",
            pm.app_id,
            path.display()
        ));
    }
    if let Some(prev) = version.as_deref()
        && prev != pm.version
    {
        return Err(format!(
            "conflicting versions across package manifests: '{prev}' vs '{}' ('{}')",
            pm.version,
            path.display()
        ));
    }
    if let Some(prev) = channel.as_deref()
        && prev != pm.channel
    {
        return Err(format!(
            "conflicting channels across package manifests: '{prev}' vs '{}' ('{}')",
            pm.channel,
            path.display()
        ));
    }
    app_name.get_or_insert(pm.app_name);
    app_id.get_or_insert(pm.app_id);
    version.get_or_insert(pm.version);
    channel.get_or_insert(pm.channel);

    for mut art in pm.artifacts {
        let norm_sha: String = art.sha256.chars().map(|c| c.to_ascii_lowercase()).collect();
        if !is_sha256_hex(&norm_sha) {
            return Err(format!(
                "invalid sha256 '{}' for artifact '{}' in '{}'",
                art.sha256,
                art.filename,
                path.display()
            ));
        }
        art.sha256 = norm_sha;

        // Resolve file on disk recursively/relocatably when an inventory moved from a build
        // runner into `dist/<platform>/` (preserving nested paths like `export/*.ipa`).
        let is_dir_fmt = eq_any_ci(&art.format, &["app", "xcarchive", "pwa", "extension"]);
        let manifest_dir = path.parent().unwrap_or_else(|| Path::new("."));
        let resolved_disk =
            find_relocated_artifact(manifest_dir, art.path.as_deref(), &art.filename, is_dir_fmt)?;

        if let Some(disk_path) = resolved_disk {
            if disk_path.is_file() {
                let (actual_sha, actual_size) = sha256_file_hex(&disk_path).map_err(|e| {
                    format!("failed verifying artifact '{}': {e}", disk_path.display())
                })?;
                if actual_size != art.size_bytes || actual_sha != art.sha256 {
                    return Err(format!(
                        "artifact '{}' on disk ('{}') does not match '{}' \
                         (expected size={} sha256={}, actual size={} sha256={})",
                        art.filename,
                        disk_path.display(),
                        path.display(),
                        art.size_bytes,
                        art.sha256,
                        actual_size,
                        actual_sha
                    ));
                }
            }
            art.path = Some(disk_path);
        } else if !is_dir_fmt {
            return Err(format!(
                "artifact '{}' listed in '{}' was not found on disk",
                art.filename,
                path.display()
            ));
        }

        artifacts.push(art);
    }
    Ok(())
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
    let mut loaded_manifests: Vec<PathBuf> = Vec::with_capacity(manifest_paths.len());

    for path in manifest_paths {
        if loaded_manifests.iter().any(|p| same_path(p, path)) {
            continue;
        }
        verify_and_merge_package_manifest(
            path,
            &mut app_name,
            &mut app_id,
            &mut version,
            &mut channel,
            &mut artifacts,
        )?;
        loaded_manifests.push(path.clone());
    }

    for dir in artifact_dirs {
        if !dir.is_dir() {
            return Err(format!("artifact directory not found: '{}'", dir.display()));
        }
        let manifest_in_dir = dir.join("package-artifacts.json");
        if manifest_in_dir.is_file() {
            // Never re-scan a directory that carries an authoritative package-artifacts.json,
            // whether it was already loaded explicitly or discovered here.
            if !loaded_manifests.iter().any(|p| same_path(p, &manifest_in_dir)) {
                verify_and_merge_package_manifest(
                    &manifest_in_dir,
                    &mut app_name,
                    &mut app_id,
                    &mut version,
                    &mut channel,
                    &mut artifacts,
                )?;
                loaded_manifests.push(manifest_in_dir);
            }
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
                msix_identity: None,
            });
        }
    }

    Ok((app_name, app_id, version, channel, artifacts))
}

fn infer_artifact_metadata(name: &str) -> Option<(&'static str, &'static str, &'static str)> {
    const IGNORED: &[&str] = &[".sig", ".nvdelta", ".json", ".xml", ".txt", ".appinstaller"];
    if IGNORED.iter().any(|ext| ends_with_ci(name, ext)) {
        return None;
    }
    const FORMATS: &[(&str, &str)] = &[
        (".tar.zst", "tar-zst"),
        (".tar.xz", "tar-xz"),
        (".tar.gz", "tar-gz"),
        (".tgz", "tar-gz"),
        (".dmg", "dmg"),
        (".pkg", "pkg"),
        (".msix", "msix"),
        (".appimage", "appimage"),
        (".deb", "deb"),
        (".rpm", "rpm"),
        (".zip", "zip"),
        (".exe", "exe-installer"),
        (".ipa", "ipa"),
        (".aab", "aab"),
        (".apk", "apk"),
    ];
    let format = FORMATS.iter().find_map(|(ext, fmt)| ends_with_ci(name, ext).then_some(*fmt))?;
    let target = if format == "ipa" {
        "ios"
    } else if matches!(format, "aab" | "apk") {
        "android"
    } else if contains_ci(name, "macos")
        || contains_ci(name, "darwin")
        || matches!(format, "dmg" | "pkg")
    {
        "macos"
    } else if contains_ci(name, "windows")
        || contains_ci(name, "win64")
        || matches!(format, "msix" | "exe-installer")
    {
        "windows"
    } else if contains_ci(name, "linux") || matches!(format, "appimage" | "deb" | "rpm") {
        "linux"
    } else {
        return None;
    };
    let arch = if format == "aab" || contains_ci(name, "universal") {
        "universal"
    } else if format == "ipa" || contains_ci(name, "arm64") || contains_ci(name, "aarch64") {
        "arm64"
    } else {
        "x86_64"
    };
    Some((target, arch, format))
}
