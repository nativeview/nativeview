//! Packaged SDK manifest (`sdk-manifest.json`), read-only cache path resolution, and
//! SHA-256 verified prebuilt artifact resolution (`libnv_runtime`, `nv-skia-shell`,
//! `NvRuntime.xcframework`, `nv_accessibility_windows`, Android `jniLibs`).

mod archive;
mod sha256;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::NvSdkRoot;

pub use archive::validate_relative_sdk_path;
pub use archive::{
    extract_archive, fetch_and_extract_verified, fetch_and_extract_verified_with_policy,
};
pub use sha256::sha256_file_hex;

/// Canonical manifest filename inside a packaged NativeView SDK root.
pub const SDK_MANIFEST_FILENAME: &str = "sdk-manifest.json";
/// Compile-time version of the `nativeview-cli` crate.
pub const CLI_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Download URL and SHA-256 digest of a single prebuilt SDK release artifact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SdkArtifactRef {
    /// HTTPS download URL for the archive.
    pub url: String,
    /// Lowercase hex SHA-256 checksum verified before extraction.
    pub sha256: String,
}

/// Map of prebuilt host/runtime artifacts indexed by platform target triple.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SdkArtifacts {
    /// Prebuilt Apple `NvRuntime.xcframework.zip` archive.
    #[serde(default)]
    pub xcframework: Option<SdkArtifactRef>,
    /// Prebuilt `libnv_runtime` archives keyed by target triple.
    #[serde(default)]
    pub runtime: BTreeMap<String, SdkArtifactRef>,
    /// Prebuilt Windows UIA accessibility bridge archives keyed by target triple.
    #[serde(default)]
    pub win_a11y: BTreeMap<String, SdkArtifactRef>,
    /// Prebuilt `nv-skia-shell` desktop runner archives keyed by target triple.
    #[serde(default)]
    pub skia_shell: BTreeMap<String, SdkArtifactRef>,
    /// Prebuilt `nativeview-tui-shell` terminal runner archives keyed by target triple.
    #[serde(default)]
    pub tui_shell: BTreeMap<String, SdkArtifactRef>,
}

/// Parsed `sdk-manifest.json` metadata shipped at the root of a packaged NativeView SDK.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SdkManifest {
    /// Manifest schema version (currently `1`).
    pub schema_version: u32,
    /// SemVer release version of the SDK.
    pub version: String,
    /// Universal NativeView C ABI version supported by this SDK.
    #[serde(default)]
    pub abi_version: u32,
    /// Git commit SHA from which the SDK was packaged.
    #[serde(default)]
    pub git_sha: String,
    /// Whether generated ABI headers are already materialized inside the SDK tarball.
    #[serde(default)]
    pub prebuilt_codegen: bool,
    /// Optional relative path to the generated-files inventory manifest.
    #[serde(default)]
    pub generated_files_manifest: Option<String>,
    /// Optional relative path to `nativeviewConfig.cmake`.
    #[serde(default)]
    pub cmake_config: Option<String>,
    /// Prebuilt binary artifacts associated with this SDK release.
    #[serde(default)]
    pub artifacts: SdkArtifacts,
}

impl SdkManifest {
    /// Loads and validates `sdk-manifest.json` from `sdk_dir`, returning `Ok(None)` if absent.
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

/// Normalizes a version string into a leading-`v` release tag (e.g. `"0.1.0"` -> `"v0.1.0"`).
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

fn resolve_prebuilt_shell_binary(
    sdk_root: &NvSdkRoot,
    triple: &str,
    base_name: &str,
    cache_subdir: &str,
    select_map: impl FnOnce(&SdkArtifacts) -> &BTreeMap<String, SdkArtifactRef>,
) -> Result<Option<PathBuf>, String> {
    let exe_name = if triple.contains("windows") {
        format!("{base_name}.exe")
    } else {
        base_name.to_owned()
    };
    let local_bin = sdk_root.path().join("bin").join(&exe_name);
    if local_bin.is_file() {
        return Ok(Some(local_bin));
    }
    let Some(manifest) = sdk_root.manifest()? else {
        return Ok(None);
    };
    let Some(art) = select_map(&manifest.artifacts).get(triple) else {
        return Err(format!(
            "packaged SDK v{} does not list a prebuilt `{base_name}` artifact for '{triple}'",
            manifest.version
        ));
    };
    let cache_dir = default_prebuilt_cache_dir(&manifest.version)
        .join(cache_subdir)
        .join(triple);
    if let Some(hit) = find_file_recursive(&cache_dir, &|p| {
        p.is_file() && p.file_name().and_then(|n| n.to_str()) == Some(exe_name.as_str())
    }) {
        return Ok(Some(hit));
    }
    println!("==> Fetching prebuilt {base_name} ({triple}) from SDK v{}...", manifest.version);
    fetch_and_extract_verified(&art.url, Some(&art.sha256), &cache_dir)?;
    find_file_recursive(&cache_dir, &|p| {
        p.is_file() && p.file_name().and_then(|n| n.to_str()) == Some(exe_name.as_str())
    })
    .map(Some)
    .ok_or_else(|| {
        format!(
            "extracted {cache_subdir} archive for '{triple}' under '{}' did not contain '{exe_name}'",
            cache_dir.display()
        )
    })
}

/// Resolves a prebuilt `nv-skia-shell` binary for `triple` from a packaged SDK or its prebuilt cache.
pub fn resolve_prebuilt_skia_shell(
    sdk_root: &NvSdkRoot,
    triple: &str,
) -> Result<Option<PathBuf>, String> {
    resolve_prebuilt_shell_binary(sdk_root, triple, "nv-skia-shell", "skia-shell", |a| &a.skia_shell)
}

/// Resolves a prebuilt `nativeview-tui-shell` binary for `triple` from a packaged SDK or its prebuilt cache.
pub fn resolve_prebuilt_tui_shell(
    sdk_root: &NvSdkRoot,
    triple: &str,
) -> Result<Option<PathBuf>, String> {
    resolve_prebuilt_shell_binary(
        sdk_root,
        triple,
        "nativeview-tui-shell",
        "tui-shell",
        |a| &a.tui_shell,
    )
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
    if cache_dir.join("jniLibs").is_dir() {
        Ok(Some(cache_dir))
    } else {
        Err(format!(
            "extracted Android runtime under '{}' is missing `jniLibs/` directory",
            cache_dir.display()
        ))
    }
}
