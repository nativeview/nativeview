//! Companion WASM guest (`nv build -t wasm-guest`) compiler, post-link optimizer,
//! optional brotli precompressor, SHA-256 digester, and metadata emitter.
//!
//! Compiles an NV app crate to `wasm32-unknown-unknown` with `--no-default-features`
//! (and optional `--features wasm-guest` when declared by the package, never enabling
//! `web` / `web-dom` / `wasm-bindgen`), applies the compression-tuned optimization
//! pipeline from `docs/research/wasm-size/{boundary,toolchain}.md`, and emits:
//! - `<out_dir>/<lib_name>.wasm`
//! - `<out_dir>/<lib_name>.wasm.br` (on `--release` when `brotli` is available on `PATH`)
//! - `<out_dir>/wasm-guest-meta.json` (SHA-256, uncompressed `size_bytes`, `guest_abi_version`,
//!   `table_schema_hash`, and relative artifact paths)

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use nativeview_cli::manifest::NvManifest;
use serde::{Deserialize, Serialize};

use super::target::{ResolvedBuildPlan, WASM_TARGET};
use crate::cargo_env::sdk::sha256_file_hex;
use crate::cargo_env::{build_artifact, AppContext, ArtifactKind, BuildArtifactSpec, NvSdkRoot};
use crate::web_shell::{atomic_replace_file, ensure_wasm32_target};

/// Current Companion guest WASM ABI contract version (`nv_guest` v1).
pub(crate) const WASM_GUEST_ABI_VERSION: u32 = 1;
/// Metadata JSON schema version emitted into `wasm-guest-meta.json`.
pub(crate) const WASM_GUEST_META_SCHEMA_VERSION: u32 = 1;
/// Companion guest metadata filename written into the output directory.
pub(crate) const WASM_GUEST_META_FILENAME: &str = "wasm-guest-meta.json";
/// Optional Cargo feature enabled on guest crates that declare `[features] wasm-guest`.
pub(crate) const WASM_GUEST_FEATURE: &str = "wasm-guest";
/// Brotli compression quality used for precompressed `.wasm.br` sidecars.
pub(crate) const BROTLI_QUALITY: &str = "11";

/// Compression-tuned `wasm-opt` pass list (`docs/research/wasm-size/toolchain.md` §5).
///
/// Avoids binaryen passes (`--inlining-optimizing`, `--local-cse`, `--reorder-functions`,
/// `--memory-packing`, `--coalesce-locals`) that regress brotli size on LLVM `-Oz` output,
/// while stripping debug/name, producers, and `target_features` custom sections cleanly after
/// `strip = "debuginfo"` preserved `target_features` through `wasm-ld`.
pub(crate) const WASM_OPT_PASSES: &[&str] = &[
    "--strip-debug",
    "--strip-producers",
    "--strip-target-features",
    "--duplicate-function-elimination",
    "--remove-unused-module-elements",
    "--vacuum",
    "--merge-blocks",
    "--dce",
    "--remove-unused-brs",
    "--optimize-instructions",
    "--precompute",
    "--reorder-locals",
    "--converge",
];

/// Cargo `[profile.release]` environment overrides applied on `--release` guest builds.
///
/// Uses `strip = "debuginfo"` (not `"symbols"`) so `wasm-ld` preserves the `target_features`
/// section needed by `wasm-opt` (`docs/research/wasm-size/boundary.md` §1.3).
pub(crate) const RELEASE_PROFILE_ENV: &[(&str, &str)] = &[
    ("CARGO_PROFILE_RELEASE_OPT_LEVEL", "z"),
    ("CARGO_PROFILE_RELEASE_LTO", "fat"),
    ("CARGO_PROFILE_RELEASE_CODEGEN_UNITS", "1"),
    ("CARGO_PROFILE_RELEASE_PANIC", "abort"),
    ("CARGO_PROFILE_RELEASE_STRIP", "debuginfo"),
];

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

struct TempFileGuard(Option<PathBuf>);

impl TempFileGuard {
    fn new(path: PathBuf) -> Self {
        Self(Some(path))
    }

    fn path(&self) -> &Path {
        self.0.as_deref().unwrap_or_else(|| Path::new(""))
    }

    fn disarm(mut self) -> PathBuf {
        self.0.take().unwrap_or_default()
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = fs::remove_file(path);
        }
    }
}

/// Companion manifest fragment written to `<out_dir>/wasm-guest-meta.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct WasmGuestMetadata {
    pub schema_version: u32,
    pub guest_abi_version: u32,
    pub table_schema_hash: String,
    pub app_id: String,
    pub name: String,
    pub package: String,
    pub version: String,
    pub wasm: String,
    pub sha256: String,
    pub size_bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wasm_br: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brotli_size_bytes: Option<u64>,
    pub profile: String,
    pub optimized: bool,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub required_modules: Vec<String>,
}

/// Options controlling post-link optimization and precompression for a compiled guest `.wasm`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WasmGuestPostProcessOptions {
    pub release: bool,
    pub wasm_opt_bin: String,
    pub brotli_bin: String,
}

impl WasmGuestPostProcessOptions {
    pub(crate) fn from_env(release: bool) -> Self {
        Self {
            release,
            wasm_opt_bin: resolve_tool_env("WASM_OPT", "wasm-opt"),
            brotli_bin: resolve_tool_env("BROTLI", "brotli"),
        }
    }
}

/// Concrete artifacts emitted by [`build_wasm_guest`] / [`post_process_wasm_guest`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BuiltWasmGuest {
    pub wasm_path: PathBuf,
    pub brotli_path: Option<PathBuf>,
    pub meta_path: PathBuf,
    pub metadata: WasmGuestMetadata,
    pub notes: Vec<String>,
}

fn resolve_tool_env(var: &str, default_bin: &str) -> String {
    env::var(var)
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| default_bin.to_owned())
}

fn next_temp_path(out_dir: &Path, stem: &str) -> PathBuf {
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    out_dir.join(format!(".{stem}.tmp-{}-{seq}", std::process::id()))
}

/// Builds the Cargo [`BuildArtifactSpec`] for a Companion WASM guest (`wasm32-unknown-unknown`).
///
/// Always passes `--no-default-features` so browser (`web`/`web-dom`/`wasm-bindgen`) or native
/// defaults never leak into the guest binary. Enables `--features wasm-guest` only when the
/// package explicitly declares it under `[features]`.
pub(crate) fn app_wasm_guest_spec(app: &AppContext, release: bool) -> BuildArtifactSpec {
    let features = if app.has_wasm_guest_feature {
        vec![WASM_GUEST_FEATURE.to_owned()]
    } else {
        Vec::new()
    };
    let mut env = BTreeMap::new();
    if release {
        for &(k, v) in RELEASE_PROFILE_ENV {
            env.insert(k.to_owned(), v.to_owned());
        }
    }
    BuildArtifactSpec {
        manifest_path: Some(app.manifest_path.clone()),
        working_dir: app.manifest_dir.clone(),
        package: app.package_name.clone(),
        package_id: app.package_id.clone(),
        artifact_name: app.lib_name.clone(),
        kind: ArtifactKind::Cdylib,
        crate_type_override: None,
        target_triple: Some(WASM_TARGET.to_owned()),
        no_default_features: true,
        features,
        release,
        locked: app.has_lockfile,
        target_dir: Some(app.target_directory.clone()),
        env,
        expected_suffix: ".wasm".to_owned(),
    }
}

/// Formats the deterministic `--dry-run` build plan for `--target wasm-guest`.
pub(crate) fn format_wasm_guest_plan(
    out: &mut String,
    app: &AppContext,
    manifest: &NvManifest,
    plan: &ResolvedBuildPlan,
) {
    let spec = app_wasm_guest_spec(app, plan.release);
    let wasm_cmd = spec.cargo_args().join(" ");
    let wasm_name = format!("{}.wasm", app.lib_name);
    let wasm_path = plan.out_dir.join(&wasm_name);
    let br_path = plan.out_dir.join(format!("{wasm_name}.br"));
    let meta_path = plan.out_dir.join(WASM_GUEST_META_FILENAME);
    let info = app.manifest_app_info();
    let app_id = manifest.resolved_id(&info);
    let table_hash = format!("0x{:016x}", nativeview_tables::tables::core_tables_schema_hash());

    out.push_str(&format!("[1/4] WASM guest cdylib ({WASM_TARGET})\n"));
    if plan.release {
        out.push_str(
            "  env  CARGO_PROFILE_RELEASE_{OPT_LEVEL=z,LTO=fat,CODEGEN_UNITS=1,PANIC=abort,STRIP=debuginfo}\n",
        );
    }
    out.push_str(&format!("  cmd  cargo {wasm_cmd}\n\n"));

    if plan.release {
        out.push_str(&format!(
            "[2/4] Post-link WASM optimization (optional; graceful fallback if wasm-opt absent)\n  cmd  wasm-opt {} <wasm> -o {}\n\n",
            WASM_OPT_PASSES.join(" "),
            wasm_path.display(),
        ));
        out.push_str(&format!(
            "[3/4] Brotli q{BROTLI_QUALITY} precompression (optional; graceful fallback if brotli absent)\n  cmd  brotli -q {BROTLI_QUALITY} -f -k -o {} {}\n\n",
            br_path.display(),
            wasm_path.display(),
        ));
    } else {
        out.push_str(
            "[2/4] Post-link WASM optimization\n  skip (debug build; pass --release to run wasm-opt)\n\n",
        );
        out.push_str(
            "[3/4] Brotli precompression\n  skip (debug build; pass --release to emit .wasm.br)\n\n",
        );
    }

    out.push_str(&format!(
        "[4/4] SHA-256 digest & Companion metadata\n  wasm     {}\n  meta     {}\n  app_id   {app_id}\n  abi      guest_abi_version={WASM_GUEST_ABI_VERSION}, table_schema_hash={table_hash}\n",
        wasm_path.display(),
        meta_path.display(),
    ));
}

enum OptionalToolOutcome {
    Succeeded,
    NotFound(String),
}

fn run_optional_wasm_opt(
    wasm_opt_bin: &str,
    input: &Path,
    output: &Path,
) -> Result<OptionalToolOutcome, String> {
    match Command::new(wasm_opt_bin)
        .args(WASM_OPT_PASSES)
        .arg(input)
        .arg("-o")
        .arg(output)
        .output()
    {
        Ok(out) if out.status.success() => {
            if !output.is_file() {
                return Err(format!(
                    "'{wasm_opt_bin}' succeeded but did not emit '{}'",
                    output.display()
                ));
            }
            Ok(OptionalToolOutcome::Succeeded)
        }
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            let detail = stderr.trim();
            Err(if detail.is_empty() {
                format!("'{wasm_opt_bin}' failed with {}", out.status)
            } else {
                format!("'{wasm_opt_bin}' failed with {}: {detail}", out.status)
            })
        }
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(OptionalToolOutcome::NotFound(format!(
            "'{wasm_opt_bin}' not found on PATH; skipping WASM post-link optimization (install binaryen for smaller guest bundles)"
        ))),
        Err(err) => Err(format!("failed to invoke '{wasm_opt_bin}': {err}")),
    }
}

fn run_optional_brotli(
    brotli_bin: &str,
    input: &Path,
    output: &Path,
) -> Result<OptionalToolOutcome, String> {
    match Command::new(brotli_bin)
        .args(["-q", BROTLI_QUALITY, "-f", "-k", "-o"])
        .arg(output)
        .arg(input)
        .output()
    {
        Ok(out) if out.status.success() => {
            if !output.is_file() {
                return Err(format!(
                    "'{brotli_bin}' succeeded but did not emit '{}'",
                    output.display()
                ));
            }
            Ok(OptionalToolOutcome::Succeeded)
        }
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            let detail = stderr.trim();
            Err(if detail.is_empty() {
                format!("'{brotli_bin}' failed with {}", out.status)
            } else {
                format!("'{brotli_bin}' failed with {}: {detail}", out.status)
            })
        }
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(OptionalToolOutcome::NotFound(format!(
            "'{brotli_bin}' not found on PATH; skipping .wasm.br precompression (install brotli to emit q{BROTLI_QUALITY} sidecars)"
        ))),
        Err(err) => Err(format!("failed to invoke '{brotli_bin}': {err}")),
    }
}

/// Optimizes (on `--release`), precompresses (when `brotli` is available on `--release`),
/// computes SHA-256 + uncompressed `size_bytes`, and emits `<out_dir>/wasm-guest-meta.json`.
pub(crate) fn post_process_wasm_guest(
    wasm_src: &Path,
    app: &AppContext,
    manifest: &NvManifest,
    out_dir: &Path,
    opts: &WasmGuestPostProcessOptions,
) -> Result<BuiltWasmGuest, String> {
    if !wasm_src.is_file() {
        return Err(format!("compiled guest WASM artifact not found: '{}'", wasm_src.display()));
    }
    fs::create_dir_all(out_dir)
        .map_err(|e| format!("failed to create '{}': {e}", out_dir.display()))?;

    let wasm_filename = format!("{}.wasm", app.lib_name);
    let br_filename = format!("{wasm_filename}.br");
    let wasm_out = out_dir.join(&wasm_filename);
    let br_out = out_dir.join(&br_filename);
    let meta_out = out_dir.join(WASM_GUEST_META_FILENAME);

    let stage_guard = TempFileGuard::new(next_temp_path(out_dir, &wasm_filename));
    fs::copy(wasm_src, stage_guard.path()).map_err(|e| {
        format!("failed to stage '{}' -> '{}': {e}", wasm_src.display(), stage_guard.path().display())
    })?;

    let mut notes = Vec::new();
    let mut optimized = false;
    if opts.release {
        let opt_guard = TempFileGuard::new(next_temp_path(out_dir, &format!("{wasm_filename}.opt")));
        match run_optional_wasm_opt(&opts.wasm_opt_bin, stage_guard.path(), opt_guard.path())? {
            OptionalToolOutcome::Succeeded => {
                let opt_path = opt_guard.disarm();
                atomic_replace_file(&opt_path, stage_guard.path())?;
                optimized = true;
            }
            OptionalToolOutcome::NotFound(note) => {
                println!("==> Info: {note}");
                notes.push(note);
            }
        }
    }

    let staged_wasm = stage_guard.disarm();
    atomic_replace_file(&staged_wasm, &wasm_out)?;

    let size_bytes = fs::metadata(&wasm_out)
        .map_err(|e| format!("failed to stat '{}': {e}", wasm_out.display()))?
        .len();
    let sha256 = sha256_file_hex(&wasm_out)?;

    let mut brotli_path = None;
    let mut brotli_size_bytes = None;
    if opts.release {
        let br_guard = TempFileGuard::new(next_temp_path(out_dir, &br_filename));
        match run_optional_brotli(&opts.brotli_bin, &wasm_out, br_guard.path())? {
            OptionalToolOutcome::Succeeded => {
                let staged_br = br_guard.disarm();
                atomic_replace_file(&staged_br, &br_out)?;
                let br_len = fs::metadata(&br_out)
                    .map_err(|e| format!("failed to stat '{}': {e}", br_out.display()))?
                    .len();
                brotli_size_bytes = Some(br_len);
                brotli_path = Some(br_out);
            }
            OptionalToolOutcome::NotFound(note) => {
                if br_out.exists() {
                    let _ = fs::remove_file(&br_out);
                }
                println!("==> Info: {note}");
                notes.push(note);
            }
        }
    } else if br_out.exists() {
        let _ = fs::remove_file(&br_out);
    }

    let info = app.manifest_app_info();
    let metadata = WasmGuestMetadata {
        schema_version: WASM_GUEST_META_SCHEMA_VERSION,
        guest_abi_version: WASM_GUEST_ABI_VERSION,
        table_schema_hash: format!("0x{:016x}", nativeview_tables::tables::core_tables_schema_hash()),
        app_id: manifest.resolved_id(&info),
        name: manifest.resolved_name(&info),
        package: app.package_name.clone(),
        version: app.package_version.clone(),
        wasm: wasm_filename,
        sha256,
        size_bytes,
        wasm_br: brotli_path.as_ref().map(|_| br_filename),
        brotli_size_bytes,
        profile: if opts.release { "release" } else { "debug" }.to_owned(),
        optimized,
        required_modules: app.host_modules.clone(),
    };

    let mut json = serde_json::to_string_pretty(&metadata)
        .map_err(|e| format!("failed to serialize {WASM_GUEST_META_FILENAME}: {e}"))?;
    json.push('\n');
    let meta_guard = TempFileGuard::new(next_temp_path(out_dir, WASM_GUEST_META_FILENAME));
    fs::write(meta_guard.path(), json)
        .map_err(|e| format!("failed to write '{}': {e}", meta_guard.path().display()))?;
    let staged_meta = meta_guard.disarm();
    atomic_replace_file(&staged_meta, &meta_out)?;

    Ok(BuiltWasmGuest { wasm_path: wasm_out, brotli_path, meta_path: meta_out, metadata, notes })
}

/// Compiles `app` for `wasm32-unknown-unknown` as a raw Companion guest `.wasm` and runs the
/// post-link optimization, optional brotli precompression, SHA-256, and metadata pipeline.
pub(crate) fn build_wasm_guest(
    app: &AppContext,
    sdk_root: Option<&NvSdkRoot>,
    manifest: &NvManifest,
    out_dir: &Path,
    release: bool,
) -> Result<BuiltWasmGuest, String> {
    if let Some(sdk) = sdk_root {
        crate::codegen::ensure_sdk_abi_headers(sdk)?;
    }
    ensure_wasm32_target(&app.manifest_dir)?;

    let spec = app_wasm_guest_spec(app, release);
    let feature_desc = if spec.features.is_empty() {
        "--no-default-features".to_owned()
    } else {
        format!("--no-default-features --features {}", spec.features.join(","))
    };
    println!(
        "==> Building '{}' for {WASM_TARGET} ({feature_desc})...",
        app.package_name
    );
    let wasm_src = build_artifact(&spec)?;

    let opts = WasmGuestPostProcessOptions::from_env(release);
    post_process_wasm_guest(&wasm_src, app, manifest, out_dir, &opts)
}

#[cfg(test)]
mod tests;
