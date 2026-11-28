//! `cargo nve docs build` — delegates static SSR + WASM site builds to the selected docs site
//! package binary (`--site-package`, auto-detecting `nve-docs-site` inside the workspace).

use std::path::PathBuf;
use std::process::Command;

use crate::cargo_env;

const DEFAULT_WORKSPACE_DOCS_SITE_PKG: &str = "nve-docs-site";

/// Build configuration for `cargo nve docs build`.
#[derive(Debug, Clone)]
pub(crate) struct BuildOptions {
    pub content: PathBuf,
    pub out: PathBuf,
    pub base_path: String,
    pub site_url: String,
    pub skip_wasm: bool,
    pub web_shell_dist: Option<PathBuf>,
    pub with_examples: bool,
    pub site_package: Option<String>,
}

/// Resolves and builds the site builder binary (`--no-default-features` so `cdylib-export`
/// symbols are never linked into the builder executable) when an explicit `--site-package` is
/// supplied or `nve-docs-site` exists in the active Cargo workspace.
pub(crate) fn resolve_site_package_bin(
    explicit_pkg: Option<&str>,
) -> Result<Option<(String, PathBuf)>, String> {
    if let Some(pkg) = explicit_pkg {
        let bin = cargo_env::build_workspace_bin(pkg, pkg, true)?;
        return Ok(Some((pkg.to_owned(), bin)));
    }
    let Ok(meta) = cargo_env::load_cargo_metadata(None) else {
        return Ok(None);
    };
    let Some(pkg) = cargo_env::find_package(&meta, DEFAULT_WORKSPACE_DOCS_SITE_PKG) else {
        return Ok(None);
    };
    if !pkg.bin_names.iter().any(|b| b == DEFAULT_WORKSPACE_DOCS_SITE_PKG) {
        return Ok(None);
    }
    let bin = cargo_env::build_workspace_bin(
        DEFAULT_WORKSPACE_DOCS_SITE_PKG,
        DEFAULT_WORKSPACE_DOCS_SITE_PKG,
        true,
    )?;
    Ok(Some((DEFAULT_WORKSPACE_DOCS_SITE_PKG.to_owned(), bin)))
}

/// Executes the static documentation site build via the resolved site package binary.
pub(crate) fn run_build(opts: &BuildOptions) -> Result<(), String> {
    let Some((pkg, bin_path)) = resolve_site_package_bin(opts.site_package.as_deref())? else {
        return Err(
            "no docs site package found in workspace; pass `--site-package <cargo-pkg>` (or run `nve docs check --generic --content <dir>` for standalone MDX validation)".to_owned(),
        );
    };

    let target_dir =
        cargo_env::resolve_cargo_target_dir_or_fallback(&cargo_env::find_workspace_root());
    let mut cmd = Command::new(&bin_path);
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
        .arg(&target_dir);
    if opts.skip_wasm {
        cmd.arg("--skip-wasm");
    }
    if let Some(dist) = &opts.web_shell_dist {
        cmd.arg("--web-shell-dist").arg(dist);
    }
    if opts.with_examples {
        cmd.arg("--with-examples");
    }

    let status = cmd
        .status()
        .map_err(|e| format!("failed to run docs site binary '{}' ({pkg}): {e}", bin_path.display()))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("`{pkg} build` exited with {status}"))
    }
}
