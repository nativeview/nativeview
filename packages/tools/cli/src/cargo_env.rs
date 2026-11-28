//! Shared Cargo metadata, target-directory, `cdylib`, and binary resolution helpers.
//!
//! Honors `CARGO_TARGET_DIR`, `.cargo/config.toml` (`build.target-dir`), and external project
//! manifests (`--manifest-path`) via `cargo metadata --no-deps --format-version 1` instead of
//! hardcoding `target/debug` or internal workspace example paths.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;

/// Parsed subset of `cargo metadata --no-deps --format-version 1`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CargoMetadata {
    pub target_directory: PathBuf,
    pub workspace_root: PathBuf,
    pub packages: Vec<CargoPackageInfo>,
}

/// Package metadata relevant to `nve` (`cdylib` / `bin` targets and manifest directory).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CargoPackageInfo {
    pub name: String,
    pub manifest_path: PathBuf,
    pub cdylib_name: Option<String>,
    pub bin_names: Vec<String>,
}

impl CargoPackageInfo {
    /// Directory containing this package's `Cargo.toml`.
    pub(crate) fn manifest_dir(&self) -> Option<&Path> {
        self.manifest_path.parent()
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
    if cfg!(target_os = "macos") {
        format!("lib{normalized}.dylib")
    } else if cfg!(target_os = "windows") {
        format!("{normalized}.dll")
    } else {
        format!("lib{normalized}.so")
    }
}

/// Platform-specific executable filename for a Cargo binary name.
pub(crate) fn exe_filename(bin_name: &str) -> String {
    if cfg!(target_os = "windows") {
        format!("{bin_name}.exe")
    } else {
        bin_name.to_owned()
    }
}

/// Cargo profile directory name (`"release"` or `"debug"`).
pub(crate) fn profile_dir_name(release: bool) -> &'static str {
    if release { "release" } else { "debug" }
}

/// Expected compiled `cdylib` path under `target_dir/<profile>/`.
pub(crate) fn dylib_path_in(target_dir: &Path, lib_or_pkg_name: &str, release: bool) -> PathBuf {
    target_dir
        .join(profile_dir_name(release))
        .join(dylib_filename(lib_or_pkg_name))
}

/// Pure target-directory resolver: explicit override -> `CARGO_TARGET_DIR` -> `<base_dir>/target`.
pub(crate) fn resolve_target_dir_with_env(
    base_dir: &Path,
    override_dir: Option<PathBuf>,
    env_target_dir: Option<&OsStr>,
) -> PathBuf {
    if let Some(dir) = override_dir {
        return if dir.is_absolute() {
            dir
        } else {
            base_dir.join(dir)
        };
    }
    if let Some(raw) = env_target_dir
        && let Some(trimmed) = raw.to_str().map(str::trim)
        && !trimmed.is_empty()
    {
        let p = PathBuf::from(trimmed);
        return if p.is_absolute() {
            p
        } else {
            base_dir.join(p)
        };
    }
    if let Some(raw) = env_target_dir
        && raw.to_str().is_none()
        && !raw.is_empty()
    {
        let p = PathBuf::from(raw);
        return if p.is_absolute() {
            p
        } else {
            base_dir.join(p)
        };
    }
    base_dir.join("target")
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
            let manifest_path = pkg
                .get("manifest_path")
                .and_then(serde_json::Value::as_str)
                .map(PathBuf::from)
                .unwrap_or_default();
            let mut cdylib_name = None;
            let mut bin_names = Vec::new();
            if let Some(targets) = pkg.get("targets").and_then(serde_json::Value::as_array) {
                for target in targets {
                    let Some(tname) = target.get("name").and_then(serde_json::Value::as_str) else {
                        continue;
                    };
                    let Some(kinds) = target.get("kind").and_then(serde_json::Value::as_array)
                    else {
                        continue;
                    };
                    for kind in kinds.iter().filter_map(serde_json::Value::as_str) {
                        if kind == "cdylib" && cdylib_name.is_none() {
                            cdylib_name = Some(tname.replace('-', "_"));
                        } else if kind == "bin" {
                            bin_names.push(tname.to_owned());
                        }
                    }
                }
            }
            packages.push(CargoPackageInfo {
                name: name.to_owned(),
                manifest_path,
                cdylib_name,
                bin_names,
            });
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

/// Runs `cargo metadata --no-deps --format-version 1` (optionally for an external `--manifest-path`).
pub(crate) fn load_cargo_metadata(manifest_path: Option<&Path>) -> Result<CargoMetadata, String> {
    let mut cmd = ProcessCommand::new("cargo");
    cmd.args(["metadata", "--no-deps", "--format-version", "1"]);
    if let Some(mp) = manifest_path {
        cmd.arg("--manifest-path").arg(mp);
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

/// Resolves the active Cargo target directory via `cargo metadata` (honoring `CARGO_TARGET_DIR`
/// and `.cargo/config.toml`).
pub(crate) fn resolve_cargo_target_dir() -> Result<PathBuf, String> {
    load_cargo_metadata(None).map(|m| m.target_directory)
}

/// Resolves the active Cargo target directory, falling back cleanly to `CARGO_TARGET_DIR` or
/// `<workspace_root>/target` when run outside a Cargo workspace.
pub(crate) fn resolve_cargo_target_dir_or_fallback(workspace_root: &Path) -> PathBuf {
    resolve_cargo_target_dir().unwrap_or_else(|_| {
        resolve_target_dir_with_env(
            workspace_root,
            None,
            std::env::var_os("CARGO_TARGET_DIR").as_deref(),
        )
    })
}

/// Resolves the enclosing Cargo workspace root (via `cargo metadata`, walking up from `cwd`, or
/// falling back to the `nve-cli` manifest ancestor).
pub(crate) fn find_workspace_root() -> PathBuf {
    if let Ok(meta) = load_cargo_metadata(None)
        && meta.workspace_root.is_dir()
    {
        return meta.workspace_root;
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

/// Finds a package in `meta` by name.
pub(crate) fn find_package<'a>(
    meta: &'a CargoMetadata,
    package_name: &str,
) -> Option<&'a CargoPackageInfo> {
    meta.packages.iter().find(|p| p.name == package_name)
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

/// Resolves and builds a Cargo package's `cdylib` (works for both workspace packages and
/// arbitrary external Cargo projects via `--manifest-path`).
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
    let pkg = select_cdylib_package(&meta, package, manifest_path)?;
    let lib_name = pkg
        .cdylib_name
        .clone()
        .ok_or_else(|| format!("package '{}' has no `cdylib` target", pkg.name))?;

    let mut cmd = ProcessCommand::new("cargo");
    cmd.arg("build");
    if let Some(mp) = manifest_path {
        cmd.arg("--manifest-path").arg(mp);
    }
    if locked && meta.workspace_root.join("Cargo.lock").is_file() {
        cmd.arg("--locked");
    }
    if release {
        cmd.arg("--release");
    }
    cmd.args(["-p", &pkg.name, "--lib"]);

    let status = cmd
        .status()
        .map_err(|e| format!("failed to invoke `cargo build -p {} --lib`: {e}", pkg.name))?;
    if !status.success() {
        return Err(format!(
            "`cargo build -p {} --lib` failed with {status}",
            pkg.name
        ));
    }

    let dylib_path = dylib_path_in(&meta.target_directory, &lib_name, release);
    if !dylib_path.is_file() {
        return Err(format!(
            "built '{}' but expected cdylib at '{}' was not found",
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

/// Builds a binary target of a workspace package (honoring `CARGO_TARGET_DIR`) and returns the
/// compiled executable path.
pub(crate) fn build_workspace_bin(
    package: &str,
    bin_name: &str,
    no_default_features: bool,
) -> Result<PathBuf, String> {
    let meta = load_cargo_metadata(None)?;
    let pkg = find_package(&meta, package).ok_or_else(|| {
        format!("workspace package '{package}' not found in `cargo metadata`")
    })?;
    if !pkg.bin_names.iter().any(|b| b == bin_name) {
        return Err(format!(
            "package '{package}' does not declare binary target '{bin_name}'"
        ));
    }

    let mut cmd = ProcessCommand::new("cargo");
    cmd.arg("build");
    if meta.workspace_root.join("Cargo.lock").is_file() {
        cmd.arg("--locked");
    }
    if no_default_features {
        cmd.arg("--no-default-features");
    }
    cmd.args(["-p", package, "--bin", bin_name]);

    let status = cmd.status().map_err(|e| {
        format!("failed to invoke `cargo build -p {package} --bin {bin_name}`: {e}")
    })?;
    if !status.success() {
        return Err(format!(
            "`cargo build -p {package} --bin {bin_name}` failed with {status}"
        ));
    }

    let bin = meta
        .target_directory
        .join("debug")
        .join(exe_filename(bin_name));
    if bin.is_file() {
        Ok(bin)
    } else {
        Err(format!(
            "built '{package}' binary '{bin_name}' but expected executable at '{}' was not found",
            bin.display()
        ))
    }
}

/// Resolves a workspace package's `src/` directory via `cargo metadata`.
pub(crate) fn package_src_dir(package: &str) -> Option<PathBuf> {
    let meta = load_cargo_metadata(None).ok()?;
    let pkg = find_package(&meta, package)?;
    let src = pkg.manifest_dir()?.join("src");
    src.is_dir().then_some(src)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_META: &[u8] = br#"{
        "target_directory": "/tmp/custom target",
        "workspace_root": "/repo",
        "packages": [
            {
                "name": "my-ext-app",
                "manifest_path": "/ext/Cargo.toml",
                "targets": [
                    { "name": "custom_lib", "kind": ["rlib", "cdylib"] }
                ]
            },
            {
                "name": "my-rlib-only",
                "manifest_path": "/ext/rlib/Cargo.toml",
                "targets": [
                    { "name": "my-rlib-only", "kind": ["rlib"] },
                    { "name": "my-tool", "kind": ["bin"] }
                ]
            }
        ]
    }"#;

    #[test]
    fn parses_metadata_targets_and_selects_cdylib_packages() {
        let meta = parse_cargo_metadata(SAMPLE_META).expect("parse sample metadata");
        assert_eq!(meta.target_directory, PathBuf::from("/tmp/custom target"));
        assert_eq!(meta.workspace_root, PathBuf::from("/repo"));
        assert_eq!(meta.packages.len(), 2);
        assert_eq!(meta.packages[0].cdylib_name.as_deref(), Some("custom_lib"));
        assert_eq!(meta.packages[1].cdylib_name, None);
        assert_eq!(meta.packages[1].bin_names, vec!["my-tool"]);

        let selected = select_cdylib_package(&meta, Some("my-ext-app"), None).unwrap();
        assert_eq!(selected.name, "my-ext-app");

        let by_manifest =
            select_cdylib_package(&meta, None, Some(Path::new("/ext/Cargo.toml"))).unwrap();
        assert_eq!(by_manifest.name, "my-ext-app");

        let rlib_err = select_cdylib_package(&meta, Some("my-rlib-only"), None).unwrap_err();
        assert!(rlib_err.contains("cdylib"), "got: {rlib_err}");

        let missing_err = select_cdylib_package(&meta, Some("does-not-exist"), None).unwrap_err();
        assert!(missing_err.contains("my-ext-app"), "got: {missing_err}");

        assert!(select_cdylib_package(&meta, None, None).is_err());
    }

    #[test]
    fn resolves_target_dir_override_env_and_default_deterministically() {
        let root = Path::new("/repo");
        assert_eq!(
            resolve_target_dir_with_env(root, None, None),
            PathBuf::from("/repo/target")
        );
        assert_eq!(
            resolve_target_dir_with_env(root, None, Some(OsStr::new("  "))),
            PathBuf::from("/repo/target")
        );
        assert_eq!(
            resolve_target_dir_with_env(root, None, Some(OsStr::new("/tmp/custom-target"))),
            PathBuf::from("/tmp/custom-target")
        );
        assert_eq!(
            resolve_target_dir_with_env(root, None, Some(OsStr::new("rel-target"))),
            PathBuf::from("/repo/rel-target")
        );
        assert_eq!(
            resolve_target_dir_with_env(
                root,
                Some(PathBuf::from("/override")),
                Some(OsStr::new("/tmp/ignored"))
            ),
            PathBuf::from("/override")
        );
        assert_eq!(
            resolve_target_dir_with_env(
                root,
                Some(PathBuf::from("rel-override")),
                Some(OsStr::new("/tmp/ignored"))
            ),
            PathBuf::from("/repo/rel-override")
        );
    }

    #[test]
    fn dylib_and_exe_paths_cover_profiles_and_hyphens() {
        let dbg = dylib_path_in(Path::new("/cache/target"), "my-cool-app", false);
        let rel = dylib_path_in(Path::new("/cache/target"), "my-cool-app", true);
        let expected_name = dylib_filename("my_cool_app");
        assert_eq!(dbg, PathBuf::from("/cache/target/debug").join(&expected_name));
        assert_eq!(rel, PathBuf::from("/cache/target/release").join(&expected_name));
        if cfg!(windows) {
            assert_eq!(exe_filename("nve-skia-shell"), "nve-skia-shell.exe");
        } else {
            assert_eq!(exe_filename("nve-skia-shell"), "nve-skia-shell");
        }
    }
}
