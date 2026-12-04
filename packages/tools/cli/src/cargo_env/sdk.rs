//! Packaged SDK manifest (`sdk-manifest.json`), read-only cache path resolution, and
//! SHA-256 verified prebuilt artifact resolution (`libnv_runtime`, `nv-skia-shell`,
//! `NvRuntime.xcframework`, `nv_accessibility_windows`, Android `jniLibs`).

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use super::NvSdkRoot;

pub const SDK_MANIFEST_FILENAME: &str = "sdk-manifest.json";
pub const CLI_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SdkArtifactRef {
    pub url: String,
    pub sha256: String,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SdkArtifacts {
    #[serde(default)]
    pub xcframework: Option<SdkArtifactRef>,
    #[serde(default)]
    pub runtime: BTreeMap<String, SdkArtifactRef>,
    #[serde(default)]
    pub win_a11y: BTreeMap<String, SdkArtifactRef>,
    #[serde(default)]
    pub skia_shell: BTreeMap<String, SdkArtifactRef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SdkManifest {
    pub schema_version: u32,
    pub version: String,
    #[serde(default)]
    pub abi_version: u32,
    #[serde(default)]
    pub git_sha: String,
    #[serde(default)]
    pub prebuilt_codegen: bool,
    #[serde(default)]
    pub generated_files_manifest: Option<String>,
    #[serde(default)]
    pub cmake_config: Option<String>,
    #[serde(default)]
    pub artifacts: SdkArtifacts,
}

impl SdkManifest {
    pub fn load_from_dir(sdk_dir: &Path) -> Result<Option<Self>, String> {
        let path = sdk_dir.join(SDK_MANIFEST_FILENAME);
        if !path.is_file() {
            return Ok(None);
        }
        let raw = fs::read_to_string(&path)
            .map_err(|e| format!("failed to read '{}': {e}", path.display()))?;
        let parsed: Self = serde_json::from_str(&raw)
            .map_err(|e| format!("failed to parse '{}': {e}", path.display()))?;
        if parsed.schema_version != 1 {
            return Err(format!(
                "unsupported {} schema_version {} in '{}' (expected 1)",
                SDK_MANIFEST_FILENAME,
                parsed.schema_version,
                path.display()
            ));
        }
        Ok(Some(parsed))
    }
}

/// Resolves the base NativeView cache directory:
/// 1. `$XDG_CACHE_HOME/nativeview` (when non-empty)
/// 2. macOS: `$HOME/Library/Caches/nativeview`
/// 3. Windows: `%LOCALAPPDATA%\nativeview`
/// 4. Unix fallback: `$HOME/.cache/nativeview`
pub fn default_cache_root() -> PathBuf {
    if let Some(xdg) = env::var_os("XDG_CACHE_HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(xdg).join("nativeview");
    }
    #[cfg(target_os = "macos")]
    if let Some(home) = env::var_os("HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(home).join("Library/Caches/nativeview");
    }
    #[cfg(windows)]
    if let Some(local) = env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
        return PathBuf::from(local).join("nativeview");
    }
    if let Some(home) = env::var_os("HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(home).join(".cache/nativeview");
    }
    env::temp_dir().join("nativeview-cache")
}

pub fn normalize_version_tag(version: &str) -> String {
    let trimmed = version.trim();
    if trimmed.starts_with('v') {
        trimmed.to_owned()
    } else {
        format!("v{trimmed}")
    }
}

/// Read-only cached SDK directory: `<cache_root>/sdk/vX.Y.Z/`.
pub fn default_sdk_cache_dir(version: &str) -> PathBuf {
    default_cache_root()
        .join("sdk")
        .join(normalize_version_tag(version))
}

/// Sibling read-only prebuilt artifact cache: `<cache_root>/prebuilt/vX.Y.Z/`.
pub fn default_prebuilt_cache_dir(version: &str) -> PathBuf {
    default_cache_root()
        .join("prebuilt")
        .join(normalize_version_tag(version))
}

fn ascii_lower_owned(s: &str) -> String {
    let mut out = s.to_owned();
    out.make_ascii_lowercase();
    out
}

fn ends_with_ignore_ascii_case(haystack: &str, suffix: &str) -> bool {
    haystack.len() >= suffix.len()
        && haystack.as_bytes()[haystack.len() - suffix.len()..].eq_ignore_ascii_case(suffix.as_bytes())
}

/// Computes lowercase hex SHA-256 of a file using standard host utilities (`shasum`, `sha256sum`, or `certutil`).
pub fn sha256_file_hex(path: &Path) -> Result<String, String> {
    if let Ok(out) = Command::new("shasum").args(["-a", "256"]).arg(path).output()
        && out.status.success()
    {
        let stdout = String::from_utf8_lossy(&out.stdout);
        if let Some(hex) = stdout.split_whitespace().next()
            && hex.len() == 64
        {
            return Ok(ascii_lower_owned(hex));
        }
    }
    if let Ok(out) = Command::new("sha256sum").arg(path).output()
        && out.status.success()
    {
        let stdout = String::from_utf8_lossy(&out.stdout);
        if let Some(hex) = stdout.split_whitespace().next()
            && hex.len() == 64
        {
            return Ok(ascii_lower_owned(hex));
        }
    }
    #[cfg(windows)]
    if let Ok(out) = Command::new("certutil")
        .args(["-hashfile"])
        .arg(path)
        .arg("SHA256")
        .output()
        && out.status.success()
    {
        let stdout = String::from_utf8_lossy(&out.stdout);
        for line in stdout.lines() {
            let mut compact: String = line.chars().filter(|c| !c.is_whitespace()).collect();
            if compact.len() == 64 && compact.bytes().all(|b| b.is_ascii_hexdigit()) {
                compact.make_ascii_lowercase();
                return Ok(compact);
            }
        }
    }
    Err(format!(
        "failed to compute SHA-256 for '{}' (expected `shasum`, `sha256sum`, or `certutil` on PATH)",
        path.display()
    ))
}

/// Extracts `.tar.gz`, `.tar.zst`, `.tar.xz`, or `.zip` into `dest_dir`.
pub fn extract_archive(archive: &Path, dest_dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dest_dir)
        .map_err(|e| format!("failed to create '{}': {e}", dest_dir.display()))?;
    let name = archive
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    let status = if ends_with_ignore_ascii_case(name, ".zip") {
        if cfg!(windows) {
            Command::new("tar")
                .args(["-xf"])
                .arg(archive)
                .arg("-C")
                .arg(dest_dir)
                .status()
        } else {
            Command::new("unzip")
                .args(["-q", "-o"])
                .arg(archive)
                .arg("-d")
                .arg(dest_dir)
                .status()
        }
    } else if ends_with_ignore_ascii_case(name, ".tar.zst") {
        Command::new("tar")
            .args(["--zstd", "-xf"])
            .arg(archive)
            .arg("-C")
            .arg(dest_dir)
            .status()
    } else {
        Command::new("tar")
            .args(["-xf"])
            .arg(archive)
            .arg("-C")
            .arg(dest_dir)
            .status()
    }
    .map_err(|e| format!("failed to extract '{}': {e}", archive.display()))?;
    if !status.success() {
        return Err(format!(
            "extracting '{}' into '{}' failed with {status}",
            archive.display(),
            dest_dir.display()
        ));
    }
    Ok(())
}

/// Downloads `url` (or copies a local `file://` / filesystem path), verifies `expected_sha256`
/// when non-empty, and atomically extracts into `dest_dir`.
pub fn fetch_and_extract_verified(
    url_or_path: &str,
    expected_sha256: Option<&str>,
    dest_dir: &Path,
) -> Result<(), String> {
    let parent = dest_dir
        .parent()
        .ok_or_else(|| format!("invalid cache destination '{}'", dest_dir.display()))?;
    fs::create_dir_all(parent)
        .map_err(|e| format!("failed to create '{}': {e}", parent.display()))?;

    let filename = url_or_path
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or("artifact.tar.gz");
    let pid = std::process::id();
    let tmp_archive = parent.join(format!(".nv-dl-{pid}-{filename}"));
    let tmp_stage = parent.join(format!(".nv-stage-{pid}-{filename}"));
    let _ = fs::remove_file(&tmp_archive);
    let _ = fs::remove_dir_all(&tmp_stage);

    if let Some(local) = url_or_path.strip_prefix("file://") {
        fs::copy(local, &tmp_archive)
            .map_err(|e| format!("failed to copy '{local}': {e}"))?;
    } else if Path::new(url_or_path).is_file() {
        fs::copy(url_or_path, &tmp_archive)
            .map_err(|e| format!("failed to copy '{url_or_path}': {e}"))?;
    } else {
        let status = Command::new("curl")
            .args(["-fsSL", "--retry", "3", "-o"])
            .arg(&tmp_archive)
            .arg(url_or_path)
            .status()
            .map_err(|e| format!("failed to spawn `curl` for '{url_or_path}': {e}"))?;
        if !status.success() {
            let _ = fs::remove_file(&tmp_archive);
            return Err(format!("`curl` failed fetching '{url_or_path}' ({status})"));
        }
    }

    if let Some(expected) = expected_sha256.map(str::trim).filter(|s| !s.is_empty()) {
        let actual = sha256_file_hex(&tmp_archive)?;
        if !actual.eq_ignore_ascii_case(expected) {
            let _ = fs::remove_file(&tmp_archive);
            return Err(format!(
                "SHA-256 mismatch for '{url_or_path}': expected {expected}, got {actual}"
            ));
        }
    }

    extract_archive(&tmp_archive, &tmp_stage)?;
    let _ = fs::remove_file(&tmp_archive);

    // Unwrap a single top-level wrapper directory if present (e.g. `nativeview-sdk-v0.1.0/`).
    let content_root = unwrap_single_dir(&tmp_stage);
    if dest_dir.exists() {
        fs::remove_dir_all(dest_dir)
            .map_err(|e| format!("failed to replace '{}': {e}", dest_dir.display()))?;
    }
    fs::rename(&content_root, dest_dir).map_err(|e| {
        format!(
            "failed to move '{}' -> '{}': {e}",
            content_root.display(),
            dest_dir.display()
        )
    })?;
    let _ = fs::remove_dir_all(&tmp_stage);
    Ok(())
}

fn unwrap_single_dir(dir: &Path) -> PathBuf {
    let Ok(rd) = fs::read_dir(dir) else {
        return dir.to_path_buf();
    };
    let entries: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|x| x.path())).collect();
    if entries.len() == 1
        && entries[0].is_dir()
        && entries[0]
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| !n.ends_with(".xcframework"))
    {
        entries[0].clone()
    } else {
        dir.to_path_buf()
    }
}

fn find_file_recursive(root: &Path, matcher: &dyn Fn(&Path) -> bool) -> Option<PathBuf> {
    if !root.is_dir() {
        return None;
    }
    let entries = fs::read_dir(root).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if matcher(&p) {
            return Some(p);
        }
        if p.is_dir()
            && let Some(hit) = find_file_recursive(&p, matcher)
        {
            return Some(hit);
        }
    }
    None
}

/// Resolves a prebuilt `libnv_runtime.{a,lib}` for `triple` from a packaged SDK or its prebuilt cache.
pub fn resolve_prebuilt_runtime_lib(
    sdk_root: &NvSdkRoot,
    triple: &str,
) -> Result<Option<PathBuf>, String> {
    let is_win_msvc = triple.contains("windows-msvc");
    let expected_name = if is_win_msvc { "nv_runtime.lib" } else { "libnv_runtime.a" };
    let local_lib = sdk_root.path().join("lib").join(triple).join(expected_name);
    if local_lib.is_file() {
        return Ok(Some(local_lib));
    }
    let Some(manifest) = sdk_root.manifest()? else {
        return Ok(None);
    };
    let Some(art) = manifest.artifacts.runtime.get(triple) else {
        return Err(format!(
            "packaged SDK v{} does not list a prebuilt runtime artifact for target '{triple}'",
            manifest.version
        ));
    };
    let cache_dir = default_prebuilt_cache_dir(&manifest.version)
        .join("runtime")
        .join(triple);
    if let Some(hit) = find_file_recursive(&cache_dir, &|p| {
        p.is_file() && p.file_name().and_then(|n| n.to_str()) == Some(expected_name)
    }) {
        return Ok(Some(hit));
    }
    println!("==> Fetching prebuilt libnv_runtime ({triple}) from SDK v{}...", manifest.version);
    fetch_and_extract_verified(&art.url, Some(&art.sha256), &cache_dir)?;
    find_file_recursive(&cache_dir, &|p| {
        p.is_file() && p.file_name().and_then(|n| n.to_str()) == Some(expected_name)
    })
    .map(Some)
    .ok_or_else(|| {
        format!(
            "extracted runtime archive for '{triple}' under '{}' did not contain '{expected_name}'",
            cache_dir.display()
        )
    })
}

/// Resolves a prebuilt `nv-skia-shell` binary for `triple` from a packaged SDK or its prebuilt cache.
pub fn resolve_prebuilt_skia_shell(
    sdk_root: &NvSdkRoot,
    triple: &str,
) -> Result<Option<PathBuf>, String> {
    let exe_name = if triple.contains("windows") {
        "nv-skia-shell.exe"
    } else {
        "nv-skia-shell"
    };
    let local_bin = sdk_root.path().join("bin").join(exe_name);
    if local_bin.is_file() {
        return Ok(Some(local_bin));
    }
    let Some(manifest) = sdk_root.manifest()? else {
        return Ok(None);
    };
    let Some(art) = manifest.artifacts.skia_shell.get(triple) else {
        return Err(format!(
            "packaged SDK v{} does not list a prebuilt `nv-skia-shell` artifact for '{triple}'",
            manifest.version
        ));
    };
    let cache_dir = default_prebuilt_cache_dir(&manifest.version)
        .join("skia-shell")
        .join(triple);
    if let Some(hit) = find_file_recursive(&cache_dir, &|p| {
        p.is_file() && p.file_name().and_then(|n| n.to_str()) == Some(exe_name)
    }) {
        return Ok(Some(hit));
    }
    println!("==> Fetching prebuilt nv-skia-shell ({triple}) from SDK v{}...", manifest.version);
    fetch_and_extract_verified(&art.url, Some(&art.sha256), &cache_dir)?;
    find_file_recursive(&cache_dir, &|p| {
        p.is_file() && p.file_name().and_then(|n| n.to_str()) == Some(exe_name)
    })
    .map(Some)
    .ok_or_else(|| {
        format!(
            "extracted skia-shell archive for '{triple}' under '{}' did not contain '{exe_name}'",
            cache_dir.display()
        )
    })
}

/// Resolves optional prebuilt `nv_accessibility_windows.{dll,dll.lib}` for Windows packaged SDKs.
/// Returns `Ok(None)` with a warning when absent from a custom SDK.
pub fn resolve_prebuilt_win_a11y(
    sdk_root: &NvSdkRoot,
    triple: &str,
) -> Result<Option<(PathBuf, PathBuf)>, String> {
    let find_pair = |dir: &Path| -> Option<(PathBuf, PathBuf)> {
        let dll = find_file_recursive(dir, &|p| {
            p.is_file()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.ends_with("accessibility_windows.dll"))
        })?;
        let implib = find_file_recursive(dir, &|p| {
            p.is_file()
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| {
                        n.ends_with("accessibility_windows.dll.lib")
                            || n.ends_with("accessibility_windows.dll.a")
                    })
        })?;
        Some((dll, implib))
    };
    if let Some(pair) = find_pair(&sdk_root.path().join("lib").join(triple)) {
        return Ok(Some(pair));
    }
    let Some(manifest) = sdk_root.manifest()? else {
        return Ok(None);
    };
    let Some(art) = manifest.artifacts.win_a11y.get(triple) else {
        eprintln!(
            "warning: packaged SDK v{} omits optional `win_a11y` artifact for '{triple}'; building windows-shell without prebuilt UIA bridge",
            manifest.version
        );
        return Ok(None);
    };
    let cache_dir = default_prebuilt_cache_dir(&manifest.version)
        .join("win-a11y")
        .join(triple);
    if let Some(pair) = find_pair(&cache_dir) {
        return Ok(Some(pair));
    }
    println!("==> Fetching prebuilt nv_accessibility_windows ({triple}) from SDK v{}...", manifest.version);
    fetch_and_extract_verified(&art.url, Some(&art.sha256), &cache_dir)?;
    Ok(find_pair(&cache_dir))
}

/// Resolves prebuilt `NvRuntime.xcframework` directory from a packaged SDK or its prebuilt cache.
pub fn resolve_prebuilt_xcframework(sdk_root: &NvSdkRoot) -> Result<Option<PathBuf>, String> {
    let local_xcf = sdk_root.path().join("NvRuntime.xcframework");
    if local_xcf.is_dir() {
        return Ok(Some(local_xcf));
    }
    let Some(manifest) = sdk_root.manifest()? else {
        return Ok(None);
    };
    let Some(art) = manifest.artifacts.xcframework.as_ref() else {
        return Err(format!(
            "packaged SDK v{} does not list an `xcframework` artifact in {}",
            manifest.version, SDK_MANIFEST_FILENAME
        ));
    };
    let cache_dir = default_prebuilt_cache_dir(&manifest.version).join("xcframework");
    if let Some(hit) = find_file_recursive(&cache_dir, &|p| {
        p.is_dir() && p.file_name().and_then(|n| n.to_str()) == Some("NvRuntime.xcframework")
    }) {
        return Ok(Some(hit));
    }
    println!("==> Fetching prebuilt NvRuntime.xcframework from SDK v{}...", manifest.version);
    fetch_and_extract_verified(&art.url, Some(&art.sha256), &cache_dir)?;
    find_file_recursive(&cache_dir, &|p| {
        p.is_dir() && p.file_name().and_then(|n| n.to_str()) == Some("NvRuntime.xcframework")
    })
    .map(Some)
    .ok_or_else(|| {
        format!(
            "extracted xcframework archive under '{}' did not contain `NvRuntime.xcframework`",
            cache_dir.display()
        )
    })
}

/// Resolves prebuilt Android runtime bundle (`jniLibs/<abi>/libnv_android_shell.so` + `libnv_runtime.a`)
/// from a packaged SDK or its prebuilt cache.
pub fn resolve_prebuilt_android_runtime(sdk_root: &NvSdkRoot) -> Result<Option<PathBuf>, String> {
    let local_android = sdk_root.path().join("lib/android-all");
    if local_android.is_dir() {
        return Ok(Some(local_android));
    }
    let Some(manifest) = sdk_root.manifest()? else {
        return Ok(None);
    };
    let Some(art) = manifest.artifacts.runtime.get("android-all") else {
        return Err(format!(
            "packaged SDK v{} does not list a `runtime[\"android-all\"]` artifact",
            manifest.version
        ));
    };
    let cache_dir = default_prebuilt_cache_dir(&manifest.version)
        .join("runtime")
        .join("android-all");
    if cache_dir.join("jniLibs").is_dir() {
        return Ok(Some(cache_dir));
    }
    println!("==> Fetching prebuilt Android runtime from SDK v{}...", manifest.version);
    fetch_and_extract_verified(&art.url, Some(&art.sha256), &cache_dir)?;
    if cache_dir.is_dir() {
        Ok(Some(cache_dir))
    } else {
        Err(format!("failed to stage Android runtime under '{}'", cache_dir.display()))
    }
}
