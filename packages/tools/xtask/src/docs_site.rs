//! `cargo xtask docs-site` — monorepo `nativeview-docs-site` check/build/dev automation.

use std::path::PathBuf;
use std::process::Command;

use clap::Subcommand;
use nativeview_cli::cargo_env;

const DOCS_SITE_PKG: &str = "nativeview-docs-site";

#[derive(Subcommand, Debug, Clone)]
pub(crate) enum DocsSiteAction {
    /// Validate monorepo docs content and LiveDemo IDs via `nativeview-docs-site`.
    Check {
        #[arg(long, default_value = "docs/content")]
        content: PathBuf,
    },
    /// Build the monorepo documentation site (with optional `--with-examples` web-shell bundling).
    Build {
        #[arg(long, default_value = "docs/content")]
        content: PathBuf,
        #[arg(long, default_value = "dist/docs")]
        out: PathBuf,
        #[arg(long, default_value = "")]
        base_path: String,
        #[arg(long, default_value = "https://nativeview.org")]
        site_url: String,
        #[arg(long, default_value_t = false)]
        skip_wasm: bool,
        #[arg(long)]
        web_shell_dist: Option<PathBuf>,
        #[arg(long, default_value_t = false)]
        with_examples: bool,
    },
    /// Delegate to `nv docs dev --site-package nativeview-docs-site`.
    Dev {
        #[arg(long, default_value = "docs/content")]
        content: PathBuf,
        #[arg(long, default_value_t = 4173)]
        port: u16,
        #[arg(long, default_value_t = false)]
        skip_wasm: bool,
    },
    /// Export `2x` Retina dark/light/OG bento PNGs via `nativeview-backend-skia`.
    Bento {
        #[arg(long, default_value = "dist/docs")]
        out: PathBuf,
        #[arg(long)]
        module: Option<String>,
    },
}

pub(crate) fn cmd_docs_site(action: DocsSiteAction) {
    let result = run_docs_site(action);
    if let Err(err) = result {
        eprintln!("error: {err}");
        std::process::exit(1);
    }
}

fn run_docs_site(action: DocsSiteAction) -> Result<(), String> {
    let meta = cargo_env::load_cargo_metadata(None)?;
    match action {
        DocsSiteAction::Check { content } => {
            let bin = cargo_env::build_workspace_bin_in(&meta, DOCS_SITE_PKG, DOCS_SITE_PKG)?;
            let status = Command::new(&bin)
                .arg("check")
                .arg("--content")
                .arg(&content)
                .status()
                .map_err(|e| format!("failed to run '{}': {e}", bin.display()))?;
            if status.success() {
                Ok(())
            } else {
                Err(format!("`{DOCS_SITE_PKG} check` exited with {status}"))
            }
        }
        DocsSiteAction::Build {
            content,
            out,
            base_path,
            site_url,
            skip_wasm,
            web_shell_dist,
            with_examples,
        } => {
            let bin = cargo_env::build_workspace_bin_in(&meta, DOCS_SITE_PKG, DOCS_SITE_PKG)?;
            let mut cmd = Command::new(&bin);
            cmd.arg("build")
                .arg("--content")
                .arg(&content)
                .arg("--out")
                .arg(&out)
                .arg("--base-path")
                .arg(&base_path)
                .arg("--site-url")
                .arg(&site_url)
                .arg("--target-dir")
                .arg(&meta.target_directory);
            if skip_wasm {
                cmd.arg("--skip-wasm");
            }
            if let Some(dist) = web_shell_dist {
                cmd.arg("--web-shell-dist").arg(dist);
            }
            if with_examples {
                cmd.arg("--with-examples");
            }
            let status = cmd
                .status()
                .map_err(|e| format!("failed to run '{}': {e}", bin.display()))?;
            if status.success() {
                Ok(())
            } else {
                Err(format!("`{DOCS_SITE_PKG} build` exited with {status}"))
            }
        }
        DocsSiteAction::Dev {
            content,
            port,
            skip_wasm,
        } => {
            let nv_bin = cargo_env::build_workspace_bin_in(&meta, "nativeview-cli", "nv")?;
            let mut cmd = Command::new(&nv_bin);
            cmd.args(["docs", "dev", "--site-package", DOCS_SITE_PKG])
                .arg("--content")
                .arg(&content)
                .arg("--port")
                .arg(port.to_string());
            if skip_wasm {
                cmd.arg("--skip-wasm");
            }
            let status = cmd
                .status()
                .map_err(|e| format!("failed to run '{}': {e}", nv_bin.display()))?;
            if status.success() {
                Ok(())
            } else {
                Err(format!("`nv docs dev` exited with {status}"))
            }
        }
        DocsSiteAction::Bento { out, module } => {
            let bin = cargo_env::build_workspace_bin_in(&meta, DOCS_SITE_PKG, DOCS_SITE_PKG)?;
            let mut cmd = Command::new(&bin);
            cmd.arg("bento").arg("--out").arg(&out);
            if let Some(m) = module {
                cmd.arg("--module").arg(m);
            }
            let status = cmd
                .status()
                .map_err(|e| format!("failed to run '{}': {e}", bin.display()))?;
            if status.success() {
                Ok(())
            } else {
                Err(format!("`{DOCS_SITE_PKG} bento` exited with {status}"))
            }
        }
    }
}
