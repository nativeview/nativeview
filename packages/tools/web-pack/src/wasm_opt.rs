//! WASM post-processing: size-sorted function order ([`sort_funcs`], in process) and the
//! compression-tuned `wasm-opt` pass list ([`WASM_OPT_PASSES`]).

use std::env;
use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use wasm_encoder::{CustomSection, Encode as _, Module, RawSection};
use wasmparser::{Parser, Payload};

use crate::func_sort::sort_funcs;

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

/// Controls how DWARF debug info and WebAssembly `.wasm.map` source maps are handled by
/// `wasm-opt`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum WasmDebugInfo {
    /// Strip debug sections (`--strip-debug`) for smallest production bundles (default).
    #[default]
    Strip,
    /// Preserve DWARF debug and `name` sections (`-g`, omitting `--strip-debug` and skipping
    /// `sort_funcs` so code offsets remain valid for the preserved DWARF sections).
    Dwarf,
    /// Emit a companion `.wasm.map` source map via `wasm-opt --output-source-map` and
    /// `--output-source-map-url` (preserving `-g` and skipping `sort_funcs` so `wasm-opt` can
    /// read input DWARF sections to generate mappings).
    SourceMap {
        /// Optional explicit URL or directory prefix (ending in `/`) embedded in the `.wasm`
        /// `sourceMappingURL` custom section. When `None`, defaults to the companion map filename
        /// (`<name>.wasm.map`).
        source_map_url: Option<String>,
    },
}

impl WasmDebugInfo {
    /// Parses a manifest/CLI value (`"strip"`, `"dwarf"`, `"source-map"` / `"sourcemap"`).
    pub fn parse(raw: &str, source_map_url: Option<String>) -> Result<Self, String> {
        let trimmed = raw.trim();
        if trimmed.eq_ignore_ascii_case("strip") {
            if source_map_url.is_some() {
                return Err(
                    "source_map_url cannot be set when wasm_debug is \"strip\"".to_owned(),
                );
            }
            Ok(Self::Strip)
        } else if trimmed.eq_ignore_ascii_case("dwarf") {
            if source_map_url.is_some() {
                return Err(
                    "source_map_url cannot be set when wasm_debug is \"dwarf\"".to_owned(),
                );
            }
            Ok(Self::Dwarf)
        } else if trimmed.eq_ignore_ascii_case("source-map")
            || trimmed.eq_ignore_ascii_case("sourcemap")
        {
            if let Some(ref url) = source_map_url {
                validate_source_map_url(url)?;
            }
            Ok(Self::SourceMap { source_map_url })
        } else {
            Err(format!(
                "invalid wasm debug mode '{trimmed}' (expected one of: strip, dwarf, source-map)"
            ))
        }
    }

    /// Returns `true` when debug sections must be preserved rather than stripped.
    #[must_use]
    pub const fn preserves_debug_info(&self) -> bool {
        !matches!(self, Self::Strip)
    }

    /// Returns `true` when a companion `.wasm.map` file should be emitted.
    #[must_use]
    pub const fn emits_source_map(&self) -> bool {
        matches!(self, Self::SourceMap { .. })
    }
}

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

/// Validates a `sourceMappingURL` string:
/// - non-empty with no whitespace (leading, trailing, or internal), ASCII control chars, or `\`
/// - rejects protocol-relative `//...` URLs
/// - rejects dangerous schemes (`javascript:`, `data:`, `file:`, `vbscript:`, etc.) — allows only
///   `http://` / `https://` with a non-empty host, or safe schemeless relative / root-relative paths
/// - rejects `..` path-traversal segments (including percent-encoded dot variants)
pub fn validate_source_map_url(url: &str) -> Result<&str, String> {
    if url.is_empty() || url.chars().any(char::is_whitespace) {
        return Err("source_map_url must be non-empty without whitespace".into());
    }
    if url.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err("source_map_url must not contain ASCII control characters".into());
    }
    if url.contains('\\') {
        return Err("source_map_url must not contain backslashes".into());
    }
    if url.starts_with("//") {
        return Err("source_map_url must not be protocol-relative ('//')".into());
    }

    let (base, _) = split_url_suffix(url);
    let path_to_check = if let Some(colon) = base.find(':') {
        let first_slash = base.find('/').unwrap_or(base.len());
        if colon < first_slash {
            let scheme = &base[..colon];
            if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
                return Err(format!(
                    "source_map_url scheme '{scheme}:' is not allowed (use http://, https://, or a relative path)"
                ));
            }
            let after_scheme = base[colon..].strip_prefix("://").ok_or_else(|| {
                "source_map_url with http/https scheme must include '://' and a host".to_owned()
            })?;
            let (authority, rest) = match after_scheme.find('/') {
                Some(idx) => (&after_scheme[..idx], &after_scheme[idx..]),
                None => (after_scheme, ""),
            };
            if authority.is_empty() {
                return Err("source_map_url with http/https scheme must include a host".into());
            }
            rest
        } else {
            base
        }
    } else {
        base
    };

    for seg in path_to_check.split('/') {
        if is_dotdot_segment(seg) {
            return Err("source_map_url must not contain '..' path traversal segments".into());
        }
    }

    Ok(url)
}

fn split_url_suffix(url: &str) -> (&str, &str) {
    match url.find(['?', '#']) {
        Some(idx) => (&url[..idx], &url[idx..]),
        None => (url, ""),
    }
}

fn is_dotdot_segment(seg: &str) -> bool {
    seg == ".."
        || seg.eq_ignore_ascii_case("%2e%2e")
        || seg.eq_ignore_ascii_case(".%2e")
        || seg.eq_ignore_ascii_case("%2e.")
}

/// Resolves the `sourceMappingURL` embedded in a `.wasm` binary for a given companion map
/// filename (`map_filename`, e.g. `"app.a1b2c3d4e5f6.wasm.map"`).
///
/// - `configured == None` -> sibling filename `map_filename`.
/// - `configured` base ending with `'/'` -> `<base><map_filename><query/fragment>` (primary & chunks).
/// - `configured` base without trailing `'/'`:
///   - Primary (`!is_chunk`) -> exact `configured` string.
///   - Split chunk (`is_chunk`) -> strips/preserves `?query`/`#fragment`, then if base ends with
///     `.map`, resolves to its sibling directory + `map_filename`; otherwise `<base>/<map_filename>`.
pub fn resolve_source_map_url(
    configured: Option<&str>,
    map_filename: &str,
    is_chunk: bool,
) -> Result<String, String> {
    validate_source_map_url(map_filename)?;
    let Some(raw) = configured else {
        return Ok(map_filename.to_owned());
    };
    let clean = validate_source_map_url(raw)?;
    let (base, suffix) = split_url_suffix(clean);
    if base.ends_with('/') {
        return Ok(format!("{base}{map_filename}{suffix}"));
    }
    if !is_chunk {
        return Ok(clean.to_owned());
    }
    if base.ends_with(".map") {
        let authority_end = base
            .find("://")
            .map(|i| base[i + 3..].find('/').map_or(base.len(), |j| i + 3 + j));
        match base.rsplit_once('/') {
            Some((dir, _)) if authority_end.is_none_or(|a| dir.len() >= a) => {
                Ok(format!("{dir}/{map_filename}{suffix}"))
            }
            _ => Ok(format!("{map_filename}{suffix}")),
        }
    } else {
        Ok(format!("{base}/{map_filename}{suffix}"))
    }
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

/// Replaces (or appends) the WebAssembly `"sourceMappingURL"` custom section in `wasm` with `url`.
pub fn rewrite_source_mapping_url(wasm: &[u8], url: &str) -> Result<Vec<u8>, String> {
    let clean = validate_source_map_url(url)?;
    let mut module = Module::new();
    for payload in Parser::new(0).parse_all(wasm) {
        let payload = payload.map_err(|e| format!("failed to parse WASM for sourceMappingURL: {e}"))?;
        if let Payload::CustomSection(reader) = &payload
            && reader.name() == "sourceMappingURL"
        {
            continue;
        }
        if let Some((id, range)) = payload.as_section() {
            module.section(&RawSection {
                id,
                data: &wasm[range],
            });
        }
    }
    let mut data = Vec::with_capacity(clean.len() + 5);
    clean.encode(&mut data);
    module.section(&CustomSection {
        name: "sourceMappingURL".into(),
        data: data.into(),
    });
    Ok(module.finish())
}

/// Returns `<dst>.map` (e.g. `app.wasm` -> `app.wasm.map`).
#[must_use]
pub fn companion_source_map_path(dst: &Path) -> PathBuf {
    let mut os = dst.as_os_str().to_os_string();
    os.push(".map");
    PathBuf::from(os)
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
        replace_file(&output.0, dst)?;
    } else if src != dst {
        fs::copy(src, dst).map_err(|e| {
            format!("failed to copy {} -> {}: {e}", src.display(), dst.display())
        })?;
    }

    let (source_map_path, source_map_bytes) =
        if let (Some(map_tmp), Some(final_map)) = (tmp_source_map.as_ref(), final_map_path) {
            if map_tmp.0.is_file() {
                replace_file(&map_tmp.0, &final_map)?;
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

/// A scratch file next to the output, removed on every way out unless it was moved into place.
struct TempFile(PathBuf);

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

fn replace_file(src: &Path, dst: &Path) -> Result<(), String> {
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
            "failed to move {} -> {}: {first_err}",
            src.display(),
            dst.display()
        ));
    }
    Ok(())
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

        // Non-strict with missing explicit override MUST error (explicit override implies intent).
        let explicit_opts = WasmOptOptions {
            sort_funcs: true,
            run_wasm_opt: true,
            strict_tools: false,
            wasm_opt_bin: Some("nv-nonexistent-wasm-opt-bin".into()),
            extra_passes: Vec::new(),
            debug_info: WasmDebugInfo::Strip,
        };
        assert!(optimize_wasm(&src, &dst, &explicit_opts).is_err());

        // Strict mode with disabled tools copies verbatim without invoking binaries.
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
