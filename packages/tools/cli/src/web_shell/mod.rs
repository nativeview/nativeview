//! Portable cross-platform Rust builder for `hosts/web-shell` WASM dev bundles.
//!
//! Replaces Unix-only `./hosts/web-shell/build.sh --dev` spawning inside `nv dev` with direct
//! `cargo rustc --target wasm32-unknown-unknown --message-format=json-render-diagnostics` +
//! in-process glue generation (`nativeview_web_pack::bindgen`), lock-free content-hashed staging
//! and atomic `manifest.json` publishing so Windows, macOS, and Linux behave identically without
//! `bash`, `awk`, `find`, `xargs`, `shasum`, or a `wasm-bindgen` executable, and HTTP readers are
//! never blocked across `cargo rustc` / glue generation.

use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;

use nativeview_cargo::artifact::{parse_cdylib_artifact, ArtifactOwner};
pub(crate) use nativeview_web_pack::publish::{
    hash_staged_bundle_dir, ShellBundleEntries, StageDirGuard, StagedWebBundle as StagedWebShellBundle,
};

use crate::cargo_env;

const WASM_TARGET: &str = "wasm32-unknown-unknown";

/// Proof that the one-time web preparation (ABI codegen, `wasm32-unknown-unknown` target) ran.
#[derive(Debug, Clone)]
pub(crate) struct WebShellToolchain;

/// Ensures `target` is installed for `dir`'s active rustup toolchain (sets `.current_dir(dir)`
/// so `rust-toolchain.toml` is honored), routing `rustup target add` output through `log_sink`.
pub(crate) fn ensure_rustup_target_logged(
    dir: &Path,
    target: &str,
    log_sink: Option<&cargo_env::LogLineSink>,
) -> Result<(), String> {
    let Ok(out) = ProcessCommand::new("rustup")
        .current_dir(dir)
        .args(["target", "list", "--installed"])
        .output()
    else {
        // Systems without rustup (e.g. Nix/distro toolchains) may already provide the target.
        return Ok(());
    };
    if !out.status.success() {
        return Ok(());
    }
    let installed = String::from_utf8_lossy(&out.stdout)
        .lines()
        .any(|line| line.trim() == target);
    if installed {
        return Ok(());
    }
    let mut cmd = ProcessCommand::new("rustup");
    cmd.current_dir(dir).args(["target", "add", target]);
    cargo_env::run_command_output_logged(&mut cmd, &format!("rustup target add {target}"), log_sink)
        .map_err(|err| {
            format!(
                "Rust target '{target}' is missing and {err}; run `rustup target add {target}`"
            )
        })
}

/// Ensures `target` is installed for `dir`'s active rustup toolchain (sets `.current_dir(dir)`
/// so `rust-toolchain.toml` is honored).
pub(crate) fn ensure_rustup_target(dir: &Path, target: &str) -> Result<(), String> {
    ensure_rustup_target_logged(dir, target, None)
}

/// Ensures the `wasm32-unknown-unknown` rustc target is installed for `repo_root`'s active
/// toolchain, routing any `rustup` output through `log_sink`.
pub(crate) fn ensure_wasm32_target_logged(
    repo_root: &Path,
    log_sink: Option<&cargo_env::LogLineSink>,
) -> Result<(), String> {
    ensure_rustup_target_logged(repo_root, WASM_TARGET, log_sink)
}

/// Ensures the `wasm32-unknown-unknown` rustc target is installed for `repo_root`'s active
/// toolchain (sets `.current_dir(repo_root)` so `rust-toolchain.toml` is honored).
pub(crate) fn ensure_wasm32_target(repo_root: &Path) -> Result<(), String> {
    ensure_wasm32_target_logged(repo_root, None)
}

/// Performs one-time generated-policy codegen + `wasm32-unknown-unknown` target validation,
/// routing subprocess output through `log_sink`.
pub(crate) fn prepare_web_shell_toolchain_logged(
    repo_root: &Path,
    log_sink: Option<&cargo_env::LogLineSink>,
) -> Result<WebShellToolchain, String> {
    if repo_root.join("packages/tools/xtask/Cargo.toml").is_file() {
        crate::codegen::ensure_sdk_abi_headers_logged(
            &crate::cargo_env::NvSdkRoot(repo_root.to_path_buf()),
            log_sink,
        )?;
    }
    ensure_wasm32_target_logged(repo_root, log_sink)?;
    Ok(WebShellToolchain)
}

/// Performs one-time generated-policy codegen + `wasm32-unknown-unknown` target validation so
/// Tier-2 rebuilds do not repeatedly spawn `rustup`.
#[cfg(test)]
pub(crate) fn prepare_web_shell_toolchain(repo_root: &Path) -> Result<WebShellToolchain, String> {
    prepare_web_shell_toolchain_logged(repo_root, None)
}

/// Lock-free stage phase: compiles `nativeview-web-shell` (`dev` bundle) to `wasm32-unknown-unknown`,
/// generates the glue into a unique sibling staging directory under `out_dir.parent()`, and
/// hashes the staged bundle. Never touches live files under `out_dir`.
pub(crate) fn stage_web_shell_dev_bundle_logged(
    repo_root: &Path,
    target_dir: &Path,
    out_dir: &Path,
    _prepared: &WebShellToolchain,
    extra_features: &[String],
    log_sink: Option<&cargo_env::LogLineSink>,
) -> Result<StagedWebShellBundle, String> {
    let web_shell_dir = repo_root.join("hosts").join("web-shell");
    if !web_shell_dir.join("Cargo.toml").is_file() {
        return Err(format!(
            "hosts/web-shell/Cargo.toml not found under '{}'",
            repo_root.display()
        ));
    }

    let mut cmd = ProcessCommand::new("cargo");
    cmd.current_dir(repo_root)
        .env("CARGO_TARGET_DIR", target_dir);
    cargo_env::apply_default_public_cache_env(&mut cmd, repo_root);
    cmd.arg("rustc");
    if repo_root.join("Cargo.lock").is_file() {
        cmd.arg("--locked");
    }
    cmd.args([
        "-p",
        "nativeview-web-shell",
        "--lib",
        "--crate-type",
        "cdylib",
        "--target",
        WASM_TARGET,
    ]);
    if !extra_features.is_empty() {
        cmd.args(["--features", &extra_features.join(",")]);
    }
    cargo_env::give_own_output_dir(&mut cmd, repo_root, Some(target_dir), &[]);

    let stdout = cargo_env::run_cargo_json_command_logged(
        &mut cmd,
        "cargo rustc -p nativeview-web-shell",
        log_sink,
    )?;
    let wasm_input =
        parse_cdylib_artifact(&stdout, ArtifactOwner::Name("nativeview_web_shell"), ".wasm")?;
    if !wasm_input.is_file() {
        return Err(format!(
            "expected compiled WASM artifact at '{}'",
            wasm_input.display()
        ));
    }

    let stage_guard = StageDirGuard::create_in(out_dir, "dev.staging")?;

    nativeview_web_pack::bindgen::bindgen_web(&wasm_input, stage_guard.path(), &Default::default())?;

    StagedWebShellBundle::from_guard(stage_guard)
}

#[cfg(test)]
pub(crate) fn stage_web_shell_dev_bundle(
    repo_root: &Path,
    target_dir: &Path,
    out_dir: &Path,
    toolchain: &WebShellToolchain,
    extra_features: &[String],
) -> Result<StagedWebShellBundle, String> {
    stage_web_shell_dev_bundle_logged(repo_root, target_dir, out_dir, toolchain, extra_features, None)
}

pub(crate) use nativeview_web_pack::atomic_replace_file;

/// Non-destructive atomic publish phase shared with `hosts/web-shell/build.sh` via
/// `nativeview_web_pack::publish::publish_staged_bundle`.
pub(crate) fn publish_staged_bundle(
    staged: StagedWebShellBundle,
    out_dir: &Path,
) -> Result<PathBuf, String> {
    nativeview_web_pack::publish::publish_staged_bundle(
        staged,
        out_dir,
        ShellBundleEntries {
            js_rel: "nativeview_web_shell.js",
            wasm_rel: "nativeview_web_shell_bg.wasm",
            assets_rel: None,
        },
    )
}

#[cfg(test)]
mod tests;
