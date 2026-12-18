//! Single-source WASM post-processing: WAT function size-sorting (`sort_wat` / `sort_funcs`)
//! and the compression-tuned `wasm-opt` pass list (`WASM_OPT_PASSES`).
//!
//! This module compiles without `oxc` or compression crates (`default-features = false`) so
//! lightweight workspace tooling (`nativeview-repo-tools`) can share it with zero extra build time.

use std::env;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU64, Ordering};

use regex::Regex;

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

static NAMED: LazyLock<Result<Regex, regex::Error>> =
    LazyLock::new(|| Regex::new(r#"^  \(func \$(?:"(?:[^"\\]|\\.)*"|\S+) "#));
static QUOTED: LazyLock<Result<Regex, regex::Error>> =
    LazyLock::new(|| Regex::new(r#""(?:[^"\\]|\\.)*""#));
static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Options controlling WASM post-processing (`sort_funcs` + compression-tuned `wasm-opt`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WasmOptOptions {
    /// Sort defined functions by WAT line count via `wasm-tools print`/`parse` before `wasm-opt`.
    pub sort_funcs: bool,
    /// Run `wasm-opt` with [`WASM_OPT_PASSES`].
    pub run_wasm_opt: bool,
    /// When `false` (default), missing `wasm-tools` or `wasm-opt` on `PATH` records a warning
    /// and skips that step. When `true`, missing tools return an error.
    pub strict_tools: bool,
    /// Optional explicit path/name for `wasm-opt` (falls back to `WASM_OPT` env var or `"wasm-opt"`).
    pub wasm_opt_bin: Option<String>,
    /// Optional explicit path/name for `wasm-tools` (falls back to `WASM_TOOLS` env var or `"wasm-tools"`).
    pub wasm_tools_bin: Option<String>,
    /// Optional extra flags appended after [`WASM_OPT_PASSES`] when invoking `wasm-opt`.
    pub extra_passes: Vec<String>,
}

impl Default for WasmOptOptions {
    fn default() -> Self {
        Self {
            sort_funcs: true,
            run_wasm_opt: true,
            strict_tools: false,
            wasm_opt_bin: None,
            wasm_tools_bin: None,
            extra_passes: Vec::new(),
        }
    }
}

/// Summary of WASM post-processing steps executed by [`optimize_wasm`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WasmOptReport {
    /// Number of functions sorted when `wasm-tools` ran, or `None` if skipped.
    pub sorted_funcs: Option<usize>,
    /// Whether `wasm-opt` ran and produced the output module.
    pub wasm_opt_applied: bool,
    /// Input `.wasm` size in bytes.
    pub input_bytes: u64,
    /// Output `.wasm` size in bytes.
    pub output_bytes: u64,
    /// Non-fatal warnings (e.g. skipped steps when optional external tools are not on `PATH`).
    pub warnings: Vec<String>,
}

/// Orders top-level `(func …)` blocks in printed WAT by line count (stable: equal sizes keep
/// link order), returning `(sorted_wat, function_count)`.
///
/// Moving `(func ...)` blocks is semantics-preserving only when every function is named
/// symbolically (`$name`, e.g. via `wasm-tools print --name-unnamed`). An unnamed or
/// unterminated function block is rejected.
pub fn sort_wat(wat: &str) -> Result<(String, usize), String> {
    let named_re = NAMED
        .as_ref()
        .map_err(|e| format!("wasm-sort-funcs: internal named regex error: {e}"))?;
    let quoted_re = QUOTED
        .as_ref()
        .map_err(|e| format!("wasm-sort-funcs: internal quoted regex error: {e}"))?;

    let lines: Vec<&str> = wat
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();
    let mut pre: Vec<&str> = Vec::new();
    let mut funcs: Vec<&[&str]> = Vec::new();
    let mut post: Vec<&str> = Vec::new();
    let mut i = 0;

    while i < lines.len() {
        let line = lines[i];
        if !line.starts_with("  (func ") {
            if funcs.is_empty() {
                pre.push(line);
            } else {
                post.push(line);
            }
            i += 1;
            continue;
        }
        if !named_re.is_match(line) {
            return Err(format!(
                "wasm-sort-funcs: unnamed function, cannot reorder safely: {}",
                line.chars().take(80).collect::<String>()
            ));
        }
        let unquoted = quoted_re.replace_all(line, "\"\"");
        let mut j = i;
        // A multi-line block ends at its `  )` line, else it is a `(func … )` one-liner.
        if unquoted.matches('(').count() != unquoted.matches(')').count() {
            while j < lines.len() && lines[j] != "  )" {
                j += 1;
            }
            if j == lines.len() {
                return Err(format!(
                    "wasm-sort-funcs: unterminated function at line {}",
                    i + 1
                ));
            }
        }
        funcs.push(&lines[i..=j]);
        i = j + 1;
    }

    funcs.sort_by_key(|f| f.len());
    let n = funcs.len();
    let out: Vec<&str> = pre
        .into_iter()
        .chain(funcs.into_iter().flatten().copied())
        .chain(post)
        .collect();
    Ok((out.join("\n"), n))
}

/// Runs `wasm-tools print --name-unnamed`, sorts functions with [`sort_wat`], and re-encodes
/// via `wasm-tools parse -o <dst>`. Returns the number of sorted functions.
pub fn sort_funcs(src: &Path, dst: &Path) -> Result<usize, String> {
    let bin = resolve_tool_bin(None, "WASM_TOOLS", "wasm-tools").0;
    sort_funcs_with(&bin, src, dst)
}

/// Like [`sort_funcs`], using an explicit `wasm-tools` executable path or command name.
pub fn sort_funcs_with(wasm_tools_bin: &str, src: &Path, dst: &Path) -> Result<usize, String> {
    let tmp_dst = temp_sibling(dst, "sort.wasm");
    let count = match try_sort_funcs(wasm_tools_bin, src, &tmp_dst) {
        Ok(n) => n,
        Err(ToolRunError::NotFound(msg) | ToolRunError::Failed(msg)) => {
            let _ = fs::remove_file(&tmp_dst);
            return Err(msg);
        }
    };
    replace_file(&tmp_dst, dst)?;
    Ok(count)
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

    let mut working = src.to_path_buf();
    let mut working_is_temp = false;
    let mut warnings = Vec::new();
    let mut sorted_funcs = None;

    if opts.sort_funcs {
        let (bin, explicit) =
            resolve_tool_bin(opts.wasm_tools_bin.as_deref(), "WASM_TOOLS", "wasm-tools");
        let tmp_sorted = temp_sibling(dst, "sorted.wasm");
        match try_sort_funcs(&bin, &working, &tmp_sorted) {
            Ok(count) => {
                sorted_funcs = Some(count);
                if working_is_temp {
                    let _ = fs::remove_file(&working);
                }
                working = tmp_sorted;
                working_is_temp = true;
            }
            Err(ToolRunError::NotFound(msg)) if !opts.strict_tools && !explicit => {
                let _ = fs::remove_file(&tmp_sorted);
                warnings.push(format!(
                    "wasm-tools not found ({msg}); skipping WAT function size-sorting (install with `cargo install wasm-tools`)"
                ));
            }
            Err(ToolRunError::NotFound(msg)) | Err(ToolRunError::Failed(msg)) => {
                let _ = fs::remove_file(&tmp_sorted);
                if working_is_temp {
                    let _ = fs::remove_file(&working);
                }
                return Err(msg);
            }
        }
    }

    let mut wasm_opt_applied = false;
    if opts.run_wasm_opt {
        let (bin, explicit) =
            resolve_tool_bin(opts.wasm_opt_bin.as_deref(), "WASM_OPT", "wasm-opt");
        let tmp_opt = temp_sibling(dst, "opt.wasm");
        match try_wasm_opt(&bin, &working, &tmp_opt, &opts.extra_passes) {
            Ok(()) => {
                wasm_opt_applied = true;
                if working_is_temp {
                    let _ = fs::remove_file(&working);
                }
                working = tmp_opt;
                working_is_temp = true;
            }
            Err(ToolRunError::NotFound(msg)) if !opts.strict_tools && !explicit => {
                let _ = fs::remove_file(&tmp_opt);
                warnings.push(format!(
                    "wasm-opt not found ({msg}); skipping binaryen optimization (install binaryen)"
                ));
            }
            Err(ToolRunError::NotFound(msg)) | Err(ToolRunError::Failed(msg)) => {
                let _ = fs::remove_file(&tmp_opt);
                if working_is_temp {
                    let _ = fs::remove_file(&working);
                }
                return Err(msg);
            }
        }
    }

    if working_is_temp {
        replace_file(&working, dst)?;
    } else if working != dst {
        fs::copy(&working, dst).map_err(|e| {
            format!(
                "failed to copy {} -> {}: {e}",
                working.display(),
                dst.display()
            )
        })?;
    }

    let output_bytes = fs::metadata(dst)
        .map_err(|e| format!("failed to stat {}: {e}", dst.display()))?
        .len();

    Ok(WasmOptReport {
        sorted_funcs,
        wasm_opt_applied,
        input_bytes,
        output_bytes,
        warnings,
    })
}

enum ToolRunError {
    NotFound(String),
    Failed(String),
}

fn try_sort_funcs(wasm_tools_bin: &str, src: &Path, dst: &Path) -> Result<usize, ToolRunError> {
    let safe_src = safe_cli_path(src);
    let printed = Command::new(wasm_tools_bin)
        .args(["print", "--name-unnamed"])
        .arg(&safe_src)
        .output()
        .map_err(|e| {
            let msg = format!("'{wasm_tools_bin}' failed on {}: {e}", src.display());
            if e.kind() == ErrorKind::NotFound {
                ToolRunError::NotFound(msg)
            } else {
                ToolRunError::Failed(msg)
            }
        })?;
    if !printed.status.success() {
        return Err(ToolRunError::Failed(format!(
            "{wasm_tools_bin} print {}: {}",
            src.display(),
            String::from_utf8_lossy(&printed.stderr).trim()
        )));
    }
    let (wat, n) =
        sort_wat(&String::from_utf8_lossy(&printed.stdout)).map_err(ToolRunError::Failed)?;

    let safe_dst = safe_cli_path(dst);
    let mut child = Command::new(wasm_tools_bin)
        .args(["parse", "-o"])
        .arg(&safe_dst)
        .arg("-")
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| ToolRunError::Failed(format!("failed to spawn '{wasm_tools_bin} parse': {e}")))?;
    let write_res = if let Some(mut stdin) = child.stdin.take() {
        let res = stdin.write_all(wat.as_bytes());
        drop(stdin);
        res
    } else {
        Ok(())
    };
    let output = child.wait_with_output().map_err(|e| {
        ToolRunError::Failed(format!("failed waiting on '{wasm_tools_bin} parse': {e}"))
    })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail = stderr.trim();
        let detail = if detail.is_empty() {
            match write_res {
                Err(e) => format!("status {} (stdin write error: {e})", output.status),
                Ok(()) => format!("exited with {}", output.status),
            }
        } else {
            detail.to_owned()
        };
        return Err(ToolRunError::Failed(format!(
            "{wasm_tools_bin} parse -o {} failed: {detail}",
            dst.display(),
        )));
    }
    if let Err(e) = write_res {
        return Err(ToolRunError::Failed(format!(
            "failed writing WAT to '{wasm_tools_bin} parse': {e}"
        )));
    }
    Ok(n)
}

fn try_wasm_opt(
    wasm_opt_bin: &str,
    src: &Path,
    dst: &Path,
    extra_passes: &[String],
) -> Result<(), ToolRunError> {
    let safe_src = safe_cli_path(src);
    let safe_dst = safe_cli_path(dst);
    let output = Command::new(wasm_opt_bin)
        .args(WASM_OPT_FEATURE_FLAGS)
        .args(WASM_OPT_PASSES)
        .args(extra_passes)
        .arg(&safe_src)
        .arg("-o")
        .arg(&safe_dst)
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
    fn sorts_blocks_by_size_stably_and_keeps_the_rest() {
        let wat = "(module\n  (type (;0;) (func))\n  (func $big (type 0)\n    nop\n    nop\n  )\n  (func $one (type 0))\n  (func $mid (type 0)\n    nop\n  )\n  (func $\"q (x)\" (type 0))\n  (export \"a\" (func $big))\n)";
        let (out, n) = sort_wat(wat).expect("sorted");
        assert_eq!(n, 4);
        assert_eq!(
            out,
            "(module\n  (type (;0;) (func))\n  (func $one (type 0))\n  (func $\"q (x)\" (type 0))\n  (func $mid (type 0)\n    nop\n  )\n  (func $big (type 0)\n    nop\n    nop\n  )\n  (export \"a\" (func $big))\n)"
        );
    }

    #[test]
    fn rejects_unnamed_and_unterminated_functions() {
        assert!(sort_wat("(module\n  (func (;0;) (type 0))\n)").is_err());
        assert!(sort_wat("(module\n  (func $a (type 0)\n    nop\n").is_err());
    }

    #[test]
    fn sorts_blocks_with_crlf_line_endings() {
        let wat = "(module\r\n  (func $big (type 0)\r\n    nop\r\n    nop\r\n  )\r\n  (func $tiny (type 0))\r\n  (export \"a\" (func $big))\r\n)";
        let (out, n) = sort_wat(wat).expect("sorted CRLF WAT");
        assert_eq!(n, 2);
        assert!(!out.contains('\r'));
        assert_eq!(
            out,
            "(module\n  (func $tiny (type 0))\n  (func $big (type 0)\n    nop\n    nop\n  )\n  (export \"a\" (func $big))\n)"
        );
    }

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

    #[cfg(unix)]
    #[test]
    fn sort_funcs_reaps_child_and_reports_parse_stderr_on_epipe() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("tempdir");
        let fake_bin = dir.path().join("fake-wasm-tools.sh");
        // On `print`, emit a large valid WAT so `parse` stdin write triggers EPIPE when `parse` exits immediately.
        let mut script = String::from("#!/bin/sh\nif [ \"$1\" = \"print\" ]; then\n  printf '(module\\n'\n  i=0\n  while [ $i -lt 5000 ]; do\n    printf '  (func $f%d (type 0) nop)\\n' $i\n    i=$((i+1))\n  done\n  printf ')\\n'\n  exit 0\nfi\necho 'synthetic-parse-failure-stderr' >&2\nexit 1\n");
        script.push('\n');
        fs::write(&fake_bin, script).expect("write fake script");
        let mut perms = fs::metadata(&fake_bin).expect("stat").permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&fake_bin, perms).expect("chmod");

        let src = dir.path().join("in.wasm");
        let dst = dir.path().join("out.wasm");
        fs::write(&src, [0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00]).expect("write wasm");

        let err = sort_funcs_with(fake_bin.to_str().expect("utf8 path"), &src, &dst)
            .expect_err("must report parse stderr");
        assert!(
            err.contains("synthetic-parse-failure-stderr"),
            "expected child stderr in error, got: {err}"
        );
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
            wasm_tools_bin: Some("nv-nonexistent-wasm-tools-bin".into()),
            wasm_opt_bin: Some("nv-nonexistent-wasm-opt-bin".into()),
            extra_passes: Vec::new(),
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
        assert_eq!(fs::read(&dst).expect("read out"), minimal_wasm);
    }
}
