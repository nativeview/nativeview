//! Unified all-platform `<app>/assets/` discovery, SHA-256 hashing, glob partitioning,
//! content-addressed `cdn-assets/` staging, and binary `assets.nvmanifest` emission.

use std::fs;
use std::path::{Path, PathBuf};

use nativeview_assets::{
    validate_manifest_rel_path, AssetManifest, AssetManifestEntry,
    ASSET_FLAG_BUNDLED, ASSET_FLAG_REMOTE, ASSET_MANIFEST_FILENAME,
};
use nativeview_cli::manifest::{AssetDeliveryMode, AssetsSection};
use nativeview_hash::{hex_lower, sha256_bytes};
use nativeview_resources::APP_ASSET_DIR;

#[cfg(test)]
mod tests;

/// Subdirectory under `<out_dir>` where remote assets are staged in content-addressed layout:
/// `<out_dir>/cdn-assets/<sha256_hex>/<rel_path>`.
pub(crate) const CDN_ASSETS_DIR: &str = "cdn-assets";

/// One discovered regular file under `<manifest_dir>/assets/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DiscoveredAsset {
    /// Forward-slash relative path inside `assets/` (e.g. `"icons/logo.png"`).
    pub rel_path: String,
    /// Canonical source file path on disk.
    pub src_path: PathBuf,
    /// SHA-256 digest of the file's bytes.
    pub sha256: [u8; 32],
    /// Uncompressed file size in bytes.
    pub size: u64,
}

/// Target paths and manifest policy for staging an app's `<manifest_dir>/assets/` directory.
pub(crate) struct AssetStageSpec<'a> {
    /// App crate directory containing optional `assets/`.
    pub manifest_dir: &'a Path,
    /// Target bundle root where `assets/` (or direct files when `bundle_is_assets_dir` is true)
    /// and `assets.nvmanifest` are staged.
    pub bundle_root: &'a Path,
    /// Build output directory where `cdn-assets/<sha256_hex>/<rel_path>` is written in `hybrid`
    /// and `remote` modes.
    pub cdn_out_dir: &'a Path,
    /// Resolved `[assets]` configuration (with `[apple.app_clip.assets]` applied for App Clips).
    pub assets: &'a AssetsSection,
    /// When `true` (Android APK / Gradle `src/main/assets`), `bundle_root` IS the `assets/`
    /// directory itself, so bundled files are written to `<bundle_root>/<rel>` and
    /// `assets.nvmanifest` is written to `<bundle_root>/assets.nvmanifest`.
    /// When `false` (macOS `Contents/Resources`, iOS `<App>.app`, Linux/Windows/Web `<out_dir>`),
    /// bundled files are written to `<bundle_root>/assets/<rel>` and `assets.nvmanifest` is
    /// written to `<bundle_root>/assets.nvmanifest` alongside `assets/`.
    pub bundle_is_assets_dir: bool,
}

/// Summary of staged bundled, remote, and manifest files.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct StagedAssetsReport {
    /// Relative paths copied into the local app bundle.
    pub bundled_paths: Vec<String>,
    /// Relative paths written to `<cdn_out_dir>/cdn-assets/<sha256_hex>/<rel_path>`.
    pub remote_paths: Vec<String>,
    /// Path to the emitted binary `assets.nvmanifest`, if written (`hybrid` / `remote` modes).
    pub manifest_path: Option<PathBuf>,
}

/// Deterministically discovers all regular files under `<manifest_dir>/assets/`, rejecting any
/// symlink that escapes `<manifest_dir>/assets/`.
pub(crate) fn discover_app_assets(manifest_dir: &Path) -> Result<Vec<DiscoveredAsset>, String> {
    let assets_dir = manifest_dir.join(APP_ASSET_DIR);
    if !assets_dir.exists() {
        return Ok(Vec::new());
    }
    if !assets_dir.is_dir() {
        return Err(format!(
            "expected '{}' to be a directory",
            assets_dir.display()
        ));
    }
    let canonical_root = fs::canonicalize(&assets_dir).map_err(|e| {
        format!("failed to canonicalize '{}': {e}", assets_dir.display())
    })?;
    let mut out = Vec::new();
    let mut active_dirs = vec![canonical_root.clone()];
    walk_assets_dir(&canonical_root, &assets_dir, "", &mut active_dirs, &mut out)?;
    out.sort_by(|a, b| a.rel_path.cmp(&b.rel_path));
    Ok(out)
}

fn walk_assets_dir(
    canonical_root: &Path,
    dir: &Path,
    rel_prefix: &str,
    active_dirs: &mut Vec<PathBuf>,
    out: &mut Vec<DiscoveredAsset>,
) -> Result<(), String> {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .map_err(|e| format!("failed to read '{}': {e}", dir.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("failed to iterate '{}': {e}", dir.display()))?;
    entries.sort_by_key(|e| e.file_name());

    for entry in entries {
        let name_os = entry.file_name();
        let name = name_os.to_str().ok_or_else(|| {
            format!(
                "non-UTF-8 asset filename under '{}'",
                dir.display()
            )
        })?;
        let path = entry.path();
        let canonical = fs::canonicalize(&path).map_err(|e| {
            format!("failed to resolve asset path '{}': {e}", path.display())
        })?;
        if !canonical.starts_with(canonical_root) {
            return Err(format!(
                "asset symlink '{}' escapes '{}' (resolved to '{}')",
                path.display(),
                canonical_root.display(),
                canonical.display()
            ));
        }
        let rel_path = if rel_prefix.is_empty() {
            name.to_owned()
        } else {
            format!("{rel_prefix}/{name}")
        };
        let meta = fs::metadata(&canonical)
            .map_err(|e| format!("failed to stat '{}': {e}", canonical.display()))?;
        if meta.is_dir() {
            if active_dirs.iter().any(|anc| anc == &canonical) {
                return Err(format!(
                    "asset directory symlink cycle detected at '{}' (points to '{}')",
                    path.display(),
                    canonical.display()
                ));
            }
            active_dirs.push(canonical);
            let res = walk_assets_dir(canonical_root, &path, &rel_path, active_dirs, out);
            active_dirs.pop();
            res?;
        } else if meta.is_file() {
            validate_manifest_rel_path(&rel_path).map_err(|e| e.to_string())?;
            let bytes = fs::read(&canonical)
                .map_err(|e| format!("failed to read '{}': {e}", canonical.display()))?;
            let sha256 = sha256_bytes(&bytes);
            out.push(DiscoveredAsset {
                rel_path,
                src_path: canonical,
                sha256,
                size: bytes.len() as u64,
            });
        } else {
            return Err(format!(
                "unsupported non-regular file in assets/: '{}'",
                path.display()
            ));
        }
    }
    Ok(())
}

/// Returns `true` when `rel_path` matches any glob pattern in `patterns`.
///
/// Supported wildcards (segment-aware on `/`):
/// - `**`: matches zero or more full path segments
/// - `*`: matches zero or more characters within a single path segment
/// - `?`: matches any single Unicode scalar (`char`) within a single path segment
pub(crate) fn matches_bundle_include(rel_path: &str, patterns: &[String]) -> bool {
    patterns.iter().any(|pat| glob_match(pat, rel_path))
}

fn glob_match(pattern: &str, text: &str) -> bool {
    let pat_segs: Vec<&str> = pattern.split('/').collect();
    let text_segs: Vec<&str> = text.split('/').collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star_pi: Option<usize> = None;
    let mut star_ti = 0usize;

    while ti < text_segs.len() {
        if pi < pat_segs.len() && pat_segs[pi] == "**" {
            star_pi = Some(pi);
            star_ti = ti;
            pi += 1;
        } else if pi < pat_segs.len() && glob_match_segment(pat_segs[pi], text_segs[ti]) {
            pi += 1;
            ti += 1;
        } else if let Some(sp) = star_pi {
            pi = sp + 1;
            star_ti += 1;
            ti = star_ti;
        } else {
            return false;
        }
    }
    while pi < pat_segs.len() && pat_segs[pi] == "**" {
        pi += 1;
    }
    pi == pat_segs.len()
}

fn glob_match_segment(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star_pi: Option<usize> = None;
    let mut star_ti = 0usize;

    while ti < t.len() {
        if pi < p.len() && p[pi] == '*' {
            star_pi = Some(pi);
            star_ti = ti;
            pi += 1;
        } else if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if let Some(sp) = star_pi {
            pi = sp + 1;
            star_ti += 1;
            ti = star_ti;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// Stages `<manifest_dir>/assets/` according to `spec.assets` (`bundle`, `hybrid`, or `remote`):
/// - Clears stale bundled assets, stale `assets.nvmanifest`, and stale `<cdn_out_dir>/cdn-assets`
///   before emitting fresh outputs so incremental builds and mode switches never leave leftovers.
/// - Copies bundled files into the target bundle's `assets/` directory.
/// - In `hybrid` / `remote` modes, writes content-addressed remote files to
///   `<cdn_out_dir>/cdn-assets/<sha256_hex>/<rel_path>` and emits binary `assets.nvmanifest`.
pub(crate) fn stage_assets(spec: &AssetStageSpec<'_>) -> Result<StagedAssetsReport, String> {
    let bundle_assets_dir = if spec.bundle_is_assets_dir {
        spec.bundle_root.to_path_buf()
    } else {
        spec.bundle_root.join(APP_ASSET_DIR)
    };
    let manifest_out_path = spec.bundle_root.join(ASSET_MANIFEST_FILENAME);
    let cdn_root = spec.cdn_out_dir.join(CDN_ASSETS_DIR);

    let discovered = discover_app_assets(spec.manifest_dir)?;
    if discovered.is_empty() {
        remove_stale_dir(&bundle_assets_dir)?;
        remove_stale_file(&manifest_out_path)?;
        remove_stale_dir(&cdn_root)?;
        return Ok(StagedAssetsReport::default());
    }

    let mut report = StagedAssetsReport::default();

    if spec.assets.mode == AssetDeliveryMode::Bundle {
        remove_stale_dir(&bundle_assets_dir)?;
        remove_stale_file(&manifest_out_path)?;
        remove_stale_dir(&cdn_root)?;
        for asset in &discovered {
            copy_asset_file(&asset.src_path, &bundle_assets_dir.join(&asset.rel_path))?;
            report.bundled_paths.push(asset.rel_path.clone());
        }
        return Ok(report);
    }

    let base_url = spec.assets.base_url.as_deref().ok_or_else(|| {
        format!(
            "[assets].base_url is required when assets mode is \"{}\"",
            spec.assets.mode.as_str()
        )
    })?;
    remove_stale_dir(&bundle_assets_dir)?;
    remove_stale_file(&manifest_out_path)?;
    remove_stale_dir(&cdn_root)?;

    let mut entries = Vec::with_capacity(discovered.len());

    for asset in &discovered {
        let is_bundled = spec.assets.mode == AssetDeliveryMode::Hybrid
            && matches_bundle_include(&asset.rel_path, &spec.assets.bundle_include);
        let flags = if is_bundled {
            copy_asset_file(&asset.src_path, &bundle_assets_dir.join(&asset.rel_path))?;
            report.bundled_paths.push(asset.rel_path.clone());
            ASSET_FLAG_BUNDLED
        } else {
            let hex = hex_lower(&asset.sha256);
            let cdn_dst = cdn_root.join(&hex).join(&asset.rel_path);
            copy_asset_file(&asset.src_path, &cdn_dst)?;
            report.remote_paths.push(asset.rel_path.clone());
            ASSET_FLAG_REMOTE
        };
        let entry = AssetManifestEntry::new(&asset.rel_path, asset.sha256, asset.size, flags)
            .map_err(|e| e.to_string())?;
        entries.push(entry);
    }

    let manifest = AssetManifest::new(base_url, entries).map_err(|e| e.to_string())?;
    let encoded = manifest.encode().map_err(|e| e.to_string())?;
    if let Some(parent) = manifest_out_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
    }
    fs::write(&manifest_out_path, encoded)
        .map_err(|e| format!("failed to write '{}': {e}", manifest_out_path.display()))?;
    report.manifest_path = Some(manifest_out_path);
    Ok(report)
}

/// Collects all files under `assets_root` as `(zip_entry_name, bytes)` pairs prefixed with
/// `assets/` for Android View APK zip packing.
pub(crate) fn collect_apk_asset_zip_entries(
    assets_root: &Path,
) -> Result<Vec<(String, Vec<u8>)>, String> {
    if !assets_root.is_dir() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    collect_zip_dir(assets_root, APP_ASSET_DIR, &mut out)?;
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

fn collect_zip_dir(
    dir: &Path,
    zip_prefix: &str,
    out: &mut Vec<(String, Vec<u8>)>,
) -> Result<(), String> {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .map_err(|e| format!("failed to read '{}': {e}", dir.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("failed to iterate '{}': {e}", dir.display()))?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name_os = entry.file_name();
        let name = name_os
            .to_str()
            .ok_or_else(|| format!("non-UTF-8 staged asset filename in '{}'", dir.display()))?;
        let path = entry.path();
        let zip_name = format!("{zip_prefix}/{name}");
        if path.is_dir() {
            collect_zip_dir(&path, &zip_name, out)?;
        } else if path.is_file() {
            let bytes = fs::read(&path)
                .map_err(|e| format!("failed to read '{}': {e}", path.display()))?;
            out.push((zip_name, bytes));
        }
    }
    Ok(())
}

fn copy_asset_file(src: &Path, dst: &Path) -> Result<(), String> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;
    }
    fs::copy(src, dst)
        .map_err(|e| format!("failed to copy '{}' -> '{}': {e}", src.display(), dst.display()))?;
    Ok(())
}

fn remove_stale_file(path: &Path) -> Result<(), String> {
    if path.exists() {
        fs::remove_file(path)
            .map_err(|e| format!("failed to remove stale '{}': {e}", path.display()))?;
    }
    Ok(())
}

fn remove_stale_dir(path: &Path) -> Result<(), String> {
    if path.is_dir() {
        fs::remove_dir_all(path)
            .map_err(|e| format!("failed to remove stale '{}': {e}", path.display()))?;
    } else if path.exists() {
        fs::remove_file(path)
            .map_err(|e| format!("failed to remove stale '{}': {e}", path.display()))?;
    }
    Ok(())
}
