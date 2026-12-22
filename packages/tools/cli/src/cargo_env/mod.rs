//! Shared Cargo metadata, `AppContext`, `NvSdkRoot`, target-directory, and artifact build helpers.

pub mod app_context;
pub mod artifact;
pub mod public_cache;
pub mod sdk;

use std::collections::HashMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;
use std::sync::OnceLock;

use crate::manifest::{ModulePermission, PermissionPlatforms};

pub use app_context::{
    is_nv_sdk_root, resolve_app_and_optional_sdk, resolve_app_and_optional_sdk_with_features,
    resolve_app_and_sdk, resolve_sdk_root, AppContext, AppMetadataFeatures, AppSelector, NvSdkRoot,
};
pub use artifact::{
    build_artifact, build_artifact_with_log_sink, build_artifact_with_rustc_args,
    build_artifact_with_siblings, build_package_cdylib, build_package_cdylib_in,
    build_workspace_bin_in, run_cargo_json_command,
    run_cargo_json_command_logged, run_command_output_logged, ArtifactKind, BuildArtifactSpec,
    BuildProfile, BuiltCdylib, LogLineSink,
};
pub use public_cache::{
    apply_default_public_cache_env, default_user_kache_config_path_for_os,
    default_user_kache_config_path_with, find_ancestor_file, is_env_truthy,
    prepare_default_public_cache_env_with, PublicCacheEnv, DEFAULT_CACHE_PREFIX,
    DEFAULT_PUBLIC_OCI_REPOSITORY, ENV_NO_REMOTE_CACHE, KACHE_OCI_AUTH_ENV_VARS,
    PUBLIC_OCI_CONFIG_FILENAME,
};

/// Parsed subset of `cargo metadata --format-version 1` (with or without `--no-deps`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CargoMetadata {
    /// Resolved Cargo `target` directory path.
    pub target_directory: PathBuf,
    /// Absolute workspace root directory path.
    pub workspace_root: PathBuf,
    /// Package IDs belonging to the current Cargo workspace.
    pub workspace_members: Vec<String>,
    /// Parsed package metadata records returned by `cargo metadata`.
    pub packages: Vec<CargoPackageInfo>,
    /// Resolved dependency graph (`package_id -> direct dep package_ids`), populated when loaded
    /// without `--no-deps`.
    pub resolve_deps: HashMap<String, Vec<String>>,
}

/// Package metadata relevant to `nv` (`cdylib` / `bin` targets, features, `[package.metadata.nativeview]`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CargoPackageInfo {
    /// Opaque Cargo package identifier.
    pub id: String,
    /// Cargo package name.
    pub name: String,
    /// SemVer package version string.
    pub version: String,
    /// Path to the package's `Cargo.toml`.
    pub manifest_path: PathBuf,
    /// Library crate name when the package exposes a `cdylib` target.
    pub cdylib_name: Option<String>,
    /// Whether the package's library target also exposes an `rlib` (or default `lib`) crate type,
    /// required to link the app statically into a unified host `staticlib`.
    pub has_rlib: bool,
    /// Names of all `[[bin]]` targets declared by the package.
    pub bin_names: Vec<String>,
    /// Names of Cargo features declared under `[features]`.
    pub features: Vec<String>,
    /// Local filesystem paths of non-dev path dependencies.
    pub path_deps: Vec<PathBuf>,
    /// Optional `[package.metadata.nativeview].host_module` (or optional component-plugin) token.
    pub host_module: Option<String>,
    /// Optional `[package.metadata.nativeview].spec` relative path (e.g. `"src/spec.rs"`).
    pub spec_rel: Option<String>,
    /// `[package.metadata.nativeview.permissions]`: `[permissions]` keys every app linking this
    /// package needs, lowered with default reasons unless the app overrides them.
    pub permissions: Vec<ModulePermission>,
}

impl CargoPackageInfo {
    /// Directory containing this package's `Cargo.toml`.
    pub fn manifest_dir(&self) -> Option<&Path> {
        self.manifest_path.parent()
    }

    /// Returns `true` when this package declares `feature` under `[features]`.
    pub fn has_feature(&self, feature: &str) -> bool {
        self.features.iter().any(|f| f == feature)
    }
}

/// Platform-specific dynamic library filename for a Rust library crate name (`foo_bar`).
pub fn dylib_filename(lib_name: &str) -> String {
    let normalized = lib_name.replace('-', "_");
    format!("{}{normalized}{}", std::env::consts::DLL_PREFIX, std::env::consts::DLL_SUFFIX)
}

/// Platform-specific executable filename for a Cargo binary name.
pub fn exe_filename(bin_name: &str) -> String {
    format!("{bin_name}{}", std::env::consts::EXE_SUFFIX)
}

/// Cargo profile directory name (`"release"` or `"debug"`).
pub fn profile_dir_name(release: bool) -> &'static str {
    if release { "release" } else { "debug" }
}

/// Expected compiled `cdylib` path under `target_dir/<profile>/` (used for pure path helpers).
pub fn dylib_path_in(target_dir: &Path, lib_or_pkg_name: &str, release: bool) -> PathBuf {
    target_dir.join(profile_dir_name(release)).join(dylib_filename(lib_or_pkg_name))
}

/// Pure target-directory resolver:
/// 1. Explicit `override_dir` (relative paths resolved against `workspace_root`)
/// 2. `CARGO_TARGET_DIR` (relative paths resolved against `cwd`, matching Cargo's exact rule)
/// 3. Fallback `<workspace_root>/target`
pub fn resolve_target_dir_with_env(
    workspace_root: &Path,
    cwd: &Path,
    override_dir: Option<PathBuf>,
    env_target_dir: Option<&OsStr>,
) -> PathBuf {
    if let Some(dir) = override_dir {
        return if dir.is_absolute() { dir } else { workspace_root.join(dir) };
    }
    if let Some(raw) = env_target_dir {
        if let Some(trimmed) = raw.to_str().map(str::trim) {
            if !trimmed.is_empty() {
                let p = PathBuf::from(trimmed);
                return if p.is_absolute() { p } else { cwd.join(p) };
            }
        } else if !raw.is_empty() {
            let p = PathBuf::from(raw);
            return if p.is_absolute() { p } else { cwd.join(p) };
        }
    }
    workspace_root.join("target")
}

/// Preserves Cargo's `cwd`-relative `CARGO_TARGET_DIR` semantics when spawning a Cargo subprocess
/// in a different working directory.
pub fn preserve_relative_cargo_target_dir_from(cmd: &mut ProcessCommand, cwd: Option<&Path>) {
    let Some(raw) = std::env::var_os("CARGO_TARGET_DIR") else { return };
    let path = match raw.to_str() {
        Some(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() { return; }
            PathBuf::from(trimmed)
        }
        None if raw.is_empty() => return,
        None => PathBuf::from(&raw),
    };
    if !path.is_absolute() {
        let base = cwd.map(Path::to_path_buf).or_else(|| std::env::current_dir().ok());
        if let Some(base_dir) = base {
            cmd.env("CARGO_TARGET_DIR", base_dir.join(path));
        }
    }
}

/// Propagates a relative `CARGO_TARGET_DIR` as an absolute path on `cmd` using the current directory.
pub fn preserve_relative_cargo_target_dir(cmd: &mut ProcessCommand) {
    preserve_relative_cargo_target_dir_from(cmd, None);
}

/// Resolves `path` against `cwd` if it is relative, or returns `path` unchanged when already absolute.
pub fn absolutize_path_from(path: &Path, cwd: &Path) -> PathBuf {
    if path.is_absolute() { path.to_path_buf() } else { cwd.join(path) }
}

/// Resolves `path` against the process current working directory when relative.
pub fn absolutize_path(path: &Path) -> Result<PathBuf, String> {
    if path.is_absolute() {
        return Ok(path.to_path_buf());
    }
    std::env::current_dir()
        .map(|cwd| cwd.join(path))
        .map_err(|e| format!("failed to read current working directory: {e}"))
}

/// Returns the active `rustc` host target triple (cached once per process).
pub fn host_target_triple() -> Option<&'static str> {
    static HOST: OnceLock<Option<String>> = OnceLock::new();
    HOST.get_or_init(|| {
        let out = ProcessCommand::new("rustc").arg("-vV").output().ok()?;
        if !out.status.success() {
            return None;
        }
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .find_map(|l| l.strip_prefix("host:"))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    })
    .as_deref()
}

/// Parses `cargo metadata --format-version 1` JSON output (both `--no-deps` and full graphs).
pub fn parse_cargo_metadata(stdout: &[u8]) -> Result<CargoMetadata, String> {
    let meta: serde_json::Value = serde_json::from_slice(stdout)
        .map_err(|e| format!("failed to parse `cargo metadata` JSON: {e}"))?;
    let target_directory = meta
        .get("target_directory")
        .and_then(serde_json::Value::as_str)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| "`cargo metadata` output missing `target_directory`".to_owned())?;
    let workspace_root = meta
        .get("workspace_root")
        .and_then(serde_json::Value::as_str)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let workspace_members: Vec<String> = meta
        .get("workspace_members")
        .and_then(serde_json::Value::as_array)
        .map(|arr| arr.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
        .unwrap_or_default();

    let mut packages = Vec::new();
    if let Some(arr) = meta.get("packages").and_then(serde_json::Value::as_array) {
        for pkg in arr {
            let Some(name) = pkg.get("name").and_then(serde_json::Value::as_str) else { continue };
            let id = pkg.get("id").and_then(serde_json::Value::as_str).unwrap_or_default().to_owned();
            let version = pkg
                .get("version")
                .and_then(serde_json::Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or("0.1.0")
                .to_owned();
            let manifest_path = pkg
                .get("manifest_path")
                .and_then(serde_json::Value::as_str)
                .map(PathBuf::from)
                .unwrap_or_default();
            let mut features: Vec<String> = pkg
                .get("features")
                .and_then(serde_json::Value::as_object)
                .map(|obj| obj.keys().cloned().collect())
                .unwrap_or_default();
            features.sort();
            let path_deps: Vec<PathBuf> = pkg
                .get("dependencies")
                .and_then(serde_json::Value::as_array)
                .into_iter()
                .flatten()
                .filter(|d| d.get("kind").and_then(serde_json::Value::as_str) != Some("dev"))
                .filter_map(|d| d.get("path").and_then(serde_json::Value::as_str).map(PathBuf::from))
                .collect();
            let host_module = extract_host_module(pkg, &manifest_path);
            let spec_rel = pkg
                .pointer("/metadata/nativeview/spec")
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
            let permissions = parse_module_permissions(pkg)
                .map_err(|e| format!("{name}: [package.metadata.nativeview.permissions] {e}"))?;

            let mut cdylib_name = None;
            let mut has_rlib = false;
            let mut bin_names = Vec::new();
            if let Some(targets) = pkg.get("targets").and_then(serde_json::Value::as_array) {
                for target in targets {
                    let Some(tname) = target.get("name").and_then(serde_json::Value::as_str) else { continue };
                    let Some(kinds) = target.get("kind").and_then(serde_json::Value::as_array) else { continue };
                    for kind in kinds.iter().filter_map(serde_json::Value::as_str) {
                        if kind == "cdylib" && cdylib_name.is_none() {
                            cdylib_name = Some(tname.replace('-', "_"));
                        } else if kind == "rlib" || kind == "lib" {
                            has_rlib = true;
                        } else if kind == "bin" {
                            bin_names.push(tname.to_owned());
                        }
                    }
                }
            }
            packages.push(CargoPackageInfo {
                id,
                name: name.to_owned(),
                version,
                manifest_path,
                cdylib_name,
                has_rlib,
                bin_names,
                features,
                path_deps,
                host_module,
                spec_rel,
                permissions,
            });
        }
    }

    let mut resolve_deps = HashMap::new();
    if let Some(nodes) = meta.pointer("/resolve/nodes").and_then(serde_json::Value::as_array) {
        for node in nodes {
            let Some(id) = node.get("id").and_then(serde_json::Value::as_str) else { continue };
            let deps: Vec<String> = if let Some(detailed) =
                node.get("deps").and_then(serde_json::Value::as_array)
            {
                detailed
                    .iter()
                    .filter(|d| {
                        // Keep ONLY normal runtime dependencies (`"kind": null` in `dep_kinds`),
                        // excluding `dev-dependencies` and `build-dependencies`.
                        match d.get("dep_kinds").and_then(serde_json::Value::as_array) {
                            Some(kinds) if !kinds.is_empty() => {
                                kinds.iter().any(|k| k.get("kind").is_some_and(serde_json::Value::is_null))
                            }
                            _ => true,
                        }
                    })
                    .filter_map(|d| d.get("pkg").and_then(serde_json::Value::as_str).map(str::to_owned))
                    .collect()
            } else {
                node.get("dependencies")
                    .and_then(serde_json::Value::as_array)
                    .map(|arr| arr.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
                    .unwrap_or_default()
            };
            resolve_deps.insert(id.to_owned(), deps);
        }
    }

    Ok(CargoMetadata { target_directory, workspace_root, workspace_members, packages, resolve_deps })
}

/// Parses `[package.metadata.nativeview.permissions]`: `key = true` (every platform) or
/// `key = ["apple", "android", "windows"]` (some).
fn parse_module_permissions(pkg: &serde_json::Value) -> Result<Vec<ModulePermission>, String> {
    let Some(table) = pkg.pointer("/metadata/nativeview/permissions") else {
        return Ok(Vec::new());
    };
    let table = table.as_object().ok_or("must be a table of `key = true` or `key = [\"apple\", ...]`")?;
    table
        .iter()
        .map(|(key, value)| {
            let platforms = match value {
                serde_json::Value::Bool(true) => PermissionPlatforms::ALL,
                serde_json::Value::Array(items) => {
                    let names = items
                        .iter()
                        .map(|v| v.as_str().ok_or_else(|| format!("'{key}': platforms must be strings")))
                        .collect::<Result<Vec<_>, _>>()?;
                    PermissionPlatforms::parse(names).map_err(|e| format!("'{key}': {e}"))?
                }
                _ => return Err(format!("'{key}' must be `true` or a list of platforms")),
            };
            Ok(ModulePermission { key: key.clone(), platforms })
        })
        .collect()
}

/// Extracts a package's optional CMake/host module token from Cargo metadata:
/// 1. Explicit `[package.metadata.nativeview] host_module = "<name>"` (Direct-FFI OS modules),
/// 2. Optional component plugins (`[package.metadata.nativeview.component] optional = true`),
///    deriving the canonical module token from the first backend `subdir` segment before `/`
///    (e.g. `"time-picker/apple"` -> `"time-picker"`) or falling back to the package directory.
fn extract_host_module(pkg: &serde_json::Value, manifest_path: &Path) -> Option<String> {
    if let Some(explicit) = pkg
        .pointer("/metadata/nativeview/host_module")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Some(explicit.to_owned());
    }
    let comp = pkg.pointer("/metadata/nativeview/component")?.as_object()?;
    if comp.get("optional").and_then(serde_json::Value::as_bool) != Some(true) {
        return None;
    }
    for backend in ["apple", "gtk", "qt", "windows"] {
        if let Some(subdir) = comp
            .get(backend)
            .and_then(|v| v.get("subdir"))
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let head = subdir.split('/').next().unwrap_or("").trim();
            if !head.is_empty() {
                return Some(head.to_owned());
            }
        }
    }
    manifest_path
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// Extracts `target_directory` from `cargo metadata --format-version 1` JSON output.
pub fn parse_cargo_target_dir(stdout: &[u8]) -> Result<PathBuf, String> {
    parse_cargo_metadata(stdout).map(|m| m.target_directory)
}

/// Feature selection flags forwarded to `cargo metadata`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CargoMetadataFeatures<'a> {
    /// Pass `--no-default-features` to `cargo metadata`.
    pub no_default_features: bool,
    /// Optional feature list passed via `--features <a,b>`.
    pub features: &'a [&'a str],
}

fn run_cargo_metadata(
    manifest_path: Option<&Path>,
    cwd: Option<&Path>,
    no_deps: bool,
    filter_platform: Option<&str>,
    feature_opts: CargoMetadataFeatures<'_>,
) -> Result<CargoMetadata, String> {
    let mut cmd = ProcessCommand::new("cargo");
    cmd.arg("metadata");
    if no_deps {
        cmd.arg("--no-deps");
    } else {
        if feature_opts.no_default_features {
            cmd.arg("--no-default-features");
        }
        if !feature_opts.features.is_empty() {
            cmd.args(["--features", &feature_opts.features.join(",")]);
        }
        if let Some(triple) = filter_platform {
            cmd.args(["--filter-platform", triple]);
        }
    }
    cmd.args(["--format-version", "1"]);
    preserve_relative_cargo_target_dir_from(&mut cmd, cwd);
    if let Some(mp) = manifest_path {
        let abs_mp = match cwd {
            Some(c) => absolutize_path_from(mp, c),
            None => absolutize_path(mp)?,
        };
        if let Some(dir) = abs_mp.parent() {
            cmd.current_dir(dir);
        } else if let Some(c) = cwd {
            cmd.current_dir(c);
        }
        cmd.arg("--manifest-path").arg(&abs_mp);
    } else if let Some(c) = cwd {
        cmd.current_dir(c);
    }
    let out = cmd.output().map_err(|e| format!("failed to run `cargo metadata`: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let detail = stderr.trim();
        let label = if no_deps {
            "cargo metadata --no-deps --format-version 1"
        } else {
            "cargo metadata --format-version 1"
        };
        return Err(if detail.is_empty() {
            format!("`{label}` failed with {}", out.status)
        } else {
            format!("`{label}` failed with {}: {detail}", out.status)
        });
    }
    parse_cargo_metadata(&out.stdout)
}

/// Runs `cargo metadata --no-deps --format-version 1`.
pub fn load_cargo_metadata(manifest_path: Option<&Path>) -> Result<CargoMetadata, String> {
    run_cargo_metadata(manifest_path, None, true, None, CargoMetadataFeatures::default())
}

/// Runs `cargo metadata --no-deps --format-version 1` in `cwd`.
pub fn load_cargo_metadata_in(
    manifest_path: Option<&Path>,
    cwd: &Path,
) -> Result<CargoMetadata, String> {
    run_cargo_metadata(manifest_path, Some(cwd), true, None, CargoMetadataFeatures::default())
}

/// Runs full `cargo metadata --format-version 1` in `cwd` with explicit feature flags and optional
/// `--filter-platform` triple.
pub fn load_full_cargo_metadata_with_features_in(
    manifest_path: Option<&Path>,
    cwd: &Path,
    filter_platform: Option<&str>,
    feature_opts: CargoMetadataFeatures<'_>,
) -> Result<CargoMetadata, String> {
    run_cargo_metadata(manifest_path, Some(cwd), false, filter_platform, feature_opts)
}

/// Runs full `cargo metadata --format-version 1` in `cwd`, optionally filtered to `filter_platform`.
pub fn load_full_cargo_metadata_in(
    manifest_path: Option<&Path>,
    cwd: &Path,
    filter_platform: Option<&str>,
) -> Result<CargoMetadata, String> {
    load_full_cargo_metadata_with_features_in(
        manifest_path,
        cwd,
        filter_platform,
        CargoMetadataFeatures::default(),
    )
}

/// Resolves the active Cargo target directory, falling back cleanly when outside a workspace.
pub fn resolve_cargo_target_dir_or_fallback(workspace_root: &Path) -> PathBuf {
    load_cargo_metadata(None)
        .map(|m| m.target_directory)
        .unwrap_or_else(|_| {
            let cwd = std::env::current_dir().unwrap_or_else(|_| workspace_root.to_path_buf());
            resolve_target_dir_with_env(
                workspace_root,
                &cwd,
                None,
                std::env::var_os("CARGO_TARGET_DIR").as_deref(),
            )
        })
}

/// Resolves the enclosing Cargo workspace root using preloaded metadata when available.
pub fn workspace_root_from_meta(meta: Option<&CargoMetadata>) -> PathBuf {
    if let Some(m) = meta && m.workspace_root.is_dir() {
        return m.workspace_root.clone();
    }
    std::env::current_dir()
        .ok()
        .and_then(|cwd| nativeview_cargo::find_workspace_root(&cwd))
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join(".."))
}

/// Resolves the enclosing Cargo workspace root.
pub fn find_workspace_root() -> PathBuf {
    workspace_root_from_meta(load_cargo_metadata(None).ok().as_ref())
}

/// Finds a package in `meta` by name (preferring workspace members when duplicate names exist).
pub fn find_package<'a>(meta: &'a CargoMetadata, package_name: &str) -> Option<&'a CargoPackageInfo> {
    if !meta.workspace_members.is_empty()
        && let Some(pkg) = meta
            .packages
            .iter()
            .find(|p| p.name == package_name && meta.workspace_members.iter().any(|m| m == &p.id))
    {
        return Some(pkg);
    }
    meta.packages.iter().find(|p| p.name == package_name)
}

fn find_child_cdylib_package<'a>(
    meta: &'a CargoMetadata,
    parent: &CargoPackageInfo,
) -> Option<&'a CargoPackageInfo> {
    let child_manifest = parent.manifest_dir()?.join("cdylib").join("Cargo.toml");
    let canon_child = std::fs::canonicalize(&child_manifest).ok();
    meta.packages.iter().find(|p| {
        p.cdylib_name.is_some()
            && (p.manifest_path == child_manifest
                || canon_child.as_ref().is_some_and(|c| {
                    std::fs::canonicalize(&p.manifest_path).ok().as_ref() == Some(c)
                }))
    })
}

/// Selects the target `cdylib` package from `meta` given optional `--package` and `--manifest-path`.
///
/// For split leaf-export apps (`[INV:app-export-leaf-only]`, where `<app>/Cargo.toml` is an rlib/bin
/// and `<app>/cdylib/Cargo.toml` exports `nv_get_interface`), automatically resolves to the child
/// `cdylib/` package.
pub fn select_cdylib_package<'a>(
    meta: &'a CargoMetadata,
    package: Option<&str>,
    manifest_path: Option<&Path>,
) -> Result<&'a CargoPackageInfo, String> {
    if let Some(pkg_name) = package {
        let Some(pkg) = find_package(meta, pkg_name) else {
            let available: Vec<&str> = meta
                .packages
                .iter()
                .filter(|p| p.cdylib_name.is_some())
                .map(|p| p.name.as_str())
                .collect();
            return Err(if available.is_empty() {
                format!("package '{pkg_name}' not found in Cargo metadata")
            } else {
                format!(
                    "package '{pkg_name}' not found in Cargo metadata (available cdylib packages: {})",
                    available.join(", ")
                )
            });
        };
        if pkg.cdylib_name.is_none() {
            if let Some(child) = find_child_cdylib_package(meta, pkg) {
                return Ok(child);
            }
            return Err(format!(
                "package '{}' has no `cdylib` library target (add `crate-type = [\"cdylib\"]` under `[lib]` in {})",
                pkg.name,
                pkg.manifest_path.display()
            ));
        }
        return Ok(pkg);
    }

    if let Some(mp) = manifest_path {
        let canonical_req = std::fs::canonicalize(mp).ok();
        if let Some(exact) = meta.packages.iter().find(|p| {
            p.manifest_path == mp
                || canonical_req
                    .as_ref()
                    .is_some_and(|c| std::fs::canonicalize(&p.manifest_path).ok().as_ref() == Some(c))
        }) {
            if exact.cdylib_name.is_none() {
                if let Some(child) = find_child_cdylib_package(meta, exact) {
                    return Ok(child);
                }
                return Err(format!(
                    "package '{}' at {} has no `cdylib` library target (add `crate-type = [\"cdylib\"]` under `[lib]`)",
                    exact.name,
                    exact.manifest_path.display()
                ));
            }
            return Ok(exact);
        }

        let cdylibs: Vec<&CargoPackageInfo> = meta
            .packages
            .iter()
            .filter(|p| {
                p.cdylib_name.is_some()
                    && (meta.workspace_members.is_empty()
                        || meta.workspace_members.iter().any(|m| m == &p.id))
            })
            .collect();
        return match cdylibs.as_slice() {
            [only] => Ok(*only),
            [] => Err(format!("no package with a `cdylib` library target found for manifest '{}'", mp.display())),
            many => {
                let names: Vec<&str> = many.iter().map(|p| p.name.as_str()).collect();
                Err(format!(
                    "multiple `cdylib` packages found for manifest '{}'; pass --package <name> (candidates: {})",
                    mp.display(),
                    names.join(", ")
                ))
            }
        };
    }

    Err("specify --dylib <path>, --package <name>, or --manifest-path <Cargo.toml>".to_owned())
}

#[cfg(test)]
mod tests;
