//! WASM post-processing: size-sorted function order ([`sort_funcs`], in process) and the
//! compression-tuned `wasm-opt` pass list ([`WASM_OPT_PASSES`]).

mod source_map;

use std::env;
use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::fs_util::atomic_replace_file;
use crate::func_sort::sort_funcs;

pub use source_map::{
    WasmDebugInfo, companion_source_map_path, resolve_source_map_url, rewrite_source_mapping_url,
    validate_source_map_url,
};

/// Baseline Rust `wasm32-unknown-unknown` feature flags passed to `wasm-opt` so stripped `.wasm`
/// binaries lacking a `target_features` custom section validate and optimize cleanly.
pub const WASM_OPT_FEATURE_FLAGS: &[&str] = &[
    "--enable-bulk-memory",
    "--enable-multivalue",
    "--enable-nontrapping-float-to-int",
    "--enable-sign-ext",
    "--enable-mutable-globals",
    "--enable-reference-types",
];

/// Compression-tuned `wasm-opt` pass list (`docs/research/wasm-size/toolchain.md` §5 and
/// `hosts/web-shell/build.sh`).
///
/// Bare `-Oz` enables passes (`--inlining-optimizing`, `--local-cse`, `--reorder-functions`,
/// `--memory-packing`, `--coalesce-locals`) that regress brotli/gzip size on large LLVM `-Oz`
/// bundles. This curated list strips custom sections and runs only compression-friendly passes.
pub const WASM_OPT_PASSES: &[&str] = &[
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

static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Options controlling WASM post-processing (`sort_funcs` + compression-tuned `wasm-opt`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WasmOptOptions {
    /// Sort defined functions by size ([`sort_funcs`]) before `wasm-opt`.
    /// Automatically skipped when `debug_info` is not [`WasmDebugInfo::Strip`] because
    /// `sort_funcs` drops DWARF and `name` custom sections tied to the pre-sort order.
    pub sort_funcs: bool,
    /// Run `wasm-opt` with [`WASM_OPT_PASSES`].
    pub run_wasm_opt: bool,
    /// When `false` (default), a missing `wasm-opt` on `PATH` records a warning and skips that
    /// step. When `true`, it is an error.
    pub strict_tools: bool,
    /// Optional explicit path/name for `wasm-opt` (falls back to `WASM_OPT` env var or `"wasm-opt"`).
    pub wasm_opt_bin: Option<String>,
    /// Optional extra flags appended after [`WASM_OPT_PASSES`] when invoking `wasm-opt`.
    pub extra_passes: Vec<String>,
    /// Controls DWARF preservation and optional `.wasm.map` source-map emission.
    pub debug_info: WasmDebugInfo,
}

impl Default for WasmOptOptions {
    fn default() -> Self {
        Self {
            sort_funcs: true,
            run_wasm_opt: true,
            strict_tools: false,
            wasm_opt_bin: None,
            extra_passes: Vec::new(),
            debug_info: WasmDebugInfo::Strip,
        }
    }
}

/// Summary of WASM post-processing steps executed by [`optimize_wasm`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WasmOptReport {
    /// Number of functions sorted, or `None` when sorting was off or skipped for debug info.
    pub sorted_funcs: Option<usize>,
    /// Whether `wasm-opt` ran and produced the output module.
    pub wasm_opt_applied: bool,
    /// Input `.wasm` size in bytes.
    pub input_bytes: u64,
    /// Output `.wasm` size in bytes.
    pub output_bytes: u64,
    /// Path to the emitted `.wasm.map` source map, if [`WasmDebugInfo::SourceMap`] ran.
    pub source_map_path: Option<PathBuf>,
    /// Byte length of the emitted `.wasm.map` source map, if emitted.
    pub source_map_bytes: Option<u64>,
    /// Non-fatal warnings (a skipped `wasm-opt` that is not on `PATH`).
    pub warnings: Vec<String>,
}

/// Builds the exact argument vector passed to `wasm-opt` for `opts`.
pub fn build_wasm_opt_args(
    src: &Path,
    dst: &Path,
    opts: &WasmOptOptions,
    source_map_dst: Option<&Path>,
    source_map_url: Option<&str>,
) -> Result<Vec<OsString>, String> {
    let mut args: Vec<OsString> = Vec::with_capacity(
        WASM_OPT_FEATURE_FLAGS.len() + WASM_OPT_PASSES.len() + opts.extra_passes.len() + 10,
    );
    for flag in WASM_OPT_FEATURE_FLAGS {
        args.push(OsString::from(flag));
    }
    match &opts.debug_info {
        WasmDebugInfo::Strip => {
            for pass in WASM_OPT_PASSES {
                args.push(OsString::from(pass));
            }
        }
        WasmDebugInfo::Dwarf => {
            args.push(OsString::from("-g"));
            for pass in WASM_OPT_PASSES {
                if *pass != "--strip-debug" {
                    args.push(OsString::from(pass));
                }
            }
        }
        WasmDebugInfo::SourceMap {
            source_map_url: configured,
        } => {
            let map_dst = source_map_dst.ok_or_else(|| {
                "WasmDebugInfo::SourceMap requires an output source-map path".to_owned()
            })?;
            let url = match source_map_url {
                Some(explicit) => validate_source_map_url(explicit)?.to_owned(),
                None => {
                    let fname = map_dst
                        .file_name()
                        .and_then(|n| n.to_str())
                        .ok_or_else(|| {
                            format!("invalid source-map output filename: {}", map_dst.display())
                        })?;
                    resolve_source_map_url(configured.as_deref(), fname, false)?
                }
            };
            args.push(OsString::from("-g"));
            for pass in WASM_OPT_PASSES {
                if *pass != "--strip-debug" {
                    args.push(OsString::from(pass));
                }
            }
            args.push(OsString::from("--output-source-map"));
            args.push(safe_cli_path(map_dst).into_os_string());
            args.push(OsString::from("--output-source-map-url"));
            args.push(OsString::from(url));
        }
    }
    for extra in &opts.extra_passes {
        args.push(OsString::from(extra));
    }
    args.push(safe_cli_path(src).into_os_string());
    args.push(OsString::from("-o"));
    args.push(safe_cli_path(dst).into_os_string());
    Ok(args)
}

/// Runs the full WASM optimization pipeline (`sort_funcs` -> compression-tuned `wasm-opt`)
/// from `src` to `dst` (`src` and `dst` may refer to the same file).
pub fn optimize_wasm(
    src: &Path,
    dst: &Path,
    opts: &WasmOptOptions,
) -> Result<WasmOptReport, String> {
    if !src.is_file() {
        return Err(format!("WASM input not found: {}", src.display()));
    }
    let input_bytes = fs::metadata(src)
        .map_err(|e| format!("failed to stat {}: {e}", src.display()))?
        .len();
    if let Some(parent) = dst.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
    }

    let should_sort = opts.sort_funcs && !opts.debug_info.preserves_debug_info();
    let (sorted, sorted_funcs) = if should_sort {
        let wasm =
            fs::read(src).map_err(|e| format!("failed to read {}: {e}", src.display()))?;
        let (sorted, count) =
            sort_funcs(&wasm).map_err(|e| format!("{}: {e}", src.display()))?;
        let path = TempFile(temp_sibling(dst, "sorted.wasm"));
        fs::write(&path.0, sorted)
            .map_err(|e| format!("failed to write {}: {e}", path.0.display()))?;
        (Some(path), Some(count))
    } else {
        (None, None)
    };
    let working = sorted.as_ref().map_or(src, |path| path.0.as_path());

    let mut warnings = Vec::new();
    let mut optimized = None;
    let mut tmp_source_map: Option<TempFile> = None;
    let final_map_path = opts
        .debug_info
        .emits_source_map()
        .then(|| companion_source_map_path(dst));
    if opts.run_wasm_opt {
        let (bin, explicit) =
            resolve_tool_bin(opts.wasm_opt_bin.as_deref(), "WASM_OPT", "wasm-opt");
        let path = TempFile(temp_sibling(dst, "opt.wasm"));
        let map_tmp = opts
            .debug_info
            .emits_source_map()
            .then(|| TempFile(temp_sibling(dst, "opt.wasm.map")));
        let map_url = match (&opts.debug_info, final_map_path.as_deref()) {
            (
                WasmDebugInfo::SourceMap {
                    source_map_url: configured,
                },
                Some(final_map),
            ) => {
                let fname = final_map
                    .file_name()
                    .and_then(|n| n.to_str())
                    .ok_or_else(|| {
                        format!("invalid source-map path: {}", final_map.display())
                    })?;
                Some(resolve_source_map_url(configured.as_deref(), fname, false)?)
            }
            _ => None,
        };
        let args = build_wasm_opt_args(
            working,
            &path.0,
            opts,
            map_tmp.as_ref().map(|t| t.0.as_path()),
            map_url.as_deref(),
        )?;
        match try_wasm_opt(&bin, working, &args) {
            Ok(()) => {
                optimized = Some(path);
                tmp_source_map = map_tmp;
            }
            Err(ToolRunError::NotFound(msg)) if !opts.strict_tools && !explicit => {
                warnings.push(format!(
                    "wasm-opt not found ({msg}); skipping binaryen optimization (install binaryen)"
                ));
            }
            Err(ToolRunError::NotFound(msg) | ToolRunError::Failed(msg)) => return Err(msg),
        }
    }

    let wasm_opt_applied = optimized.is_some();
    if let Some(output) = optimized.as_ref().or(sorted.as_ref()) {
        atomic_replace_file(&output.0, dst)?;
    } else if src != dst {
        fs::copy(src, dst).map_err(|e| {
            format!("failed to copy {} -> {}: {e}", src.display(), dst.display())
        })?;
    }

    let (source_map_path, source_map_bytes) =
        if let (Some(map_tmp), Some(final_map)) = (tmp_source_map.as_ref(), final_map_path) {
            if map_tmp.0.is_file() {
                atomic_replace_file(&map_tmp.0, &final_map)?;
                let len = fs::metadata(&final_map)
                    .map_err(|e| format!("failed to stat {}: {e}", final_map.display()))?
                    .len();
                (Some(final_map), Some(len))
            } else {
                (None, None)
            }
        } else {
            (None, None)
        };

    let output_bytes = fs::metadata(dst)
        .map_err(|e| format!("failed to stat {}: {e}", dst.display()))?
        .len();

    Ok(WasmOptReport {
        sorted_funcs,
        wasm_opt_applied,
        input_bytes,
        output_bytes,
        source_map_path,
        source_map_bytes,
        warnings,
    })
}

/// A scratch file, removed on every way out unless it was moved into place.
pub(crate) struct TempFile(pub(crate) PathBuf);

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

enum ToolRunError {
    NotFound(String),
    Failed(String),
}

fn try_wasm_opt(wasm_opt_bin: &str, src: &Path, args: &[OsString]) -> Result<(), ToolRunError> {
    let output = Command::new(wasm_opt_bin)
        .args(args)
        .output()
        .map_err(|e| {
            let msg = format!("'{wasm_opt_bin}' failed on {}: {e}", src.display());
            if e.kind() == ErrorKind::NotFound {
                ToolRunError::NotFound(msg)
            } else {
                ToolRunError::Failed(msg)
            }
        })?;
    if !output.status.success() {
        return Err(ToolRunError::Failed(format!(
            "{wasm_opt_bin} failed on {}: {}",
            src.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    Ok(())
}

fn resolve_tool_bin(explicit: Option<&str>, env_var: &str, default_bin: &str) -> (String, bool) {
    if let Some(bin) = explicit.map(str::trim).filter(|s| !s.is_empty()) {
        return (bin.to_owned(), true);
    }
    if let Ok(val) = env::var(env_var) {
        let trimmed = val.trim();
        if !trimmed.is_empty() {
            return (trimmed.to_owned(), true);
        }
    }
    (default_bin.to_owned(), false)
}

/// Prefixes relative paths starting with `-` with `./` so external CLI tools (`wasm-opt`, `brotli`)
/// never misinterpret them as option flags.
pub fn safe_cli_path(path: &Path) -> PathBuf {
    if path.is_relative() && path.as_os_str().as_encoded_bytes().starts_with(b"-") {
        Path::new(".").join(path)
    } else {
        path.to_path_buf()
    }
}

fn temp_sibling(dst: &Path, tag: &str) -> PathBuf {
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let parent = dst.parent().unwrap_or_else(|| Path::new("."));
    parent.join(format!(".nv-webpack-{}-{seq}-{tag}", std::process::id()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compression_tuned_pass_list_avoids_bare_oz_and_enables_baseline_features() {
        assert!(!WASM_OPT_PASSES.contains(&"-Oz"));
        assert!(WASM_OPT_PASSES.contains(&"--strip-debug"));
        assert!(WASM_OPT_PASSES.contains(&"--strip-producers"));
        assert!(WASM_OPT_PASSES.contains(&"--strip-target-features"));
        assert!(WASM_OPT_PASSES.contains(&"--converge"));
        assert!(WASM_OPT_FEATURE_FLAGS.contains(&"--enable-bulk-memory"));
        assert!(WASM_OPT_FEATURE_FLAGS.contains(&"--enable-nontrapping-float-to-int"));
        assert!(WASM_OPT_FEATURE_FLAGS.contains(&"--enable-sign-ext"));
        assert!(WASM_OPT_FEATURE_FLAGS.contains(&"--enable-mutable-globals"));
        assert!(WASM_OPT_FEATURE_FLAGS.contains(&"--enable-reference-types"));
    }

    #[test]
    fn missing_tools_skip_with_warnings_when_non_strict_and_fail_when_strict() {
        let dir = tempfile::tempdir().expect("tempdir");
        let src = dir.path().join("in.wasm");
        let dst = dir.path().join("out.wasm");
        let minimal_wasm = [0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00];
        fs::write(&src, minimal_wasm).expect("write wasm");

        let explicit_opts = WasmOptOptions {
            sort_funcs: true,
            run_wasm_opt: true,
            strict_tools: false,
            wasm_opt_bin: Some("nv-nonexistent-wasm-opt-bin".into()),
            extra_passes: Vec::new(),
            debug_info: WasmDebugInfo::Strip,
        };
        assert!(optimize_wasm(&src, &dst, &explicit_opts).is_err());

        let passthrough = WasmOptOptions {
            sort_funcs: false,
            run_wasm_opt: false,
            strict_tools: true,
            ..Default::default()
        };
        let report = optimize_wasm(&src, &dst, &passthrough).expect("passthrough copy");
        assert!(!report.wasm_opt_applied);
        assert_eq!(report.sorted_funcs, None);
        assert_eq!(report.source_map_path, None);
        assert_eq!(report.source_map_bytes, None);
        assert_eq!(fs::read(&dst).expect("read out"), minimal_wasm);
    }
}
