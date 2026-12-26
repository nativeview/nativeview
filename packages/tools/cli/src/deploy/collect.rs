//! Artifact discovery, closed `release-plan.json` verification, MIME inference, and
//! destination-key deduplication for `nv deploy`.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::build::package::{PackageFormat, PackageManifest, PACKAGE_ARTIFACTS_FILENAME};
use crate::release::{
    is_immutable_pwa_asset, sha256_file_hex, ReleaseArtifactRole, ReleasePublicationPlan,
    RELEASE_PLAN_FILENAME,
};

use super::DeployArtifact;

/// Discovers deployable artifacts from `artifacts_dir` in deterministic order.
///
/// - When `release-plan.json` is present, it is **authoritative and closed**: ONLY planned files
///   are returned (unplanned stray files in `artifacts_dir` are never swept), every file is
///   verified against its recorded SHA-256 and byte size, and deduplication/collision checks key
///   on full destination `object_key` (never basename, so nested assets sharing a filename are
///   preserved and true destination collisions fail loudly).
/// - Otherwise, when `package-artifacts.json` is present, it is authoritative alongside recognized
///   release sidecars (`latest.json`, `SHA256SUMS.txt`, `*.sig`, `*.nvdelta`, etc.).
/// - Otherwise, walks `artifacts_dir` recursively preserving nested relative paths (such as
///   `pwa/...`) as `object_key`, deduplicated by full relative path.
pub(crate) fn collect_deploy_artifacts(artifacts_dir: &Path) -> Result<Vec<DeployArtifact>, String> {
    if !artifacts_dir.is_dir() {
        return Err(format!(
            "artifacts directory does not exist: '{}'",
            artifacts_dir.display()
        ));
    }

    let manifest_path = artifacts_dir.join(PACKAGE_ARTIFACTS_FILENAME);
    let plan_path = artifacts_dir.join(RELEASE_PLAN_FILENAME);

    // 1. Authoritative & closed `release-plan.json` mode: never sweep unplanned stray files.
    if plan_path.is_file() {
        let plan = ReleasePublicationPlan::read_file(&plan_path)?;
        let pkg_hints = if manifest_path.is_file() {
            Some(PackageManifest::read_file(&manifest_path)?)
        } else {
            None
        };
        let mut out = Vec::with_capacity(plan.files.len());
        let mut seen_dest_keys = BTreeSet::new();

        for entry in &plan.files {
            if !seen_dest_keys.insert(entry.object_key.clone()) {
                return Err(format!(
                    "duplicate destination object_key '{}' in '{}'",
                    entry.object_key,
                    plan_path.display()
                ));
            }
            let local_rel = entry.resolved_local_path();
            let rel_candidates = [
                artifacts_dir.join(local_rel),
                artifacts_dir.join(&entry.relative_path),
                artifacts_dir.join(&entry.object_key),
                artifacts_dir.join(&plan.version).join(&entry.relative_path),
            ];
            let Some(found) = rel_candidates.into_iter().find(|p| p.is_file()) else {
                return Err(format!(
                    "planned artifact '{}' (local_path='{}') listed in '{}' is missing under '{}'",
                    entry.relative_path,
                    local_rel,
                    plan_path.display(),
                    artifacts_dir.display()
                ));
            };
            verify_planned_file(&found, entry, &plan_path)?;
            let mut art = DeployArtifact::from_path(&found)?;
            if let Some(ref t) = entry.target {
                art.target = Some(t.clone());
            }
            if let Some(ref a) = entry.arch {
                art.arch = Some(a.clone());
            }
            if let Some(ref pkg) = pkg_hints
                && let Some(meta) = pkg
                    .artifacts
                    .iter()
                    .find(|a| a.sha256.eq_ignore_ascii_case(&entry.sha256) && a.filename == art.filename)
            {
                art.target = Some(meta.target.clone());
                art.arch = Some(meta.arch.clone());
                if let Some(ref ct) = meta.content_type {
                    art.content_type = ct.clone();
                }
            }
            art.object_key = Some(entry.object_key.clone());
            art.is_mutable_feed = !entry.immutable;
            art.role = entry.role;
            out.push(art);
        }

        out.sort_by(|a, b| {
            a.object_key
                .cmp(&b.object_key)
                .then_with(|| a.filename.cmp(&b.filename))
                .then_with(|| a.path.cmp(&b.path))
        });
        return Ok(out);
    }

    let mut out = Vec::new();
    let mut seen_dest_keys = BTreeSet::new();
    let has_authoritative_manifest = manifest_path.is_file();

    if has_authoritative_manifest {
        let pkg = PackageManifest::read_file(&manifest_path)?;
        for art in pkg.artifacts {
            let is_dir_bundle = matches!(
                art.format,
                PackageFormat::App
                    | PackageFormat::Xcarchive
                    | PackageFormat::Pwa
                    | PackageFormat::Extension
            );
            let path = if art.path.is_file() {
                art.path
            } else {
                artifacts_dir.join(&art.filename)
            };
            if !path.is_file() {
                if is_dir_bundle {
                    continue;
                }
                return Err(format!(
                    "deploy artifact '{}' listed in '{}' is missing on disk (expected '{}')",
                    art.filename,
                    manifest_path.display(),
                    path.display()
                ));
            }
            if !seen_dest_keys.insert(art.filename.clone()) {
                return Err(format!(
                    "duplicate deploy destination '{}' in '{}'",
                    art.filename,
                    manifest_path.display()
                ));
            }
            let (actual_sha, actual_size) = sha256_file_hex(&path).map_err(|e| {
                format!("failed verifying deploy artifact '{}': {e}", path.display())
            })?;
            if actual_size != art.size_bytes || !actual_sha.eq_ignore_ascii_case(&art.sha256) {
                return Err(format!(
                    "deploy artifact '{}' on disk does not match '{}' \
                     (expected size={} sha256={}, actual size={} sha256={})",
                    art.filename,
                    manifest_path.display(),
                    art.size_bytes,
                    art.sha256,
                    actual_size,
                    actual_sha
                ));
            }
            let is_mutable_feed = is_mutable_feed_filename(&art.filename);
            let content_type = art
                .content_type
                .unwrap_or_else(|| infer_content_type(&art.filename).to_owned());
            let role = if matches!(art.format, PackageFormat::Ipa | PackageFormat::Aab | PackageFormat::Apk) {
                ReleaseArtifactRole::StorePackage
            } else {
                ReleaseArtifactRole::ReleaseAsset
            };
            out.push(DeployArtifact {
                path,
                filename: art.filename,
                target: Some(art.target),
                arch: Some(art.arch),
                content_type,
                is_mutable_feed,
                object_key: None,
                role,
            });
            if let Some(sig_path) = art.signature_path {
                let resolved_sig = if sig_path.is_file() {
                    sig_path
                } else if let Some(sig_name) = sig_path.file_name() {
                    artifacts_dir.join(sig_name)
                } else {
                    sig_path
                };
                if !resolved_sig.is_file() {
                    return Err(format!(
                        "signature file '{}' listed in '{}' is missing on disk",
                        resolved_sig.display(),
                        manifest_path.display()
                    ));
                }
                let sig_art = DeployArtifact::from_path(&resolved_sig)?;
                if seen_dest_keys.insert(sig_art.filename.clone()) {
                    out.push(sig_art);
                }
            }
        }

        let mut dir_files: Vec<PathBuf> = fs::read_dir(artifacts_dir)
            .map_err(|e| format!("failed to read '{}': {e}", artifacts_dir.display()))?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file())
            .collect();
        dir_files.sort();
        for file_path in dir_files {
            let Some(name) = file_path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if should_skip_deploy_entry(name) || !is_known_release_sidecar(name) {
                continue;
            }
            if seen_dest_keys.insert(name.to_owned()) {
                out.push(DeployArtifact::from_path(&file_path)?);
            }
        }
    } else {
        let mut rel_files = Vec::new();
        collect_deploy_files_recursive(artifacts_dir, artifacts_dir, &mut rel_files)?;
        for (rel_path, file_path) in rel_files {
            if !seen_dest_keys.insert(rel_path.clone()) {
                return Err(format!(
                    "duplicate deploy destination '{rel_path}' under '{}'",
                    artifacts_dir.display()
                ));
            }
            let mut art = DeployArtifact::from_path(&file_path)?;
            if let Some(pwa_rel) = rel_path.strip_prefix("pwa/") {
                art.role = ReleaseArtifactRole::PwaAsset;
                art.is_mutable_feed = !is_immutable_pwa_asset(pwa_rel);
            }
            if rel_path.contains('/') {
                art.object_key = Some(rel_path);
            }
            out.push(art);
        }
    }

    out.sort_by(|a, b| {
        a.object_key
            .cmp(&b.object_key)
            .then_with(|| a.filename.cmp(&b.filename))
            .then_with(|| a.path.cmp(&b.path))
    });
    Ok(out)
}

fn should_skip_deploy_entry(name: &str) -> bool {
    name == PACKAGE_ARTIFACTS_FILENAME
        || name == RELEASE_PLAN_FILENAME
        || name.starts_with('.')
        || ends_with_ignore_ascii_case(name, ".tmp")
        || ends_with_ignore_ascii_case(name, ".nvtmp")
}

fn collect_deploy_files_recursive(
    root: &Path,
    current: &Path,
    out: &mut Vec<(String, PathBuf)>,
) -> Result<(), String> {
    let mut children: Vec<PathBuf> = fs::read_dir(current)
        .map_err(|e| format!("failed to read '{}': {e}", current.display()))?
        .flatten()
        .map(|e| e.path())
        .collect();
    children.sort();
    for path in children {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if should_skip_deploy_entry(name) {
            continue;
        }
        if path.is_dir() {
            collect_deploy_files_recursive(root, &path, out)?;
        } else if path.is_file() {
            let rel = path
                .strip_prefix(root)
                .map_err(|e| format!("failed relativizing '{}': {e}", path.display()))?
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            out.push((rel, path));
        }
    }
    Ok(())
}

fn verify_planned_file(
    path: &Path,
    entry: &crate::release::ReleasePublicationEntry,
    plan_path: &Path,
) -> Result<(), String> {
    let (actual_sha, actual_size) = sha256_file_hex(path)
        .map_err(|e| format!("failed verifying planned file '{}': {e}", path.display()))?;
    if actual_size != entry.size_bytes || !actual_sha.eq_ignore_ascii_case(&entry.sha256) {
        return Err(format!(
            "planned artifact '{}' on disk does not match '{}' (expected size={} sha256={}, actual size={} sha256={})",
            entry.relative_path, plan_path.display(), entry.size_bytes, entry.sha256, actual_size, actual_sha
        ));
    }
    Ok(())
}

/// Returns `true` for explicitly recognized release sidecar files allowed alongside an
/// authoritative `package-artifacts.json` inventory during deployment.
#[must_use]
pub(crate) fn is_known_release_sidecar(filename: &str) -> bool {
    is_mutable_feed_filename(filename)
        || filename.eq_ignore_ascii_case("SHA256SUMS.txt")
        || ends_with_ignore_ascii_case(filename, ".sig")
        || ends_with_ignore_ascii_case(filename, ".nvdelta")
}

/// Zero-allocation ASCII case-insensitive suffix check (avoids allocating via `to_ascii_lowercase`).
#[must_use]
pub(crate) fn ends_with_ignore_ascii_case(haystack: &str, suffix: &str) -> bool {
    let Some(start) = haystack.len().checked_sub(suffix.len()) else {
        return false;
    };
    haystack.is_char_boundary(start) && haystack[start..].eq_ignore_ascii_case(suffix)
}

/// Returns `true` for mutable release feed files that must be uploaded last on S3/R2 so clients
/// never observe a manifest referencing an artifact that has not yet finished uploading.
#[must_use]
pub(crate) fn is_mutable_feed_filename(filename: &str) -> bool {
    filename.eq_ignore_ascii_case("latest.json")
        || filename.eq_ignore_ascii_case("ota-manifest.json")
        || filename.eq_ignore_ascii_case("appcast.xml")
        || filename.eq_ignore_ascii_case("sw-manifest.json")
        || filename.eq_ignore_ascii_case("sw.js")
        || ends_with_ignore_ascii_case(filename, ".appinstaller")
}

/// Infers a standard MIME `Content-Type` from an artifact filename.
#[must_use]
pub(crate) fn infer_content_type(filename: &str) -> &'static str {
    const TABLE: &[(&str, &str)] = &[
        (".json", "application/json"),
        (".webmanifest", "application/manifest+json"),
        (".html", "text/html; charset=utf-8"),
        (".js", "application/javascript; charset=utf-8"),
        (".mjs", "application/javascript; charset=utf-8"),
        (".css", "text/css; charset=utf-8"),
        (".wasm", "application/wasm"),
        (".svg", "image/svg+xml"),
        (".png", "image/png"),
        (".webp", "image/webp"),
        (".ico", "image/x-icon"),
        (".xml", "application/xml"),
        (".appinstaller", "application/xml"),
        (".txt", "text/plain; charset=utf-8"),
        (".sig", "text/plain; charset=utf-8"),
        (".asc", "text/plain; charset=utf-8"),
        (".zip", "application/zip"),
        (".dmg", "application/x-apple-diskimage"),
        (".apk", "application/vnd.android.package-archive"),
        (".deb", "application/vnd.debian.binary-package"),
        (".rpm", "application/x-rpm"),
        (".tar.zst", "application/zstd"),
        (".zst", "application/zstd"),
        (".tar.gz", "application/gzip"),
        (".tgz", "application/gzip"),
        (".msix", "application/msix"),
        (".msixbundle", "application/msix"),
    ];
    TABLE
        .iter()
        .find_map(|(ext, mime)| ends_with_ignore_ascii_case(filename, ext).then_some(*mime))
        .unwrap_or("application/octet-stream")
}

pub(super) fn infer_target_from_filename(filename: &str) -> Option<&'static str> {
    const TABLE: &[(&str, &str)] = &[
        (".ipa", "ios"),
        (".pkg", "macos"),
        (".dmg", "macos"),
        (".aab", "android"),
        (".apk", "android"),
        (".msix", "windows"),
        (".msixbundle", "windows"),
        (".appinstaller", "windows"),
        (".exe", "windows"),
        (".appimage", "linux"),
        (".deb", "linux"),
        (".rpm", "linux"),
    ];
    TABLE
        .iter()
        .find_map(|(ext, target)| ends_with_ignore_ascii_case(filename, ext).then_some(*target))
}
