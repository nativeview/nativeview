//! Portable cross-platform Rust builder for `hosts/web-shell` WASM dev bundles.
//!
//! Replaces Unix-only `./hosts/web-shell/build.sh --dev` spawning inside `nv dev` with direct
//! `cargo rustc --target wasm32-unknown-unknown --message-format=json-render-diagnostics` +
//! `wasm-bindgen` + lock-free content-hashed staging + atomic `manifest.json` publishing so
//! Windows, macOS, and Linux behave identically without `bash`, `awk`, `find`, `xargs`, or
//! `shasum`, and HTTP readers are never blocked across `cargo rustc` / `wasm-bindgen`.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;
use std::sync::atomic::{AtomicU64, Ordering};

use nativeview_abi::xxh64;
use nativeview_cargo::artifact::{parse_cdylib_artifact, ArtifactOwner};

use crate::cargo_env;

const WASM_TARGET: &str = "wasm32-unknown-unknown";
const HASH_SEED: u64 = 0x4E56_4557_4542_3031;
static STAGE_SEQ: AtomicU64 = AtomicU64::new(1);

/// Verified `wasm-bindgen` + `wasm32-unknown-unknown` toolchain state prepared once at startup.
#[derive(Debug, Clone)]
pub(crate) struct WebShellToolchain {
    pub(crate) wasm_bindgen: String,
}

/// Content-hashed staging directory ready for atomic publication into `<out_dir>/<hash>/`.
///
/// Dropping an unpublished bundle automatically removes its temporary staging directory so build
/// or publish failures never leave orphaned staging directories or touch the live bundle.
#[derive(Debug)]
pub(crate) struct StagedWebShellBundle {
    stage_dir: Option<PathBuf>,
    hash: String,
}

impl StagedWebShellBundle {
    /// Deterministic 16-hex content hash of the staged bundle.
    pub(crate) fn hash(&self) -> &str {
        &self.hash
    }

    #[cfg(test)]
    pub(crate) fn from_existing_stage_dir(stage_dir: PathBuf) -> Result<Self, String> {
        let guard = StageDirGuard(Some(stage_dir));
        let hash = hash_staged_bundle_dir(guard.path())?;
        Ok(Self {
            stage_dir: guard.disarm(),
            hash,
        })
    }
}

impl Drop for StagedWebShellBundle {
    fn drop(&mut self) {
        if let Some(dir) = self.stage_dir.take() {
            let _ = fs::remove_dir_all(dir);
        }
    }
}

struct StageDirGuard(Option<PathBuf>);

impl StageDirGuard {
    fn path(&self) -> &Path {
        self.0.as_deref().unwrap_or_else(|| Path::new(""))
    }

    fn disarm(mut self) -> Option<PathBuf> {
        self.0.take()
    }
}

impl Drop for StageDirGuard {
    fn drop(&mut self) {
        if let Some(dir) = self.0.take() {
            let _ = fs::remove_dir_all(dir);
        }
    }
}

/// Extracts the locked version of `crate_name` from a `Cargo.lock` document.
pub(crate) fn parse_cargo_lock_version(lock_content: &str, crate_name: &str) -> Option<String> {
    let needle = format!("name = \"{crate_name}\"");
    let mut lines = lock_content.lines();
    while let Some(line) = lines.next() {
        if line.trim() == needle {
            for next_line in lines.by_ref() {
                let trimmed = next_line.trim();
                if trimmed.is_empty() || trimmed.starts_with("[[") {
                    break;
                }
                if let Some(rest) = trimmed.strip_prefix("version = \"")
                    && let Some(ver) = rest.strip_suffix('"')
                {
                    return Some(ver.to_owned());
                }
            }
        }
    }
    None
}

/// Parses the semver token from `wasm-bindgen --version` output (e.g. `"wasm-bindgen 0.2.130"`).
pub(crate) fn parse_wasm_bindgen_version(stdout: &str) -> Option<String> {
    stdout.split_whitespace().nth(1).map(str::to_owned)
}

/// Resolves the `wasm-bindgen` executable name (honoring `WASM_BINDGEN` env var) and checks it
/// against `app_workspace_root/Cargo.lock` (falling back to `sdk_root/Cargo.lock`).
pub(crate) fn verify_wasm_bindgen_for(app_workspace_root: &Path, sdk_root: &Path) -> Result<String, String> {
    let bin = env::var("WASM_BINDGEN")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "wasm-bindgen".to_owned());
    let lock_path = {
        let app_lock = app_workspace_root.join("Cargo.lock");
        if app_lock.is_file() { app_lock } else { sdk_root.join("Cargo.lock") }
    };
    let locked_ver = fs::read_to_string(&lock_path)
        .ok()
        .and_then(|s| parse_cargo_lock_version(&s, "wasm-bindgen"));
    let run_dir = if app_workspace_root.is_dir() { app_workspace_root } else { sdk_root };

    let out = ProcessCommand::new(&bin)
        .current_dir(run_dir)
        .arg("--version")
        .output()
        .map_err(|e| match locked_ver.as_deref() {
            Some(ver) => format!(
                "'{bin}' not found ({e}). Install with: cargo install --locked wasm-bindgen-cli --version {ver}"
            ),
            None => {
                format!("'{bin}' not found ({e}). Install with: cargo install wasm-bindgen-cli")
            }
        })?;
    if !out.status.success() {
        return Err(format!("'{bin} --version' failed with {}", out.status));
    }

    let stdout = String::from_utf8_lossy(&out.stdout);
    let cli_ver = parse_wasm_bindgen_version(&stdout).ok_or_else(|| {
        format!(
            "could not parse version from '{bin} --version' output: '{}'",
            stdout.trim()
        )
    })?;
    if let Some(locked) = locked_ver
        && cli_ver != locked
    {
        return Err(format!(
            "wasm-bindgen CLI version ({cli_ver}) != Cargo.lock wasm-bindgen ({locked}). Fix with: cargo install -f --locked wasm-bindgen-cli --version {locked}"
        ));
    }
    Ok(bin)
}

/// Resolves the `wasm-bindgen` executable name and checks it against `repo_root/Cargo.lock`.
pub(crate) fn verify_wasm_bindgen(repo_root: &Path) -> Result<String, String> {
    verify_wasm_bindgen_for(repo_root, repo_root)
}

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

/// Runs `wasm-bindgen --target web --no-typescript --out-dir <out_dir> <wasm_input>`, routing
/// stdout/stderr through `log_sink` when provided.
pub(crate) fn run_wasm_bindgen_logged(
    wasm_bindgen_bin: &str,
    wasm_input: &Path,
    out_dir: &Path,
    log_sink: Option<&cargo_env::LogLineSink>,
) -> Result<(), String> {
    run_wasm_bindgen_with_opts_logged(wasm_bindgen_bin, wasm_input, out_dir, false, log_sink)
}

/// Like [`run_wasm_bindgen_logged`], optionally passing `--remove-producers-section` for release builds.
pub(crate) fn run_wasm_bindgen_with_opts_logged(
    wasm_bindgen_bin: &str,
    wasm_input: &Path,
    out_dir: &Path,
    remove_producers: bool,
    log_sink: Option<&cargo_env::LogLineSink>,
) -> Result<(), String> {
    let mut cmd = ProcessCommand::new(wasm_bindgen_bin);
    cmd.args(["--target", "web", "--no-typescript"]);
    if remove_producers {
        cmd.arg("--remove-producers-section");
    }
    cmd.arg("--out-dir").arg(out_dir).arg(wasm_input);
    cargo_env::run_command_output_logged(&mut cmd, wasm_bindgen_bin, log_sink)
}

/// Performs one-time generated-policy codegen + toolchain validation (`wasm-bindgen` +
/// `wasm32-unknown-unknown` target), routing subprocess output through `log_sink`.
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
    let wasm_bindgen = verify_wasm_bindgen(repo_root)?;
    ensure_wasm32_target_logged(repo_root, log_sink)?;
    Ok(WebShellToolchain { wasm_bindgen })
}

/// Performs one-time generated-policy codegen + toolchain validation (`wasm-bindgen` +
/// `wasm32-unknown-unknown` target) so Tier-2 rebuilds do not repeatedly spawn `rustup` or
/// `wasm-bindgen --version`.
#[cfg(test)]
pub(crate) fn prepare_web_shell_toolchain(repo_root: &Path) -> Result<WebShellToolchain, String> {
    prepare_web_shell_toolchain_logged(repo_root, None)
}

/// Computes a deterministic 16-hex content hash over every non-precompressed file under `stage_dir`.
pub(crate) fn hash_staged_bundle_dir(stage_dir: &Path) -> Result<String, String> {
    let mut rel_files = Vec::new();
    collect_files_sorted(stage_dir, stage_dir, &mut rel_files)?;
    rel_files.sort();

    let mut summary = Vec::with_capacity(rel_files.len() * 48);
    for (rel, full_path) in rel_files {
        let bytes = fs::read(&full_path)
            .map_err(|e| format!("failed to read staged file '{}': {e}", full_path.display()))?;
        let file_hash = xxh64(&bytes, HASH_SEED);
        summary.extend_from_slice(&(rel.len() as u64).to_le_bytes());
        summary.extend_from_slice(rel.as_bytes());
        summary.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
        summary.extend_from_slice(&file_hash.to_le_bytes());
    }
    let digest = xxh64(&summary, HASH_SEED);
    Ok(format!("{digest:016x}"))
}

fn collect_files_sorted(
    root: &Path,
    dir: &Path,
    out: &mut Vec<(String, PathBuf)>,
) -> Result<(), String> {
    let entries =
        fs::read_dir(dir).map_err(|e| format!("failed to read '{}': {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("failed to iterate '{}': {e}", dir.display()))?;
        let path = entry.path();
        if path.is_dir() {
            collect_files_sorted(root, &path, out)?;
        } else if path.is_file() {
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            if ext.eq_ignore_ascii_case("br") || ext.eq_ignore_ascii_case("gz") {
                continue;
            }
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            out.push((rel, path));
        }
    }
    Ok(())
}

/// Lock-free stage phase: compiles `nativeview-web-shell` (`dev` bundle) to `wasm32-unknown-unknown`,
/// runs `wasm-bindgen` into a unique sibling staging directory under `out_dir.parent()`, and
/// hashes the staged bundle. Never touches live files under `out_dir`.
pub(crate) fn stage_web_shell_dev_bundle_logged(
    repo_root: &Path,
    target_dir: &Path,
    out_dir: &Path,
    toolchain: &WebShellToolchain,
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

    let stage_parent = out_dir.parent().unwrap_or(out_dir);
    fs::create_dir_all(stage_parent)
        .map_err(|e| format!("failed to create '{}': {e}", stage_parent.display()))?;
    let seq = STAGE_SEQ.fetch_add(1, Ordering::Relaxed);
    let stage_dir = stage_parent.join(format!(".dev.staging-{}-{seq}", std::process::id()));
    if stage_dir.exists() {
        fs::remove_dir_all(&stage_dir)
            .map_err(|e| format!("failed to clean '{}': {e}", stage_dir.display()))?;
    }
    fs::create_dir_all(&stage_dir)
        .map_err(|e| format!("failed to create '{}': {e}", stage_dir.display()))?;
    let stage_guard = StageDirGuard(Some(stage_dir));

    run_wasm_bindgen_logged(&toolchain.wasm_bindgen, &wasm_input, stage_guard.path(), log_sink)?;

    let hash = hash_staged_bundle_dir(stage_guard.path())?;
    Ok(StagedWebShellBundle {
        stage_dir: stage_guard.disarm(),
        hash,
    })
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

pub(crate) fn atomic_replace_file(src: &Path, dst: &Path) -> Result<(), String> {
    if let Err(first_err) = fs::rename(src, dst) {
        #[cfg(windows)]
        if dst.exists() {
            let _ = fs::remove_file(dst);
            if fs::rename(src, dst).is_ok() {
                return Ok(());
            }
        }
        let _ = fs::remove_file(src);
        return Err(format!(
            "failed to replace '{}' with '{}': {first_err}",
            dst.display(),
            src.display()
        ));
    }
    Ok(())
}

/// Non-destructive atomic publish phase (intended to run under the short HTTP `web_lock.write()`):
/// 1. Moves `<stage_dir>` into `<out_dir>/<hash>` alongside any existing live bundle.
/// 2. Atomically swaps `<out_dir>/manifest.json` via temp file + rename.
/// 3. Prunes stale hash directories AFTER `manifest.json` is live.
pub(crate) fn publish_staged_bundle(
    mut staged: StagedWebShellBundle,
    out_dir: &Path,
) -> Result<PathBuf, String> {
    let stage_dir = staged
        .stage_dir
        .take()
        .ok_or_else(|| "staged web-shell bundle already consumed".to_owned())?;
    let stage_guard = StageDirGuard(Some(stage_dir));

    fs::create_dir_all(out_dir)
        .map_err(|e| format!("failed to create '{}': {e}", out_dir.display()))?;
    let dest = out_dir.join(&staged.hash);
    if !dest.exists() {
        let src = stage_guard.path();
        fs::rename(src, &dest).map_err(|e| {
            format!(
                "failed to publish staged bundle '{}' -> '{}': {e}",
                src.display(),
                dest.display()
            )
        })?;
        // Rename succeeded; disarm so Drop does not touch anything.
        let _ = stage_guard.disarm();
    } else {
        // Identical content hash already exists live; drop `stage_guard` to clean up staging dir.
        drop(stage_guard);
    }

    let manifest = format!(
        "{{\"js\":\"{}/nativeview_web_shell.js\",\"wasm\":\"{}/nativeview_web_shell_bg.wasm\"}}\n",
        staged.hash, staged.hash
    );
    let seq = STAGE_SEQ.fetch_add(1, Ordering::Relaxed);
    let manifest_tmp = out_dir.join(format!(".manifest.json.tmp-{}-{seq}", std::process::id()));
    fs::write(&manifest_tmp, manifest)
        .map_err(|e| format!("failed to write '{}': {e}", manifest_tmp.display()))?;
    let manifest_path = out_dir.join("manifest.json");
    atomic_replace_file(&manifest_tmp, &manifest_path)?;

    // Prune stale hash directories strictly AFTER `manifest.json` is live.
    if let Ok(entries) = fs::read_dir(out_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let name = entry.file_name();
            let Some(name_str) = name.to_str() else {
                continue;
            };
            if name_str == staged.hash || name_str.starts_with('.') {
                continue;
            }
            let _ = fs::remove_dir_all(path);
        }
    }

    Ok(dest)
}

#[cfg(test)]
mod tests;
