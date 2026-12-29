//! `cargo metadata --format-version 1` parsing and loading helpers.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;

use crate::manifest::{ModulePermission, PermissionPlatforms};

use super::{absolutize_path, absolutize_path_from, preserve_relative_cargo_target_dir_from};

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

/// Normal Cargo dependency edge (`kind = null`, including optional dependencies so graph
/// traversal, default-feature propagation, and feature-shadow checks stay accurate).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CargoNormalDep {
    /// Cargo package name of the dependency.
    pub name: String,
    /// Crate alias used in `[dependencies]` (`rename` when set, otherwise `name`).
    pub used_as: String,
    /// Optional local filesystem path for path dependencies.
    pub path: Option<PathBuf>,
    /// Whether `default-features` is enabled on this dependency edge (`true` unless explicitly `false`).
    pub uses_default_features: bool,
    /// Whether the dependency is declared `optional = true`.
    pub optional: bool,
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
    /// Whether `[features] default = [...]` is non-empty.
    pub default_features_non_empty: bool,
    /// Feature targets listed under `[features] origins = [...]` when declared.
    pub origins_targets: Vec<String>,
    /// Local filesystem paths of non-dev path dependencies.
    pub path_deps: Vec<PathBuf>,
    /// Normal dependencies (`kind = null`, including `optional = true` entries).
    pub deps: Vec<CargoNormalDep>,
    /// Optional `[package.metadata.nativeview].host_module` (or optional component-plugin) token.
    pub host_module: Option<String>,
    /// Optional `[package.metadata.nativeview].spec` relative path (e.g. `"src/spec.rs"`).
    pub spec_rel: Option<String>,
    /// `[package.metadata.nativeview.permissions]`: `[permissions]` keys every app linking this
    /// package needs, lowered with default reasons unless the app overrides them.
    pub permissions: Vec<ModulePermission>,
}

impl CargoMetadata {
    /// Resolves `nv dev` `origins` features and optional extra workspace packages across the
    /// dependency graph (handling direct `origins`, core NativeView deps, and wrapper `cdylib`
    /// crates over local/workspace app crates).
    pub fn resolve_dev_origins(&self, pkg: &CargoPackageInfo) -> super::origins::DevOriginsPlan {
        super::origins::resolve_dev_origins(self, pkg)
    }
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

    /// Single-package `nv dev` features (for full wrapper-`cdylib` graph discovery use
    /// [`CargoMetadata::resolve_dev_origins`]).
    pub fn dev_features(&self) -> Vec<String> {
        if self.has_feature("origins") {
            return vec!["origins".to_owned()];
        }
        super::origins::find_direct_core_nv_dep(self)
            .map(|dep| format!("{}/origins", dep.used_as))
            .into_iter()
            .collect()
    }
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
            let features_obj = pkg.get("features").and_then(serde_json::Value::as_object);
            let mut features: Vec<String> = features_obj
                .map(|obj| obj.keys().cloned().collect())
                .unwrap_or_default();
            features.sort();
            let default_features_non_empty = features_obj
                .and_then(|obj| obj.get("default"))
                .and_then(serde_json::Value::as_array)
                .is_some_and(|arr| !arr.is_empty());
            let origins_targets: Vec<String> = features_obj
                .and_then(|obj| obj.get("origins"))
                .and_then(serde_json::Value::as_array)
                .map(|arr| arr.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
                .unwrap_or_default();
            let path_deps: Vec<PathBuf> = pkg
                .get("dependencies")
                .and_then(serde_json::Value::as_array)
                .into_iter()
                .flatten()
                .filter(|d| d.get("kind").and_then(serde_json::Value::as_str) != Some("dev"))
                .filter_map(|d| d.get("path").and_then(serde_json::Value::as_str).map(PathBuf::from))
                .collect();
            let deps: Vec<CargoNormalDep> = pkg
                .get("dependencies")
                .and_then(serde_json::Value::as_array)
                .into_iter()
                .flatten()
                .filter(|d| d.get("kind").is_none_or(serde_json::Value::is_null))
                .filter_map(|d| {
                    let name = d.get("name").and_then(serde_json::Value::as_str)?;
                    let used_as = d.get("rename").and_then(serde_json::Value::as_str).unwrap_or(name);
                    let path = d.get("path").and_then(serde_json::Value::as_str).map(PathBuf::from);
                    let uses_default_features = d
                        .get("uses_default_features")
                        .and_then(serde_json::Value::as_bool)
                        .unwrap_or(true);
                    let optional = d
                        .get("optional")
                        .and_then(serde_json::Value::as_bool)
                        .unwrap_or(false);
                    Some(CargoNormalDep {
                        name: name.to_owned(),
                        used_as: used_as.to_owned(),
                        path,
                        uses_default_features,
                        optional,
                    })
                })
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
                default_features_non_empty,
                origins_targets,
                path_deps,
                deps,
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
