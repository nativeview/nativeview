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

mod size;

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use nativeview_abi::NV_GUEST_ABI_VERSION;
use nativeview_cli::manifest::NvManifest;
use serde::{Deserialize, Serialize};

use super::options::{append_wasm_rustflag, WASM_TARGET_RUSTFLAGS_ENV};
use super::target::{ResolvedBuildPlan, WASM_TARGET};
use crate::cargo_env::sdk::sha256_file_hex;
use crate::cargo_env::{build_artifact, AppContext, ArtifactKind, BuildArtifactSpec, BuildProfile};
use crate::web_shell::{atomic_replace_file, ensure_wasm32_target};

/// Metadata JSON schema version emitted into `wasm-guest-meta.json`.
pub(crate) const WASM_GUEST_META_SCHEMA_VERSION: u32 = 1;
/// Companion guest metadata filename written into the output directory.
pub(crate) const WASM_GUEST_META_FILENAME: &str = "wasm-guest-meta.json";
/// Optional Cargo feature enabled on guest crates that declare `[features] wasm-guest`.
pub(crate) const WASM_GUEST_FEATURE: &str = "wasm-guest";
/// Brotli compression quality used for precompressed `.wasm.br` sidecars.
pub(crate) const BROTLI_QUALITY: &str = "11";
/// Initial linear memory linker flag (16 MiB = 256 pages) for `wasm-guest` artifacts.
///
/// Prevents repeated `memory.grow` `_platform_memmove` stalls in JavaScriptCore during render
/// while staying well under the 64 MiB sandbox cap and adding zero bytes to the `.wasm` binary
/// (linear memory is zero-initialized).
pub(crate) const WASM_GUEST_INITIAL_MEMORY_FLAG: &str = "-C link-arg=--initial-memory=16777216";

/// Compression-tuned `wasm-opt` pass list (`docs/research/wasm-size/toolchain.md` §5),
/// single-sourced in `nativeview_web_pack::wasm_opt`.
pub(crate) use nativeview_web_pack::wasm_opt::WASM_OPT_PASSES;

/// Passes a guest gets on top of [`WASM_OPT_PASSES`]. What the Companion limits is the plain size
/// of a guest ([`MAX_GUEST_WASM_BYTES`](nativeview_abi::MAX_GUEST_WASM_BYTES)), while a browser only cares for the compressed one.
///
/// Measured on the guest of the docs site (17.86 MB before): -633 KB plain, -0.3 % compressed, and
/// as many instructions per page as before in the interpreter of JavaScriptCore. Two passes that
/// save more are left out because they cost speed there: `--merge-similar-functions` (-767 KB, 18 %
/// more instructions) and `-Oz` (-1.4 MB, 6 % more, and 4 % more to download).
pub(crate) const WASM_GUEST_EXTRA_PASSES: &[&str] = &[
    "--simplify-locals",
    "--coalesce-locals",
    "--vacuum",
    "--reorder-locals",
    "--merge-blocks",
    "--remove-unused-brs",
    "--code-folding",
    "--rse",
    "--local-cse",
    "--duplicate-function-elimination",
    "--optimize-instructions",
    "--precompute",
    "--reorder-functions",
];

/// The `wasm-opt` arguments for a guest, without its input and output.
pub(crate) fn wasm_guest_opt_passes() -> impl Iterator<Item = &'static str> {
    WASM_OPT_PASSES.iter().chain(WASM_GUEST_EXTRA_PASSES).copied()
}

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

/// Resolved external tool binary plus whether it came from an explicit env override or `PATH` default.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ExternalTool {
    pub bin: String,
    pub env_var: &'static str,
    pub explicit: bool,
}

impl ExternalTool {
    pub(crate) fn from_env_value(
        env_var: &'static str,
        default_bin: &str,
        raw: Option<&str>,
    ) -> Self {
        match raw.map(str::trim).filter(|s| !s.is_empty()) {
            Some(bin) => Self { bin: bin.to_owned(), env_var, explicit: true },
            None => Self { bin: default_bin.to_owned(), env_var, explicit: false },
        }
    }

    pub(crate) fn from_env(env_var: &'static str, default_bin: &str) -> Self {
        let raw = env::var(env_var).ok();
        Self::from_env_value(env_var, default_bin, raw.as_deref())
    }

    #[cfg(test)]
    pub(crate) fn default_path(env_var: &'static str, bin: impl Into<String>) -> Self {
        Self { bin: bin.into(), env_var, explicit: false }
    }

    #[cfg(test)]
    pub(crate) fn explicit_override(env_var: &'static str, bin: impl Into<String>) -> Self {
        Self { bin: bin.into(), env_var, explicit: true }
    }
}

/// Options controlling post-link optimization and precompression for a compiled guest `.wasm`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WasmGuestPostProcessOptions {
    pub release: bool,
    pub wasm_opt: ExternalTool,
    pub brotli: ExternalTool,
}

impl WasmGuestPostProcessOptions {
    pub(crate) fn from_env(release: bool) -> Self {
        Self {
            release,
            wasm_opt: ExternalTool::from_env("WASM_OPT", "wasm-opt"),
            brotli: ExternalTool::from_env("BROTLI", "brotli"),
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

/// Validates that `lib_name` is a single safe filename component (no path separators or `..`).
pub(crate) fn validate_lib_name(lib_name: &str) -> Result<(), String> {
    if !nativeview_abi::text::is_single_filename_component(lib_name) {
        return Err(format!(
            "invalid guest lib_name '{lib_name}': must be a single filename without path separators or '..'"
        ));
    }
    Ok(())
}

pub(crate) use nativeview_web_pack::wasm_opt::safe_cli_path;

fn next_temp_path(out_dir: &Path, stem: &str) -> PathBuf {
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    out_dir.join(format!(".{stem}.tmp-{}-{seq}", std::process::id()))
}

/// Appends `-C link-arg=--initial-memory=16777216` to an existing `RUSTFLAGS` string unless an
/// explicit `--initial-memory` linker flag is already configured.
pub(crate) fn append_wasm_initial_memory_flag(existing: Option<&str>) -> String {
    append_wasm_rustflag(existing, WASM_GUEST_INITIAL_MEMORY_FLAG, "--initial-memory")
}

/// Builds the Cargo [`BuildArtifactSpec`] for a Companion WASM guest (`wasm32-unknown-unknown`)
/// using explicit `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS` / `RUSTFLAGS` inputs.
///
/// Always passes `--no-default-features` so browser (`web`/`web-dom`/`wasm-bindgen`) or native
/// defaults never leak into the guest binary. Enables `--features wasm-guest` when the package
/// explicitly declares it under `[features]`, plus any unique `extra_features`. Sets a 16 MiB
/// initial linear memory (`--initial-memory=16777216`) so `dlmalloc` avoids repeated `memory.grow`
/// copies in JSC. Uses [`BuildProfile::NvSize`] (`--profile nv-size` + `strip="debuginfo"` for
/// `wasm32`) by default on release builds so `target/wasm32-unknown-unknown/release/` is never
/// invalidated.
pub(crate) fn app_wasm_guest_spec_with_env(
    app: &AppContext,
    profile: BuildProfile,
    extra_features: &[String],
    target_rustflags: Option<&str>,
    rustflags: Option<&str>,
) -> BuildArtifactSpec {
    let mut features = Vec::new();
    if app.has_wasm_guest_feature {
        features.push(WASM_GUEST_FEATURE.to_owned());
    }
    for f in extra_features {
        if !features.iter().any(|existing| existing == f) {
            features.push(f.clone());
        }
    }
    let mut env = BTreeMap::new();
    env.insert(
        WASM_TARGET_RUSTFLAGS_ENV.to_owned(),
        append_wasm_initial_memory_flag(target_rustflags),
    );
    if let Some(rf) = rustflags.map(str::trim).filter(|s| !s.is_empty()) {
        env.insert("RUSTFLAGS".to_owned(), append_wasm_initial_memory_flag(Some(rf)));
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
        profile,
        custom_profile: None,
        locked: app.has_lockfile,
        target_dir: Some(app.target_directory.clone()),
        env,
        expected_suffix: ".wasm".to_owned(),
    }
}

/// Builds the Cargo [`BuildArtifactSpec`] for a Companion WASM guest (`wasm32-unknown-unknown`).
pub(crate) fn app_wasm_guest_spec(
    app: &AppContext,
    profile: BuildProfile,
    extra_features: &[String],
) -> BuildArtifactSpec {
    let target_rustflags = env::var(WASM_TARGET_RUSTFLAGS_ENV).ok();
    let rustflags = env::var("RUSTFLAGS").ok();
    app_wasm_guest_spec_with_env(
        app,
        profile,
        extra_features,
        target_rustflags.as_deref(),
        rustflags.as_deref(),
    )
}

/// Formats the deterministic `--dry-run` build plan for `--target wasm-guest`.
pub(crate) fn format_wasm_guest_plan(
    out: &mut String,
    app: &AppContext,
    manifest: &NvManifest,
    plan: &ResolvedBuildPlan,
) {
    let spec = app_wasm_guest_spec(app, plan.profile, &plan.features);
    let wasm_cmd = spec.cargo_args().join(" ");
    let wasm_name = format!("{}.wasm", app.lib_name);
    let wasm_path = plan.out_dir.join(&wasm_name);
    let br_path = plan.out_dir.join(format!("{wasm_name}.br"));
    let meta_path = plan.out_dir.join(WASM_GUEST_META_FILENAME);
    let info = app.manifest_app_info();
    let app_id = manifest.resolved_id(&info);
    let table_hash = format!("0x{:016x}", nativeview_tables::tables::core_tables_schema_hash());

    out.push_str(&format!("[1/4] WASM guest cdylib ({WASM_TARGET})\n"));
    out.push_str(&format!("  cmd  cargo {wasm_cmd}\n\n"));

    if plan.release {
        out.push_str(&format!(
            "[2/4] Post-link WASM optimization (optional; graceful fallback if wasm-opt absent)\n  cmd  wasm-opt {} <wasm> -o {}\n\n",
            wasm_guest_opt_passes().collect::<Vec<_>>().join(" "),
            wasm_path.display(),
        ));
        out.push_str(&format!(
            "[3/4] Brotli q{BROTLI_QUALITY} precompression (optional; graceful fallback if brotli absent)\n  cmd  brotli -q {BROTLI_QUALITY} -f -k -o {} -- {}\n\n",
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
        "[4/4] SHA-256 digest & Companion metadata\n  wasm     {}\n  meta     {}\n  app_id   {app_id}\n  abi      guest_abi_version={NV_GUEST_ABI_VERSION}, table_schema_hash={table_hash}\n",
        wasm_path.display(),
        meta_path.display(),
    ));
}

enum OptionalToolOutcome {
    Succeeded,
    NotFound(String),
}

fn handle_tool_not_found(tool: &ExternalTool, fallback_note: String) -> Result<OptionalToolOutcome, String> {
    if tool.explicit {
        Err(format!(
            "{}='{}' was not found (clear {} to allow PATH fallback, or install the tool)",
            tool.env_var, tool.bin, tool.env_var
        ))
    } else {
        Ok(OptionalToolOutcome::NotFound(fallback_note))
    }
}

fn run_optional_external_tool(
    tool: &ExternalTool,
    configure_args: impl FnOnce(&mut Command),
    output: &Path,
    not_found_note: String,
) -> Result<OptionalToolOutcome, String> {
    let mut cmd = Command::new(&tool.bin);
    configure_args(&mut cmd);
    match cmd.output() {
        Ok(out) if out.status.success() => {
            if !output.is_file() {
                return Err(format!(
                    "'{}' succeeded but did not emit '{}'",
                    tool.bin,
                    output.display()
                ));
            }
            Ok(OptionalToolOutcome::Succeeded)
        }
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            let detail = stderr.trim();
            Err(if detail.is_empty() {
                format!("'{}' failed with {}", tool.bin, out.status)
            } else {
                format!("'{}' failed with {}: {detail}", tool.bin, out.status)
            })
        }
        Err(err) if err.kind() == ErrorKind::NotFound => handle_tool_not_found(tool, not_found_note),
        Err(err) => Err(format!("failed to invoke '{}': {err}", tool.bin)),
    }
}

fn run_optional_wasm_opt(
    tool: &ExternalTool,
    input: &Path,
    output: &Path,
) -> Result<OptionalToolOutcome, String> {
    let safe_in = safe_cli_path(input);
    let safe_out = safe_cli_path(output);
    run_optional_external_tool(
        tool,
        |cmd| {
            cmd.args(wasm_guest_opt_passes()).arg(&safe_in).arg("-o").arg(&safe_out);
        },
        output,
        format!(
            "'{}' not found on PATH; skipping WASM post-link optimization (install binaryen for smaller guest bundles)",
            tool.bin
        ),
    )
}

fn run_optional_brotli(
    tool: &ExternalTool,
    input: &Path,
    output: &Path,
) -> Result<OptionalToolOutcome, String> {
    let safe_in = safe_cli_path(input);
    let safe_out = safe_cli_path(output);
    run_optional_external_tool(
        tool,
        |cmd| {
            cmd.args(["-q", BROTLI_QUALITY, "-f", "-k", "-o"]).arg(&safe_out).arg("--").arg(&safe_in);
        },
        output,
        format!(
            "'{}' not found on PATH; skipping .wasm.br precompression (install brotli to emit q{BROTLI_QUALITY} sidecars)",
            tool.bin
        ),
    )
}

/// Optimizes (on `--release`), precompresses (when `brotli` is available on `--release`),
/// computes SHA-256 + uncompressed `size_bytes`, stages all outputs, and atomically publishes
/// `<lib_name>.wasm`, optional `<lib_name>.wasm.br` (or removes any stale `.wasm.br`), and
/// `<out_dir>/wasm-guest-meta.json` together.
pub(crate) fn post_process_wasm_guest(
    wasm_src: &Path,
    app: &AppContext,
    manifest: &NvManifest,
    out_dir: &Path,
    opts: &WasmGuestPostProcessOptions,
) -> Result<BuiltWasmGuest, String> {
    validate_lib_name(&app.lib_name)?;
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

    let stage_wasm = TempFileGuard::new(next_temp_path(out_dir, &wasm_filename));
    fs::copy(wasm_src, stage_wasm.path()).map_err(|e| {
        format!("failed to stage '{}' -> '{}': {e}", wasm_src.display(), stage_wasm.path().display())
    })?;

    let mut notes = Vec::new();
    let mut optimized = false;
    if opts.release {
        let opt_guard = TempFileGuard::new(next_temp_path(out_dir, &format!("{wasm_filename}.opt")));
        match run_optional_wasm_opt(&opts.wasm_opt, stage_wasm.path(), opt_guard.path())? {
            OptionalToolOutcome::Succeeded => {
                let opt_path = opt_guard.disarm();
                atomic_replace_file(&opt_path, stage_wasm.path())?;
                optimized = true;
            }
            OptionalToolOutcome::NotFound(note) => {
                println!("==> Info: {note}");
                notes.push(note);
            }
        }
    }

    let size_bytes = fs::metadata(stage_wasm.path())
        .map_err(|e| format!("failed to stat '{}': {e}", stage_wasm.path().display()))?
        .len();
    if opts.release {
        let linked = fs::read(wasm_src)
            .map_err(|e| format!("failed to read '{}': {e}", wasm_src.display()))?;
        let report = size::report(size_bytes, &linked)?;
        println!("==> {}", report.text.trim_end());
        match report.verdict {
            Some(size::Verdict::TooLarge(reason)) => return Err(reason),
            Some(size::Verdict::Close(warning)) => {
                println!("warning: {warning}");
                notes.push(warning);
            }
            None => {}
        }
    }
    let sha256 = sha256_file_hex(stage_wasm.path())?;

    let mut stage_br: Option<TempFileGuard> = None;
    let mut brotli_size_bytes = None;
    if opts.release {
        let br_guard = TempFileGuard::new(next_temp_path(out_dir, &br_filename));
        match run_optional_brotli(&opts.brotli, stage_wasm.path(), br_guard.path())? {
            OptionalToolOutcome::Succeeded => {
                let br_len = fs::metadata(br_guard.path())
                    .map_err(|e| format!("failed to stat '{}': {e}", br_guard.path().display()))?
                    .len();
                brotli_size_bytes = Some(br_len);
                stage_br = Some(br_guard);
            }
            OptionalToolOutcome::NotFound(note) => {
                println!("==> Info: {note}");
                notes.push(note);
            }
        }
    }

    let info = app.manifest_app_info();
    let metadata = WasmGuestMetadata {
        schema_version: WASM_GUEST_META_SCHEMA_VERSION,
        guest_abi_version: NV_GUEST_ABI_VERSION,
        table_schema_hash: format!("0x{:016x}", nativeview_tables::tables::core_tables_schema_hash()),
        app_id: manifest.resolved_id(&info),
        name: manifest.resolved_name(&info),
        package: app.package_name.clone(),
        version: app.package_version.clone(),
        wasm: wasm_filename,
        sha256,
        size_bytes,
        wasm_br: stage_br.as_ref().map(|_| br_filename),
        brotli_size_bytes,
        profile: if opts.release { "release" } else { "debug" }.to_owned(),
        optimized,
        required_modules: app.host_modules.clone(),
    };

    let mut json = serde_json::to_string_pretty(&metadata)
        .map_err(|e| format!("failed to serialize {WASM_GUEST_META_FILENAME}: {e}"))?;
    json.push('\n');
    let stage_meta = TempFileGuard::new(next_temp_path(out_dir, WASM_GUEST_META_FILENAME));
    fs::write(stage_meta.path(), json)
        .map_err(|e| format!("failed to write '{}': {e}", stage_meta.path().display()))?;

    // Publish all staged artifacts together only after optimization, brotli, digest, and metadata
    // serialization have all succeeded so failures never leave a torn output directory.
    let brotli_path = if let Some(br_guard) = stage_br {
        let staged_wasm = stage_wasm.disarm();
        atomic_replace_file(&staged_wasm, &wasm_out)?;
        let staged_br = br_guard.disarm();
        atomic_replace_file(&staged_br, &br_out)?;
        Some(br_out)
    } else {
        match fs::remove_file(&br_out) {
            Ok(()) => {}
            Err(err) if err.kind() == ErrorKind::NotFound => {}
            Err(err) => {
                return Err(format!("failed to remove stale '{}': {err}", br_out.display()));
            }
        }
        let staged_wasm = stage_wasm.disarm();
        atomic_replace_file(&staged_wasm, &wasm_out)?;
        None
    };
    let staged_meta = stage_meta.disarm();
    atomic_replace_file(&staged_meta, &meta_out)?;

    Ok(BuiltWasmGuest { wasm_path: wasm_out, brotli_path, meta_path: meta_out, metadata, notes })
}

/// Compiles `app` for `wasm32-unknown-unknown` as a raw Companion guest `.wasm` and runs the
/// post-link optimization, optional brotli precompression, SHA-256, and metadata pipeline.
pub(crate) fn build_wasm_guest(
    app: &AppContext,
    manifest: &NvManifest,
    out_dir: &Path,
    profile: BuildProfile,
    extra_features: &[String],
) -> Result<BuiltWasmGuest, String> {
    validate_lib_name(&app.lib_name)?;
    ensure_wasm32_target(&app.manifest_dir)?;

    let spec = app_wasm_guest_spec(app, profile, extra_features);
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

    let opts = WasmGuestPostProcessOptions::from_env(profile.is_release());
    post_process_wasm_guest(&wasm_src, app, manifest, out_dir, &opts)
}

#[cfg(test)]
mod post_process_tests;
#[cfg(test)]
mod tests;
