//! Shared Cargo metadata, target-directory, `cdylib`, and binary resolution helpers.
//!
//! Honors `CARGO_TARGET_DIR` (relative to `current_dir`, matching Cargo), `CARGO_BUILD_TARGET` /
//! `[build] target` via `cargo build --message-format=json-render-diagnostics` artifact paths,
//! and external `--manifest-path` projects (running Cargo with `.current_dir(manifest_dir)` so
//! external `.cargo/config.toml` files apply).

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command as ProcessCommand, Stdio};

/// Parsed subset of `cargo metadata --no-deps --format-version 1`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CargoMetadata {
    pub target_directory: PathBuf,
    pub workspace_root: PathBuf,
    pub packages: Vec<CargoPackageInfo>,
}

/// Package metadata relevant to `nve` (`cdylib` / `bin` targets, features, and manifest dir).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CargoPackageInfo {
    pub id: String,
    pub name: String,
    pub manifest_path: PathBuf,
    pub cdylib_name: Option<String>,
    pub bin_names: Vec<String>,
    pub features: Vec<String>,
    pub path_deps: Vec<PathBuf>,
}

impl CargoPackageInfo {
    /// Directory containing this package's `Cargo.toml`.
    pub(crate) fn manifest_dir(&self) -> Option<&Path> {
        self.manifest_path.parent()
    }

    /// Returns `true` when this package declares `feature` under `[features]`.
    pub(crate) fn has_feature(&self, feature: &str) -> bool {
        self.features.iter().any(|f| f == feature)
    }
}

/// Result of resolving and building a Cargo package's `cdylib`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BuiltCdylib {
    pub package_name: String,
    pub lib_name: String,
    pub dylib_path: PathBuf,
}

/// Platform-specific dynamic library filename for a Rust library crate name (`foo_bar`).
pub(crate) fn dylib_filename(lib_name: &str) -> String {
    let normalized = lib_name.replace('-', "_");
    format!(
        "{}{normalized}{}",
        std::env::consts::DLL_PREFIX,
        std::env::consts::DLL_SUFFIX
    )
}

/// Platform-specific executable filename for a Cargo binary name.
pub(crate) fn exe_filename(bin_name: &str) -> String {
    format!("{bin_name}{}", std::env::consts::EXE_SUFFIX)
}

/// Cargo profile directory name (`"release"` or `"debug"`).
pub(crate) fn profile_dir_name(release: bool) -> &'static str {
    if release { "release" } else { "debug" }
}

/// Expected compiled `cdylib` path under `target_dir/<profile>/` (used for pure path helpers).
pub(crate) fn dylib_path_in(target_dir: &Path, lib_or_pkg_name: &str, release: bool) -> PathBuf {
    target_dir
        .join(profile_dir_name(release))
        .join(dylib_filename(lib_or_pkg_name))
}

/// Pure target-directory resolver:
/// 1. Explicit `override_dir` (relative paths resolved against `workspace_root`)
/// 2. `CARGO_TARGET_DIR` (relative paths resolved against `cwd`, matching Cargo's exact rule)
/// 3. Fallback `<workspace_root>/target`
pub(crate) fn resolve_target_dir_with_env(
    workspace_root: &Path,
    cwd: &Path,
    override_dir: Option<PathBuf>,
    env_target_dir: Option<&OsStr>,
) -> PathBuf {
    if let Some(dir) = override_dir {
        return if dir.is_absolute() {
            dir
        } else {
            workspace_root.join(dir)
        };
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
/// in a different working directory (e.g., an external `--manifest-path`'s parent directory).
pub(crate) fn preserve_relative_cargo_target_dir(cmd: &mut ProcessCommand) {
    let Some(raw) = std::env::var_os("CARGO_TARGET_DIR") else {
        return;
    };
    let path = match raw.to_str() {
        Some(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return;
            }
            PathBuf::from(trimmed)
        }
        None if raw.is_empty() => return,
        None => PathBuf::from(&raw),
    };
    if !path.is_absolute()
        && let Ok(cwd) = std::env::current_dir()
    {
        cmd.env("CARGO_TARGET_DIR", cwd.join(path));
    }
}

fn absolutize_path(path: &Path) -> Result<PathBuf, String> {
    if path.is_absolute() {
        return Ok(path.to_path_buf());
    }
    std::env::current_dir()
        .map(|cwd| cwd.join(path))
        .map_err(|e| format!("failed to read current working directory: {e}"))
}

/// Parses `cargo metadata --no-deps --format-version 1` JSON output.
pub(crate) fn parse_cargo_metadata(stdout: &[u8]) -> Result<CargoMetadata, String> {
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

    let mut packages = Vec::new();
    if let Some(arr) = meta.get("packages").and_then(serde_json::Value::as_array) {
        for pkg in arr {
            let Some(name) = pkg.get("name").and_then(serde_json::Value::as_str) else {
                continue;
            };
            let id = pkg
                .get("id")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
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

            let (mut cdylib_name, mut bin_names) = (None, Vec::new());
            for target in pkg.get("targets").and_then(serde_json::Value::as_array).into_iter().flatten() {
                let (Some(tname), Some(kinds)) = (
                    target.get("name").and_then(serde_json::Value::as_str),
                    target.get("kind").and_then(serde_json::Value::as_array),
                ) else { continue };
                for kind in kinds.iter().filter_map(serde_json::Value::as_str) {
                    if kind == "cdylib" && cdylib_name.is_none() { cdylib_name = Some(tname.replace('-', "_")); }
                    else if kind == "bin" { bin_names.push(tname.to_owned()); }
                }
            }
            packages.push(CargoPackageInfo { id, name: name.to_owned(), manifest_path, cdylib_name, bin_names, features, path_deps });
        }
    }

    Ok(CargoMetadata {
        target_directory,
        workspace_root,
        packages,
    })
}

/// Parses only `target_directory` from `cargo metadata` JSON output.
#[cfg(test)]
pub(crate) fn parse_cargo_target_dir(stdout: &[u8]) -> Result<PathBuf, String> {
    parse_cargo_metadata(stdout).map(|m| m.target_directory)
}

/// Runs `cargo metadata --no-deps --format-version 1` (setting `.current_dir(manifest_dir)` for
/// external `--manifest-path` projects so Cargo loads their `.cargo/config.toml`).
pub(crate) fn load_cargo_metadata(manifest_path: Option<&Path>) -> Result<CargoMetadata, String> {
    let mut cmd = ProcessCommand::new("cargo");
    cmd.args(["metadata", "--no-deps", "--format-version", "1"]);
    if let Some(mp) = manifest_path {
        let abs_mp = absolutize_path(mp)?;
        preserve_relative_cargo_target_dir(&mut cmd);
        if let Some(dir) = abs_mp.parent() {
            cmd.current_dir(dir);
        }
        cmd.arg("--manifest-path").arg(&abs_mp);
    }
    let out = cmd
        .output()
        .map_err(|e| format!("failed to run `cargo metadata`: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let detail = stderr.trim();
        return Err(if detail.is_empty() {
            format!(
                "`cargo metadata --no-deps --format-version 1` failed with {}",
                out.status
            )
        } else {
            format!(
                "`cargo metadata --no-deps --format-version 1` failed with {}: {detail}",
                out.status
            )
        });
    }
    parse_cargo_metadata(&out.stdout)
}

/// Resolves the active Cargo target directory, falling back cleanly to `CARGO_TARGET_DIR` (relative
/// to `current_dir`) or `<workspace_root>/target` when run outside a Cargo workspace.
pub(crate) fn resolve_cargo_target_dir_or_fallback(workspace_root: &Path) -> PathBuf {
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
pub(crate) fn workspace_root_from_meta(meta: Option<&CargoMetadata>) -> PathBuf {
    if let Some(m) = meta
        && m.workspace_root.is_dir()
    {
        return m.workspace_root.clone();
    }
    if let Ok(mut cur) = std::env::current_dir() {
        loop {
            let candidate = cur.join("Cargo.toml");
            if candidate.is_file()
                && std::fs::read_to_string(&candidate)
                    .map(|s| s.contains("[workspace]"))
                    .unwrap_or(false)
            {
                return cur;
            }
            if !cur.pop() {
                break;
            }
        }
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("..")
}

/// Resolves the enclosing Cargo workspace root (via `cargo metadata`, walking up from `cwd`, or
/// falling back to the `nve-cli` manifest ancestor).
pub(crate) fn find_workspace_root() -> PathBuf {
    let meta = load_cargo_metadata(None).ok();
    workspace_root_from_meta(meta.as_ref())
}

/// Finds a package in `meta` by name.
pub(crate) fn find_package<'a>(
    meta: &'a CargoMetadata,
    package_name: &str,
) -> Option<&'a CargoPackageInfo> {
    meta.packages.iter().find(|p| p.name == package_name)
}

/// Resolves a workspace package's `src/` directory from already-loaded `CargoMetadata`.
pub(crate) fn package_src_dir_in(meta: &CargoMetadata, package: &str) -> Option<PathBuf> {
    let pkg = find_package(meta, package)?;
    let src = pkg.manifest_dir()?.join("src");
    src.is_dir().then_some(src)
}

/// Selects the target `cdylib` package from `meta` given optional `--package` and `--manifest-path`.
pub(crate) fn select_cdylib_package<'a>(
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
            .filter(|p| p.cdylib_name.is_some())
            .collect();
        return match cdylibs.as_slice() {
            [only] => Ok(*only),
            [] => Err(format!(
                "no package with a `cdylib` library target found for manifest '{}'",
                mp.display()
            )),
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

fn artifact_matches_package(msg: &serde_json::Value, package_id: &str, target_name: &str) -> bool {
    if !package_id.is_empty() {
        return msg.get("package_id").and_then(serde_json::Value::as_str) == Some(package_id);
    }
    msg.pointer("/target/name")
        .and_then(serde_json::Value::as_str)
        .is_some_and(|n| n.replace('-', "_") == target_name.replace('-', "_"))
}

fn array_contains_str(val: Option<&serde_json::Value>, needle: &str) -> bool {
    val.and_then(serde_json::Value::as_array)
        .is_some_and(|arr| arr.iter().any(|v| v.as_str() == Some(needle)))
}

/// Extracts the authoritative compiled `cdylib` artifact path from
/// `cargo build --message-format=json-render-diagnostics` stdout (handles `CARGO_BUILD_TARGET`,
/// `[build] target`, `--release`, and Windows `.dll` vs `.dll.lib` disambiguation).
pub(crate) fn parse_cdylib_artifact_from_json(
    stdout: &[u8],
    package_id: &str,
    lib_name: &str,
    suffix: &str,
) -> Result<PathBuf, String> {
    let mut found: Option<PathBuf> = None;
    for line in stdout.split(|&b| b == b'\n') {
        if line.is_empty() {
            continue;
        }
        let Ok(msg) = serde_json::from_slice::<serde_json::Value>(line) else {
            continue;
        };
        if msg.get("reason").and_then(serde_json::Value::as_str) != Some("compiler-artifact") {
            continue;
        }
        if !artifact_matches_package(&msg, package_id, lib_name) {
            continue;
        }
        let is_cdylib = array_contains_str(msg.pointer("/target/crate_types"), "cdylib")
            || array_contains_str(msg.pointer("/target/kind"), "cdylib");
        if !is_cdylib {
            continue;
        }
        if let Some(files) = msg.get("filenames").and_then(serde_json::Value::as_array) {
            for f in files.iter().filter_map(serde_json::Value::as_str) {
                if f.ends_with(suffix) {
                    found = Some(PathBuf::from(f));
                }
            }
        }
    }
    found.ok_or_else(|| {
        format!("cargo JSON output contained no `cdylib` artifact ending with '{suffix}' for '{lib_name}'")
    })
}

/// Extracts the authoritative compiled binary executable path from
/// `cargo build --message-format=json-render-diagnostics` stdout.
pub(crate) fn parse_bin_artifact_from_json(
    stdout: &[u8],
    package_id: &str,
    bin_name: &str,
) -> Result<PathBuf, String> {
    let mut found: Option<PathBuf> = None;
    for line in stdout.split(|&b| b == b'\n') {
        if line.is_empty() {
            continue;
        }
        let Ok(msg) = serde_json::from_slice::<serde_json::Value>(line) else {
            continue;
        };
        if msg.get("reason").and_then(serde_json::Value::as_str) != Some("compiler-artifact") {
            continue;
        }
        if !package_id.is_empty()
            && msg.get("package_id").and_then(serde_json::Value::as_str) != Some(package_id)
        {
            continue;
        }
        if !array_contains_str(msg.pointer("/target/kind"), "bin") {
            continue;
        }
        if msg.pointer("/target/name").and_then(serde_json::Value::as_str) != Some(bin_name) {
            continue;
        }
        if let Some(exe) = msg
            .get("executable")
            .and_then(serde_json::Value::as_str)
            .filter(|s| !s.is_empty())
        {
            found = Some(PathBuf::from(exe));
        }
    }
    found.ok_or_else(|| {
        format!("cargo JSON output contained no `bin` executable artifact for '{bin_name}'")
    })
}

/// Runs a configured Cargo build command with `--message-format=json-render-diagnostics`,
/// streaming human-readable diagnostics to stderr and returning stdout JSON lines.
pub(crate) fn run_cargo_json_command(
    cmd: &mut ProcessCommand,
    description: &str,
) -> Result<Vec<u8>, String> {
    let out = cmd
        .arg("--message-format=json-render-diagnostics")
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| format!("failed to invoke `{description}`: {e}"))?;
    if !out.status.success() {
        return Err(format!("`{description}` failed with {}", out.status));
    }
    Ok(out.stdout)
}

/// Builds a package's `cdylib` using already-loaded `CargoMetadata`, returning the authoritative
/// artifact path reported by Cargo JSON output.
pub(crate) fn build_package_cdylib_in(
    meta: &CargoMetadata,
    package: Option<&str>,
    manifest_path: Option<&Path>,
    release: bool,
    locked: bool,
) -> Result<BuiltCdylib, String> {
    let abs_manifest = match manifest_path {
        Some(mp) => {
            let abs = absolutize_path(mp)?;
            if !abs.is_file() {
                return Err(format!("manifest path does not exist: {}", mp.display()));
            }
            Some(abs)
        }
        None => None,
    };
    let pkg = select_cdylib_package(meta, package, abs_manifest.as_deref())?;
    let lib_name = pkg
        .cdylib_name
        .clone()
        .ok_or_else(|| format!("package '{}' has no `cdylib` target", pkg.name))?;

    let mut cmd = ProcessCommand::new("cargo");
    cmd.arg("build");
    preserve_relative_cargo_target_dir(&mut cmd);
    if let Some(ref abs_mp) = abs_manifest {
        if let Some(dir) = abs_mp.parent() {
            cmd.current_dir(dir);
        }
        cmd.arg("--manifest-path").arg(abs_mp);
    } else if meta.workspace_root.is_dir() {
        cmd.current_dir(&meta.workspace_root);
    }
    if locked && meta.workspace_root.join("Cargo.lock").is_file() {
        cmd.arg("--locked");
    }
    if release {
        cmd.arg("--release");
    }
    cmd.args(["-p", &pkg.name, "--lib"]);

    let stdout = run_cargo_json_command(&mut cmd, &format!("cargo build -p {} --lib", pkg.name))?;
    let dylib_path = parse_cdylib_artifact_from_json(
        &stdout,
        &pkg.id,
        &lib_name,
        std::env::consts::DLL_SUFFIX,
    )?;
    if !dylib_path.is_file() {
        return Err(format!(
            "built '{}' but Cargo-reported cdylib '{}' does not exist",
            pkg.name,
            dylib_path.display()
        ));
    }

    Ok(BuiltCdylib {
        package_name: pkg.name.clone(),
        lib_name,
        dylib_path,
    })
}

/// Resolves and builds a Cargo package's `cdylib` (loads metadata once).
pub(crate) fn build_package_cdylib(
    package: Option<&str>,
    manifest_path: Option<&Path>,
    release: bool,
    locked: bool,
) -> Result<BuiltCdylib, String> {
    if let Some(mp) = manifest_path
        && !mp.is_file()
    {
        return Err(format!("manifest path does not exist: {}", mp.display()));
    }
    let meta = load_cargo_metadata(manifest_path)?;
    build_package_cdylib_in(&meta, package, manifest_path, release, locked)
}

/// Builds a binary target of a workspace package using already-loaded `CargoMetadata` and returns
/// the authoritative executable path reported by Cargo JSON output.
pub(crate) fn build_workspace_bin_in(
    meta: &CargoMetadata,
    package: &str,
    bin_name: &str,
    no_default_features: bool,
) -> Result<PathBuf, String> {
    let pkg = find_package(meta, package)
        .ok_or_else(|| format!("workspace package '{package}' not found in `cargo metadata`"))?;
    if !pkg.bin_names.iter().any(|b| b == bin_name) {
        return Err(format!(
            "package '{package}' does not declare binary target '{bin_name}'"
        ));
    }

    let mut cmd = ProcessCommand::new("cargo");
    cmd.arg("build");
    preserve_relative_cargo_target_dir(&mut cmd);
    if meta.workspace_root.is_dir() {
        cmd.current_dir(&meta.workspace_root);
    }
    if meta.workspace_root.join("Cargo.lock").is_file() {
        cmd.arg("--locked");
    }
    if no_default_features {
        cmd.arg("--no-default-features");
    }
    cmd.args(["-p", package, "--bin", bin_name]);

    let stdout = run_cargo_json_command(
        &mut cmd,
        &format!("cargo build -p {package} --bin {bin_name}"),
    )?;
    let bin = parse_bin_artifact_from_json(&stdout, &pkg.id, bin_name)?;
    if bin.is_file() {
        Ok(bin)
    } else {
        Err(format!(
            "built '{package}' binary '{bin_name}' but Cargo-reported executable '{}' does not exist",
            bin.display()
        ))
    }
}

#[cfg(test)]
#[path = "cargo_env_tests.rs"]
mod tests;
