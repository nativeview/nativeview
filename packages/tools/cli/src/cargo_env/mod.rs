//! Shared Cargo metadata, `AppContext`, `NvSdkRoot`, target-directory, and artifact build helpers.

pub mod app_context;
pub mod artifact;
pub mod metadata;
pub mod origins;
mod output_dir;
pub mod public_cache;
pub mod sdk;

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;
use std::sync::OnceLock;

pub use metadata::{
    load_cargo_metadata, load_cargo_metadata_in, load_full_cargo_metadata_in,
    load_full_cargo_metadata_with_features_in, parse_cargo_metadata, parse_cargo_target_dir,
    CargoMetadata, CargoMetadataFeatures, CargoNormalDep, CargoPackageInfo,
};
pub use origins::{resolve_dev_origins, DevOriginsPlan};
pub use output_dir::give_own_output_dir;

pub use app_context::{
    is_nv_sdk_root, resolve_app_and_optional_sdk, resolve_app_and_optional_sdk_with_features,
    resolve_app_and_sdk, resolve_manifest_path_from_app_path, resolve_sdk_root, AppContext,
    AppMetadataFeatures, AppSelector, NvSdkRoot,
};
pub use artifact::{
    build_artifact, build_artifact_with_cargo_args_logged, build_artifact_with_log_sink,
    build_artifact_with_rustc_args,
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
