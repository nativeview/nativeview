//! `cargo nv docs build` — delegates static SSR + WASM site builds to the selected docs site
//! package binary (`--site-package`, auto-detecting `nativeview-docs-site` inside the workspace).

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::cargo_env::{self, CargoMetadata, CargoPackageInfo, NvSdkRoot};

const DEFAULT_WORKSPACE_DOCS_SITE_PKG: &str = "nativeview-docs-site";

/// Build configuration for `cargo nv docs build`.
#[derive(Debug, Clone)]
pub(crate) struct BuildOptions {
    pub content: PathBuf,
    pub out: PathBuf,
    pub base_path: String,
    pub site_url: String,
    pub skip_wasm: bool,
    pub web_engine: String,
    pub web_shell_dist: Option<PathBuf>,
    pub with_examples: bool,
    pub site_package: Option<String>,
}

/// Pre-built docs site binary resolved once per `nv docs` invocation so `docs dev` never
/// re-invokes `cargo metadata` or `cargo build` on `.mdx` content edits.
#[derive(Debug, Clone)]
pub(crate) struct SitePackageBin {
    pub package: String,
    pub bin_path: PathBuf,
    pub target_dir: PathBuf,
    pub abi_codegen_root: Option<PathBuf>,
}

/// Returns the NativeView monorepo root when `meta` belongs to (or path-depends on) a checkout
/// containing `packages/tools/xtask/Cargo.toml`, so `wasm32` builds can materialize gitignored
/// `*.generated.js` policy modules before compiling.
fn monorepo_abi_root(meta: &CargoMetadata) -> Option<PathBuf> {
    if meta
        .workspace_root
        .join("packages/tools/xtask/Cargo.toml")
        .is_file()
    {
        return Some(meta.workspace_root.clone());
    }
    meta.packages
        .iter()
        .find(|p| p.name == "nativeview-abi")
        .and_then(|p| p.manifest_path.ancestors().nth(4))
        .filter(|root| root.join("packages/tools/xtask/Cargo.toml").is_file())
        .map(Path::to_path_buf)
}

/// Selects the binary target of a docs site package: a binary matching `pkg.name`, or the single
/// declared binary.
pub(crate) fn select_site_bin_target(pkg: &CargoPackageInfo) -> Result<&str, String> {
    let bin_name = if let Some(exact) = pkg.bin_names.iter().find(|b| b.as_str() == pkg.name) {
        exact.as_str()
    } else if let [only] = pkg.bin_names.as_slice() {
        only.as_str()
    } else if pkg.bin_names.is_empty() {
        return Err(format!(
            "docs site package '{}' declares no binary target",
            pkg.name
        ));
    } else {
        return Err(format!(
            "docs site package '{}' declares multiple binary targets ({}) and none matches the package name",
            pkg.name,
            pkg.bin_names.join(", ")
        ));
    };
    Ok(bin_name)
}

/// Resolves and builds the site builder binary ONCE using preloaded `CargoMetadata`.
pub(crate) fn resolve_site_package_bin(
    meta: Option<&CargoMetadata>,
    explicit_pkg: Option<&str>,
) -> Result<Option<SitePackageBin>, String> {
    let owned_meta;
    let resolved_meta = match meta {
        Some(m) => m,
        None => match cargo_env::load_cargo_metadata(None) {
            Ok(m) => {
                owned_meta = m;
                &owned_meta
            }
            Err(err) => {
                if explicit_pkg.is_some() {
                    return Err(err);
                }
                return Ok(None);
            }
        },
    };

    let (pkg, is_explicit) = if let Some(pkg_name) = explicit_pkg {
        let found = cargo_env::find_package(resolved_meta, pkg_name).ok_or_else(|| {
            format!("docs site package '{pkg_name}' not found in `cargo metadata`")
        })?;
        (found, true)
    } else if let Some(found) =
        cargo_env::find_package(resolved_meta, DEFAULT_WORKSPACE_DOCS_SITE_PKG)
    {
        (found, false)
    } else {
        return Ok(None);
    };

    let bin_name = match select_site_bin_target(pkg) {
        Ok(sel) => sel,
        Err(err) if is_explicit => return Err(err),
        Err(_) => return Ok(None),
    };

    let bin_path =
        cargo_env::build_workspace_bin_in(resolved_meta, &pkg.name, bin_name)?;
    Ok(Some(SitePackageBin {
        package: pkg.name.clone(),
        bin_path,
        target_dir: resolved_meta.target_directory.clone(),
        abi_codegen_root: monorepo_abi_root(resolved_meta),
    }))
}

fn skip_abi_codegen_flag(value: Option<&str>) -> bool {
    value == Some("1")
}

fn skip_abi_codegen_from_env() -> bool {
    skip_abi_codegen_flag(std::env::var("NV_SKIP_CODEGEN").ok().as_deref())
}

/// Executes a static docs build using an already-built [`SitePackageBin`] (zero Cargo calls when
/// `opts.skip_wasm` is set).
pub(crate) fn run_build_with_bin(
    site_bin: &SitePackageBin,
    opts: &BuildOptions,
) -> Result<(), String> {
    let parsed_engine = crate::manifest::WebEngine::parse(&opts.web_engine)?;
    if !opts.skip_wasm
        && !skip_abi_codegen_from_env()
        && let Some(abi_root) = &site_bin.abi_codegen_root
    {
        crate::codegen::ensure_sdk_abi_headers(&NvSdkRoot(abi_root.clone()))?;
    }
    let mut cmd = Command::new(&site_bin.bin_path);
    cmd.arg("build")
        .arg("--content")
        .arg(&opts.content)
        .arg("--out")
        .arg(&opts.out)
        .arg("--base-path")
        .arg(&opts.base_path)
        .arg("--site-url")
        .arg(&opts.site_url)
        .arg("--target-dir")
        .arg(&site_bin.target_dir);
    if parsed_engine != crate::manifest::WebEngine::Wasm {
        cmd.arg("--web-engine").arg(parsed_engine.as_str());
    }
    if opts.skip_wasm {
        cmd.arg("--skip-wasm");
    }
    if let Some(dist) = &opts.web_shell_dist {
        cmd.arg("--web-shell-dist").arg(dist);
    }
    if opts.with_examples {
        cmd.arg("--with-examples");
    }

    let status = cmd.status().map_err(|e| {
        format!(
            "failed to run docs site binary '{}' ({}): {e}",
            site_bin.bin_path.display(),
            site_bin.package
        )
    })?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("`{} build` exited with {status}", site_bin.package))
    }
}

/// Executes the static documentation site build via the resolved site package binary.
pub(crate) fn run_build(opts: &BuildOptions) -> Result<(), String> {
    let meta = cargo_env::load_cargo_metadata(None).ok();
    let Some(site_bin) = resolve_site_package_bin(meta.as_ref(), opts.site_package.as_deref())?
    else {
        return Err(
            "no docs site package found in workspace; pass `--site-package <cargo-pkg>` (or run `nv docs check --generic --content <dir>` for standalone MDX validation)".to_owned(),
        );
    };
    run_build_with_bin(&site_bin, opts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pkg(name: &str, bins: &[&str], features: &[&str]) -> CargoPackageInfo {
        CargoPackageInfo {
            id: format!("path+file:///repo/{name}#0.1.0"),
            name: name.to_owned(),
            version: "0.1.0".to_owned(),
            manifest_path: PathBuf::from(format!("/repo/{name}/Cargo.toml")),
            cdylib_name: None,
            has_rlib: false,
            bin_names: bins.iter().map(|s| (*s).to_owned()).collect(),
            features: features.iter().map(|s| (*s).to_owned()).collect(),
            default_features_non_empty: false,
            origins_targets: Vec::new(),
            path_deps: Vec::new(),
            deps: Vec::new(),
            host_module: None,
            spec_rel: None,
            permissions: Vec::new(),
        }
    }

    #[test]
    fn select_site_bin_target_auto_selects_matching_or_single_bin() {
        let default_site = pkg("nativeview-docs-site", &["helper", "nativeview-docs-site"], &["default"]);
        assert_eq!(select_site_bin_target(&default_site).unwrap(), "nativeview-docs-site");

        let custom_single = pkg("acme-docs", &["build-docs"], &["default"]);
        assert_eq!(select_site_bin_target(&custom_single).unwrap(), "build-docs");

        let no_bins = pkg("acme-docs", &[], &[]);
        assert!(select_site_bin_target(&no_bins).is_err());

        let ambiguous = pkg("acme-docs", &["one", "two"], &[]);
        assert!(select_site_bin_target(&ambiguous).is_err());
    }

    #[test]
    fn monorepo_abi_root_detects_monorepo_and_path_dependency_roots() {
        let tmp = std::env::temp_dir().join(format!(
            "nv-docs-abi-root-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        let mono = tmp.join("mono");
        let xtask = mono.join("packages/tools/xtask");
        let abi_manifest = mono.join("packages/core/abi/Cargo.toml");
        std::fs::create_dir_all(&xtask).unwrap();
        std::fs::write(xtask.join("Cargo.toml"), "[package]\nname = \"nativeview-xtask\"\n").unwrap();
        std::fs::create_dir_all(abi_manifest.parent().unwrap()).unwrap();
        std::fs::write(&abi_manifest, "[package]\nname = \"nativeview-abi\"\n").unwrap();

        let mono_meta = CargoMetadata {
            target_directory: mono.join("target"),
            workspace_root: mono.clone(),
            workspace_members: Vec::new(),
            packages: Vec::new(),
            resolve_deps: Default::default(),
        };
        assert_eq!(monorepo_abi_root(&mono_meta), Some(mono.clone()));

        let mut abi_pkg = pkg("nativeview-abi", &[], &[]);
        abi_pkg.manifest_path = abi_manifest;
        let downstream = tmp.join("downstream");
        std::fs::create_dir_all(&downstream).unwrap();
        let downstream_meta = CargoMetadata {
            target_directory: downstream.join("target"),
            workspace_root: downstream.clone(),
            workspace_members: Vec::new(),
            packages: vec![abi_pkg],
            resolve_deps: Default::default(),
        };
        assert_eq!(monorepo_abi_root(&downstream_meta), Some(mono.clone()));

        let standalone_meta = CargoMetadata {
            target_directory: downstream.join("target"),
            workspace_root: downstream,
            workspace_members: Vec::new(),
            packages: Vec::new(),
            resolve_deps: Default::default(),
        };
        assert_eq!(monorepo_abi_root(&standalone_meta), None);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn skip_abi_codegen_flag_only_skips_when_explicitly_set_to_one() {
        assert!(skip_abi_codegen_flag(Some("1")));
        assert!(!skip_abi_codegen_flag(Some("0")));
        assert!(!skip_abi_codegen_flag(Some("")));
        assert!(!skip_abi_codegen_flag(Some("true")));
        assert!(!skip_abi_codegen_flag(None));
    }
}
